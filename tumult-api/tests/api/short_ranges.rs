//! The short ranges `15m`, `1h` and `6h` over HTTP on a real lake: what
//! falls inside them, the window before them, the buckets of their charts
//! and the answer to a range the API does not take.

use crate::common::*;
use serde_json::Value;
use tumult_lake::{LogRow, SpanRow};

/// Every range the API takes, shortest first, as a refusal names them.
const ACCEPTED: &str = "15m|1h|6h|24h|7d|14d|30d";

/// The service of the spans and logs of these tests, so that the rows the
/// harness seeds do not count.
const SERVICE: &str = "quarter-hour";

/// The environment of the runs of these tests.
const ENV: &str = "quarter-hour";

/// A root span of [`SERVICE`] in the trace `trace`, `age_s` seconds ago.
fn root(trace: &str, age_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - age_s * NS,
        trace_id: format!("trace-{trace}"),
        span_id: format!("span-{trace}"),
        span_name: "GET /orders".into(),
        span_kind: "Server".into(),
        duration_ns: NS / 10,
        status_code: "Ok".into(),
        service_name: SERVICE.into(),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// The root span of the run `id` in [`ENV`], at `ts_ns`.
fn run(id: &str, ts_ns: i64) -> SpanRow {
    SpanRow {
        ts_ns,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}"),
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: NS,
        status_code: "Unset".into(),
        service_name: "tumult".into(),
        experiment_id: Some(id.into()),
        experiment_name: Some(id.into()),
        target_system: Some("orders".into()),
        target_environment: Some(ENV.into()),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// A log of [`SERVICE`] with the body `body`, `age_s` seconds ago.
fn log(body: &str, age_s: i64) -> LogRow {
    LogRow {
        ts_ns: now_ns() - age_s * NS,
        severity_text: "INFO".into(),
        body: body.into(),
        service_name: SERVICE.into(),
        ..LogRow::default()
    }
}

async fn insert_spans(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

async fn insert_logs(srv: &TestServer, rows: Vec<LogRow>) {
    exec_write(srv, move |w| {
        w.insert_logs(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// The values of `key` in the rows under `list` of `body`, sorted.
fn sorted(body: &Value, list: &str, key: &str) -> Vec<String> {
    let mut values: Vec<String> = body[list]
        .as_array()
        .unwrap_or_else(|| panic!("{body}"))
        .iter()
        .filter_map(|row| row[key].as_str().map(str::to_string))
        .collect();
    values.sort();
    values
}

/// The ids of the traces of [`SERVICE`] in `range`.
async fn traces_in(srv: &TestServer, range: &str) -> Vec<String> {
    let path = format!("/api/traces?range={range}&service={SERVICE}");
    let (status, body) = get(&srv.base, &path).await;
    assert_eq!(status, 200, "{path}: {body}");
    sorted(&body, "traces", "trace_id")
}

/// The bodies of the logs of [`SERVICE`] in `range`.
async fn logs_in(srv: &TestServer, range: &str) -> Vec<String> {
    let path = format!("/api/logs?range={range}&service={SERVICE}");
    let (status, body) = get(&srv.base, &path).await;
    assert_eq!(status, 200, "{path}: {body}");
    sorted(&body, "logs", "body")
}

/// The card `name` of an answer of `/api/overview`.
fn card<'a>(overview: &'a Value, name: &str) -> &'a Value {
    overview["kpis"]
        .as_array()
        .unwrap_or_else(|| panic!("{overview}"))
        .iter()
        .find(|kpi| kpi["name"] == name)
        .unwrap_or_else(|| panic!("no card {name}: {overview}"))
}

#[tokio::test]
async fn a_span_ten_minutes_old_is_in_the_last_fifteen_minutes_and_one_twenty_minutes_old_is_not() {
    let srv = spawn_server().await;
    insert_spans(
        &srv,
        vec![root("ten-minutes", 600), root("twenty-minutes", 1_200)],
    )
    .await;

    let quarter = traces_in(&srv, "15m").await;
    let hour = traces_in(&srv, "1h").await;
    let (status, durations) = get(&srv.base, "/api/traces/durations?range=15m").await;

    assert_eq!(quarter, ["trace-ten-minutes"]);
    assert_eq!(hour, ["trace-ten-minutes", "trace-twenty-minutes"]);
    assert_eq!(status, 200, "{durations}");
    let points = sorted(&durations, "points", "trace_id");
    assert!(
        points.contains(&"trace-ten-minutes".to_string()),
        "{durations}"
    );
    assert!(
        !points.contains(&"trace-twenty-minutes".to_string()),
        "{durations}"
    );
}

#[tokio::test]
async fn a_log_ten_minutes_old_is_in_the_last_fifteen_minutes_and_one_twenty_minutes_old_is_not() {
    let srv = spawn_server().await;
    insert_logs(
        &srv,
        vec![
            log("ten minutes ago", 600),
            log("twenty minutes ago", 1_200),
            log("two hours ago", 7_200),
        ],
    )
    .await;

    let quarter = logs_in(&srv, "15m").await;
    let hour = logs_in(&srv, "1h").await;
    let six_hours = logs_in(&srv, "6h").await;

    assert_eq!(quarter, ["ten minutes ago"]);
    assert_eq!(hour, ["ten minutes ago", "twenty minutes ago"]);
    assert_eq!(
        six_hours,
        ["ten minutes ago", "twenty minutes ago", "two hours ago"]
    );
}

#[tokio::test]
async fn the_window_before_fifteen_minutes_is_the_fifteen_minutes_before_it() {
    let srv = spawn_server().await;
    // The start of a bucket of 15 s, ten minutes ago: two runs in it and
    // one in the bucket half a minute later, in the last fifteen minutes.
    let start_s = (now_ns() / NS - 600) / 15 * 15;
    let at = |offset_s: i64| (start_s + offset_s) * NS;
    let ago = |age_s: i64| now_ns() - age_s * NS;
    insert_spans(
        &srv,
        vec![
            run("now-1", at(1)),
            run("now-2", at(6)),
            run("now-3", at(31)),
            run("before-1", ago(1_000)),
            run("before-2", ago(1_200)),
            run("before-3", ago(1_500)),
            run("before-4", ago(1_700)),
            run("an-hour-ago", ago(2_400)),
        ],
    )
    .await;
    let token = add_scoped_token(&srv, "quarter", "viewer", &[ENV]).await;

    let (status, body) = get_auth(&srv.base, "/api/overview?range=15m", &token).await;

    assert_eq!(status, 200, "{body}");
    let runs = card(&body, "experiments");
    assert_eq!(runs["value"], 3.0, "{body}");
    assert_eq!(
        runs["delta"], -1.0,
        "four runs in the fifteen minutes before: {body}"
    );
    assert_eq!(
        runs["spark"],
        serde_json::json!([{"ts": start_s, "v": 2.0}, {"ts": start_s + 30, "v": 1.0}]),
        "the sparkline of fifteen minutes is cut into buckets of 15 s: {body}"
    );
}

#[tokio::test]
async fn a_bucketed_read_with_no_interval_takes_the_bucket_of_its_range() {
    let srv = spawn_server().await;
    insert_logs(&srv, vec![log("ten minutes ago", 600)]).await;
    let reads = [
        format!("/api/logs/volume?service={SERVICE}&"),
        "/api/timeseries?metric=experiment_count&".to_string(),
        "/api/metrics/query?name=demo.requests&".to_string(),
    ];
    let buckets = [
        ("15m", "15s", 15),
        ("1h", "1m", 60),
        ("6h", "5m", 300),
        ("24h", "1h", 3_600),
        ("7d", "1d", 86_400),
        ("14d", "1d", 86_400),
        ("30d", "1d", 86_400),
    ];

    for read in &reads {
        for (range, interval, _) in buckets {
            let path = format!("{read}range={range}");
            let (status, body) = get(&srv.base, &path).await;
            assert_eq!(status, 200, "{path}: {body}");
            assert_eq!(body["interval"], interval, "{path}: {body}");
        }
    }
    for (range, interval, width_s) in buckets {
        let path = format!("/api/logs/volume?service={SERVICE}&range={range}");
        let (_, body) = get(&srv.base, &path).await;
        assert_eq!(body["bucket_s"], width_s, "{path}: {body}");
        let named = format!("{path}&interval={interval}");
        let (status, body) = get(&srv.base, &named).await;
        assert_eq!(status, 200, "{named}: {body}");
        assert_eq!(body["bucket_s"], width_s, "{named}: {body}");
    }
    let (_, kept) = get(&srv.base, "/api/logs/volume?range=7d&interval=1h").await;
    assert_eq!(kept["bucket_s"], 3_600, "a named interval is kept: {kept}");
}

#[tokio::test]
async fn every_ranged_endpoint_takes_the_short_ranges_and_names_them_when_it_refuses_one() {
    let srv = spawn_server().await;
    let ranged = [
        "/api/experiments?",
        "/api/overview?",
        "/api/traces?",
        "/api/traces/durations?",
        "/api/logs?",
        "/api/logs/volume?",
        "/api/timeseries?metric=experiment_count&",
        "/api/metrics/query?name=demo.requests&",
        "/api/scores?",
        "/api/scores/tree?",
        "/api/starmap?",
        "/api/topology?",
        "/api/entities?",
    ];

    for path in ranged {
        for range in ["15m", "1h", "6h"] {
            let (status, body) = get(&srv.base, &format!("{path}range={range}")).await;
            assert_eq!(status, 200, "{path}range={range}: {body}");
        }
        let (status, body) = get(&srv.base, &format!("{path}range=5m")).await;
        assert_eq!(status, 400, "{path}: {body}");
        assert_eq!(
            body["error"],
            format!("invalid range \"5m\"; expected {ACCEPTED}"),
            "{path}"
        );
    }
    let (status, body) = get(&srv.base, "/api/otel/conformance?range=15m").await;
    assert_eq!(status, 200, "{body}");
    let (status, _, text) = get_with(&srv.base, "/api/topology/suggest?range=15m", &[]).await;
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("the calls of the last 15m"), "{text}");
}

#[tokio::test]
async fn an_interval_the_api_does_not_take_is_refused_with_every_interval_it_takes() {
    let srv = spawn_server().await;

    for path in [
        "/api/logs/volume?",
        "/api/timeseries?metric=experiment_count&",
        "/api/metrics/query?name=demo.requests&",
    ] {
        let (status, body) = get(&srv.base, &format!("{path}interval=2h")).await;

        assert_eq!(status, 400, "{path}: {body}");
        assert_eq!(
            body["error"], "invalid interval \"2h\"; expected 15s|1m|5m|1h|1d",
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_report_period_the_api_does_not_take_is_refused_with_every_range_it_takes() {
    let srv = spawn_server().await;

    let resp = reqwest::Client::new()
        .post(format!("{}/api/reports/v2/generate", srv.base))
        .json(&serde_json::json!({"type": "executive-digest", "period": "5m"}))
        .send()
        .await
        .unwrap();

    assert_eq!(resp.status(), 400);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(
        body["error"],
        format!("period must be one of {ACCEPTED}"),
        "{body}"
    );
}
