//! The alerts that other tools sent, in the table `alert_events`: one row
//! for one alert from its start to its end, and the run of Tumult that an
//! alert was noticed in. Each test runs on a real lake in a temp dir.

#![cfg(feature = "duckdb")]

use tumult_lake::lake::{committed_file, export, LakeConfig};
use tumult_lake::{
    AlertFilter, AlertNotice, AlertRun, AlertSource, AlertsKept, AlertsOfAName, SpanRow, Store,
    StoredAlert, ALERTS_BY_NAME_WINDOW, ALERT_AFTER_RUN, ALERT_NAMES_OF_A_SERVICE,
};

const SECOND_NS: i64 = 1_000_000_000;
/// 2026-11-18T11:06:40Z.
const T0: i64 = 1_795_000_000 * SECOND_NS;

fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

/// A notice that the alert `fingerprint` on checkout in staging fires since
/// `T0` plus `seconds`.
fn firing(fingerprint: &str, seconds: i64) -> AlertNotice {
    AlertNotice {
        source: AlertSource::Alertmanager,
        environment: "staging".into(),
        fingerprint: fingerprint.into(),
        name: "CheckoutSlow".into(),
        service: Some("checkout".into()),
        severity: Some("critical".into()),
        summary: Some("checkout answers slowly".into()),
        started_at_ns: T0 + seconds * SECOND_NS,
        resolved_at_ns: None,
        sent_json: r#"{"labels":{"service":"checkout"}}"#.into(),
    }
}

/// The notice that the alert of `notice` ended at `T0` plus `seconds`.
fn resolved(notice: &AlertNotice, seconds: i64) -> AlertNotice {
    AlertNotice {
        resolved_at_ns: Some(T0 + seconds * SECOND_NS),
        ..notice.clone()
    }
}

fn keep(store: &Store, notices: &[AlertNotice], seconds: i64) -> AlertsKept {
    let writer = store.writer().unwrap();
    writer
        .keep_alerts(notices, T0 + seconds * SECOND_NS)
        .unwrap()
}

fn listed(store: &Store, filter: &AlertFilter) -> Vec<StoredAlert> {
    store.read_only().unwrap().alerts(filter, 100).unwrap()
}

fn all(store: &Store) -> Vec<StoredAlert> {
    listed(store, &AlertFilter::default())
}

fn fingerprints(alerts: &[StoredAlert]) -> Vec<&str> {
    alerts.iter().map(|a| a.fingerprint.as_str()).collect()
}

#[test]
fn an_alert_is_one_row_from_its_start_to_its_end_and_firing_again_is_a_second_row() {
    let (_dir, store) = lake();
    let first = firing("f1", 0);

    let kept = keep(&store, std::slice::from_ref(&first), 10);
    assert_eq!(kept, AlertsKept { new: 1, known: 0 });
    let kept = keep(&store, std::slice::from_ref(&first), 70);
    assert_eq!(kept, AlertsKept { new: 0, known: 1 });
    keep(&store, &[resolved(&first, 100)], 130);

    let rows = all(&store);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.source, AlertSource::Alertmanager);
    assert_eq!(row.environment, "staging");
    assert_eq!(row.name, "CheckoutSlow");
    assert_eq!(row.service.as_deref(), Some("checkout"));
    assert_eq!(row.severity.as_deref(), Some("critical"));
    assert_eq!(row.summary.as_deref(), Some("checkout answers slowly"));
    assert_eq!(row.started_at_ns, T0);
    assert_eq!(row.first_seen_ns, T0 + 10 * SECOND_NS);
    assert_eq!(row.last_seen_ns, T0 + 130 * SECOND_NS);
    assert_eq!(row.resolved_at_ns, Some(T0 + 100 * SECOND_NS));
    assert_eq!(row.notices, 3);
    assert_eq!(row.sent_json, first.sent_json);
    assert_eq!(row.run, None);

    keep(&store, &[firing("f1", 600)], 610);
    let rows = all(&store);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].started_at_ns, T0 + 600 * SECOND_NS, "newest first");
    assert_eq!(rows[0].resolved_at_ns, None);
    assert_eq!(rows[1].resolved_at_ns, Some(T0 + 100 * SECOND_NS));
    assert_ne!(rows[0].id, rows[1].id);
}

#[test]
fn one_alert_of_two_environments_or_two_sources_is_two_rows() {
    let (_dir, store) = lake();
    let staging = firing("f1", 0);
    let prod = AlertNotice {
        environment: "prod".into(),
        ..staging.clone()
    };
    let grafana = AlertNotice {
        source: AlertSource::Grafana,
        ..staging.clone()
    };

    let kept = keep(&store, &[staging.clone(), prod, grafana], 1);
    assert_eq!(kept, AlertsKept { new: 3, known: 0 });
    keep(&store, &[resolved(&staging, 5)], 6);

    let open = AlertFilter {
        open: Some(true),
        ..AlertFilter::default()
    };
    let still: Vec<_> = listed(&store, &open)
        .into_iter()
        .map(|a| (a.environment, a.source))
        .collect();
    assert_eq!(still.len(), 2, "{still:?}");
    assert!(still.contains(&("prod".into(), AlertSource::Alertmanager)));
    assert!(still.contains(&("staging".into(), AlertSource::Grafana)));
}

/// Alertmanager can lose an alert for a while, say that it is resolved and
/// send it again with the start it had. The last notice says what is true.
#[test]
fn the_last_notice_says_whether_an_alert_is_open() {
    let (_dir, store) = lake();
    let alert = firing("f1", 0);
    keep(&store, &[resolved(&alert, 50)], 60);
    assert_eq!(all(&store)[0].resolved_at_ns, Some(T0 + 50 * SECOND_NS));

    let worse = AlertNotice {
        summary: Some("checkout does not answer".into()),
        sent_json: "{}".into(),
        ..alert
    };
    keep(&store, &[worse], 90);

    let row = &all(&store)[0];
    assert_eq!((row.resolved_at_ns, row.notices), (None, 2));
    assert_eq!(row.summary.as_deref(), Some("checkout does not answer"));
    assert_eq!(row.sent_json, "{}");
}

#[test]
fn a_clock_that_goes_back_does_not_move_the_last_notice_back() {
    let (_dir, store) = lake();
    let alert = firing("f1", 0);
    keep(&store, std::slice::from_ref(&alert), 100);
    keep(&store, &[alert], 40);
    let row = &all(&store)[0];
    assert_eq!(row.first_seen_ns, T0 + 100 * SECOND_NS);
    assert_eq!(row.last_seen_ns, T0 + 100 * SECOND_NS);
}

#[test]
fn a_list_keeps_what_it_is_asked_for() {
    let (_dir, store) = lake();
    let ledger = AlertNotice {
        service: Some("ledger".into()),
        environment: "prod".into(),
        ..firing("b", 20)
    };
    let grafana = AlertNotice {
        source: AlertSource::Grafana,
        service: None,
        ..firing("c", 30)
    };
    let done = resolved(&firing("a", 10), 15);
    keep(&store, &[done, ledger, grafana], 40);
    let by = |filter: AlertFilter| {
        let rows = listed(&store, &filter);
        fingerprints(&rows).join("")
    };
    let none = AlertFilter::default;

    assert_eq!(by(none()), "cba");
    let open = |open| AlertFilter {
        open: Some(open),
        ..none()
    };
    assert_eq!(by(open(true)), "cb");
    assert_eq!(by(open(false)), "a");
    let envs = AlertFilter {
        envs: vec!["prod".into()],
        ..none()
    };
    assert_eq!(by(envs), "b");
    let service = AlertFilter {
        service: Some("checkout".into()),
        ..none()
    };
    assert_eq!(by(service), "a");
    let source = AlertFilter {
        source: Some(AlertSource::Grafana),
        ..none()
    };
    assert_eq!(by(source), "c");
    let from = |seconds| AlertFilter {
        from_ns: Some(T0 + seconds * SECOND_NS),
        ..none()
    };
    assert_eq!(by(from(10)), "cba", "the first time counts");
    // An alert that is open is listed whenever it started.
    assert_eq!(by(from(31)), "cb");
    let limited = store.read_only().unwrap().alerts(&none(), 1).unwrap();
    assert_eq!(fingerprints(&limited), ["c"]);
}

#[test]
fn the_lake_says_when_the_last_notice_came_in_the_environments_asked_for() {
    let (_dir, store) = lake();
    let last = |envs: &[&str]| {
        let envs: Vec<String> = envs.iter().map(|e| (*e).to_string()).collect();
        store.read_only().unwrap().last_alert_notice(&envs).unwrap()
    };
    assert_eq!(last(&[]), None);
    keep(&store, &[firing("f1", 0)], 10);
    let prod = AlertNotice {
        environment: "prod".into(),
        ..firing("f1", 0)
    };
    keep(&store, &[prod], 20);
    assert_eq!(last(&[]), Some(T0 + 20 * SECOND_NS));
    assert_eq!(last(&["staging"]), Some(T0 + 10 * SECOND_NS));
    assert_eq!(last(&["dev"]), None);
}

/// The root span of the run `id` on `service` in staging, from `T0` plus
/// `start` for `length` seconds, and its first action `inject` seconds
/// after its start.
fn run(id: &str, start: i64, length: i64, inject: Option<i64>) -> Vec<SpanRow> {
    let root = SpanRow {
        ts_ns: T0 + start * SECOND_NS,
        trace_id: format!("trace-{id}"),
        span_id: format!("{id}-root"),
        span_name: "resilience.experiment".into(),
        duration_ns: length * SECOND_NS,
        experiment_id: Some(id.into()),
        experiment_name: Some(format!("test {id}")),
        target_system: Some("checkout".into()),
        target_environment: Some("staging".into()),
        events: "[]".into(),
        ..SpanRow::default()
    };
    let action = inject.map(|after| SpanRow {
        ts_ns: T0 + (start + after) * SECOND_NS,
        span_id: format!("{id}-action"),
        parent_span_id: Some(format!("{id}-root")),
        span_name: "resilience.action".into(),
        duration_ns: SECOND_NS,
        experiment_id: None,
        ..root.clone()
    });
    std::iter::once(root).chain(action).collect()
}

/// The run each alert was noticed in and the seconds from its fault to the
/// alert, by the fingerprint of the alert.
fn runs_of(store: &Store) -> Vec<(String, Option<(String, i64)>)> {
    let mut found: Vec<_> = all(store)
        .into_iter()
        .map(|a| {
            let run = a.run.map(|r| (r.id, r.detected_after_ns / SECOND_NS));
            (a.fingerprint, run)
        })
        .collect();
    found.sort();
    found
}

#[test]
fn an_alert_on_the_service_of_a_run_after_its_fault_is_noticed_in_that_run() {
    let (_dir, store) = lake();
    let spans = run("exp-1", 0, 100, Some(30));
    store.writer().unwrap().insert_spans(&spans).unwrap();
    // Five minutes after the run ended is the last moment that counts.
    let after = 300;
    assert_eq!(ALERT_AFTER_RUN.as_secs(), 300);
    let other_service = AlertNotice {
        service: Some("ledger".into()),
        ..firing("service", 60)
    };
    let other_env = AlertNotice {
        environment: "prod".into(),
        ..firing("env", 60)
    };
    let no_service = AlertNotice {
        service: None,
        ..firing("none", 60)
    };
    let sent = [
        firing("before", 29),
        firing("at-fault", 30),
        other_service,
        other_env,
        no_service,
        firing("inside", 72),
        firing("last", 100 + after),
        firing("late", 101 + after),
    ];
    keep(&store, &sent, 1000);

    let noticed = |seconds: i64| Some(("exp-1".to_string(), seconds));
    assert_eq!(
        runs_of(&store),
        [
            ("at-fault".to_string(), noticed(0)),
            ("before".to_string(), None),
            ("env".to_string(), None),
            ("inside".to_string(), noticed(42)),
            ("last".to_string(), noticed(70 + after)),
            ("late".to_string(), None),
            ("none".to_string(), None),
            ("service".to_string(), None),
        ]
    );
    let of_run = AlertFilter {
        run: Some("exp-1".into()),
        ..AlertFilter::default()
    };
    let of_run = listed(&store, &of_run);
    assert_eq!(fingerprints(&of_run), ["last", "inside", "at-fault"]);
    let run = AlertRun {
        id: "exp-1".into(),
        name: Some("test exp-1".into()),
        detected_after_ns: 42 * SECOND_NS,
    };
    assert_eq!(of_run[1].run, Some(run));
}

#[test]
fn an_alert_in_two_runs_is_noticed_in_the_one_whose_fault_came_last() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    writer
        .insert_spans(&run("exp-1", 0, 100, Some(10)))
        .unwrap();
    // No action: the run counts from its start.
    writer.insert_spans(&run("exp-2", 50, 100, None)).unwrap();
    drop(writer);
    keep(&store, &[firing("f1", 60), firing("f2", 40)], 70);

    assert_eq!(
        runs_of(&store),
        [
            ("f1".to_string(), Some(("exp-2".to_string(), 10))),
            ("f2".to_string(), Some(("exp-1".to_string(), 30))),
        ]
    );
}

/// The journal of a run says when each step began, also for a run that sent
/// no trace of its steps.
#[test]
fn a_run_with_a_journal_counts_from_the_first_action_of_its_method() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    writer.insert_spans(&run("exp-1", 0, 100, None)).unwrap();
    let step = |phase: &str, kind: &str, seconds: i64| {
        let sql = format!(
            "INSERT INTO activity_results (experiment_id, name, activity_type, status, \
             started_at_ns, duration_ms, phase) \
             VALUES ('exp-1', 'step', '{kind}', 'succeeded', {}, 1, '{phase}')",
            T0 + seconds * SECOND_NS
        );
        writer.execute(&sql, []).unwrap();
    };
    step("hypothesis_before", "probe", 1);
    step("method", "probe", 5);
    step("method", "action", 20);
    step("method", "action", 40);
    step("rollback", "action", 10);
    drop(writer);
    keep(&store, &[firing("f1", 50), firing("f2", 15)], 70);

    assert_eq!(
        runs_of(&store),
        [
            ("f1".to_string(), Some(("exp-1".to_string(), 30))),
            ("f2".to_string(), None)
        ]
    );
}

#[test]
fn the_portable_archive_keeps_the_alerts() {
    let (dir, store) = lake();
    let alert = firing("f1", 0);
    keep(&store, &[resolved(&alert, 9), firing("f2", 3)], 10);
    let cfg = LakeConfig::new(dir.path().join("archive"), 0);
    export(&store.read_only().unwrap(), &cfg).unwrap();

    let (_other_dir, other) = lake();
    let file = committed_file(&cfg, "alert_events").unwrap();
    let import = format!(
        "INSERT INTO alert_events BY NAME SELECT * FROM read_parquet('{}')",
        file.display()
    );
    other.writer().unwrap().execute(&import, []).unwrap();
    assert_eq!(all(&other).len(), 2);
    assert_eq!(all(&other), all(&store));
}

/// The text of an alert comes from outside, and a query that a caller wrote
/// does not know the environments of the caller.
#[test]
fn sql_that_a_caller_wrote_does_not_read_the_alerts() {
    let (_dir, store) = lake();
    let conn = duckdb::Connection::open(store.path()).unwrap();
    let sql = "SELECT summary FROM alert_events";
    let refused = tumult_lake::caller_sql::refuse_private_reads(&conn, sql, &[]);
    let said = refused.unwrap_err().to_string();
    assert!(said.contains("alert_events"), "{said}");
    assert!(said.contains("not evidence"), "{said}");
}

fn by_name(store: &Store, envs: &[&str]) -> Vec<AlertsOfAName> {
    let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
    store
        .read_only()
        .unwrap()
        .alerts_by_name(&envs, None)
        .unwrap()
}

#[test]
fn the_alerts_of_one_name_on_one_service_are_one_row_with_their_count() {
    let (_dir, store) = lake();
    let first = firing("a", 0);
    keep(&store, &[resolved(&first, 60)], 10);
    // The same alert again, on another pod, and one with the label.
    keep(&store, &[firing("a", 100), firing("b", 200)], 210);
    let said = AlertNotice {
        sent_json: r#"{"labels":{"tumult_symptom":"down"}}"#.into(),
        ..firing("c", 50)
    };
    let no_service = AlertNotice {
        service: None,
        ..firing("d", 300)
    };
    let elsewhere = AlertNotice {
        environment: "prod".into(),
        ..firing("e", 400)
    };
    keep(&store, &[said, no_service, elsewhere], 500);

    let rows = by_name(&store, &["staging"]);

    let slow = AlertsOfAName {
        environment: "staging".into(),
        service: "checkout".into(),
        name: "CheckoutSlow".into(),
        symptom: None,
        alerts: 3,
        open: 2,
        first_started_at_ns: T0,
        last_started_at_ns: T0 + 200 * SECOND_NS,
        newest_seen_ns: T0 + 210 * SECOND_NS,
    };
    let down = AlertsOfAName {
        symptom: Some("down".into()),
        alerts: 1,
        open: 1,
        first_started_at_ns: T0 + 50 * SECOND_NS,
        last_started_at_ns: T0 + 50 * SECOND_NS,
        newest_seen_ns: T0 + 500 * SECOND_NS,
        ..slow.clone()
    };
    assert_eq!(rows, [slow, down]);
    let of_every_one = by_name(&store, &[]);
    assert_eq!(of_every_one.len(), 3);
    assert_eq!(of_every_one[0].environment, "prod", "it started last");
}

#[test]
fn an_alert_noticed_in_a_run_and_an_old_one_are_not_counted_by_name() {
    let (_dir, store) = lake();
    let window = i64::try_from(ALERTS_BY_NAME_WINDOW.as_secs()).unwrap();
    assert_eq!(window, 2_592_000, "30 days");
    let writer = store.writer().unwrap();
    writer.insert_spans(&run("run-1", 0, 60, Some(10))).unwrap();
    drop(writer);
    keep(&store, &[firing("during", 20)], 20);
    assert_eq!(by_name(&store, &[]), []);

    keep(&store, &[firing("before", 5)], 25);
    assert_eq!(by_name(&store, &[])[0].alerts, 1);

    // The newest one says which are old: no clock is read.
    keep(&store, &[firing("much-later", 5 + window - 1)], 30);
    assert_eq!(by_name(&store, &[])[0].alerts, 2);
    keep(&store, &[firing("later-still", 5 + window)], 40);
    assert_eq!(by_name(&store, &[])[0].alerts, 2, "the first one is old");
}

#[test]
fn a_flood_of_names_on_one_service_leaves_the_names_of_the_others() {
    let (_dir, store) = lake();
    let most = usize::try_from(ALERT_NAMES_OF_A_SERVICE).unwrap();
    let named = |n: usize| AlertNotice {
        name: format!("Made up {n}"),
        ..firing(&format!("f{n}"), 1_000 + i64::try_from(n).unwrap())
    };
    let flood: Vec<AlertNotice> = (0..most + 5).map(named).collect();
    let other = AlertNotice {
        service: Some("ledger".into()),
        ..firing("x", 0)
    };
    keep(&store, &flood, 2_000);
    keep(&store, &[other], 2_000);

    let rows = by_name(&store, &[]);

    assert_eq!(rows.len(), most + 1);
    assert_eq!(rows[0].name, format!("Made up {}", most + 4), "the newest");
    assert_eq!(rows[most].service, "ledger");
}

/// A command that only reads can open a lake of an older release, which has
/// no table for alerts.
#[test]
fn a_lake_of_a_release_without_alerts_has_none_by_name() {
    let (_dir, store) = lake();
    keep(&store, &[firing("a", 0)], 0);
    let set = |sql: &str| store.writer().unwrap().execute(sql, []).unwrap();
    set("UPDATE schema_meta SET value = 40 WHERE key = 'version'");
    assert_eq!(by_name(&store, &[]).len(), 1, "the first one with alerts");

    set("UPDATE schema_meta SET value = 39 WHERE key = 'version'");
    set("DROP TABLE alert_events");
    assert_eq!(by_name(&store, &[]), []);
}
