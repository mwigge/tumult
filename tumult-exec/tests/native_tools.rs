//! `tumult-http` and `tumult-hold` through the executor of a run: the host
//! rules of its tool policy at the step, and the stop of the run.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{run_experiment, ActivityExecutor, RunConfig};
use tumult_core::tool_policy::{
    HttpRule, Rule, Seat, ToolPolicy, CARRIES_SERVER_VALUE, HTTP_PLUGIN,
};
use tumult_core::types::{Activity, ActivityType, Experiment, Layer, Provider};
use tumult_exec::ProviderExecutor;
use tumult_test_utils::{HttpStub, Reply};

fn native(plugin: &str, function: &str, arguments: serde_json::Value) -> Activity {
    let serde_json::Value::Object(map) = arguments else {
        panic!("arguments are an object");
    };
    Activity {
        name: format!("{plugin}-{function}"),
        activity_type: ActivityType::Action,
        provider: Provider::Native {
            plugin: plugin.into(),
            function: function.into(),
            arguments: map.into_iter().collect(),
        },
        ..Activity::default()
    }
}

fn executor(policy: ToolPolicy) -> ProviderExecutor {
    ProviderExecutor::new(Arc::new(policy), HashMap::new())
}

fn service() -> ToolPolicy {
    ToolPolicy::without_file()
}

fn cli() -> ToolPolicy {
    ToolPolicy::without_file().on_seat(Seat::Cli)
}

#[tokio::test(flavor = "multi_thread")]
async fn hold_waits_its_seconds_and_says_how_long() {
    let step = native("tumult-hold", "hold", serde_json::json!({"seconds": 0.2}));
    let started = Instant::now();

    let outcome = executor(service()).execute(&step);

    assert!(outcome.success, "{:?}", outcome.error);
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert_eq!(outcome.output.as_deref(), Some(r#"{"held_s":0.2}"#));
}

#[tokio::test(flavor = "multi_thread")]
async fn hold_refuses_a_time_out_of_its_bounds() {
    assert_eq!(tumult_exec::MAX_HOLD, Duration::from_secs(3600));
    for seconds in [
        serde_json::json!(0),
        serde_json::json!(3601),
        serde_json::json!("3601"),
        serde_json::json!("five"),
    ] {
        let step = native(
            "tumult-hold",
            "hold",
            serde_json::json!({"seconds": seconds}),
        );
        let outcome = executor(service()).execute(&step);
        assert!(!outcome.success);
        assert_eq!(
            outcome.error.as_deref(),
            Some("argument `seconds`: expected a number more than 0 and at most 3600")
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn hold_stops_at_once_when_the_run_is_stopped() {
    let experiment = Experiment {
        title: "hold then stop".into(),
        method: vec![native(
            "tumult-hold",
            "hold",
            serde_json::json!({"seconds": 30}),
        )],
        ..Experiment::default()
    };
    let token = tokio_util::sync::CancellationToken::new();
    let trigger = token.clone();
    std::thread::spawn(move || {
        // sleep: the stop comes while the hold waits, not before it.
        std::thread::sleep(Duration::from_millis(300));
        trigger.cancel();
    });
    let config = RunConfig {
        cancellation_token: Some(token),
        ..RunConfig::without_policy_file()
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(executor(service()));
    let started = Instant::now();

    let journal = tokio::task::spawn_blocking(move || {
        run_experiment(
            &experiment,
            &executor,
            &Arc::new(ControlRegistry::new()),
            &config,
        )
    })
    .await
    .unwrap()
    .unwrap();

    assert!(started.elapsed() < Duration::from_secs(10), "it waited");
    let hold = &journal.method_results[0];
    assert_eq!(hold.error.as_deref(), Some("stopped before it finished"));
}

/// The executor of a real run knows the plugin of each probe, so the journal
/// has its layer. A `process` step is the one nobody can know.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_keeps_the_layer_that_the_plugin_of_each_probe_says() {
    let probe = |name: &str, step: Activity| Activity {
        name: name.into(),
        activity_type: ActivityType::Probe,
        ..step
    };
    let asks = |path: &str| {
        let url = format!("http://127.0.0.1:1{path}");
        native(HTTP_PLUGIN, "check", serde_json::json!({ "url": url }))
    };
    let experiment = Experiment {
        title: "looks".into(),
        method: vec![
            probe("page", asks("/checkout")),
            probe("health", asks("/health")),
            probe("wait", native("tumult-hold", "noop", serde_json::json!({}))),
        ],
        ..Experiment::default()
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(executor(cli()));

    let journal = tokio::task::spawn_blocking(move || {
        run_experiment(
            &experiment,
            &executor,
            &Arc::new(ControlRegistry::new()),
            &RunConfig::without_policy_file(),
        )
    })
    .await
    .unwrap()
    .unwrap();

    let layers: Vec<Option<Layer>> = journal
        .looks
        .expect("a run of today says it")
        .iter()
        .map(|look| look.layer)
        .collect();
    assert_eq!(
        layers,
        [Some(Layer::Black), Some(Layer::Grey), Some(Layer::Nothing)]
    );
}

/// A check of the server at `url` that carries a server value.
fn carrying_check(url: &str) -> Activity {
    native(
        HTTP_PLUGIN,
        "check",
        serde_json::json!({
            "url": url,
            "headers": {"authorization": "Bearer server-secret"},
            CARRIES_SERVER_VALUE: true,
        }),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn an_http_step_with_a_server_value_to_an_unlisted_host_is_refused_at_the_step() {
    let server = HttpStub::start(|_| Reply::text(200, "ok"));
    let step = carrying_check(&server.url("/"));

    let outcome = executor(cli()).execute(&step);

    assert!(!outcome.success);
    assert_eq!(
        outcome.error,
        Some(
            Rule::Http(HttpRule::HostNotListed)
                .words()
                .of("step 'tumult-http-check'")
        )
    );
    assert!(server.requests().is_empty(), "the request was sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_http_step_runs_on_the_cli_and_its_output_names_host_port_and_status() {
    let server = HttpStub::start(|_| Reply::text(200, "fine"));
    let step = native(
        HTTP_PLUGIN,
        "check",
        serde_json::json!({"url": server.url("/health"), "body_contains": "fine"}),
    );

    let outcome = executor(cli()).execute(&step);

    assert!(outcome.success, "{:?}", outcome.error);
    let output: serde_json::Value =
        serde_json::from_str(outcome.output.as_deref().unwrap()).unwrap();
    assert_eq!(output["status"], 200);
    assert_eq!(output["host"], "127.0.0.1");
    assert_eq!(output["port"], server.port());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_refuses_an_http_step_to_loopback_at_the_step() {
    let server = HttpStub::start(|_| Reply::text(200, "ok"));
    let step = native(
        HTTP_PLUGIN,
        "check",
        serde_json::json!({"url": server.url("/")}),
    );

    let outcome = executor(service()).execute(&step);

    assert_eq!(
        outcome.error,
        Some(
            Rule::Http(HttpRule::LocalAddress)
                .words()
                .of("step 'tumult-http-check'")
        )
    );
    assert!(server.requests().is_empty());
}

/// On a service a name is refused before it is looked up unless it is
/// listed; on the CLI the same step runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_service_refuses_an_unlisted_name_and_the_cli_runs_it() {
    let server = HttpStub::start(|_| Reply::text(200, "ok"));
    let step = native(
        HTTP_PLUGIN,
        "check",
        serde_json::json!({"url": format!("http://localhost:{}/", server.port())}),
    );

    let refused = executor(service()).execute(&step);
    let ran = executor(cli()).execute(&step);

    assert_eq!(
        refused.error,
        Some(
            Rule::Http(HttpRule::ServiceHostNotListed)
                .words()
                .of("step 'tumult-http-check'")
        )
    );
    assert!(ran.success, "{:?}", ran.error);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_until_stops_when_its_step_is_stopped() {
    let server = HttpStub::start(|_| Reply::text(503, "down"));
    let step = native(
        HTTP_PLUGIN,
        "wait_until",
        serde_json::json!({"url": server.url("/"), "interval_s": 0.5, "deadline_s": 60}),
    );
    let cancel = tokio_util::sync::CancellationToken::new();
    let trigger = cancel.clone();
    std::thread::spawn(move || {
        // sleep: the stop comes while the step waits, not before it.
        std::thread::sleep(Duration::from_millis(300));
        trigger.cancel();
    });
    let started = Instant::now();

    let outcome = executor(cli()).execute_until(&step, &cancel);

    assert!(started.elapsed() < Duration::from_secs(10), "it waited");
    assert_eq!(outcome.error.as_deref(), Some("stopped before it finished"));
}
