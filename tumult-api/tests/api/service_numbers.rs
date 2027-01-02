//! The numbers of a service under test over HTTP: which services there are,
//! how fast one answers, what its forecast learns from, and what the readings
//! in the time of a run did against the band from before it.

use serde_json::Value;
use tumult_lake::SpanRow;

use crate::common::*;
use crate::reports_page::spawn_with_metrics_dir;

/// The number of the tests, over the last hour in steps of ten seconds.
const ANSWER_TIME: &str = "metric=service_answer_time_p95&range=1h";

/// A request to `service` in `env`, `ago_s` seconds ago.
fn request(service: &str, route: &str, env: Option<&str>, ago_s: i64, ms: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - ago_s * NS,
        trace_id: format!("t-{service}-{route}-{ago_s}"),
        span_id: format!("s-{service}-{route}-{ago_s}"),
        span_name: route.into(),
        span_kind: "Server".into(),
        duration_ns: ms * 1_000_000,
        status_code: "Ok".into(),
        service_name: service.into(),
        target_environment: env.map(str::to_owned),
        ..Default::default()
    }
}

/// A run in `env` that began `ago_s` seconds ago and took `took_s`.
fn run(id: &str, env: &str, ago_s: i64, took_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - ago_s * NS,
        trace_id: format!("t-{id}"),
        span_id: format!("s-{id}"),
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: took_s * NS,
        status_code: "Ok".into(),
        service_name: "tumult".into(),
        experiment_id: Some(id.into()),
        experiment_name: Some(format!("the test {id}")),
        target_environment: Some(env.into()),
        ..Default::default()
    }
}

/// A request to the shop each five seconds from `from_s` to `to_s` seconds
/// ago, answered in 38 to 42 ms, or in 900 ms in the time of `slow`.
fn shop(from_s: i64, to_s: i64, slow: std::ops::Range<i64>) -> Vec<SpanRow> {
    (to_s..from_s)
        .step_by(5)
        .map(|ago_s| {
            let ms = if slow.contains(&ago_s) {
                900
            } else {
                // Noise without a season: a season leaves no band.
                38 + ((ago_s * 2_654_435_761) >> 16) % 5
            };
            request("shop", "GET /orders", Some("demo"), ago_s, ms)
        })
        .collect()
}

async fn server_with(spans: Vec<SpanRow>) -> TestServer {
    let srv = spawn_server().await;
    exec_write(&srv, move |w| {
        // The runs of the seed are in the same environment and hour.
        w.execute("DELETE FROM spans", [])
            .map_err(|e| e.to_string())?;
        w.insert_spans(&spans).map_err(|e| e.to_string())
    })
    .await;
    srv
}

async fn ok(srv: &TestServer, path: &str) -> Value {
    let (status, body) = get(&srv.base, path).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

fn numbers(values: &Value) -> Vec<f64> {
    let values = values.as_array().expect("a list");
    values.iter().filter_map(Value::as_f64).collect()
}

fn names(body: &Value) -> Vec<&str> {
    let services = body["services"].as_array().expect("the services");
    services.iter().filter_map(|s| s["name"].as_str()).collect()
}

#[tokio::test]
async fn the_services_are_those_that_answered_and_nothing_of_tumult() {
    let mut own = Vec::new();
    for name in ["tumult", "tumult-mcp", "tumultd"] {
        own.push(request(name, "tools/call", Some("demo"), 200, 5));
    }
    let mut called = request("only-calls", "GET /x", Some("demo"), 200, 5);
    called.span_kind = "Client".into();
    let mut spans = vec![
        request("shop", "GET /orders", Some("demo"), 200, 5),
        request("shop", "GET /orders", Some("staging"), 210, 5),
        request("shop", "POST /orders", Some("demo"), 220, 5),
        request("shop", "POST /orders", Some("demo"), 230, 5),
        request("shop", "POST /orders", Some("staging"), 240, 5),
        request("mail", "GET /", None, 200, 5),
        called,
    ];
    spans.extend(own);
    let srv = server_with(spans).await;

    let body = ok(&srv, "/api/metrics/services?range=1h").await;

    assert_eq!(names(&body), ["mail", "shop"], "{body}");
    let shop = &body["services"][1];
    assert_eq!(shop["environments"], serde_json::json!(["demo", "staging"]));
    // The busiest route first.
    assert_eq!(
        shop["routes"],
        serde_json::json!(["POST /orders", "GET /orders"])
    );
    assert_eq!(body["services"][0]["environments"], serde_json::json!([]));
    assert!(body["notice"].is_null());
}

/// A server without the definitions says what to do. One that can not read them
/// says that it failed.
#[tokio::test]
async fn a_server_without_the_definitions_says_so_and_a_broken_one_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("metrics");
    let base = spawn_with_metrics_dir(&tmp, folder.clone()).await;

    let (status, body) = get(&base, "/api/metrics/services").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["services"], serde_json::json!([]));
    let notice = body["notice"].as_str().expect("a notice");
    assert!(notice.contains("service_*.yaml"), "{notice}");

    std::fs::write(&folder, "not a folder").unwrap();
    let (status, body) = get(&base, "/api/metrics/services").await;
    assert_eq!(status, 500, "{body}");
}

#[tokio::test]
async fn a_viewer_of_one_environment_sees_no_service_and_no_number_of_another() {
    let mut spans: Vec<SpanRow> = shop(600, 120, 0..0);
    spans.push(request(
        "shop",
        "GET /secret",
        Some("production"),
        200,
        7_000,
    ));
    spans.push(request("vault", "GET /", Some("production"), 200, 5));
    spans.push(request("nowhere", "GET /", None, 200, 5));
    let srv = server_with(spans).await;
    let token = add_scoped_token(&srv, "numbers", "viewer", &["demo"]).await;
    let ask = |path: String| {
        let (base, token) = (srv.base.clone(), token.clone());
        async move { get_auth(&base, &path, &token).await }
    };

    let (status, body) = ask("/api/metrics/services?range=1h".into()).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(names(&body), ["shop"], "{body}");
    assert_eq!(
        body["services"][0]["routes"],
        serde_json::json!(["GET /orders"])
    );
    assert_eq!(
        body["services"][0]["environments"],
        serde_json::json!(["demo"])
    );

    let (status, body) = ask(format!("/api/forecast?{ANSWER_TIME}&service=shop")).await;
    assert_eq!(status, 200, "{body}");
    let highest = numbers(&body["series"]["observed"])
        .into_iter()
        .fold(0.0, f64::max);
    assert!(
        highest < 50e6,
        "a request of production is in it: {highest}"
    );

    for path in ["forecast", "forecast/runs"] {
        let of = |service: &str, more: &str| {
            format!("/api/{path}?{ANSWER_TIME}&service={service}{more}")
        };
        let (status, body) = ask(of("shop", "&env=production")).await;
        assert_eq!(status, 403, "{path}: {body}");
    }
    // A service of another environment looks like one that is not there.
    let (status, other) = ask(format!("/api/forecast?{ANSWER_TIME}&service=vault")).await;
    let (_, none) = ask(format!("/api/forecast?{ANSWER_TIME}&service=vaul")).await;
    assert_eq!(status, 404, "{other}");
    assert_eq!(other["error"], "no requests to \"vault\" in the last 1h");
    assert_eq!(none["error"], "no requests to \"vaul\" in the last 1h");
}

#[tokio::test]
async fn the_three_numbers_of_a_service_and_of_a_route() {
    let mut spans = shop(1_800, 120, 0..0);
    for ago_s in (120..1_800).step_by(20) {
        let mut slow = request("shop", "GET /checkout", Some("demo"), ago_s, 300);
        slow.status_code = "Error".into();
        spans.push(slow);
    }
    let srv = server_with(spans).await;
    let read = |metric: &str, route: &str| {
        let path = format!("/api/forecast?metric={metric}&range=1h&horizon=0&service=shop{route}");
        let srv = &srv;
        async move { ok(srv, &path).await }
    };
    let mean = |body: &Value| {
        let read = numbers(&body["series"]["observed"]);
        read.iter().sum::<f64>() / read.len() as f64
    };

    // A request each five seconds and one each twenty: a quarter a second.
    let rate = read("service_requests_per_second", "").await;
    assert_eq!(rate["unit"], "per_second");
    assert!((mean(&rate) - 0.25).abs() < 0.02, "{}", mean(&rate));
    // Of one route, with the steps of no request in it.
    let checkout = "&route=GET%20/checkout";
    let rate = read("service_requests_per_second", checkout).await;
    assert_eq!(rate["route"], "GET /checkout");
    assert!((mean(&rate) - 0.05).abs() < 0.01, "{}", mean(&rate));

    let errors = read("service_error_share", checkout).await;
    assert_eq!(errors["unit"], "ratio");
    assert!((mean(&errors) - 1.0).abs() < 1e-9);
    let errors = read("service_error_share", "&route=GET%20/orders").await;
    assert_eq!(mean(&errors), 0.0);

    let time = read("service_answer_time_p95", checkout).await;
    assert!((mean(&time) - 300e6).abs() < 1.0);
    // The readings alone: no model was asked.
    assert!(time["forecast"].is_null() && time["provenance"].is_null());
    assert!(time["series"]["median"].is_null());
}

/// The service began twenty minutes ago and a run slowed it down at the end.
/// Its forecast goes on from the calm readings and is a band, not a line.
#[tokio::test]
async fn a_forecast_of_a_service_learns_from_the_time_without_runs() {
    let mut spans = shop(1_200, 90, 90..250);
    spans.push(run("slowed", "demo", 250, 160));
    let srv = server_with(spans).await;

    let body = ok(&srv, &format!("/api/forecast?{ANSWER_TIME}&service=shop")).await;

    assert_eq!(body["step_ns"], 10 * NS);
    assert_eq!(body["horizon"], 90, "a quarter of the hour");
    assert_eq!(body["forecast"]["insufficient_history"], false);
    assert_eq!(body["forecast"]["degenerate_band"], false, "{body}");
    let expected = numbers(&body["series"]["median"]);
    assert_eq!(expected.len(), 90);
    assert!(
        expected.iter().all(|ns| (30e6..50e6).contains(ns)),
        "the run is in the forecast: {expected:?}"
    );
    let lower = numbers(&body["series"]["bands"][0]["lower"]);
    assert!(lower.iter().all(|ns| *ns >= 0.0), "no time is below zero");
    // The readings in the time of the run are still there.
    let highest = numbers(&body["series"]["observed"])
        .into_iter()
        .fold(0.0, f64::max);
    assert!((highest - 900e6).abs() < 1.0, "{highest}");
}

#[tokio::test]
async fn a_run_that_slowed_the_service_left_the_band_and_a_calm_one_did_not() {
    let mut spans = shop(2_400, 90, 600..660);
    spans.push(run("calm", "demo", 1_500, 60));
    spans.push(run("slowed", "demo", 660, 60));
    spans.push(run("too-early", "demo", 2_390, 30));
    spans.push(run("elsewhere", "staging", 660, 60));
    let srv = server_with(spans).await;

    let path = format!("/api/forecast/runs?{ANSWER_TIME}&service=shop&env=demo");
    let body = ok(&srv, &path).await;

    let runs = body["runs"].as_array().expect("the runs");
    let went: Vec<(&str, &str)> = runs
        .iter()
        .map(|run| (run["id"].as_str().unwrap(), run["went"].as_str().unwrap()))
        .collect();
    assert_eq!(
        went,
        [
            ("slowed", "above"),
            ("calm", "stayed"),
            ("too-early", "too_little_history")
        ],
        "{body}"
    );
    let slowed = &runs[0];
    assert_eq!(slowed["name"], "the test slowed");
    assert!(slowed["outside"].as_u64().unwrap() >= 5, "{slowed}");
    assert_eq!(slowed["farthest"]["value"], 900e6);
    assert!(slowed["farthest"]["upper"].as_f64().unwrap() < 100e6);
    assert_eq!(slowed["provenance"]["model"], "holt-winters");
    // The band lies over the run and the steps right after it.
    let band = numbers(&slowed["band"]["ts"]);
    let start = slowed["start_ms"].as_f64().unwrap();
    let end = slowed["end_ms"].as_f64().unwrap();
    assert!(band[0] <= start && start < band[0] + 10_000.0);
    assert!(*band.last().unwrap() > end);
    assert_eq!(numbers(&slowed["band"]["upper"]).len(), band.len());
    assert!(runs[2]["band"].is_null(), "no band without readings before");
}

/// The clock of a machine can be set back during a run, and a journal from
/// elsewhere can hold any time.
#[tokio::test]
async fn a_run_that_ends_before_it_starts_is_answered_like_any_other() {
    let mut spans = shop(2_400, 90, 0..0);
    spans.push(run("back", "demo", 600, -120));
    spans.push(run("calm", "demo", 1_500, 60));
    let srv = server_with(spans).await;

    let path = format!("/api/forecast/runs?{ANSWER_TIME}&service=shop&env=demo");
    let body = ok(&srv, &path).await;

    let back = &body["runs"][0];
    assert_eq!(back["id"], "back", "{body}");
    assert_eq!(back["start_ms"], back["end_ms"], "{body}");
    assert_eq!(body["runs"][1]["went"], "stayed", "{body}");
}

#[tokio::test]
async fn a_run_in_which_the_service_answered_nothing_says_so() {
    let mut spans = shop(1_800, 700, 0..0);
    spans.push(run("silent", "demo", 600, 60));
    let srv = server_with(spans).await;

    let body = ok(
        &srv,
        &format!("/api/forecast/runs?{ANSWER_TIME}&service=shop"),
    )
    .await;

    assert_eq!(body["runs"][0]["went"], "no_readings", "{body}");
}

/// Ten requests in each step of ten seconds, and none failed before the runs.
#[tokio::test]
async fn one_failed_request_in_a_run_is_no_problem_and_half_of_them_is() {
    let failed = |ago_s: i64| ago_s == 495 || (290..300).contains(&ago_s) && ago_s % 2 == 0;
    let mut spans: Vec<SpanRow> = (90..1_500)
        .map(|ago_s| {
            let mut asked = request("shop", "GET /orders", Some("demo"), ago_s, 40);
            if failed(ago_s) {
                asked.status_code = "Error".into();
            }
            asked
        })
        .collect();
    spans.push(run("one", "demo", 500, 10));
    spans.push(run("half", "demo", 300, 10));
    let srv = server_with(spans).await;

    let path = "/api/forecast/runs?metric=service_error_share&range=1h&service=shop";
    let body = ok(&srv, path).await;

    let [half, one] = [&body["runs"][0], &body["runs"][1]];
    assert_eq!(
        (&half["id"], &half["went"]),
        (&"half".into(), &"above".into())
    );
    assert_eq!(
        (&one["id"], &one["went"]),
        (&"one".into(), &"stayed".into())
    );
    assert_eq!(one["outside"], 0, "{one}");
    // What the page says was expected: none, or one of the ten.
    let far = &one["farthest"];
    assert_eq!((&far["value"], &far["lower"]), (&0.1.into(), &0.0.into()));
    let upper = far["upper"].as_f64().unwrap();
    assert!((upper - 0.1).abs() < 1e-6, "{far}");
}

#[tokio::test]
async fn five_runs_are_compared_and_the_one_that_left_the_band_is_first() {
    // The oldest of the seven runs, with another one on at the same time.
    let mut spans = shop(3_000, 90, 1_980..2_000);
    spans.push(run("beside", "staging", 2_000, 20));
    for i in 0..7 {
        spans.push(run(&format!("r{i}"), "demo", 2_000 - i * 200, 20));
    }
    let srv = server_with(spans).await;

    let body = ok(
        &srv,
        &format!("/api/forecast/runs?{ANSWER_TIME}&service=shop"),
    )
    .await;

    let runs = body["runs"].as_array().unwrap();
    let ids: Vec<&str> = runs.iter().filter_map(|run| run["id"].as_str()).collect();
    assert_eq!(ids.len(), 5, "{body}");
    assert!(ids[..2].contains(&"r0") && ids[..2].contains(&"beside"));
    assert_eq!(ids[2..], ["r6", "r5", "r4"]);
    assert_eq!(runs[0]["farthest"]["other_runs"], 1, "{body}");
    assert_eq!(runs[2]["farthest"]["other_runs"], 0);
    assert_eq!(body["more_runs"], 3);
}

#[tokio::test]
async fn a_request_that_makes_no_sense_is_refused() {
    let srv = server_with(shop(600, 90, 0..0)).await;
    for path in [
        "/api/forecast?metric=experiment_count&service=shop",
        "/api/forecast?metric=service_answer_time_p95&route=GET%20/orders",
        "/api/forecast?metric=service_answer_time_p95&service=shop&horizon=1025",
        "/api/forecast/runs?metric=service_answer_time_p95",
        "/api/metrics/services?range=2w",
    ] {
        let (status, body) = get(&srv.base, path).await;
        assert_eq!(status, 400, "{path}: {body}");
    }
}
