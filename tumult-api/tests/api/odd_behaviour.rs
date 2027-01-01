//! `GET /api/odd-behaviour` on a real server and a real lake in a temp dir:
//! the hours that connectors read, a run in one of them, and an SLO.

use serde_json::{json, Value};
use tumult_core::slo::{SloDefinition, SloSpec};
use tumult_lake::{
    Approval, ConnectorFeed, OutsideFacts, OutsideHour, OutsideRead, SpanRow, Writer,
};

use crate::common::*;

const HOUR: i64 = 3600 * NS;
const DAY: i64 = 24 * HOUR;
const MS: f64 = 1e6;

/// The start of this hour.
fn this_hour() -> i64 {
    now_ns() / HOUR * HOUR
}

/// `hours` hours of `series` of `service`, up to the last whole one, with
/// `value` of the start of each.
pub(crate) fn hours_of(
    service: &str,
    series: &str,
    hours: i64,
    value: impl Fn(i64) -> f64,
) -> Vec<OutsideHour> {
    let end = this_hour();
    (1..=hours)
        .map(|ago| {
            let hour_ns = end - ago * HOUR;
            let mean = value(hour_ns);
            OutsideHour {
                service: service.into(),
                series: series.into(),
                hour_ns,
                low: mean,
                mean,
                high: mean,
                points: 12,
            }
        })
        .collect()
}

pub(crate) async fn keep(srv: &TestServer, environment: &str, hours: Vec<OutsideHour>) {
    let feed = ConnectorFeed {
        connector: "signoz-team".into(),
        environment: environment.into(),
        feed: "metrics".into(),
        ..ConnectorFeed::default()
    };
    let at = now_ns();
    exec_write(srv, move |writer: &Writer| {
        let read = OutsideRead {
            seen_ns: at,
            asked_ns: at,
            facts: OutsideFacts::Hours(hours),
        };
        let kept = writer.keep_outside(&feed, Some(&read));
        kept.map_err(|e| e.to_string())
    })
    .await;
}

async fn read(srv: &TestServer) -> Value {
    let (status, body) = get(&srv.base, "/api/odd-behaviour").await;
    assert_eq!(status, 200, "{body}");
    body
}

/// A run named `id` on `target` in staging, from `from_ns` on for 10 minutes.
fn run(id: &str, target: &str, from_ns: i64) -> SpanRow {
    SpanRow {
        ts_ns: from_ns,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}"),
        span_name: "resilience.experiment".into(),
        service_name: "tumult".into(),
        duration_ns: 600 * NS,
        experiment_id: Some(id.into()),
        experiment_name: Some(format!("Test {id}")),
        outcome_status: Some("completed".into()),
        target_system: Some(target.into()),
        target_environment: Some("staging".into()),
        ..SpanRow::default()
    }
}

#[tokio::test]
async fn slow_hours_are_shown_with_the_usual_time_and_the_runs_beside_them() {
    let srv = spawn_server().await;
    let slow = this_hour() - 30 * HOUR;
    let time = move |hour: i64| {
        if (slow..slow + 2 * HOUR).contains(&hour) {
            340.0 * MS
        } else {
            120.0 * MS
        }
    };
    keep(
        &srv,
        "staging",
        hours_of("checkout", "p99_ns", 36 * 24, time),
    )
    .await;
    keep(
        &srv,
        "staging",
        hours_of("mail", "p99_ns", 36 * 24, |_| 9.0),
    )
    .await;
    let runs = vec![
        run("on-the-cache", "cache", slow + 60 * NS),
        run("on-checkout", "checkout", slow + HOUR),
        run("long-before", "checkout", slow - 5 * HOUR),
    ];
    exec_write(&srv, move |writer| {
        writer.insert_spans(&runs).map_err(|e| e.to_string())
    })
    .await;

    let body = read(&srv).await;

    assert_eq!(body["odd_total"], 1, "{body}");
    let odd = &body["odd"][0];
    for (field, want) in [
        ("service", json!("checkout")),
        ("environment", json!("staging")),
        ("source", json!("signoz-team")),
        ("series", json!("p99_ns")),
        ("direction", json!("above")),
        ("value", json!(340.0 * MS)),
        ("usual", json!(120.0 * MS)),
        ("from_ns", json!(slow)),
        ("to_ns", json!(slow + 2 * HOUR)),
        ("more_runs", json!(0)),
    ] {
        assert_eq!(odd[field], want, "{field}: {odd}");
    }
    let runs = odd["runs"].as_array().unwrap();
    let ids: Vec<&str> = runs.iter().filter_map(|run| run["id"].as_str()).collect();
    assert_eq!(ids, ["on-checkout", "on-the-cache"], "its own run first");
    assert_eq!(body["compared"]["series"], 2);
    assert_eq!(body["too_little"], json!([]));
}

#[tokio::test]
async fn a_short_series_says_only_how_many_hours_are_missing() {
    let srv = spawn_server().await;
    keep(
        &srv,
        "staging",
        hours_of("new", "spans_per_s", 100, |_| 5.0),
    )
    .await;

    let body = read(&srv).await;

    assert_eq!(
        body["too_little"],
        json!([{
            "service": "new",
            "environment": "staging",
            "source": "signoz-team",
            "series": "spans_per_s",
            "made_up": false,
            "hours": 100,
            "hours_missing": 404,
        }])
    );
    assert_eq!(body["odd"], json!([]));
    assert_eq!(body["ahead"], json!([]));
    assert_eq!(body["compared"]["series"], 0);
}

#[tokio::test]
async fn a_series_that_no_longer_comes_is_counted_as_silent() {
    let srv = spawn_server().await;
    let fresh = |service| hours_of(service, "p99_ns", 36 * 24, |_| 9.0);
    let but_the_last = |service, hours: usize| fresh(service).split_off(hours);
    keep(&srv, "staging", fresh("shop")).await;
    // The newest whole hour began three hours ago, four hours ago and eight
    // days ago.
    keep(&srv, "staging", but_the_last("late", 2)).await;
    keep(&srv, "staging", but_the_last("stopped", 3)).await;
    keep(&srv, "staging", but_the_last("gone", 8 * 24)).await;

    let body = read(&srv).await;

    assert_eq!(body["compared"]["silent"], 2, "{body}");
    assert_eq!(body["compared"]["series"], 3, "gone is not compared");
    assert_eq!(body["too_little"], json!([]));
}

/// Save an active SLO that wants `target` of the answers of `service` under
/// `threshold_ms`.
pub(crate) async fn latency_slo(
    srv: &TestServer,
    service: &str,
    id: &str,
    target: f64,
    threshold_ms: u32,
) {
    let spec: SloSpec = serde_json::from_value(json!({
        "id": id,
        "name": "It is fast",
        "service": service,
        "sli": {"kind": "latency", "source": "spans", "good": {"threshold_ms": threshold_ms}},
        "objective": {"target": target, "window_days": 28},
    }))
    .unwrap();
    let slo = SloDefinition::try_from(spec).unwrap();
    let id = id.to_string();
    exec_write(srv, move |writer| {
        let kept = writer.save_slo_draft(&slo, "ada", 1);
        kept.map_err(|e| e.to_string())?;
        let active = writer.activate_slo(&id, "olga", Approval::SecondPerson, 2);
        active.map(|_| ()).map_err(|e| e.to_string())
    })
    .await;
}

#[tokio::test]
async fn a_service_that_gets_slower_reaches_the_threshold_of_its_slo_with_a_range() {
    let srv = spawn_server().await;
    let today = now_ns() / DAY;
    // 100 ms 36 days ago, and 10 ms more each day: 450 ms yesterday.
    let time = move |hour: i64| {
        let days = f64::from(i32::try_from(hour / DAY - (today - 36)).unwrap());
        (100.0 + 10.0 * days) * MS
    };
    keep(
        &srv,
        "staging",
        hours_of("checkout", "p99_ns", 36 * 24, time),
    )
    .await;
    keep(
        &srv,
        "staging",
        hours_of("mail", "p99_ns", 36 * 24, |_| 9.0),
    )
    .await;
    // Only 90 % of the answers must be under 100 ms: no limit for the slowest
    // one of a hundred.
    latency_slo(&srv, "checkout", "loose", 0.9, 100).await;
    latency_slo(&srv, "checkout", "strict", 0.99, 475).await;

    let body = read(&srv).await;

    let ahead = body["ahead"].as_array().unwrap();
    assert_eq!(ahead.len(), 2, "{body}");
    let row = &ahead[0];
    assert_eq!(row["service"], "checkout");
    assert_eq!(row["limit"], json!({"value": 475.0 * MS, "slo": "strict"}));
    assert_eq!(row["last"], 450.0 * MS);
    // 460 today, 470 tomorrow, 480 the day after: right within a day.
    assert_eq!(row["reach"]["state"], "expected", "{row}");
    let day = row["reach"]["day_ns"].as_i64().unwrap() / DAY - today;
    assert!((1..=3).contains(&day), "in {day} days");
    let days = row["days"].as_array().unwrap();
    assert_eq!(days.len(), 7);
    for day in days {
        let of = |name: &str| day[name].as_f64().unwrap();
        assert!(of("low") < of("expected") && of("expected") < of("high"));
    }
    assert_eq!(ahead[1]["service"], "mail");
    assert_eq!(ahead[1]["limit"], Value::Null);
    assert_eq!(ahead[1]["reach"], Value::Null);
}

#[tokio::test]
async fn a_scope_sees_only_the_services_of_its_environments() {
    let srv = spawn_server().await;
    let few = |service| hours_of(service, "p99_ns", 48, |_| 9.0);
    keep(&srv, "staging", few("shop")).await;
    keep(&srv, "production", few("vault")).await;
    let scoped = add_scoped_token(&srv, "vera", "viewer", &["staging"]).await;
    let all = add_scoped_token(&srv, "olga", "viewer", &[]).await;
    let services = |body: &Value| -> Vec<String> {
        let rows = body["too_little"].as_array().unwrap().iter();
        rows.map(|row| row["service"].as_str().unwrap().to_string())
            .collect()
    };

    let (_, body) = get_auth(&srv.base, "/api/odd-behaviour", &scoped).await;
    assert_eq!(services(&body), ["shop"]);
    let (_, body) = get_auth(&srv.base, "/api/odd-behaviour", &all).await;
    assert_eq!(services(&body), ["vault", "shop"]);
    let one = "/api/odd-behaviour?environment=production";
    let (_, body) = get_auth(&srv.base, one, &all).await;
    assert_eq!(services(&body), ["vault"]);
    let (status, _) = get_auth(&srv.base, one, &scoped).await;
    assert_eq!(status, 403);
}
