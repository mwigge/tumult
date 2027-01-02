//! What a person confirmed of the text about an incident, and the hours and
//! runs that the look for odd behaviour reads, on a real lake in a temp dir.

#![cfg(feature = "duckdb")]

use serde_json::json;
use tumult_core::compliance::incidents::{parse, SourceFormat};
use tumult_lake::{
    CauseChange, ConnectorFeed, IncidentCause, IncidentImport, OutsideFacts, OutsideHour,
    OutsideRead, RunTime, SeriesHour, SpanRow, Store,
};

const LEI: &str = "529900T8BM49AURSDO55";
const HOUR_NS: i64 = 3_600_000_000_000;
/// 2026-11-18T00:00:00Z, the start of a day.
const T0: i64 = 1_794_960_000_000_000_000;

fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

/// A lake that keeps the incident INC-1.
fn lake_with_an_incident() -> (tempfile::TempDir, Store) {
    let (dir, store) = lake();
    let file = json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": [{"reports": [{
            "submitted_at": "2026-03-02T12:30:00Z",
            "its": {"1.1": "initial_notification", "2.1": "INC-1"},
        }]}],
    });
    let import = IncidentImport {
        import_id: "imp-1".into(),
        source_format: SourceFormat::TumultV1,
        file_sha256: "0".repeat(64),
        imported_by: "ops".into(),
        imported_at_ns: 1,
    };
    let writer = store.writer().unwrap();
    let file = parse(&file.to_string()).unwrap();
    writer.record_incident_import(&import, &file).unwrap();
    drop(writer);
    (dir, store)
}

fn cause(symptom: &str, at_ns: i64) -> IncidentCause {
    IncidentCause {
        reference: "INC-1".into(),
        symptom: symptom.into(),
        words: vec!["too many connections".into()],
        text_sha256: Some("a".repeat(64)),
        confirmed_by: "olga".into(),
        confirmed_at_ns: at_ns,
    }
}

#[test]
fn a_confirmed_cause_is_kept_once_and_can_be_taken_back() {
    use CauseChange::{Changed, NoIncident, Unchanged};
    let (_dir, store) = lake_with_an_incident();
    let first = cause("connections-full", 10);

    let writer = store.writer().unwrap();
    let changes = [
        writer.confirm_cause(LEI, &first).unwrap(),
        writer
            .confirm_cause(LEI, &cause("connections-full", 20))
            .unwrap(),
        writer.confirm_cause(LEI, &cause("slow", 30)).unwrap(),
    ];

    assert_eq!(changes, [Changed, Unchanged, Changed]);
    let kept = store.read_only().unwrap().incident_causes(LEI, "INC-1");
    assert_eq!(kept.unwrap(), [first, cause("slow", 30)]);

    let withdraw = |symptom| writer.withdraw_cause(LEI, "INC-1", symptom).unwrap();
    assert_eq!(withdraw("connections-full"), Changed);
    assert_eq!(withdraw("connections-full"), Unchanged);
    let unknown = IncidentCause {
        reference: "INC-9".into(),
        ..cause("slow", 40)
    };
    assert_eq!(writer.confirm_cause(LEI, &unknown).unwrap(), NoIncident);
    let gone = writer.withdraw_cause(LEI, "INC-9", "slow").unwrap();
    assert_eq!(gone, NoIncident);
    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.incident_causes(LEI, "INC-1").unwrap(),
        [cause("slow", 30)]
    );
    assert!(reader.incident_causes(LEI, "INC-9").unwrap().is_empty());
    assert!(reader.incident_causes("other", "INC-1").unwrap().is_empty());
}

#[test]
fn the_words_of_a_stored_cause_that_are_no_list_fail_the_read() {
    let (_dir, store) = lake_with_an_incident();
    store
        .writer()
        .unwrap()
        .confirm_cause(LEI, &cause("slow", 1))
        .unwrap();
    duckdb::Connection::open(store.path())
        .unwrap()
        .execute_batch("UPDATE incident_causes SET words_json = 'slow'")
        .unwrap();

    assert!(store
        .read_only()
        .unwrap()
        .incident_causes(LEI, "INC-1")
        .is_err());
}

fn hour(service: &str, at: i64, mean: f64) -> OutsideHour {
    OutsideHour {
        service: service.into(),
        series: "p99_ns".into(),
        hour_ns: T0 + at * HOUR_NS,
        low: mean - 1.0,
        mean,
        high: mean + 1.0,
        points: 12,
    }
}

fn keep(store: &Store, environment: &str, hours: Vec<OutsideHour>) {
    let feed = ConnectorFeed {
        connector: "signoz".into(),
        environment: environment.into(),
        feed: "metrics".into(),
        ..ConnectorFeed::default()
    };
    let read = OutsideRead {
        seen_ns: T0,
        asked_ns: T0,
        facts: OutsideFacts::Hours(hours),
    };
    let writer = store.writer().unwrap();
    writer.keep_outside(&feed, Some(&read)).unwrap();
}

#[test]
fn the_hours_of_a_time_come_by_series_and_only_of_the_environments_asked_for() {
    let (_dir, store) = lake();
    let hours = vec![
        hour("shop", 2, 5.0),
        hour("shop", 1, 4.0),
        hour("mail", 1, 3.0),
        hour("shop", 0, 2.0),
        hour("shop", 3, 6.0),
    ];
    keep(&store, "staging", hours);
    keep(&store, "production", vec![hour("shop", 1, 9.0)]);
    let reader = store.read_only().unwrap();
    let read = |envs: &[&str]| -> Vec<(String, String, i64, f64)> {
        let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
        let found = reader.series_hours(&envs, T0 + HOUR_NS, T0 + 3 * HOUR_NS);
        let row = |h: SeriesHour| {
            assert_eq!((h.source.as_str(), h.series.as_str()), ("signoz", "p99_ns"));
            (h.environment, h.service, (h.hour_ns - T0) / HOUR_NS, h.mean)
        };
        found.unwrap().into_iter().map(row).collect()
    };
    let row = |env: &str, service: &str, at, mean| (env.to_string(), service.to_string(), at, mean);

    let staging = [
        row("staging", "mail", 1, 3.0),
        row("staging", "shop", 1, 4.0),
        row("staging", "shop", 2, 5.0),
    ];
    assert_eq!(read(&["staging"]), staging);
    let mut all = vec![row("production", "shop", 1, 9.0)];
    all.extend(staging);
    assert_eq!(read(&[]), all);
}

#[test]
fn a_run_is_told_when_it_touches_the_time_and_not_when_it_is_made_up() {
    let (_dir, store) = lake();
    let run = |id: &str, environment: &str, start_ns: i64| SpanRow {
        ts_ns: start_ns,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}"),
        span_name: "resilience.experiment".into(),
        service_name: "tumult".into(),
        duration_ns: HOUR_NS,
        experiment_id: Some(id.into()),
        experiment_name: Some("Stop the cache".into()),
        outcome_status: Some("completed".into()),
        target_system: Some("shop".into()),
        target_environment: Some(environment.into()),
        ..SpanRow::default()
    };
    let made_up = SpanRow {
        resource_attrs: vec![("tumult.synthetic".into(), "true".into())],
        ..run("made-up", "staging", T0)
    };
    let spans = [
        run("over-the-start", "staging", T0 - HOUR_NS / 2),
        run("inside", "staging", T0 + HOUR_NS),
        run("ends-at-the-start", "staging", T0 - HOUR_NS),
        run("starts-at-the-end", "staging", T0 + 3 * HOUR_NS),
        run("elsewhere", "production", T0),
        // The clock was set back during it.
        SpanRow {
            duration_ns: -HOUR_NS,
            ..run("back", "lab", T0 + 2 * HOUR_NS)
        },
        made_up,
    ];
    store.writer().unwrap().insert_spans(&spans).unwrap();
    let reader = store.read_only().unwrap();
    let ids = |envs: &[String]| -> Vec<String> {
        let found = reader.run_times(envs, T0, T0 + 3 * HOUR_NS).unwrap();
        found.into_iter().map(|run| run.run_id).collect()
    };

    assert_eq!(ids(&["staging".into()]), ["over-the-start", "inside"]);
    assert_eq!(ids(&[]), ["over-the-start", "elsewhere", "inside", "back"]);
    let back = &reader
        .run_times(&["lab".into()], T0, T0 + 3 * HOUR_NS)
        .unwrap()[0];
    assert_eq!(
        [back.started_ns, back.ended_ns],
        [T0 + 2 * HOUR_NS; 2],
        "no run ends before it starts"
    );
    let first = &reader.run_times(&[], T0, T0 + HOUR_NS).unwrap()[0];
    assert_eq!(
        first,
        &RunTime {
            run_id: "over-the-start".into(),
            title: Some("Stop the cache".into()),
            target: Some("shop".into()),
            environment: "staging".into(),
            started_ns: T0 - HOUR_NS / 2,
            ended_ns: T0 + HOUR_NS / 2,
        }
    );
}
