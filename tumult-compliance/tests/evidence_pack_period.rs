//! The evidence pack (R2) follows its period.
//!
//! The lake holds runs and verified manual records of several ages: inside
//! the last 24 hours, inside the last 7 days, and older than that. A pack
//! of 24 hours or 7 days lists in its register, its independence count,
//! its attestation appendix and its findings only what was executed in
//! its period. A pack with no period lists every run on record. A scoped
//! pack lists only the runs of its environments.

use tumult_compliance::builders::{build_evidence_pack, House};
use tumult_compliance::dora::HouseParams;
use tumult_compliance::html::fmt_date;
use tumult_compliance::{Block, Cell, ReportDoc};
use tumult_lake::{
    ExerciseDetail, ExerciseType, LogRow, ManualOutcome, NewManualExperiment, SpanRow, Store,
    Tester, TesterKind, Writer,
};

const S: i64 = 1_000_000_000;
const HOUR: i64 = 3_600 * S;
const DAY: i64 = 24 * HOUR;
/// The time the packs are built at.
const AS_OF: i64 = 1_800_000_000 * S;

/// An automated run: its root span and the log that says how it ended.
fn run(writer: &Writer, name: &str, env: &str, ts_ns: i64, status: &str) {
    writer
        .insert_spans(&[SpanRow {
            ts_ns,
            trace_id: format!("trace-{name}"),
            span_id: format!("span-{name}"),
            span_name: "resilience.experiment".into(),
            span_kind: "Internal".into(),
            duration_ns: HOUR,
            service_name: "tumult".into(),
            experiment_id: Some(format!("run-{name}")),
            experiment_name: Some(name.into()),
            target_system: Some("ledger".into()),
            target_environment: Some(env.into()),
            events: "[]".into(),
            ..SpanRow::default()
        }])
        .unwrap();
    writer
        .insert_logs(&[LogRow {
            ts_ns: ts_ns + 60 * S,
            severity_text: "INFO".into(),
            body: "experiment.completed".into(),
            trace_id: Some(format!("trace-{name}")),
            span_id: None,
            service_name: "tumult".into(),
            log_attrs: vec![
                ("experiment_id".to_string(), format!("run-{name}")),
                ("status".to_string(), status.to_string()),
            ],
            resource_attrs: vec![],
            ..LogRow::default()
        }])
        .unwrap();
}

/// A verified manual record in `prod` that names an external tester.
fn record(writer: &Writer, name: &str, executed_at_ns: i64) {
    let id = writer
        .create_manual_draft(&NewManualExperiment {
            experiment_name: name.into(),
            exercise_type: ExerciseType::GameDay,
            executed_at_ns,
            hypothesis: "The standby takes the load".into(),
            method: "Stop the primary".into(),
            outcome: ManualOutcome::Passed,
            hypothesis_met: Some(true),
            findings: None,
            action_items: vec![],
            target_system: Some("ledger".into()),
            target_environment: Some("prod".into()),
            blast_radius: None,
            recovery_time_s: None,
            duration_s: None,
            entered_by: "alice".into(),
            attestation: "I attest this record reflects the exercise.".into(),
            renewal_due_ns: None,
            framework_refs: vec![],
            exercise: ExerciseDetail {
                tester: Some(Tester {
                    name: "Ridge Recovery Partners".into(),
                    kind: TesterKind::External,
                }),
                ..ExerciseDetail::default()
            },
        })
        .unwrap();
    writer.submit_manual(&id, None, "alice").unwrap();
    writer.verify_manual(&id, "bob", None).unwrap();
}

/// A lake with runs and records inside and outside 24 hours and 7 days.
fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    {
        let writer = store.writer().unwrap();
        // Inside 24 hours.
        run(&writer, "day-exp", "prod", AS_OF - 2 * HOUR, "completed");
        run(&writer, "staging-exp", "staging", AS_OF - HOUR, "deviated");
        // Inside 7 days, not inside 24 hours.
        record(&writer, "week-drill", AS_OF - 3 * DAY);
        run(&writer, "week-exp", "prod", AS_OF - 4 * DAY, "deviated");
        // Older than 7 days.
        record(&writer, "old-drill", AS_OF - 20 * DAY);
        run(&writer, "old-exp", "prod", AS_OF - 20 * DAY, "deviated");
    }
    (dir, store)
}

/// The DORA pack of the lake over `period`, for the environments `envs`.
fn pack(store: &Store, period: Option<i64>, envs: &[String]) -> ReportDoc {
    let reader = store.read_only().unwrap();
    build_evidence_pack(
        &reader,
        "dora",
        period,
        AS_OF,
        envs,
        &House::of(&HouseParams::default()),
    )
    .unwrap()
}

/// The text of a cell.
fn text(cell: &Cell) -> &str {
    match cell {
        Cell::Text(s) | Cell::Status(s) => s,
    }
}

/// The blocks after the heading `title` up to the next heading.
fn under<'a>(doc: &'a ReportDoc, title: &str) -> &'a [Block] {
    let start = doc
        .blocks
        .iter()
        .position(|b| matches!(b, Block::H1(t) | Block::H2(t) if t == title))
        .unwrap_or_else(|| panic!("no heading {title:?} in {:#?}", doc.blocks));
    let rest = &doc.blocks[start + 1..];
    let end = rest
        .iter()
        .position(|b| matches!(b, Block::H1(_) | Block::H2(_)))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The first paragraph after the heading `title`.
fn first_paragraph<'a>(doc: &'a ReportDoc, title: &str) -> &'a str {
    under(doc, title)
        .iter()
        .find_map(|b| match b {
            Block::Paragraph(p) => Some(p.as_str()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no paragraph under {title:?}"))
}

/// The experiment names of the test register, sorted.
fn register(doc: &ReportDoc) -> Vec<String> {
    let mut names: Vec<String> = under(doc, "Test register")
        .iter()
        .find_map(|b| match b {
            Block::Table { rows, .. } => {
                Some(rows.iter().map(|r| text(&r[0]).to_string()).collect())
            }
            _ => None,
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The open findings, as the pack gives them.
fn findings(doc: &ReportDoc) -> Vec<String> {
    under(doc, "Findings log")
        .iter()
        .find_map(|b| match b {
            Block::Bullets(items) => Some(items.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The records of the attestation appendix, by their H3 headings.
fn appendix(doc: &ReportDoc) -> Vec<String> {
    doc.blocks
        .iter()
        .skip_while(|b| !matches!(b, Block::H2(t) if t == "Manual attestation appendix"))
        .take_while(|b| !matches!(b, Block::H2(t) if t == "Findings log"))
        .filter_map(|b| match b {
            Block::H3(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

/// The finding line of a deviated run of `ledger` at `ts_ns`.
fn finding(name: &str, ts_ns: i64) -> String {
    format!("{name} (ledger): deviated — last run {}", fmt_date(ts_ns))
}

#[test]
fn a_pack_of_24_hours_lists_only_the_runs_of_its_day() {
    let (_dir, store) = lake();

    let doc = pack(&store, Some(DAY), &[]);

    assert_eq!(register(&doc), ["day-exp", "staging-exp"]);
    assert_eq!(
        first_paragraph(&doc, "Independence"),
        "0 of 2 tests name an external tester."
    );
    assert_eq!(
        findings(&doc),
        [finding("staging-exp", AS_OF - HOUR)],
        "{:#?}",
        doc.blocks
    );
    assert_eq!(appendix(&doc), Vec::<String>::new());
}

#[test]
fn a_pack_of_7_days_lists_the_runs_and_records_of_its_week() {
    let (_dir, store) = lake();

    let doc = pack(&store, Some(7 * DAY), &[]);

    assert_eq!(
        register(&doc),
        ["day-exp", "staging-exp", "week-drill", "week-exp"]
    );
    assert_eq!(
        first_paragraph(&doc, "Independence"),
        "1 of 4 tests name an external tester."
    );
    assert_eq!(
        findings(&doc),
        [
            finding("staging-exp", AS_OF - HOUR),
            finding("week-exp", AS_OF - 4 * DAY)
        ]
    );
    assert_eq!(
        appendix(&doc),
        [format!("week-drill — {}", fmt_date(AS_OF - 3 * DAY))]
    );
}

#[test]
fn the_scope_line_says_the_register_and_the_findings_follow_the_period() {
    let (_dir, store) = lake();

    let doc = pack(&store, Some(DAY), &[]);

    assert_eq!(
        first_paragraph(&doc, "Scope and methodology"),
        format!(
            "This pack summarises the resilience testing evidence Tumult recorded for the \
             DORA framework over the period {} – {}; 2 experiments ran in the period. The test \
             register, the independence count, the attestation appendix and the findings log \
             list only the runs and records executed in the period, each experiment by its \
             latest run in the period. An automated experiment is a chaos or continuity test \
             that Tumult ran. The outcome of a run is the status that run recorded; a manual \
             exercise has the outcome of its verified record.",
            fmt_date(AS_OF - DAY),
            fmt_date(AS_OF)
        )
    );
}

#[test]
fn a_period_with_no_run_says_so_in_the_scope_line_and_the_register() {
    let (_dir, store) = lake();

    let doc = pack(&store, Some(DAY), &["test".to_string()]);

    assert!(
        first_paragraph(&doc, "Scope and methodology")
            .contains("; no experiment ran in the period. The test register"),
        "{}",
        first_paragraph(&doc, "Scope and methodology")
    );
    assert_eq!(
        first_paragraph(&doc, "Test register"),
        "No experiments ran in the period."
    );
}

#[test]
fn a_pack_with_no_period_lists_every_run_on_record() {
    let (_dir, store) = lake();

    let doc = pack(&store, None, &[]);

    assert_eq!(
        register(&doc),
        [
            "day-exp",
            "old-drill",
            "old-exp",
            "staging-exp",
            "week-drill",
            "week-exp"
        ]
    );
    assert_eq!(
        first_paragraph(&doc, "Independence"),
        "2 of 6 tests name an external tester."
    );
    assert_eq!(findings(&doc).len(), 3, "{:?}", findings(&doc));
    assert_eq!(appendix(&doc).len(), 2, "{:?}", appendix(&doc));
    assert!(first_paragraph(&doc, "Scope and methodology")
        .contains("for the DORA framework; 6 experiments are on record. An automated"));
}

#[test]
fn a_scoped_pack_of_7_days_lists_only_the_runs_of_its_environments() {
    let (_dir, store) = lake();

    let staging = pack(&store, Some(7 * DAY), &["staging".to_string()]);
    let prod = pack(&store, Some(7 * DAY), &["prod".to_string()]);

    assert_eq!(register(&staging), ["staging-exp"]);
    assert_eq!(
        first_paragraph(&staging, "Independence"),
        "0 of 1 test name an external tester."
    );
    assert_eq!(findings(&staging), [finding("staging-exp", AS_OF - HOUR)]);
    assert_eq!(appendix(&staging), Vec::<String>::new());
    assert_eq!(register(&prod), ["day-exp", "week-drill", "week-exp"]);
    assert_eq!(
        first_paragraph(&prod, "Independence"),
        "1 of 3 tests name an external tester."
    );
    assert_eq!(findings(&prod), [finding("week-exp", AS_OF - 4 * DAY)]);
}
