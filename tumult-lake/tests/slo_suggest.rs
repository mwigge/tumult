//! Proposed SLIs read from a real lake: the entry spans and the request
//! histograms of each service in a window, counted per UTC day, then
//! proposed by `tumult_core::slo::propose_slis`. Each test seeds a lake in
//! a temp dir.

#![cfg(feature = "duckdb")]
// A target is a step such as 0.995 or a whole percent, made the same way
// each time, so the tests compare it exactly.
#![allow(clippy::float_cmp)]

use tumult_core::slo::{EventSource, GoodEvents, ProposedSli, SliKind};
use tumult_lake::{MetricHistogramRow, SpanRow, Store};

const NS_PER_MS: i64 = 1_000_000;
const HOUR_NS: i64 = 3_600 * 1_000 * NS_PER_MS;
const DAY_NS: i64 = 24 * HOUR_NS;
/// 2027-01-15, as days since the Unix epoch.
const DAY: i64 = 20_833;
/// A window of the three days from `DAY`.
const WINDOW: (i64, i64) = (DAY * DAY_NS, (DAY + 3) * DAY_NS);

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// A span of `service` in `environment`, `hour` hours into the day `on`.
#[derive(Clone, Copy)]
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

/// A server span of `GET /orders` of demo-app in `demo` that answered 200
/// in 20 ms.
const ORDERS: Span<'static> = Span {
    id: "",
    on: DAY,
    hour: 1,
    kind: "Server",
    name: "GET /orders",
    status: "Unset",
    duration_ms: 20,
    attrs: &[
        ("http.route", "/orders"),
        ("http.response.status_code", "200"),
    ],
    service: "demo-app",
    environment: "demo",
    parent: None,
};

impl Span<'_> {
    fn row(&self, n: usize) -> SpanRow {
        SpanRow {
            ts_ns: self.on * DAY_NS + self.hour * HOUR_NS,
            trace_id: format!("trace-{}-{n}", self.id),
            span_id: format!("{}-{n}", self.id),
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

    /// `count` spans like this one.
    fn times(&self, count: usize) -> Vec<SpanRow> {
        (0..count).map(|n| self.row(n)).collect()
    }
}

fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

fn seed(store: &Store, spans: &[Vec<SpanRow>]) {
    store
        .writer()
        .unwrap()
        .insert_spans(&spans.concat())
        .unwrap();
}

/// The proposals of the lake for `WINDOW`, for `service` when given and
/// in `envs`.
fn suggest(store: &Store, service: Option<&str>, envs: &[&str]) -> Vec<ProposedSli> {
    let envs: Vec<String> = envs.iter().map(|e| (*e).to_string()).collect();
    store
        .read_only()
        .unwrap()
        .suggest_slis(WINDOW.0, WINDOW.1, service, &envs)
        .unwrap()
}

fn operations(proposals: &[ProposedSli]) -> Vec<(&str, &str, SliKind)> {
    proposals
        .iter()
        .map(|p| (p.service.as_str(), p.operation.as_str(), p.kind))
        .collect()
}

fn one(proposals: &[ProposedSli], operation: &str, kind: SliKind) -> ProposedSli {
    proposals
        .iter()
        .find(|p| p.operation == operation && p.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} proposal of {operation} in {proposals:#?}"))
        .clone()
}

#[test]
fn internal_roots_are_no_entries_on_a_day_with_server_spans() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span { id: "ok", ..ORDERS }.times(40),
            // A background job: a root, but not where users come in.
            Span {
                id: "job",
                kind: "Internal",
                name: "nightly cleanup",
                attrs: &[],
                ..ORDERS
            }
            .times(400),
            // A child of a request.
            Span {
                id: "query",
                kind: "Client",
                name: "SELECT orders",
                parent: Some("ok-0"),
                ..ORDERS
            }
            .times(400),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    assert_eq!(
        operations(&proposals),
        [
            ("demo-app", "/orders", SliKind::Availability),
            ("demo-app", "/orders", SliKind::Latency),
        ]
    );
    let availability = &proposals[0];
    assert_eq!(
        (availability.good_events, availability.valid_events),
        (40, 40)
    );
    assert_eq!(availability.environment.as_deref(), Some("demo"));
    assert_eq!(availability.slo.sli().source(), &EventSource::Spans);
}

#[test]
fn the_roots_stand_in_on_a_day_without_server_spans() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span { id: "ok", ..ORDERS }.times(10),
            // The next day the service sent its requests as internal roots.
            Span {
                id: "root",
                on: DAY + 1,
                kind: "Internal",
                name: "GET /orders",
                attrs: &[],
                ..ORDERS
            }
            .times(30),
            Span {
                id: "child",
                on: DAY + 1,
                kind: "Internal",
                name: "db query",
                parent: Some("root-0"),
                ..ORDERS
            }
            .times(30),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    // The root spans have no route, so their name is the operation.
    assert_eq!(
        operations(&proposals),
        [
            ("demo-app", "GET /orders", SliKind::Availability),
            ("demo-app", "GET /orders", SliKind::Latency),
            ("demo-app", "/orders", SliKind::Availability),
            ("demo-app", "/orders", SliKind::Latency),
        ]
    );
    let roots = one(&proposals, "GET /orders", SliKind::Availability);
    assert_eq!((roots.valid_events, roots.days), (30, 1));
    // The roots carry no HTTP status, so their SLI bounds none.
    assert_eq!(
        roots.slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: None
        }
    );
}

#[test]
fn a_service_with_no_entry_spans_gets_no_sli() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span { id: "ok", ..ORDERS }.times(10),
            // The database answers only as the child of another service.
            Span {
                id: "db",
                kind: "Client",
                name: "SELECT orders",
                service: "orders-db",
                parent: Some("ok-0"),
                ..ORDERS
            }
            .times(50),
            Span {
                id: "db-internal",
                kind: "Internal",
                name: "plan",
                service: "orders-db",
                parent: Some("db-0"),
                ..ORDERS
            }
            .times(50),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    assert!(
        proposals.iter().all(|p| p.service == "demo-app"),
        "{proposals:#?}"
    );
    assert_eq!(suggest(&store, Some("orders-db"), &[]), []);
}

#[test]
fn the_root_of_a_tumult_run_is_no_entry() {
    let (_dir, store) = lake();
    // A run of Tumult: its root names the experiment, its steps do not.
    let mut run = Span {
        id: "run",
        kind: "Internal",
        name: "resilience.experiment",
        attrs: &[],
        service: "tumult",
        ..ORDERS
    }
    .times(20);
    for root in &mut run {
        root.experiment_id = Some("exp-1".into());
    }
    let steps = Span {
        id: "step",
        kind: "Internal",
        name: "resilience.action",
        attrs: &[],
        service: "tumult",
        parent: Some("run-0"),
        ..ORDERS
    }
    .times(20);
    let job = Span {
        id: "job",
        kind: "Internal",
        name: "nightly cleanup",
        attrs: &[],
        service: "tumult",
        ..ORDERS
    }
    .times(20);
    seed(&store, &[run, steps, job]);

    let proposals = suggest(&store, None, &[]);

    assert_eq!(
        operations(&proposals),
        [
            ("tumult", "nightly cleanup", SliKind::Availability),
            ("tumult", "nightly cleanup", SliKind::Latency),
        ]
    );
}

#[test]
fn a_health_check_route_is_left_out_however_busy() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span { id: "ok", ..ORDERS }.times(10),
            Span {
                id: "health",
                name: "GET /health",
                attrs: &[
                    ("http.route", "/health"),
                    ("http.response.status_code", "200"),
                ],
                ..ORDERS
            }
            .times(1_000),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    assert_eq!(
        operations(&proposals),
        [
            ("demo-app", "/orders", SliKind::Availability),
            ("demo-app", "/orders", SliKind::Latency),
        ]
    );
}

#[test]
fn a_failed_span_or_a_server_error_is_a_bad_event() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span { id: "ok", ..ORDERS }.times(90),
            Span {
                id: "error",
                status: "Error",
                ..ORDERS
            }
            .times(3),
            Span {
                id: "503",
                attrs: &[
                    ("http.route", "/orders"),
                    ("http.response.status_code", "503"),
                ],
                ..ORDERS
            }
            .times(3),
            // The older key of the status code.
            Span {
                id: "502",
                attrs: &[("http.route", "/orders"), ("http.status_code", "502")],
                ..ORDERS
            }
            .times(2),
            // A client error is the fault of the client, not of the service.
            Span {
                id: "404",
                attrs: &[
                    ("http.route", "/orders"),
                    ("http.response.status_code", "404"),
                ],
                ..ORDERS
            }
            .times(2),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    let availability = one(&proposals, "/orders", SliKind::Availability);
    assert_eq!(
        (availability.good_events, availability.valid_events),
        (92, 100)
    );
    assert_eq!(availability.target, 0.92);
    assert_eq!(
        availability.slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: Some(500)
        }
    );
}

#[test]
fn the_latency_threshold_is_the_95th_percentile_rounded_up() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span {
                id: "fast",
                ..ORDERS
            }
            .times(90),
            Span {
                id: "slower",
                duration_ms: 240,
                ..ORDERS
            }
            .times(6),
            Span {
                id: "slow",
                duration_ms: 900,
                ..ORDERS
            }
            .times(4),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    let latency = one(&proposals, "/orders", SliKind::Latency);
    assert_eq!(latency.threshold_ms, Some(250));
    assert_eq!((latency.good_events, latency.valid_events), (96, 100));
    assert_eq!(latency.target, 0.96);
}

#[test]
fn spans_count_on_the_utc_day_they_start() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            // The first day names no HTTP status; the second does.
            Span {
                id: "one",
                attrs: &[("http.route", "/orders")],
                ..ORDERS
            }
            .times(10),
            Span {
                id: "two",
                on: DAY + 1,
                status: "Error",
                ..ORDERS
            }
            .times(1),
            Span {
                id: "two-ok",
                on: DAY + 1,
                ..ORDERS
            }
            .times(9),
            // Outside the window, before and after it.
            Span {
                id: "before",
                on: DAY - 1,
                status: "Error",
                ..ORDERS
            }
            .times(5),
            Span {
                id: "after",
                on: DAY + 3,
                status: "Error",
                ..ORDERS
            }
            .times(5),
        ],
    );

    let proposals = suggest(&store, None, &[]);

    let availability = one(&proposals, "/orders", SliKind::Availability);
    assert_eq!(
        (availability.good_events, availability.valid_events),
        (19, 20)
    );
    assert_eq!(availability.days, 2);
    // The worse day is 9 of 10.
    assert_eq!(availability.target, 0.9);
    // A status on any day bounds the status of the SLI.
    assert_eq!(
        availability.slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: Some(500)
        }
    );
}

#[test]
fn a_scope_reads_only_its_environments_and_a_service_only_its_spans() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[
            Span {
                id: "demo",
                ..ORDERS
            }
            .times(10),
            Span {
                id: "prod",
                environment: "prod",
                ..ORDERS
            }
            .times(20),
            Span {
                id: "billing",
                service: "billing",
                name: "POST /pay",
                attrs: &[("http.route", "/pay")],
                ..ORDERS
            }
            .times(5),
        ],
    );

    let everything = suggest(&store, None, &[]);
    let prod = suggest(&store, None, &["prod"]);
    let billing = suggest(&store, Some("billing"), &[]);

    let groups: Vec<(&str, Option<&str>, u64)> = everything
        .iter()
        .filter(|p| p.kind == SliKind::Availability)
        .map(|p| (p.service.as_str(), p.environment.as_deref(), p.valid_events))
        .collect();
    assert_eq!(
        groups,
        [
            ("billing", Some("demo"), 5),
            ("demo-app", Some("demo"), 10),
            ("demo-app", Some("prod"), 20),
        ]
    );
    assert_eq!(
        operations(&prod),
        [
            ("demo-app", "/orders", SliKind::Availability),
            ("demo-app", "/orders", SliKind::Latency),
        ]
    );
    assert_eq!(prod[0].environment.as_deref(), Some("prod"));
    assert_eq!(
        operations(&billing)[0],
        ("billing", "/pay", SliKind::Availability)
    );
    assert_eq!(billing.len(), 2);
}

/// A point of the semconv request histogram of demo-app in `demo` on
/// `DAY`, with buckets at 100, 250 and 500 ms.
fn point(route: &str, status: &str, buckets: [i64; 4]) -> MetricHistogramRow {
    MetricHistogramRow {
        ts_ns: DAY * DAY_NS + HOUR_NS,
        metric_name: "http.server.request.duration".into(),
        count: buckets.iter().sum::<i64>().unsigned_abs(),
        bucket_counts: buckets.to_vec(),
        explicit_bounds: vec![0.1, 0.25, 0.5],
        attrs: pairs(&[
            ("http.route", route),
            ("http.response.status_code", status),
            ("http.request.method", "GET"),
        ]),
        resource_attrs: pairs(&[
            ("service.name", "demo-app"),
            ("deployment.environment.name", "demo"),
        ]),
        ..MetricHistogramRow::default()
    }
}

#[test]
fn a_semconv_histogram_proposes_slis_and_comes_before_the_spans() {
    let (_dir, store) = lake();
    seed(
        &store,
        &[Span {
            id: "span",
            ..ORDERS
        }
        .times(10)],
    );
    let points = vec![
        point("/orders", "200", [80, 14, 2, 1]),
        point("/orders", "503", [1, 1, 1, 0]),
        point("/health", "200", [500, 0, 0, 0]),
        // A point with no route names no operation.
        MetricHistogramRow {
            attrs: Vec::new(),
            ..point("", "200", [50, 0, 0, 0])
        },
        // Another metric of the same service.
        MetricHistogramRow {
            metric_name: "http.client.request.duration".into(),
            ..point("/orders", "200", [50, 0, 0, 0])
        },
    ];
    store
        .writer()
        .unwrap()
        .insert_metric_histograms(&points)
        .unwrap();

    let proposals = suggest(&store, None, &[]);

    assert_eq!(
        operations(&proposals),
        [
            ("demo-app", "/orders", SliKind::Availability),
            ("demo-app", "/orders", SliKind::Latency),
        ]
    );
    let metric = EventSource::Metric {
        name: "http.server.request.duration".into(),
    };
    let availability = &proposals[0];
    assert_eq!(availability.slo.sli().source(), &metric);
    assert_eq!(availability.environment.as_deref(), Some("demo"));
    assert_eq!(
        (availability.good_events, availability.valid_events),
        (97, 100)
    );
    // 95 of 100 took at most 250 ms: the bound of a bucket.
    let latency = &proposals[1];
    assert_eq!(latency.slo.sli().source(), &metric);
    assert_eq!(latency.threshold_ms, Some(250));
    assert_eq!((latency.good_events, latency.valid_events), (96, 100));
    assert!(proposals[0].slo.to_yaml().is_ok());
}

#[test]
fn a_histogram_point_reads_its_environment_and_scope_like_a_metric() {
    let (_dir, store) = lake();
    let prod = MetricHistogramRow {
        resource_attrs: pairs(&[
            ("service.name", "demo-app"),
            ("resilience.target.environment", "prod"),
            ("deployment.environment.name", "demo"),
        ]),
        ..point("/orders", "200", [10, 0, 0, 0])
    };
    store
        .writer()
        .unwrap()
        .insert_metric_histograms(&[prod, point("/orders", "200", [20, 0, 0, 0])])
        .unwrap();

    let everything = suggest(&store, None, &[]);
    let in_prod = suggest(&store, None, &["prod"]);
    let other = suggest(&store, Some("billing"), &[]);

    let groups: Vec<(Option<&str>, u64)> = everything
        .iter()
        .filter(|p| p.kind == SliKind::Availability)
        .map(|p| (p.environment.as_deref(), p.valid_events))
        .collect();
    assert_eq!(groups, [(Some("demo"), 20), (Some("prod"), 10)]);
    assert_eq!(in_prod.len(), 2, "{in_prod:#?}");
    assert_eq!(in_prod[0].environment.as_deref(), Some("prod"));
    assert_eq!(other, []);
}
