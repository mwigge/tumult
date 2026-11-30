//! What one ingest batch costs the single writer, by the kind of batch.
//! A round is the four kinds the ingest writer task stores: spans, logs,
//! metric points, and logs with entity events. Each batch is stored in a
//! transaction of its own, as the daemon stores them.
//!
//! ```text
//! cargo run -p tumult-lake --example writer_batch_cost -- <directory> [rounds] [rows]
//! ```
//!
//! The directory receives a lake file and must not hold one. `rounds` is
//! the number of timed rounds (500 unless given) and `rows` the number of
//! spans and of log records in a batch (32 unless given). No page keeps
//! the figures: this program is the measure, so run it to get them.

#![allow(clippy::print_stdout)] // an example: the measurements are its output

use std::time::{Duration, Instant};

use serde_json::json;
use tumult_lake::{
    EntityEventKind, EntityEventRow, EntityLimits, LogRow, MetricGaugeRow, MetricHistogramRow,
    MetricSumRow, SpanRow, Store, WireForm, Writer,
};

/// Rounds stored before the timed ones, so the lake has rows to look at.
const WARM_UP: usize = 50;
/// Services that send spans; each reports a version.
const SERVICES: usize = 4;
/// Hosts that report as entities in each round; one of them changes.
const HOSTS: usize = 8;

/// The rows of one round, made from the round number so every round has
/// the same shape and new timestamps.
struct Round {
    spans: Vec<SpanRow>,
    logs: Vec<LogRow>,
    sums: Vec<MetricSumRow>,
    gauges: Vec<MetricGaugeRow>,
    histograms: Vec<MetricHistogramRow>,
    entity_logs: Vec<LogRow>,
    entities: Vec<EntityEventRow>,
}

fn now_ns() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
}

fn attrs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn span(n: usize, ts_ns: i64) -> SpanRow {
    let service = format!("svc-{}", n % SERVICES);
    SpanRow {
        ts_ns,
        trace_id: format!("{ts_ns:032x}"),
        span_id: format!("{n:016x}"),
        parent_span_id: (!n.is_multiple_of(4)).then(|| format!("{:016x}", n - n % 4)),
        span_name: "GET /api/orders".into(),
        span_kind: "server".into(),
        duration_ns: 1_500_000,
        status_code: "ok".into(),
        status_message: String::new(),
        service_name: service.clone(),
        service_version: Some("1.4.2".into()),
        target_environment: Some("prod".into()),
        span_attrs: attrs(&[("http.method", "GET"), ("http.route", "/api/orders")]),
        resource_attrs: attrs(&[("service.name", &service), ("service.version", "1.4.2")]),
        events: String::new(),
        ..Default::default()
    }
}

fn log(n: usize, ts_ns: i64) -> LogRow {
    LogRow {
        ts_ns,
        severity_text: "INFO".into(),
        body: format!("order {n} accepted"),
        trace_id: Some(format!("{ts_ns:032x}")),
        span_id: Some(format!("{n:016x}")),
        service_name: format!("svc-{}", n % SERVICES),
        log_attrs: attrs(&[("order.id", "o-1")]),
        resource_attrs: attrs(&[("service.version", "1.4.2")]),
        event_name: None,
        scope_attrs: attrs(&[("otel.scope.name", "orders")]),
    }
}

fn sum(n: usize, ts_ns: i64) -> MetricSumRow {
    MetricSumRow {
        ts_ns,
        metric_name: format!("http.server.requests.{n}"),
        value: 3.0,
        attrs: attrs(&[("http.route", "/api/orders")]),
        resource_attrs: attrs(&[("service.name", "svc-0")]),
        ..Default::default()
    }
}

fn gauge(n: usize, ts_ns: i64) -> MetricGaugeRow {
    MetricGaugeRow {
        ts_ns,
        metric_name: format!("process.memory.{n}"),
        value: 0.5,
        attrs: attrs(&[("host.name", "h-0")]),
        resource_attrs: attrs(&[("service.name", "svc-0")]),
        ..Default::default()
    }
}

fn histogram(n: usize, ts_ns: i64) -> MetricHistogramRow {
    MetricHistogramRow {
        ts_ns,
        metric_name: format!("http.server.duration.{n}"),
        count: 10,
        sum: 42.0,
        min: Some(1.0),
        max: Some(9.0),
        bucket_counts: vec![2, 5, 3],
        explicit_bounds: vec![2.5, 5.0],
        attrs: attrs(&[("http.route", "/api/orders")]),
        resource_attrs: attrs(&[("service.name", "svc-0")]),
        ..Default::default()
    }
}

fn host(n: usize, round: usize, ts_ns: i64) -> EntityEventRow {
    // One host of the round reports a new state; the others only report in.
    let load = if n == round % HOSTS { round } else { 0 };
    EntityEventRow {
        kind: EntityEventKind::State,
        ts_ns,
        received_at_ns: ts_ns,
        entity_type: "host".into(),
        entity_id: vec![("host.id".into(), format!("h-{n}"))],
        description: json!({"host.name": format!("h-{n}"), "os.type": "linux", "load": load}),
        relationships: json!([]),
        interval_s: Some(60),
        delete_reason: None,
        wire_form: WireForm::Spec,
        observer: "token:default".into(),
        schema_url: None,
        environment: "prod".into(),
    }
}

fn round(number: usize, rows: usize, start_ns: i64) -> Round {
    let at = |n: usize| {
        let offset = i64::try_from(number * rows + n).unwrap_or(i64::MAX);
        start_ns.saturating_add(offset.saturating_mul(1_000_000))
    };
    let metrics = rows / 2;
    Round {
        spans: (0..rows).map(|n| span(n, at(n))).collect(),
        logs: (0..rows).map(|n| log(n, at(n))).collect(),
        sums: (0..metrics).map(|n| sum(n, at(n))).collect(),
        gauges: (0..metrics).map(|n| gauge(n, at(n))).collect(),
        histograms: (0..metrics / 4).map(|n| histogram(n, at(n))).collect(),
        entity_logs: (0..HOSTS).map(|n| log(n, at(n))).collect(),
        entities: (0..HOSTS).map(|n| host(n, number, at(n))).collect(),
    }
}

/// The time each kind of batch took, summed over the rounds.
#[derive(Default)]
struct Times {
    spans: Duration,
    logs: Duration,
    metrics: Duration,
    entities: Duration,
}

impl Times {
    fn total(&self) -> Duration {
        self.spans + self.logs + self.metrics + self.entities
    }
}

fn timed(spent: &mut Duration, store: impl FnOnce()) {
    let started = Instant::now();
    store();
    *spent += started.elapsed();
}

/// Store the four batches of `round` as the ingest writer task does.
fn store_round(writer: &Writer, limits: &EntityLimits, round: &Round, times: &mut Times) {
    timed(&mut times.spans, || {
        writer
            .insert_spans(&round.spans)
            .expect("the spans are stored");
    });
    timed(&mut times.logs, || {
        writer
            .insert_logs(&round.logs)
            .expect("the logs are stored");
    });
    timed(&mut times.metrics, || {
        writer
            .insert_metrics(&round.sums, &round.gauges, &round.histograms)
            .expect("the metric points are stored");
    });
    timed(&mut times.entities, || {
        writer
            .insert_logs_and_entity_events(&round.entity_logs, &round.entities, limits)
            .expect("the entity events are stored");
        // The ingest writer task counts the table after each such batch.
        writer
            .entity_version_count()
            .expect("the entity rows are counted");
    });
}

fn per_batch(spent: Duration, batches: usize) -> f64 {
    spent.as_secs_f64() * 1e3 / f64::from(u32::try_from(batches).unwrap_or(u32::MAX))
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg").map_or_else(
        |_| "unknown".to_string(),
        |text| {
            text.split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        },
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let directory = args.next().expect("a directory for the lake");
    let rounds: usize = args.next().map_or(500, |n| n.parse().expect("rounds"));
    let rows: usize = args.next().map_or(32, |n| n.parse().expect("rows"));
    let store =
        Store::open(&std::path::Path::new(&directory).join("cost.duckdb")).expect("the lake opens");
    let writer = store.writer().expect("the writer opens");
    let limits = EntityLimits::default();
    let start_ns = now_ns() - 3_600_000_000_000;

    println!(
        "shape: {rows} spans of {SERVICES} services, {rows} logs, {m} sums and {m} gauges \
         and {h} histograms, {HOSTS} logs with {HOSTS} entity events",
        m = rows / 2,
        h = rows / 8
    );
    println!("load before: {}", load_average());
    let mut warm = Times::default();
    for number in 0..WARM_UP {
        store_round(&writer, &limits, &round(number, rows, start_ns), &mut warm);
    }
    let made: Vec<Round> = (WARM_UP..WARM_UP + rounds)
        .map(|number| round(number, rows, start_ns))
        .collect();
    let mut times = Times::default();
    for each in &made {
        store_round(&writer, &limits, each, &mut times);
    }
    println!("load after: {}", load_average());

    let batches = rounds * 4;
    let total = times.total();
    println!(
        "{batches} batches in {:.3} s: {:.1} batches/s, {:.3} ms per batch",
        total.as_secs_f64(),
        f64::from(u32::try_from(batches).unwrap_or(u32::MAX)) / total.as_secs_f64(),
        per_batch(total, batches)
    );
    for (kind, spent) in [
        ("spans", times.spans),
        ("logs", times.logs),
        ("metrics", times.metrics),
        ("logs and entities", times.entities),
    ] {
        println!("{kind}: {:.3} ms per batch", per_batch(spent, rounds));
    }
}
