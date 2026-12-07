//! The incident rows and pillar L of the DORA score on a real lake: the
//! incidents a legal entity imported through the writer, read back by the
//! loader the way `GET /api/dora` and `GET /api/maturity` read them.
//!
//! Each test writes a register of two functions of one full-framework
//! entity to a lake in a temp dir, imports a file of `tumult.incidents/v1`
//! and scores the lake on 2026-06-30 at noon UTC. Runs are stored as the
//! root span of a run and its completion log, the way a run reports them.

use chrono::DateTime;
use serde_json::{json, Value};
use tumult_compliance::dora::coverage::{CellState, Ctx, Matrix};
use tumult_compliance::dora::loader::{self, Loaded, Request, FEED_NO_INCIDENT_IMPORT};
use tumult_compliance::dora::maturity::{self, Pillar, Scope};
use tumult_compliance::dora::model::{Incident, IncidentFeed};
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::register;
use tumult_core::compliance::incidents::{parse, LinkKind, SourceFormat};
use tumult_core::compliance::{requirement, IncidentFact};
use tumult_lake::{input_hash, IncidentImport, IncidentLink, LogRow, SpanRow, Store};

const LEI: &str = "529900T8BM49AURSDO55";
const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
/// 2026-06-30 12:00 UTC, the time the lake is scored at.
const AS_OF: i64 = 1_782_820_800 * S;
/// 2026-06-20 00:00 UTC, the time of the import.
const IMPORTED: i64 = 1_781_913_600 * S;

const ORG: &str = "
nodes:
  - {name: firm, kind: domain}
legal_entities:
  - {lei: 529900T8BM49AURSDO55, name: Firm One, profile: full, feeds: [incident]}
functions:
  - {id: cif-0001, name: Payments, tier: critical, org_unit: firm, services: [payments-api]}
  - {id: cif-0002, name: Reporting, tier: important, org_unit: firm, services: [reporting-api]}
";

/// A UTC time of RFC 3339 text, in nanoseconds.
fn at(text: &str) -> i64 {
    DateTime::parse_from_rfc3339(text)
        .unwrap_or_else(|e| panic!("{text}: {e}"))
        .timestamp_nanos_opt()
        .unwrap_or_else(|| panic!("{text} fits"))
}

/// A report of the incident `reference`, of the type of submission
/// `stage` (field 1.1), submitted at `submitted_at`, with `more` fields.
fn report(reference: &str, stage: &str, submitted_at: &str, more: Value) -> Value {
    let mut its = json!({"1.1": stage, "2.1": reference});
    let Value::Object(more) = more else {
        panic!("more fields are an object");
    };
    for (key, value) in more {
        its[key] = value;
    }
    json!({"submitted_at": submitted_at, "its": its})
}

/// INC-A: every report, the second intermediate one late, records of
/// activities, lessons, and a linked test.
fn full_story() -> Value {
    let mut initial = report(
        "INC-A",
        "initial_notification",
        "2026-03-02T12:30:00Z",
        json!({
            "2.2": "2026-03-02T08:10:00Z",
            "2.3": "2026-03-02T09:00:00Z",
            "2.5": ["critical_services_affected"]
        }),
    );
    initial["records"] = json!([{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}]);
    json!({
        "reports": [
            initial,
            report("INC-A", "intermediate_report", "2026-03-06T10:00:00Z", json!({
                "3.2": "2026-03-02T07:55:00Z",
                "3.3": "2026-03-02T11:40:00Z"
            })),
            report("INC-A", "intermediate_report", "2026-03-20T10:00:00Z", json!({})),
            report("INC-A", "final_report", "2026-04-10T15:00:00Z", json!({
                "4.6": "The standby took over. The failover test now kills the primary.",
                "4.7": "2026-03-25T09:00:00Z",
                "4.8": "2026-04-01T09:00:00Z"
            })),
        ],
        "tumult": {"functions": ["cif-0001"], "tests": ["payments-failover"]}
    })
}

/// INC-B: only an intermediate report, detected a day and a half before
/// it was classified, with the temporary actions and no criteria.
fn intermediate_only() -> Value {
    json!({
        "reports": [report("INC-B", "intermediate_report", "2026-05-10T00:00:00Z", json!({
            "2.2": "2026-05-01T00:00:00Z",
            "2.3": "2026-05-02T12:00:00Z",
            "3.34": "Traffic went to the second region."
        }))]
    })
}

/// INC-C: no time of its own, then reclassified as non-major.
fn reclassified() -> Value {
    json!({
        "reports": [
            report("INC-C", "initial_notification", "2026-04-01T08:00:00Z", json!({})),
            report(
                "INC-C",
                "major_incident_reclassified_as_non-major",
                "2026-04-02T08:00:00Z",
                json!({})
            ),
        ],
        "tumult": {"functions": ["cif-0002"]}
    })
}

/// INC-D: an initial notification with the time of occurrence and the
/// resolution, and no linked test.
fn occurrence_only() -> Value {
    json!({
        "reports": [report("INC-D", "initial_notification", "2026-06-01T08:00:00Z", json!({
            "3.2": "2026-06-01T06:00:00Z",
            "4.6": "A restart of the queue cleared it."
        }))],
        "tumult": {"functions": ["cif-0001"]}
    })
}

/// INC-E: reported after the as-of time.
fn reported_later() -> Value {
    json!({
        "reports": [report("INC-E", "initial_notification", "2026-07-01T08:00:00Z", json!({
            "2.2": "2026-06-30T20:00:00Z"
        }))]
    })
}

/// A lake in a temp dir that holds the register of [`ORG`].
struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
}

impl Lake {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        let declared = register::parse(ORG).expect("a valid org file");
        store
            .writer()
            .expect("a writer")
            .sync_ict_register(&declared.ict, AS_OF - 500 * DAY)
            .expect("the register is stored");
        Self { _dir: dir, store }
    }

    /// Import a file of `incidents` as the import `id`, made at `at_ns`.
    fn import(&self, id: &str, at_ns: i64, incidents: &[Value]) {
        let file = json!({
            "format": "tumult.incidents/v1",
            "lei": LEI,
            "period": {"from": "2026-01-01", "to": "2026-12-31"},
            "incidents": incidents,
        });
        let text = file.to_string();
        let parsed = parse(&text).unwrap_or_else(|e| panic!("{e}\n{file:#}"));
        self.store
            .writer()
            .expect("a writer")
            .record_incident_import(
                &IncidentImport {
                    import_id: id.to_string(),
                    source_format: SourceFormat::TumultV1,
                    file_sha256: input_hash(&text),
                    imported_by: "ops".to_string(),
                    imported_at_ns: at_ns,
                },
                &parsed,
            )
            .expect("the import is kept");
    }

    /// A person links the test `test` to the incident `reference` at
    /// `at_ns`.
    fn link_test(&self, reference: &str, test: &str, at_ns: i64) {
        let link = IncidentLink {
            reference: reference.to_string(),
            kind: LinkKind::Test,
            target: test.to_string(),
            added_by: "ops".to_string(),
            added_at_ns: at_ns,
            import_id: None,
        };
        self.store
            .writer()
            .expect("a writer")
            .add_incident_link(LEI, &link)
            .expect("the link is kept");
    }

    /// A run of the experiment `name` against `payments-api` that ended
    /// with `status` at `at_ns`.
    fn run(&self, id: &str, name: &str, status: &str, at_ns: i64) {
        let span = SpanRow {
            ts_ns: at_ns,
            trace_id: format!("t-{id}"),
            span_id: format!("s-{id}"),
            span_name: "resilience.experiment".into(),
            span_kind: "Internal".into(),
            service_name: "tumult".into(),
            experiment_id: Some(id.into()),
            experiment_name: Some(name.into()),
            target_system: Some("payments-api".into()),
            target_environment: Some("prod".into()),
            span_attrs: vec![("resilience.test.kind".into(), "dr".into())],
            events: "[]".into(),
            ..SpanRow::default()
        };
        let log = LogRow {
            ts_ns: at_ns,
            severity_text: "INFO".into(),
            body: "experiment.completed".into(),
            service_name: "tumult".into(),
            log_attrs: vec![
                ("experiment_id".into(), id.into()),
                ("status".into(), status.into()),
            ],
            ..LogRow::default()
        };
        let writer = self.store.writer().expect("a writer");
        writer.insert_spans(&[span]).expect("the span is stored");
        writer.insert_logs(&[log]).expect("the log is stored");
    }

    fn loaded(&self, as_of_ns: i64) -> Loaded {
        let reader = self.store.read_only().expect("a reader");
        let request = Request {
            envs: &[],
            lei: None,
            profile: None,
            as_of_ns,
            workloads: &[],
            proof_days: false,
        };
        loader::load(&reader, request, &HouseParams::default()).expect("the lake loads")
    }
}

/// The incidents the loader read, or a panic when the feed is not
/// connected.
fn incidents(loaded: &Loaded) -> &[Incident] {
    let IncidentFeed::Connected(incidents) = &loaded.inputs.incidents else {
        panic!("the incident feed is not connected");
    };
    incidents
}

fn incident<'l>(loaded: &'l Loaded, reference: &str) -> &'l Incident {
    incidents(loaded)
        .iter()
        .find(|i| i.id == reference)
        .unwrap_or_else(|| panic!("no incident {reference}"))
}

/// `(fact, due, met)` of each obligation of an incident, times as text.
fn obligations(incident: &Incident) -> Vec<(&'static str, Option<i64>, Option<i64>)> {
    incident
        .obligations
        .iter()
        .map(|o| (o.fact.as_str(), o.due_ns, o.met_ns))
        .collect()
}

/// What the row `id` shows for the function `function`: state, value and
/// reason.
fn cell(loaded: &Loaded, id: &str, function: &str) -> (CellState, f64, Option<String>) {
    let params = HouseParams::default();
    let row = requirement(id).unwrap_or_else(|| panic!("no row {id}"));
    let function = loaded
        .inputs
        .function(function)
        .unwrap_or_else(|| panic!("no function {function}"));
    let cell = Ctx::new(&loaded.inputs, &params).evaluate(row, function, loaded.inputs.as_of_ns);
    (cell.state, cell.v, cell.reason)
}

fn loop_closure(loaded: &Loaded) -> Pillar {
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);
    maturity::assess(&matrix, Scope::Entity).pillars.loop_
}

/// The state the loader gives the incident feed.
fn incident_feed(loaded: &Loaded) -> (bool, bool, Option<&'static str>) {
    let feed = loaded
        .feeds
        .iter()
        .find(|f| f.name == "incident")
        .expect("an incident feed");
    (feed.declared, feed.connected, feed.reason)
}

#[test]
fn an_import_connects_the_incident_feed_and_its_reports_become_obligations() {
    let lake = Lake::new();
    let before = lake.loaded(AS_OF);
    assert_eq!(before.inputs.incidents, IncidentFeed::NotConnected);
    assert_eq!(
        incident_feed(&before),
        (true, false, Some(FEED_NO_INCIDENT_IMPORT))
    );
    assert_eq!(
        cell(&before, "dora.art18.1", "cif-0001").0,
        CellState::Unknown
    );

    let stories = [
        full_story(),
        intermediate_only(),
        reclassified(),
        occurrence_only(),
        reported_later(),
    ];
    lake.import("i-1", IMPORTED, &stories);
    let loaded = lake.loaded(AS_OF);
    assert_eq!(incident_feed(&loaded), (true, true, None));
    let ids: Vec<&str> = incidents(&loaded).iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        ["INC-A", "INC-B", "INC-C", "INC-D"],
        "INC-E came later"
    );

    let a = incident(&loaded, "INC-A");
    assert_eq!(a.functions, ["cif-0001"]);
    assert_eq!(a.tests, ["payments-failover"]);
    assert_eq!(
        a.at_ns,
        at("2026-03-02T07:55:00Z"),
        "the time of occurrence"
    );
    assert_eq!(
        a.ended_ns,
        at("2026-04-01T09:00:00Z"),
        "the time it was resolved"
    );
    assert_eq!(
        obligations(a),
        [
            ("records", None, Some(at("2026-03-02T12:30:00Z"))),
            ("lessons", None, Some(IMPORTED)),
            ("classified", None, Some(at("2026-03-02T12:30:00Z"))),
            (
                "initial_notification",
                Some(at("2026-03-02T13:00:00Z")),
                Some(at("2026-03-02T12:30:00Z"))
            ),
            (
                "intermediate_report",
                Some(at("2026-03-05T12:30:00Z")),
                Some(at("2026-03-06T10:00:00Z"))
            ),
            (
                "final_report",
                Some(at("2026-04-20T10:00:00Z")),
                Some(at("2026-04-10T15:00:00Z"))
            ),
        ]
    );

    let b = incident(&loaded, "INC-B");
    assert!(b.functions.is_empty() && b.tests.is_empty());
    assert_eq!(b.at_ns, at("2026-05-01T00:00:00Z"), "the time of detection");
    assert_eq!(b.ended_ns, b.at_ns);
    assert_eq!(
        obligations(b),
        [
            ("records", None, Some(at("2026-05-10T00:00:00Z"))),
            ("lessons", None, None),
            ("classified", None, None),
            (
                "initial_notification",
                Some(at("2026-05-02T00:00:00Z")),
                None
            ),
            (
                "intermediate_report",
                Some(at("2026-05-05T00:00:00Z")),
                Some(at("2026-05-10T00:00:00Z"))
            ),
            ("final_report", Some(at("2026-06-10T00:00:00Z")), None),
        ]
    );

    let c = incident(&loaded, "INC-C");
    assert_eq!(c.at_ns, at("2026-04-01T08:00:00Z"), "its first report");
    assert_eq!(
        obligations(c),
        [
            ("records", None, None),
            ("lessons", None, None),
            ("classified", None, Some(at("2026-04-02T08:00:00Z"))),
        ],
        "no report is asked of an incident that is not major"
    );

    let d = incident(&loaded, "INC-D");
    assert_eq!(d.at_ns, at("2026-06-01T06:00:00Z"));
    assert_eq!(
        obligations(d)[1],
        ("lessons", None, None),
        "a resolution with no linked test"
    );
    assert_eq!(
        obligations(d)[3..],
        [
            (
                "initial_notification",
                Some(at("2026-06-02T06:00:00Z")),
                Some(at("2026-06-01T08:00:00Z"))
            ),
            (
                "intermediate_report",
                Some(at("2026-06-04T08:00:00Z")),
                None
            ),
            ("final_report", Some(at("2026-07-04T08:00:00Z")), None),
        ]
    );
}

#[test]
fn each_incident_row_reads_its_fact_for_the_functions_of_the_incident() {
    let lake = Lake::new();
    lake.import(
        "i-1",
        IMPORTED,
        &[
            full_story(),
            intermediate_only(),
            reclassified(),
            occurrence_only(),
        ],
    );
    let loaded = lake.loaded(AS_OF);
    // Payments has INC-A and INC-D, and INC-B of the whole entity.
    let payments = |id: &str| cell(&loaded, id, "cif-0001");
    assert_eq!(
        payments("dora.art11.8"),
        (CellState::Scored, 2.0 / 3.0, None)
    );
    assert_eq!(
        payments("dora.art13.3"),
        (CellState::Scored, 1.0 / 3.0, None)
    );
    assert_eq!(
        payments("dora.art18.1"),
        (CellState::Scored, 1.0 / 3.0, None)
    );
    assert_eq!(
        payments("dora.art19.4.a"),
        (
            CellState::Scored,
            2.0 / 3.0,
            Some("INC-B: initial notification not submitted, due 2026-05-02 00:00 UTC".into())
        )
    );
    assert_eq!(
        payments("dora.art19.4.b"),
        (
            CellState::Scored,
            2.0 / 3.0,
            Some(
                "INC-A: intermediate report sent 21 h 30 min after its deadline \
                 (2026-03-05 12:30 UTC); INC-B: intermediate report sent 5 d after its \
                 deadline (2026-05-05 00:00 UTC); INC-D: intermediate report not submitted, \
                 due 2026-06-04 08:00 UTC"
                    .into()
            )
        ),
        "a late report counts, a missing one does not"
    );
    assert_eq!(
        payments("dora.art19.4.c"),
        (
            CellState::Scored,
            0.5,
            Some("INC-B: final report not submitted, due 2026-06-10 00:00 UTC".into())
        ),
        "the final report of INC-D is not due yet"
    );
    // Reporting has INC-C, reclassified, and INC-B.
    let reporting = |id: &str| cell(&loaded, id, "cif-0002");
    assert_eq!(reporting("dora.art18.1"), (CellState::Scored, 0.5, None));
    assert_eq!(
        reporting("dora.art19.4.a"),
        (
            CellState::Scored,
            0.0,
            Some("INC-B: initial notification not submitted, due 2026-05-02 00:00 UTC".into())
        ),
        "INC-C is not major, so only INC-B is asked"
    );
}

#[test]
fn a_report_or_a_link_after_the_as_of_time_does_not_count_yet() {
    let lake = Lake::new();
    // The first two reports of INC-A were imported after they were sent,
    // the rest with the file of June.
    let mut first_two = full_story();
    first_two["reports"]
        .as_array_mut()
        .expect("a list of reports")
        .truncate(2);
    lake.import("i-0", at("2026-03-07T00:00:00Z"), &[first_two]);
    lake.import("i-1", IMPORTED, &[full_story(), occurrence_only()]);
    lake.link_test("INC-D", "restore-drill", AS_OF);
    lake.link_test("INC-D", "late-drill", AS_OF + 1);
    let loaded = lake.loaded(AS_OF);
    let d = incident(&loaded, "INC-D");
    assert_eq!(d.tests, ["restore-drill"]);
    assert_eq!(
        obligations(d)[1],
        ("lessons", None, Some(AS_OF)),
        "the lessons count from the time the test was linked, not the function"
    );

    // 2026-03-20, before the final report of INC-A.
    let march = lake.loaded(at("2026-03-20T10:00:00Z") - 1);
    let a = incident(&march, "INC-A");
    assert_eq!(
        a.ended_ns,
        at("2026-03-02T11:40:00Z"),
        "recovered, not resolved"
    );
    assert_eq!(
        obligations(a)[4..],
        [
            (
                "intermediate_report",
                Some(at("2026-03-05T12:30:00Z")),
                Some(at("2026-03-06T10:00:00Z"))
            ),
            ("final_report", Some(at("2026-04-06T10:00:00Z")), None),
        ],
        "the final report is due a month after the one intermediate report sent by then"
    );
    let exactly = lake.loaded(at("2026-03-20T10:00:00Z"));
    assert_eq!(
        obligations(incident(&exactly, "INC-A"))[5].1,
        Some(at("2026-04-20T10:00:00Z")),
        "a report submitted at the as-of time counts"
    );
}

#[test]
fn the_feed_stays_connected_for_a_year_after_an_import() {
    let lake = Lake::new();
    lake.import("i-1", IMPORTED, &[]);
    let year = 365 * DAY;
    let cases = [
        ("the time of the import", IMPORTED, true),
        ("a year later", IMPORTED + year, true),
        ("a year and a nanosecond later", IMPORTED + year + 1, false),
        ("before the import", IMPORTED - 1, false),
    ];
    for (what, as_of_ns, connected) in cases {
        let loaded = lake.loaded(as_of_ns);
        let feed = &loaded.inputs.incidents;
        assert_eq!(
            matches!(feed, IncidentFeed::Connected(_)),
            connected,
            "{what}"
        );
        assert_eq!(incident_feed(&loaded).1, connected, "{what}");
    }
    let loaded = lake.loaded(AS_OF);
    assert_eq!(
        cell(&loaded, "dora.art19.4.a", "cif-0001").0,
        CellState::NoEvents,
        "an import with no incident says there was none"
    );
}

#[test]
fn a_pass_of_the_linked_test_after_the_incident_closes_it_and_raises_l() {
    let lake = Lake::new();
    let imported = at("2026-04-11T00:00:00Z");
    lake.import("i-1", imported, &[full_story()]);
    // The failover test failed before the incident: a finding, and the
    // failure mode was tested before.
    lake.run(
        "r-before",
        "payments-failover",
        "failed",
        at("2026-02-01T10:00:00Z"),
    );
    let open = lake.loaded(AS_OF);
    // 0.75 of none of 2 closed (the incident and the finding), and 0.25
    // of the one incident tested before.
    assert_eq!(loop_closure(&open), Pillar::Value(25.0));

    // A pass after the incident was resolved closes both.
    lake.run(
        "r-after",
        "payments-failover",
        "passed",
        at("2026-04-15T10:00:00Z"),
    );
    let closed = lake.loaded(AS_OF);
    assert_eq!(loop_closure(&closed), Pillar::Value(100.0));
    assert!(tumult_compliance::dora::incident::closed(
        incident(&closed, "INC-A"),
        &closed.inputs.evidence,
        AS_OF
    ));
    // The lake as it stood before the pass still has the incident open.
    let earlier = lake.loaded(at("2026-04-15T10:00:00Z") - 1);
    assert!(!tumult_compliance::dora::incident::closed(
        incident(&earlier, "INC-A"),
        &earlier.inputs.evidence,
        earlier.inputs.as_of_ns
    ));
    assert_eq!(
        incident(&closed, "INC-A")
            .obligation(IncidentFact::Lessons)
            .map(|o| o.met_ns),
        Some(Some(imported)),
        "the lessons of the final report, and the test linked on import"
    );
}
