//! Shared harness: seeded store on an ephemeral port, HTTP helpers.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tumult_lake::{LogRow, MetricSumRow, SpanRow, Store};
use tumult_test_utils::EnvGuard;

pub const NS: i64 = 1_000_000_000;

/// Org fixture: `pg-failover` maps to data/db-team (critical), everything
/// else lands in `(unassigned)`.
pub const ORG_YAML: &str = "
nodes:
  - {name: data, kind: domain}
  - {name: db-team, parent: data}
assignments:
  - team: db-team
    targets: [\"pg-*\"]
    criticality: {pg-failover: critical}
";

/// Holds the process-wide environment lock while a test reads the fault
/// catalog, which holds the bundled plugins, where every catalog action
/// lives.
pub fn point_discovery_at_workspace_plugins() -> EnvGuard {
    EnvGuard::lock()
}

pub fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64
}

/// Default successful executor for HTTP fixtures. Cancellation and queue
/// capacity tests use `HoldingExecutor` for explicit scheduling instead.
pub struct SlowNoopExecutor;
impl tumult_core::runner::ActivityExecutor for SlowNoopExecutor {
    fn execute(
        &self,
        activity: &tumult_core::types::Activity,
    ) -> tumult_core::runner::ActivityOutcome {
        let ms: u64 = if activity.name.starts_with("hold-") {
            1_000
        } else {
            200
        };
        // sleep: stands in for the time an activity takes to run
        std::thread::sleep(std::time::Duration::from_millis(ms));
        tumult_core::runner::ActivityOutcome {
            success: true,
            output: Some(format!("ok: {}", activity.name)),
            error: None,
            duration_ms: ms,
        }
    }
}

/// Three method steps plus one rollback, native providers (the test executor
/// intercepts everything regardless of provider).
pub const RUN_TOON: &str = r#"
title: api run test experiment
description: exercises the run endpoints
method[3]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
  - name: action-2
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
  - name: action-3
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: rollback-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
"#;

/// Stop fixture: the test's held executor pins the first `hold-*` action
/// until the HTTP stop request has durably completed.
pub const STOP_TOON: &str = r#"
title: api run stop test experiment
description: exercises e-stop against a genuinely running run
method[3]:
  - name: hold-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
  - name: hold-2
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
  - name: hold-3
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: rollback-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
"#;

/// Two experiments: `exp-pass` (Completed, 30 min ago) and `exp-fail`
/// (Deviated, 10 min ago), with tumult-style outcome logs and counters.
/// Returns the timestamp of exp-pass's `experiment.started` log so tests can
/// pin its survival end-to-end.
pub fn seed(db_path: &std::path::Path) -> i64 {
    let store = Store::open(db_path).unwrap();
    let writer = store.writer().unwrap();
    let now = now_ns();

    let root = |id: &str, name: &str, ts: i64| SpanRow {
        ts_ns: ts,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}-root"),
        parent_span_id: None,
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: 5 * NS,
        status_code: "Unset".into(),
        status_message: String::new(),
        service_name: "tumult".into(),
        service_version: Some("2.18.0".into()),
        experiment_id: Some(id.into()),
        experiment_name: Some(name.into()),
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some("database".into()),
        target_technology: Some("postgresql".into()),
        target_environment: Some("demo".into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    };
    // Tumult-realistic: only the root span carries experiment_id; children
    // correlate through trace_id.
    let action = |id: &str, ts: i64| SpanRow {
        ts_ns: ts,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}-action"),
        parent_span_id: Some(format!("span-{id}-root")),
        span_name: "resilience.action".into(),
        span_kind: "Internal".into(),
        duration_ns: 2 * NS,
        status_code: "Ok".into(),
        status_message: String::new(),
        service_name: "tumult".into(),
        service_version: Some("2.18.0".into()),
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: Some("injection".into()),
        fault_subtype: Some("process-kill".into()),
        fault_severity: None,
        blast_radius: None,
        target_system: None,
        target_technology: None,
        target_environment: None,
        plugin_name: Some("process".into()),
        hypothesis_met: None,
        recovery_time_s: None,
        // tumult tags the system under test on action spans.
        span_attrs: vec![
            (
                "resilience.target.name".to_string(),
                "postgres-1".to_string(),
            ),
            ("resilience.target.type".to_string(), "database".to_string()),
        ],
        resource_attrs: vec![],
        events: "[]".into(),
    };

    writer
        .insert_spans(&[
            root("exp-pass", "pg-failover", now - 1800 * NS),
            action("exp-pass", now - 1799 * NS),
            root("exp-fail", "cache-stampede", now - 600 * NS),
            action("exp-fail", now - 599 * NS),
        ])
        .unwrap();

    let log = |id: &str, body: &str, status: Option<&str>, ts: i64| LogRow {
        ts_ns: ts,
        severity_text: "INFO".into(),
        body: body.into(),
        trace_id: Some(format!("trace-{id}")),
        span_id: None,
        service_name: "tumult".into(),
        log_attrs: [
            Some(("experiment_id".to_string(), id.to_string())),
            Some(("experiment_title".to_string(), format!("title-{id}"))),
            status.map(|s| ("status".to_string(), s.to_string())),
            status.map(|_| ("duration_ms".to_string(), "4200".to_string())),
            status.map(|_| ("deviations".to_string(), "0".to_string())),
        ]
        .into_iter()
        .flatten()
        .collect(),
        resource_attrs: vec![],
        ..LogRow::default()
    };
    writer
        .insert_logs(&[
            log("exp-pass", "experiment.started", None, now - 1800 * NS),
            log(
                "exp-pass",
                "experiment.completed",
                Some("Completed"),
                now - 1795 * NS,
            ),
            log("exp-fail", "experiment.started", None, now - 600 * NS),
            log(
                "exp-fail",
                "experiment.completed",
                Some("Deviated"),
                now - 595 * NS,
            ),
            // Extra rows so the logs explorer filters have something to bite
            // on: an error inside exp-fail's trace, and a warning from a
            // second service with no experiment linkage.
            LogRow {
                ts_ns: now - 590 * NS,
                severity_text: "ERROR".into(),
                body: "probe redis-latency failed: connection refused".into(),
                trace_id: Some("trace-exp-fail".into()),
                span_id: None,
                service_name: "tumult".into(),
                log_attrs: vec![("experiment_id".to_string(), "exp-fail".to_string())],
                resource_attrs: vec![],
                ..LogRow::default()
            },
            LogRow {
                ts_ns: now - 580 * NS,
                severity_text: "WARN".into(),
                body: "target postgres-1 slow to recover".into(),
                trace_id: None,
                span_id: None,
                service_name: "chaos-agent".into(),
                log_attrs: vec![],
                resource_attrs: vec![],
                ..LogRow::default()
            },
        ])
        .unwrap();

    let counter = |name: &str, outcome: Option<&str>, ts: i64| MetricSumRow {
        ts_ns: ts,
        metric_name: name.into(),
        value: 1.0,
        experiment_name: Some("pg-failover".into()),
        outcome_status: outcome.map(str::to_string),
        plugin_name: None,
        attrs: vec![],
        resource_attrs: vec![],
    };
    writer
        .insert_metric_sums(&[
            counter("tumult.experiments.total", Some("success"), now - 1795 * NS),
            counter("tumult.experiments.total", Some("failure"), now - 595 * NS),
            counter("tumult.hypothesis.deviations.total", None, now - 595 * NS),
            // Raw-metric explorer fixtures: one sum split by an attr key,
            // exercising group_by without touching the KPI counters.
            MetricSumRow {
                ts_ns: now - 1700 * NS,
                metric_name: "demo.requests".into(),
                value: 10.0,
                attrs: vec![("route".to_string(), "/api".to_string())],
                ..MetricSumRow::default()
            },
            MetricSumRow {
                ts_ns: now - 1600 * NS,
                metric_name: "demo.requests".into(),
                value: 20.0,
                attrs: vec![("route".to_string(), "/web".to_string())],
                ..MetricSumRow::default()
            },
            MetricSumRow {
                ts_ns: now - 100 * NS,
                metric_name: "demo.requests".into(),
                value: 5.0,
                attrs: vec![("route".to_string(), "/api".to_string())],
                ..MetricSumRow::default()
            },
        ])
        .unwrap();

    writer
        .insert_metric_gauges(&[tumult_lake::MetricGaugeRow {
            ts_ns: now - 300 * NS,
            metric_name: "demo.cpu.usage".into(),
            value: 0.5,
            ..Default::default()
        }])
        .unwrap();
    // 4 observations: 1 below 100, 2 in [100,200), 1 at/above 200.
    writer
        .insert_metric_histograms(&[tumult_lake::MetricHistogramRow {
            ts_ns: now - 400 * NS,
            metric_name: "demo.latency".into(),
            count: 4,
            sum: 600.0,
            min: Some(50.0),
            max: Some(210.0),
            bucket_counts: vec![1, 2, 1],
            explicit_bounds: vec![100.0, 200.0],
            ..Default::default()
        }])
        .unwrap();

    now - 1800 * NS
}

/// An explicit provider-entry/release handshake for cancellation tests.
/// Drop also releases the synchronous executor if an assertion panics.
pub struct ActivityHold {
    state: Arc<HoldState>,
}

struct HoldState {
    entered: tokio::sync::Notify,
    released: Mutex<bool>,
    release: Condvar,
}

impl ActivityHold {
    pub async fn wait_until_entered(&self) {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.state.entered.notified(),
        )
        .await
        .expect("held provider never entered");
    }

    pub fn release(&self) {
        *self.state.released.lock().unwrap() = true;
        self.state.release.notify_all();
    }
}

impl Drop for ActivityHold {
    fn drop(&mut self) {
        self.release();
    }
}

struct HoldingExecutor {
    state: Arc<HoldState>,
}

impl tumult_core::runner::ActivityExecutor for HoldingExecutor {
    fn execute(
        &self,
        activity: &tumult_core::types::Activity,
    ) -> tumult_core::runner::ActivityOutcome {
        if !activity.name.starts_with("hold-") {
            return tumult_core::runner::ActivityExecutor::execute(&SlowNoopExecutor, activity);
        }
        self.state.entered.notify_one();
        let released = self.state.released.lock().unwrap();
        drop(
            self.state
                .release
                .wait_while(released, |released| !*released)
                .unwrap(),
        );
        tumult_core::runner::ActivityOutcome {
            success: true,
            output: Some(format!("ok: {}", activity.name)),
            error: None,
            duration_ms: 0,
        }
    }
}

pub async fn spawn_server_with_held_activity() -> (TestServer, ActivityHold) {
    let state = Arc::new(HoldState {
        entered: tokio::sync::Notify::new(),
        released: Mutex::new(false),
        release: Condvar::new(),
    });
    let hold = ActivityHold {
        state: state.clone(),
    };
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(move |_| {
        Arc::new(HoldingExecutor {
            state: state.clone(),
        })
    });
    (spawn_server_with_factory(factory).await, hold)
}

pub struct TestServer {
    pub base: String,
    pub _tmp: tempfile::TempDir,
    pub reports_dir: PathBuf,
    pub pass_log_ts: i64,
    pub db_path: PathBuf,
    pub ingest: tumult_ingest::IngestWriter,
    /// The run queue of the server, for a test that is its scheduler.
    pub runs: tumult_ingest::RunQueue,
    /// Milliseconds the Star Map cache's clock has been moved ahead of
    /// the moment the server started. It stands still otherwise: a test
    /// stores a larger value instead of sleeping.
    pub starmap_ahead_ms: Arc<std::sync::atomic::AtomicU64>,
}

/// Run one write on the test store through the harness's single-writer
/// channel (a second direct writer would lose the DuckDB single-writer lock).
pub async fn exec_write(
    srv: &TestServer,
    f: impl FnOnce(&tumult_lake::Writer) -> Result<(), String> + Send + 'static,
) {
    srv.ingest
        .write(tumult_ingest::Batch::Exec(Box::new(f)))
        .await
        .unwrap();
}

pub async fn spawn_server() -> TestServer {
    spawn_server_with_org(ORG_YAML).await
}

/// The test server with another organisation file.
pub async fn spawn_server_with_org(org_yaml: &str) -> TestServer {
    spawn(
        Arc::new(|_env| Arc::new(SlowNoopExecutor)),
        org_yaml,
        &[],
        |state| state,
    )
    .await
}

/// The test server with entity events on (`KRONIKA_ENTITY_EVENTS`): the
/// Star Map reads the deployments they reported.
pub async fn spawn_server_with_entity_events() -> TestServer {
    spawn(
        Arc::new(|_env| Arc::new(SlowNoopExecutor)),
        ORG_YAML,
        &[],
        |state| state.with_entity_events(true),
    )
    .await
}

/// The test server scoring with the house parameters of the org file at
/// `org_file`, read once when it starts. Score responses are not cached.
pub async fn spawn_server_with_score_file(org_file: PathBuf) -> TestServer {
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    spawn(factory, ORG_YAML, &[], move |state| {
        let runtime = tumult_api::score::ScoreRuntime::open(
            Some(org_file),
            None,
            std::time::Duration::ZERO,
            now_ns(),
        );
        state.with_score_runtime(Arc::new(runtime))
    })
    .await
}

/// The test server built the way the daemon builds it on the org file at
/// `org_file`: the org tree and the score runtime both read it at start.
/// A call to `check` on the runtime handed back is the daemon's reload.
pub async fn spawn_server_with_org_file(
    org_file: PathBuf,
) -> (TestServer, Arc<tumult_api::score::ScoreRuntime>) {
    let org_yaml = std::fs::read_to_string(&org_file).unwrap();
    let runtime = Arc::new(tumult_api::score::ScoreRuntime::open(
        Some(org_file),
        None,
        std::time::Duration::ZERO,
        now_ns(),
    ));
    let shared = Arc::clone(&runtime);
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    let srv = spawn(factory, &org_yaml, &[], move |state| {
        state.with_score_runtime(shared)
    })
    .await;
    (srv, runtime)
}

/// The test server scoring with the house defaults and the workloads of
/// the manifests directory `dir`, read once when it starts. Score
/// responses are not cached.
pub async fn spawn_server_with_manifests_dir(dir: PathBuf) -> TestServer {
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    spawn(factory, ORG_YAML, &[], move |state| {
        let runtime = tumult_api::score::ScoreRuntime::open(
            None,
            Some(dir),
            std::time::Duration::ZERO,
            now_ns(),
        );
        state.with_score_runtime(Arc::new(runtime))
    })
    .await
}

/// A server whose forecasting endpoints use the sidecar at `url`, skipping
/// it for `cooldown` after a failure.
pub async fn spawn_server_with_forecast_sidecar(
    url: &str,
    cooldown: std::time::Duration,
) -> TestServer {
    let url = url.to_string();
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    spawn(factory, ORG_YAML, &[], move |state| {
        state
            .with_forecast_url(Some(url))
            .expect("a usable sidecar URL")
            .with_forecast_cooldown(cooldown)
    })
    .await
}

/// [`spawn_server_with_forecast_sidecar`], where the time of the cool-down
/// passes only when the test adds seconds to the clock handed back.
pub async fn spawn_server_with_forecast_clock(
    url: &str,
    cooldown: std::time::Duration,
) -> (TestServer, Arc<std::sync::atomic::AtomicU64>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use tumult_api::forecast::breaker::{Breaker, Clock};
    let url = url.to_string();
    let ahead_s = Arc::new(AtomicU64::new(0));
    let ahead = Arc::clone(&ahead_s);
    let started = std::time::Instant::now();
    let clock =
        Clock::new(move || started + std::time::Duration::from_secs(ahead.load(Ordering::SeqCst)));
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    let srv = spawn(factory, ORG_YAML, &[], move |state| {
        state
            .with_forecast_url(Some(url))
            .expect("a usable sidecar URL")
            .with_forecast_breaker(Breaker::new(cooldown).with_clock(clock))
    })
    .await;
    (srv, ahead_s)
}

async fn spawn_server_with_factory(factory: tumult_ingest::runs::ExecutorFactory) -> TestServer {
    spawn(factory, ORG_YAML, &[], |state| state).await
}

/// A server whose runs go through the executor of the daemon: every step is
/// a real process. `definitions` are the experiments its policy lets run.
pub async fn spawn_server_with_real_executor(definitions: &[&str]) -> TestServer {
    // The tool policy of the operator allows the process steps of each
    // definition exactly.
    let folder = tempfile::tempdir().expect("temp dir");
    let providers: Vec<tumult_core::types::Provider> = definitions
        .iter()
        .map(|definition| tumult_core::engine::parse_experiment(definition).expect("a definition"))
        .flat_map(|experiment| tumult_test_utils::providers_of(&experiment))
        .collect();
    let policy = tumult_test_utils::tool_policy_allowing(folder.path(), &providers);
    let factory: tumult_ingest::runs::ExecutorFactory =
        Arc::new(move |env| Arc::new(tumult_exec::ProviderExecutor::new(policy.clone(), env)));
    spawn(factory, ORG_YAML, definitions, |state| state).await
}

/// The test server of a daemon whose operator says that it runs in
/// `environment`, or says nothing.
pub async fn spawn_server_in(environment: Option<&str>) -> TestServer {
    let environment = environment.map(str::to_string);
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    spawn(factory, ORG_YAML, &[], |state| {
        state.with_own_environment(environment)
    })
    .await
}

/// The test server of a demo: people sign in with a short password.
pub async fn spawn_server_of_a_demo() -> TestServer {
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    spawn(factory, ORG_YAML, &[], |state| {
        state.with_sign_in_rules(tumult_auth::SignInRules::Demo)
    })
    .await
}

/// The test server of a daemon that read the connectors file `file`.
pub async fn spawn_server_with_connectors(file: tumult_api::ConnectorsFile) -> TestServer {
    let factory: tumult_ingest::runs::ExecutorFactory = Arc::new(|_env| Arc::new(SlowNoopExecutor));
    spawn(factory, ORG_YAML, &[], |state| state.with_connectors(file)).await
}

/// The test server without an autopilot policy. `definitions` are the
/// experiments its bindings let run.
pub async fn spawn_server_with_definitions(definitions: &[&str]) -> TestServer {
    spawn(
        Arc::new(|_env| Arc::new(SlowNoopExecutor)),
        ORG_YAML,
        definitions,
        |state| state,
    )
    .await
}

/// The test server with the autopilot policy `policy_toml`, so a tier T3
/// approval runs the gate. `definitions` are the experiments its policy
/// lets run.
pub async fn spawn_server_with_autopilot_policy(
    policy_toml: &str,
    definitions: &[&str],
) -> TestServer {
    let policy = Arc::new(tumult_autopilot::LoadedPolicy::parse(policy_toml).unwrap());
    spawn(
        Arc::new(|_env| Arc::new(SlowNoopExecutor)),
        ORG_YAML,
        definitions,
        move |state| state.with_autopilot_policy(Some(policy)),
    )
    .await
}

/// The test server of a daemon that is told to use an autopilot policy
/// that did not load.
pub async fn spawn_server_with_a_broken_autopilot_policy() -> TestServer {
    spawn(
        Arc::new(|_env| Arc::new(SlowNoopExecutor)),
        ORG_YAML,
        &[],
        tumult_api::ApiState::with_broken_autopilot_policy,
    )
    .await
}

/// The test server of a daemon whose runs read the values of its host
/// that the tool policy of `sources` lists.
pub async fn spawn_server_reading(sources: tumult_ingest::runs::ServerSources) -> TestServer {
    spawn_with_sources(
        Arc::new(|_env| Arc::new(SlowNoopExecutor)),
        ORG_YAML,
        &[],
        |state| state,
        sources,
    )
    .await
}

/// The test server with the executor, the check and the sources of the
/// daemon, under the tool policy file `policy_file`, read again for each
/// run. A plan is tier T3 there: no binding names it.
pub async fn spawn_server_under_the_policy_file(policy_file: PathBuf) -> TestServer {
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(policy_file),
    };
    let (for_steps, for_check) = (reader.clone(), reader.clone());
    spawn_checking(
        Arc::new(move |env| tumult_exec::for_service(&for_steps, env)),
        ORG_YAML,
        &[],
        |state| state,
        Arc::new(move || tumult_exec::take_policy(&reader)),
        Arc::new(move |experiment, vars| {
            let policy = tumult_exec::take_policy(&for_check)?;
            tumult_exec::check::check_under(experiment, vars, &policy, |_| ())
                .map_err(|e| e.to_string())
        }),
    )
    .await
}

async fn spawn(
    factory: tumult_ingest::runs::ExecutorFactory,
    org_yaml: &str,
    definitions: &[&str],
    tune: impl FnOnce(tumult_api::ApiState) -> tumult_api::ApiState,
) -> TestServer {
    let sources = tumult_ingest::runs::no_server_sources();
    spawn_with_sources(factory, org_yaml, definitions, tune, sources).await
}

async fn spawn_with_sources(
    factory: tumult_ingest::runs::ExecutorFactory,
    org_yaml: &str,
    definitions: &[&str],
    tune: impl FnOnce(tumult_api::ApiState) -> tumult_api::ApiState,
    sources: tumult_ingest::runs::ServerSources,
) -> TestServer {
    let check = tumult_ingest::runs::definition_check();
    spawn_checking(factory, org_yaml, definitions, tune, sources, check).await
}

async fn spawn_checking(
    factory: tumult_ingest::runs::ExecutorFactory,
    org_yaml: &str,
    definitions: &[&str],
    tune: impl FnOnce(tumult_api::ApiState) -> tumult_api::ApiState,
    sources: tumult_ingest::runs::ServerSources,
    check: tumult_ingest::runs::RunCheck,
) -> TestServer {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("k.duckdb");
    let reports_dir = tmp.path().join("reports");
    std::fs::create_dir_all(&reports_dir).unwrap();
    std::fs::write(
        reports_dir.join("2026-01-01T00-00_digest.html"),
        "<html>digest</html>",
    )
    .unwrap();
    let pass_log_ts = seed(&db_path);
    // Explicit operator-owned bindings for the reviewed harmless test fixtures.
    // No wildcard policy: changing target variables requires another fingerprint.
    let mut bindings = Vec::new();
    for toon in [
        RUN_TOON,
        STOP_TOON,
        crate::scopes::SCOPE_TOON,
        crate::schedules::DEF_TOON,
        crate::gamedays::EXP_A,
        crate::gamedays::EXP_B,
        crate::runs::PROBE_ONLY_TOON,
        &crate::request_keys::AGENT_TOON,
    ]
    .iter()
    .chain(definitions)
    {
        let (experiment, injected) = tumult_ingest::prepare_run(
            toon,
            &Default::default(),
            &tumult_ingest::runs::no_server_sources(),
        )
        .unwrap();
        let hash = tumult_ingest::execution_policy::execution_hash(&experiment, &injected).unwrap();
        for env in ["dev", "staging", "prod", "production"] {
            bindings.push(serde_json::json!({"sha256":hash,"env":env,"target":null}));
        }
    }
    std::fs::write(
        db_path.with_extension("execution-bindings.json"),
        serde_json::to_vec(&bindings).unwrap(),
    )
    .unwrap();

    let metrics_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../metrics")
        .canonicalize()
        .unwrap();
    // An LLM client pointing at a closed port: connection refused, which the
    // ask endpoint must surface as `{configured: false}`.
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    // A real single-writer channel so manual-evidence and run endpoints work,
    // plus a real bounded run queue over a slow noop executor (HTTP tests can
    // catch a run mid-method for the e-stop endpoint).
    let ingest = tumult_ingest::IngestWriter::spawn(Store::at(&db_path).writer().unwrap(), 16).0;
    let run_queue = tumult_ingest::RunQueue::spawn_serving(
        ingest.clone(),
        db_path.clone(),
        tumult_ingest::RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: std::time::Duration::from_secs(3600),
        },
        factory,
        check,
        sources,
    );
    let state = tumult_api::ApiState::new(
        db_path.clone(),
        metrics_dir,
        reports_dir.clone(),
        llm,
        tumult_compliance::OrgTree::from_yaml(org_yaml).unwrap(),
        Some(ingest.clone()),
        Some(run_queue.clone()),
        None,
        false,
    );
    let starmap_ahead_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let ahead = Arc::clone(&starmap_ahead_ms);
    // The Star Map cache's time passes only when a test moves it, however
    // slowly the test runs: the real clock would age an entry past the
    // refresh floor on a loaded host.
    let started = std::time::Instant::now();
    let state = state.with_starmap_clock(Arc::new(move || {
        let ahead = ahead.load(std::sync::atomic::Ordering::SeqCst);
        started + std::time::Duration::from_millis(ahead)
    }));
    // Nothing says where this daemon runs, unless the test does.
    let state = tune(state.with_own_environment(None));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, tumult_api::router(state))
            .await
            .unwrap();
    });
    TestServer {
        base: format!("http://{addr}"),
        _tmp: tmp,
        reports_dir,
        pass_log_ts,
        db_path,
        ingest,
        runs: run_queue,
        starmap_ahead_ms,
    }
}

pub async fn get(base: &str, path: &str) -> (u16, Value) {
    let resp = reqwest::get(format!("{base}{path}")).await.unwrap();
    let status = resp.status().as_u16();
    let body: Value = resp.json().await.unwrap();
    (status, body)
}

/// When the Star Map the server answers with was assembled. Two equal
/// answers came from one cached response.
pub async fn starmap_as_of(base: &str) -> Value {
    let (status, body) = get(base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    body["as_of_ns"].clone()
}

/// GET with request headers; returns the status, the response headers and
/// the raw body (a `304` has none).
pub async fn get_with(
    base: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, reqwest::header::HeaderMap, String) {
    let mut request = reqwest::Client::new().get(format!("{base}{path}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let found = resp.headers().clone();
    (status, found, resp.text().await.unwrap())
}

/// Create a user directly through the writer channel; returns the user id.
/// (Fixtures go straight to the store; the API's own user endpoints are
/// exercised separately.)
pub async fn add_user(
    srv: &TestServer,
    username: &str,
    password: &str,
    role: &str,
    must_change: bool,
) -> String {
    let hash = tumult_auth::hash_password(password).unwrap();
    let row = tumult_lake::UserRow {
        id: format!("u-{username}"),
        username: username.into(),
        password_hash: hash,
        role: role.into(),
        must_change,
        disabled: false,
        created_at_ns: now_ns(),
    };
    let id = row.id.clone();
    exec_write(srv, move |w| w.create_user(&row).map_err(|e| e.to_string())).await;
    id
}

/// Mint a `kro_` token for a user directly in the store; returns the
/// plaintext token.
pub async fn add_token(srv: &TestServer, user_id: &str, name: &str) -> (String, String) {
    let token = tumult_auth::new_token();
    let row = tumult_lake::TokenRow {
        id: format!("t-{name}"),
        user_id: user_id.into(),
        name: name.into(),
        token_hash: tumult_auth::sha256_hex(&token),
        created_at_ns: now_ns(),
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: tumult_lake::TOKEN_FOR_API.into(),
        environment: None,
    };
    let hash = row.token_hash.clone();
    exec_write(srv, move |w| {
        w.create_token(&row).map_err(|e| e.to_string())
    })
    .await;
    (token, hash)
}

/// POST a JSON body with a `kro_` bearer token; returns (status, body).
pub async fn post_auth(base: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

/// GET with a `kro_` bearer token; returns (status, body).
pub async fn get_auth(base: &str, path: &str, token: &str) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .get(format!("{base}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

/// Create a user with the given role and env scopes and mint a `kro_` token
/// for it; returns the plaintext token (fixtures go straight to the store).
pub async fn add_scoped_token(
    srv: &TestServer,
    username: &str,
    role: &str,
    scopes: &[&str],
) -> String {
    let user_id = add_user(srv, username, &format!("{username}-password"), role, false).await;
    let owned: Vec<String> = scopes.iter().map(|s| (*s).to_string()).collect();
    let uid = user_id.clone();
    exec_write(srv, move |w| {
        w.set_user_env_scopes(&uid, &owned)
            .map_err(|e| e.to_string())
    })
    .await;
    let (token, _) = add_token(srv, &user_id, username).await;
    token
}
