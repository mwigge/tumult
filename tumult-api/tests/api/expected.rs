//! `GET /api/alerts/expected` on a real server and a real lake in a temp dir:
//! which services are expected to pass their limit, and the test to run before.

use serde_json::{json, Value};
use tumult_core::types::Provider;
use tumult_lake::{ConnectorFeed, OutsideFacts, OutsideHour, OutsideRead};

use crate::common::*;
use crate::incident_causes::{passed_run, register_the_drill};
use crate::odd_behaviour::{hours_of, keep, latency_slo};
use crate::risks::store_runs;

const DAY: i64 = 24 * 3600 * NS;
const MS: f64 = 1e6;
const PATH: &str = "/api/alerts/expected";

/// Six weeks of slowest answers of `service`: 450 ms yesterday, and `more` ms
/// more each day.
fn growing(service: &str, more: f64) -> Vec<OutsideHour> {
    let yesterday = now_ns() / DAY - 1;
    hours_of(service, "p99_ns", 36 * 24, move |hour| {
        let ago = f64::from(i32::try_from(yesterday - hour / DAY).unwrap());
        (450.0 - more * ago) * MS
    })
}

async fn read(srv: &TestServer, more: &str) -> Value {
    let (status, body) = get(&srv.base, &format!("{PATH}{more}")).await;
    assert_eq!(status, 200, "{body}");
    body
}

fn services(body: &Value) -> Vec<&str> {
    let rows = body["expected"].as_array().unwrap().iter();
    rows.map(|row| row["service"].as_str().unwrap()).collect()
}

/// The counts of `body`: with a limit, without one, and past it.
fn counts(body: &Value) -> [i64; 3] {
    ["with_limit", "without_limit", "past"].map(|name| body[name].as_i64().unwrap())
}

#[tokio::test]
async fn the_soonest_comes_first_and_only_what_is_expected_is_listed() {
    let srv = spawn_server().await;
    let limits = [
        ("a-later", 10.0, 495),
        ("b-sooner", 10.0, 475),
        ("c-past", 10.0, 400),
        ("d-calm", 0.0, 900),
    ];
    for (service, more, limit) in limits {
        keep(&srv, "staging", growing(service, more)).await;
        latency_slo(&srv, service, service, 0.99, limit).await;
    }
    keep(&srv, "staging", growing("e-no-limit", 10.0)).await;
    let traffic = hours_of("f-traffic", "spans_per_s", 36 * 24, |_| 5.0);
    keep(&srv, "staging", traffic).await;

    let body = read(&srv, "").await;

    assert_eq!(services(&body), ["b-sooner", "a-later"], "{body}");
    assert_eq!(counts(&body), [4, 1, 1]);
    assert_eq!(body["has_hours"], true);
    let row = &body["expected"][0];
    assert_eq!(
        row["limit"],
        json!({"value": 475.0 * MS, "slo": "b-sooner"})
    );
    assert_eq!(row["days"].as_array().unwrap().len(), 7);
    assert!(row["model"].is_string() && row["reach"]["day_ns"].is_i64());

    let one = read(&srv, "?service=a-later&environment=staging").await;
    assert_eq!(services(&one), ["a-later"]);
    assert_eq!(counts(&one), [1, 0, 0]);
    let none = read(&srv, "?service=a-later&environment=prod").await;
    assert_eq!((services(&none).len(), counts(&none)), (0, [0, 0, 0]));
    assert_eq!(none["has_hours"], false);
}

#[tokio::test]
async fn hours_too_few_for_a_forecast_are_said_to_be_there() {
    let srv = spawn_server().await;
    let few = hours_of("new", "p99_ns", 100, |_| 9.0);
    keep(&srv, "staging", few).await;

    let body = read(&srv, "").await;

    assert_eq!((services(&body).len(), counts(&body)), (0, [0, 0, 0]));
    assert_eq!(body["has_hours"], true);
}

/// `orders-db`, a database that Tumult knows, gets slower each day.
async fn with_a_slow_database(srv: &TestServer) {
    register_the_drill(srv).await;
    keep(srv, "staging", growing("orders-db", 10.0)).await;
    latency_slo(srv, "orders-db", "orders-fast", 0.99, 475).await;
}

#[tokio::test]
async fn each_row_has_the_test_of_a_slow_alert_or_says_why_there_is_none() {
    let srv = spawn_server().await;
    with_a_slow_database(&srv).await;
    keep(&srv, "staging", growing("till", 10.0)).await;
    latency_slo(&srv, "till", "till-fast", 0.99, 485).await;

    let body = read(&srv, "").await;

    assert_eq!(services(&body), ["orders-db", "till"], "{body}");
    let test = &body["expected"][0]["test"];
    assert_eq!(test["can_make"], true, "{test}");
    assert!(test["summary"]["passes"].is_string());
    let id = test["candidate"].as_str().unwrap();
    let (status, page) = get(&srv.base, &format!("/api/candidates/{id}")).await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        page["reasons"]["function"],
        "tumult-db-postgres::inject-latency"
    );
    let none = &body["expected"][1]["test"];
    assert_eq!(none["can_make"], false);
    let why = none["why_not"].as_str().unwrap();
    assert!(why.contains("does not know this service"), "{why}");
    assert!(!none["what_to_do"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn a_test_that_the_daemon_would_not_run_is_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    let policy = dir.path().join("tools.toon");
    std::fs::write(&policy, "").unwrap();
    let srv = spawn_server_under_the_policy_file(policy).await;
    with_a_slow_database(&srv).await;

    let body = read(&srv, "").await;

    let test = &body["expected"][0]["test"];
    assert_eq!(test["can_make"], false, "{test}");
    let why = test["why_not"].as_str().unwrap();
    assert!(why.starts_with("The daemon would not run the test: "));
}

#[tokio::test]
async fn a_test_that_passed_a_few_days_ago_is_there_to_run_again() {
    let srv = spawn_server().await;
    with_a_slow_database(&srv).await;
    let at_ns = now_ns() - 3 * DAY;
    let (journal, mut definition) = passed_run(at_ns);
    let Provider::Script { function, .. } = &mut definition.method[0].provider else {
        panic!("the drill is a script");
    };
    *function = "inject-latency".into();
    store_runs(&srv, vec![(journal, definition)]).await;

    let body = read(&srv, "").await;

    let test = &body["expected"][0]["test"];
    assert_eq!(
        (&test["can_make"], &test["run_again"]),
        (&json!(false), &json!(true)),
        "{test}"
    );
    let day = chrono::DateTime::from_timestamp_nanos(at_ns).format("%Y-%m-%d");
    let why = test["why_not"].as_str().unwrap();
    assert_eq!(
        why,
        format!("A run of Tumult did this test on {day}, and it passed.")
    );
}

/// The hours of a demo, which no tool sent.
#[tokio::test]
async fn a_made_up_service_has_no_test_and_says_so() {
    let srv = spawn_server().await;
    let hours = growing("orders-db", 10.0);
    let feed = ConnectorFeed {
        connector: tumult_api::MADE_UP_SOURCE.into(),
        environment: "staging".into(),
        feed: "metrics".into(),
        ..ConnectorFeed::default()
    };
    let at = now_ns();
    exec_write(&srv, move |writer| {
        let read = OutsideRead {
            seen_ns: at,
            asked_ns: at,
            facts: OutsideFacts::Hours(hours),
        };
        let kept = writer.keep_outside(&feed, Some(&read));
        kept.map_err(|e| e.to_string())
    })
    .await;
    with_a_slow_database(&srv).await;

    let body = read(&srv, "").await;

    let rows = body["expected"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{body}");
    let of = |made_up: bool| rows.iter().find(|row| row["made_up"] == made_up).unwrap();
    assert_eq!(of(false)["test"]["can_make"], true);
    let test = &of(true)["test"];
    assert_eq!(test["can_make"], false, "{test}");
    assert!(test["why_not"].as_str().unwrap().contains("made up"));
}

#[tokio::test]
async fn a_scope_learns_nothing_of_another_environment() {
    let srv = spawn_server().await;
    with_a_slow_database(&srv).await;
    keep(&srv, "production", growing("vault", 10.0)).await;
    latency_slo(&srv, "vault", "vault-fast", 0.99, 475).await;
    let staging = add_scoped_token(&srv, "vera", "viewer", &["staging"]).await;
    let production = add_scoped_token(&srv, "per", "viewer", &["production"]).await;

    let (status, body) = get_auth(&srv.base, PATH, &staging).await;
    assert_eq!((status, services(&body)), (200, vec!["orders-db"]));
    assert_eq!(counts(&body), [1, 0, 0]);
    assert!(!body.to_string().contains("vault"), "{body}");
    let (_, body) = get_auth(&srv.base, PATH, &production).await;
    assert_eq!(services(&body), ["vault"]);
    assert!(!body.to_string().contains("orders"), "{body}");
    let other = format!("{PATH}?environment=production");
    let (status, _) = get_auth(&srv.base, &other, &staging).await;
    assert_eq!(status, 403);
}
