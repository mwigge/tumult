//! What a run looked at and what it acted on: the `looks` of
//! `GET /api/experiments/{id}`.

use crate::common::*;
use serde_json::{json, Value};
use tumult_core::types::{
    ActivityResult, ActivityStatus, ActivityType, Experiment, ExperimentStatus, ExperimentTarget,
    Journal, Layer, Look, SaidBy, SpanId, TraceId,
};
use tumult_lake::{
    run_state, LogRow, MetricGaugeRow, MetricHistogramRow, MetricSumRow, NewRun,
    RegisteredDefinition, SpanRow, Writer,
};

const TARGET: &str = "payments-api";

/// The journal of a run of 30 s that started ten minutes ago.
pub(crate) fn run(id: &str, looks: Option<Vec<Look>>) -> Journal {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, ExperimentStatus::Completed);
    journal.started_at_ns = now_ns() - 600 * NS;
    journal.ended_at_ns = journal.started_at_ns + 30 * NS;
    journal.looks = looks;
    journal
}

pub(crate) fn look(step: &str, layer: Option<Layer>, by: Option<SaidBy>) -> Look {
    Look {
        step: step.into(),
        layer,
        by,
    }
}

/// Store `journal` as a run on [`TARGET`] in staging, and what `more` writes.
async fn store(
    srv: &TestServer,
    journal: &Journal,
    target: Option<&str>,
    more: impl FnOnce(&Writer) + Send + 'static,
) {
    let journal = journal.clone();
    let definition = Experiment {
        title: journal.experiment_title.clone(),
        target: target.map(|system| ExperimentTarget {
            system: system.into(),
            technology: None,
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    exec_write(srv, move |w| {
        w.ingest_journal(&journal, Some(&definition))
            .map_err(|e| e.to_string())?;
        more(w);
        Ok(())
    })
    .await;
}

async fn looks_of(srv: &TestServer, id: &str) -> Value {
    let (status, page) = get(&srv.base, &format!("/api/experiments/{id}")).await;
    assert_eq!(status, 200, "{page}");
    assert!(page["evidence"].get("looks").is_none(), "{page}");
    page["looks"].clone()
}

#[tokio::test]
async fn a_run_says_where_each_check_looked_from_and_whose_word_it_is() {
    let srv = spawn_server().await;
    let kept = vec![
        look("checkout answers", Some(Layer::Black), None),
        look("run my script", None, None),
        look("my query", Some(Layer::White), Some(SaidBy::Step)),
        look("wait", Some(Layer::Nothing), None),
    ];
    store(&srv, &run("new", Some(kept)), Some(TARGET), |_| ()).await;
    store(&srv, &run("none-ran", Some(vec![])), None, |_| ()).await;
    store(&srv, &run("old", None), None, |_| ()).await;

    let new = looks_of(&srv, "new").await;
    assert_eq!(
        new["checks"],
        json!([
            {"step": "checkout answers", "layer": "black"},
            {"step": "run my script"},
            {"step": "my query", "layer": "white", "by": "step"},
            {"step": "wait", "layer": "none"},
        ])
    );
    assert_eq!(new["load"], false);
    assert_eq!(
        new["signals"],
        json!({"target": TARGET, "environment": "staging", "spans": 0, "logs": 0, "metrics": 0})
    );
    let none_ran = looks_of(&srv, "none-ran").await;
    assert_eq!(none_ran["checks"], json!([]));
    assert_eq!(none_ran["signals"], Value::Null, "it names no target");
    assert_eq!(looks_of(&srv, "old").await["checks"], Value::Null);
}

#[tokio::test]
async fn a_run_with_a_load_test_says_so() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/recorded/api-saturation.journal.toon"
    );
    let journal = tumult_core::journal::read_journal(std::path::Path::new(path)).unwrap();
    let srv = spawn_server().await;
    store(&srv, &journal, None, |_| ()).await;

    let looks = looks_of(&srv, &journal.experiment_id).await;

    assert_eq!(looks["load"], true);
}

/// Who sent a signal, in which environment, when, and for which target.
pub(crate) struct Sent {
    pub(crate) service: &'static str,
    pub(crate) environment: Option<&'static str>,
    pub(crate) at_s: i64,
    pub(crate) system: Option<&'static str>,
}

/// The attributes of the resource of `sent`.
pub(crate) fn resource(sent: &Sent) -> Vec<(String, String)> {
    let mut attrs = vec![("service.name".to_string(), sent.service.to_string())];
    attrs.extend(
        sent.environment
            .map(|e| ("deployment.environment.name".to_string(), e.to_string())),
    );
    attrs.extend(
        sent.system
            .map(|s| ("resilience.target.system".to_string(), s.to_string())),
    );
    attrs
}

/// Write `sent` as a span, a log line, and a point of each kind of metric.
pub(crate) fn write(writer: &Writer, started_ns: i64, sent: &Sent) {
    let ts_ns = started_ns + sent.at_s * NS;
    writer
        .insert_spans(&[SpanRow {
            ts_ns,
            trace_id: format!("t-{ts_ns}"),
            span_id: "s".into(),
            span_name: "GET /pay".into(),
            span_kind: "Server".into(),
            service_name: sent.service.into(),
            target_system: sent.system.map(Into::into),
            target_environment: sent.environment.map(Into::into),
            events: "[]".into(),
            ..SpanRow::default()
        }])
        .unwrap();
    writer
        .insert_logs(&[LogRow {
            ts_ns,
            service_name: sent.service.into(),
            resource_attrs: resource(sent),
            ..LogRow::default()
        }])
        .unwrap();
    writer
        .insert_metric_sums(&[MetricSumRow {
            ts_ns,
            metric_name: "m".into(),
            resource_attrs: resource(sent),
            ..MetricSumRow::default()
        }])
        .unwrap();
    writer
        .insert_metric_gauges(&[MetricGaugeRow {
            ts_ns,
            metric_name: "m".into(),
            resource_attrs: resource(sent),
            ..MetricGaugeRow::default()
        }])
        .unwrap();
    writer
        .insert_metric_histograms(&[MetricHistogramRow {
            ts_ns,
            metric_name: "m".into(),
            resource_attrs: resource(sent),
            ..MetricHistogramRow::default()
        }])
        .unwrap();
}

pub(crate) fn sent(service: &'static str, environment: Option<&'static str>, at_s: i64) -> Sent {
    Sent {
        service,
        environment,
        at_s,
        system: None,
    }
}

/// Three things that the target of the run sent in its time, and seven others.
fn of_the_target_and_of_others() -> Vec<Sent> {
    let for_the_target = |sent: Sent| Sent {
        system: Some(TARGET),
        ..sent
    };
    vec![
        sent(TARGET, Some("staging"), 0),
        sent(TARGET, None, 30),
        for_the_target(sent("pay-7d9f", Some("staging"), 15)),
        sent(TARGET, Some("staging"), -1),
        sent(TARGET, Some("staging"), 31),
        sent(TARGET, Some("prod"), 10),
        sent("cart", Some("staging"), 10),
        for_the_target(sent("tumult", Some("staging"), 10)),
        for_the_target(sent("tumultd", Some("staging"), 10)),
        for_the_target(sent("tumult-mcp", Some("staging"), 10)),
    ]
}

/// A server with the run `r` and those signals.
async fn server_with_signals() -> TestServer {
    let srv = spawn_server().await;
    let journal = run("r", Some(vec![]));
    let started_ns = journal.started_at_ns;
    store(&srv, &journal, Some(TARGET), move |w| {
        for sent in of_the_target_and_of_others() {
            write(w, started_ns, &sent);
        }
    })
    .await;
    srv
}

#[tokio::test]
async fn only_what_the_target_sent_in_the_time_of_the_run_is_counted() {
    let srv = server_with_signals().await;

    let signals = &looks_of(&srv, "r").await["signals"];

    assert_eq!(
        *signals,
        json!({"target": TARGET, "environment": "staging", "spans": 3, "logs": 3, "metrics": 9})
    );
}

#[tokio::test]
async fn a_viewer_counts_only_the_signals_of_an_environment_he_sees() {
    let srv = server_with_signals().await;
    let staging = add_scoped_token(&srv, "sam", "viewer", &["staging"]).await;
    let prod = add_scoped_token(&srv, "pam", "viewer", &["prod"]).await;

    let (status, page) = get_auth(&srv.base, "/api/experiments/r", &staging).await;
    assert_eq!(status, 200, "{page}");
    // The one that names no environment is in no scope.
    assert_eq!(
        page["looks"]["signals"],
        json!({"target": TARGET, "environment": "staging", "spans": 2, "logs": 2, "metrics": 6})
    );

    let (status, page) = get_auth(&srv.base, "/api/experiments/r", &prod).await;
    assert_eq!(status, 404, "{page}");
    assert!(page.get("looks").is_none(), "{page}");
}

/// A test that names its target and no environment counts the signals of any.
#[tokio::test]
async fn a_run_without_an_environment_counts_the_signals_of_every_one() {
    let srv = spawn_server().await;
    let journal = run("r", Some(vec![]));
    let started_ns = journal.started_at_ns;
    crate::layers::store(&srv, TARGET, None, vec![journal]).await;
    exec_write(&srv, move |w| {
        for sent in of_the_target_and_of_others() {
            write(w, started_ns, &sent);
        }
        Ok(())
    })
    .await;

    let looks = looks_of(&srv, &format!("{TARGET}-none-0")).await;

    assert_eq!(
        looks["signals"],
        json!({"target": TARGET, "environment": null, "spans": 4, "logs": 4, "metrics": 12})
    );
}

/// A run that sent its trace and no journal: the time of its root is the time
/// of the run, and what its checks looked at is not known.
#[tokio::test]
async fn a_run_without_a_journal_counts_the_signals_in_the_time_of_its_root() {
    let srv = spawn_server().await;
    let started_ns = now_ns() - 600 * NS;
    exec_write(&srv, move |w| {
        let root = SpanRow {
            span_name: "resilience.experiment".into(),
            duration_ns: 30 * NS,
            experiment_id: Some("traced".into()),
            experiment_name: Some("traced".into()),
            target_system: Some(TARGET.into()),
            target_environment: Some("staging".into()),
            ..action_span("root", None, started_ns, 0)
        };
        w.insert_spans(&[root]).map_err(|e| e.to_string())?;
        for sent in of_the_target_and_of_others() {
            write(w, started_ns, &sent);
        }
        Ok(())
    })
    .await;

    let looks = looks_of(&srv, "traced").await;

    assert_eq!(
        looks,
        json!({
            "checks": null,
            "load": false,
            "signals": {
                "target": TARGET, "environment": "staging", "spans": 3, "logs": 3, "metrics": 9
            },
            "gaps": [],
            "acts_on": [],
        })
    );
}

fn action(name: &str, status: ActivityStatus) -> ActivityResult {
    ActivityResult {
        name: name.into(),
        activity_type: ActivityType::Action,
        status,
        started_at_ns: 0,
        duration_ms: 1,
        output: None,
        error: None,
        trace_id: TraceId::empty(),
        span_id: SpanId::empty(),
    }
}

/// The span of the action `step` of the run, `at_s` after the root.
fn action_span(step: &str, component: Option<&str>, started_ns: i64, at_s: i64) -> SpanRow {
    let mut span_attrs = vec![("resilience.action.name".to_string(), step.to_string())];
    span_attrs
        .extend(component.map(|c| ("resilience.target.component".to_string(), c.to_string())));
    SpanRow {
        ts_ns: started_ns + at_s * NS,
        trace_id: "trace-f".into(),
        span_id: format!("s-{at_s}"),
        span_name: "resilience.action".into(),
        span_kind: "Internal".into(),
        service_name: "my-runner".into(),
        span_attrs,
        events: "[]".into(),
        ..SpanRow::default()
    }
}

#[tokio::test]
async fn a_run_says_what_its_faults_acted_on_as_its_trace_names_them() {
    let srv = spawn_server().await;
    let mut journal = run("f", Some(vec![]));
    let done = |name: &str| action(name, ActivityStatus::Succeeded);
    journal.method_results = vec![
        done("pause db"),
        done("wait"),
        done("my script"),
        done("my fault"),
        action("never ran", ActivityStatus::Skipped),
        ActivityResult {
            activity_type: ActivityType::Probe,
            ..done("look")
        },
    ];
    journal.rollback_results = vec![done("pause db"), done("unpause db")];
    let started_ns = journal.started_at_ns;
    let without_trace = Journal {
        experiment_id: "no-trace".into(),
        ..journal.clone()
    };
    store(&srv, &without_trace, None, |_| ()).await;
    store(&srv, &journal, Some(TARGET), move |w| {
        let root = SpanRow {
            span_name: "resilience.experiment".into(),
            experiment_id: Some("f".into()),
            experiment_name: Some("f".into()),
            target_system: Some(TARGET.into()),
            target_environment: Some("staging".into()),
            ..action_span("root", None, started_ns, 0)
        };
        w.insert_spans(&[
            root,
            action_span(
                "pause db",
                Some("tumult-containers::pause-container"),
                started_ns,
                1,
            ),
            action_span("wait", Some("tumult-hold::hold"), started_ns, 2),
            action_span("my script", None, started_ns, 3),
            action_span("my fault", Some("their-plugin::break-it"), started_ns, 4),
            action_span("pause db", Some("tumult-network::reset-tc"), started_ns, 8),
            action_span(
                "unpause db",
                Some("tumult-containers::unpause-container"),
                started_ns,
                9,
            ),
        ])
        .unwrap();
    })
    .await;

    let looks = looks_of(&srv, "f").await;
    assert_eq!(
        looks["acts_on"],
        json!([
            {"step": "pause db", "function": "pause-container", "place": "container"},
            {"step": "my script", "function": null, "place": null},
            {"step": "my fault", "function": "break-it", "place": null},
        ])
    );
    // The root of the run names its target, whatever its runner is called.
    assert_eq!(looks["signals"]["spans"], 0);

    let steps: Vec<Value> = looks_of(&srv, "no-trace").await["acts_on"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fault| json!([fault["step"], fault["place"]]))
        .collect();
    assert_eq!(
        steps,
        [
            json!(["pause db", null]),
            json!(["wait", null]),
            json!(["my script", null]),
            json!(["my fault", null]),
        ]
    );
}

/// The plan of a run of Krönika is in the lake before its first step, and its
/// trace comes seconds after its end. So the plan answers until then.
#[tokio::test]
async fn a_run_without_its_trace_says_what_its_plan_acted_on() {
    const PLAN: &str = "title: My shop\nmethod[3]:\n  \
         - name: lock-the-orders\n    activity_type: action\n    provider:\n      \
         type: script\n      plugin: tumult-db-postgres\n      function: lock-table\n  \
         - name: wait\n    activity_type: action\n    provider:\n      \
         type: native\n      plugin: tumult-hold\n      function: hold\n  \
         - name: my script\n    activity_type: action\n    provider:\n      \
         type: process\n      path: /bin/true\n";
    let srv = spawn_server().await;
    for (id, plan) in [("planned", PLAN), ("unreadable", "not a plan")] {
        let mut journal = run(id, Some(vec![]));
        journal.method_results = ["lock-the-orders", "wait", "my script"]
            .map(|name| action(name, ActivityStatus::Succeeded))
            .into();
        store(&srv, &journal, Some(TARGET), move |w| {
            let registry_id = format!("plan-{id}");
            w.register_definition(&RegisteredDefinition {
                id: registry_id.clone(),
                name: id.into(),
                definition_toon: plan.into(),
                content_hash: format!("hash-{id}"),
                registered_at_ns: 1,
                registered_by: None,
            })
            .unwrap();
            w.insert_run(&NewRun {
                id: format!("r-{id}"),
                registry_id,
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .unwrap();
            w.finish_run(&format!("r-{id}"), run_state::PASSED, Some(id), None, None)
                .unwrap();
        })
        .await;
    }

    assert_eq!(
        looks_of(&srv, "planned").await["acts_on"],
        json!([
            {"step": "lock-the-orders", "function": "lock-table", "place": "database"},
            {"step": "my script", "function": null, "place": null},
        ])
    );
    let unreadable = looks_of(&srv, "unreadable").await;
    assert_eq!(unreadable["acts_on"][0]["place"], Value::Null);
}

/// A native plugin that acts says what it acts on, but for the one that runs
/// any command on another host.
#[test]
fn every_native_plugin_that_acts_has_a_place() {
    let native = tumult_exec::native_registry();
    let silent: Vec<&str> = native
        .plugin_names()
        .into_iter()
        .filter(|name| {
            let plugin = native.get(name).unwrap();
            plugin.functions().iter().any(|f| !plugin.is_probe(f))
        })
        .filter(|name| {
            tumult_authoring::catalog::acts_on(name) == tumult_authoring::catalog::ActsOn::NotKnown
        })
        .collect();
    assert_eq!(silent, ["tumult-ssh"]);
}
