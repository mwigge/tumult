//! The days of an SLO: the lake counts the good and the valid events of a
//! day from the spans or the histogram points of the service, keeps each
//! day once in `slo_daily`, and reads the days back. Each test runs on a
//! real lake in a temp dir.

#![cfg(feature = "duckdb")]

use tumult_core::slo::{EventCounts, SloDefinition};
use tumult_lake::{
    last_complete_day, MetricHistogramRow, SloDay, SloDayKey, SloStatus, SpanRow, Store, DAY_SETTLE,
};

const NS_PER_MS: i64 = 1_000_000;
const HOUR_NS: i64 = 3_600 * 1_000 * NS_PER_MS;
const DAY_NS: i64 = 24 * HOUR_NS;
/// 2027-01-15, as days since the Unix epoch.
const DAY: i64 = 20_833;

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

fn slo(yaml: &str) -> SloDefinition {
    SloDefinition::from_yaml(yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

/// An SLO of demo-app with `sli` as its `sli` block, and `extra` lines
/// among its keys.
fn demo_slo(sli: &str, extra: &str) -> SloDefinition {
    slo(&format!(
        "id: orders-availability
name: Orders answer
service: demo-app
{extra}sli:
{sli}objective:
  target: 0.99
  window_days: 28
"
    ))
}

const AVAILABLE_SPANS: &str = "  kind: availability
  source: spans
  good:
    http_status_below: 500
";

const FAST_SPANS: &str = "  kind: latency
  source: spans
  good:
    threshold_ms: 300
";

fn counts(good: u64, valid: u64) -> EventCounts {
    EventCounts::new(good, valid).unwrap()
}

fn day(day: i64, good: u64, valid: u64) -> SloDay {
    SloDay {
        day,
        counts: counts(good, valid),
    }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// A span of `service` in `environment`, `hour` hours into the day `on`.
struct Span<'a> {
    id: &'a str,
    on: i64,
    hour: i64,
    kind: &'a str,
    name: &'a str,
    status: &'a str,
    duration_ms: i64,
    attrs: &'a [(&'a str, &'a str)],
    service: &'a str,
    environment: &'a str,
    parent: Option<&'a str>,
}

const SERVER: Span<'static> = Span {
    id: "",
    on: DAY,
    hour: 1,
    kind: "Server",
    name: "GET /orders",
    status: "Ok",
    duration_ms: 20,
    attrs: &[],
    service: "demo-app",
    environment: "demo",
    parent: None,
};

impl Span<'_> {
    fn row(&self) -> SpanRow {
        SpanRow {
            ts_ns: self.on * DAY_NS + self.hour * HOUR_NS,
            trace_id: format!("trace-{}", self.id),
            span_id: self.id.into(),
            parent_span_id: self.parent.map(str::to_string),
            span_name: self.name.into(),
            span_kind: self.kind.into(),
            duration_ns: self.duration_ms * NS_PER_MS,
            status_code: self.status.into(),
            service_name: self.service.into(),
            target_environment: Some(self.environment.into()),
            span_attrs: pairs(self.attrs),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }
}

/// The spans of three days of demo-app and of other services.
///
/// On `DAY` demo-app has server spans: 8 entries, of which 3 failed (an
/// error status, a 503, a 502 under the older key) and one took 400 ms.
/// One entry is in `prod`. Client and internal spans are no entries, not
/// even a root one.
/// On `DAY + 1` it has no server span, so its root spans are the entries:
/// 2, one failed. `DAY + 2` has no span.
fn seed_spans(store: &Store) {
    let spans = [
        Span { id: "ok", ..SERVER },
        Span {
            id: "error",
            status: "Error",
            ..SERVER
        },
        Span {
            id: "503",
            status: "Unset",
            attrs: &[("http.response.status_code", "503")],
            ..SERVER
        },
        Span {
            id: "404",
            status: "Unset",
            attrs: &[("http.response.status_code", "404")],
            ..SERVER
        },
        Span {
            id: "502",
            attrs: &[("http.status_code", "502")],
            ..SERVER
        },
        Span {
            id: "slow-post",
            name: "POST /orders",
            duration_ms: 400,
            ..SERVER
        },
        Span {
            id: "prod",
            environment: "prod",
            ..SERVER
        },
        // The route names the operation, not the span name.
        Span {
            id: "routed",
            name: "GET /orders/42",
            attrs: &[("http.route", "GET /orders")],
            ..SERVER
        },
        Span {
            id: "client",
            kind: "Client",
            status: "Error",
            parent: Some("ok"),
            ..SERVER
        },
        Span {
            id: "internal",
            kind: "Internal",
            status: "Error",
            parent: Some("ok"),
            ..SERVER
        },
        // A root of a background job: no entry on a day with server spans.
        Span {
            id: "job",
            kind: "Internal",
            status: "Error",
            ..SERVER
        },
        Span {
            id: "billing",
            service: "billing",
            status: "Error",
            ..SERVER
        },
        Span {
            id: "root-ok",
            on: DAY + 1,
            kind: "Internal",
            ..SERVER
        },
        Span {
            id: "root-error",
            on: DAY + 1,
            kind: "Internal",
            status: "Error",
            ..SERVER
        },
        Span {
            id: "child",
            on: DAY + 1,
            kind: "Internal",
            status: "Error",
            parent: Some("root-ok"),
            ..SERVER
        },
        // The day after the days counted.
        Span {
            id: "later",
            on: DAY + 3,
            status: "Error",
            ..SERVER
        },
    ];
    let rows: Vec<SpanRow> = spans.iter().map(Span::row).collect();
    store.writer().unwrap().insert_spans(&rows).unwrap();
}

fn count(store: &Store, slo: &SloDefinition) -> Vec<SloDay> {
    store
        .read_only()
        .unwrap()
        .count_slo_days(slo, DAY, DAY + 2)
        .unwrap()
}

#[test]
fn the_entry_spans_of_a_day_are_its_events_and_those_that_did_not_fail_are_good() {
    let (_dir, store) = fixture();
    seed_spans(&store);

    let days = count(&store, &demo_slo(AVAILABLE_SPANS, ""));

    assert_eq!(
        days,
        [day(DAY, 5, 8), day(DAY + 1, 1, 2), day(DAY + 2, 0, 0)],
        "the root spans stand in for the entries on a day without server spans"
    );
}

#[test]
fn an_slo_of_one_environment_counts_only_its_spans() {
    let (_dir, store) = fixture();
    seed_spans(&store);

    let days = count(&store, &demo_slo(AVAILABLE_SPANS, "environment: demo\n"));

    assert_eq!(days[0], day(DAY, 4, 7));
}

#[test]
fn an_slo_of_some_operations_counts_only_their_spans() {
    let (_dir, store) = fixture();
    seed_spans(&store);
    let sli = format!("{AVAILABLE_SPANS}  operations: [GET /orders]\n");

    let days = count(&store, &demo_slo(&sli, ""));

    // ok, error, 503, 404, 502, prod and the routed one; not the post.
    assert_eq!(days[0], day(DAY, 4, 7));
}

#[test]
fn a_latency_slo_counts_the_entry_spans_that_took_at_most_the_threshold() {
    let (_dir, store) = fixture();
    seed_spans(&store);

    let days = count(&store, &demo_slo(FAST_SPANS, ""));

    assert_eq!(
        days,
        [day(DAY, 7, 8), day(DAY + 1, 2, 2), day(DAY + 2, 0, 0)]
    );
}

const HISTOGRAM: &str = "http.server.request.duration";

/// A point of the request histogram of `service` in `environment` on
/// `on`, of `route` with `status`: `buckets` up to 0.1, 0.25, 0.3 and 0.5
/// seconds, and above.
fn point(
    service: &str,
    environment: &str,
    on: i64,
    route: &str,
    status: &str,
    buckets: [i64; 5],
) -> MetricHistogramRow {
    MetricHistogramRow {
        ts_ns: on * DAY_NS + HOUR_NS,
        metric_name: HISTOGRAM.into(),
        count: buckets.iter().sum::<i64>().unsigned_abs(),
        sum: 1.0,
        bucket_counts: buckets.to_vec(),
        explicit_bounds: vec![0.1, 0.25, 0.3, 0.5],
        attrs: pairs(&[("http.route", route), ("http.response.status_code", status)]),
        resource_attrs: pairs(&[
            ("service.name", service),
            ("deployment.environment.name", environment),
        ]),
        ..MetricHistogramRow::default()
    }
}

/// On `DAY`: 10 good requests to `GET /orders` (all at most 0.3 s), 4 that
/// answered 503 at once, 6 to `POST /orders` that took over 0.3 s, and
/// points of another service, another metric and another environment. On
/// `DAY + 1`: 2 fast good requests.
fn seed_histograms(store: &Store) {
    let mut other_metric = point(
        "demo-app",
        "demo",
        DAY,
        "GET /orders",
        "503",
        [9, 0, 0, 0, 0],
    );
    other_metric.metric_name = "http.client.request.duration".into();
    let points = [
        point(
            "demo-app",
            "demo",
            DAY,
            "GET /orders",
            "200",
            [5, 3, 2, 0, 0],
        ),
        point(
            "demo-app",
            "demo",
            DAY,
            "GET /orders",
            "503",
            [4, 0, 0, 0, 0],
        ),
        point(
            "demo-app",
            "demo",
            DAY,
            "POST /orders",
            "200",
            [0, 0, 0, 5, 1],
        ),
        point(
            "demo-app",
            "prod",
            DAY,
            "GET /orders",
            "503",
            [7, 0, 0, 0, 0],
        ),
        point(
            "billing",
            "demo",
            DAY,
            "GET /orders",
            "503",
            [8, 0, 0, 0, 0],
        ),
        other_metric,
        point(
            "demo-app",
            "demo",
            DAY + 1,
            "GET /orders",
            "200",
            [2, 0, 0, 0, 0],
        ),
    ];
    store
        .writer()
        .unwrap()
        .insert_metric_histograms(&points)
        .unwrap();
}

#[test]
fn a_histogram_slo_counts_the_points_of_its_service_and_environment() {
    let (_dir, store) = fixture();
    seed_histograms(&store);
    let available = format!(
        "  kind: availability\n  source: metric\n  metric: {HISTOGRAM}\n  good:\n    http_status_below: 500\n"
    );
    let fast = format!("  kind: latency\n  source: metric\n  metric: {HISTOGRAM}\n  good:\n    threshold_ms: 300\n");
    let demo = "environment: demo\n";

    assert_eq!(
        count(&store, &demo_slo(&available, demo)),
        [day(DAY, 16, 20), day(DAY + 1, 2, 2), day(DAY + 2, 0, 0)]
    );
    assert_eq!(
        count(&store, &demo_slo(&fast, demo))[0],
        day(DAY, 14, 20),
        "the buckets up to 0.3 s are good"
    );
    assert_eq!(
        count(&store, &demo_slo(&available, ""))[0],
        day(DAY, 16, 27),
        "without an environment, every environment counts"
    );
    let routes = format!("{available}  operations: [GET /orders]\n");
    assert_eq!(count(&store, &demo_slo(&routes, demo))[0], day(DAY, 10, 14));
}

fn key(version: i64, environment: Option<&str>) -> SloDayKey {
    SloDayKey {
        slo_id: "orders-availability".into(),
        version,
        environment: environment.map(str::to_string),
    }
}

fn store_days(store: &Store, key: &SloDayKey, days: &[SloDay]) -> usize {
    store
        .writer()
        .unwrap()
        .store_slo_days(key, days, 1_000)
        .unwrap()
}

fn read_days(store: &Store, key: &SloDayKey, from: i64, to: i64) -> Vec<SloDay> {
    store.read_only().unwrap().slo_days(key, from, to).unwrap()
}

#[test]
fn a_stored_day_reads_back_with_its_counts() {
    let (_dir, store) = fixture();
    let demo = key(1, Some("demo"));

    let written = store_days(&store, &demo, &[day(DAY + 1, 1, 2), day(DAY, 5, 8)]);

    assert_eq!(written, 2);
    assert_eq!(
        read_days(&store, &demo, DAY - 5, DAY + 5),
        [day(DAY, 5, 8), day(DAY + 1, 1, 2)],
        "oldest first"
    );
    assert_eq!(
        read_days(&store, &demo, DAY + 1, DAY + 1),
        [day(DAY + 1, 1, 2)]
    );
}

/// A count with no more valid events changes nothing: the spans of the day
/// may be gone, and a day never loses the events it counted.
#[test]
fn a_second_count_of_a_day_with_no_more_valid_events_changes_nothing() {
    let (_dir, store) = fixture();
    let demo = key(1, Some("demo"));
    store_days(&store, &demo, &[day(DAY, 5, 8)]);

    let written = store_days(
        &store,
        &demo,
        &[day(DAY, 8, 8), day(DAY, 0, 0), day(DAY + 1, 1, 2)],
    );

    assert_eq!(written, 1, "only the day the lake did not hold");
    assert_eq!(
        read_days(&store, &demo, DAY, DAY + 1),
        [day(DAY, 5, 8), day(DAY + 1, 1, 2)]
    );
}

/// Telemetry that arrives after a day was counted enters the SLO: a count
/// with more valid events takes the place of the day.
#[test]
fn a_day_counted_again_with_more_valid_events_takes_the_new_count() {
    let (_dir, store) = fixture();
    let demo = key(1, Some("demo"));
    let other = key(2, Some("demo"));
    store_days(&store, &demo, &[day(DAY, 0, 0), day(DAY + 1, 1, 2)]);
    store_days(&store, &other, &[day(DAY, 0, 0)]);

    let written = store_days(&store, &demo, &[day(DAY, 9, 10), day(DAY + 1, 1, 2)]);

    assert_eq!(written, 1, "only the day with more valid events");
    assert_eq!(
        read_days(&store, &demo, DAY, DAY + 1),
        [day(DAY, 9, 10), day(DAY + 1, 1, 2)]
    );
    assert_eq!(
        read_days(&store, &other, DAY, DAY),
        [day(DAY, 0, 0)],
        "another version keeps its day"
    );
}

#[test]
fn each_version_and_environment_of_an_slo_keeps_its_own_days() {
    let (_dir, store) = fixture();
    let keys = [
        key(1, Some("demo")),
        key(2, Some("demo")),
        key(1, Some("prod")),
        key(1, None),
    ];
    for (i, each) in (0_u64..).zip(&keys) {
        assert_eq!(store_days(&store, each, &[day(DAY, i, 10)]), 1);
    }

    for (i, each) in (0_u64..).zip(&keys) {
        assert_eq!(read_days(&store, each, DAY, DAY), [day(DAY, i, 10)]);
    }
}

#[test]
fn a_stored_day_with_more_good_than_valid_events_is_refused_when_read() {
    let (_dir, store) = fixture();
    let demo = key(1, Some("demo"));
    store_days(&store, &demo, &[day(DAY, 5, 8)]);
    store
        .writer()
        .unwrap()
        .execute("UPDATE slo_daily SET good = 9", [])
        .unwrap();

    let message = match store.read_only().unwrap().slo_days(&demo, DAY, DAY) {
        Ok(days) => panic!("read {days:?}"),
        Err(error) => error.to_string(),
    };

    assert!(
        message.contains("orders-availability version 1") && message.contains("9 good of 8 valid"),
        "{message}"
    );
}

#[test]
fn the_current_slos_are_the_newest_version_of_each() {
    let (_dir, store) = fixture();
    let orders = demo_slo(AVAILABLE_SPANS, "");
    let fast = slo(&demo_slo(FAST_SPANS, "")
        .to_yaml()
        .unwrap()
        .replace("orders-availability", "orders-latency"));
    let writer = store.writer().unwrap();
    writer
        .save_slo(&orders, SloStatus::Draft, "alice", 1_000)
        .unwrap();
    writer
        .save_slo(&orders, SloStatus::Active, "bob", 2_000)
        .unwrap();
    writer
        .save_slo(&fast, SloStatus::Draft, "alice", 3_000)
        .unwrap();
    drop(writer);

    let current = store.read_only().unwrap().current_slos().unwrap();

    let found: Vec<(&str, i64, SloStatus)> = current
        .iter()
        .map(|kept| (kept.definition.id(), kept.version, kept.status))
        .collect();
    assert_eq!(
        found,
        [
            ("orders-availability", 2, SloStatus::Active),
            ("orders-latency", 1, SloStatus::Draft)
        ]
    );
    assert_eq!(SloDayKey::of(&current[0]), key(2, None));
}

#[test]
fn a_day_is_complete_once_it_ended_and_settled() {
    let settle_ns = i64::try_from(DAY_SETTLE.as_nanos()).unwrap();
    assert_eq!(last_complete_day((DAY + 1) * DAY_NS + settle_ns), DAY);
    assert_eq!(
        last_complete_day((DAY + 1) * DAY_NS + settle_ns - 1),
        DAY - 1
    );
    assert_eq!(last_complete_day((DAY + 1) * DAY_NS), DAY - 1);
}

#[test]
fn the_lake_counts_at_most_the_days_of_the_longest_window() {
    let (_dir, store) = fixture();
    let reader = store.read_only().unwrap();
    let slo = demo_slo(AVAILABLE_SPANS, "");

    let longest = reader.count_slo_days(&slo, DAY - 89, DAY).unwrap();
    let longer = reader.count_slo_days(&slo, DAY - 90, DAY).unwrap_err();

    assert_eq!(longest.len(), 90);
    assert!(
        longer
            .to_string()
            .contains("91 days are more than the 90 days of the longest window"),
        "{longer}"
    );
}
