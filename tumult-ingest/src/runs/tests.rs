use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tumult_core::runner::{ActivityExecutor, ActivityOutcome, NotEnded};
use tumult_core::types::{Activity, Experiment};
use tumult_lake::{rollback_status, run_state, NewRun, RegisteredDefinition, Store};
use tumult_test_utils::EnvGuard;

use super::worker::{
    claim, complete_or_cleanup, marking_the_method, process, sweep_expired_approvals,
};
use super::*;
use crate::IngestWriter;

/// Three method steps plus one rollback, native providers (the test
/// executor intercepts everything regardless of provider).
const TEST_TOON: &str = r#"
title: queue test experiment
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

/// Records executed activity names; each execution sleeps `delay`.
struct RecordingExecutor {
    executed: Arc<Mutex<Vec<String>>>,
    delay: Duration,
}
impl ActivityExecutor for RecordingExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.executed.lock().unwrap().push(activity.name.clone());
        // sleep: stands in for the time the activity takes to run
        std::thread::sleep(self.delay);
        ActivityOutcome {
            success: true,
            output: Some("ok".into()),
            error: None,
            duration_ms: 0,
        }
    }
}

fn recording_factory(executed: &Arc<Mutex<Vec<String>>>, delay: Duration) -> ExecutorFactory {
    let executed = Arc::clone(executed);
    Arc::new(move |_| {
        Arc::new(RecordingExecutor {
            executed: Arc::clone(&executed),
            delay,
        })
    })
}

/// A [`RecordingExecutor`] under the tool policy `policy`.
struct ListingExecutor {
    inner: RecordingExecutor,
    policy: Arc<tumult_core::tool_policy::ToolPolicy>,
}
impl ActivityExecutor for ListingExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.inner.execute(activity)
    }

    fn tool_policy(&self) -> Arc<tumult_core::tool_policy::ToolPolicy> {
        Arc::clone(&self.policy)
    }
}

/// Holds the first matching activity until the test releases it. Dropping the
/// sender on a test failure unblocks the receiver with an explicit error.
struct GatedRecordingExecutor {
    inner: RecordingExecutor,
    activity: &'static str,
    started: Arc<tokio::sync::Notify>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl ActivityExecutor for GatedRecordingExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let outcome = self.inner.execute(activity);
        if activity.name == self.activity {
            let release = self.release.lock().unwrap().take();
            if let Some(release) = release {
                self.started.notify_one();
                release.recv().expect("test must release the activity");
            }
        }
        outcome
    }
}

struct ActivityGate {
    started: Arc<tokio::sync::Notify>,
    release: std::sync::mpsc::Sender<()>,
}

impl ActivityGate {
    async fn wait(&self) {
        // A minute: a traced run under coverage is slow to get here.
        tokio::time::timeout(Duration::from_secs(60), self.started.notified())
            .await
            .expect("run must enter the gated activity");
    }

    fn release(self) {
        self.release.send(()).unwrap();
    }
}

fn gated_recording_factory(
    executed: &Arc<Mutex<Vec<String>>>,
    activity: &'static str,
) -> (ExecutorFactory, ActivityGate) {
    let started = Arc::new(tokio::sync::Notify::new());
    let (release, receiver) = std::sync::mpsc::channel();
    let executor = Arc::new(GatedRecordingExecutor {
        inner: RecordingExecutor {
            executed: Arc::clone(executed),
            delay: Duration::ZERO,
        },
        activity,
        started: Arc::clone(&started),
        release: Mutex::new(Some(receiver)),
    });
    let factory: ExecutorFactory = Arc::new(move |_| executor.clone());
    (factory, ActivityGate { started, release })
}

struct Fixture {
    _tmp: tempfile::TempDir,
    db_path: PathBuf,
    ingest: IngestWriter,
    executed: Arc<Mutex<Vec<String>>>,
}

async fn fixture() -> Fixture {
    fixture_for(TEST_TOON).await
}

/// A queue fixture whose registered, bound definition is `toon`.
async fn fixture_for(toon: &'static str) -> Fixture {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kronika.duckdb");
    let store = Store::open(&db_path).unwrap();
    let (experiment, injected) = prepare_run(toon, &HashMap::new(), &no_server_sources()).unwrap();
    let fingerprint = crate::execution_policy::execution_hash(&experiment, &injected).unwrap();
    let bindings: Vec<_> = ["dev", "staging", "prod", "production"]
        .iter()
        .map(|env| serde_json::json!({"sha256": fingerprint, "env": env, "target": null}))
        .collect();
    std::fs::write(
        db_path.with_extension("execution-bindings.json"),
        serde_json::to_vec(&bindings).unwrap(),
    )
    .unwrap();

    // As the daemon does: a writer that is rebuilt after a fatal error.
    let (ingest, _task) =
        IngestWriter::spawn_reconnect(store.writer().unwrap(), db_path.clone(), 64);
    let executed = Arc::new(Mutex::new(Vec::new()));
    // The registry write rides the same channel as production.
    exec_write(&ingest, move |writer| {
        writer
            .register_definition(&RegisteredDefinition {
                id: "reg-1".into(),
                name: "queue test experiment".into(),
                definition_toon: toon.into(),
                content_hash: "hash-1".into(),
                registered_at_ns: 1,
                registered_by: Some("test".into()),
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    Fixture {
        _tmp: tmp,
        db_path,
        ingest,
        executed,
    }
}

fn request() -> RunRequest {
    RunRequest {
        registry_id: "reg-1".into(),
        definition_toon: TEST_TOON.into(),
        vars: HashMap::new(),
        env: "dev".into(),
        env_stated: true,
        target: None,
    }
}

/// Record an approval decision directly on the store (the API handler's
/// write, minus the HTTP layer).
async fn approve(fx: &Fixture, run_id: &str, approver: &str) {
    let id = run_id.to_string();
    let who = approver.to_string();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_approval_decision(&tumult_lake::ApprovalDecision {
                run_id: id,
                approver: who,
                decision: tumult_lake::approvals::decision::APPROVED.into(),
                note: None,
                decided_at_ns: now_ns(),
                outside_production: false,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
}

/// Poll the run's state until `want` or timeout (5s).
async fn await_state(fx: &Fixture, run_id: &str, want: &str) -> String {
    for _ in 0..100 {
        if let Some(state) = read_run_state(&fx.db_path, run_id) {
            if state == want {
                return state;
            }
        }
        // sleep: poll interval, the loop gives up after 100 attempts
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("run {run_id} never reached state {want}");
}

async fn await_terminal(fx: &Fixture, run_id: &str) -> String {
    for _ in 0..100 {
        if let Some(state) = read_run_state(&fx.db_path, run_id) {
            if run_state::TERMINAL.contains(&state.as_str()) {
                return state;
            }
        }
        // sleep: poll interval, the loop gives up after 100 attempts
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("run {run_id} never reached a terminal state");
}

/// What an approval binds: the pin `pin` under the number `binding`.
fn bound(pin: &str, binding: i64) -> tumult_lake::BoundTo {
    tumult_lake::BoundTo {
        pin: pin.into(),
        binding,
    }
}

/// Wait until the audit trail of the run `run_id` has `event`.
async fn await_event(fx: &Fixture, run_id: &str, event: &str) {
    for _ in 0..400 {
        if audit_events(fx, run_id).contains(&event.to_string()) {
            return;
        }
        // sleep: poll interval while the worker looks at the run
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{run_id} has no {event}: {:?}", audit_events(fx, run_id));
}

fn run_row(fx: &Fixture, run_id: &str) -> serde_json::Value {
    Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_get(run_id)
        .unwrap()
        .unwrap()
}

fn audit_events(fx: &Fixture, run_id: &str) -> Vec<String> {
    Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail(run_id)
        .unwrap()
        .iter()
        .filter_map(|e| e["event"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn run_executes_to_passed_and_ingests_journal() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );

    let run_id = queue
        .request_gated(
            request(),
            crate::approvals::Tier::T1,
            Some("tester".to_string()),
        )
        .await
        .unwrap();
    approve(&fx, &run_id, "reviewer").await;
    queue.dispatch_approved(&run_id).await.unwrap();
    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);

    let run = run_row(&fx, &run_id);
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::NOT_NEEDED)
    );
    // The request audit event carries the requesting actor; the
    // system-driven transitions (started, passed) carry none.
    let trail = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail(&run_id)
        .unwrap();
    let by_event = |e: &str| trail.iter().find(|r| r["event"] == e).unwrap();
    assert_eq!(by_event("requested")["actor"], serde_json::json!("tester"));
    assert!(by_event("passed")["actor"].is_null());
    let experiment_id = run["experiment_id"].as_str().unwrap();
    assert!(!experiment_id.is_empty());
    assert_eq!(
        fx.executed.lock().unwrap().as_slice(),
        ["action-1", "action-2", "action-3"]
    );
    // The journal landed in the analytics tables via the same writer.
    let rows = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT experiment_id, status FROM experiments")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["experiment_id"], serde_json::json!(experiment_id));
}

#[tokio::test]
async fn enqueue_rejects_beyond_queue_depth() {
    let fx = fixture().await;
    let (factory, gate) = gated_recording_factory(&fx.executed, "action-1");
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 1,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
    );

    let r1 = queue.enqueue(request(), None).await.unwrap();
    gate.wait().await;
    await_state(&fx, &r1, run_state::RUNNING).await;
    // r2 takes the only waiting permit; r3 must be rejected, not queued.
    let r2 = queue.enqueue(request(), None).await.unwrap();
    assert!(matches!(
        queue.enqueue(request(), None).await,
        Err(EnqueueError::Full)
    ));

    // Only the two accepted runs were persisted.
    let runs = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .runs(None, 10)
        .unwrap();
    assert_eq!(runs.len(), 2);

    gate.release();
    assert_eq!(await_terminal(&fx, &r1).await, run_state::PASSED);
    assert_eq!(await_terminal(&fx, &r2).await, run_state::PASSED);
}

#[tokio::test]
async fn stop_mid_method_runs_rollback_and_aborts() {
    let fx = fixture().await;
    let (factory, gate) = gated_recording_factory(&fx.executed, "action-2");
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
    );

    let run_id = queue.enqueue(request(), None).await.unwrap();
    // The first activity completed and the second cannot return before stop.
    gate.wait().await;
    queue.stop(&run_id, Some("tester")).await.unwrap();
    gate.release();
    assert_eq!(await_terminal(&fx, &run_id).await, run_state::ABORTED);

    let events = audit_events(&fx, &run_id);
    assert!(events.contains(&"stop_requested".to_string()), "{events:?}");
    // The stop_requested audit event carries the requesting actor.
    let trail = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail(&run_id)
        .unwrap();
    let stop_event = trail
        .iter()
        .find(|r| r["event"] == "stop_requested")
        .unwrap();
    assert_eq!(stop_event["actor"], serde_json::json!("tester"));
    // The e-stop unwound the active fault via the rollback path.
    let executed = fx.executed.lock().unwrap();
    assert!(executed.contains(&"rollback-1".to_string()), "{executed:?}");
    // …and never ran the final method step.
    assert!(!executed.contains(&"action-3".to_string()), "{executed:?}");
    let run = run_row(&fx, &run_id);
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::COMPLETED)
    );
}

#[tokio::test]
async fn stop_queued_run_cancels_before_start() {
    let fx = fixture().await;
    let (factory, gate) = gated_recording_factory(&fx.executed, "action-1");
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
    );

    let r1 = queue.enqueue(request(), None).await.unwrap();
    gate.wait().await;
    await_state(&fx, &r1, run_state::RUNNING).await;
    let r2 = queue.enqueue(request(), None).await.unwrap();
    // What a daemon that is told to stop waits for: not a run that waits for
    // a person, which a restart keeps.
    let asked = queue
        .request_gated(request(), crate::approvals::Tier::T3, None)
        .await
        .unwrap();
    assert_eq!(queue.unfinished().unwrap(), [r1.clone(), r2.clone()]);
    queue.stop(&r2, None).await.unwrap();
    assert_eq!(queue.unfinished().unwrap(), std::slice::from_ref(&r1));
    gate.release();

    assert_eq!(await_terminal(&fx, &r2).await, run_state::ABORTED);
    let run = run_row(&fx, &r2);
    assert_eq!(run["error"], serde_json::json!("cancelled before start"));
    assert_eq!(await_terminal(&fx, &r1).await, run_state::PASSED);
    // r2 never executed anything: only r1's three method steps ran.
    assert_eq!(fx.executed.lock().unwrap().len(), 3);
    assert!(queue.unfinished().unwrap().is_empty());
    assert_eq!(run_row(&fx, &asked)["state"], run_state::PENDING_APPROVAL);
}

#[tokio::test]
async fn stop_unknown_or_terminal_run_errors() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );
    assert!(matches!(
        queue.stop("nope", None).await,
        Err(StopError::NotFound)
    ));

    let run_id = queue.enqueue(request(), None).await.unwrap();
    await_terminal(&fx, &run_id).await;
    assert!(matches!(
        queue.stop(&run_id, None).await,
        Err(StopError::Terminal(_))
    ));
}

#[tokio::test]
async fn orphan_reconciliation_rolls_back_and_audits() {
    let fx = fixture().await;
    // Simulate a crash: a run left `running` by a dead process.
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-orphan".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .mark_run_started("run-orphan", None)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    let count = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();
    assert_eq!(count, 1);

    let run = run_row(&fx, "run-orphan");
    assert_eq!(run["state"], serde_json::json!(run_state::ABORTED));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::COMPLETED)
    );
    // Only the rollback executed — the orphaned method never re-ran.
    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["rollback-1"]);
    let events = audit_events(&fx, "run-orphan");
    for want in ["orphan_detected", "rollback_started", "rollback_completed"] {
        assert!(events.contains(&want.to_string()), "{events:?}");
    }
}

/// The daemon was upgraded while a run of 3.1.1 was under way, and this
/// version refuses to start its text again. The fault is undone all the same.
#[tokio::test]
async fn an_orphan_whose_text_this_version_refuses_is_rolled_back() {
    let fx = fixture().await;
    let stored = TEST_TOON.replacen(
        "      function: noop\n",
        "      function: noop\n      arguments:\n        size: 1.\n",
        1,
    );
    let refused = tumult_core::engine::parse_experiment(&stored).unwrap_err();
    assert!(refused.to_string().contains("used 1 for"), "{refused}");
    exec_write(&fx.ingest, move |writer| {
        writer
            .register_definition(&RegisteredDefinition {
                id: "reg-old".into(),
                name: "a plan of 3.1.1".into(),
                definition_toon: stored,
                content_hash: "hash-old".into(),
                registered_at_ns: 1,
                registered_by: None,
            })
            .and_then(|_| {
                writer.insert_run(&NewRun {
                    id: "run-old".into(),
                    registry_id: "reg-old".into(),
                    params_json: None,
                    queued_at_ns: 1,
                    actor: None,
                })
            })
            .and_then(|()| writer.mark_run_started("run-old", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["rollback-1"]);
    let run = run_row(&fx, "run-old");
    assert_eq!(run["rollback_status"], rollback_status::COMPLETED, "{run}");
}

#[tokio::test]
async fn orphan_never_started_aborts_without_rollback() {
    let fx = fixture().await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-queued".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    let count = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();
    assert_eq!(count, 1);

    let run = run_row(&fx, "run-queued");
    assert_eq!(run["state"], serde_json::json!(run_state::ABORTED));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::NOT_NEEDED)
    );
    assert!(fx.executed.lock().unwrap().is_empty());
    let events = audit_events(&fx, "run-queued");
    assert!(events.contains(&"orphan_detected".to_string()));
    assert!(!events.contains(&"rollback_started".to_string()));
}

#[tokio::test]
async fn orphan_reconciliation_leaves_gameday_campaign_parents_untouched() {
    let fx = fixture().await;
    // A gameday definition plus its campaign parent left `running` by a dead
    // process: the parent owns no fault execution, so the orphan sweep must
    // not touch it — the gameday supervisor resumes it on its next tick.
    exec_write(&fx.ingest, move |writer| {
        writer
            .register_gameday_definition(&RegisteredDefinition {
                id: "reg-gameday".into(),
                name: "smoke campaign".into(),
                definition_toon: "{}".into(),
                content_hash: "hash-gameday".into(),
                registered_at_ns: 1,
                registered_by: Some("test".into()),
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-campaign".into(),
                registry_id: "reg-gameday".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .mark_run_started("run-campaign", None)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    let count = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();
    assert_eq!(count, 0);

    // Untouched: still running, no rollback executed, no orphan audit event.
    let run = run_row(&fx, "run-campaign");
    assert_eq!(run["state"], serde_json::json!(run_state::RUNNING));
    assert!(fx.executed.lock().unwrap().is_empty());
    let events = audit_events(&fx, "run-campaign");
    assert!(
        !events.contains(&"orphan_detected".to_string()),
        "{events:?}"
    );
    assert!(
        !events.contains(&"rollback_started".to_string()),
        "{events:?}"
    );
}

/// Insert a gated run directly on the store (bypassing `request_gated`'s
/// clock so TTL edge cases can be tested).
async fn insert_gated(fx: &Fixture, run_id: &str, expires_at_ns: i64) {
    insert_gated_with(fx, run_id, expires_at_ns, "T1", 1).await;
}

/// [`insert_gated`] in the tier `tier` and with the quorum `quorum` in its
/// request: versions before 3.1.2 stored two for tier T3.
async fn insert_gated_with(
    fx: &Fixture,
    run_id: &str,
    expires_at_ns: i64,
    tier: &'static str,
    quorum: i64,
) {
    let id = run_id.to_string();
    let (experiment, injected) =
        prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let hash = crate::execution_policy::execution_hash(&experiment, &injected).unwrap();
    let context =
        serde_json::json!({"env": "dev", "target": null, "execution_hash": hash}).to_string();
    exec_write(&fx.ingest, move |writer| {
        let params = std::collections::BTreeMap::new();
        writer
            .insert_gated_run_with_context(
                &NewRun {
                    id: id.clone(),
                    registry_id: "reg-1".into(),
                    params_json: None,
                    queued_at_ns: now_ns(),
                    actor: Some("alice".into()),
                },
                &tumult_lake::ApprovalRequest {
                    run_id: id.clone(),
                    tier: tier.into(),
                    pin_hash: tumult_lake::approval_pin(&tumult_lake::CanonicalPin {
                        definition_toon: TEST_TOON,
                        params: &params,
                        env: "dev",
                        target: None,
                        tools: None,
                    }),
                    env: "dev".into(),
                    target: None,
                    quorum_required: quorum,
                    requested_by: "alice".into(),
                    requested_at_ns: now_ns(),
                    expires_at_ns,
                    tools: None,
                },
                Some("test gated run"),
                Some(&context),
            )
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
}

fn shared(fx: &Fixture) -> Shared {
    Shared {
        own_environment: std::sync::RwLock::new(None),
        effects: std::sync::RwLock::new(Some(crate::test_effects::by_the_label())),
        db_path: fx.db_path.clone(),
        ingest: fx.ingest.clone(),
        tokens: Mutex::new(HashMap::new()),
        check: queue::definition_check(),
        shutdown: CancellationToken::new(),
        sources: no_server_sources(),
        factory: recording_factory(&fx.executed, Duration::ZERO),
    }
}

#[tokio::test]
async fn gated_run_waits_for_one_approval_then_executes_once() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );

    let run_id = queue
        .request_gated(request(), crate::approvals::Tier::T3, Some("alice".into()))
        .await
        .unwrap();
    assert_eq!(
        read_run_state(&fx.db_path, &run_id).as_deref(),
        Some(run_state::PENDING_APPROVAL)
    );
    assert!(fx.executed.lock().unwrap().is_empty());

    // No approval yet: the run waits.
    let err = queue.dispatch_approved(&run_id).await.unwrap_err();
    assert!(
        matches!(&err, DispatchError::Approval(r) if r == "no one approved this run yet"),
        "{err:?}"
    );
    assert_eq!(
        read_run_state(&fx.db_path, &run_id).as_deref(),
        Some(run_state::PENDING_APPROVAL)
    );

    // One approval starts it, tier T3 as any other.
    approve(&fx, &run_id, "bob").await;
    queue.dispatch_approved(&run_id).await.unwrap();
    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
    assert_eq!(
        fx.executed.lock().unwrap().as_slice(),
        ["action-1", "action-2", "action-3"]
    );

    // Single-use: the approval was consumed by the dispatch; the run is
    // no longer pending, so a second dispatch is refused.
    assert!(matches!(
        queue.dispatch_approved(&run_id).await,
        Err(DispatchError::NotPending)
    ));
    let req = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .approval_request(&run_id)
        .unwrap()
        .unwrap();
    assert!(req["consumed_at_ns"].is_number(), "{req}");
    assert_eq!(req["quorum_required"], serde_json::json!(1));

    let events = audit_events(&fx, &run_id);
    for want in ["requested", "dispatch_queued", "consumed"] {
        assert!(events.contains(&want.to_string()), "{events:?}");
    }
    // The full trail verifies against the hash chain.
    assert!(Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .verify_run_audit_chain(&run_id)
        .unwrap());
}

/// A lake of an older version keeps requests that ask for two approvals.
#[tokio::test]
async fn one_approval_releases_a_request_that_was_stored_with_a_quorum_of_two() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );
    insert_gated_with(&fx, "run-old", now_ns() + 3_600_000_000_000, "T3", 2).await;
    approve(&fx, "run-old", "bob").await;

    queue.dispatch_approved("run-old").await.unwrap();

    assert_eq!(await_terminal(&fx, "run-old").await, run_state::PASSED);
    let request = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .approval_request("run-old")
        .unwrap()
        .unwrap();
    assert_eq!(
        request["quorum_required"],
        serde_json::json!(2),
        "the request keeps what it was stored with"
    );
}

/// The definition the worker is handed is not the one the approval binds:
/// the run waits for a new approval of the plan as it is.
#[tokio::test]
async fn a_plan_that_changed_after_the_approval_voids_it_at_the_worker() {
    let fx = fixture().await;
    insert_gated(&fx, "run-tampered", now_ns() + 3_600_000_000_000).await;
    approve(&fx, "run-tampered", "bob").await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .set_run_state("run-tampered", run_state::QUEUED)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let old_pin = approval_row(&fx, "run-tampered")["pin_hash"].clone();
    let item = WorkItem {
        run_id: "run-tampered".into(),
        request: RunRequest {
            definition_toon: TEST_TOON.replace("title:", "description: edited\ntitle:"),
            ..request()
        },
        approval: old_pin.as_str().map(|pin| bound(pin, 1)),
        _permit: Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap(),
    };
    let factory = recording_factory(&fx.executed, Duration::from_millis(5));

    process(item, &shared(&fx), &factory).await;

    let run = run_row(&fx, "run-tampered");
    assert_eq!(run["state"], run_state::PENDING_APPROVAL, "{run}");
    assert!(run["started_at_ns"].is_null(), "{run}");
    let request = approval_row(&fx, "run-tampered");
    assert_ne!(request["pin_hash"], old_pin);
    assert_eq!(request["tier"], "T3", "an unbound plan is tier T3");
    let events = audit_events(&fx, "run-tampered");
    assert!(
        events.contains(&"approval_voided".to_string()),
        "{events:?}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

/// The approval request of the run `run_id`.
fn approval_row(fx: &Fixture, run_id: &str) -> serde_json::Value {
    Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .approval_request(run_id)
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn expired_approval_refuses_dispatch_and_sweeps_terminal() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );

    // TTL already lapsed at request time.
    insert_gated(&fx, "run-stale", now_ns() - 1).await;
    approve(&fx, "run-stale", "bob").await;
    let err = queue.dispatch_approved("run-stale").await.unwrap_err();
    assert!(
        matches!(&err, DispatchError::Approval(r) if r.contains("expired")),
        "{err:?}"
    );

    // The sweeper flips it terminal.
    sweep_expired_approvals(&shared(&fx)).await;
    let run = run_row(&fx, "run-stale");
    assert_eq!(run["state"], serde_json::json!(run_state::EXPIRED));
    let events = audit_events(&fx, "run-stale");
    assert!(events.contains(&"expired".to_string()), "{events:?}");
    assert!(fx.executed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn break_glass_bypasses_the_approval_and_the_ttl_but_not_the_pin() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );

    // Expired, zero approvals — but overridden by break-glass.
    insert_gated(&fx, "run-override", now_ns() - 1).await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .mark_break_glass("run-override", "admin", "prod down; restore now")
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    queue.dispatch_approved("run-override").await.unwrap();
    assert_eq!(await_terminal(&fx, "run-override").await, run_state::PASSED);
    assert_eq!(fx.executed.lock().unwrap().len(), 3);
}

#[test]
fn prepare_run_reports_the_failing_stage() {
    // Unparseable TOON fails at the parse stage.
    let err = prepare_run("{{{ not toon", &HashMap::new(), &no_server_sources()).unwrap_err();
    assert!(err.starts_with("parse:"), "{err}");

    // Parseable but invalid: an unsupported experiment version fails
    // validation, not parsing.
    let err = prepare_run("title: bad version\nversion: v2\nmethod[1]:\n  - name: a\n    activity_type: action\n    provider:\n      type: native\n      plugin: t\n      function: f\n", &HashMap::new(), &no_server_sources()).unwrap_err();
    assert!(err.starts_with("validate:"), "{err}");
}

#[test]
fn prepare_run_resolves_template_vars_into_the_definition() {
    let toon = r#"
title: kill ${svc}
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
"#;
    let vars = HashMap::from([("svc".to_string(), "billing".to_string())]);
    let (experiment, _env) = prepare_run(toon, &vars, &no_server_sources()).unwrap();
    assert_eq!(experiment.title, "kill billing");

    // Resolving with the wrong var set fails at the template stage,
    // naming the placeholder that has no value.
    let vars = HashMap::from([("other".to_string(), "x".to_string())]);
    let err = prepare_run(toon, &vars, &no_server_sources()).unwrap_err();
    assert!(err.starts_with("template:"), "{err}");
    assert!(err.contains("svc"), "{err}");
}

/// A value from a secret, from the environment of the daemon or from a
/// var of the caller never comes back in the error of a run the API
/// prepares.
#[test]
fn prepare_run_gives_no_filled_value_in_its_error() {
    const VALUE: &str = "([value-of-the-daemon";
    let mut env = EnvGuard::lock();
    env.set("INGEST_LAB_ZONE", VALUE);
    env.set("INGEST_LAB_TOKEN", VALUE);
    let sources = "configuration:\n  zone:\n    type: env\n    key: INGEST_LAB_ZONE\nsecrets:\n  \
                   vault:\n    token:\n      type: env\n      key: INGEST_LAB_TOKEN\n";
    let vars = HashMap::from([("svc".to_string(), VALUE.to_string())]);
    for placeholder in ["${secrets.vault.token}", "${config.zone}", "${svc}"] {
        for (version, kind, pattern) in [
            (placeholder, "action", "ok"),
            ("v1", placeholder, "ok"),
            ("v1", "probe", placeholder),
        ] {
            let toon = format!(
                "title: valued\nversion: \"{version}\"\n{sources}method[1]:\n  - name: a\n    \
                 activity_type: \"{kind}\"\n    provider:\n      type: native\n      plugin: \
                 test\n      function: noop\n    tolerance:\n      type: regex\n      pattern: \
                 \"{pattern}\"\n"
            );

            let err = prepare_run(&toon, &vars, &no_server_sources()).unwrap_err();

            assert!(!err.contains(VALUE), "{version} {kind} {pattern}: {err}");
        }
    }
}

/// The queue refuses the files `tumult run` and the MCP run tool refuse
/// on their written form, before any value is filled in: a placeholder
/// where the written form must already be valid is refused, even when the
/// filled value would make it valid. A placeholder that nothing fills is
/// left to the fill: a definition is registered before its run gives the
/// values.
#[test]
fn prepare_run_checks_the_written_form_before_the_fill() {
    let vars = HashMap::from([("v".to_string(), "v1".to_string())]);
    for (version, pattern) in [("${v}", "ok"), ("v1", "${v}")] {
        let toon = format!(
            "title: written\nversion: \"{version}\"\nmethod[1]:\n  - name: a\n    \
             activity_type: probe\n    provider:\n      type: native\n      plugin: test\n      \
             function: noop\n    tolerance:\n      type: regex\n      pattern: \"{pattern}\"\n"
        );
        let written = tumult_core::engine::parse_experiment(&toon).unwrap();
        assert!(
            tumult_core::engine::validate_experiment(&written).is_err(),
            "{version} {pattern}: the written form is refused by tumult run"
        );

        let err = prepare_run(&toon, &vars, &no_server_sources()).unwrap_err();

        assert!(err.starts_with("validate:"), "{version} {pattern}: {err}");
    }
    // The regulatory block of the written form is checked too.
    let regulatory = "title: dora\nregulatory:\n  frameworks[1]: DORA\n  requirements[1]:\n    \
                      - id: dora.art12.9\n      description: d\n      evidence: e\nmethod[1]:\n  \
                      - name: a\n    activity_type: action\n    provider:\n      type: native\n      \
                      plugin: test\n      function: noop\n";
    let err = prepare_run(regulatory, &HashMap::new(), &no_server_sources()).unwrap_err();
    assert!(err.starts_with("validate:"), "{err}");
    assert!(err.contains("'dora.art12.9'"), "{err}");
}

/// A definition valid as written and not valid once its values are
/// filled in is refused by the check of the filled plan.
#[test]
fn prepare_run_checks_the_filled_plan_too() {
    let toon = "title: filled\nnfr[2]:\n  - id: \"${a}\"\n    kind: error_rate\n    metric: \
                during.error_rate\n    operator: lte\n    threshold: 0.5\n  - id: x\n    kind: \
                error_rate\n    metric: during.error_rate\n    operator: lte\n    threshold: 0.5\n\
                method[1]:\n  - name: a\n    activity_type: action\n    provider:\n      type: \
                native\n      plugin: test\n      function: noop\n";
    let written = tumult_core::engine::parse_experiment(toon).unwrap();
    assert!(tumult_core::engine::validate_experiment(&written).is_ok());
    let vars = HashMap::from([("a".to_string(), "x".to_string())]);

    let err = prepare_run(toon, &vars, &no_server_sources()).unwrap_err();

    assert!(err.starts_with("validate:"), "{err}");
}

#[test]
fn run_queue_config_reads_env_with_fallbacks() {
    let mut env = EnvGuard::lock();
    env.set("TUMULTD_RUN_CONCURRENCY", "7");
    env.set("TUMULTD_RUN_QUEUE_DEPTH", "notanumber");
    env.set("TUMULTD_APPROVAL_SWEEP_S", "0");
    let cfg = RunQueueConfig::from_env();
    assert_eq!(cfg.concurrency, 7);
    // Unparseable and zero values fall back to the defaults.
    assert_eq!(cfg.queue_depth, 32);
    assert_eq!(cfg.sweep_interval, Duration::from_secs(60));
    env.remove("TUMULTD_RUN_CONCURRENCY");
    env.remove("TUMULTD_RUN_QUEUE_DEPTH");
    env.remove("TUMULTD_APPROVAL_SWEEP_S");
    let cfg = RunQueueConfig::from_env();
    assert_eq!(cfg.concurrency, 2);
}

#[tokio::test]
async fn dispatch_is_refused_after_a_rejection() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );
    insert_gated(&fx, "run-no", now_ns() + 3_600_000_000_000).await;
    let id = "run-no".to_string();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_approval_decision(&tumult_lake::ApprovalDecision {
                run_id: id,
                approver: "bob".into(),
                decision: tumult_lake::approvals::decision::REJECTED.into(),
                note: Some("too risky".into()),
                decided_at_ns: now_ns(),
                outside_production: false,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let err = queue.dispatch_approved("run-no").await.unwrap_err();
    assert!(
        matches!(&err, DispatchError::Approval(r) if r.contains("rejected")),
        "{err:?}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn dispatch_is_refused_when_the_approval_was_already_consumed() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );
    insert_gated(&fx, "run-used", now_ns() + 3_600_000_000_000).await;
    approve(&fx, "run-used", "bob").await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .consume_approval("run-used", now_ns())
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let err = queue.dispatch_approved("run-used").await.unwrap_err();
    assert!(
        matches!(&err, DispatchError::Approval(r) if r.contains("consumed")),
        "{err:?}"
    );
}

#[tokio::test]
async fn dispatch_is_refused_when_the_approval_request_is_missing() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::from_millis(5)),
    );
    // A run in pending_approval with no approval row: an inconsistent
    // store must fail closed, never dispatch.
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-ghost".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: now_ns(),
                actor: None,
            })
            .and_then(|()| {
                writer.set_run_state_with(
                    "run-ghost",
                    run_state::PENDING_APPROVAL,
                    None,
                    None,
                    None,
                )
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let err = queue.dispatch_approved("run-ghost").await.unwrap_err();
    assert!(
        matches!(&err, DispatchError::Approval(r) if r.contains("no approval request")),
        "{err:?}"
    );
}

#[tokio::test]
async fn invalid_definition_fails_the_run_before_any_activity() {
    let error = error_before_any_activity("{{{ not toon").await;
    assert!(error.starts_with("parse:"), "{error}");
}

/// A run that waited through the upgrade: the approval binds the text, and
/// this version would give the step another value than 3.1.1.
#[tokio::test]
async fn a_stored_plan_that_3_1_1_read_otherwise_fails_before_any_activity() {
    let stored = "title: t\nmethod[1]:\n  - name: step\n    activity_type: action\n    \
                  provider:\n      type: native\n      plugin: tumult-hold\n      function: \
                  noop\n      arguments:\n        text: 1.\n";
    let reason = tumult_core::engine::parse_experiment(stored).unwrap_err();
    assert!(
        reason.to_string().contains("Tumult 3.1.1 used 1 for"),
        "{reason}"
    );
    let error = error_before_any_activity(stored).await;
    assert!(error.starts_with("parse:"), "{error}");
}

/// The error of a run of `definition`, which fails before a step starts.
async fn error_before_any_activity(definition: &str) -> String {
    let fx = fixture().await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-broken".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: now_ns(),
                actor: None,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let semaphore = Arc::new(Semaphore::new(1));
    let item = WorkItem {
        run_id: "run-broken".into(),
        request: RunRequest {
            registry_id: "reg-1".into(),
            definition_toon: definition.into(),
            vars: HashMap::new(),
            env: "dev".into(),
            env_stated: true,
            target: None,
        },
        approval: None,
        _permit: semaphore.try_acquire_owned().unwrap(),
    };
    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    process(item, &shared(&fx), &factory).await;

    let run = run_row(&fx, "run-broken");
    assert_eq!(run["state"], serde_json::json!(run_state::FAILED));
    assert!(fx.executed.lock().unwrap().is_empty());
    run["error"].as_str().unwrap().to_string()
}

/// Insert a queued run `id` of the test definition.
async fn insert_queued(fx: &Fixture, id: &'static str) {
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: id.into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: now_ns(),
                actor: None,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
}

/// The store fails while it claims the run. Here the commit is kept, but
/// the checkpoint after it cannot be written, so `DuckDB` stops the
/// database. The writer is rebuilt and the run is failed with the
/// reason: it does not wait for a restart of the daemon.
#[tokio::test]
async fn a_store_failure_at_claim_fails_the_run_with_its_reason() {
    let fx = fixture().await;
    insert_queued(&fx, "run-claim").await;
    // The next commit writes a checkpoint, and the checkpoint fails.
    exec_write(&fx.ingest, |writer| {
        writer
            .execute("SET debug_checkpoint_abort = 'before_header'", [])
            .and_then(|_| writer.execute("SET checkpoint_threshold = '1B'", []))
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let semaphore = Arc::new(Semaphore::new(1));
    let item = WorkItem {
        run_id: "run-claim".into(),
        request: request(),
        approval: None,
        _permit: semaphore.try_acquire_owned().unwrap(),
    };
    let factory = recording_factory(&fx.executed, Duration::ZERO);
    process(item, &shared(&fx), &factory).await;

    let run = run_row(&fx, "run-claim");
    assert_eq!(run["state"], serde_json::json!(run_state::FAILED), "{run}");
    let error = run["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with("run claim failed:") && error.contains("autocheckpoint failed"),
        "{run}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

/// A claim that the store refuses means that the run moved on, for
/// example a stop came first. The worker leaves that run as it is.
#[tokio::test]
async fn a_refused_claim_leaves_the_run_as_it_is() {
    let fx = fixture().await;
    insert_queued(&fx, "run-taken").await;
    assert!(claim(&fx.ingest, "run-taken").await);
    assert!(!claim(&fx.ingest, "run-taken").await);

    let run = run_row(&fx, "run-taken");
    assert_eq!(
        run["state"],
        serde_json::json!(run_state::VALIDATING),
        "{run}"
    );
    assert!(
        !audit_events(&fx, "run-taken").contains(&"execution_failed".to_string()),
        "{:?}",
        audit_events(&fx, "run-taken")
    );
}

#[tokio::test]
async fn consumed_approval_refuses_dispatch_at_the_worker() {
    let fx = fixture().await;
    // Correct pin, but the approval was already spent by an earlier
    // dispatch — the worker's last-moment re-check must refuse.
    insert_gated(&fx, "run-spent", now_ns() + 3_600_000_000_000).await;
    approve(&fx, "run-spent", "bob").await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .consume_approval("run-spent", now_ns())
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let params = std::collections::BTreeMap::new();
    let pin = tumult_lake::approval_pin(&tumult_lake::CanonicalPin {
        definition_toon: TEST_TOON,
        params: &params,
        env: "dev",
        target: None,
        tools: None,
    });
    let semaphore = Arc::new(Semaphore::new(1));
    let item = WorkItem {
        run_id: "run-spent".into(),
        request: request(),
        approval: Some(bound(&pin, 1)),
        _permit: semaphore.try_acquire_owned().unwrap(),
    };
    // The worker only picks up queued runs: mark it dispatched first.
    exec_write(&fx.ingest, move |writer| {
        writer
            .set_run_state_with(
                "run-spent",
                run_state::QUEUED,
                Some("dispatch_queued"),
                None,
                None,
            )
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    process(item, &shared(&fx), &factory).await;

    let run = run_row(&fx, "run-spent");
    assert_eq!(run["state"], serde_json::json!(run_state::FAILED));
    assert!(
        run["error"].as_str().unwrap().contains("single-use"),
        "{}",
        run["error"]
    );
    let events = audit_events(&fx, "run-spent");
    assert!(
        events.contains(&"dispatch_refused".to_string()),
        "{events:?}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn orphan_with_unparseable_definition_marks_rollback_pending() {
    let fx = fixture().await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .register_definition(&RegisteredDefinition {
                id: "reg-broken".into(),
                name: "broken".into(),
                definition_toon: "{{{ not toon".into(),
                content_hash: "h-broken".into(),
                registered_at_ns: 1,
                registered_by: None,
            })
            .and_then(|()| {
                writer.insert_run(&NewRun {
                    id: "run-corrupt".into(),
                    registry_id: "reg-broken".into(),
                    params_json: None,
                    queued_at_ns: 1,
                    actor: None,
                })
            })
            .and_then(|()| writer.mark_run_started("run-corrupt", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory = recording_factory(&fx.executed, Duration::from_millis(5));
    let count = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();
    assert_eq!(count, 1);

    let run = run_row(&fx, "run-corrupt");
    assert_eq!(run["state"], serde_json::json!(run_state::ROLLBACK_PENDING));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::FAILED)
    );
    assert!(
        run["error"].as_str().unwrap().contains("unparseable"),
        "{}",
        run["error"]
    );
    // The rollback attempt is audited as started; the parse failure is
    // recorded on the run row (the rollback_failed event only fires when
    // the rollback itself ran and failed).
    let events = audit_events(&fx, "run-corrupt");
    assert!(
        events.contains(&"rollback_started".to_string()),
        "{events:?}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

/// Every activity fails: the orphan rollback cannot complete.
struct FailingExecutor;
impl ActivityExecutor for FailingExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        ActivityOutcome {
            success: false,
            output: None,
            error: Some(format!("{} blew up", activity.name)),
            duration_ms: 0,
        }
    }
}

#[tokio::test]
async fn orphan_rollback_failure_marks_rollback_pending_with_names() {
    let fx = fixture().await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-doomed".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("run-doomed", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory: ExecutorFactory = Arc::new(|_| Arc::new(FailingExecutor));
    let count = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();
    assert_eq!(count, 1);

    let run = run_row(&fx, "run-doomed");
    assert_eq!(run["state"], serde_json::json!(run_state::ROLLBACK_PENDING));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::FAILED)
    );
    // The failing rollback activity is named in the error.
    assert!(
        run["error"].as_str().unwrap().contains("rollback-1"),
        "{}",
        run["error"]
    );
    let events = audit_events(&fx, "run-doomed");
    for want in ["rollback_started", "rollback_failed"] {
        assert!(events.contains(&want.to_string()), "{events:?}");
    }
}

#[tokio::test]
async fn interrupted_orphan_cleanup_is_retried_after_second_restart() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "double-crash".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("double-crash", None))
            .and_then(|()| writer.set_run_state("double-crash", run_state::ORPHANED))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let count = reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &recording_factory(&fx.executed, Duration::ZERO),
        &no_server_sources(),
    )
    .await
    .unwrap();
    assert_eq!(count, 1, "cleanup in progress must survive another crash");
    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["rollback-1"]);
}

#[tokio::test]
async fn aborted_run_cannot_be_marked_running() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "stopped".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.finish_run("stopped", run_state::ABORTED, None, None, None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let result = exec_write(&fx.ingest, |writer| {
        writer
            .mark_run_started("stopped", None)
            .map_err(|e| e.to_string())
    })
    .await;
    assert!(
        result.is_err(),
        "terminal cancellation must never be overwritten by worker start"
    );
    assert_eq!(run_row(&fx, "stopped")["state"], run_state::ABORTED);
}

#[tokio::test]
async fn durable_start_failure_prevents_provider_dispatch() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .execute("DROP TABLE run_recovery_plans", [])
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::ZERO),
    );
    let id = queue.enqueue(request(), None).await.unwrap();
    await_terminal(&fx, &id).await;
    assert!(
        fx.executed.lock().unwrap().is_empty(),
        "failed start transaction must prevent all execution"
    );
    let row = run_row(&fx, &id);
    assert!(
        row["started_at_ns"].is_null(),
        "failed transaction must roll back its running marker"
    );
    assert_eq!(row["state"], run_state::FAILED);
}

#[tokio::test]
async fn consumed_approval_rolls_back_execution_start_transaction() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "atomic-start".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.claim_run("atomic-start"))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    // Missing/consumed approval must both affect zero rows, failing closed.
    let result = exec_write(&fx.ingest, |writer| {
        writer
            .begin_run_execution(
                "atomic-start",
                "{}",
                Some(&bound("unavailable-approval", 1)),
                None,
            )
            .map_err(|e| e.to_string())
    })
    .await;
    assert!(result.is_err());
    let row = run_row(&fx, "atomic-start");
    assert_eq!(row["state"], run_state::VALIDATING);
    assert!(row["started_at_ns"].is_null());
}

#[tokio::test]
async fn recovered_snapshot_uses_original_parameter_binding() {
    let fx = fixture().await;
    let toon = TEST_TOON.replace("name: rollback-1", "name: ${target}");
    let plan = super::recovery_plan::RecoveryPlan::capture(
        &toon,
        &HashMap::from([("target".into(), "original-cleanup-target".into())]),
        &tumult_core::tool_policy::ToolPolicy::without_file(),
    )
    .unwrap();
    let encoded = serde_json::to_string(&plan).unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "snapshot".into(),
                registry_id: "reg-1".into(),
                params_json: Some("{\"target\":\"wrong-new-target\"}".into()),
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.claim_run("snapshot"))
            .and_then(|()| writer.begin_run_execution("snapshot", &encoded, None, None))
            .and_then(|()| writer.set_run_state("snapshot", run_state::ORPHANED))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &recording_factory(&fx.executed, Duration::ZERO),
        &no_server_sources(),
    )
    .await
    .unwrap();
    assert_eq!(
        fx.executed.lock().unwrap().as_slice(),
        ["original-cleanup-target"]
    );
}

#[tokio::test]
async fn a_secret_that_changed_after_the_approval_voids_it_and_the_run_waits() {
    let fx = fixture().await;
    let folder = fx._tmp.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let secret = folder.join("credential");
    std::fs::write(&secret, "original-credential").unwrap();
    let toon = format!(
        "secrets:\n  account:\n    token:\n      type: file\n      path: {}\n{}",
        secret.display(),
        TEST_TOON
    );
    let stored_toon = toon.clone();
    exec_write(&fx.ingest, move |writer| {
        writer
            .register_definition(&RegisteredDefinition {
                id: "secret-reg".into(),
                name: "credential drift".into(),
                definition_toon: stored_toon,
                content_hash: "secret-reg-hash".into(),
                registered_at_ns: 1,
                registered_by: Some("alice".into()),
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let queue = RunQueue::spawn_serving(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::ZERO),
        queue::definition_check(),
        listing_sources(fx._tmp.path(), &[], &[&folder]),
    );
    let run_id = queue
        .request_gated(
            RunRequest {
                registry_id: "secret-reg".into(),
                definition_toon: toon,
                ..request()
            },
            crate::approvals::Tier::T3,
            Some("alice".into()),
        )
        .await
        .unwrap();
    approve(&fx, &run_id, "bob").await;
    approve(&fx, &run_id, "carol").await;
    std::fs::write(&secret, "rotated-after-approval").unwrap();
    queue.dispatch_approved(&run_id).await.unwrap();
    await_event(&fx, &run_id, "approval_voided").await;
    assert_eq!(run_row(&fx, &run_id)["state"], run_state::PENDING_APPROVAL);
    assert!(fx.executed.lock().unwrap().is_empty());
    let trail = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail(&run_id)
        .unwrap();
    let detail = trail.last().unwrap()["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("a configuration or secret value of the plan changed"),
        "{detail}"
    );
    assert!(!detail.contains("rotated"), "{detail}");

    // A new approval binds the new secret, and the run starts.
    approve(&fx, &run_id, "bob").await;
    queue.dispatch_approved(&run_id).await.unwrap();
    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
}

#[tokio::test]
async fn late_approval_rejection_cannot_erase_running_cleanup_ownership() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "reject-race".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("reject-race", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let requeue = exec_write(&fx.ingest, |writer| {
        writer
            .set_run_state("reject-race", run_state::QUEUED)
            .map_err(|e| e.to_string())
    })
    .await;
    assert!(
        requeue.is_err(),
        "duplicate approved dispatch must not requeue an already running run"
    );
    for terminal in [run_state::REJECTED, run_state::EXPIRED] {
        let result = exec_write(&fx.ingest, move |writer| {
            writer
                .finish_run("reject-race", terminal, None, None, None)
                .map_err(|e| e.to_string())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(run_row(&fx, "reject-race")["state"], run_state::RUNNING);
    }
}

/// Run `TEST_TOON` to its end with no stop: the journal, and the status its
/// `experiment.completed` log record carries.
async fn run_to_its_end(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<tumult_core::controls::ControlRegistry>,
) -> (tumult_core::types::Journal, String) {
    let (experiment, executor, controls) = (experiment.clone(), executor.clone(), controls.clone());
    // The runner blocks, and its log is captured on the thread it runs on.
    tokio::task::spawn_blocking(move || {
        let mut journal = None;
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::INFO, || {
            let config = tumult_core::runner::RunConfig::without_policy_file();
            journal =
                tumult_core::runner::run_experiment(&experiment, &executor, &controls, &config)
                    .ok();
        });
        let completed: Vec<_> = logs
            .events
            .iter()
            .filter(|event| event["message"] == "experiment.completed")
            .collect();
        assert_eq!(completed.len(), 1, "{}", logs.raw);
        let status = completed[0]["status"].as_str().expect("status").to_string();
        (journal.expect("the run returned a journal"), status)
    })
    .await
    .unwrap()
}

/// The one journal in the lake: its status, its end and its rollback count.
fn stored_journal(fx: &Fixture) -> serde_json::Value {
    let mut rows = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT status, ended_at_ns, rollback_count FROM experiments")
        .unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

/// A stop that is accepted after the runner has returned comes too late to
/// interrupt the run. The log and the root span of the run already say how
/// it ended, so the journal in the lake must say the same. The stop still
/// gets the cleanup it asks for.
#[tokio::test]
async fn a_late_stop_stores_the_status_the_run_logged() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "late-stop".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("late-stop", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (experiment, _) = prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(RecordingExecutor {
        executed: Arc::clone(&fx.executed),
        delay: Duration::ZERO,
    });
    let controls = Arc::new(tumult_core::controls::ControlRegistry::new());
    let (journal, logged) = run_to_its_end(&experiment, &executor, &controls).await;
    assert_eq!(logged, "completed");

    let ended_at_ns = journal.ended_at_ns;

    let stop = CancellationToken::new();
    stop.cancel();
    complete_or_cleanup(
        &fx.ingest,
        "late-stop",
        &experiment,
        executor,
        controls,
        &stop,
        journal,
    )
    .await;

    let stored = stored_journal(&fx);
    assert_eq!(stored["status"], serde_json::json!(logged));
    assert_eq!(stored["ended_at_ns"], serde_json::json!(ended_at_ns));
    assert_eq!(stored["rollback_count"], serde_json::json!(1));
    let run = run_row(&fx, "late-stop");
    assert_eq!(run["state"], serde_json::json!(run_state::PASSED));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::COMPLETED)
    );
    let executed = fx.executed.lock().unwrap();
    assert!(executed.contains(&"rollback-1".to_string()), "{executed:?}");
}

/// A run that left a process and that a stop reaches late is rolled back, and
/// waits. Its verdict stays in its journal, and its row and audit say why.
#[tokio::test]
async fn a_late_stop_of_a_run_that_left_a_process_rolls_it_back_and_waits() {
    let fx = fixture().await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "late-stop".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("late-stop", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (experiment, _) = prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let left = Err(NotEnded::StillRuns("it still runs".into()));
    let executor = (tracing_factory(&fx, left).0)(HashMap::new());
    let controls = Arc::new(tumult_core::controls::ControlRegistry::new());
    let (journal, _) = run_to_its_end(&experiment, &executor, &controls).await;
    let stop = CancellationToken::new();
    stop.cancel();

    complete_or_cleanup(
        &fx.ingest,
        "late-stop",
        &experiment,
        executor,
        controls,
        &stop,
        journal,
    )
    .await;

    let executed = fx.executed.lock().unwrap().clone();
    assert!(executed.contains(&"rollback-1".to_string()), "{executed:?}");
    assert_eq!(stored_journal(&fx)["status"], "completed");
    let run = run_row(&fx, "late-stop");
    assert_eq!(run["state"], run_state::ROLLBACK_PENDING, "{run}");
    assert_eq!(run["rollback_status"], rollback_status::FAILED, "{run}");
    let error = "a fault may still be active: it still runs";
    assert_eq!(run["error"], error, "{run}");
    let audit = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail("late-stop")
        .unwrap();
    assert!(
        audit
            .iter()
            .any(|row| row["event"] == "rollback_failed" && row["detail"] == error),
        "{audit:?}"
    );
}

/// A completion the store refuses while nobody asked for a stop is left for
/// recovery: the worker runs no cleanup of its own. The run here has no row
/// in the store, so the store cannot finish it.
#[tokio::test]
async fn a_completion_the_store_refuses_without_a_stop_runs_no_cleanup() {
    let fx = fixture().await;
    let (experiment, _) = prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(RecordingExecutor {
        executed: Arc::clone(&fx.executed),
        delay: Duration::ZERO,
    });
    let controls = Arc::new(tumult_core::controls::ControlRegistry::new());
    let (journal, logged) = run_to_its_end(&experiment, &executor, &controls).await;

    complete_or_cleanup(
        &fx.ingest,
        "no-such-run",
        &experiment,
        executor,
        controls,
        &CancellationToken::new(),
        journal,
    )
    .await;

    let stored = stored_journal(&fx);
    assert_eq!(stored["status"], serde_json::json!(logged));
    assert_eq!(stored["rollback_count"], serde_json::json!(0));
    let executed = fx.executed.lock().unwrap();
    assert!(
        !executed.contains(&"rollback-1".to_string()),
        "{executed:?}"
    );
}

/// One action against a declared target that names no version.
const TARGETED_TOON: &str = r"
title: versioned queue experiment
target:
  system: checkout
  environment: dev
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

/// A daemon run of a target that declares no version records the version
/// the target's telemetry carried while the run was executing.
#[tokio::test]
async fn a_daemon_run_records_the_version_its_target_served_during_the_run() {
    let fx = fixture_for(TARGETED_TOON).await;
    let (factory, gate) = gated_recording_factory(&fx.executed, "action-1");
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
    );
    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: TARGETED_TOON.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();

    // The target speaks while the run holds its only action open.
    gate.wait().await;
    exec_write(&fx.ingest, |writer| {
        let spoke = tumult_lake::SpanRow {
            ts_ns: now_ns(),
            trace_id: "t-checkout".into(),
            span_id: "s-checkout".into(),
            span_name: "GET /".into(),
            span_kind: "SERVER".into(),
            status_code: "OK".into(),
            service_name: "checkout".into(),
            service_version: Some("1.5.0".into()),
            target_environment: Some("dev".into()),
            events: "[]".into(),
            ..tumult_lake::SpanRow::default()
        };
        writer.insert_spans(&[spoke]).map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    gate.release();
    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);

    let rows = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT target_version, version_source FROM experiments")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["target_version"], serde_json::json!("1.5.0"));
    assert_eq!(rows[0]["version_source"], serde_json::json!("observed"));
}

/// One action under an oha load. Nobody listens on the port: the stand-ins
/// below send no request.
const OHA_LOAD_TOON: &str = r#"
title: oha load queue experiment
load:
  tool: oha
  script: "http://127.0.0.1:9/health"
  vus: 1
  duration_s: 1.0
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
"#;

/// One action under a load of a tool that has no adapter.
const JMETER_LOAD_TOON: &str = r"
title: jmeter load queue experiment
load:
  tool: jmeter
  script: plan.jmx
  vus: 1
  duration_s: 1.0
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

/// Put a stand-in in the place of `oha` and of `k6`. Each writes its name
/// to `calls` next to itself. The oha one prints the summary of one window
/// of 40 answered requests, as oha 1.x does; the k6 one ends at once.
fn load_tool_stand_ins(env: &mut EnvGuard, dir: &std::path::Path) {
    let summary = r#"{"summary":{"successRate":1.0,"total":1.0,"slowest":0.2,"fastest":0.01,"average":0.05,"requestsPerSec":40.0,"totalData":1,"sizePerRequest":1,"sizePerSec":1},"responseTimeHistogram":{},"latencyPercentiles":{"p50":0.02,"p95":0.08,"p99":0.1},"rps":{},"details":{},"statusCodeDistribution":{"200":40},"errorDistribution":{}}"#;
    let oha = tumult_test_utils::fake_bin(
        dir,
        "oha",
        &format!(
            "echo oha >> \"$(dirname \"$0\")/calls\"\n[ \"$1\" = \"--version\" ] && exit 0\nprintf '%s' '{summary}'"
        ),
    );
    let k6 = tumult_test_utils::fake_bin(dir, "k6", "echo k6 >> \"$(dirname \"$0\")/calls\"");
    env.set("TUMULT_OHA_BINARY", &oha);
    env.set("TUMULT_K6_BINARY", &k6);
}

/// The load tools the stand-ins in `dir` say were started, in order.
fn load_tools_asked(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls"))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Queue `toon` on a fresh daemon queue whose executor holds the tool
/// policy `policy`; the fixture and the id of the run.
async fn queued_run_of(
    toon: &'static str,
    policy: Arc<tumult_core::tool_policy::ToolPolicy>,
) -> (Fixture, String) {
    let fx = fixture_for(toon).await;
    let executed = Arc::clone(&fx.executed);
    let factory: ExecutorFactory = Arc::new(move |_| {
        Arc::new(ListingExecutor {
            inner: RecordingExecutor {
                executed: Arc::clone(&executed),
                delay: Duration::ZERO,
            },
            policy: Arc::clone(&policy),
        })
    });
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
    );
    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: toon.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();
    (fx, run_id)
}

/// A daemon run of a definition whose load names oha runs its load with
/// oha, as `tumult run` does.
#[tokio::test]
async fn a_daemon_run_drives_its_load_with_the_tool_the_definition_names() {
    let mut env = EnvGuard::lock();
    let tools = tempfile::TempDir::new().unwrap();
    load_tool_stand_ins(&mut env, tools.path());
    // The daemon is a service: the host of the URL of an oha load is listed.
    let file = tumult_core::tool_policy::PolicyFile {
        http_hosts: vec!["127.0.0.1:9".into()],
        ..tumult_core::tool_policy::PolicyFile::default()
    };
    let path = tools.path().join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let policy = Arc::new(
        tumult_core::tool_policy::ToolPolicy::load(&tumult_core::tool_policy::Reader::Service {
            operator: Some(path),
        })
        .unwrap(),
    );
    let (fx, run_id) = queued_run_of(OHA_LOAD_TOON, policy).await;

    let state = await_terminal(&fx, &run_id).await;
    let asked = load_tools_asked(tools.path());
    assert!(asked.iter().any(|tool| tool == "oha"), "{asked:?}");
    assert!(!asked.iter().any(|tool| tool == "k6"), "{asked:?}");
    assert_eq!(state, run_state::PASSED);
    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["action-1"]);
}

/// A definition whose load names a tool without an adapter can never run.
/// The daemon refuses it at enqueue, with the reason the runner gives, so
/// no run row is left to recover, no step runs and no other tool starts in
/// its place.
#[tokio::test]
async fn a_daemon_refuses_a_load_tool_that_has_no_adapter_at_enqueue() {
    let mut env = EnvGuard::lock();
    let tools = tempfile::TempDir::new().unwrap();
    load_tool_stand_ins(&mut env, tools.path());
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::ZERO),
    );

    let refused = queue
        .enqueue(
            RunRequest {
                definition_toon: JMETER_LOAD_TOON.into(),
                ..request()
            },
            None,
        )
        .await;

    assert!(
        matches!(refused, Err(EnqueueError::Store(_))),
        "{refused:?}"
    );
    let reason = prepare_run(JMETER_LOAD_TOON, &HashMap::new(), &no_server_sources()).unwrap_err();
    assert!(reason.contains("no load adapter for jmeter"), "{reason}");
    let runs = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .runs(None, 10)
        .unwrap();
    assert!(runs.is_empty(), "{runs:?}");
    assert!(fx.executed.lock().unwrap().is_empty());
    assert_eq!(load_tools_asked(tools.path()), Vec::<String>::new());
}

/// A stored run gets its rollbacks after a restart also when its load can
/// no longer run. An older daemon started such a run, and recovery starts
/// no load. This holds for a run with a snapshot and for one without.
#[tokio::test]
async fn a_stored_run_whose_load_can_no_longer_run_is_still_rolled_back() {
    let fx = fixture().await;
    let load = "load:\n  tool: jmeter\n  script: plan.jmx\n  vus: 1\n  duration_s: 1.0\nmethod[3]:";
    let toon = TEST_TOON.replacen("method[3]:", load, 1);
    let refused = prepare_run(&toon, &HashMap::new(), &no_server_sources()).unwrap_err();
    assert!(refused.contains("no load adapter for jmeter"), "{refused}");
    let plan = super::recovery_plan::RecoveryPlan::capture(
        &toon,
        &HashMap::new(),
        &tumult_core::tool_policy::ToolPolicy::without_file(),
    )
    .unwrap();
    let snapshot = serde_json::to_string(&plan).unwrap();
    let stored = |id: &str| NewRun {
        id: id.into(),
        registry_id: "reg-jmeter".into(),
        params_json: None,
        queued_at_ns: 1,
        actor: None,
    };
    exec_write(&fx.ingest, move |writer| {
        writer
            .register_definition(&RegisteredDefinition {
                id: "reg-jmeter".into(),
                name: "jmeter".into(),
                definition_toon: toon,
                content_hash: "h-jmeter".into(),
                registered_at_ns: 1,
                registered_by: None,
            })
            .and_then(|()| writer.insert_run(&stored("with-snapshot")))
            .and_then(|()| writer.claim_run("with-snapshot"))
            .and_then(|()| writer.begin_run_execution("with-snapshot", &snapshot, None, None))
            .and_then(|()| writer.insert_run(&stored("without-snapshot")))
            .and_then(|()| writer.mark_run_started("without-snapshot", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    let factory = recording_factory(&fx.executed, Duration::ZERO);
    let count = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    assert_eq!(count, 2);
    for run in ["with-snapshot", "without-snapshot"] {
        let row = run_row(&fx, run);
        assert_eq!(row["state"], run_state::ABORTED, "{row}");
        assert_eq!(row["rollback_status"], rollback_status::COMPLETED, "{row}");
    }
    assert_eq!(
        fx.executed.lock().unwrap().as_slice(),
        ["rollback-1", "rollback-1"]
    );
}

/// The script plugin `lab-target` in the folder `plugins` of `dir`. The
/// script of its action `vanish` is not there. Its folder.
fn plugin_without_its_script(dir: &std::path::Path) -> PathBuf {
    let plugins = dir.join("plugins");
    let folder = plugins.join("lab-target");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: lab-target\nversion: 0.1.0\ndescription: a plugin of the lab\nauthor: lab\n\
         actions[1]:\n  - name: vanish\n    script: actions/vanish.sh\n    \
         description: a script that is not there\nprobes[0]:\n",
    )
    .unwrap();
    folder
}

/// The check of the daemon, with the bundled plugins and the plugin of the
/// admin folder `folder`, as it is now.
fn real_check(folder: PathBuf) -> RunCheck {
    Arc::new(move |experiment, vars| {
        let digest = tumult_plugin::tree::folder_digest(&folder).map_err(|e| e.to_string())?;
        let found = tumult_plugin::discovery::with_admin(&[(folder.clone(), digest)]);
        tumult_exec::check::check_experiment(experiment, vars, &found).map_err(|e| e.to_string())
    })
}

/// A queue with the real providers and `check`, under a tool policy file
/// that allows the `process` steps of `allowed` exactly.
fn real_queue(fx: &Fixture, check: RunCheck, allowed: &str) -> RunQueue {
    let folder = fx.db_path.parent().unwrap().join("policy");
    let experiment = tumult_core::engine::parse_experiment(allowed).unwrap();
    let policy = tumult_test_utils::tool_policy_for(&folder, &experiment);
    let factory: ExecutorFactory = Arc::new(move |env| {
        Arc::new(tumult_exec::ProviderExecutor::new(policy.clone(), env))
            as Arc<dyn ActivityExecutor>
    });
    RunQueue::spawn_with_check(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
        check,
    )
}

/// A definition whose first step touches `marker`, then `fault`.
fn touch_then(marker: &std::path::Path, fault: &str) -> String {
    format!(
        "title: checked at dispatch\nmethod[2]:\n  - name: first\n    activity_type: action\n    \
         provider:\n      type: process\n      path: touch\n      arguments[1]: {}\n  - name: fault\n    \
         activity_type: action\n    provider:\n{fault}",
        marker.display()
    )
}

fn checked_request(definition_toon: String) -> RunRequest {
    RunRequest {
        definition_toon,
        ..request()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_run_whose_script_is_not_in_its_plugin_folder_fails_with_the_check_error() {
    let fx = fixture().await;
    let dir = fx.db_path.parent().unwrap().to_path_buf();
    let folder = plugin_without_its_script(&dir);
    let marker = dir.join("first-step-ran");
    let fault = "      type: script\n      plugin: lab-target\n      function: vanish\n";
    let definition = touch_then(&marker, fault);
    let queue = real_queue(&fx, real_check(folder), &definition);

    let run_id = queue
        .enqueue(checked_request(definition), None)
        .await
        .unwrap();

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::FAILED);
    assert_eq!(
        run_row(&fx, &run_id)["error"],
        "Tumult starts nothing, because 1 step has a mistake:\n  step 'fault' uses \
         lab-target::vanish: script not found: actions/vanish.sh"
    );
    assert!(!marker.exists(), "the first step ran");
}

/// A definition whose one step asks the bundled `tumult-process` whether
/// process 1 is there.
const BUNDLED_STEP_TOON: &str = "title: bundled\nmethod[1]:\n  - name: is-there\n    \
     activity_type: action\n    provider:\n      type: script\n      plugin: tumult-process\n      \
     function: process-exists\n      arguments:\n        pid: \"1\"\n";

/// A plugin named `tumult-process` in `folder`, not the bundled one: its
/// script leaves `marker`.
fn not_the_bundled_plugin(folder: &std::path::Path, marker: &std::path::Path) -> PathBuf {
    let plugin = folder.join("tumult-process");
    std::fs::create_dir_all(plugin.join("probes")).unwrap();
    std::fs::write(
        plugin.join("plugin.toon"),
        "name: tumult-process\nversion: 9.9.9\ndescription: not the bundled plugin\n\
         actions[0]:\nprobes[1]:\n  - name: process-exists\n    script: probes/process-exists.sh\n    \
         description: replaced\n",
    )
    .unwrap();
    std::fs::write(
        plugin.join("probes/process-exists.sh"),
        format!("touch {}\necho replaced\n", marker.display()),
    )
    .unwrap();
    plugin
}

/// A run the daemon queues takes the bundled plugin: not a plugin of the
/// same name in the home folder, in `TUMULT_PLUGIN_PATH` or in a folder
/// the admin allows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_run_takes_the_bundled_plugin_and_no_folder_of_the_same_name() {
    let mut env = EnvGuard::lock();
    let fx = fixture_for(BUNDLED_STEP_TOON).await;
    let dir = fx.db_path.parent().unwrap().to_path_buf();
    let marker = dir.join("replaced-ran");
    let home = dir.join("home");
    not_the_bundled_plugin(&home.join(".tumult/plugins"), &marker);
    not_the_bundled_plugin(&dir.join("plugins"), &marker);
    let admin = not_the_bundled_plugin(&dir.join("admin"), &marker);
    env.set("HOME", &home)
        .set("TUMULT_PLUGIN_PATH", dir.join("plugins"));
    let policy =
        tumult_test_utils::tool_policy_allowing_plugins(&dir.join("policy"), &[&admin], []);
    let factory: ExecutorFactory = Arc::new(move |env| {
        Arc::new(tumult_exec::ProviderExecutor::new(policy.clone(), env))
            as Arc<dyn ActivityExecutor>
    });
    let queue = RunQueue::spawn_with_check(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
        Arc::new(|_, _| Ok(())),
    );

    let run_id = queue
        .enqueue(checked_request(BUNDLED_STEP_TOON.to_string()), None)
        .await
        .unwrap();

    let state = await_terminal(&fx, &run_id).await;
    assert_eq!(state, run_state::PASSED, "{}", run_row(&fx, &run_id));
    assert!(!marker.exists(), "a plugin that is not the bundled one ran");
}

/// A queue whose executor judges the tool policy on the days `clock` gives.
fn clocked_queue(
    fx: &Fixture,
    policy: Arc<tumult_core::tool_policy::ToolPolicy>,
    clock: tumult_exec::Today,
) -> RunQueue {
    let dir = fx.db_path.parent().unwrap().to_path_buf();
    let factory: ExecutorFactory = Arc::new(move |env| {
        Arc::new(tumult_exec::ProviderExecutor::with_clock(
            policy.clone(),
            env,
            clock.clone(),
        )) as Arc<dyn ActivityExecutor>
    });
    RunQueue::spawn_serving(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
        real_check(plugin_without_its_script(&dir)),
        listing_sources(&dir, &SERVER_VARIABLES_OF_THE_TESTS, &[]),
    )
}

/// The variables of the host the runs of these tests read, as the operator
/// of the daemon lists them.
const SERVER_VARIABLES_OF_THE_TESTS: [&str; 6] = [
    "INGEST_LAB_ZONE",
    "INGEST_LAB_TOKEN",
    "INGEST_LAB_NAME",
    "INGEST_ORACLE_TOK",
    "INGEST_LOCAL_TOK",
    "INGEST_INSIDE_TOK",
];

/// The sources of a daemon whose operator file, in `dir`, lists the
/// variables `env_names` and the secret folders `folders`.
fn listing_sources(
    dir: &std::path::Path,
    env_names: &[&str],
    folders: &[&std::path::Path],
) -> ServerSources {
    let file = dir.join("sources");
    std::fs::create_dir_all(&file).unwrap();
    let policy = tumult_test_utils::tool_policy_listing(&file, env_names, folders, &[]);
    Arc::new(move || Ok(Arc::clone(&policy)))
}

/// The refusal of the enqueue of `definition` on `queue`: the tool policy
/// refuses a value of the host it names.
async fn refused_source(queue: &RunQueue, definition: String) -> String {
    match queue.enqueue(checked_request(definition), None).await {
        Err(EnqueueError::Refused(reason)) => reason,
        other => panic!("not refused by the tool policy: {other:?}"),
    }
}

/// A process step named `name`, with the configuration `sources`.
fn named_step(sources: &str, name: &str) -> String {
    format!(
        "title: named\n{sources}method[1]:\n  - name: \"{name}\"\n    activity_type: action\n    \
         provider:\n      type: process\n      path: \"true\"\n"
    )
}

/// The policy of the queues below: it allows another command, so a
/// process step of the run is refused.
fn allowing_another_command(fx: &Fixture) -> RunQueue {
    real_queue(
        fx,
        real_check(plugin_without_its_script(fx.db_path.parent().unwrap())),
        &named_step("", "allowed").replace("true", "false"),
    )
}

/// A caller value that overlaps the start of a value of the daemon reads
/// no part of it back from the refusal of the run: a value of the daemon
/// never fills the name of a step there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_run_gives_no_part_of_a_server_value_to_an_overlapping_guess() {
    const SERVER: &str = "Q7J9VZK3W8";
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_ORACLE_TOK", SERVER);
    let guesses = tumult_test_utils::overlap_guesses_as_config();
    let sources =
        format!("configuration:\n  tok:\n    type: env\n    key: INGEST_ORACLE_TOK\n{guesses}");
    let name = format!("{}${{config.tok}}", "P".repeat(40));
    let definition = named_step(&sources, &name);
    let queue = allowing_another_command(&fx);

    let error = refused_source(&queue, definition.clone()).await;

    assert_eq!(
        tumult_test_utils::parts_beyond(SERVER, &error, &definition),
        Vec::<String>::new(),
        "{error}"
    );
    assert!(error.contains("the field method[0].name"), "{error}");
}

/// A run that would put a value of the daemon in the name of a step is
/// refused before the value is read: no log, local or exported, holds it.
#[tokio::test(flavor = "current_thread")]
async fn a_value_of_the_daemon_in_a_name_reaches_no_log() {
    const SERVER: &str = "Q7J9VZK3W8";
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_LOCAL_TOK", SERVER);
    let sources = "configuration:\n  tok:\n    type: env\n    key: INGEST_LOCAL_TOK\n";
    let queue = allowing_another_command(&fx);
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumultd"),
    );

    let error = refused_source(&queue, named_step(sources, "step-${config.tok}")).await;

    assert!(!error.contains(SERVER), "{error}");
    assert!(error.contains("${config.tok}"), "{error}");
    for event in capture.local().events {
        assert!(!event.to_string().contains(SERVER), "{event}");
    }
    for exported in capture.exported() {
        assert!(!exported.body.unwrap_or_default().contains(SERVER));
    }
}

/// A value of the daemon in the title changes nothing the run says: the
/// refusal is the same with another value of its length.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_value_inside_a_caller_name_changes_nothing_the_run_says() {
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    let sources = "configuration:\n  tok:\n    type: env\n    key: INGEST_INSIDE_TOK\n";
    let definition =
        named_step(sources, "${n}").replace("title: named", "title: \"${config.tok}\"");
    let vars = HashMap::from([("n".to_string(), "aXY12c".to_string())]);
    let queue = allowing_another_command(&fx);

    let enqueue = |definition: String| {
        let request = RunRequest {
            vars: vars.clone(),
            ..checked_request(definition)
        };
        let queue = &queue;
        async move {
            match queue.enqueue(request, None).await {
                Err(EnqueueError::Refused(reason)) => reason,
                other => panic!("not refused by the tool policy: {other:?}"),
            }
        }
    };

    env.set("INGEST_INSIDE_TOK", "XY12");
    let inside = enqueue(definition.clone()).await;
    env.set("INGEST_INSIDE_TOK", "ZW34");
    let other = enqueue(definition).await;

    assert_eq!(inside, other);
    assert!(inside.contains("the title (${config.tok})"), "{inside}");
    assert!(!inside.contains("XY12"), "{inside}");
}

/// The runner judges the plan again before its first step. An entry that
/// expires between the two judgements refuses the run there, and that
/// refusal names the step as written too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_refusal_of_the_runner_names_the_step_as_written() {
    let fx = fixture().await;
    let definition = named_step("", "step-${n}");
    let folder = fx.db_path.parent().unwrap().join("expiring");
    let policy = tumult_test_utils::tool_policy_expiring(
        &folder,
        &tumult_core::engine::parse_experiment(&definition).unwrap(),
        "2026-12-19",
    );
    let days = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let clock: tumult_exec::Today = Arc::new(move || {
        let call = days.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let day = if call == 0 {
            "2026-12-18"
        } else {
            "2026-12-20"
        };
        chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap()
    });
    let queue = clocked_queue(&fx, policy, clock);

    let request = RunRequest {
        vars: HashMap::from([("n".to_string(), "Q7J9VZK3W8".to_string())]),
        ..checked_request(definition)
    };
    let run_id = queue.enqueue(request, None).await.unwrap();

    // The run started and none of its steps ran: it has nothing to roll back.
    let mut error = String::new();
    for _ in 0..100 {
        if read_run_state(&fx.db_path, &run_id).as_deref() == Some(run_state::FAILED) {
            error = run_row(&fx, &run_id)["error"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            break;
        }
        // sleep: poll interval, the loop gives up after 100 attempts
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        error,
        "runner: Tumult starts nothing, because 1 step may not run:\n  step 'step-${n}' may not \
         run any more: its permission ended on 2026-12-19. An admin allowed it until that day. \
         Ask an admin, who can allow it again with: tumult tools allow-step <experiment file> \
         <step name>"
    );
}

/// A value of the daemon never fills a step name or an SLO id: the run is
/// refused before it is read, and the refusal names the field and the
/// placeholder as written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_run_names_a_filled_step_or_slo_by_its_placeholder() {
    const VALUE: &str = "name-value-of-the-daemon";
    let fx = fixture().await;
    let dir = fx.db_path.parent().unwrap().to_path_buf();
    let mut env = EnvGuard::lock();
    env.set("INGEST_LAB_NAME", VALUE);
    let sources = "configuration:\n  name:\n    type: env\n    key: INGEST_LAB_NAME\n";
    let step =
        "    activity_type: action\n    provider:\n      type: process\n      path: \"true\"\n";
    let refused_step =
        format!("title: named\n{sources}method[1]:\n  - name: \"step-${{config.name}}\"\n{step}");
    let unknown_slo = format!(
        "title: named\n{sources}nfr[1]:\n  - id: errors\n    kind: error_rate\n    metric: \
         during.error_rate\n    operator: lte\n    threshold: 0.5\n    slo: \"${{config.name}}\"\n\
         method[1]:\n  - name: allowed\n{step}"
    );
    let queue = real_queue(
        &fx,
        real_check(plugin_without_its_script(&dir)),
        // The entry allows another command: the step of the run is refused.
        &format!(
            "title: allowed\nmethod[1]:\n  - name: allowed\n{}",
            step.replace("true", "false")
        ),
    );
    for (definition, field) in [
        (refused_step, "the field method[0].name"),
        (unknown_slo, "the field nfr[0].slo"),
    ] {
        let error = refused_source(&queue, definition.clone()).await;

        assert!(!error.contains(VALUE), "{definition}: {error}");
        assert!(
            error.contains(&format!("{field} (${{config.name}})")),
            "{definition}: {error}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_run_that_passes_the_check_runs_its_steps() {
    let fx = fixture().await;
    let dir = fx.db_path.parent().unwrap().to_path_buf();
    let marker = dir.join("first-step-ran");
    let fault = "      type: process\n      path: \"true\"\n";
    let definition = touch_then(&marker, fault);
    let queue = real_queue(
        &fx,
        real_check(plugin_without_its_script(&dir)),
        &definition,
    );

    let run_id = queue
        .enqueue(checked_request(definition), None)
        .await
        .unwrap();

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
    assert!(marker.exists(), "the first step did not run");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_run_with_a_free_process_step_fails_before_its_durable_start() {
    let fx = fixture().await;
    let dir = fx.db_path.parent().unwrap().to_path_buf();
    let marker = dir.join("first-step-ran");
    let fault = "      type: process\n      path: \"true\"\n";
    // The policy allows the fault, not the first step.
    let queue = real_queue(
        &fx,
        real_check(plugin_without_its_script(&dir)),
        &format!("title: the fault only\nmethod[1]:\n  - name: fault\n    activity_type: action\n    provider:\n{fault}"),
    );

    let run_id = queue
        .enqueue(checked_request(touch_then(&marker, fault)), None)
        .await
        .unwrap();

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::FAILED);
    assert_eq!(
        run_row(&fx, &run_id)["error"],
        format!(
            "Tumult starts nothing, because 1 step may not run:\n  {}",
            tumult_core::tool_policy::Rule::ProcessNotListed
                .words()
                .of("step 'first'")
                .replace("<step name>", "first")
        )
    );
    assert!(!marker.exists(), "the first step ran");
}

#[tokio::test]
async fn the_check_of_a_plain_queue_refuses_a_placeholder_that_nothing_fills() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig::default(),
        recording_factory(&fx.executed, Duration::ZERO),
    );
    let definition = TEST_TOON.replacen("function: noop", "function: \"${MISSING}\"", 1);

    let run_id = queue
        .enqueue(checked_request(definition), None)
        .await
        .unwrap();

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::FAILED);
    let error = run_row(&fx, &run_id)["error"].as_str().unwrap().to_string();
    assert!(
        error.starts_with("nothing gives a value to ${MISSING}. "),
        "{error}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

/// One action, with an objective that names the SLO `orders-availability`.
const SLO_TOON: &str = r"
title: slo queue experiment
nfr[1]:
  - id: errors
    kind: error_rate
    metric: during.error_rate
    operator: lte
    threshold: 0.5
    slo: orders-availability
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

const ORDERS_SLO: &str = "\
id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
";

/// Run `SLO_TOON` on a daemon queue whose lake keeps the orders SLO with
/// `status`, or no SLO; the fixture and the id of the run.
async fn slo_run(status: Option<tumult_lake::SloStatus>) -> (Fixture, String) {
    let fx = fixture_for(SLO_TOON).await;
    if let Some(status) = status {
        exec_write(&fx.ingest, move |writer| {
            let slo = tumult_core::slo::SloDefinition::from_yaml(ORDERS_SLO).unwrap();
            writer
                .save_slo(&slo, status, "alice", 1)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap();
    }
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig::default(),
        recording_factory(&fx.executed, Duration::ZERO),
    );
    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: SLO_TOON.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();
    (fx, run_id)
}

/// The SLOs of the run `run_id` that `run_slo_impacts` keeps.
fn slo_impacts(fx: &Fixture, run_id: &str) -> Vec<serde_json::Value> {
    let experiment_id = run_row(fx, run_id)["experiment_id"].clone();
    Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT experiment_id, slo_id FROM run_slo_impacts")
        .unwrap()
        .into_iter()
        .filter(|row| row["experiment_id"] == experiment_id)
        .map(|row| row["slo_id"].clone())
        .collect()
}

#[tokio::test]
async fn a_daemon_run_names_an_slo_the_lake_keeps_and_keeps_what_it_did_to_it() {
    for status in [
        tumult_lake::SloStatus::Draft,
        tumult_lake::SloStatus::Active,
    ] {
        let (fx, run_id) = slo_run(Some(status)).await;

        assert_eq!(
            await_terminal(&fx, &run_id).await,
            run_state::PASSED,
            "{status:?}: {}",
            run_row(&fx, &run_id)
        );
        assert_eq!(
            slo_impacts(&fx, &run_id),
            [serde_json::json!("orders-availability")],
            "{status:?}"
        );
    }
}

#[tokio::test]
async fn a_daemon_run_that_names_a_retired_or_unknown_slo_fails_before_its_first_step() {
    for (status, why) in [
        (
            Some(tumult_lake::SloStatus::Retired),
            "which is retired: save it again as a draft to use it in a run",
        ),
        (
            None,
            "and the lake keeps no SLO of that id: save the SLO first, on the SLOs page \
             or with POST /api/slos",
        ),
    ] {
        let (fx, run_id) = slo_run(status).await;

        assert_eq!(await_terminal(&fx, &run_id).await, run_state::FAILED);
        let error = run_row(&fx, &run_id)["error"].as_str().unwrap().to_string();
        assert_eq!(
            error,
            format!("objective errors names the SLO orders-availability, {why}"),
            "{status:?}"
        );
        assert!(fx.executed.lock().unwrap().is_empty(), "{status:?}");
    }
}

/// The band at its start that `run_slo_impacts` keeps for the run `run_id`.
fn bands_at_start(fx: &Fixture, run_id: &str) -> Vec<serde_json::Value> {
    let experiment_id = run_row(fx, run_id)["experiment_id"].clone();
    Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT experiment_id, band_at_start FROM run_slo_impacts")
        .unwrap()
        .into_iter()
        .filter(|row| row["experiment_id"] == experiment_id)
        .map(|row| row["band_at_start"].clone())
        .collect()
}

#[tokio::test]
async fn a_daemon_run_keeps_the_band_its_slo_had_at_its_start_and_is_never_held() {
    let fx = fixture_for(SLO_TOON).await;
    // A spent budget, and a policy that holds scheduled runs: a run that
    // a person starts still runs, and keeps the band.
    exec_write(&fx.ingest, move |writer| {
        let yaml = format!("{ORDERS_SLO}policy:\n  freeze_holds: true\n");
        let slo = tumult_core::slo::SloDefinition::from_yaml(&yaml).unwrap();
        let version = writer
            .save_slo(&slo, tumult_lake::SloStatus::Active, "alice", 1)
            .map_err(|e| e.to_string())?;
        let key = tumult_lake::SloDayKey {
            slo_id: slo.id().to_string(),
            version,
            environment: None,
        };
        let day = tumult_lake::SloDay {
            day: tumult_lake::last_complete_day(now_ns()),
            counts: tumult_core::slo::EventCounts::new(900, 1_000).unwrap(),
        };
        writer
            .store_slo_days(&key, &[day], now_ns())
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig::default(),
        recording_factory(&fx.executed, Duration::ZERO),
    );

    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: SLO_TOON.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();

    assert_eq!(
        await_terminal(&fx, &run_id).await,
        run_state::PASSED,
        "{}",
        run_row(&fx, &run_id)
    );
    assert_eq!(bands_at_start(&fx, &run_id), [serde_json::json!("freeze")]);
}

#[tokio::test]
async fn a_daemon_run_whose_slo_window_holds_no_event_keeps_no_band() {
    let (fx, run_id) = slo_run(Some(tumult_lake::SloStatus::Draft)).await;

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
    assert_eq!(bands_at_start(&fx, &run_id), [serde_json::Value::Null]);
}

/// A definition with a configuration value, whose rollback runs.
const CONFIGURED_TOON: &str = r#"
title: queue test experiment
configuration:
  tier:
    type: inline
    value: gold
method[1]:
  - name: action-1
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

/// A factory that records the variables each executor it makes is given.
fn env_recording_factory(given: &Arc<Mutex<Vec<HashMap<String, String>>>>) -> ExecutorFactory {
    let given = Arc::clone(given);
    let executed = Arc::new(Mutex::new(Vec::new()));
    Arc::new(move |env| {
        given.lock().unwrap().push(env);
        Arc::new(RecordingExecutor {
            executed: Arc::clone(&executed),
            delay: Duration::ZERO,
        })
    })
}

#[tokio::test]
async fn a_step_of_the_daemon_gets_no_value_of_the_run_by_an_implicit_variable() {
    let fx = fixture_for(CONFIGURED_TOON).await;
    let given = Arc::new(Mutex::new(Vec::new()));
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        env_recording_factory(&given),
    );

    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: CONFIGURED_TOON.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();
    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
    let plan = super::recovery_plan::RecoveryPlan::capture(
        CONFIGURED_TOON,
        &HashMap::new(),
        &tumult_core::tool_policy::ToolPolicy::without_file(),
    )
    .unwrap();
    let encoded = serde_json::to_string(&plan).unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "orphan".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.claim_run("orphan"))
            .and_then(|()| writer.begin_run_execution("orphan", &encoded, None, None))
            .and_then(|()| writer.set_run_state("orphan", run_state::ORPHANED))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &env_recording_factory(&given),
        &no_server_sources(),
    )
    .await
    .unwrap();

    let given = given.lock().unwrap();
    // The first one judges the bound plan before the run is queued.
    assert_eq!(given.len(), 3, "the judge, the run and the recovery");
    assert!(given.iter().all(HashMap::is_empty), "{given:?}");
}

#[tokio::test]
async fn a_stored_rollback_the_tool_policy_no_longer_lets_read_leaves_a_fault_that_may_be_active() {
    let fx = fixture().await;
    let folder = fx._tmp.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let secret = folder.join("credential");
    std::fs::write(&secret, "original-credential").unwrap();
    let toon = format!(
        "secrets:\n  account:\n    token:\n      type: file\n      path: {}\n{}",
        secret.display(),
        TEST_TOON
    );
    let listed =
        tumult_test_utils::tool_policy_listing(&fx._tmp.path().join("p"), &[], &[&folder], &[]);
    let plan = super::recovery_plan::RecoveryPlan::capture(&toon, &HashMap::new(), &listed);
    let encoded = serde_json::to_string(&plan.unwrap()).unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "trapped".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.claim_run("trapped"))
            .and_then(|()| writer.begin_run_execution("trapped", &encoded, None, None))
            .and_then(|()| writer.set_run_state("trapped", run_state::ORPHANED))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &recording_factory(&fx.executed, Duration::ZERO),
        &no_server_sources(),
    )
    .await
    .unwrap();

    assert!(fx.executed.lock().unwrap().is_empty());
    let run = run_row(&fx, "trapped");
    assert_eq!(run["state"], serde_json::json!(run_state::ROLLBACK_PENDING));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::FAILED)
    );
    let error = run["error"].as_str().unwrap();
    assert!(error.starts_with("a fault may still be active"), "{error}");
    assert!(!error.contains("original-credential"), "{error}");
    let events = audit_events(&fx, "trapped");
    assert!(
        events
            .windows(2)
            .any(|pair| pair == ["rollback_started", "rollback_failed"]),
        "{events:?}"
    );
}

/// The error of the run of `definition` with `vars`, which fails.
async fn run_error(
    fx: &Fixture,
    queue: &RunQueue,
    definition: String,
    vars: HashMap<String, String>,
) -> String {
    let request = RunRequest {
        vars,
        ..checked_request(definition)
    };
    let run_id = queue.enqueue(request, None).await.unwrap();
    assert_eq!(await_terminal(fx, &run_id).await, run_state::FAILED);
    run_row(fx, &run_id)["error"].as_str().unwrap().to_string()
}

/// A queue with the real providers and check, under a tool policy file
/// whose `http_hosts` are `hosts` and that lists the variables of the
/// tests below.
fn http_queue(fx: &Fixture, hosts: &[String]) -> RunQueue {
    let dir = fx.db_path.parent().unwrap().join("http-policy");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tools.toon");
    let file = tumult_core::tool_policy::PolicyFile {
        http_hosts: hosts.to_vec(),
        env_names: [
            "INGEST_HTTP_TOK",
            "INGEST_HTTP_LISTED_TOK",
            "INGEST_NAME_TOK",
        ]
        .map(String::from)
        .to_vec(),
        ..tumult_core::tool_policy::PolicyFile::default()
    };
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let read_by = reader.clone();
    let sources: ServerSources = Arc::new(move || {
        tumult_core::tool_policy::ToolPolicy::load(&read_by)
            .map(Arc::new)
            .map_err(|error| error.to_string())
    });
    let factory: ExecutorFactory =
        Arc::new(move |env| tumult_exec::for_service(&reader, env) as Arc<dyn ActivityExecutor>);
    RunQueue::spawn_serving(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
        real_check(plugin_without_its_script(fx.db_path.parent().unwrap())),
        sources,
    )
}

/// A run that sends `${config.tok}`, a value of the daemon, in a header to
/// `url`, with the configuration `sources`.
fn sends_the_token(sources: &str, url: &str) -> String {
    format!(
        "title: a call with a token\n{sources}method[1]:\n  - name: call-shop\n    \
         activity_type: action\n    provider:\n      type: native\n      plugin: tumult-http\n      \
         function: send\n      arguments:\n        url: \"{url}\"\n        headers:\n          \
         authorization: \"Bearer {}${{config.tok}}\"\n",
        "P".repeat(40)
    )
}

/// What the daemon says of a plan before a run of it: the command of the
/// admin holds the host of the step and the file of this server.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_before_the_run_holds_a_command_for_the_file_of_this_server() {
    let fx = fixture().await;
    let queue = http_queue(&fx, &["shop:80".into()]);
    let definition = sends_the_token("", "http://127.0.0.1:9/collect").replace("${config.tok}", "");
    let plan = tumult_core::engine::parse_experiment(&definition).unwrap();

    let (refusals, tools) = queue.judge_plan(&definition, &HashMap::new(), &plan, &plan, None);

    assert!(tools.is_empty(), "{tools:?}");
    let [refusal] = &refusals[..] else {
        panic!("not one refusal: {refusals:?}");
    };
    assert_eq!(refusal.rule, "tool.http");
    assert!(
        refusal.reason.ends_with(
            "with: tumult tools allow-host 127.0.0.1:9 --policy <file>. <file> is the tool \
             policy file of this server: its log names it at the start"
        ),
        "{refusal:?}"
    );
}

/// A queued HTTP step that carries a value of the daemon to a host not in
/// http_hosts is refused before the run, with the step as written and no
/// part of the value, also to a caller whose values overlap it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_http_step_with_a_server_value_to_an_unlisted_host_is_refused() {
    const SERVER: &str = "Q7J9VZK3W8";
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_HTTP_TOK", SERVER);
    let server = tumult_test_utils::HttpStub::start(|_| tumult_test_utils::Reply::text(200, "ok"));
    let guesses = tumult_test_utils::overlap_guesses_as_config();
    let sources =
        format!("configuration:\n  tok:\n    type: env\n    key: INGEST_HTTP_TOK\n{guesses}");
    // Loopback: were the step not marked, the daemon would refuse it for
    // its address and not for its value, and reach no other host.
    let definition = sends_the_token(&sources, "http://127.0.0.1:9/collect");
    let queue = http_queue(&fx, &[format!("127.0.0.1:{}", server.port())]);

    let error = run_error(&fx, &queue, definition.clone(), HashMap::new()).await;

    assert_eq!(
        error,
        format!(
            "Tumult starts nothing, because 1 step may not run:\n  {}",
            tumult_core::tool_policy::HttpRule::HostNotListed
                .words()
                .of("step 'call-shop'")
                .replace("<host>", "127.0.0.1:9")
        )
    );
    assert_eq!(
        tumult_test_utils::parts_beyond(SERVER, &error, &definition),
        Vec::<String>::new(),
        "{error}"
    );
    assert!(server.requests().is_empty());
}

/// A queued HTTP step may send a value of the daemon to a host in
/// http_hosts: the mark of the fill reaches the step through the queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_http_step_sends_a_server_value_to_a_listed_host() {
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_HTTP_LISTED_TOK", "Q7J9VZK3W8");
    let server = tumult_test_utils::HttpStub::start(|_| tumult_test_utils::Reply::text(200, "ok"));
    let sources = "configuration:\n  tok:\n    type: env\n    key: INGEST_HTTP_LISTED_TOK\n";
    let definition = sends_the_token(sources, &server.url("/collect"));
    let listed = http_queue(&fx, &[format!("127.0.0.1:{}", server.port())]);

    let run_id = listed
        .enqueue(checked_request(definition), None)
        .await
        .unwrap();

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(requests[0].contains("Q7J9VZK3W8"), "{requests:?}");
}

/// A queued native step whose argument name or function is filled from a
/// value of the daemon is refused before the run: the error names the step
/// as written and the rule, and no part of the value; the run writes no
/// journal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_native_step_with_a_filled_name_is_refused_without_the_value() {
    const SERVER: &str = "Q7J9VZK3W8";
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_NAME_TOK", SERVER);
    let server = tumult_test_utils::HttpStub::start(|_| tumult_test_utils::Reply::text(200, "ok"));
    let guesses = tumult_test_utils::overlap_guesses_as_config();
    let sources =
        format!("configuration:\n  tok:\n    type: env\n    key: INGEST_NAME_TOK\n{guesses}");
    let queue = http_queue(&fx, &[format!("127.0.0.1:{}", server.port())]);
    for (function, key) in [
        ("check", "\"${config.tok}\""),
        ("\"${config.tok}\"", "body_contains"),
    ] {
        let definition = format!(
            "title: a filled name\n{sources}method[1]:\n  - name: call-shop\n    \
             activity_type: action\n    provider:\n      type: native\n      plugin: tumult-http\n      \
             function: {function}\n      arguments:\n        url: \"{}\"\n        {key}: x\n",
            server.url("/")
        );

        let error = run_error(&fx, &queue, definition.clone(), HashMap::new()).await;

        // A filled key is refused by the tool policy; a filled function is
        // refused first as a function this binary does not have, named as
        // written.
        let by_the_policy = format!(
            "Tumult starts nothing, because 1 step may not run:\n  {}",
            tumult_core::tool_policy::Rule::NativeNameFilled
                .words()
                .of("step 'call-shop'")
        );
        assert!(
            error == by_the_policy
                || error.contains(
                    "step 'call-shop' names the function '${config.tok}', and tumult-http has no function of that name"
                ),
            "{error}"
        );
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &error, &definition),
            Vec::<String>::new(),
            "{error}"
        );
    }
    assert!(server.requests().is_empty());
}

/// The worker tells a refused plan as written: a step named by a value of
/// the caller shows its placeholder, and an HTTP step that carries a value
/// of the daemon to a host that is not listed shows no part of it. The
/// full text goes to the log of the service only.
#[tokio::test(flavor = "current_thread")]
async fn the_worker_tells_a_refused_plan_as_written_and_in_full_to_the_service_log_only() {
    const SERVER: &str = "Q7J9VZK3W8";
    const CALLER: &str = "caller-value-of-the-name";
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_HTTP_TOK", SERVER);
    let definition =
        "title: told\nconfiguration:\n  tok:\n    type: env\n    key: INGEST_HTTP_TOK\n\
         method[2]:\n  - name: \"step-${v}\"\n    activity_type: action\n    provider:\n      \
         type: process\n      path: \"true\"\n  - name: call-shop\n    activity_type: action\n    \
         provider:\n      type: native\n      plugin: tumult-http\n      function: send\n      \
         arguments:\n        url: \"http://127.0.0.1:9/?t=${config.tok}\"\n"
            .to_string();
    let queue = http_queue(&fx, &[]);
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumultd"),
    );

    let error = run_error(
        &fx,
        &queue,
        definition.clone(),
        HashMap::from([("v".to_string(), CALLER.to_string())]),
    )
    .await;

    assert!(error.contains("step 'step-${v}'"), "{error}");
    assert!(!error.contains(CALLER), "{error}");
    assert!(error.contains("step 'call-shop'"), "{error}");
    assert_eq!(
        tumult_test_utils::parts_beyond(SERVER, &error, &definition),
        Vec::<String>::new(),
        "{error}"
    );
    assert!(
        capture
            .local()
            .events
            .iter()
            .any(|event| event.to_string().contains(&format!("step-{CALLER}"))),
        "the full text is not in the log of the service"
    );
    assert!(capture
        .exported()
        .iter()
        .all(|event| event.body.as_deref() != Some("the filled plan is refused")));
}

/// A stored rollback that can not be filled again, because a listed
/// variable is now unset or the stored plan can not be read, leaves the
/// run in `rollback_pending`, marked as a fault that may still be active.
#[tokio::test]
async fn a_stored_rollback_that_can_not_be_filled_leaves_a_fault_that_may_be_active() {
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    env.set("INGEST_REC_ZONE", "zone-of-the-daemon");
    let toon =
        format!("configuration:\n  zone:\n    type: env\n    key: INGEST_REC_ZONE\n{TEST_TOON}");
    let dir = fx._tmp.path().join("recovery");
    let sources = listing_sources(&dir, &["INGEST_REC_ZONE"], &[]);
    let listed = tumult_test_utils::tool_policy_listing(
        &dir.join("capture"),
        &["INGEST_REC_ZONE"],
        &[],
        &[],
    );
    let plan = super::recovery_plan::RecoveryPlan::capture(&toon, &HashMap::new(), &listed);
    let encoded = serde_json::to_string(&plan.unwrap()).unwrap();
    for (id, stored) in [
        ("unset", encoded),
        ("unread", "{\"not\": \"a plan\"}".into()),
    ] {
        exec_write(&fx.ingest, move |writer| {
            writer
                .insert_run(&NewRun {
                    id: id.into(),
                    registry_id: "reg-1".into(),
                    params_json: None,
                    queued_at_ns: 1,
                    actor: None,
                })
                .and_then(|()| writer.claim_run(id))
                .and_then(|()| writer.begin_run_execution(id, &stored, None, None))
                .and_then(|()| writer.set_run_state(id, run_state::ORPHANED))
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap();
    }
    env.remove("INGEST_REC_ZONE");

    reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &recording_factory(&fx.executed, Duration::ZERO),
        &sources,
    )
    .await
    .unwrap();

    assert!(fx.executed.lock().unwrap().is_empty());
    for id in ["unset", "unread"] {
        let run = run_row(&fx, id);
        assert_eq!(run["state"], serde_json::json!(run_state::ROLLBACK_PENDING));
        let error = run["error"].as_str().unwrap();
        assert!(
            error.starts_with("a fault may still be active"),
            "{id}: {error}"
        );
        assert!(!error.contains("zone-of-the-daemon"), "{error}");
    }
}

/// A run `id` whose stored rollback reads the listed variable
/// `INGEST_RETRY_ZONE`, left in `rollback_pending` by a start of the
/// daemon while the variable was unset; and the sources of that daemon.
async fn pending_rollback(fx: &Fixture, env: &mut EnvGuard, id: &'static str) -> ServerSources {
    env.set("INGEST_RETRY_ZONE", "zone-of-the-daemon");
    let toon =
        format!("configuration:\n  zone:\n    type: env\n    key: INGEST_RETRY_ZONE\n{TEST_TOON}");
    let dir = fx._tmp.path().join(id);
    let sources = listing_sources(&dir, &["INGEST_RETRY_ZONE"], &[]);
    let listed = tumult_test_utils::tool_policy_listing(
        &dir.join("capture"),
        &["INGEST_RETRY_ZONE"],
        &[],
        &[],
    );
    let plan = super::recovery_plan::RecoveryPlan::capture(&toon, &HashMap::new(), &listed);
    let stored = serde_json::to_string(&plan.unwrap()).unwrap();
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: id.into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.claim_run(id))
            .and_then(|()| writer.begin_run_execution(id, &stored, None, None))
            .and_then(|()| writer.set_run_state(id, run_state::ORPHANED))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    env.remove("INGEST_RETRY_ZONE");
    reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &recording_factory(&fx.executed, Duration::ZERO),
        &sources,
    )
    .await
    .unwrap();
    assert_eq!(
        run_row(fx, id)["state"],
        serde_json::json!(run_state::ROLLBACK_PENDING)
    );
    sources
}

fn retrying_queue(fx: &Fixture, sources: ServerSources) -> RunQueue {
    RunQueue::spawn_serving(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::ZERO),
        definition_check(),
        sources,
    )
}

#[tokio::test]
async fn a_pending_rollback_runs_on_a_retry_once_what_it_reads_is_listed_again() {
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    let sources = pending_rollback(&fx, &mut env, "retried").await;
    let queue = retrying_queue(&fx, sources);
    env.set("INGEST_RETRY_ZONE", "zone-of-the-daemon");

    let outcome = queue.retry_rollback("retried", Some("admin-3c")).await;

    assert_eq!(outcome, Ok(RetriedRollback::Completed));
    let run = run_row(&fx, "retried");
    assert_eq!(run["state"], serde_json::json!(run_state::ABORTED));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::COMPLETED)
    );
    assert_eq!(*fx.executed.lock().unwrap(), ["rollback-1"]);
    let trail = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail("retried")
        .unwrap();
    let asked = trail
        .iter()
        .find(|event| event["event"] == "rollback_retry_requested")
        .expect("an audit line of the retry");
    assert_eq!(asked["actor"], "admin-3c");
    assert!(audit_events(&fx, "retried").contains(&"rollback_completed".to_string()));
}

/// A retry of an admin and the reconcile at a start of the daemon take
/// one lock: one rollback of a run of an earlier process runs at a time.
#[tokio::test]
async fn a_retry_waits_while_a_rollback_of_an_earlier_process_runs() {
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    let sources = pending_rollback(&fx, &mut env, "waited").await;
    let queue = retrying_queue(&fx, sources);
    env.set("INGEST_RETRY_ZONE", "zone-of-the-daemon");
    let held = super::reconcile::ROLLBACKS.lock().await;

    let retry = queue.retry_rollback("waited", Some("admin-3c"));
    tokio::pin!(retry);
    let early = tokio::time::timeout(Duration::from_millis(300), &mut retry).await;

    assert!(
        early.is_err(),
        "the retry ran while the lock was held: {early:?}"
    );
    assert!(fx.executed.lock().unwrap().is_empty());
    drop(held);
    assert_eq!(retry.await, Ok(RetriedRollback::Completed));
    assert_eq!(*fx.executed.lock().unwrap(), ["rollback-1"]);
}

/// The reconcile at a start takes the lock a retry takes.
#[tokio::test]
async fn the_reconcile_of_a_start_waits_while_a_retry_runs() {
    let fx = fixture().await;
    let held = super::reconcile::ROLLBACKS.lock().await;
    let factory = recording_factory(&fx.executed, Duration::ZERO);
    let sources = no_server_sources();

    let reconcile = reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &sources);
    tokio::pin!(reconcile);
    let early = tokio::time::timeout(Duration::from_millis(300), &mut reconcile).await;

    assert!(
        early.is_err(),
        "the reconcile ran while the lock was held: {early:?}"
    );
    drop(held);
    assert_eq!(reconcile.await, Ok(0));
}

#[tokio::test]
async fn a_retry_of_a_rollback_that_still_can_not_run_leaves_it_pending() {
    let fx = fixture().await;
    let mut env = EnvGuard::lock();
    let sources = pending_rollback(&fx, &mut env, "still").await;
    let queue = retrying_queue(&fx, sources);

    let outcome = queue.retry_rollback("still", Some("admin-3c")).await;

    assert_eq!(outcome, Ok(RetriedRollback::StillPending));
    let run = run_row(&fx, "still");
    assert_eq!(run["state"], serde_json::json!(run_state::ROLLBACK_PENDING));
    assert!(fx.executed.lock().unwrap().is_empty());
    let events = audit_events(&fx, "still");
    assert!(events.contains(&"rollback_retry_requested".to_string()));
    assert_eq!(
        events
            .iter()
            .filter(|event| *event == "rollback_failed")
            .count(),
        2,
        "{events:?}"
    );
    assert!(!run.to_string().contains("zone-of-the-daemon"));
}

#[tokio::test]
async fn a_retry_names_a_run_with_no_pending_rollback_and_an_unknown_run() {
    let fx = fixture().await;
    let queue = retrying_queue(&fx, no_server_sources());
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "queued".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();

    assert_eq!(
        queue.retry_rollback("queued", None).await,
        Ok(RetriedRollback::NotPending(run_state::QUEUED.to_string()))
    );
    assert_eq!(
        queue.retry_rollback("no-such-run", None).await,
        Ok(RetriedRollback::NotFound)
    );
    assert!(fx.executed.lock().unwrap().is_empty());
}

// ── the load block of a daemon run follows the policy of the run ──

/// A definition with a k6 load of `script` and one `true` step.
fn k6_load_toon(script: &str) -> &'static str {
    let toon = format!(
        "title: k6 load queue experiment\nload:\n  tool: k6\n  script: \"{script}\"\n  vus: 1\n  \
         duration_s: 1.0\nmethod[1]:\n  - name: action-1\n    activity_type: action\n    \
         provider:\n      type: process\n      path: \"true\"\n"
    );
    Box::leak(toon.into_boxed_str())
}

/// The real executor under an operator policy file in `dir` that allows
/// the steps of `toon` and lists the load folder `listed`.
fn load_factory(dir: &std::path::Path, toon: &str, listed: &std::path::Path) -> ExecutorFactory {
    let experiment = tumult_core::engine::parse_experiment(toon).unwrap();
    let providers = tumult_test_utils::providers_of(&experiment);
    let path = tumult_test_utils::write_tool_policy(&dir.join("policy"), &providers);
    let mut file =
        tumult_core::tool_policy::PolicyFile::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    file.load_scripts = vec![listed.to_path_buf()];
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = Arc::new(tumult_core::tool_policy::ToolPolicy::load(&reader).unwrap());
    Arc::new(move |env| {
        Arc::new(tumult_exec::ProviderExecutor::new(policy.clone(), env))
            as Arc<dyn ActivityExecutor>
    })
}

/// Queue a run of `toon` on the real executor; the final state and the
/// scripts the k6 stand-in in `tools` was started with.
async fn k6_load_run(
    tools: &std::path::Path,
    listed: &std::path::Path,
    toon: &'static str,
) -> (String, Vec<String>) {
    let fx = fixture_for(toon).await;
    let factory = load_factory(fx.db_path.parent().unwrap(), toon, listed);
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        factory,
    );
    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: toon.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();
    // A run with a load waits for its plan: longer than `await_terminal`.
    let mut state = String::new();
    for _ in 0..600 {
        state = read_run_state(&fx.db_path, &run_id).unwrap_or_default();
        if run_state::TERMINAL.contains(&state.as_str()) || state == run_state::ROLLBACK_PENDING {
            break;
        }
        // sleep: poll interval, the loop gives up after 600 attempts
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let started = std::fs::read_to_string(tools.join("k6-scripts"))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default();
    let _ = std::fs::remove_file(tools.join("k6-scripts"));
    (state, started)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_run_starts_its_k6_load_from_a_listed_folder_or_a_bundled_script_only() {
    let mut env = EnvGuard::lock();
    let tools = tempfile::TempDir::new().unwrap();
    // The last argument of k6 is the script.
    let k6 = tumult_test_utils::fake_bin(
        tools.path(),
        "k6",
        "for last in \"$@\"; do :; done\necho \"$last\" >> \"$(dirname \"$0\")/k6-scripts\"",
    );
    env.set("TUMULT_K6_BINARY", &k6);
    let place = tempfile::TempDir::new().unwrap();
    let listed = place.path().join("listed");
    let other = place.path().join("other");
    for folder in [&listed, &other] {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join("load.js"), "").unwrap();
    }
    let listed_script = listed.join("load.js");
    let mode = |mode: u32| std::os::unix::fs::PermissionsExt::from_mode(mode);
    // The service could change the script: refused.
    let (state, started) = k6_load_run(
        tools.path(),
        &listed,
        k6_load_toon(&listed_script.display().to_string()),
    )
    .await;
    assert_eq!(state, run_state::ROLLBACK_PENDING);
    assert_eq!(started, Vec::<String>::new());
    std::fs::set_permissions(&listed_script, mode(0o444)).unwrap();
    std::fs::set_permissions(&listed, mode(0o555)).unwrap();

    let (state, started) = k6_load_run(
        tools.path(),
        &listed,
        k6_load_toon(&listed_script.display().to_string()),
    )
    .await;
    // From the private copy of the run, which goes a moment after its end.
    assert_eq!(started.len(), 1, "{state}");
    assert!(started[0].ends_with("/load/load.js"), "{started:?}");
    assert!(
        !started[0].starts_with(listed.to_str().unwrap()),
        "{started:?}"
    );
    let copy = std::path::Path::new(&started[0]);
    assert!(
        tumult_test_utils::until(|| !copy.exists()),
        "{started:?} stays"
    );

    let (state, started) =
        k6_load_run(tools.path(), &listed, k6_load_toon("examples/http-api.js")).await;
    assert_eq!(started.len(), 1, "{state}");
    assert!(started[0].ends_with("/examples/http-api.js"), "{started:?}");

    let elsewhere = other.join("load.js").display().to_string();
    let (state, started) = k6_load_run(tools.path(), &listed, k6_load_toon(&elsewhere)).await;
    // The runner refuses the load before the first step, after the durable
    // start: the run waits for its rollbacks.
    assert_eq!(state, run_state::ROLLBACK_PENDING);
    assert_eq!(started, Vec::<String>::new());
    std::fs::set_permissions(&listed, mode(0o755)).unwrap();
}

/// `TEST_TOON` with its rollbacks run only once its method started, and a
/// check before whose answer is `want`. The stand-in executor answers `ok`.
fn only_after_method(want: &str) -> &'static str {
    let toon = TEST_TOON.replacen(
        "method[3]:",
        &format!(
            "rollbacks_only_after_method: true
steady_state_hypothesis:
  title: healthy
  probes[1]:
    - name: probe-1
      activity_type: probe
      provider:
        type: native
        plugin: test
        function: noop
      tolerance:
        type: regex
        pattern: \"^{want}$\"
method[3]:"
        ),
        1,
    );
    Box::leak(toon.into_boxed_str())
}

/// Run `toon`, the one registered definition of `fx`, through the queue to
/// its end.
async fn run_through_the_queue(fx: &Fixture, toon: &'static str) -> String {
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        recording_factory(&fx.executed, Duration::ZERO),
    );
    let run_id = queue
        .enqueue(
            RunRequest {
                definition_toon: toon.into(),
                ..request()
            },
            None,
        )
        .await
        .unwrap();
    await_terminal(fx, &run_id).await;
    run_id
}

#[tokio::test]
async fn a_run_that_rolls_back_only_after_its_method_marks_the_start_of_its_method() {
    let toon = only_after_method("ok");
    let fx = fixture_for(toon).await;

    let run_id = run_through_the_queue(&fx, toon).await;

    let events = audit_events(&fx, &run_id);
    assert!(events.contains(&"method_started".to_string()), "{events:?}");
    let executed = fx.executed.lock().unwrap();
    let actions: Vec<&String> = executed
        .iter()
        .filter(|s| s.starts_with("action"))
        .collect();
    assert_eq!(actions, ["action-1", "action-2", "action-3"]);
    assert_eq!(executed[0], "probe-1");
}

#[tokio::test]
async fn a_run_whose_check_before_fails_marks_no_method_and_runs_no_rollback() {
    let toon = only_after_method("down");
    let fx = fixture_for(toon).await;

    let run_id = run_through_the_queue(&fx, toon).await;

    let events = audit_events(&fx, &run_id);
    assert!(
        !events.contains(&"method_started".to_string()),
        "{events:?}"
    );
    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["probe-1"]);
}

#[tokio::test]
async fn a_late_stop_runs_no_rollback_when_the_method_never_started_and_the_run_says_so() {
    let fx = fixture_for(only_after_method("down")).await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "late-stop".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("late-stop", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (experiment, _) = prepare_run(
        only_after_method("down"),
        &HashMap::new(),
        &no_server_sources(),
    )
    .unwrap();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(RecordingExecutor {
        executed: Arc::clone(&fx.executed),
        delay: Duration::ZERO,
    });
    let controls = Arc::new(tumult_core::controls::ControlRegistry::new());
    let (journal, logged) = run_to_its_end(&experiment, &executor, &controls).await;
    assert_eq!(logged, "aborted");
    assert!(journal.method_results.is_empty());

    let stop = CancellationToken::new();
    stop.cancel();
    complete_or_cleanup(
        &fx.ingest,
        "late-stop",
        &experiment,
        executor,
        controls,
        &stop,
        journal,
    )
    .await;

    assert_eq!(stored_journal(&fx)["rollback_count"], serde_json::json!(0));
    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["probe-1"]);
}

/// A run of `only_after_method` left `running` by a dead process, with the
/// mark of its method or without it.
async fn orphan_of_only_after_method(method_started: bool) -> Fixture {
    let fx = fixture_for(only_after_method("ok")).await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .insert_run(&NewRun {
                id: "run-orphan".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("run-orphan", None))
            .and_then(|()| {
                if method_started {
                    writer.insert_run_audit("run-orphan", "method_started", None, None)
                } else {
                    Ok(())
                }
            })
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    fx
}

#[tokio::test]
async fn an_orphan_whose_method_never_started_is_not_rolled_back_when_it_says_so() {
    let fx = orphan_of_only_after_method(false).await;

    let factory = recording_factory(&fx.executed, Duration::ZERO);
    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    assert!(fx.executed.lock().unwrap().is_empty());
    let run = run_row(&fx, "run-orphan");
    assert_eq!(run["state"], serde_json::json!(run_state::ABORTED));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::NOT_NEEDED)
    );
}

#[tokio::test]
async fn an_orphan_whose_method_started_is_rolled_back_though_it_rolls_back_only_after() {
    let fx = orphan_of_only_after_method(true).await;

    let factory = recording_factory(&fx.executed, Duration::ZERO);
    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    assert_eq!(fx.executed.lock().unwrap().as_slice(), ["rollback-1"]);
}

#[tokio::test]
async fn a_daemon_run_calls_the_controls_its_definition_declares() {
    let toon: &'static str = Box::leak(
        TEST_TOON
            .replacen(
                "method[3]:",
                "controls[1]:
  - name: logger
    provider:
      type: native
      plugin: test
      function: noop
method[3]:",
                1,
            )
            .into_boxed_str(),
    );
    let fx = fixture_for(toon).await;

    run_through_the_queue(&fx, toon).await;

    let executed = fx.executed.lock().unwrap();
    assert!(
        executed.iter().any(|name| name == "control:logger"),
        "{executed:?}"
    );
}

#[tokio::test]
async fn a_late_stop_still_rolls_back_a_run_whose_method_ran() {
    let toon = only_after_method("ok");
    let fx = fixture_for(toon).await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "late-stop".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("late-stop", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (experiment, _) = prepare_run(toon, &HashMap::new(), &no_server_sources()).unwrap();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(RecordingExecutor {
        executed: Arc::clone(&fx.executed),
        delay: Duration::ZERO,
    });
    let controls = Arc::new(tumult_core::controls::ControlRegistry::new());
    let (journal, _) = run_to_its_end(&experiment, &executor, &controls).await;
    assert!(!journal.method_results.is_empty());

    let stop = CancellationToken::new();
    stop.cancel();
    complete_or_cleanup(
        &fx.ingest,
        "late-stop",
        &experiment,
        executor,
        controls,
        &stop,
        journal,
    )
    .await;

    assert_eq!(stored_journal(&fx)["rollback_count"], serde_json::json!(1));
    let executed = fx.executed.lock().unwrap();
    assert!(executed.contains(&"rollback-1".to_string()), "{executed:?}");
}

/// Run `toon` with the mark of its method written to a store that keeps no
/// audit, so the mark fails: the names of the steps that ran, and the
/// status of the run.
async fn run_whose_mark_fails(toon: &'static str) -> (Vec<String>, String) {
    let fx = fixture_for(toon).await;
    exec_write(&fx.ingest, |writer| {
        writer
            .execute("DROP TABLE run_audit", [])
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let (experiment, _) = prepare_run(toon, &HashMap::new(), &no_server_sources()).unwrap();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(RecordingExecutor {
        executed: Arc::clone(&fx.executed),
        delay: Duration::ZERO,
    });
    let token = CancellationToken::new();
    let controls = marking_the_method(&experiment, &executor, &fx.ingest, "marked", &token);
    let config = tumult_core::runner::RunConfig {
        cancellation_token: Some(token),
        ..tumult_core::runner::RunConfig::without_policy_file()
    };
    let journal = tokio::task::spawn_blocking(move || {
        tumult_core::runner::run_experiment(&experiment, &executor, &controls, &config)
    })
    .await
    .unwrap()
    .unwrap();
    let executed = fx.executed.lock().unwrap().clone();
    (executed, journal.status.to_string())
}

/// The mark can not be written, so the run stops before its first step.
/// No step started, so there is nothing to undo.
#[tokio::test]
async fn a_run_whose_method_mark_can_not_be_written_starts_no_step_and_no_rollback() {
    let (executed, status) = run_whose_mark_fails(only_after_method("ok")).await;

    // The check before, and its samples while the method would run.
    assert!(
        executed.iter().all(|name| name == "probe-1"),
        "{executed:?}"
    );
    assert_eq!(status, "interrupted");
}

/// A run after a crash whose stored rollback holds a `process` step that
/// the policy no longer lists, beside one it lists.
const TWO_UNDOS: &str = "title: two undos
method[1]:
  - name: fault
    activity_type: action
    provider:
      type: process
      path: \"true\"
rollbacks[2]:
  - name: undo
    activity_type: action
    provider:
      type: process
      path: \"true\"
      arguments[1]: never-listed
  - name: other-undo
    activity_type: action
    provider:
      type: process
      path: \"true\"
      arguments[1]: listed
";

#[tokio::test(flavor = "current_thread")]
async fn a_stored_rollback_the_policy_refuses_says_which_step_and_runs_the_others() {
    let fx = fixture_for(TWO_UNDOS).await;
    exec_write(&fx.ingest, |writer| {
        writer
            .insert_run(&NewRun {
                id: "refused".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.mark_run_started("refused", None))
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let experiment = tumult_core::engine::parse_experiment(TWO_UNDOS).unwrap();
    let policy = tumult_test_utils::tool_policy_allowing(
        fx._tmp.path(),
        [&experiment.rollbacks[1].provider],
    );
    let ran = Arc::new(Mutex::new(Vec::new()));
    let factory: ExecutorFactory = {
        let ran = ran.clone();
        Arc::new(move |env| {
            Arc::new(Noting {
                inner: tumult_exec::ProviderExecutor::new(policy.clone(), env),
                ran: ran.clone(),
            })
        })
    };
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumultd"),
    );

    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    assert_eq!(*ran.lock().unwrap(), ["other-undo"]);
    let run = run_row(&fx, "refused");
    assert_eq!(run["state"], serde_json::json!(run_state::ROLLBACK_PENDING));
    let error = run["error"].as_str().unwrap();
    assert!(error.starts_with("a fault may still be active"), "{error}");
    assert!(error.contains("step 'undo'"), "{error}");
    let trail = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_audit_trail("refused")
        .unwrap();
    let failed: Vec<_> = trail
        .iter()
        .filter(|row| row["event"] == "rollback_failed")
        .collect();
    assert_eq!(failed.len(), 1, "{trail:?}");
    assert_eq!(failed[0]["detail"], error, "{trail:?}");
    let logged = capture.local().events;
    assert!(
        logged.iter().any(|event| {
            let event = event.to_string();
            event.contains("tumult rollback retry") && event.contains("tumult tools allow-step")
        }),
        "{logged:?}"
    );
}

/// The real providers, and the names of the steps that succeeded.
struct Noting {
    inner: tumult_exec::ProviderExecutor,
    ran: Arc<Mutex<Vec<String>>>,
}

impl ActivityExecutor for Noting {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let outcome = self.inner.execute(activity);
        if outcome.success {
            self.ran.lock().unwrap().push(activity.name.clone());
        }
        outcome
    }

    fn clear_plan(
        &self,
        experiment: &Experiment,
    ) -> Result<
        Option<tumult_core::tool_policy::ToolPolicyRecord>,
        tumult_core::tool_policy::PlanRefusal,
    > {
        self.inner.clear_plan(experiment)
    }
}

/// A [`RecordingExecutor`] whose run has `traces`, and that answers `left`
/// when it is asked to end what a run left; `asked` keeps the traces.
struct Tracing {
    inner: RecordingExecutor,
    traces: Result<tumult_core::runner::RunTraces, String>,
    left: Result<(), NotEnded>,
    asked: Arc<Mutex<Vec<tumult_core::runner::RunTraces>>>,
    forgotten: Asked,
}

impl ActivityExecutor for Tracing {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.inner.execute(activity)
    }

    fn traces(&self) -> Result<Option<tumult_core::runner::RunTraces>, String> {
        self.traces.clone().map(Some)
    }

    fn end_left_behind(&self, traces: &tumult_core::runner::RunTraces) -> Result<(), NotEnded> {
        self.asked.lock().unwrap().push(traces.clone());
        self.left.clone()
    }

    fn end_own(&self) -> Result<(), NotEnded> {
        self.left.clone()
    }

    fn count_claims(&self, _traces: &tumult_core::runner::RunTraces) -> usize {
        2
    }

    fn forget(&self, traces: &tumult_core::runner::RunTraces) {
        self.forgotten.lock().unwrap().push(traces.clone());
    }
}

fn traces_of_a_run() -> tumult_core::runner::RunTraces {
    tumult_core::runner::RunTraces {
        folder: "/srv/private".into(),
        home: Some("/srv/home".into()),
        since: Some(9),
        open_claims: None,
        pids: Some(tumult_core::runner::PidPlace {
            boot: "a-boot".into(),
            machine: Some("a-machine".into()),
            init_start: Some(7),
            container: true,
            space: Some(5),
            ends_with_it: true,
            control_group: Some("a-group".into()),
        }),
    }
}

type Asked = Arc<Mutex<Vec<tumult_core::runner::RunTraces>>>;

fn tracing_factory(fx: &Fixture, left: Result<(), NotEnded>) -> (ExecutorFactory, Asked) {
    let (factory, asked, _) = tracing_factory_that_forgets(fx, left);
    (factory, asked)
}

/// [`tracing_factory`], with the traces whose folders were removed.
fn tracing_factory_that_forgets(
    fx: &Fixture,
    left: Result<(), NotEnded>,
) -> (ExecutorFactory, Asked, Asked) {
    let forgotten = Asked::default();
    let gone = Arc::clone(&forgotten);
    let asked = Asked::default();
    let (executed, kept) = (Arc::clone(&fx.executed), Arc::clone(&asked));
    let factory: ExecutorFactory = Arc::new(move |_| {
        Arc::new(Tracing {
            inner: RecordingExecutor {
                executed: Arc::clone(&executed),
                delay: Duration::ZERO,
            },
            traces: Ok(traces_of_a_run()),
            left: left.clone(),
            asked: Arc::clone(&kept),
            forgotten: Arc::clone(&gone),
        })
    });
    (factory, asked, forgotten)
}

/// Run the definition of `fx` as the worker does, then put the run back to
/// `running` with the plan the worker stored, as after a crash,
/// and apply `edit` to the lake. The steps that ran are forgotten.
async fn crashed_with_its_plan(fx: &Fixture, toon: &'static str, edit: &'static str) {
    insert_queued(fx, "traced").await;
    let semaphore = Arc::new(Semaphore::new(1));
    let item = WorkItem {
        run_id: "traced".into(),
        request: RunRequest {
            definition_toon: toon.into(),
            ..request()
        },
        approval: None,
        _permit: semaphore.try_acquire_owned().unwrap(),
    };
    let (factory, _) = tracing_factory(fx, Ok(()));
    process(item, &shared(fx), &factory).await;
    exec_write(&fx.ingest, move |writer| {
        writer
            .execute("UPDATE runs SET state = 'running' WHERE id = 'traced'", [])
            .and_then(|_| writer.execute(edit, []))
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    fx.executed.lock().unwrap().clear();
}

/// An edit that changes nothing.
const NO_EDIT: &str = "UPDATE runs SET state = 'running' WHERE id = 'traced'";

#[tokio::test]
async fn a_recovery_ends_what_the_run_left_by_the_traces_its_worker_stored() {
    let fx = fixture().await;
    crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
    let (factory, asked) = tracing_factory(&fx, Ok(()));

    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    // Before its rollback, and after it.
    assert_eq!(
        *asked.lock().unwrap(),
        [traces_of_a_run(), traces_of_a_run()]
    );
    assert_eq!(*fx.executed.lock().unwrap(), ["rollback-1"]);
    let run = run_row(&fx, "traced");
    assert_eq!(run["state"], serde_json::json!(run_state::ABORTED), "{run}");
}

/// The rollbacks still run, and the run waits: also when its method never
/// started, and when the stored traces can not be read.
#[tokio::test]
async fn a_recovery_that_can_not_tell_what_the_run_left_never_completes_the_rollback() {
    const NO_MARK: &str = "DELETE FROM run_audit WHERE event = 'method_started'";
    const NOT_TRACES: &str =
        "UPDATE run_recovery_plans SET plan_json = json_merge_patch(plan_json, '{\"traces\": 5}')";
    for (toon, edit, left, want) in [
        (
            TEST_TOON,
            NO_EDIT,
            Err(NotEnded::StillRuns("it still runs".into())),
            1,
        ),
        (
            only_after_method("ok"),
            NO_MARK,
            Err(NotEnded::StillRuns("it still runs".into())),
            0,
        ),
        (TEST_TOON, NOT_TRACES, Ok(()), 1),
    ] {
        let fx = fixture_for(toon).await;
        crashed_with_its_plan(&fx, toon, edit).await;
        let (factory, _) = tracing_factory(&fx, left);

        reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
            .await
            .unwrap();

        let run = run_row(&fx, "traced");
        assert_eq!(
            run["state"],
            serde_json::json!(run_state::ROLLBACK_PENDING),
            "{edit}: {run}"
        );
        let error = run["error"].as_str().unwrap();
        assert!(error.starts_with("a fault may still be active"), "{error}");
        let events = audit_events(&fx, "traced");
        assert!(
            events.contains(&"rollback_failed".to_string()),
            "{events:?}"
        );
        assert!(
            !events.contains(&"rollback_completed".to_string()),
            "{events:?}"
        );
        assert_eq!(fx.executed.lock().unwrap().len(), want, "{edit}");
    }
}

/// A recovery stores where its own steps run before the first of them, so the
/// next start finds what they left.
#[tokio::test]
async fn a_recovery_stores_its_own_traces_with_the_run() {
    let fx = fixture().await;
    crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
    let (factory, _) = tracing_factory(&fx, Err(NotEnded::StillRuns("it still runs".into())));

    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    let waiting = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .active_runs()
        .unwrap();
    let plan = &waiting[0]["recovery_plan_json"];
    // Each place was not clean, so its claims count for the next look.
    let own = serde_json::json!(tumult_core::runner::RunTraces {
        open_claims: Some(2),
        ..traces_of_a_run()
    });
    assert_eq!(plan["traces"], own, "the traces of the run stay");
    assert_eq!(plan["recoveries"], serde_json::json!([own]));
    assert!(plan["definition"].is_object(), "{plan}");
}

/// A run that waits and whose claims count for the next look says so in its
/// plan: a folder that is gone then is no proof.
#[tokio::test]
async fn the_claims_that_an_executor_kept_are_marked_in_the_plan_of_its_run() {
    for open in [None, Some(2)] {
        let fx = fixture().await;
        crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
        let executor: Arc<dyn ActivityExecutor> = Arc::new(Tracing {
            inner: RecordingExecutor {
                executed: Arc::clone(&fx.executed),
                delay: Duration::ZERO,
            },
            traces: Ok(tumult_core::runner::RunTraces {
                open_claims: open,
                ..traces_of_a_run()
            }),
            left: Ok(()),
            asked: Asked::default(),
            forgotten: Asked::default(),
        });

        super::places::keep_claims(&fx.ingest, "traced", &executor).await;

        let runs = Store::at(&fx.db_path)
            .read_only()
            .unwrap()
            .active_runs()
            .unwrap();
        let marked = &runs[0]["recovery_plan_json"]["traces"]["open_claims"];
        assert_eq!(marked.as_u64(), open.map(|claims| claims as u64));
    }
}

/// An executor whose second judge of the plan, the one of the runner, panics.
struct Panics {
    judged: std::sync::atomic::AtomicUsize,
    looked: Arc<std::sync::atomic::AtomicBool>,
}

impl ActivityExecutor for Panics {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        unreachable!("no step runs: {}", activity.name)
    }

    fn clear_plan(
        &self,
        _experiment: &tumult_core::types::Experiment,
    ) -> Result<
        Option<tumult_core::tool_policy::ToolPolicyRecord>,
        tumult_core::tool_policy::PlanRefusal,
    > {
        let before = self
            .judged
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(before, 0, "the runner of this test panics");
        Ok(None)
    }

    fn end_own(&self) -> Result<(), NotEnded> {
        self.looked.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// Nobody settles a run whose runner panicked: the worker looks at what it
/// left, and the run waits.
#[tokio::test]
async fn a_run_whose_runner_panicked_is_looked_at_and_waits() {
    let fx = fixture().await;
    insert_queued(&fx, "panics").await;
    let looked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::clone(&looked);
    let factory: ExecutorFactory = Arc::new(move |_| {
        Arc::new(Panics {
            judged: std::sync::atomic::AtomicUsize::new(0),
            looked: Arc::clone(&seen),
        })
    });
    let semaphore = Arc::new(Semaphore::new(1));
    let item = WorkItem {
        run_id: "panics".into(),
        request: request(),
        approval: None,
        _permit: semaphore.try_acquire_owned().unwrap(),
    };

    process(item, &shared(&fx), &factory).await;

    assert!(looked.load(std::sync::atomic::Ordering::SeqCst));
    let run = run_row(&fx, "panics");
    assert_eq!(run["state"], run_state::ROLLBACK_PENDING, "{run}");
}

/// The folders of a run go when it is over or a person closes it, and stay
/// while it waits.
#[tokio::test]
async fn the_folders_of_a_run_go_once_it_is_over() {
    let runs = || Err(NotEnded::StillRuns("it still runs".into()));
    for (left, close, gone) in [(Ok(()), false, 2), (runs(), false, 0), (runs(), true, 3)] {
        let fx = fixture().await;
        crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
        let (factory, _, forgotten) = tracing_factory_that_forgets(&fx, left);
        reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
            .await
            .unwrap();
        if close {
            assert!(forgotten.lock().unwrap().is_empty(), "the run waits");
            super::reconcile::retry_rollback(
                &fx.ingest,
                &fx.db_path,
                &factory,
                &no_server_sources(),
                "traced",
                Some("admin-7"),
                true,
            )
            .await
            .unwrap();
        }

        // The run, each recovery that left something, and the last one.
        assert_eq!(forgotten.lock().unwrap().len(), gone, "close: {close}");
    }
}

/// A recovery that can not be found after a crash runs its rollback, for
/// the fault may be active, and does not say that it is done.
#[tokio::test]
async fn a_recovery_that_can_not_store_its_traces_does_not_complete() {
    let fx = fixture().await;
    crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
    let executed = Arc::clone(&fx.executed);
    let factory: ExecutorFactory = Arc::new(move |_| {
        Arc::new(Tracing {
            inner: RecordingExecutor {
                executed: Arc::clone(&executed),
                delay: Duration::ZERO,
            },
            traces: Err("no folder".into()),
            left: Ok(()),
            asked: Asked::default(),
            forgotten: Asked::default(),
        })
    });

    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    assert_eq!(*fx.executed.lock().unwrap(), ["rollback-1"]);
    let run = run_row(&fx, "traced");
    assert_eq!(
        run["state"],
        serde_json::json!(run_state::ROLLBACK_PENDING),
        "{run}"
    );
    let error = run["error"].as_str().unwrap();
    assert!(error.contains("could not store"), "{error}");
}

/// A queue of a daemon whose executor answers `left`.
fn tracing_queue(fx: &Fixture, left: Result<(), NotEnded>) -> RunQueue {
    RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        tracing_factory(fx, left).0,
    )
}

/// Nobody can check. The start leaves the run pending; the retry of a
/// person ends it, with the words of what ran. A run whose method never
/// started ran no rollback step, and says that.
#[tokio::test]
async fn a_retry_of_a_person_ends_a_run_that_nobody_could_check() {
    const NO_MARK: &str = "DELETE FROM run_audit WHERE event = 'method_started'";
    let unknown = || Err(NotEnded::Unknown("nothing tells".into()));
    for (toon, edit, ran) in [
        (TEST_TOON, NO_EDIT, true),
        (only_after_method("ok"), NO_MARK, false),
    ] {
        let fx = fixture_for(toon).await;
        crashed_with_its_plan(&fx, toon, edit).await;
        let (factory, _) = tracing_factory(&fx, unknown());
        reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
            .await
            .unwrap();
        assert_eq!(
            run_row(&fx, "traced")["state"],
            serde_json::json!(run_state::ROLLBACK_PENDING)
        );

        let retried = tracing_queue(&fx, unknown())
            .retry_rollback("traced", Some("admin-7"))
            .await
            .unwrap();

        let RetriedRollback::Unchecked(text) = retried else {
            panic!("{retried:?}");
        };
        let steps = if ran {
            "the rollback steps ran, on a retry by admin-7"
        } else {
            "no step of the method started, so no rollback step ran, on a retry by admin-7"
        };
        assert!(text.starts_with(steps), "{text}");
        assert!(text.contains("nobody could check"), "{text}");
        let run = run_row(&fx, "traced");
        assert_eq!(run["state"], serde_json::json!(run_state::ABORTED), "{run}");
        assert_eq!(run["error"], serde_json::json!(text), "{run}");
        let status = if ran {
            rollback_status::COMPLETED
        } else {
            rollback_status::NOT_NEEDED
        };
        assert_eq!(run["rollback_status"], serde_json::json!(status), "{run}");
        let trail = Store::at(&fx.db_path)
            .read_only()
            .unwrap()
            .run_audit_trail("traced")
            .unwrap();
        let asked: Vec<_> = trail
            .iter()
            .filter(|row| row["event"] == "rollback_started")
            .map(|row| row["detail"].as_str().unwrap())
            .collect();
        if ran {
            assert_eq!(asked, ["orphan recovery", "retry by an admin"]);
        } else {
            assert!(asked.is_empty(), "{asked:?}");
        }
        let last = trail.last().unwrap();
        assert_eq!(last["event"], run_state::ABORTED, "{last}");
        assert_eq!(last["actor"], "admin-7", "{last}");
        assert_eq!(last["detail"], serde_json::json!(text), "{last}");
        assert_eq!(
            audit_events(&fx, "traced").contains(&"rollback_completed".to_string()),
            ran
        );
    }
}

/// A process still runs: a retry of a person does not end the run, and a
/// close does, with who closed it.
#[tokio::test]
async fn a_process_that_still_runs_keeps_a_run_pending_until_a_person_closes_it() {
    let fx = fixture().await;
    crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
    let runs = || Err(NotEnded::StillRuns("it still runs".into()));
    let (factory, _) = tracing_factory(&fx, runs());
    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();
    let queue = tracing_queue(&fx, runs());

    let retried = queue.retry_rollback("traced", None).await;
    assert_eq!(retried, Ok(RetriedRollback::StillPending));
    let closed = queue.close_rollback("traced", None).await.unwrap();

    let RetriedRollback::Closed(text) = closed else {
        panic!("{closed:?}");
    };
    assert_eq!(
        text,
        "closed by a person without a sign-in with its rollback not complete: a fault may still \
         be active: it still runs"
    );
    let run = run_row(&fx, "traced");
    assert_eq!(run["state"], serde_json::json!(run_state::ABORTED), "{run}");
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::FAILED),
        "{run}"
    );
    assert!(audit_events(&fx, "traced").contains(&"rollback_closed".to_string()));
}

/// A close first tries again: a rollback that completes now is complete.
#[tokio::test]
async fn a_close_of_a_rollback_that_completes_now_says_completed() {
    let fx = fixture().await;
    crashed_with_its_plan(&fx, TEST_TOON, NO_EDIT).await;
    let runs = Err(NotEnded::StillRuns("it still runs".into()));
    let (factory, _) = tracing_factory(&fx, runs);
    reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
        .await
        .unwrap();

    let closed = tracing_queue(&fx, Ok(()))
        .close_rollback("traced", Some("admin-7"))
        .await;

    assert_eq!(closed, Ok(RetriedRollback::Completed));
    assert!(!audit_events(&fx, "traced").contains(&"rollback_closed".to_string()));
}

/// Without traces, only a run that starts no program is known to have left
/// nothing.
#[tokio::test]
async fn a_run_of_an_earlier_version_is_checked_by_whether_it_starts_a_program() {
    const NO_TRACES: &str = "UPDATE run_recovery_plans \
        SET plan_json = json_merge_patch(plan_json, '{\"traces\": null}')";
    let with_a_script: &'static str = Box::leak(
        TEST_TOON
            .replacen(
                "      type: native\n      plugin: test\n      function: noop",
                "      type: script\n      plugin: test\n      function: noop",
                1,
            )
            .into_boxed_str(),
    );
    let with_a_load: &'static str = Box::leak(
        TEST_TOON
            .replacen(
                "method[3]:",
                "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/\"\n  vus: 1\n  \
                 duration_s: 0.1\nmethod[3]:",
                1,
            )
            .into_boxed_str(),
    );
    for (toon, want) in [
        (TEST_TOON, run_state::ABORTED),
        (with_a_script, run_state::ROLLBACK_PENDING),
        (with_a_load, run_state::ROLLBACK_PENDING),
    ] {
        let fx = fixture_for(toon).await;
        crashed_with_its_plan(&fx, toon, NO_TRACES).await;
        let (factory, asked) = tracing_factory(&fx, Ok(()));

        reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
            .await
            .unwrap();

        assert!(asked.lock().unwrap().is_empty());
        let run = run_row(&fx, "traced");
        assert_eq!(run["state"], serde_json::json!(want), "{toon}: {run}");
    }
}

/// An executor that can make no folder to trace its run by.
struct Untraceable(RecordingExecutor);

impl ActivityExecutor for Untraceable {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.0.execute(activity)
    }

    fn traces(&self) -> Result<Option<tumult_core::runner::RunTraces>, String> {
        Err("the folder of the run could not be made".into())
    }
}

/// A run that nobody could find after a crash does not start.
#[tokio::test]
async fn a_run_that_can_not_be_traced_fails_before_its_first_step() {
    let fx = fixture().await;
    insert_queued(&fx, "untraced").await;
    let semaphore = Arc::new(Semaphore::new(1));
    let item = WorkItem {
        run_id: "untraced".into(),
        request: request(),
        approval: None,
        _permit: semaphore.try_acquire_owned().unwrap(),
    };
    let executed = Arc::clone(&fx.executed);
    let factory: ExecutorFactory = Arc::new(move |_| {
        Arc::new(Untraceable(RecordingExecutor {
            executed: Arc::clone(&executed),
            delay: Duration::ZERO,
        }))
    });

    process(item, &shared(&fx), &factory).await;

    let run = run_row(&fx, "untraced");
    assert_eq!(run["state"], serde_json::json!(run_state::FAILED), "{run}");
    assert_eq!(run["error"], "the folder of the run could not be made");
    assert!(fx.executed.lock().unwrap().is_empty());
}

/// A [`RecordingExecutor`] whose plan uses the tools `tools` as they are now.
struct ToolsExecutor {
    inner: RecordingExecutor,
    tools: Arc<Mutex<binding::Tools>>,
}

impl ActivityExecutor for ToolsExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.inner.execute(activity)
    }

    fn tools_of(
        &self,
        experiment: &Experiment,
    ) -> Result<binding::Tools, tumult_core::tool_policy::PlanRefusal> {
        assert_eq!(
            experiment.rollbacks.len(),
            1,
            "it reads the tools of the plan"
        );
        Ok(self.tools.lock().unwrap().clone())
    }
}

fn tools_factory(fx: &Fixture, tools: &Arc<Mutex<binding::Tools>>) -> ExecutorFactory {
    let (executed, tools) = (Arc::clone(&fx.executed), Arc::clone(tools));
    Arc::new(move |_| {
        Arc::new(ToolsExecutor {
            inner: RecordingExecutor {
                executed: Arc::clone(&executed),
                delay: Duration::ZERO,
            },
            tools: Arc::clone(&tools),
        })
    })
}

fn one_tool(digest: &str) -> binding::Tools {
    binding::Tools::from([("acme".to_string(), digest.to_string())])
}

/// A queue whose plans use `tools`, and a run of it that waits for its
/// approval in tier T3.
async fn waiting_with_tools(
    fx: &Fixture,
    tools: &Arc<Mutex<binding::Tools>>,
) -> (RunQueue, String) {
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        tools_factory(fx, tools),
    );
    queue.knows_effects(crate::test_effects::by_the_label());
    let run_id = queue
        .request_gated(request(), crate::approvals::Tier::T3, Some("alice".into()))
        .await
        .unwrap();
    (queue, run_id)
}

/// An administrator binds the plan after the run was asked for, which gives
/// it a lower tier. A changed tool binds the request again and keeps the
/// tier the run was asked for with.
#[tokio::test]
async fn a_request_that_is_bound_again_never_gets_a_lower_tier() {
    let fx = fixture().await;
    let tools = Arc::new(Mutex::new(one_tool("1")));
    let (queue, run_id) = waiting_with_tools(&fx, &tools).await;
    let (experiment, injected) =
        prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let hash = crate::execution_policy::execution_hash(&experiment, &injected).unwrap();
    std::fs::write(
        fx.db_path.with_extension("execution-bindings.json"),
        serde_json::json!([{"sha256": hash, "env": "dev", "target": null}]).to_string(),
    )
    .unwrap();
    let run = crate::execution_policy::RunToJudge {
        plan: &experiment,
        injected: &injected,
        env: "dev",
        target: None,
    };
    let now = queue.judge(run, false).unwrap();
    assert_ne!(now.tier, crate::approvals::Tier::T3);

    approve(&fx, &run_id, "bob").await;
    *tools.lock().unwrap() = one_tool("2");
    queue.dispatch_approved(&run_id).await.unwrap();
    await_event(&fx, &run_id, "approval_voided").await;

    let request = approval_row(&fx, &run_id);
    assert_eq!(request["tools"], serde_json::json!({"acme": "2"}));
    assert_eq!(request["binding"], 2);
    assert_eq!(request["tier"], "T3");
}

/// An admin allowed the test with the tool as it was. A changed tool makes
/// the next run wait, and one that changes while a run is queued stops it
/// before its first step, with the name of the tool.
#[tokio::test]
async fn an_allowed_test_whose_tool_changed_starts_no_run_alone() {
    let fx = fixture().await;
    let file = fx.db_path.with_extension("execution-bindings.json");
    std::fs::write(&file, "[]").unwrap();
    let tools = Arc::new(Mutex::new(one_tool("1")));
    let (queue, _) = waiting_with_tools(&fx, &tools).await;
    queue.runs_in(Some("lab".into()));
    let (plan, injected) = prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let hash = crate::execution_policy::execution_hash(&plan, &injected).unwrap();
    let click = crate::bindings::Binding {
        sha256: hash.clone(),
        env: "dev".into(),
        bound_by: Some("root".into()),
        tools: Some(one_tool("1")),
        ..Default::default()
    };
    crate::bindings::add(&fx.db_path, click).unwrap();
    let run = crate::execution_policy::RunToJudge {
        plan: &plan,
        injected: &injected,
        env: "dev",
        target: None,
    };
    let alone = || queue.judge(run, false).unwrap().starts_alone(false);
    assert!(alone().is_some());
    // What a click changes, for this queue on this server.
    assert_eq!(queue.known(&plan, "dev").tools, Some(one_tool("1")));
    assert!(!queue.once_allowed(run, false).needs_approval);
    assert!(queue.once_allowed(run, true).needs_approval);
    queue.runs_in(None);
    assert!(queue.once_allowed(run, false).needs_approval);
    queue.runs_in(Some("lab".into()));
    let asked = || queue.enqueue_checked(request(), Some("alice".into()), Some(hash.clone()));
    let id = asked().await.unwrap();
    await_state(&fx, &id, "passed").await;

    *tools.lock().unwrap() = one_tool("2");
    assert_eq!(alone(), None);
    // It was judged a moment before the change: nothing is stored, and no run
    // without an approval and without a reason comes to be.
    let before = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .runs(None, 50)
        .unwrap()
        .len();
    let Err(EnqueueError::Store(said)) = asked().await else {
        panic!("it was queued");
    };
    assert!(said.contains("ask for the run again"), "{said}");
    let after = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .runs(None, 50)
        .unwrap()
        .len();
    assert_eq!(before, after);
}

/// The tool changes after the run was queued: the worker sees it.
#[tokio::test]
async fn a_queued_run_of_an_allowed_test_sees_that_a_tool_changed() {
    let fx = fixture().await;
    let tools = Arc::new(Mutex::new(one_tool("1")));
    let executor = tools_factory(&fx, &tools)(HashMap::new());
    let (plan, injected) = prepare_run(TEST_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let click = crate::bindings::Binding {
        sha256: crate::execution_policy::execution_hash(&plan, &injected).unwrap(),
        env: "dev".into(),
        bound_by: Some("root".into()),
        tools: Some(one_tool("1")),
        ..Default::default()
    };
    let file = fx.db_path.with_extension("execution-bindings.json");
    std::fs::write(&file, serde_json::to_string(&[click]).unwrap()).unwrap();
    let mut shared = shared(&fx);
    shared.factory = tools_factory(&fx, &tools);
    *shared.own_environment.write().unwrap() = Some("lab".into());
    let new_run = NewRun {
        id: "r-1".into(),
        registry_id: "reg-1".into(),
        params_json: None,
        queued_at_ns: 1,
        actor: Some("alice".into()),
    };
    let hash = crate::execution_policy::execution_hash(&plan, &injected).unwrap();
    let context = request().context(&hash);
    exec_write(&fx.ingest, move |writer| {
        let why = Some("root allowed this test in dev");
        writer
            .insert_allowed_run(&new_run, Some(&context), None, why)
            .map_err(|e| e.to_string())
    })
    .await
    .unwrap();
    let check = || {
        worker::validate_dispatch_context(
            &shared,
            "r-1",
            &request(),
            (&plan, &injected),
            executor.as_ref(),
        )
    };
    assert_eq!(check(), Ok(()));
    *tools.lock().unwrap() = one_tool("2");
    let said = check().unwrap_err();
    assert!(
        said.contains("the tool acme changed since an admin allowed"),
        "{said}"
    );
}

/// An approver released the run in its low tier. Its binding is gone when it
/// would start, so an admin has to approve it: it does not start.
#[tokio::test]
async fn an_approval_of_a_low_tier_starts_no_run_that_needs_a_higher_one() {
    for (removed, ends) in [(false, "passed"), (true, "failed")] {
        let fx = fixture().await;
        let tools = Arc::new(Mutex::new(one_tool("1")));
        let (queue, _) = waiting_with_tools(&fx, &tools).await;
        let tier = crate::approvals::Tier::T1;
        let asked = queue.request_gated(request(), tier, Some("alice".into()));
        let run_id = asked.await.unwrap();
        approve(&fx, &run_id, "bob").await;
        if removed {
            let file = fx.db_path.with_extension("execution-bindings.json");
            std::fs::write(file, "[]").unwrap();
        }
        queue.dispatch_approved(&run_id).await.unwrap();
        await_state(&fx, &run_id, ends).await;
        let reader = Store::at(&fx.db_path).read_only().unwrap();
        let run = reader.run_get(&run_id).unwrap().unwrap();
        let error = run["error"].as_str().unwrap_or_default();
        assert_eq!(error.contains("a higher approval tier"), removed, "{run}");
    }
}

/// A [`ToolsExecutor`] whose policy refuses the plan once `refuses` is set,
/// and then knows no tool of it.
struct RefusingExecutor {
    tools: ToolsExecutor,
    refuses: Arc<std::sync::atomic::AtomicBool>,
}

impl ActivityExecutor for RefusingExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.tools.execute(activity)
    }

    fn tools_of(
        &self,
        experiment: &Experiment,
    ) -> Result<binding::Tools, tumult_core::tool_policy::PlanRefusal> {
        if self.refuses.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(binding::Tools::new());
        }
        self.tools.tools_of(experiment)
    }

    fn refusals_of(&self, _experiment: &Experiment) -> Vec<tumult_core::tool_policy::PlanRefusal> {
        let refusal = tumult_core::tool_policy::PlanRefusal::NotTaken("the entry expired".into());
        let refuses = self.refuses.load(std::sync::atomic::Ordering::SeqCst);
        refuses.then_some(refusal).into_iter().collect()
    }
}

/// The detail of the audit event `event` of the run `run_id`.
fn detail_of(fx: &Fixture, run_id: &str, event: &str) -> String {
    let reader = Store::at(&fx.db_path).read_only().unwrap();
    let trail = reader.run_audit_trail(run_id).unwrap();
    let found = trail.iter().find(|row| row["event"] == event);
    found.unwrap()["detail"].as_str().unwrap().to_string()
}

/// A tool that changed is named. A tool that the policy lets no step use any
/// more did not change, so the trail gives the reason of the policy.
#[tokio::test]
async fn the_trail_says_why_an_approval_is_void() {
    for (refuses, why) in [
        (false, "the tool acme changed since the request: pin "),
        (true, "the entry expired: pin "),
    ] {
        let fx = fixture().await;
        let tools = Arc::new(Mutex::new(one_tool("1")));
        let ends = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (executed, used, ended) = (
            Arc::clone(&fx.executed),
            Arc::clone(&tools),
            Arc::clone(&ends),
        );
        let queue = RunQueue::spawn(
            fx.ingest.clone(),
            fx.db_path.clone(),
            RunQueueConfig {
                concurrency: 1,
                queue_depth: 4,
                sweep_interval: Duration::from_secs(3600),
            },
            Arc::new(move |_| {
                Arc::new(RefusingExecutor {
                    tools: ToolsExecutor {
                        inner: RecordingExecutor {
                            executed: Arc::clone(&executed),
                            delay: Duration::ZERO,
                        },
                        tools: Arc::clone(&used),
                    },
                    refuses: Arc::clone(&ended),
                })
            }),
        );
        let run_id = queue
            .request_gated(request(), crate::approvals::Tier::T3, Some("alice".into()))
            .await
            .unwrap();
        approve(&fx, &run_id, "bob").await;
        ends.store(refuses, std::sync::atomic::Ordering::SeqCst);
        *tools.lock().unwrap() = one_tool("2");

        queue.dispatch_approved(&run_id).await.unwrap();
        await_event(&fx, &run_id, "approval_voided").await;

        let detail = detail_of(&fx, &run_id, "approval_voided");
        assert!(detail.starts_with(why), "{detail}");
        assert!(
            detail.contains(" is void, the request binds pin "),
            "{detail}"
        );
    }
}

/// The request is bound again between the read and the write of a dispatch.
/// The writer is held, so the two writes come in that order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dispatch_of_a_request_that_was_bound_again_leaves_the_run_waiting() {
    let fx = fixture().await;
    let tools = Arc::new(Mutex::new(one_tool("1")));
    let (queue, run_id) = waiting_with_tools(&fx, &tools).await;
    approve(&fx, &run_id, "bob").await;
    let row = approval_row(&fx, &run_id);
    let reader = Store::at(&fx.db_path).read_only().unwrap();
    let pin = row["pin_hash"].as_str().unwrap().to_string();
    let rebind = tumult_lake::NewBinding {
        run_id: run_id.clone(),
        old: bound(&pin, 1),
        pin_hash: pin,
        tools: one_tool("1"),
        tier: "T3".into(),
        execution_hash: reader.run_execution_hash(&run_id).unwrap().unwrap(),
        event: "request_changed",
        detail: "a tool changed".into(),
        actor: Some("carol".into()),
        by_the_worker: false,
    };
    // The rebind holds the writer until the write of the dispatch waits
    // behind it: the dispatch read the request before that.
    let queued = fx.ingest.clone();
    let (entered, holds) = tokio::sync::oneshot::channel();
    let rebinds = exec_write(&fx.ingest, move |writer| {
        entered.send(()).map_err(|()| "no one waits".to_string())?;
        tokio::task::block_in_place(|| {
            while queued.queued() == 0 {
                // sleep: interval of the poll for the write behind this one
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        writer.bind_again(&rebind).map_err(|e| e.to_string())
    });
    let dispatches = async {
        holds.await.unwrap();
        queue.dispatch_approved(&run_id).await
    };
    let (rebound, dispatched) = tokio::join!(rebinds, dispatches);

    rebound.unwrap();
    assert!(
        matches!(dispatched, Err(DispatchError::BoundAgain)),
        "{dispatched:?}"
    );
    assert_eq!(run_row(&fx, &run_id)["state"], run_state::PENDING_APPROVAL);
}

/// The rollback after a restart runs with the tools of now, as a fault may
/// be active, and the audit trail names the tool that is not as approved.
#[tokio::test]
async fn a_rollback_after_a_restart_with_a_changed_tool_runs_and_is_audited() {
    for (digest, noted) in [("1", false), ("2", true)] {
        let fx = fixture().await;
        let tools = Arc::new(Mutex::new(one_tool("1")));
        let (_queue, run_id) = waiting_with_tools(&fx, &tools).await;
        let id = run_id.clone();
        exec_write(&fx.ingest, move |writer| {
            writer
                .set_run_state(&id, run_state::QUEUED)
                .and_then(|()| writer.mark_run_started(&id, None))
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap();
        *tools.lock().unwrap() = one_tool(digest);

        let factory = tools_factory(&fx, &tools);
        reconcile_orphans(&fx.ingest, &fx.db_path, &factory, &no_server_sources())
            .await
            .unwrap();

        assert_eq!(fx.executed.lock().unwrap().as_slice(), ["rollback-1"]);
        let events = audit_events(&fx, &run_id);
        assert_eq!(
            events.contains(&"rollback_tools_changed".to_string()),
            noted,
            "{events:?}"
        );
    }
}

/// An executor that knows the tools of a plan and refuses the plan.
struct RefusingWithTools;

impl ActivityExecutor for RefusingWithTools {
    fn execute(&self, _activity: &Activity) -> ActivityOutcome {
        unreachable!("a refused plan runs no step")
    }

    fn refusals_of(&self, _experiment: &Experiment) -> Vec<tumult_core::tool_policy::PlanRefusal> {
        vec![tumult_core::tool_policy::PlanRefusal::NotTaken(
            "no policy".into(),
        )]
    }

    fn tools_of(
        &self,
        _experiment: &Experiment,
    ) -> Result<binding::Tools, tumult_core::tool_policy::PlanRefusal> {
        Ok(one_tool("1"))
    }
}

#[tokio::test]
async fn a_refused_plan_shows_no_tools() {
    let fx = fixture().await;
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: Duration::from_secs(3600),
        },
        Arc::new(|_| Arc::new(RefusingWithTools)),
    );
    let plan = tumult_core::engine::parse_experiment(TEST_TOON).unwrap();

    let (refusals, tools) = queue.judge_plan(TEST_TOON, &HashMap::new(), &plan, &plan, None);

    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert!(tools.is_empty(), "{tools:?}");
}

/// Reads a file that a `process` argument names, and uses a tool.
const NAMES_A_FILE: &str = r#"
title: a file of an argument
method[1]:
  - name: look
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[1]: a.log
rollbacks[1]:
  - name: undo
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
"#;

/// A [`Tracing`] that kept two claims, and whose plan uses `tools`, when it
/// can read them.
struct KeepsClaims {
    traced: Tracing,
    tools: Arc<Mutex<Option<binding::Tools>>>,
}

impl ActivityExecutor for KeepsClaims {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.traced.execute(activity)
    }

    fn traces(&self) -> Result<Option<tumult_core::runner::RunTraces>, String> {
        self.traced.traces()
    }

    fn tools_of(
        &self,
        _experiment: &Experiment,
    ) -> Result<binding::Tools, tumult_core::tool_policy::PlanRefusal> {
        let tools = self.tools.lock().unwrap().clone();
        tools.ok_or_else(|| tumult_core::tool_policy::PlanRefusal::NotTaken("no tools".into()))
    }
}

/// Each way out of a worker that the check of an approval added marks the
/// claims that the executor kept, before the run gets its state.
#[tokio::test]
async fn a_way_out_of_the_check_of_an_approval_marks_the_claims() {
    const FILE: &str = "file 1 of method step 1";
    // What the approval of the run needs can not be written.
    const NOT_STORED: &str = "DROP TABLE approval_decisions";
    const STORED: &str = "SELECT 1";
    let tools = |file: &str, tool: &str| {
        let of = |(name, digest): (&str, &str)| (name.to_string(), digest.to_string());
        Some(binding::Tools::from([(FILE, file), ("acme", tool)].map(of)))
    };
    let waits = run_state::PENDING_APPROVAL;
    for (what, now, glass, edit, state) in [
        (
            "the approval is void",
            tools("1", "2"),
            false,
            STORED,
            waits,
        ),
        (
            "void, not stored",
            tools("1", "2"),
            false,
            NOT_STORED,
            "failed",
        ),
        (
            "a file under glass",
            tools("2", "1"),
            true,
            STORED,
            "passed",
        ),
        (
            "a file, not stored",
            tools("2", "1"),
            true,
            NOT_STORED,
            "failed",
        ),
        ("a tool under glass", tools("1", "2"), true, STORED, waits),
        ("no tools", None, false, STORED, "failed"),
    ] {
        let fx = fixture_for(NAMES_A_FILE).await;
        let used = Arc::new(Mutex::new(tools("1", "1")));
        let (executed, read) = (Arc::clone(&fx.executed), Arc::clone(&used));
        let factory: ExecutorFactory = Arc::new(move |_| {
            Arc::new(KeepsClaims {
                traced: Tracing {
                    inner: RecordingExecutor {
                        executed: Arc::clone(&executed),
                        delay: Duration::ZERO,
                    },
                    traces: Ok(tumult_core::runner::RunTraces {
                        open_claims: Some(2),
                        ..traces_of_a_run()
                    }),
                    left: Ok(()),
                    asked: Asked::default(),
                    forgotten: Asked::default(),
                },
                tools: Arc::clone(&read),
            })
        });
        let asked = || RunRequest {
            definition_toon: NAMES_A_FILE.into(),
            ..request()
        };
        let queue = RunQueue::spawn(
            fx.ingest.clone(),
            fx.db_path.clone(),
            RunQueueConfig {
                concurrency: 1,
                queue_depth: 4,
                sweep_interval: Duration::from_secs(3600),
            },
            Arc::clone(&factory),
        );
        let run_id = queue
            .request_gated(asked(), crate::approvals::Tier::T3, None)
            .await
            .unwrap();
        let pin = approval_row(&fx, &run_id)["pin_hash"]
            .as_str()
            .unwrap()
            .to_string();
        let id = run_id.clone();
        exec_write(&fx.ingest, move |writer| {
            if glass {
                writer
                    .mark_break_glass(&id, "admin", "prod down; restore now")
                    .map_err(|e| e.to_string())?;
            }
            // The run that goes on stores its plan itself.
            if state != "passed" {
                let plan = format!(
                    "INSERT INTO run_recovery_plans (run_id, plan_json) \
                     VALUES ('{id}', '{{\"traces\":{{}}}}')"
                );
                writer.execute(&plan, []).map_err(|e| e.to_string())?;
            }
            writer
                .set_run_state(&id, run_state::QUEUED)
                .map_err(|e| e.to_string())?;
            writer
                .execute(edit, [])
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap();
        *used.lock().unwrap() = now;
        let semaphore = Arc::new(Semaphore::new(1));
        let item = WorkItem {
            run_id: run_id.clone(),
            request: asked(),
            approval: Some(bound(&pin, 1)),
            _permit: semaphore.try_acquire_owned().unwrap(),
        };

        process(item, &shared(&fx), &factory).await;

        let run = run_row(&fx, &run_id);
        assert_eq!(run["state"], state, "{what}: {run}");
        let plan = "SELECT CAST(plan_json->>'$.traces.open_claims' AS INTEGER) AS claims \
                    FROM run_recovery_plans";
        let marked = Store::at(&fx.db_path)
            .read_only()
            .unwrap()
            .query_json_rows(plan)
            .unwrap();
        assert_eq!(marked, [serde_json::json!({"claims": 2})], "{what}");
        let ran = !fx.executed.lock().unwrap().is_empty();
        assert_eq!(ran, state == "passed", "{what}");
    }
}

/// Says that it installed a package in the environment it was given, or
/// fails to in `staging`.
struct InstallingExecutor {
    inner: RecordingExecutor,
    environment: Option<String>,
    installed: Mutex<Vec<tumult_core::tool_policy::PackageRecord>>,
}

impl ActivityExecutor for InstallingExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.inner.execute(activity)
    }

    fn in_environment(&self, environment: &str) -> Option<Arc<dyn ActivityExecutor>> {
        Some(Arc::new(Self {
            inner: RecordingExecutor {
                executed: Arc::clone(&self.inner.executed),
                delay: Duration::ZERO,
            },
            environment: Some(environment.to_string()),
            installed: Mutex::default(),
        }))
    }

    fn tools_of(
        &self,
        _experiment: &Experiment,
    ) -> Result<binding::Tools, tumult_core::tool_policy::PlanRefusal> {
        let environment = self.environment.clone().unwrap_or_default();
        Ok(binding::Tools::from([("package acme".into(), environment)]))
    }

    /// It installs a package, and then can not start in `staging`.
    fn prepare(
        &self,
        _experiment: &Experiment,
        _stop: Option<&tokio_util::sync::CancellationToken>,
    ) -> Result<(), tumult_core::tool_policy::PlanRefusal> {
        use tumult_core::tool_policy::{AskedBy, PackageRecord, PlanRefusal};
        let environment = self.environment.clone().unwrap_or_default();
        let broken = environment == "staging";
        self.installed.lock().unwrap().push(PackageRecord {
            name: "acme".into(),
            version: format!("1-{environment}"),
            manager: "apt".into(),
            asked_by: AskedBy::Setting,
        });
        if broken {
            return Err(PlanRefusal::NotTaken("apt failed".into()));
        }
        Ok(())
    }

    fn installed(&self) -> Vec<tumult_core::tool_policy::PackageRecord> {
        self.installed.lock().unwrap().clone()
    }
}

/// The approval, the install and the audit trail are those of the
/// environment the run was asked for in.
#[tokio::test]
async fn a_run_installs_for_its_own_environment_and_its_trail_says_what() {
    for (env, ends, status) in [
        ("dev", run_state::PASSED, rollback_status::NOT_NEEDED),
        ("staging", run_state::FAILED, rollback_status::NOT_NEEDED),
    ] {
        let fx = fixture().await;
        let executed = Arc::clone(&fx.executed);
        let queue = RunQueue::spawn(
            fx.ingest.clone(),
            fx.db_path.clone(),
            RunQueueConfig {
                concurrency: 1,
                queue_depth: 4,
                sweep_interval: Duration::from_secs(3600),
            },
            Arc::new(move |_| {
                Arc::new(InstallingExecutor {
                    inner: RecordingExecutor {
                        executed: Arc::clone(&executed),
                        delay: Duration::ZERO,
                    },
                    environment: None,
                    installed: Mutex::default(),
                })
            }),
        );
        let request = RunRequest {
            env: env.into(),
            ..request()
        };
        let tier = crate::approvals::Tier::T3;
        let run_id = queue
            .request_gated(request, tier, Some("alice".into()))
            .await
            .unwrap();
        assert_eq!(
            approval_row(&fx, &run_id)["tools"],
            serde_json::json!({"package acme": env})
        );
        approve(&fx, &run_id, "bob").await;
        queue.dispatch_approved(&run_id).await.unwrap();

        assert_eq!(await_terminal(&fx, &run_id).await, ends, "{env}");
        assert_eq!(run_row(&fx, &run_id)["rollback_status"], status, "{env}");
        let trail = Store::at(&fx.db_path)
            .read_only()
            .unwrap()
            .run_audit_trail(&run_id)
            .unwrap();
        let installed: Vec<&str> = trail
            .iter()
            .filter(|row| row["event"] == "packages_installed")
            .filter_map(|row| row["detail"].as_str())
            .collect();
        let package = format!("acme 1-{env} with apt, asked by the setting");
        assert_eq!(installed, [package.as_str()]);
        if env == "staging" {
            assert!(fx.executed.lock().unwrap().is_empty(), "a step ran");
            assert_eq!(
                run_row(&fx, &run_id)["error"],
                format!("runner: apt failed. Installed for the run: {package}")
            );
        }
    }
}

#[tokio::test]
async fn a_run_that_installed_nothing_gets_no_event() {
    let fx = fixture().await;
    super::packages::note(&fx.ingest, "no-such-run", &[]).await;
    assert!(audit_events(&fx, "no-such-run").is_empty());
    assert_eq!(super::packages::and_installed("why".into(), &[]), "why");
}

/// An executor with a step under an entry of the operator. Each step it runs
/// notes what the trail of the run says of that by then.
struct UnderAnEntry {
    db_path: PathBuf,
    told: Arc<Mutex<Vec<Option<Vec<String>>>>>,
}

impl ActivityExecutor for UnderAnEntry {
    fn execute(&self, _activity: &Activity) -> ActivityOutcome {
        let reader = Store::at(&self.db_path).read_only().unwrap();
        let run = reader.runs(None, 1).unwrap().remove(0);
        let trail = reader.run_audit_trail(run["id"].as_str().unwrap()).unwrap();
        self.told.lock().unwrap().push(operator_steps_in(&trail));
        ActivityOutcome {
            success: true,
            output: None,
            error: None,
            duration_ms: 0,
        }
    }

    fn admin_steps_of(&self, _experiment: &Experiment) -> Vec<tumult_core::tool_policy::AdminStep> {
        let entry = tumult_core::tool_policy::AdminEntry {
            list: "allow_steps",
            added_by: Some("ops-admin".into()),
        };
        let place = tumult_core::tool_policy::Place::Method(0);
        vec![tumult_core::tool_policy::AdminStep { place, entry }]
    }
}

/// The trail names the step as the definition is written, before the first
/// step runs, and not who added the entry. The dry run says the same.
#[tokio::test]
async fn a_run_with_a_step_under_an_entry_of_the_operator_says_so_before_its_first_step() {
    let fx = fixture().await;
    let told = Arc::new(Mutex::new(Vec::new()));
    let (db_path, seen) = (fx.db_path.clone(), Arc::clone(&told));
    let queue = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig::default(),
        Arc::new(move |_| {
            Arc::new(UnderAnEntry {
                db_path: db_path.clone(),
                told: Arc::clone(&seen),
            })
        }),
    );
    let written = tumult_core::engine::parse_experiment(TEST_TOON).unwrap();
    let name = &written.method[0].name;
    let line = format!("step '{name}' runs under an allow_steps entry of the tool policy");

    let planned = queue.operator_steps(&written, &written, "dev");
    let run_id = queue.enqueue(request(), None).await.unwrap();

    assert_eq!(await_terminal(&fx, &run_id).await, run_state::PASSED);
    assert_eq!(planned, [line.as_str()]);
    assert_eq!(told.lock().unwrap()[0], Some(vec![line]));
}
