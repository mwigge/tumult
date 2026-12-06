//! The R6 testing year report: the tests of one critical or important
//! function in one calendar year, its rows without evidence, its findings
//! and the re-tests after them.
//!
//! The lake holds runs of `ledger` in 2024, 2025 and 2026, stored as their
//! journals, and one verified failover drill in 2026. The function
//! `cif-0001` binds `ledger`. Each test builds the report of one year
//! from that lake as the API and the CLI build it.

use std::path::Path;

use tumult_compliance::builders::{build_testing_year, House, TestingYearRequest};
use tumult_compliance::dora::model::days_from_civil;
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::year::Year;
use tumult_compliance::html::render;
use tumult_compliance::markup::doc_to_typst;
use tumult_compliance::{Block, Cell, ReportDoc, TemplateKind};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};
use tumult_lake::{
    ExerciseDetail, ExerciseType, IctFunction, IctFunctionService, IctLegalEntity, IctRegister,
    ManualOutcome, NewManualExperiment, Store, Writer,
};
use tumult_test_utils::assert_kept;

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;

/// The first nanosecond of a day, UTC.
fn day(year: i64, month: i64, day: i64) -> i64 {
    days_from_civil(year, month, day) * DAY
}

/// The time the reports are built at: 15 January 2027, after both years.
fn made_at() -> i64 {
    day(2027, 1, 15)
}

/// A run of `title` against `ledger` in `prod` that started at `at_ns`.
fn run(id: &str, title: &str, kind: TestKind, at_ns: i64, passed: bool) -> (Journal, Experiment) {
    let status = if passed {
        ExperimentStatus::Completed
    } else {
        ExperimentStatus::Deviated
    };
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.kind = kind;
    journal.experiment_title = title.into();
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = at_ns + 60 * S;
    let definition = Experiment {
        title: title.into(),
        target: Some(ExperimentTarget {
            system: "ledger".into(),
            technology: Some("postgresql".into()),
            environment: Some("prod".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// The runs of the lake. The first and the last of 2025 sit on the edges
/// of the year, and one more is the last nanosecond of 2024.
fn runs() -> Vec<(Journal, Experiment)> {
    let last_ns = |year: i64| day(year + 1, 1, 1) - 1;
    vec![
        run(
            "r-2024",
            "ledger pod kill",
            TestKind::Chaos,
            last_ns(2024),
            true,
        ),
        run(
            "r-2025-a",
            "ledger pod kill",
            TestKind::Chaos,
            day(2025, 1, 1),
            true,
        ),
        run(
            "r-2025-b",
            "ledger zone loss",
            TestKind::Dr,
            day(2025, 6, 1),
            false,
        ),
        run(
            "r-2025-c",
            "ledger zone loss",
            TestKind::Dr,
            day(2025, 6, 15),
            true,
        ),
        run(
            "r-2025-d",
            "ledger pod kill",
            TestKind::Chaos,
            last_ns(2025),
            true,
        ),
        run(
            "r-2026-a",
            "ledger pod kill",
            TestKind::Chaos,
            day(2026, 1, 1),
            true,
        ),
        run(
            "r-2026-b",
            "ledger restore backup",
            TestKind::Dr,
            day(2026, 2, 1),
            false,
        ),
        run(
            "r-2026-c",
            "ledger restore backup",
            TestKind::Dr,
            day(2026, 2, 8),
            false,
        ),
    ]
}

/// One critical function, `cif-0001`, that `ledger` binds to.
fn register() -> IctRegister {
    IctRegister {
        legal_entities: vec![IctLegalEntity {
            lei: "529900T8BM49AURSDO55".into(),
            name: "Demo Bank".into(),
            profile: "full".into(),
            ..IctLegalEntity::default()
        }],
        functions: vec![IctFunction {
            function_id: "cif-0001".into(),
            lei: "529900T8BM49AURSDO55".into(),
            name: "Ledger".into(),
            licensed_activity: "payment services".into(),
            tier: "critical".into(),
            rto_s: Some(900.0),
            rpo_s: Some(60.0),
            active: true,
            ..IctFunction::default()
        }],
        services: vec![IctFunctionService {
            function_id: "cif-0001".into(),
            kind: "service".into(),
            pattern: "ledger".into(),
        }],
    }
}

/// A verified failover drill of `ledger` on 1 March 2026.
fn enter_drill(writer: &Writer) {
    let drill = NewManualExperiment {
        experiment_name: "ledger failover drill".into(),
        exercise_type: ExerciseType::Failover,
        executed_at_ns: day(2026, 3, 1),
        hypothesis: "The standby takes the writes within 15 minutes".into(),
        method: "Stop the primary and promote the standby by hand".into(),
        outcome: ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("ledger".into()),
        target_environment: Some("prod".into()),
        blast_radius: None,
        recovery_time_s: Some(600.0),
        duration_s: None,
        entered_by: "alice".into(),
        attestation: "I attest this record reflects the exercise as executed.".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: ExerciseDetail::default(),
    };
    let id = writer.create_manual_draft(&drill).unwrap();
    writer.submit_manual(&id, None, "alice").unwrap();
    writer.verify_manual(&id, "bob", None).unwrap();
}

/// The seeded lake.
struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
    params: HouseParams,
}

impl Lake {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
        {
            let writer = store.writer().unwrap();
            writer
                .sync_ict_register(&register(), day(2024, 1, 1))
                .unwrap();
            for (journal, definition) in runs() {
                assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
            }
            enter_drill(&writer);
        }
        Self {
            _dir: dir,
            store,
            params: HouseParams::default(),
        }
    }

    /// The report of `function` in `year`, or none.
    fn report(&self, function: &str, year: i32) -> Option<ReportDoc> {
        let reader = self.store.read_only().unwrap();
        let request = TestingYearRequest {
            function,
            year: Year::of(year, made_at()).unwrap(),
        };
        let house = House::of(&self.params);
        build_testing_year(&reader, &house, &request, made_at(), &[]).unwrap()
    }
}

/// The text of a cell.
fn text(cell: &Cell) -> &str {
    match cell {
        Cell::Text(t) | Cell::Status(t) => t,
    }
}

/// The KPI cards of the report, as (label, value).
fn kpis(doc: &ReportDoc) -> Vec<(String, String)> {
    doc.blocks
        .iter()
        .find_map(|b| match b {
            Block::Kpis(cards) => Some(
                cards
                    .iter()
                    .map(|(label, value, _)| (label.clone(), value.clone()))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no KPI cards in {:#?}", doc.blocks))
}

/// The rows, as text, of the first table after the heading `title`.
fn table(doc: &ReportDoc, title: &str) -> Vec<Vec<String>> {
    let start = doc
        .blocks
        .iter()
        .position(|b| matches!(b, Block::H2(t) if t == title))
        .unwrap_or_else(|| panic!("no heading {title:?} in {:#?}", doc.blocks));
    doc.blocks[start + 1..]
        .iter()
        .take_while(|b| !matches!(b, Block::H1(_) | Block::H2(_)))
        .find_map(|b| match b {
            Block::Table { rows, .. } => Some(
                rows.iter()
                    .map(|row| row.iter().map(|c| text(c).to_string()).collect())
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| (*c).to_string()).collect()
}

fn kpi(label: &str, value: &str) -> (String, String) {
    (label.to_string(), value.to_string())
}

#[test]
fn the_report_of_2025_counts_the_tests_findings_and_re_tests_of_that_year_only() {
    let lake = Lake::new();

    let doc = lake.report("cif-0001", 2025).expect("the report of 2025");

    assert_eq!(doc.meta.template, TemplateKind::TestingYear);
    assert!(
        doc.meta.doc_id.starts_with("KRK-R6-20270115-"),
        "{}",
        doc.meta.doc_id
    );
    assert_eq!(doc.meta.title, "Testing year 2025: Ledger");
    let year = Year::of(2025, made_at()).unwrap();
    assert_eq!(doc.meta.period, Some((year.from_ns(), year.to_ns())));
    assert_eq!(doc.meta.data_as_of_ns, year.to_ns());
    let gaps = table(&doc, "Rows without evidence").len().to_string();
    assert_eq!(
        kpis(&doc),
        [
            kpi("Tests", "4"),
            kpi("Rows without evidence", &gaps),
            kpi("Findings opened", "1"),
            kpi("Findings closed", "1"),
            kpi("Re-tests", "1"),
        ]
    );
    assert_eq!(
        table(&doc, "Tests by kind"),
        [row(&["chaos", "2", "0", "2"]), row(&["dr", "2", "0", "2"])]
    );
    assert_eq!(
        table(&doc, "Findings"),
        [row(&[
            "ledger zone loss",
            "dr",
            "2025-06-01",
            "1",
            "2025-06-15"
        ])]
    );
}

#[test]
fn the_report_of_2026_counts_its_own_runs_and_the_drill_of_that_year() {
    let lake = Lake::new();

    let doc = lake.report("cif-0001", 2026).expect("the report of 2026");

    let gaps = table(&doc, "Rows without evidence").len().to_string();
    assert_eq!(
        kpis(&doc),
        [
            kpi("Tests", "4"),
            kpi("Rows without evidence", &gaps),
            kpi("Findings opened", "2"),
            kpi("Findings closed", "0"),
            kpi("Re-tests", "1"),
        ]
    );
    assert_eq!(
        table(&doc, "Tests by kind"),
        [row(&["chaos", "1", "0", "1"]), row(&["dr", "2", "1", "3"])]
    );
    assert_eq!(
        table(&doc, "Findings"),
        [
            row(&["ledger restore backup", "dr", "2026-02-01", "1", "none"]),
            row(&["ledger restore backup", "dr", "2026-02-08", "0", "none"]),
        ]
    );
}

#[test]
fn a_year_without_tests_lists_every_row_of_the_function_as_a_gap() {
    let lake = Lake::new();

    let empty = lake.report("cif-0001", 2023).expect("the report of 2023");
    let tested = lake.report("cif-0001", 2025).expect("the report of 2025");

    assert_eq!(table(&empty, "Tests by kind"), Vec::<Vec<String>>::new());
    assert_eq!(table(&empty, "Findings"), Vec::<Vec<String>>::new());
    let empty_gaps = table(&empty, "Rows without evidence");
    let tested_gaps = table(&tested, "Rows without evidence");
    assert!(
        tested_gaps.len() < empty_gaps.len(),
        "{tested_gaps:?} against {empty_gaps:?}"
    );
    let row_ids: Vec<&str> = empty_gaps.iter().map(|r| r[0].as_str()).collect();
    assert!(row_ids.contains(&"Art. 13(5)"), "{row_ids:?}");
    assert!(row_ids.contains(&"Art. 24(6)"), "{row_ids:?}");
}

#[test]
fn a_function_that_is_not_registered_has_no_report() {
    let lake = Lake::new();

    assert!(lake.report("cif-9999", 2025).is_none());
}

#[test]
fn the_report_holds_numbers_and_no_verdict_words() {
    let lake = Lake::new();
    let doc = lake.report("cif-0001", 2025).expect("the report of 2025");

    let html = render(&doc).to_lowercase();

    for word in ["compliant", "insufficient", "operating", "passed", "failed"] {
        assert!(!html.contains(word), "the report says {word:?}");
    }
}

#[test]
fn the_report_of_2025_is_the_one_kept_with_the_tests() {
    let lake = Lake::new();
    let mut doc = lake.report("cif-0001", 2025).expect("the report of 2025");
    assert_eq!(doc.meta.version, env!("CARGO_PKG_VERSION"));
    doc.meta.version = "{version}".into();

    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    assert_kept(&kept.join("testing-year-2025.html"), &render(&doc));
    assert_kept(&kept.join("testing-year-2025.typ"), &doc_to_typst(&doc).0);
}
