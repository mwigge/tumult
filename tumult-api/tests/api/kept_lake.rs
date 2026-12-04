//! A lake for the kept answers of the readers whose filters a request
//! chooses: traces, logs, runs, events, metrics and the overview. Each
//! reader asks it a fixed set of requests over HTTP and keeps the answers
//! in a file of `tests/golden`. A change to how a reader builds its
//! statement must keep every answer as it is.
//!
//! Every time of the telemetry is counted from an anchor: the start of the
//! hour before the last one. The rows of the last day lie in the hour
//! after the anchor, so a bucket of five minutes, an hour or a day holds
//! the same rows whenever the test runs. A kept answer shows a time as its
//! distance from the anchor. The daemon runs and their audit trail have
//! fixed times.

use std::path::Path;

use crate::common::*;
use serde_json::{json, Value};
use tumult_lake::{LogRow, MetricGaugeRow, MetricHistogramRow, MetricSumRow, SpanRow};

pub const HOUR: i64 = 3_600 * NS;
pub const DAY: i64 = 24 * HOUR;

/// The first time of the daemon runs and their audit trail.
pub const T0: i64 = 1_774_900_000_000_000_000;

/// The start of the hour before the last one at `now`.
pub fn anchor_of(now: i64) -> i64 {
    (now / HOUR) * HOUR - HOUR
}

/// A span of the trace `trace` at `at`, that lasted `dur_ms`.
fn span(trace: &str, id: &str, name: &str, service: &str, at: i64, dur_ms: i64) -> SpanRow {
    SpanRow {
        ts_ns: at,
        trace_id: trace.into(),
        span_id: id.into(),
        parent_span_id: None,
        span_name: name.into(),
        span_kind: "Internal".into(),
        duration_ns: dur_ms * 1_000_000,
        status_code: "Unset".into(),
        status_message: String::new(),
        service_name: service.into(),
        service_version: None,
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: None,
        target_technology: None,
        target_environment: None,
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    }
}

/// What a run of the lake is: its id, name, target and environment.
struct Run {
    id: &'static str,
    name: &'static str,
    target: &'static str,
    env: &'static str,
}

/// The root span of `run`, started at `at`, that lasted `dur_ms` and took
/// `recovery_s` to recover.
fn root(run: &Run, at: i64, dur_ms: i64, recovery_s: f64) -> SpanRow {
    SpanRow {
        experiment_id: Some(run.id.into()),
        experiment_name: Some(run.name.into()),
        target_system: Some(run.target.into()),
        target_technology: Some("postgresql".into()),
        target_environment: Some(run.env.into()),
        recovery_time_s: Some(recovery_s),
        hypothesis_met: Some(true),
        ..span(
            &format!("trace-{}", run.id),
            &format!("{}-root", run.id),
            "resilience.experiment",
            "tumult",
            at,
            dur_ms,
        )
    }
}

/// A step `name` of `run` under the span `parent`, that injected `fault`
/// with the plugin `plugin`.
fn step(run: &Run, id: &str, parent: &str, fault: &str, plugin: &str, at: i64) -> SpanRow {
    SpanRow {
        parent_span_id: Some(parent.into()),
        fault_type: Some(fault.into()),
        plugin_name: Some(plugin.into()),
        ..span(
            &format!("trace-{}", run.id),
            id,
            "resilience.action",
            "tumult",
            at,
            1_000,
        )
    }
}

/// The completion log of `run`, which ended with `status` at `at`.
fn completed(run: &Run, status: &str, at: i64) -> LogRow {
    LogRow {
        ts_ns: at,
        severity_text: "INFO".into(),
        body: "experiment.completed".into(),
        trace_id: Some(format!("trace-{}", run.id)),
        service_name: "tumult".into(),
        log_attrs: vec![
            ("experiment_id".into(), run.id.into()),
            ("status".into(), status.into()),
            ("duration_ms".into(), "4200".into()),
            ("deviations".into(), "0".into()),
        ],
        ..LogRow::default()
    }
}

/// A log of an app.
fn app_log(at: i64, severity: &str, service: &str, body: &str, trace: Option<&str>) -> LogRow {
    LogRow {
        ts_ns: at,
        severity_text: severity.into(),
        body: body.into(),
        trace_id: trace.map(Into::into),
        service_name: service.into(),
        ..LogRow::default()
    }
}

/// A point of a counter.
fn count(metric: &str, experiment: Option<&str>, value: f64, at: i64) -> MetricSumRow {
    MetricSumRow {
        ts_ns: at,
        metric_name: metric.into(),
        value,
        experiment_name: experiment.map(Into::into),
        ..MetricSumRow::default()
    }
}

/// The attributes `route` of a point.
fn route(route: &str) -> Vec<(String, String)> {
    vec![("route".into(), route.into())]
}

/// The spans of the runs and of two apps, with the anchor `a`.
fn spans(a: i64) -> Vec<SpanRow> {
    let pass = Run {
        id: "exp-pass",
        name: "pg-failover",
        target: "database",
        env: "demo",
    };
    let fail = Run {
        id: "exp-fail",
        name: "cache-stampede",
        target: "cache",
        env: "demo",
    };
    let prod = Run {
        id: "exp-prod",
        name: "pg-failover",
        target: "database",
        env: "prod",
    };
    let odd = Run {
        id: "exp-odd",
        name: "o'neil_50%",
        target: "o'hare",
        env: "prod",
    };
    let old = Run {
        id: "exp-old",
        name: "dns-outage",
        target: "dns",
        env: "staging",
    };
    let prev = Run {
        id: "exp-prev",
        name: "pg-failover",
        target: "database",
        env: "demo",
    };
    let s = |offset_s: i64| a + offset_s * NS;
    let mut rollback = span(
        "trace-exp-fail",
        "exp-fail-rollback",
        "resilience.rollback",
        "tumult",
        s(605),
        2_000,
    );
    rollback.parent_span_id = Some("exp-fail-root".into());
    let mut failed_step = step(
        &fail,
        "exp-fail-a1",
        "exp-fail-root",
        "network",
        "netem",
        s(601),
    );
    failed_step.status_code = "Error".into();
    failed_step.fault_subtype = Some("latency".into());
    let mut probe = step(
        &pass,
        "exp-pass-p1",
        "exp-pass-root",
        "observation",
        "http",
        s(62),
    );
    probe.span_name = "resilience.probe".into();

    let mut checkout = span(
        "trace-checkout",
        "co-1",
        "GET /orders",
        "checkout",
        s(120),
        4_500,
    );
    checkout.span_kind = "Server".into();
    checkout.span_attrs = vec![("http.method".into(), "GET".into())];
    checkout.resource_attrs = vec![("k8s.pod.name".into(), "api-0".into())];
    let mut query = span(
        "trace-checkout",
        "co-2",
        "SELECT orders",
        "postgres",
        s(121),
        1_000,
    );
    query.parent_span_id = Some("co-1".into());
    query.status_code = "Error".into();
    let mut charge = span("trace-pay", "pay-1", "charge", "payments", s(300), 9_000);
    charge.parent_span_id = Some("gone".into());
    charge.span_attrs = vec![("http.method".into(), "POST".into())];
    let mut ledger = span(
        "trace-pay",
        "pay-2",
        "ledger write",
        "ledger",
        s(301),
        2_000,
    );
    ledger.parent_span_id = Some("pay-1".into());
    let health = span(
        "trace-health",
        "hl-1",
        "GET /health",
        "checkout",
        a - 3 * DAY + 30 * NS,
        200,
    );

    vec![
        root(&pass, s(60), 5_000, 12.0),
        step(
            &pass,
            "exp-pass-a1",
            "exp-pass-root",
            "injection",
            "process",
            s(61),
        ),
        probe,
        root(&fail, s(600), 8_000, 30.0),
        failed_step,
        rollback,
        step(
            &fail,
            "exp-fail-r1",
            "exp-fail-rollback",
            "injection",
            "netem",
            s(606),
        ),
        root(&prod, s(1_200), 3_000, 20.0),
        step(
            &prod,
            "exp-prod-a1",
            "exp-prod-root",
            "injection",
            "kubernetes",
            s(1_201),
        ),
        root(&odd, s(1_800), 2_000, 5.0),
        step(
            &odd,
            "exp-odd-a1",
            "exp-odd-root",
            "injection",
            "process",
            s(1_801),
        ),
        root(&old, a - 3 * DAY, 6_000, 40.0),
        root(&prev, a - DAY, 5_000, 18.0),
        checkout,
        query,
        charge,
        ledger,
        health,
    ]
}

/// The logs of the runs and of the apps, with the anchor `a`.
fn logs(a: i64) -> Vec<LogRow> {
    let run = |id: &'static str| Run {
        id,
        name: "",
        target: "",
        env: "",
    };
    let s = |offset_s: i64| a + offset_s * NS;
    let mut checkout = app_log(
        s(125),
        "ERROR",
        "checkout",
        "timeout after 50% of budget",
        Some("trace-checkout"),
    );
    checkout.log_attrs = vec![("http.route".into(), "/orders".into())];
    checkout.resource_attrs = vec![("k8s.pod.name".into(), "api-0".into())];
    let mut charge = app_log(s(400), "INFO", "payments", "charge ok", Some("trace-pay"));
    charge.log_attrs = vec![("http.route".into(), "/charge".into())];
    let mut probe = app_log(
        s(605),
        "ERROR",
        "tumult",
        "probe failed: timeout",
        Some("trace-exp-fail"),
    );
    probe.log_attrs = vec![("experiment_id".into(), "exp-fail".into())];
    let mut step = app_log(s(1_801), "INFO", "tumult", "step done", None);
    step.log_attrs = vec![("experiment_id".into(), "exp-odd".into())];
    vec![
        completed(&run("exp-pass"), "Completed", s(65)),
        completed(&run("exp-fail"), "Deviated", s(608)),
        completed(&run("exp-odd"), "failed", s(1_802)),
        completed(&run("exp-old"), "Completed", a - 3 * DAY + 6 * NS),
        completed(&run("exp-prev"), "Deviated", a - DAY + 5 * NS),
        checkout,
        app_log(s(130), "WARN", "chaos-agent", "target o'neil_db slow", None),
        charge,
        probe,
        app_log(s(900), "error", "checkout", "lower case error", None),
        step,
        app_log(
            a - 3 * DAY + 10 * NS,
            "ERROR",
            "checkout",
            "old timeout",
            Some("trace-health"),
        ),
    ]
}

/// The metric points, with the anchor `a`.
fn metric_sums(a: i64) -> Vec<MetricSumRow> {
    let s = |offset_s: i64| a + offset_s * NS;
    let total = "tumult.experiments.total";
    let deviations = "tumult.hypothesis.deviations.total";
    let requests = |value: f64, at: i64, path: &str, experiment: Option<&str>| MetricSumRow {
        attrs: route(path),
        ..count("demo.requests", experiment, value, at)
    };
    vec![
        count(total, Some("pg-failover"), 1.0, s(65)),
        count(total, Some("cache-stampede"), 1.0, s(608)),
        count(total, Some("o'neil_50%"), 1.0, s(1_802)),
        count(total, Some("pg-failover"), 1.0, a - DAY + 5 * NS),
        count(total, Some("dns-outage"), 1.0, a - 3 * DAY + 6 * NS),
        count(deviations, Some("cache-stampede"), 1.0, s(608)),
        count(deviations, Some("pg-failover"), 1.0, a - DAY + 5 * NS),
        requests(10.0, s(100), "/api", None),
        requests(20.0, s(400), "/web", None),
        requests(5.0, s(1_500), "/api", None),
        requests(3.0, s(700), "/api", Some("pg-failover")),
        requests(7.0, a - 3 * DAY, "/api", None),
    ]
}

/// The gauges and the histograms, with the anchor `a`.
fn other_metrics(a: i64) -> (Vec<MetricGaugeRow>, Vec<MetricHistogramRow>) {
    let s = |offset_s: i64| a + offset_s * NS;
    let gauge = |value: f64, at: i64, host: &str| MetricGaugeRow {
        ts_ns: at,
        metric_name: "demo.cpu.usage".into(),
        value,
        attrs: vec![("host".into(), host.into())],
        ..MetricGaugeRow::default()
    };
    let latency =
        |at: i64, count: u64, sum: f64, buckets: Vec<i64>, path: &str| MetricHistogramRow {
            ts_ns: at,
            metric_name: "demo.latency".into(),
            count,
            sum,
            bucket_counts: buckets,
            explicit_bounds: vec![100.0, 200.0],
            experiment_name: Some("cache-stampede".into()),
            attrs: route(path),
            ..MetricHistogramRow::default()
        };
    (
        vec![
            gauge(0.5, s(300), "a"),
            gauge(0.7, s(900), "b"),
            gauge(0.1, a - 3 * DAY, "a"),
        ],
        vec![
            latency(s(400), 4, 600.0, vec![1, 2, 1], "/api"),
            latency(s(1_000), 2, 100.0, vec![2, 0, 0], "/web"),
        ],
    )
}

/// The definitions, the daemon runs, the approval request of one and the
/// audit trail, at fixed times. Their environments come from each place
/// the rule of the lake reads: the approval request, the context of the
/// request, the parameters of a GameDay, the telemetry, and none.
fn run_rows() -> Vec<String> {
    let t = |offset_s: i64| T0 + offset_s * NS;
    let mut sql = vec![
        "INSERT INTO run_registry (id, name, definition_toon, content_hash, registered_at_ns, kind) \
         VALUES ('reg-a', 'pg failover drill', 'title: a', 'h-a', 1, NULL), \
         ('reg-b', 'cache drill', 'title: b', 'h-b', 2, NULL), \
         ('reg-gd', 'gameday one', '{}', 'h-gd', 3, 'gameday')"
            .to_string(),
    ];
    let runs = [
        ("run-1", "reg-a", "passed", "NULL", "'exp-pass'", "NULL", 1),
        ("run-2", "reg-a", "failed", "NULL", "'exp-prod'", "NULL", 2),
        (
            "run-3",
            "reg-b",
            "pending_approval",
            "NULL",
            "NULL",
            "NULL",
            3,
        ),
        ("run-4", "reg-b", "aborted", "NULL", "NULL", "NULL", 4),
        (
            "run-gd",
            "reg-gd",
            "passed",
            "'{\"env\":\"staging\"}'",
            "NULL",
            "NULL",
            5,
        ),
        (
            "run-5",
            "reg-a",
            "deviated",
            "NULL",
            "'exp-odd'",
            "'run-gd'",
            6,
        ),
        ("run-6", "reg-a", "passed", "NULL", "NULL", "'run-gd'", 7),
        ("run-7", "reg-gone", "expired", "NULL", "NULL", "NULL", 8),
    ];
    for (id, registry, state, params, experiment, gameday, offset) in runs {
        sql.push(format!(
            "INSERT INTO runs (id, registry_id, state, params_json, experiment_id, \
             queued_at_ns, gameday_id) VALUES ('{id}', '{registry}', '{state}', {params}, \
             {experiment}, {}, {gameday})",
            t(offset)
        ));
    }
    sql.push(format!(
        "INSERT INTO approval_requests (run_id, tier, pin_hash, env, quorum_required, \
         requested_by, requested_at_ns, expires_at_ns) \
         VALUES ('run-3', 'T2', 'pin', 'prod', 2, 'alice', {}, 4000000000000000000)",
        t(3)
    ));
    let audit = [
        ("run-1", 10, "enqueued", None),
        ("run-1", 11, "started", Some("exp-pass")),
        ("run-1", 12, "passed", None),
        ("run-2", 20, "enqueued", None),
        ("run-2", 21, "started", Some("exp-prod")),
        ("run-2", 22, "failed", Some("probe failed")),
        ("run-3", 30, "requested", None),
        ("run-4", 40, "requested_context", Some("{\"env\":\"dev\"}")),
        ("run-4", 41, "aborted", None),
        ("run-gd", 50, "enqueued", None),
        ("run-5", 60, "started", Some("exp-odd")),
        ("run-6", 70, "started", None),
        ("run-7", 80, "expired", Some("approval TTL lapsed")),
    ];
    for (run, offset, event, detail) in audit {
        let detail = detail.map_or_else(|| "NULL".to_string(), |d| format!("'{d}'"));
        sql.push(format!(
            "INSERT INTO run_audit (run_id, at_ns, event, detail, actor, prev_hash, new_hash) \
             VALUES ('{run}', {}, '{event}', {detail}, 'alice', NULL, 'hash-{run}-{offset}')",
            t(offset)
        ));
    }
    sql
}

/// The tables this lake fills, emptied first of what the server seeded.
const TABLES: [&str; 9] = [
    "spans",
    "logs",
    "metric_sums",
    "metric_gauges",
    "metric_histograms",
    "run_audit",
    "approval_requests",
    "runs",
    "run_registry",
];

/// A server on the lake of this file, its anchor, and two tokens: one of a
/// viewer of every environment, one of a viewer of `prod` only.
pub struct KeptLake {
    pub srv: TestServer,
    pub anchor: i64,
    pub every_env: String,
    pub prod: String,
}

impl KeptLake {
    pub async fn start() -> Self {
        let anchor = anchor_of(now_ns());
        let srv = spawn_server().await;
        let (gauges, histograms) = other_metrics(anchor);
        let (spans, logs, sums, runs) =
            (spans(anchor), logs(anchor), metric_sums(anchor), run_rows());
        exec_write(&srv, move |w| {
            for table in TABLES {
                w.execute(&format!("DELETE FROM {table}"), ())
                    .map_err(|e| e.to_string())?;
            }
            w.insert_spans(&spans).map_err(|e| e.to_string())?;
            w.insert_logs(&logs).map_err(|e| e.to_string())?;
            w.insert_metric_sums(&sums).map_err(|e| e.to_string())?;
            w.insert_metric_gauges(&gauges).map_err(|e| e.to_string())?;
            w.insert_metric_histograms(&histograms)
                .map_err(|e| e.to_string())?;
            for sql in &runs {
                w.execute(sql, ()).map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .await;
        let every_env = add_scoped_token(&srv, "viewer", "viewer", &[]).await;
        let prod = add_scoped_token(&srv, "prod-viewer", "viewer", &["prod"]).await;
        Self {
            srv,
            anchor,
            every_env,
            prod,
        }
    }

    /// The answers of `path` to each of `requests`, first as a viewer of
    /// every environment, then of `scoped` as a viewer of `prod`. Each body
    /// goes through `show` first.
    pub async fn answers(
        &self,
        path: &str,
        requests: &[&str],
        scoped: &[&str],
        show: impl Fn(&str, Value) -> Value,
    ) -> Vec<Value> {
        let mut answers = Vec::new();
        for (token, scopes, list) in [
            (&self.every_env, json!([]), requests),
            (&self.prod, json!(["prod"]), scoped),
        ] {
            for query in list {
                let (status, body) =
                    get_auth(&self.srv.base, &format!("{path}?{query}"), token).await;
                answers.push(json!({
                    "request": query,
                    "scopes": scopes,
                    "status": status,
                    "body": show(query, body),
                }));
            }
        }
        answers
    }

    /// The time `ns` as its distance from the anchor.
    pub fn at(&self, ns: i64) -> String {
        let offset = ns - self.anchor;
        if offset % NS == 0 {
            return format!("anchor {:+}s", offset / NS);
        }
        format!("anchor {offset:+}ns")
    }

    /// The start `ts_s` of a bucket `width_s` seconds wide, in epoch
    /// seconds, as the number of buckets from the one that holds the anchor.
    pub fn bucket(&self, ts_s: i64, width_s: i64) -> String {
        let first = (self.anchor / NS).div_euclid(width_s) * width_s;
        if (ts_s - first) % width_s != 0 {
            return format!("not the start of a bucket: {ts_s}");
        }
        format!("bucket of anchor {:+}", (ts_s - first) / width_s)
    }

    /// `body` with each time of the keys `keys`, at any depth, shown by
    /// [`Self::at`].
    pub fn times(&self, mut body: Value, keys: &[&str]) -> Value {
        visit(&mut body, &mut |key, value| {
            if keys.contains(&key) {
                if let Some(ns) = value.as_i64() {
                    *value = json!(self.at(ns));
                }
            }
        });
        body
    }

    /// `body` with each bucket start of the keys `keys`, at any depth,
    /// shown by [`Self::bucket`] for buckets `width_s` seconds wide.
    pub fn buckets(&self, mut body: Value, keys: &[&str], width_s: i64) -> Value {
        visit(&mut body, &mut |key, value| {
            if keys.contains(&key) {
                if let Some(ts) = value.as_i64() {
                    *value = json!(self.bucket(ts, width_s));
                }
            }
        });
        body
    }
}

/// Call `f` on every value of an object in `value`, at any depth, with its
/// key.
fn visit(value: &mut Value, f: &mut impl FnMut(&str, &mut Value)) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map.iter_mut() {
                f(key, inner);
                visit(inner, f);
            }
        }
        Value::Array(items) => {
            for inner in items {
                visit(inner, f);
            }
        }
        _ => {}
    }
}

/// The width in seconds of the bucket `interval` of a request. A request
/// that names none has the bucket of its range: a day for a week or more,
/// an hour for the day of a request with no range.
pub fn interval_s(query: &str) -> i64 {
    let value = |key: &str| query.split('&').find_map(|pair| pair.strip_prefix(key));
    let own = match value("range=") {
        Some("7d" | "14d" | "30d") => "1d",
        _ => "1h",
    };
    match value("interval=").unwrap_or(own) {
        "5m" => 300,
        "1d" => 86_400,
        _ => 3_600,
    }
}

/// Assert that `answers` are the ones kept in `tests/golden/<file>`.
pub fn assert_answers_kept(file: &str, answers: &[Value]) {
    let text = serde_json::to_string_pretty(answers).unwrap() + "\n";
    let kept = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(file);
    tumult_test_utils::assert_kept(&kept, &text);
}
