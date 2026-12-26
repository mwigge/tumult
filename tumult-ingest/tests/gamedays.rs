//! `GameDay` supervisor tests: a campaign advances its experiments as
//! sequential child runs — each through the normal tier classification
//! (a fault step parks for approval) — and the parent run takes the
//! campaign outcome when the last child is terminal.

#[path = "../src/test_effects.rs"]
mod test_effects;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::types::Activity;
use tumult_ingest::{IngestWriter, RunQueue, RunQueueConfig};
use tumult_lake::{ApprovalDecision, NewRun, RegisteredDefinition, Store};

const PROBE_TOON: &str = "
title: campaign probe
method[1]:
  - name: check-1
    activity_type: probe
    provider:
      type: native
      plugin: test
      function: noop
";

const FAULT_TOON: &str = "
title: campaign fault
method[1]:
  - name: inject-1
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
";

struct NoopExecutor;
impl ActivityExecutor for NoopExecutor {
    fn execute(&self, _activity: &Activity) -> ActivityOutcome {
        ActivityOutcome {
            success: true,
            output: Some("ok".into()),
            error: None,
            duration_ms: 0,
        }
    }
}

/// Holds each activity until the test explicitly releases it. Dropping the
/// sender on a test failure also unblocks the executor instead of hanging it.
struct GatedExecutor {
    started: Arc<tokio::sync::Notify>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}
impl ActivityExecutor for GatedExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.started.notify_one();
        self.release
            .lock()
            .unwrap()
            .recv()
            .expect("test must release the activity");
        NoopExecutor.execute(activity)
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    db_path: std::path::PathBuf,
    ingest: IngestWriter,
    runs: RunQueue,
}

#[allow(clippy::unused_async)]
async fn fixture() -> Fixture {
    fixture_with(Arc::new(|_| {
        Arc::new(NoopExecutor) as Arc<dyn ActivityExecutor>
    }))
}

fn fixture_with(factory: tumult_ingest::runs::ExecutorFactory) -> Fixture {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kronika.duckdb");
    let store = Store::open(&db_path).unwrap();
    let (ingest, _task) = IngestWriter::spawn(store.writer().unwrap(), 64);
    let runs = RunQueue::spawn(
        ingest.clone(),
        db_path.clone(),
        RunQueueConfig::default(),
        factory,
    );
    runs.knows_effects(test_effects::by_the_label());
    Fixture {
        _tmp: tmp,
        db_path,
        ingest,
        runs,
    }
}

async fn write(
    fx: &Fixture,
    f: impl FnOnce(&tumult_lake::Writer) -> Result<(), String> + Send + 'static,
) {
    fx.ingest
        .write(tumult_ingest::Batch::Exec(Box::new(f)))
        .await
        .unwrap();
}

/// Register the two experiment definitions plus a gameday envelope
/// referencing them in order, and start the parent campaign run.
async fn seed_campaign(fx: &Fixture, steps: &[(&str, &str)]) {
    let bindings: Vec<_> = steps.iter().map(|(_,toon)| {
        let (experiment, injected) = tumult_ingest::prepare_run(
            toon,
            &std::collections::HashMap::new(),
            &tumult_ingest::runs::no_server_sources(),
        ).unwrap();
        json!({"sha256":tumult_ingest::execution_policy::execution_hash(&experiment,&injected).unwrap(),"env":"dev","target":null})
    }).collect();
    std::fs::write(
        fx.db_path.with_extension("execution-bindings.json"),
        serde_json::to_vec(&bindings).unwrap(),
    )
    .unwrap();

    let defs: Vec<RegisteredDefinition> = steps
        .iter()
        .enumerate()
        .map(|(i, (name, toon))| RegisteredDefinition {
            id: format!("reg-step-{i}"),
            name: (*name).into(),
            definition_toon: (*toon).into(),
            content_hash: format!("hash-{i}"),
            registered_at_ns: 1,
            registered_by: Some("test".into()),
        })
        .collect();
    let step_json: Vec<Value> = defs
        .iter()
        .enumerate()
        .map(|(i, d)| json!({"path": format!("step-{i}.toon"), "registry_id": d.id}))
        .collect();
    write(fx, move |writer| {
        for def in &defs {
            writer.register_definition(def).map_err(|e| e.to_string())?;
        }
        writer
            .register_gameday_definition(&RegisteredDefinition {
                id: "gd-1".into(),
                name: "test campaign".into(),
                definition_toon: json!({
                    "toon": "title: test campaign",
                    "experiments": step_json,
                    "scoring": {"pass_threshold": 0.75},
                })
                .to_string(),
                content_hash: "hash-gd".into(),
                registered_at_ns: 1,
                registered_by: Some("test".into()),
            })
            .map_err(|e| e.to_string())?;
        writer
            .insert_run(&NewRun {
                id: "parent-1".into(),
                registry_id: "gd-1".into(),
                params_json: Some(json!({"env": "dev"}).to_string()),
                queued_at_ns: 1,
                actor: Some("tester".into()),
            })
            .map_err(|e| e.to_string())
    })
    .await;
}

/// The operator says that the place is a test place, and an admin allowed the
/// fault. A person who starts the campaign waits for nobody, and an agent
/// waits for a person.
#[tokio::test]
async fn an_allowed_step_starts_alone_unless_an_agent_started_the_campaign() {
    for (by_an_agent, waits) in [(false, false), (true, true)] {
        let fx = fixture().await;
        fx.runs.runs_in(Some("lab".into()));
        seed_campaign(&fx, &[("fault one", FAULT_TOON)]).await;
        if by_an_agent {
            write(&fx, |writer| {
                writer
                    .execute(
                        "UPDATE runs SET params_json = ? WHERE id = 'parent-1'",
                        [r#"{"env": "dev", "by_an_agent": true}"#],
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await;
        }
        let made = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs);
        assert_eq!(made.await, Ok(1));
        let step = children_of(&fx, "parent-1").remove(0);
        assert_eq!(step["state"] == "pending_approval", waits, "{step}");
        if !waits {
            let id = step["id"].as_str().unwrap();
            assert_eq!(await_terminal(&fx, id).await, "passed");
        }
    }
}

/// The run waits behind another one, and its admin takes the test back, or
/// somebody else allows it once more: what its trail says does not hold any
/// more, so it does not start.
#[tokio::test]
async fn a_queued_run_starts_only_while_its_test_is_allowed_as_its_trail_says() {
    use tumult_ingest::bindings::{add, Binding};
    for (then, actor, ends) in [
        (Some("root"), Some("olga"), "passed"),
        (None, Some("olga"), "failed"),
        (Some("ruth"), Some("olga"), "failed"),
        // While sign-in is off nobody is named, and the rule is the same.
        (None, None, "failed"),
    ] {
        let started = Arc::new(tokio::sync::Notify::new());
        let (release, wait) = std::sync::mpsc::channel();
        let gate = Arc::new(GatedExecutor {
            started: Arc::clone(&started),
            release: std::sync::Mutex::new(wait),
        });
        let fx = fixture_with(Arc::new(move |_| {
            Arc::clone(&gate) as Arc<dyn ActivityExecutor>
        }));
        fx.runs.runs_in(Some("lab".into()));
        let (plan, injected) = tumult_ingest::prepare_run(
            FAULT_TOON,
            &std::collections::HashMap::new(),
            &tumult_ingest::runs::no_server_sources(),
        )
        .unwrap();
        let sha256 = tumult_ingest::execution_policy::execution_hash(&plan, &injected).unwrap();
        let by = |who: &str| Binding {
            sha256: sha256.clone(),
            env: "dev".into(),
            target: None,
            id: Some(format!("b-{who}")),
            bound_by: Some(who.into()),
            bound_at_ns: Some(1),
            ..Default::default()
        };
        add(&fx.db_path, by("root")).unwrap();
        let ask = || tumult_ingest::RunRequest {
            registry_id: "reg-1".into(),
            definition_toon: FAULT_TOON.into(),
            vars: std::collections::HashMap::new(),
            env: "dev".into(),
            env_stated: true,
            target: None,
        };
        // Each worker of the queue holds a run.
        let busy = RunQueueConfig::default().concurrency;
        for _ in 0..busy {
            fx.runs.enqueue(ask(), Some("olga".into())).await.unwrap();
            let one_more = started.notified();
            tokio::time::timeout(Duration::from_secs(20), one_more)
                .await
                .expect("the run holds a worker");
        }
        let id = fx.runs.enqueue(ask(), actor.map(Into::into)).await.unwrap();
        tumult_ingest::bindings::remove(&fx.db_path, "b-root").unwrap();
        if let Some(who) = then {
            add(&fx.db_path, by(who)).unwrap();
        }
        for _ in 0..100 {
            // A run that ended takes no more.
            let _ = release.send(());
        }
        let told = format!("{then:?} {actor:?}");
        assert_eq!(await_terminal(&fx, &id).await, ends, "{told}");
        let reader = Store::at(&fx.db_path).read_only().unwrap();
        let run = reader.run_get(&id).unwrap().unwrap();
        assert_eq!(run["started_at_ns"].is_null(), ends == "failed", "{run}");
        let people = reader.run_people(&id).unwrap();
        assert_eq!(
            people.allowed.as_deref(),
            Some("root allowed this test in dev, on 1970-01-01"),
            "{told}"
        );
    }
}

/// Poll a run until it reaches a terminal state; returns its state.
async fn await_terminal(fx: &Fixture, run_id: &str) -> String {
    for _ in 0..200 {
        let reader = Store::at(&fx.db_path).read_only().unwrap();
        if let Some(run) = reader.run_get(run_id).unwrap() {
            let state = run["state"].as_str().unwrap_or_default().to_string();
            if [
                "passed", "deviated", "failed", "aborted", "orphaned", "rejected", "expired",
            ]
            .contains(&state.as_str())
            {
                return state;
            }
        }
        // sleep: poll interval, the loop gives up after its last attempt
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("run {run_id} never reached a terminal state");
}

fn children_of(fx: &Fixture, parent: &str) -> Vec<Value> {
    let reader = Store::at(&fx.db_path).read_only().unwrap();
    reader
        .query_json_rows(&format!(
            "SELECT * FROM runs WHERE gameday_id = '{parent}' ORDER BY queued_at_ns"
        ))
        .unwrap()
}

#[tokio::test]
async fn campaign_advances_sequentially_and_parks_at_approvals() {
    let fx = fixture().await;
    // In production an allowed fault still waits for a person.
    fx.runs.runs_in(Some("production".into()));
    seed_campaign(
        &fx,
        &[
            ("probe one", PROBE_TOON),
            ("fault two", FAULT_TOON),
            ("probe three", PROBE_TOON),
        ],
    )
    .await;

    // First advance: step 1 enqueues as a child and the parent goes running.
    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 1);
    let kids = children_of(&fx, "parent-1");
    assert_eq!(kids.len(), 1);
    assert_eq!(kids[0]["registry_id"], "reg-step-0");
    assert_eq!(kids[0]["gameday_id"], "parent-1");
    let parent = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_get("parent-1")
        .unwrap()
        .unwrap();
    assert_eq!(parent["state"], "running");

    // Step 1 passes; step 2 (fault) parks in pending_approval — the
    // campaign waits; a second advance adds nothing.
    let child1 = kids[0]["id"].as_str().unwrap().to_string();
    assert_eq!(await_terminal(&fx, &child1).await, "passed");
    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 1);
    let kids = children_of(&fx, "parent-1");
    assert_eq!(kids.len(), 2);
    let child2 = kids[1]["id"].as_str().unwrap().to_string();
    assert_eq!(kids[1]["state"], "pending_approval");
    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 0, "parked at the approval gate");
    assert_eq!(children_of(&fx, "parent-1").len(), 2);

    // Approve step 2; it runs to passed; step 3 follows; the parent takes
    // the campaign outcome once every child is terminal.
    let child2_for_approval = child2.clone();
    write(&fx, move |writer| {
        writer
            .insert_approval_decision(&ApprovalDecision {
                run_id: child2_for_approval,
                approver: "boss".into(),
                decision: "approved".into(),
                note: None,
                decided_at_ns: 1,
                outside_production: false,
            })
            .map_err(|e| e.to_string())
    })
    .await;
    fx.runs.dispatch_approved(&child2).await.unwrap();
    assert_eq!(await_terminal(&fx, &child2).await, "passed");

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 1);
    let kids = children_of(&fx, "parent-1");
    assert_eq!(kids.len(), 3);
    let child3 = kids[2]["id"].as_str().unwrap().to_string();
    assert_eq!(await_terminal(&fx, &child3).await, "passed");

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 0);
    let parent = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_get("parent-1")
        .unwrap()
        .unwrap();
    assert_eq!(parent["state"], "passed", "all steps passed ≥ threshold");
}

#[tokio::test]
async fn campaign_parent_deviates_below_the_pass_threshold() {
    // Two probe steps; the second is e-stopped (aborted). Pass rate 1/2 is
    // below the 0.75 threshold, so the parent ends deviated. Hold each
    // activity until released, so scheduler delays cannot outrun the stop.
    let started = Arc::new(tokio::sync::Notify::new());
    let (release, receiver) = std::sync::mpsc::channel();
    let executor = Arc::new(GatedExecutor {
        started: Arc::clone(&started),
        release: std::sync::Mutex::new(receiver),
    });
    let fx = fixture_with(Arc::new(move |_| executor.clone()));
    seed_campaign(&fx, &[("probe one", PROBE_TOON), ("probe two", PROBE_TOON)]).await;

    tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    let kids = children_of(&fx, "parent-1");
    let child1 = kids[0]["id"].as_str().unwrap().to_string();
    tokio::time::timeout(Duration::from_secs(10), started.notified())
        .await
        .expect("first child must enter its activity");
    release.send(()).unwrap();
    assert_eq!(await_terminal(&fx, &child1).await, "passed");

    tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    let kids = children_of(&fx, "parent-1");
    let child2 = kids[1]["id"].as_str().unwrap().to_string();
    tokio::time::timeout(Duration::from_secs(10), started.notified())
        .await
        .expect("second child must enter its activity before stopping it");
    fx.runs.stop(&child2, Some("tester")).await.unwrap();
    release.send(()).unwrap();
    assert_eq!(await_terminal(&fx, &child2).await, "aborted");

    tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    let parent = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_get("parent-1")
        .unwrap()
        .unwrap();
    assert_eq!(parent["state"], "deviated", "1/2 passed < 0.75 threshold");
}

/// A daemon "restart" mid-campaign: the startup orphan sweep must leave the
/// gameday parent alone (its registry row is `kind = 'gameday'`, excluded
/// from `active_runs`), and the supervisor's next tick resumes the campaign
/// from store state instead of rolling it back or stalling it.
#[tokio::test]
async fn campaign_parent_survives_a_daemon_restart() {
    let fx = fixture().await;
    seed_campaign(&fx, &[("probe one", PROBE_TOON), ("probe two", PROBE_TOON)]).await;
    let parent = || {
        Store::at(&fx.db_path)
            .read_only()
            .unwrap()
            .run_get("parent-1")
            .unwrap()
            .unwrap()
    };

    // Mid-campaign state: step 1 has passed, the parent is running.
    tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    let child1 = children_of(&fx, "parent-1")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(await_terminal(&fx, &child1).await, "passed");
    assert_eq!(parent()["state"], "running");

    // Simulated restart: re-run the startup orphan reconciliation over the
    // live store. The running parent is a campaign, not a stray experiment
    // run, so nothing is reconciled, orphaned, or rolled back.
    let factory: tumult_ingest::runs::ExecutorFactory =
        Arc::new(|_| Arc::new(NoopExecutor) as Arc<dyn ActivityExecutor>);
    let reconciled = tumult_ingest::runs::reconcile_orphans(
        &fx.ingest,
        &fx.db_path,
        &factory,
        &tumult_ingest::runs::no_server_sources(),
    )
    .await
    .unwrap();
    assert_eq!(
        reconciled, 0,
        "the campaign parent must be excluded from the orphan sweep"
    );
    assert_eq!(parent()["state"], "running");
    let audit = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT event FROM run_audit WHERE run_id = 'parent-1'")
        .unwrap();
    assert!(
        !audit.iter().any(|r| matches!(
            r["event"].as_str(),
            Some("orphan_detected" | "rollback_started")
        )),
        "no phantom orphan/rollback audit entries: {audit:?}"
    );

    // The supervisor resumes from store state: step 2 enqueues, passes, and
    // the campaign completes.
    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 1, "the campaign resumes with the next step");
    let kids = children_of(&fx, "parent-1");
    assert_eq!(kids.len(), 2);
    let child2 = kids[1]["id"].as_str().unwrap().to_string();
    assert_eq!(await_terminal(&fx, &child2).await, "passed");

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(enqueued, 0);
    assert_eq!(
        parent()["state"],
        "passed",
        "campaign completes after restart"
    );
}

#[tokio::test]
async fn a_campaign_whose_second_experiment_fails_the_check_fails_before_the_first_starts() {
    let fx = fixture().await;
    let unfilled = PROBE_TOON.replace("title: campaign probe", "title: campaign ${MISSING}");
    seed_campaign(&fx, &[("probe one", PROBE_TOON), ("probe two", &unfilled)]).await;

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(enqueued, 0);
    assert!(children_of(&fx, "parent-1").is_empty(), "a step started");
    let parent = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_get("parent-1")
        .unwrap()
        .unwrap();
    assert_eq!(parent["state"], "failed");
    let error = parent["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with(
            "experiment 'probe two' (reg-step-1): nothing gives a value to ${MISSING}. "
        ),
        "{error}"
    );
}

/// `PROBE_TOON` with an objective that names the SLO `orders-availability`.
fn naming_the_orders_slo() -> String {
    PROBE_TOON.replace(
        "method[1]:",
        "nfr[1]:\n  - id: errors\n    kind: error_rate\n    metric: during.error_rate\n    \
         operator: lte\n    threshold: 0.5\n    slo: orders-availability\nmethod[1]:",
    )
}

/// The orders SLO, saved in the lake with `status`.
async fn save_orders_slo(fx: &Fixture, status: tumult_lake::SloStatus) {
    write(fx, move |writer| {
        let slo = tumult_core::slo::SloDefinition::from_yaml(
            "id: orders-availability\nname: Orders answer\nservice: demo-app\nsli:\n  \
             kind: availability\n  source: spans\nobjective:\n  target: 0.99\n  window_days: 28\n",
        )
        .map_err(|e| e.to_string())?;
        writer
            .save_slo(&slo, status, "alice", 1)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

#[tokio::test]
async fn a_campaign_whose_second_experiment_names_a_retired_slo_fails_before_the_first_starts() {
    let fx = fixture().await;
    save_orders_slo(&fx, tumult_lake::SloStatus::Retired).await;
    let naming = naming_the_orders_slo();
    seed_campaign(&fx, &[("probe one", PROBE_TOON), ("slo probe", &naming)]).await;

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(enqueued, 0);
    assert!(children_of(&fx, "parent-1").is_empty(), "a step started");
    let parent = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .run_get("parent-1")
        .unwrap()
        .unwrap();
    assert_eq!(parent["state"], "failed");
    assert_eq!(
        parent["error"],
        "experiment 'slo probe' (reg-step-1): objective errors names the SLO \
         orders-availability, which is retired: save it again as a draft to use it in a run"
    );
}

#[tokio::test]
async fn a_campaign_whose_experiment_names_an_slo_in_use_starts() {
    let fx = fixture().await;
    save_orders_slo(&fx, tumult_lake::SloStatus::Active).await;
    let naming = naming_the_orders_slo();
    seed_campaign(&fx, &[("slo probe", &naming)]).await;

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(enqueued, 1);
    assert_eq!(children_of(&fx, "parent-1").len(), 1);
}

/// The executor of the daemon, under the policy of no policy file.
fn real_executor() -> tumult_ingest::runs::ExecutorFactory {
    Arc::new(|env| {
        let policy = tumult_core::tool_policy::ToolPolicy::without_file();
        Arc::new(tumult_exec::ProviderExecutor::new(Arc::new(policy), env))
            as Arc<dyn ActivityExecutor>
    })
}

/// A step the tool policy refuses, and a load whose program is not there:
/// the day ends before the first experiment, which could run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_whose_second_experiment_can_not_start_fails_before_the_first_starts() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_OHA_BINARY", "no-such-program");
    let runs = "title: it can run\nmethod[1]:\n  - name: say\n    activity_type: action\n    \
                provider:\n      type: native\n      plugin: tumult-hold\n      function: noop\n      \
                arguments:\n        text: here\n";
    let refused = "title: a free step\nmethod[1]:\n  - name: free-step\n    \
                   activity_type: action\n    provider:\n      type: process\n      path: echo\n";
    let no_program = runs.replace(
        "method[1]:",
        "load:\n  tool: oha\n  script: \"http://orders.example/\"\n  vus: 1\n  \
         duration_s: 1.0\nmethod[1]:",
    );
    for (second, why) in [
        (refused, "step 'free-step'"),
        (no_program.as_str(), "the load needs the program oha"),
    ] {
        let fx = fixture_with(real_executor());
        seed_campaign(&fx, &[("the first", runs), ("the second", second)]).await;

        let enqueued =
            tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
                .await
                .unwrap();

        assert_eq!(enqueued, 0, "{why}");
        assert!(children_of(&fx, "parent-1").is_empty(), "a step started");
        let reader = Store::at(&fx.db_path).read_only().unwrap();
        let parent = reader.run_get("parent-1").unwrap().unwrap();
        assert_eq!(parent["state"], "failed", "{parent}");
        let error = parent["error"].as_str().unwrap_or_default();
        assert!(error.starts_with("experiment 'the second'"), "{error}");
        assert!(error.contains(why), "{error}");
        assert!(!error.contains('/'), "it names no folder: {error}");
    }
}

/// Refuses each plan but in the environment `dev`, the one of the seeded
/// campaign.
struct OnlyInDev {
    environment: Option<String>,
}
impl ActivityExecutor for OnlyInDev {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        NoopExecutor.execute(activity)
    }

    fn in_environment(&self, environment: &str) -> Option<Arc<dyn ActivityExecutor>> {
        Some(Arc::new(Self {
            environment: Some(environment.to_string()),
        }))
    }

    fn refusals_of(
        &self,
        _experiment: &tumult_core::types::Experiment,
    ) -> Vec<tumult_core::tool_policy::PlanRefusal> {
        if self.environment.as_deref() == Some("dev") {
            return Vec::new();
        }
        vec![tumult_core::tool_policy::PlanRefusal::NotTaken(
            "another environment".into(),
        )]
    }
}

#[tokio::test]
async fn a_campaign_checks_each_experiment_for_its_own_environment() {
    let fx = fixture_with(Arc::new(|_| {
        Arc::new(OnlyInDev { environment: None }) as Arc<dyn ActivityExecutor>
    }));
    seed_campaign(&fx, &[("probe one", PROBE_TOON)]).await;

    let enqueued = tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(enqueued, 1);
}

/// A campaign whose request named no environment goes to `dev`, and the
/// trail of each of its runs says that no one named it.
#[tokio::test]
async fn a_campaign_with_no_environment_says_so_in_the_trail_of_its_runs() {
    for (params, said) in [
        (json!({"env": "dev"}), Value::Null),
        (json!({"env": "dev", "env_stated": false}), json!(false)),
        (json!({}), json!(false)),
    ] {
        let fx = fixture().await;
        seed_campaign(&fx, &[("fault", FAULT_TOON)]).await;
        let kept = params.to_string();
        write(&fx, move |writer| {
            writer
                .execute(
                    "UPDATE runs SET params_json = ? WHERE id = 'parent-1'",
                    [&kept],
                )
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await;

        tumult_ingest::gamedays::advance_campaigns(&fx.db_path, &fx.ingest, &fx.runs)
            .await
            .unwrap();

        let child = children_of(&fx, "parent-1").remove(0);
        let reader = Store::at(&fx.db_path).read_only().unwrap();
        let trail = reader
            .run_audit_trail(child["id"].as_str().unwrap())
            .unwrap();
        let context = trail
            .iter()
            .find(|event| event["event"] == "requested_context")
            .unwrap();
        let context: Value = serde_json::from_str(context["detail"].as_str().unwrap()).unwrap();
        assert_eq!(context["env"], "dev", "{params}");
        assert_eq!(context["env_stated"], said, "{params}");
    }
}
