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
use tumult_compliance::typst_pdf::render_pdf;
use tumult_compliance::{Block, Cell, ReportDoc, TemplateKind};
use tumult_core::slo::{test_advice, EventCounts, SloDefinition, SloImpact, TestPolicy};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};
use tumult_lake::{
    ExerciseDetail, ExerciseType, IctFunction, IctFunctionService, IctLegalEntity, IctRegister,
    ManualOutcome, NewManualExperiment, SloDay, SloDayKey, SloStatus, Store, Writer,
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

// ── Service level objectives ─────────────────────────────────────────────

/// The active SLO of `ledger`.
const SLO: &str = "ledger-availability";
/// A draft SLO of `ledger`: not approved, so not in the report.
const DRAFT: &str = "ledger-latency";

/// An SLO of `ledger` that aims at 99 % of good answers over 28 days.
fn slo(id: &str, name: &str) -> SloDefinition {
    let yaml = format!(
        "id: {id}\nname: {name}\nservice: ledger\n\
         sli:\n  kind: availability\n  source: spans\n  good:\n    http_status_below: 500\n\
         objective:\n  target: 0.99\n  window_days: 28\n"
    );
    SloDefinition::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

/// What a run did to `slo`: the band its advice gave at the start of the
/// run, read from `budget_left`, and the share of the budget it burned.
fn impact(slo: &str, budget_left: f64, burned: f64) -> SloImpact {
    SloImpact {
        slo_id: slo.into(),
        objectives: vec!["answers".into()],
        target: 0.99,
        window_days: 28,
        probes: vec![],
        valid_events: 100,
        bad_events: 5,
        burn_rate: Some(5.0),
        budget_burned: Some(burned),
        downtime_seen_s: Some(0.0),
        recovered: None,
        rts: None,
        advice_at_start: Some(test_advice(budget_left, 0.5, &TestPolicy::default())),
    }
}

impl Lake {
    /// The lake with an active and a draft SLO of `ledger`, saved on
    /// 1 June 2024. The active one counted 993 good of 1000 events on each
    /// of the last 30 days of 2025 and of 2026. One more chaos run of 2025,
    /// on 1 September, named both: the active one was in the care band at
    /// its start, and the run burned 5 % of its budget.
    fn with_slo() -> Self {
        let lake = Self::new();
        {
            let writer = lake.store.writer().unwrap();
            let saved = day(2024, 6, 1);
            let version = writer
                .save_slo(&slo(SLO, "Ledger answers"), SloStatus::Active, "ops", saved)
                .unwrap();
            writer
                .save_slo(
                    &slo(DRAFT, "Ledger is fast"),
                    SloStatus::Draft,
                    "ops",
                    saved,
                )
                .unwrap();
            let key = SloDayKey {
                slo_id: SLO.into(),
                version,
                environment: None,
            };
            let counts = EventCounts::new(993, 1000).unwrap();
            for year in [2025, 2026] {
                let last = days_from_civil(year, 12, 31);
                let days: Vec<SloDay> = (0..30)
                    .map(|back| SloDay {
                        day: last - back,
                        counts,
                    })
                    .collect();
                writer
                    .store_slo_days(&key, &days, day(year + 1, 1, 1))
                    .unwrap();
            }
            let (mut journal, definition) = run(
                "r-2025-slo",
                "ledger cache loss",
                TestKind::Chaos,
                day(2025, 9, 1),
                true,
            );
            journal.slo_impacts = vec![impact(SLO, 0.3, 0.05), impact(DRAFT, 0.8, 0.01)];
            assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
        }
        lake
    }
}

/// The blocks of the section `title`, up to the next heading of its level.
fn section<'a>(doc: &'a ReportDoc, title: &str) -> &'a [Block] {
    let start = doc
        .blocks
        .iter()
        .position(|b| matches!(b, Block::H2(t) if t == title))
        .unwrap_or_else(|| panic!("no heading {title:?} in {:#?}", doc.blocks));
    let rest = &doc.blocks[start + 1..];
    let end = rest
        .iter()
        .position(|b| matches!(b, Block::H1(_) | Block::H2(_)))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The text of each block of a section, in order: a heading, a
/// paragraph, a key with its value, and the head and each row of a table.
fn lines(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::H3(t) => out.push(format!("### {t}")),
            Block::Paragraph(t) => out.push(t.clone()),
            Block::KeyValues(pairs) => out.extend(
                pairs
                    .iter()
                    .map(|(key, value)| format!("{key}: {}", text(value))),
            ),
            Block::Table { headers, rows, .. } => {
                out.push(headers.join(" | "));
                out.extend(
                    rows.iter()
                        .map(|r| r.iter().map(text).collect::<Vec<_>>().join(" | ")),
                );
            }
            other => out.push(format!("{other:?}")),
        }
    }
    out
}

#[test]
fn the_report_has_a_section_on_each_active_slo_with_its_attainment_budget_and_advice() {
    let lake = Lake::with_slo();

    let doc = lake.report("cif-0001", 2025).expect("the report of 2025");

    let shown = lines(section(&doc, "Service level objectives"));
    assert_eq!(
        shown[1..6],
        [
            "### Ledger answers (ledger-availability)",
            "Attainment: 99.3 %",
            "Budget left: 30 %",
            "Test advice: care",
            "Why: 30 % of the error budget is left, under 50 %: test with care, with a small \
             blast radius and off peak.",
        ],
        "{shown:#?}"
    );
    assert!(
        !shown.iter().any(|line| line.contains(DRAFT)),
        "a draft SLO is not in the report: {shown:#?}"
    );
}

#[test]
fn the_section_of_an_slo_lists_the_tests_of_the_year_that_named_it() {
    let lake = Lake::with_slo();

    let doc = lake.report("cif-0001", 2025).expect("the report of 2025");

    let shown = lines(section(&doc, "Service level objectives"));
    assert_eq!(
        shown[6..],
        [
            "Date | Test | Id | Band at start | Budget burned",
            "2025-09-01 | ledger cache loss | r-2025-slo | care | 5 %",
        ],
        "{shown:#?}"
    );
}

#[test]
fn a_year_whose_tests_named_no_slo_says_so_under_the_slo() {
    let lake = Lake::with_slo();

    let doc = lake.report("cif-0001", 2026).expect("the report of 2026");

    let shown = lines(section(&doc, "Service level objectives"));
    assert_eq!(
        shown.last().map(String::as_str),
        Some("No test of the function in 2026 named this SLO."),
        "{shown:#?}"
    );
}

#[test]
fn a_function_without_an_active_slo_says_so_in_the_section() {
    let lake = Lake::new();

    let doc = lake.report("cif-0001", 2025).expect("the report of 2025");

    let shown = lines(section(&doc, "Service level objectives"));
    assert_eq!(
        shown.last().map(String::as_str),
        Some(
            "No active SLO serves the function, or none counted an event in its window, so \
             there is nothing to show."
        ),
        "{shown:#?}"
    );
}

#[test]
fn the_section_on_the_slos_is_in_the_html_and_the_pdf() {
    let lake = Lake::with_slo();
    let doc = lake.report("cif-0001", 2025).expect("the report of 2025");

    let html = render(&doc);
    let typst = doc_to_typst(&doc).0;

    // Typst markup writes a hyphen as `\-`.
    for (html_words, typst_words) in [
        ("Service level objectives", "Service level objectives"),
        (
            "Ledger answers (ledger-availability)",
            "Ledger answers (ledger\\-availability)",
        ),
        ("r-2025-slo", "r\\-2025\\-slo"),
        ("Band at start", "Band at start"),
    ] {
        assert!(html.contains(html_words), "the HTML has no {html_words:?}");
        assert!(
            typst.contains(typst_words),
            "the PDF has no {typst_words:?}"
        );
    }
    let pdf = render_pdf(&doc).expect("the PDF compiles");
    assert!(pdf.starts_with(b"%PDF"));
}
