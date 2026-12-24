//! A scheduled run of an SLO in freeze: held when the policy of the SLO
//! sets `freeze_holds`, and started as before when it does not. Each test
//! runs on a real lake in a temp dir.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::slo::{EventCounts, SloDefinition};
use tumult_core::types::Activity;
use tumult_lake::{
    last_complete_day, RegisteredDefinition, ScheduleRow, SloDay, SloDayKey, SloStatus, Store,
};

use crate::runs::{no_server_sources, prepare_run, RunQueue, RunQueueConfig};
use crate::{Batch, IngestWriter};

/// A probe with an objective that names the SLO `orders-availability`:
/// it classifies T0, so a fire that is not held enqueues it.
const PROBE_TOON: &str = "
title: scheduled slo probe
nfr[1]:
  - id: errors
    kind: error_rate
    metric: during.error_rate
    operator: lte
    threshold: 0.5
    slo: orders-availability
method[1]:
  - name: check-1
    activity_type: probe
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

async fn write(
    ingest: &IngestWriter,
    job: impl FnOnce(&tumult_lake::Writer) -> Result<(), String> + Send + 'static,
) {
    ingest.write(Batch::Exec(Box::new(job))).await.unwrap();
}

/// A lake that keeps the probe, a due schedule of it, and the active
/// orders SLO with the `policy` lines, whose last complete day has 100 bad
/// of 1,000 events: its budget is spent, so it is in freeze.
async fn fixture(policy: &'static str) -> Fixture {
    fixture_with(policy, SloStatus::Active).await
}

/// The lake of [`fixture`], with the orders SLO saved as `status`.
async fn fixture_with(policy: &'static str, status: SloStatus) -> Fixture {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kronika.duckdb");
    let store = Store::open(&db_path).unwrap();
    let (experiment, injected) =
        prepare_run(PROBE_TOON, &HashMap::new(), &no_server_sources()).unwrap();
    let sha256 = crate::execution_policy::execution_hash(&experiment, &injected).unwrap();
    let bindings = serde_json::json!([{"sha256": sha256, "env": "dev", "target": null}]);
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
    write(&ingest, |writer| {
        writer
            .register_definition(&RegisteredDefinition {
                id: "reg-probe".into(),
                name: "scheduled slo probe".into(),
                definition_toon: PROBE_TOON.into(),
                content_hash: "hash-probe".into(),
                registered_at_ns: 1,
                registered_by: Some("test".into()),
            })
            .map_err(|e| e.to_string())?;
        writer
            .create_schedule(&ScheduleRow {
                id: "nightly".into(),
                name: "nightly".into(),
                registry_id: "reg-probe".into(),
                interval_s: 3_600,
                vars_json: None,
                env: "dev".into(),
                target: None,
                enabled: true,
                next_run_at_ns: 1,
                last_run_at_ns: None,
                last_run_id: None,
                created_by: Some("test".into()),
                created_at_ns: 1,
            })
            .map_err(|e| e.to_string())
    })
    .await;
    write(&ingest, move |writer| {
        let slo = SloDefinition::from_yaml(&format!("{ORDERS_SLO}{policy}")).unwrap();
        let version = writer
            .save_slo(&slo, status, "alice", 1)
            .map_err(|e| e.to_string())?;
        let key = SloDayKey {
            slo_id: slo.id().to_string(),
            version,
            environment: None,
        };
        let day = SloDay {
            day: last_complete_day(super::now_ns()),
            counts: EventCounts::new(900, 1_000).unwrap(),
        };
        writer
            .store_slo_days(&key, &[day], super::now_ns())
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    Fixture {
        _tmp: tmp,
        db_path,
        ingest,
        runs,
    }
}

fn the_schedule(fx: &Fixture) -> ScheduleRow {
    let mut schedules = Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .list_schedules()
        .unwrap();
    assert_eq!(schedules.len(), 1);
    schedules.remove(0)
}

fn run_count(fx: &Fixture) -> usize {
    Store::at(&fx.db_path)
        .read_only()
        .unwrap()
        .runs(None, 10)
        .unwrap()
        .len()
}

#[tokio::test]
async fn a_scheduled_run_of_an_slo_in_freeze_that_holds_is_held_and_names_the_slo() {
    let fx = fixture("policy:\n  freeze_holds: true\n").await;
    let (logs, _guard) = crate::test_logs::capture();

    let fired = super::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(fired, 0);
    assert_eq!(run_count(&fx), 0, "a held run is not started");
    let schedule = the_schedule(&fx);
    assert_eq!(schedule.last_run_id, None);
    assert!(
        schedule.next_run_at_ns > 1,
        "the hold moves the schedule to its next fire: {}",
        schedule.next_run_at_ns
    );
    let text = logs.text();
    assert!(
        text.contains("a scheduled run is held: an SLO it names is in freeze"),
        "{text}"
    );
    assert!(text.contains("slo.id=orders-availability"), "{text}");
    assert!(text.contains("slo.budget_left=0.0"), "{text}");
    assert!(text.contains("schedule.id=nightly"), "{text}");
}

#[tokio::test]
async fn a_scheduled_run_of_an_slo_in_freeze_that_does_not_hold_starts() {
    let fx = fixture("").await;

    let fired = super::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(fired, 1);
    assert_eq!(run_count(&fx), 1);
    assert!(the_schedule(&fx).last_run_id.is_some());
}

#[tokio::test]
async fn a_scheduled_run_of_a_draft_slo_in_freeze_that_holds_starts() {
    let fx = fixture_with("policy:\n  freeze_holds: true\n", SloStatus::Draft).await;

    let fired = super::fire_due_schedules(&fx.db_path, &fx.ingest, &fx.runs)
        .await
        .unwrap();

    assert_eq!(fired, 1, "only an active SLO holds a run");
    assert_eq!(run_count(&fx), 1);
}

/// An executor whose policy refuses each plan.
struct RefusingExecutor;

impl ActivityExecutor for RefusingExecutor {
    fn execute(&self, _activity: &Activity) -> ActivityOutcome {
        unreachable!("a refused plan runs no step")
    }

    fn refusals_of(
        &self,
        _experiment: &tumult_core::types::Experiment,
    ) -> Vec<tumult_core::tool_policy::PlanRefusal> {
        vec![tumult_core::tool_policy::PlanRefusal::NotTaken(
            "the entry expired".into(),
        )]
    }
}

/// The operator took back what lets a step run after the schedule was made.
#[tokio::test]
async fn a_schedule_of_a_plan_that_is_refused_now_asks_no_one_and_moves_on() {
    let fx = fixture("").await;
    let refusing = RunQueue::spawn(
        fx.ingest.clone(),
        fx.db_path.clone(),
        RunQueueConfig::default(),
        Arc::new(|_| Arc::new(RefusingExecutor) as Arc<dyn ActivityExecutor>),
    );
    let (logs, _guard) = crate::test_logs::capture();

    let fired = super::fire_due_schedules(&fx.db_path, &fx.ingest, &refusing)
        .await
        .unwrap();

    assert_eq!(fired, 0);
    assert_eq!(run_count(&fx), 0, "no one is asked to approve it");
    assert!(
        the_schedule(&fx).next_run_at_ns > 1,
        "it does not try again at each tick"
    );
    let text = logs.text();
    assert!(text.contains("the entry expired"), "{text}");
    assert!(text.contains("schedule.id=nightly"), "{text}");
}
