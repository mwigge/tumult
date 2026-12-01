//! Rows of the DORA registry scored on a real lake, the way
//! `GET /api/dora` scores them: the exit plan row of Art. 28(8) on
//! critical or important functions only.
//!
//! Each test writes a register of two functions to a lake in a temp dir.
//! Payments is critical and runs `payments-api`; Reporting has the tier
//! `other` and runs `reporting-api`. Records are entered the way the
//! registry takes them: alice enters and submits, bob verifies.

use tumult_compliance::dora::coverage::{CellState, Matrix, MatrixRow};
use tumult_compliance::dora::loader::{self, Loaded, Request};
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::register;
use tumult_lake::{ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment, Store};

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
/// The time the lake is scored at.
const AS_OF: i64 = 1_800_000_000 * S;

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
