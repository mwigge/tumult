//! Schedule scheduler tests: a due schedule fires a run through the normal
//! run path — tier classification and approval gating preserved — and a
//! disabled schedule never fires.

#[path = "../src/test_effects.rs"]
mod test_effects;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::types::Activity;
use tumult_ingest::{IngestWriter, RunQueue, RunQueueConfig};
use tumult_lake::{RegisteredDefinition, ScheduleRow, Store};

/// Fault definition (actions + rollback): classifies T1 on the default
/// "dev" env, so a scheduled run must park in `pending_approval`.
const FAULT_TOON: &str = "
title: scheduled fault experiment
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
";

/// A definition that only measures: classifies T0, so a scheduled run enqueues and
/// executes directly.
const PROBE_TOON: &str = "
title: scheduled probe experiment
method[1]:
  - name: check-1
    activity_type: probe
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

struct Fixture {
    _tmp: tempfile::TempDir,
    db_path: PathBuf,
    ingest: IngestWriter,
    runs: RunQueue,
}

async fn fixture() -> Fixture {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kronika.duckdb");
    let store = Store::open(&db_path).unwrap();
    let bindings: Vec<_> = [FAULT_TOON, PROBE_TOON].iter().map(|toon| {
        let (experiment, injected) = tumult_ingest::prepare_run(
            toon,
            &std::collections::HashMap::new(),
            &tumult_ingest::runs::no_server_sources(),
        ).unwrap();
        serde_json::json!({"sha256":tumult_ingest::execution_policy::execution_hash(&experiment,&injected).unwrap(),"env":"dev","target":null})
    }).collect();
    std::fs::write(
        db_path.with_extension("execution-bindings.json"),
        serde_json::to_vec(&bindings).unwrap(),
    )
    .unwrap();

    let (ingest, _task) = IngestWriter::spawn(store.writer().unwrap(), 64);
    let runs = RunQueue::spawn(
        ingest.clone(),
        db_path.clone(),
        RunQueueConfig::default(),
        Arc::new(|_| Arc::new(NoopExecutor) as Arc<dyn ActivityExecutor>),
    );
    runs.knows_effects(test_effects::by_the_label());
    for (id, name, toon) in [
        ("reg-fault", "scheduled fault experiment", FAULT_TOON),
        ("reg-probe", "scheduled probe experiment", PROBE_TOON),
    ] {
        let def = RegisteredDefinition {
            id: id.into(),
            name: name.into(),
            definition_toon: toon.into(),
            content_hash: format!("hash-{id}"),
            registered_at_ns: 1,
            registered_by: Some("test".into()),
        };
        let ingest = ingest.clone();
        ingest
            .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
                writer.register_definition(&def).map_err(|e| e.to_string())
            })))
            .await
            .unwrap();
    }
    Fixture {
        _tmp: tmp,
        db_path,
        ingest,
        runs,
    }
}

fn schedule(id: &str, registry_id: &str, enabled: bool, next_run_at_ns: i64) -> ScheduleRow {
    ScheduleRow {
        id: id.into(),
        name: id.into(),
        registry_id: registry_id.into(),
        interval_s: 3_600,
        vars_json: None,
        env: "dev".into(),
        target: None,
        enabled,
        next_run_at_ns,
        last_run_at_ns: None,
        last_run_id: None,
        created_by: Some("test".into()),
        created_at_ns: 1,
    }
}

async fn create_schedule(fx: &Fixture, row: ScheduleRow) {
    fx.ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer.create_schedule(&row).map_err(|e| e.to_string())
        })))
        .await
        .unwrap();
}

/// Each fire of a schedule that nobody approves would add one more equal
/// request, so it asks for no second one while the first one waits.
#[tokio::test]
async fn a_schedule_asks_for_no_second_run_while_its_last_one_waits() {
    let fx = fixture().await;
    fx.runs.runs_in(Some("production".into()));
    create_schedule(&fx, schedule("s-fault", "reg-fault", true, 1)).await;
    let fire = || tumult_ingest::schedules::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs);
    let due_again = || async {
        fx.ingest
            .write(tumult_ingest::Batch::Exec(Box::new(|writer| {
                writer
                    .execute("UPDATE run_schedules SET next_run_at_ns = 1", [])
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })))
            .await
            .unwrap();
    };
    assert_eq!(fire().await, Ok(1));
    due_again().await;
    assert_eq!(fire().await, Ok(0));

    let reader = Store::at(&fx.db_path).read_only().unwrap();
    let queue = reader.approvals_queue().unwrap();
    assert_eq!(queue.len(), 1, "{queue:?}");
    assert_eq!(queue[0]["schedule_name"], "s-fault", "{queue:?}");
    // It moved on, and its last run is the one that waits.
    let kept = reader.list_schedules().unwrap().remove(0);
    assert!(kept.next_run_at_ns > 1, "{kept:?}");
    assert_eq!(kept.last_run_id.as_deref(), queue[0]["run_id"].as_str());

    // Once it is over, the next fire asks again.
    let id = kept.last_run_id.unwrap();
    fx.ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer
                .finish_run(&id, "expired", None, None, None)
                .map_err(|e| e.to_string())
        })))
        .await
        .unwrap();
    due_again().await;
    assert_eq!(fire().await, Ok(1));
}

#[tokio::test]
async fn due_schedule_fires_through_the_normal_run_path() {
    let fx = fixture().await;
    // In production an allowed fault still waits for a person.
    fx.runs.runs_in(Some("production".into()));
    create_schedule(&fx, schedule("s-fault", "reg-fault", true, 1)).await;
    create_schedule(&fx, schedule("s-probe", "reg-probe", true, 1)).await;
    create_schedule(&fx, schedule("s-off", "reg-probe", false, 1)).await;

    let fired = tumult_ingest::schedules::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();
    assert_eq!(fired, 2, "the disabled schedule is skipped");

    let reader = Store::at(&fx.db_path).read_only().unwrap();
    let runs = reader.runs(None, 10).unwrap();
    assert_eq!(runs.len(), 2, "{runs:?}");

    // The fault run is gated exactly like a manual POST /api/runs: parked in
    // pending_approval, requested by the schedule.
    let fault = runs
        .iter()
        .find(|r| r["registry_id"] == "reg-fault")
        .unwrap();
    assert_eq!(fault["state"], "pending_approval", "{runs:?}");
    let audit = reader
        .run_audit_trail(fault["id"].as_str().unwrap())
        .unwrap();
    let requested = audit
        .iter()
        .find(|e| e["event"] == "requested")
        .expect("gated run records a requested event");
    assert_eq!(
        requested["actor"], "test",
        "scheduled runs retain their author for authorization and segregation of duties"
    );

    // The probe run classifies T0 and executes to passed.
    let probe = runs
        .iter()
        .find(|r| r["registry_id"] == "reg-probe")
        .unwrap();
    assert_ne!(probe["state"], "pending_approval", "{runs:?}");
    let probe_id = probe["id"].as_str().unwrap().to_string();
    let mut terminal = String::new();
    for _ in 0..100 {
        let r = Store::at(&fx.db_path).read_only().unwrap();
        let state = r
            .run_get(&probe_id)
            .unwrap()
            .map(|run| run["state"].as_str().unwrap_or_default().to_string())
            .unwrap_or_default();
        if ["passed", "failed", "deviated", "aborted"].contains(&state.as_str()) {
            terminal = state;
            break;
        }
        // sleep: poll interval, the loop gives up after its last attempt
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(terminal, "passed");

    // Fire bookkeeping: both fired schedules advanced; the disabled one did not.
    let schedules = reader.list_schedules().unwrap();
    let fault_s = schedules.iter().find(|s| s.id == "s-fault").unwrap();
    assert_eq!(fault_s.last_run_id.as_deref(), fault["id"].as_str());
    assert!(fault_s.next_run_at_ns > 1);
    let off = schedules.iter().find(|s| s.id == "s-off").unwrap();
    assert!(off.last_run_id.is_none());
    assert_eq!(off.next_run_at_ns, 1);
}

/// A probe whose title has a placeholder that nothing fills. It was stored
/// before the run queue checked it: it resolves, but fails the check a run
/// gets when it is dispatched.
const UNFILLED_TOON: &str = "
title: scheduled ${MISSING}
method[1]:
  - name: check-1
    activity_type: probe
    provider:
      type: native
      plugin: test
      function: noop
";

/// Register `toon` as `id`, with the execution binding of the dev
/// environment that the bindings file of the fixture holds for the others.
async fn register_bound(fx: &Fixture, id: &str, toon: &str) {
    let bindings_path = fx.db_path.with_extension("execution-bindings.json");
    let mut bindings: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(&bindings_path).unwrap()).unwrap();
    let no_vars = std::collections::HashMap::new();
    let (experiment, injected) =
        tumult_ingest::prepare_run(toon, &no_vars, &tumult_ingest::runs::no_server_sources())
            .unwrap();
    let sha256 = tumult_ingest::execution_policy::execution_hash(&experiment, &injected).unwrap();
    bindings.push(serde_json::json!({"sha256": sha256, "env": "dev", "target": null}));
    std::fs::write(&bindings_path, serde_json::to_vec(&bindings).unwrap()).unwrap();
    let def = RegisteredDefinition {
        id: id.into(),
        name: id.into(),
        definition_toon: toon.into(),
        content_hash: format!("hash-{id}"),
        registered_at_ns: 1,
        registered_by: Some("test".into()),
    };
    fx.ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer.register_definition(&def).map_err(|e| e.to_string())
        })))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_scheduled_run_that_fails_the_check_fails_with_its_error_at_fire_time() {
    let fx = fixture().await;
    register_bound(&fx, "reg-unfilled", UNFILLED_TOON).await;
    create_schedule(&fx, schedule("s-unfilled", "reg-unfilled", true, 1)).await;

    let fired = tumult_ingest::schedules::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(fired, 1);
    let reader = Store::at(&fx.db_path).read_only().unwrap();
    let schedules = reader.list_schedules().unwrap();
    let run_id = schedules[0]
        .last_run_id
        .clone()
        .expect("the fire made a run");
    let mut run = serde_json::Value::Null;
    for _ in 0..100 {
        run = Store::at(&fx.db_path)
            .read_only()
            .unwrap()
            .run_get(&run_id)
            .unwrap()
            .unwrap();
        if run["state"] == "failed" {
            break;
        }
        // sleep: poll interval, the loop gives up after its last attempt
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(run["state"], "failed", "{run}");
    let error = run["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with("nothing gives a value to ${MISSING}. "),
        "{error}"
    );
}

#[tokio::test]
async fn a_schedule_whose_definition_is_gone_moves_to_its_next_fire() {
    let fx = fixture().await;
    create_schedule(&fx, schedule("s-gone", "reg-gone", true, 1)).await;

    let fired = tumult_ingest::schedules::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(fired, 0);
    let reader = Store::at(&fx.db_path).read_only().unwrap();
    let schedules = reader.list_schedules().unwrap();
    assert_eq!(schedules[0].last_run_id, None);
    assert!(
        schedules[0].next_run_at_ns > 1,
        "a broken schedule does not fail on every tick: {}",
        schedules[0].next_run_at_ns
    );
    assert!(reader.runs(None, 10).unwrap().is_empty());
}

/// A schedule whose definition reads as written but whose run can not
/// start this tick stays due, so the next tick tries it again.
#[tokio::test]
async fn a_schedule_that_could_not_start_stays_due_for_the_next_tick() {
    let fx = fixture().await;
    std::fs::write(
        fx.db_path.with_extension("execution-bindings.json"),
        "not json",
    )
    .unwrap();
    create_schedule(&fx, schedule("s-later", "reg-probe", true, 1)).await;

    let fired = tumult_ingest::schedules::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(fired, 0);
    let reader = Store::at(&fx.db_path).read_only().unwrap();
    assert_eq!(reader.list_schedules().unwrap()[0].next_run_at_ns, 1);
    assert!(reader.runs(None, 10).unwrap().is_empty());
}

/// A schedule that names no environment fires into `dev`, and the trail of
/// its run says that no one named it. One that names `dev` says nothing.
#[tokio::test]
async fn a_schedule_with_no_environment_says_so_in_the_trail_of_its_run() {
    for (env, said) in [
        ("", serde_json::json!(false)),
        ("dev", serde_json::Value::Null),
    ] {
        let fx = fixture().await;
        let row = ScheduleRow {
            env: env.into(),
            ..schedule("s-fault", "reg-fault", true, 1)
        };
        create_schedule(&fx, row).await;

        tumult_ingest::schedules::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
            .await
            .unwrap();

        let reader = Store::at(&fx.db_path).read_only().unwrap();
        let run_id = reader.list_schedules().unwrap()[0].last_run_id.clone();
        let trail = reader.run_audit_trail(&run_id.unwrap()).unwrap();
        let context = trail
            .iter()
            .find(|event| event["event"] == "requested_context")
            .unwrap();
        let context: serde_json::Value =
            serde_json::from_str(context["detail"].as_str().unwrap()).unwrap();
        assert_eq!(context["env"], "dev", "{env:?}");
        assert_eq!(context["env_stated"], said, "{env:?}");
    }
}
