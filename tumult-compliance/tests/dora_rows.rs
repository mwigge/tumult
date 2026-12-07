//! Rows of the DORA registry scored on a real lake, the way
//! `GET /api/dora` scores them: the Art. 8 rows under the full framework
//! and not under the simplified one, the Art. 8(5) row and the exit plan
//! row of Art. 28(8) on critical or important functions only, and the
//! capacity row of RTS 2024/1774 Art. 9 from load runs.
//!
//! Each test writes a register of two functions to a lake in a temp dir.
//! Payments is critical and runs `payments-api`; Reporting has the tier
//! `other` and runs `reporting-api`. Records are entered the way the
//! registry takes them: alice enters and submits, bob verifies. Runs are
//! the recorded journals of `examples/recorded`, stored with their
//! definition the way `tumult run` sends them.

use std::path::Path;

use tumult_compliance::dora::coverage::{CellState, Ctx, Matrix, MatrixRow};
use tumult_compliance::dora::loader::{self, Loaded, Request};
use tumult_compliance::dora::model::LoadFacts;
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::register;
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, NfrState, TestKind,
};
use tumult_lake::{ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment, Store};

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
/// The time the lake is scored at.
const AS_OF: i64 = 1_800_000_000 * S;

/// The Art. 8 rows of the registry.
const ART_8: [&str; 7] = [
    "dora.art8.1",
    "dora.art8.2",
    "dora.art8.3",
    "dora.art8.4",
    "dora.art8.5",
    "dora.art8.6",
    "dora.art8.7",
];

/// The org file of one legal entity under `profile`.
fn org(profile: &str) -> String {
    format!(
        "
nodes:
  - {{name: firm, kind: domain}}
legal_entities:
  - {{lei: 529900T8BM49AURSDO55, name: Firm One, profile: {profile}}}
functions:
  - {{id: cif-0001, name: Payments, tier: critical, org_unit: firm, services: [payments-api]}}
  - {{id: cif-0002, name: Reporting, tier: other, org_unit: firm, services: [reporting-api]}}
"
    )
}

/// A lake in a temp dir that holds the register of [`org`].
struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
}

impl Lake {
    fn new(profile: &str) -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        let declared = register::parse(&org(profile)).expect("a valid org file");
        store
            .writer()
            .expect("a writer")
            .sync_ict_register(&declared.ict, AS_OF - 500 * DAY)
            .expect("the register is stored");
        Self { _dir: dir, store }
    }

    /// A verified record of `exercise` against `system`, `days_ago` days
    /// before [`AS_OF`], that cites `row`.
    fn record(&self, system: &str, exercise: ExerciseType, days_ago: i64, row: &str) {
        let writer = self.store.writer().expect("a writer");
        let id = writer
            .create_manual_draft(&NewManualExperiment {
                experiment_name: format!("{row} for {system}"),
                exercise_type: exercise,
                executed_at_ns: AS_OF - days_ago * DAY,
                hypothesis: "The register and the plans match what runs".into(),
                method: "The owners went through the register line by line".into(),
                outcome: ManualOutcome::Passed,
                hypothesis_met: Some(true),
                findings: None,
                action_items: Vec::new(),
                target_system: Some(system.into()),
                target_environment: Some("prod".into()),
                blast_radius: None,
                recovery_time_s: None,
                duration_s: None,
                entered_by: "alice".into(),
                attestation: "I attest that this record reflects the review.".into(),
                renewal_due_ns: None,
                framework_refs: vec![row.into()],
                exercise: ExerciseDetail::default(),
            })
            .expect("the registry takes a record that cites the row");
        writer.submit_manual(&id, None, "alice").expect("submitted");
        writer
            .verify_manual(&id, "bob", Some("checked"))
            .expect("verified");
    }

    fn loaded(&self) -> Loaded {
        let reader = self.store.read_only().expect("a reader");
        let request = Request {
            envs: &[],
            lei: None,
            profile: None,
            as_of_ns: AS_OF,
            workloads: &[],
            proof_days: false,
        };
        loader::load(&reader, request, &HouseParams::default()).expect("the lake loads")
    }

    /// Store `journal` as a run against `system` in prod, with the
    /// definition it ran.
    fn run(&self, journal: &Journal, system: &str) {
        let definition = Experiment {
            title: journal.experiment_title.clone(),
            target: Some(ExperimentTarget {
                system: system.into(),
                technology: None,
                environment: Some("prod".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        };
        let stored = self
            .store
            .writer()
            .expect("a writer")
            .ingest_journal(journal, Some(&definition))
            .expect("the journal is stored");
        assert!(stored, "{} is a new run", journal.experiment_id);
    }

    /// Run `sql` on the lake, with `binds` bound to its placeholders.
    fn execute(&self, sql: &str, binds: &[&str; 1]) {
        self.store
            .writer()
            .expect("a writer")
            .execute(sql, binds)
            .expect("the statement runs");
    }
}

/// The recorded journal `name` of `examples/recorded`, as the run `id`
/// that started `days_ago` days before [`AS_OF`].
fn recorded(name: &str, id: &str, days_ago: i64) -> Journal {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../examples/recorded")
        .join(format!("{name}.journal.toon"));
    let journal = tumult_core::journal::read_journal(&path).expect("a recorded journal");
    let started_at_ns = AS_OF - days_ago * DAY;
    Journal {
        experiment_id: id.into(),
        started_at_ns,
        ended_at_ns: started_at_ns + (journal.ended_at_ns - journal.started_at_ns),
        ..journal
    }
}

/// The recorded oha spike of `examples/recorded` as the run `id`: a
/// performance run whose load ran its three windows and whose p99
/// latency objective was met.
fn spike(id: &str, days_ago: i64) -> Journal {
    recorded("checkout-spike-oha", id, days_ago)
}

/// The load facts the lake gives the run `id`.
fn load_of(loaded: &Loaded, id: &str) -> Option<LoadFacts> {
    let run = loaded.inputs.evidence.iter().find(|e| e.id == id);
    run.unwrap_or_else(|| panic!("no evidence {id}")).load
}

/// `(id, v)` of every run the row `id` accepts for Payments, best first.
fn accepted(loaded: &Loaded, id: &str) -> Vec<(String, f64)> {
    let params = HouseParams::default();
    let ctx = Ctx::new(&loaded.inputs, &params);
    let payments = loaded.inputs.function("cif-0001").expect("Payments");
    let row = tumult_core::compliance::requirement(id).expect("a registry row");
    ctx.evidence_rows(row, payments, AS_OF)
        .iter()
        .map(|scored| (scored.evidence.id.clone(), scored.v))
        .collect()
}

/// `(function, state, v)` of every cell of a row.
fn cells(loaded: &Loaded, row: &MatrixRow<'_>) -> Vec<(String, CellState, f64)> {
    row.cells
        .iter()
        .map(|c| {
            let function = loaded.inputs.functions[c.function].id.clone();
            (function, c.cell.state, c.cell.v)
        })
        .collect()
}

/// Art. 8(1) asks for a yearly review of the classified functions. A
/// review on record 100 days ago covers the row in full; one 400 days
/// ago is older than the year and covers it less.
#[test]
fn a_function_reviewed_100_days_ago_covers_art_8_1_and_one_reviewed_400_days_ago_does_not() {
    let lake = Lake::new("full");
    lake.record("payments-api", ExerciseType::Other, 100, "dora.art8.1");
    lake.record("reporting-api", ExerciseType::Other, 400, "dora.art8.1");
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    let row = matrix.row("dora.art8.1").expect("Art. 8(1) applies");
    let seen = cells(&loaded, row);

    assert_eq!(seen.len(), 2, "8(1) binds every function: {seen:?}");
    assert_eq!(
        seen[0],
        ("cif-0001".to_string(), CellState::Scored, 1.0),
        "{seen:?}"
    );
    let (function, state, v) = &seen[1];
    assert_eq!((function.as_str(), *state), ("cif-0002", CellState::Scored));
    assert!(*v > 0.0 && *v < 1.0, "a review of 400 days ago: {v}");
    for id in ART_8 {
        assert!(matrix.row(id).is_some(), "{id} applies to a full entity");
    }
}

/// Art. 8(5) is attested: until a record cites it, the row is unknown.
/// A verified record that cites it and names a service of Payments
/// covers that critical function in full. Reporting has the tier other,
/// so the row does not ask it for anything.
#[test]
fn a_verified_record_citing_art_8_5_covers_the_critical_function_in_full() {
    let lake = Lake::new("full");
    let params = HouseParams::default();
    let before = lake.loaded();
    let matrix = Matrix::build(&before.inputs, &params);
    let row = matrix.row("dora.art8.5").expect("Art. 8(5) applies");
    assert_eq!(
        cells(&before, row),
        [("cif-0001".to_string(), CellState::Unknown, 0.0)]
    );
    assert_eq!(
        row.reason(None),
        Some("no record citing dora.art8.5 on file")
    );

    lake.record("payments-api", ExerciseType::Other, 30, "dora.art8.5");
    let loaded = lake.loaded();
    let matrix = Matrix::build(&loaded.inputs, &params);
    let row = matrix.row("dora.art8.5").expect("Art. 8(5) applies");

    assert_eq!(
        cells(&loaded, row),
        [("cif-0001".to_string(), CellState::Scored, 1.0)]
    );
}

/// Art. 16(1): Arts. 5 to 15 do not bind an entity under the simplified
/// framework, so no Art. 8 row is scored for it, even with a record.
#[test]
fn a_simplified_entity_gets_not_applicable_for_every_art_8_row() {
    let lake = Lake::new("simplified");
    lake.record("payments-api", ExerciseType::Other, 100, "dora.art8.1");
    lake.record("payments-api", ExerciseType::Other, 100, "dora.art8.5");
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    assert!(
        matrix.rows.iter().all(|row| row.req.article != "8"),
        "no Art. 8 row is scored"
    );
    let na: Vec<&str> = matrix
        .na
        .iter()
        .filter(|r| r.article == "8")
        .map(|r| r.id)
        .collect();
    assert_eq!(na, ART_8);
}

/// Art. 28(8) asks for exit plans for the ICT services that support
/// critical or important functions. The register has one critical and
/// one other function; only the critical one is asked for a tested exit
/// plan, so its drill covers the row in full.
#[test]
fn the_exit_plan_row_counts_only_the_critical_function() {
    let lake = Lake::new("full");
    lake.record("payments-api", ExerciseType::Drill, 30, "dora.art28.8");
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    let row = matrix.row("dora.art28.8").expect("Art. 28(8) applies");

    assert_eq!(
        cells(&loaded, row),
        [("cif-0001".to_string(), CellState::Scored, 1.0)]
    );
    assert_eq!(matrix.article("28", None).coverage, Some(1.0));
}

/// RTS 2024/1774 Art. 9 asks for capacity and performance management.
/// A load run that ran its whole plan and judged its latency is evidence
/// of it: the oha spike of 80 days ago covers the critical function in
/// full. The k6 ramp of 120 days ago is older than the quarter the row
/// allows, so it counts less. Reporting has the tier `other`, and the
/// house asks the row of critical or important functions only.
#[test]
fn a_load_run_that_ran_its_plan_and_judged_its_latency_covers_rts_1774_art_9() {
    let lake = Lake::new("full");
    lake.run(&spike("perf-oha", 80), "payments-api");
    lake.run(
        &recorded("checkout-ramp-k6", "perf-k6", 120),
        "payments-api",
    );
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    let row = matrix
        .row("rts1774.art9")
        .expect("Art. 9 of the RTS applies");

    assert_eq!(
        cells(&loaded, row),
        [("cif-0001".to_string(), CellState::Scored, 1.0)]
    );
    let counted = LoadFacts {
        ran_plan: true,
        judged: true,
    };
    assert_eq!(load_of(&loaded, "perf-oha"), Some(counted));
    assert_eq!(load_of(&loaded, "perf-k6"), Some(counted));
    let runs = accepted(&loaded, "rts1774.art9");
    assert_eq!(runs[0], ("perf-oha".to_string(), 1.0), "{runs:?}");
    assert_eq!(runs[1].0, "perf-k6", "{runs:?}");
    assert!(runs[1].1 > 0.0 && runs[1].1 < 1.0, "{runs:?}");
}

/// A run proves nothing of capacity when no objective on latency,
/// throughput or capacity was judged: the saturation run judged its
/// availability only, the run under database load ran no load of its
/// own, and a latency objective that is inconclusive judged nothing.
#[test]
fn a_run_that_judged_no_latency_throughput_or_capacity_objective_is_no_capacity_evidence() {
    let lake = Lake::new("full");
    lake.run(
        &recorded("api-saturation", "perf-availability", 10),
        "payments-api",
    );
    lake.run(
        &recorded("pg-under-load", "perf-no-load", 10),
        "payments-api",
    );
    let mut inconclusive = spike("perf-inconclusive", 10);
    for verdict in &mut inconclusive
        .objectives
        .as_mut()
        .expect("objectives")
        .verdicts
    {
        verdict.state = NfrState::Inconclusive;
        verdict.observed = None;
        verdict.margin = None;
    }
    lake.run(&inconclusive, "payments-api");
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    let row = matrix
        .row("rts1774.art9")
        .expect("Art. 9 of the RTS applies");

    assert_eq!(
        cells(&loaded, row),
        [("cif-0001".to_string(), CellState::Scored, 0.0)]
    );
    assert!(accepted(&loaded, "rts1774.art9").is_empty());
    let unjudged = LoadFacts {
        ran_plan: true,
        judged: false,
    };
    assert_eq!(load_of(&loaded, "perf-availability"), Some(unjudged));
    assert_eq!(load_of(&loaded, "perf-no-load"), None);
    assert_eq!(load_of(&loaded, "perf-inconclusive"), Some(unjudged));
}

/// A load that did not run its whole plan did not measure the capacity
/// it was set to: one cut short by a window, one aborted, one that
/// measured no request, and one stored without a word on how its load
/// ran. None of them is evidence of RTS 2024/1774 Art. 9.
#[test]
fn a_load_that_did_not_run_its_whole_plan_is_no_evidence_of_rts_1774_art_9() {
    let lake = Lake::new("full");
    let mut cut_short = spike("perf-cut-short", 10);
    let load = cut_short.load_result.as_mut().expect("a load");
    load.execution.completed_windows = Some(2);
    lake.run(&cut_short, "payments-api");
    let mut aborted = spike("perf-aborted", 10);
    aborted
        .load_result
        .as_mut()
        .expect("a load")
        .execution
        .aborted = true;
    lake.run(&aborted, "payments-api");
    let mut silent = spike("perf-no-requests", 10);
    silent.load_result.as_mut().expect("a load").total_requests = 0;
    lake.run(&silent, "payments-api");
    lake.run(&spike("perf-unsaid", 10), "payments-api");
    lake.execute(
        "UPDATE load_results SET aborted = NULL, truncated = NULL WHERE experiment_id = ?",
        &["perf-unsaid"],
    );
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    let row = matrix
        .row("rts1774.art9")
        .expect("Art. 9 of the RTS applies");

    assert_eq!(
        cells(&loaded, row),
        [("cif-0001".to_string(), CellState::Scored, 0.0)]
    );
    let short = LoadFacts {
        ran_plan: false,
        judged: true,
    };
    for id in [
        "perf-cut-short",
        "perf-aborted",
        "perf-no-requests",
        "perf-unsaid",
    ] {
        assert_eq!(load_of(&loaded, id), Some(short), "{id}");
    }
}

/// A breached objective on latency is a judged objective: the run is a
/// failed test of capacity, not a missing one. Its blocking breach
/// failed the run, so it counts with the outcome factor of a failure.
#[test]
fn a_breached_latency_objective_is_a_failed_test_of_rts_1774_art_9() {
    let lake = Lake::new("full");
    let mut breached = spike("perf-breached", 10);
    breached.status = ExperimentStatus::Failed;
    let verdicts = &mut breached.objectives.as_mut().expect("objectives").verdicts;
    let p99 = verdicts
        .iter_mut()
        .find(|v| v.nfr_id == "p99-spike")
        .expect("the p99 objective");
    p99.state = NfrState::Breached;
    p99.observed = Some(1_200.0);
    p99.margin = Some(-200.0);
    lake.run(&breached, "payments-api");
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    let row = matrix
        .row("rts1774.art9")
        .expect("Art. 9 of the RTS applies");

    let failed = params.outcome.failed;
    assert_eq!(
        cells(&loaded, row),
        [("cif-0001".to_string(), CellState::Scored, failed)]
    );
    assert_eq!(
        accepted(&loaded, "rts1774.art9"),
        [("perf-breached".to_string(), failed)]
    );
}

/// The kind of a run does not decide: a chaos run with a load that ran
/// its plan and judged its latency is evidence too, as when a fault is
/// injected under load. A run whose kind is stored as `load`, the other
/// name of `performance`, reads as a performance run and counts.
#[test]
fn a_load_run_of_any_kind_counts_and_one_stored_as_load_reads_as_performance() {
    let lake = Lake::new("full");
    let mut under_fault = spike("chaos-under-load", 20);
    under_fault.kind = TestKind::Chaos;
    lake.run(&under_fault, "payments-api");
    lake.run(&spike("perf-named-load", 10), "payments-api");
    lake.execute(
        "UPDATE experiments SET test_kind = 'load' WHERE experiment_id = ?",
        &["perf-named-load"],
    );
    let loaded = lake.loaded();

    let kind = |id: &str| {
        let run = loaded.inputs.evidence.iter().find(|e| e.id == id);
        run.unwrap_or_else(|| panic!("no evidence {id}"))
            .kind
            .clone()
    };
    assert_eq!(kind("chaos-under-load").as_deref(), Some("chaos"));
    assert_eq!(kind("perf-named-load").as_deref(), Some("performance"));
    assert_eq!(
        accepted(&loaded, "rts1774.art9"),
        [
            ("perf-named-load".to_string(), 1.0),
            ("chaos-under-load".to_string(), 1.0)
        ]
    );
}

/// Art. 9 is in Title II of the RTS, which does not bind an entity under
/// the simplified framework of Art. 16(1). Its row is not applicable
/// there, whatever load runs the lake holds.
#[test]
fn rts_1774_art_9_is_not_applicable_under_the_simplified_profile() {
    let lake = Lake::new("simplified");
    lake.run(&spike("perf-oha", 10), "payments-api");
    let loaded = lake.loaded();
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);

    assert!(matrix.row("rts1774.art9").is_none());
    assert!(matrix.na.iter().any(|r| r.id == "rts1774.art9"));
}
