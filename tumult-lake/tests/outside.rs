//! What the connectors read from other tools, on a real lake in a temp dir:
//! the services, the calls, the alerts and the hourly series of a source,
//! how far a connector is, and the runs it told its tool of.

#![cfg(feature = "duckdb")]

use duckdb::Connection;
use tumult_lake::{
    AlertFilter, AlertNotice, AlertSource, AlertState, AlertsOfAName, ConnectorFeed, OutsideCall,
    OutsideFacts, OutsideHour, OutsideRead, OutsideService, ServerKind, SpanRow, Store,
    StoredAlert, Writer, OUTSIDE_CALLS, OUTSIDE_HOURS_A_DAY, OUTSIDE_SERVICES,
};

const SECOND_NS: i64 = 1_000_000_000;
const MINUTE_NS: i64 = 60 * SECOND_NS;
const HOUR_NS: i64 = 60 * MINUTE_NS;
const DAY_NS: i64 = 24 * HOUR_NS;
/// 2026-11-18T00:00:00Z, the start of a day.
const T0: i64 = 1_794_960_000 * SECOND_NS;

struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
}

fn lake() -> Lake {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    Lake { _dir: dir, store }
}

impl Lake {
    fn writer(&self) -> Writer {
        self.store.writer().unwrap()
    }

    /// Each row of `table` as JSON text, sorted.
    fn rows(&self, table: &str) -> Vec<String> {
        let sql = format!("SELECT * FROM {table} ORDER BY ALL");
        let rows = self.store.read_only().unwrap().query_json_rows(&sql);
        rows.unwrap().iter().map(ToString::to_string).collect()
    }

    fn alerts(&self) -> Vec<StoredAlert> {
        let reader = self.store.read_only().unwrap();
        reader.alerts(&AlertFilter::default(), 100).unwrap()
    }
}

/// The state of `feed` of the connector `connector` after a try at `at_ns`.
fn feed_of(connector: &str, feed: &str, at_ns: i64) -> ConnectorFeed {
    ConnectorFeed {
        connector: connector.into(),
        environment: "staging".into(),
        feed: feed.into(),
        read_to_ns: Some(at_ns),
        last_try_ns: at_ns,
        last_good_ns: Some(at_ns),
        next_try_ns: at_ns + 5 * MINUTE_NS,
        ..ConnectorFeed::default()
    }
}

fn keep(writer: &Writer, connector: &str, at_ns: i64, facts: OutsideFacts) {
    let read = OutsideRead {
        seen_ns: at_ns,
        asked_ns: at_ns,
        facts,
    };
    let feed = feed_of(connector, "test", at_ns);
    writer.keep_outside(&feed, Some(&read)).unwrap();
}

fn service(name: &str, calls_per_s: f64) -> OutsideService {
    OutsideService {
        service: name.into(),
        calls_per_s: Some(calls_per_s),
        error_share: Some(0.25),
        p99_ns: Some(2_000_000.0),
        ..OutsideService::default()
    }
}

fn call(client: &str, server: &str) -> OutsideCall {
    OutsideCall {
        client: client.into(),
        server: server.into(),
        server_kind: Some(ServerKind::Peer),
        calls_per_s: Some(3.0),
        ..OutsideCall::default()
    }
}

#[test]
fn a_service_keeps_when_it_was_first_and_last_seen_and_the_numbers_of_the_last_window() {
    let lake = lake();
    let writer = lake.writer();
    let first = vec![service("shop", 1.0), service("mail", 2.0)];
    keep(&writer, "signoz", T0, OutsideFacts::Services(first));

    let later = T0 + 5 * MINUTE_NS;
    let second = vec![service("shop", 9.0)];
    keep(&writer, "signoz", later, OutsideFacts::Services(second));

    let found: Vec<serde_json::Value> = lake
        .rows("outside_services")
        .iter()
        .map(|row| serde_json::from_str(row).unwrap())
        .collect();
    assert_eq!(
        found,
        [
            serde_json::json!({
                "source": "signoz", "environment": "staging", "service": "mail",
                "remote_id": null, "calls_per_s": 2.0, "error_share": 0.25, "p99_ns": 2e6,
                "first_seen_ns": T0, "last_seen_ns": T0, "confirmed_ns": T0,
            }),
            serde_json::json!({
                "source": "signoz", "environment": "staging", "service": "shop",
                "remote_id": null, "calls_per_s": 9.0, "error_share": 0.25, "p99_ns": 2e6,
                "first_seen_ns": T0, "last_seen_ns": later, "confirmed_ns": later,
            }),
        ]
    );
}

#[test]
fn the_same_read_twice_leaves_the_lake_as_it_was() {
    let lake = lake();
    let writer = lake.writer();
    let hour = OutsideHour {
        service: "shop".into(),
        series: "p99_ns".into(),
        hour_ns: T0,
        low: 1.0,
        mean: 2.0,
        high: 3.0,
        points: 12,
    };
    let store_all = || {
        let at = T0 + HOUR_NS;
        let services = vec![service("shop", 1.0)];
        keep(&writer, "signoz", at, OutsideFacts::Services(services));
        let calls = vec![call("shop", "db")];
        keep(&writer, "signoz", at, OutsideFacts::Calls(calls));
        let hours = vec![hour.clone()];
        keep(&writer, "signoz", at, OutsideFacts::Hours(hours));
        keep(&writer, "signoz", at, open(&[alert("f1", T0)]));
    };
    let tables = [
        "outside_services",
        "outside_calls",
        "outside_series_hourly",
        "alert_events",
        "connector_feeds",
    ];
    let all = || tables.map(|table| lake.rows(table));

    store_all();
    let once = all();
    assert!(once.iter().all(|rows| rows.len() == 1), "{once:?}");
    store_all();

    assert_eq!(all(), once);
}

#[test]
fn a_read_of_an_older_window_does_not_take_the_place_of_a_newer_one() {
    let lake = lake();
    let writer = lake.writer();
    let newer = OutsideFacts::Services(vec![service("shop", 9.0)]);
    keep(&writer, "signoz", T0 + HOUR_NS, newer);
    let calls = OutsideFacts::Calls(vec![call("shop", "db")]);
    keep(&writer, "signoz", T0 + HOUR_NS, calls);
    let before = (lake.rows("outside_services"), lake.rows("outside_calls"));

    let older = OutsideFacts::Services(vec![service("shop", 1.0)]);
    keep(&writer, "signoz", T0, older);
    let calls = OutsideFacts::Calls(vec![call("shop", "db")]);
    keep(&writer, "signoz", T0, calls);

    let after = (lake.rows("outside_services"), lake.rows("outside_calls"));
    assert_eq!(after, before);
}

#[test]
fn two_sources_keep_a_row_each_for_one_service_and_one_call() {
    let lake = lake();
    let writer = lake.writer();
    for (source, rate) in [("signoz", 1.0), ("grafana", 5.0)] {
        let services = OutsideFacts::Services(vec![service("shop", rate)]);
        keep(&writer, source, T0, services);
        let calls = OutsideFacts::Calls(vec![call("shop", "db")]);
        keep(&writer, source, T0, calls);
    }

    let services = lake.rows("outside_services").join("\n");
    assert_eq!(lake.rows("outside_services").len(), 2, "{services}");
    assert!(services.contains(r#""calls_per_s":1.0"#), "{services}");
    assert!(services.contains(r#""calls_per_s":5.0"#), "{services}");
    let calls = lake.rows("outside_calls");
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].contains(r#""server_kind":"peer""#), "{calls:?}");
}

#[test]
fn a_source_keeps_at_most_its_number_of_services_and_calls_and_the_ones_seen_last_stay() {
    let lake = lake();
    let writer = lake.writer();
    let names = |from: usize, to: usize| (from..to).map(|n| format!("svc-{n:05}"));
    let services = names(0, OUTSIDE_SERVICES).map(|name| service(&name, 1.0));
    let services = OutsideFacts::Services(services.collect());
    keep(&writer, "signoz", T0, services);
    let calls = names(0, OUTSIDE_CALLS).map(|name| call(&name, "db"));
    keep(&writer, "signoz", T0, OutsideFacts::Calls(calls.collect()));
    keep(
        &writer,
        "other",
        T0,
        OutsideFacts::Services(vec![service("shop", 1.0)]),
    );

    let later = T0 + MINUTE_NS;
    let fresh = OutsideFacts::Services(vec![service("fresh", 1.0)]);
    keep(&writer, "signoz", later, fresh);
    let fresh = OutsideFacts::Calls(vec![call("fresh", "db")]);
    keep(&writer, "signoz", later, fresh);

    let services = lake.rows("outside_services");
    assert_eq!(services.len(), OUTSIDE_SERVICES + 1);
    assert!(services.iter().any(|row| row.contains("fresh")));
    assert!(services.iter().any(|row| row.contains("shop")));
    let calls = lake.rows("outside_calls");
    assert_eq!(calls.len(), OUTSIDE_CALLS);
    assert!(calls.iter().any(|row| row.contains("fresh")));
}

#[test]
fn a_service_and_a_call_go_90_days_after_they_were_seen_last() {
    let lake = lake();
    let writer = lake.writer();
    for (at, name) in [(T0, "old"), (T0 + SECOND_NS, "just-in")] {
        keep(
            &writer,
            "signoz",
            at,
            OutsideFacts::Services(vec![service(name, 1.0)]),
        );
        keep(
            &writer,
            "signoz",
            at,
            OutsideFacts::Calls(vec![call(name, "db")]),
        );
    }

    let at = T0 + SECOND_NS + 90 * DAY_NS;
    keep(&writer, "signoz", at, OutsideFacts::Services(Vec::new()));
    keep(&writer, "signoz", at, OutsideFacts::Calls(Vec::new()));

    for table in ["outside_services", "outside_calls"] {
        let left = lake.rows(table);
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(left[0].contains("just-in"), "{left:?}");
    }
}

fn hours(services: usize, hour_ns: i64) -> Vec<OutsideHour> {
    (0..services)
        .map(|n| OutsideHour {
            service: format!("svc-{n:04}"),
            series: "p99_ns".into(),
            hour_ns,
            low: 1.0,
            mean: 2.0,
            high: 3.0,
            points: 12,
        })
        .collect()
}

#[test]
fn a_source_adds_at_most_its_number_of_hourly_rows_for_one_day() {
    let lake = lake();
    let writer = lake.writer();
    let most = OUTSIDE_HOURS_A_DAY;
    let count = || lake.rows("outside_series_hourly").len();

    let at = T0 + 2 * DAY_NS;
    keep(
        &writer,
        "signoz",
        at,
        OutsideFacts::Hours(hours(most - 1, T0)),
    );
    assert_eq!(count(), most - 1);
    // Two more hours of the same day: one fits.
    let next = OutsideFacts::Hours(hours(2, T0 + HOUR_NS));
    keep(&writer, "signoz", at, next);
    assert_eq!(count(), most);
    // The day after, and another source, have a number of their own.
    let tomorrow = OutsideFacts::Hours(hours(most + 1, T0 + DAY_NS));
    keep(&writer, "signoz", at, tomorrow);
    assert_eq!(count(), 2 * most);
    keep(&writer, "other", at, OutsideFacts::Hours(hours(1, T0)));
    assert_eq!(count(), 2 * most + 1);
}

#[test]
fn hours_that_replace_those_of_a_source_leave_every_other_source_alone() {
    let lake = lake();
    let writer = lake.writer();
    keep(&writer, "signoz", T0, OutsideFacts::Hours(hours(2, T0)));
    for (count, hour_ns) in [(3, T0), (1, T0 + HOUR_NS), (1, T0 + HOUR_NS)] {
        let new = hours(count, hour_ns);
        writer.replace_hours("demo", "staging", &new, T0).unwrap();
        let rows = lake.rows("outside_series_hourly");
        let of = |source: &str| {
            let name = format!("\"source\":\"{source}\"");
            rows.iter().filter(|row| row.contains(&name)).count()
        };
        assert_eq!((of("demo"), of("signoz")), (count, 2), "{rows:?}");
    }
}

#[test]
fn an_hour_of_a_series_goes_after_400_days() {
    let lake = lake();
    let writer = lake.writer();
    keep(&writer, "signoz", T0, OutsideFacts::Hours(hours(1, T0)));
    let next = OutsideFacts::Hours(hours(1, T0 + HOUR_NS));
    keep(&writer, "signoz", T0 + HOUR_NS, next);

    let at = T0 + HOUR_NS + 400 * DAY_NS;
    keep(&writer, "signoz", at, OutsideFacts::Hours(Vec::new()));

    let left = lake.rows("outside_series_hourly");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].contains(&format!("\"hour_ns\":{}", T0 + HOUR_NS)));
}

/// The alert `fingerprint` as a connector finds it: open since `start_ns`,
/// said to the millisecond.
fn alert(fingerprint: &str, start_ns: i64) -> AlertNotice {
    AlertNotice {
        source: AlertSource::Signoz,
        environment: "staging".into(),
        fingerprint: fingerprint.into(),
        name: "CheckoutSlow".into(),
        service: Some("checkout".into()),
        severity: Some("critical".into()),
        summary: Some("checkout answers slowly".into()),
        started_at_ns: start_ns,
        resolved_at_ns: None,
        sent_json: "{}".into(),
    }
}

/// The message that the same alert started 345 microseconds later, as the
/// webhook says it.
fn message(fingerprint: &str, start_ns: i64) -> AlertNotice {
    AlertNotice {
        source: AlertSource::Alertmanager,
        started_at_ns: start_ns + 345_678,
        ..alert(fingerprint, start_ns)
    }
}

fn open(alerts: &[AlertNotice]) -> OutsideFacts {
    every_open_since(i64::MIN, alerts)
}

/// `alerts`, which are all the open ones that started at `since_ns` or later.
fn every_open_since(since_ns: i64, alerts: &[AlertNotice]) -> OutsideFacts {
    OutsideFacts::Alerts {
        open: alerts.to_vec(),
        ended: Vec::new(),
        every_since_ns: Some(since_ns),
    }
}

#[test]
fn an_alert_that_a_connector_and_a_message_tell_of_is_one_alert_whoever_comes_first() {
    for message_first in [true, false] {
        let lake = lake();
        let writer = lake.writer();
        let (sent, found) = (message("f1", T0), open(&[alert("f1", T0)]));
        if message_first {
            writer.keep_alerts(&[sent], T0 + MINUTE_NS).unwrap();
            keep(&writer, "signoz", T0 + 2 * MINUTE_NS, found);
        } else {
            keep(&writer, "signoz", T0 + MINUTE_NS, found);
            writer.keep_alerts(&[sent], T0 + 2 * MINUTE_NS).unwrap();
        }

        let alerts = lake.alerts();
        assert_eq!(alerts.len(), 1, "{message_first}: {alerts:?}");
        assert_eq!(alerts[0].source, AlertSource::Signoz);
        assert_eq!(alerts[0].connector.as_deref(), Some("signoz"));
        assert_eq!(alerts[0].notices, 1, "{message_first}");
        assert_eq!(alerts[0].first_seen_ns, T0 + MINUTE_NS);
    }
}

#[test]
fn an_alert_with_another_start_or_other_labels_or_of_another_environment_is_another_alert() {
    let lake = lake();
    let writer = lake.writer();
    let first = message("f1", T0);
    let production = AlertNotice {
        environment: "production".into(),
        ..first.clone()
    };
    let sent = [first, production];
    writer.keep_alerts(&sent, T0 + MINUTE_NS).unwrap();

    let found = [alert("f1", T0 + 1_000_000), alert("f2", T0)];
    keep(&writer, "signoz", T0 + 2 * MINUTE_NS, open(&found));

    assert_eq!(lake.alerts().len(), 4);
    writer
        .keep_alerts(&[message("f1", T0 + 2_000_000)], T0 + 3 * MINUTE_NS)
        .unwrap();
    assert_eq!(lake.alerts().len(), 5);
}

/// Each alert of `lake` with its state, by who reads alerts now.
fn states(lake: &Lake, readers: Option<&[(&str, &str)]>) -> Vec<(String, AlertState)> {
    let owned = |(name, env): &(&str, &str)| (name.to_string(), env.to_string());
    let filter = AlertFilter {
        readers: readers.map(|all| all.iter().map(owned).collect()),
        ..AlertFilter::default()
    };
    let all = lake.store.read_only().unwrap().alerts(&filter, 100);
    let mut all: Vec<_> = all
        .unwrap()
        .into_iter()
        .map(|alert| (alert.fingerprint, alert.state))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Nothing is written for it, so the same lake says something else when the
/// connector is back.
#[test]
fn an_alert_that_only_a_connector_told_of_is_unknown_while_that_connector_is_gone() {
    use AlertState::{Open, Past, Unknown};
    let lake = lake();
    let writer = lake.writer();
    let both = [alert("both", T0), alert("ended", T0), alert("read", T0)];
    keep(&writer, "signoz", T0 + MINUTE_NS, open(&both));
    let sent = [message("both", T0), message("sent", T0)];
    writer.keep_alerts(&sent, T0 + 2 * MINUTE_NS).unwrap();
    let still = [alert("both", T0), alert("read", T0)];
    keep(&writer, "signoz", T0 + 3 * MINUTE_NS, open(&still));
    let named = |of_read| {
        [
            ("both", Open),
            ("ended", Past),
            ("read", of_read),
            ("sent", Open),
        ]
        .map(|(name, state)| (name.to_string(), state))
    };

    for (readers, of_read) in [
        (None, Open),
        (Some(&[("signoz", "staging")][..]), Open),
        (
            Some(&[("other", "staging"), ("signoz", "staging")][..]),
            Open,
        ),
        (Some(&[][..]), Unknown),
        (Some(&[("other", "staging")][..]), Unknown),
        (Some(&[("signoz", "production")][..]), Unknown),
    ] {
        assert_eq!(states(&lake, readers), named(of_read), "{readers:?}");
    }

    // The connector is back, and its tool lists the alert no more.
    keep(&writer, "signoz", T0 + 9 * MINUTE_NS, open(&[]));
    assert_eq!(states(&lake, Some(&[]))[2], ("read".to_string(), Past));
}

#[test]
fn an_alert_that_nobody_reads_any_more_does_not_count_by_its_name() {
    let lake = lake();
    let writer = lake.writer();
    // The one that is not read started much later than the one that was sent.
    let unread = alert("read", T0 + 40 * DAY_NS);
    keep(&writer, "signoz", T0 + 40 * DAY_NS, open(&[unread]));
    writer.keep_alerts(&[message("sent", T0)], T0).unwrap();
    let starts = |readers: Option<&[(String, String)]>| -> Vec<(i64, i64)> {
        let reader = lake.store.read_only().unwrap();
        let rows = reader.alerts_by_name(&[], readers).unwrap();
        let of = |row: &AlertsOfAName| (row.open, row.last_started_at_ns);
        rows.iter().map(of).collect()
    };

    assert_eq!(starts(None), [(1, T0 + 40 * DAY_NS)]);
    assert_eq!(starts(Some(&[])), [(1, T0 + 345_678)]);
}

#[test]
fn an_alert_that_the_tool_no_longer_lists_has_ended_and_only_when_the_list_was_complete() {
    let lake = lake();
    let writer = lake.writer();
    let ends = |lake: &Lake| -> Vec<Option<i64>> {
        lake.alerts().iter().map(|a| a.resolved_at_ns).collect()
    };
    keep(&writer, "signoz", T0 + MINUTE_NS, open(&[alert("f1", T0)]));
    // Another connector, and a part of a list, end nothing.
    keep(&writer, "other", T0 + 2 * MINUTE_NS, open(&[]));
    let part = OutsideFacts::Alerts {
        open: Vec::new(),
        ended: Vec::new(),
        every_since_ns: None,
    };
    keep(&writer, "signoz", T0 + 3 * MINUTE_NS, part);
    assert_eq!(ends(&lake), [None]);

    let at = T0 + 4 * MINUTE_NS;
    keep(&writer, "signoz", at, open(&[]));
    assert_eq!(ends(&lake), [Some(at)]);
    // The end stays when the list is read again.
    keep(&writer, "signoz", at + MINUTE_NS, open(&[]));
    assert_eq!(ends(&lake), [Some(at)]);

    // The tool lists it again with the start it had: it never ended.
    let again = at + 2 * MINUTE_NS;
    keep(&writer, "signoz", again, open(&[alert("f1", T0)]));
    assert_eq!(ends(&lake), [None]);
}

#[test]
fn an_alert_that_started_before_the_list_begins_has_not_ended_when_it_is_missing() {
    let lake = lake();
    let writer = lake.writer();
    let both = [alert("old", T0 - 1), alert("new", T0)];
    keep(&writer, "signoz", T0 + MINUTE_NS, open(&both));

    let at = T0 + 2 * MINUTE_NS;
    keep(&writer, "signoz", at, every_open_since(T0, &[]));

    let ends: Vec<_> = lake
        .alerts()
        .into_iter()
        .map(|a| (a.fingerprint, a.resolved_at_ns))
        .collect();
    assert_eq!(ends, [("new".into(), Some(at)), ("old".into(), None)]);
}

#[test]
fn an_alert_ends_when_the_tool_says_so_also_with_a_part_of_a_list() {
    let lake = lake();
    let writer = lake.writer();
    let end = T0 + 2 * MINUTE_NS;
    let says = |fingerprint: &str, end: i64| OutsideFacts::Alerts {
        open: Vec::new(),
        ended: vec![AlertNotice {
            resolved_at_ns: Some(end),
            ..alert(fingerprint, T0)
        }],
        every_since_ns: None,
    };
    keep(&writer, "signoz", T0 + MINUTE_NS, open(&[alert("f1", T0)]));
    // Another connector and an alert that nobody saw open change nothing.
    let before = lake.rows("alert_events");
    keep(&writer, "other", T0 + 3 * MINUTE_NS, says("f1", end));
    keep(&writer, "signoz", T0 + 3 * MINUTE_NS, says("f2", end));
    // Nor does a list that is older than what the lake has.
    keep(&writer, "signoz", T0, says("f1", end));
    assert_eq!(lake.rows("alert_events"), before);

    keep(&writer, "signoz", T0 + 3 * MINUTE_NS, says("f1", end));
    let ended = &lake.alerts()[0];
    assert_eq!(ended.resolved_at_ns, Some(end));
    assert_eq!(ended.confirmed_ns, Some(T0 + 3 * MINUTE_NS));
    assert_eq!(ended.last_seen_ns, T0 + 3 * MINUTE_NS);

    // Said again, it stays as it was.
    let after = lake.rows("alert_events");
    keep(&writer, "signoz", T0 + 9 * MINUTE_NS, says("f1", end + 1));
    assert_eq!(lake.rows("alert_events"), after);
}

#[test]
fn a_list_that_is_older_than_a_message_changes_nothing_the_message_said() {
    let lake = lake();
    let writer = lake.writer();
    keep(&writer, "signoz", T0 + MINUTE_NS, open(&[alert("f1", T0)]));
    let ended = AlertNotice {
        resolved_at_ns: Some(T0 + 2 * MINUTE_NS),
        ..message("f1", T0)
    };
    writer.keep_alerts(&[ended], T0 + 3 * MINUTE_NS).unwrap();
    let fresh = message("f2", T0 + 2 * MINUTE_NS);
    writer.keep_alerts(&[fresh], T0 + 3 * MINUTE_NS).unwrap();
    let before = lake.rows("alert_events");

    // Asked before the messages came, and stored after them.
    let asked_before = T0 + 2 * MINUTE_NS + 1;
    keep(&writer, "signoz", asked_before, open(&[alert("f1", T0)]));

    assert_eq!(lake.rows("alert_events"), before);
}

#[test]
fn what_a_connector_finds_is_no_notice_of_the_receiver() {
    let lake = lake();
    let writer = lake.writer();
    keep(&writer, "signoz", T0 + MINUTE_NS, open(&[alert("f1", T0)]));
    let last = || {
        let reader = lake.store.read_only().unwrap();
        reader.last_alert_notice(&[]).unwrap()
    };
    assert_eq!(last(), None);
    assert_eq!(lake.alerts()[0].notices, 0);

    let sent = [message("f1", T0)];
    writer.keep_alerts(&sent, T0 + 2 * MINUTE_NS).unwrap();
    keep(
        &writer,
        "signoz",
        T0 + 9 * MINUTE_NS,
        open(&[alert("f1", T0)]),
    );

    assert_eq!(last(), Some(T0 + 2 * MINUTE_NS));
    let confirmed = lake.alerts()[0].confirmed_ns;
    assert_eq!(confirmed, Some(T0 + 9 * MINUTE_NS));
}

#[test]
fn a_connector_goes_on_where_it_was_and_a_failed_try_keeps_the_facts() {
    let lake = lake();
    let writer = lake.writer();
    let good = feed_of("signoz", "services", T0);
    let read = OutsideRead {
        seen_ns: T0,
        asked_ns: T0,
        facts: OutsideFacts::Services(vec![service("shop", 1.0)]),
    };
    writer.keep_outside(&good, Some(&read)).unwrap();
    let failed = ConnectorFeed {
        last_try_ns: T0 + MINUTE_NS,
        failures: 1,
        problem: Some("the server could not be reached".into()),
        ..good
    };
    writer.keep_outside(&failed, None).unwrap();
    let calls = feed_of("signoz", "calls", T0);
    writer.keep_outside(&calls, None).unwrap();
    drop(writer);

    let feeds = lake.store.read_only().unwrap().connector_feeds().unwrap();
    assert_eq!(feeds, [calls, failed]);
    assert_eq!(lake.rows("outside_services").len(), 1);
}

/// The root span of a run of `experiment` that started at `start_ns` and
/// took a minute.
fn run(experiment: &str, start_ns: i64) -> SpanRow {
    SpanRow {
        ts_ns: start_ns,
        trace_id: format!("trace-{experiment}"),
        span_id: format!("span-{experiment}"),
        span_name: "resilience.experiment".into(),
        service_name: "tumult".into(),
        duration_ns: MINUTE_NS,
        experiment_id: Some(experiment.into()),
        experiment_name: Some("Stop the cache".into()),
        outcome_status: Some("completed".into()),
        fault_type: Some("termination".into()),
        target_system: Some("checkout".into()),
        target_environment: Some("staging".into()),
        ..SpanRow::default()
    }
}

#[test]
fn a_connector_is_given_each_finished_run_of_its_environment_until_it_told_its_tool() {
    let lake = lake();
    let writer = lake.writer();
    let made_up = SpanRow {
        resource_attrs: vec![("tumult.synthetic".into(), "true".into())],
        ..run("made-up", T0)
    };
    let spans = [
        run("second", T0 + HOUR_NS),
        run("first", T0),
        run("before", T0 - HOUR_NS),
        SpanRow {
            outcome_status: None,
            ..run("still-running", T0)
        },
        SpanRow {
            target_environment: Some("production".into()),
            ..run("elsewhere", T0)
        },
        made_up,
    ];
    writer.insert_spans(&spans).unwrap();
    let ids = |connector: &str, limit: u32| -> Vec<String> {
        let reader = lake.store.read_only().unwrap();
        let runs = reader.runs_to_send(connector, "staging", T0, limit);
        runs.unwrap().into_iter().map(|run| run.run_id).collect()
    };
    assert_eq!(ids("signoz", 10), ["first", "second"]);
    assert_eq!(ids("signoz", 1), ["first"]);

    for _ in 0..2 {
        writer
            .note_sent_run("signoz", "first", T0 + DAY_NS)
            .unwrap();
    }

    assert_eq!(ids("signoz", 10), ["second"]);
    assert_eq!(ids("other", 10), ["first", "second"]);
    assert_eq!(lake.rows("connector_runs").len(), 1);
    let reader = lake.store.read_only().unwrap();
    let run = &reader.runs_to_send("other", "staging", T0, 1).unwrap()[0];
    assert_eq!(run.title.as_deref(), Some("Stop the cache"));
    assert_eq!(run.target.as_deref(), Some("checkout"));
    assert_eq!(run.fault.as_deref(), Some("termination"));
    assert_eq!(run.outcome, "completed");
    assert_eq!((run.started_ns, run.ended_ns), (T0, T0 + MINUTE_NS));
}

#[test]
fn tumult_follows_what_it_tested_or_was_told_of_before_what_only_sends_spans() {
    let lake = lake();
    let writer = lake.writer();
    let span = |service: &str, environment: &str, at_ns: i64| SpanRow {
        ts_ns: at_ns,
        trace_id: format!("t-{service}"),
        span_id: format!("s-{service}"),
        span_name: "GET /".into(),
        service_name: service.into(),
        target_environment: Some(environment.into()),
        ..SpanRow::default()
    };
    let spans = [
        run("first", T0 - DAY_NS),
        span("api", "staging", T0),
        span("elsewhere", "production", T0),
        span("long-ago", "staging", T0 - DAY_NS),
        span("tumult", "staging", T0),
    ];
    writer.insert_spans(&spans).unwrap();
    let doc = tumult_graph::parse_topology("[[service]]\nname = \"billing\"\n").unwrap();
    let source = "team".parse().unwrap();
    writer.import_topology(&source, &doc).unwrap();
    // Seen by another tool only: not one that Tumult follows.
    let seen = OutsideFacts::Services(vec![service("stranger", 1.0)]);
    keep(&writer, "signoz", T0, seen);

    let reader = lake.store.read_only().unwrap();
    let known = |limit| {
        reader
            .known_services("staging", T0 - HOUR_NS, limit)
            .unwrap()
    };

    assert_eq!(known(10), ["billing", "checkout", "api"]);
    assert_eq!(known(2), ["billing", "checkout"]);
}

#[test]
fn sql_that_a_caller_wrote_can_not_read_what_other_tools_said() {
    let lake = lake();
    let conn = Connection::open(lake.store.path()).unwrap();
    for table in [
        "outside_services",
        "outside_calls",
        "outside_series_hourly",
        "connector_feeds",
        "connector_runs",
    ] {
        let sql = format!("SELECT count(*) FROM {table}");
        let refused = tumult_lake::caller_sql::refuse_private_reads(&conn, &sql, &[]);
        let said = refused.unwrap_err().to_string();
        assert!(said.contains(table), "{said}");
    }
}
