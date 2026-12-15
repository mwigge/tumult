//! The made-up traffic of the lab SLOs. The lab targets send no telemetry,
//! so `lab-setup` (labs/engine/lab_setup.py) sends 14 days of entry spans
//! for each lab SLO before it saves it, with one bad day 3 days ago. These
//! tests take the requests it writes with `--write-traffic`, send them to
//! the OTLP/HTTP route of the daemon as it does, and read each SLO on its
//! page: the lake counts the spans as it counts every SLO, and the test
//! advice gives the band lesson 6 of the resilience lab teaches with.

use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Datelike;
use serde_json::{json, Value};

use crate::common::*;
use crate::lab_evidence::demo_stack_server;
use crate::resilience_lab_evidence::{demo_view, lab_slo, LAB_SLO_FILES};

/// The token of the OTLP routes, as `KRONIKA_INGEST_TOKEN` gives it.
const INGEST: &str = "kro_ingest_token_of_the_lab_traffic_tests";
const DAY_S: i64 = 86_400;
/// The events of a day of the traffic, one every five minutes, and the one
/// day with failed events.
const EVENTS_A_DAY: u64 = 288;
const BAD_DAY: i64 = 3;
const CARE: &str = "under 50 %: test with care, with a small blast radius and off peak.";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The requests `lab-setup` sends for the lab SLOs at `now_s`, as
/// `lab_setup.py --write-traffic` writes them, with the SLO files mounted
/// as compose mounts them.
fn made_up_traffic(now_s: i64) -> Vec<Vec<u8>> {
    let slos = tempfile::tempdir().unwrap();
    for file in LAB_SLO_FILES {
        let name = Path::new(file).file_name().unwrap();
        std::fs::copy(repo().join(file), slos.path().join(name)).unwrap();
    }
    let out = tempfile::tempdir().unwrap();
    let done = Command::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("labs/engine/lab_setup.py"))
        .arg("--write-traffic")
        .arg(slos.path())
        .arg(out.path())
        .arg(now_s.to_string())
        .output()
        .expect("python3 runs lab_setup.py");
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let mut files: Vec<PathBuf> = std::fs::read_dir(out.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect()
}

/// Send each request to the OTLP/HTTP route of the daemon, with the ingest
/// token, as `lab-setup` sends it.
async fn send(srv: &TestServer, requests: Vec<Vec<u8>>) {
    let router = tumult_ingest::http::router_with_token(srv.ingest.clone(), Some(INGEST.into()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = reqwest::Client::new();
    for body in requests {
        let answer = client
            .post(format!("http://{addr}/v1/traces"))
            .bearer_auth(INGEST)
            .header("content-type", "application/x-protobuf")
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200, "{:?}", answer.text().await);
    }
}

/// What `lab-setup` does at the first start of the stack, in its order:
/// the traffic, then admin saves each lab SLO and `reviewer` activates it.
/// The page of each SLO as `learner` reads it, by SLO id.
pub(crate) async fn set_up(srv: &TestServer, now_s: i64) -> Vec<(String, Value)> {
    let admin = add_scoped_token(srv, "admin", "admin", &[]).await;
    let reviewer = add_scoped_token(srv, "reviewer", "approver", &["lab"]).await;
    let learner = add_scoped_token(srv, "learner", "operator", &["lab"]).await;
    let requests = made_up_traffic(now_s);
    assert_eq!(requests.len(), 3 * 14, "14 days of each of the 3 lab SLOs");
    send(srv, requests).await;
    let mut pages = Vec::new();
    for file in LAB_SLO_FILES {
        let slo = lab_slo(file);
        let id = slo["id"].as_str().unwrap().to_owned();
        let (status, saved) = post_auth(&srv.base, "/api/slos", &admin, slo).await;
        assert_eq!(status, 201, "{saved}");
        let activate = format!("/api/slos/{id}/activate");
        let (status, done) = post_auth(&srv.base, &activate, &reviewer, json!({})).await;
        assert_eq!(status, 200, "{done}");
        let (status, page) = get_auth(&srv.base, &format!("/api/slos/{id}"), &learner).await;
        assert_eq!(status, 200, "{page}");
        pages.push((id, page));
    }
    pages
}

/// The page of the SLO `id` that `set_up` read.
pub(crate) fn page<'a>(pages: &'a [(String, Value)], id: &str) -> &'a Value {
    &pages.iter().find(|(slo, _)| slo == id).unwrap().1
}

/// The good events of each day with events on the page, by its UTC date.
fn counted_days(page: &Value) -> Vec<(String, u64, u64)> {
    page["days"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|day| day["valid"] != json!(0))
        .map(|day| {
            (
                day["day"].as_str().unwrap().to_owned(),
                day["good"].as_u64().unwrap(),
                day["valid"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn date(now_s: i64, ago: i64) -> String {
    chrono::DateTime::from_timestamp((now_s / DAY_S - ago) * DAY_S, 0)
        .unwrap()
        .date_naive()
        .to_string()
}

#[tokio::test]
async fn the_made_up_traffic_makes_the_checkout_slo_read_care_with_about_40_percent_left() {
    let srv = demo_stack_server().await;
    let now_s = now_ns() / NS;

    let pages = set_up(&srv, now_s).await;

    let checkout = &page(&pages, "lab-checkout-availability")["slo"];
    let advice = &checkout["test_advice"];
    assert_eq!(advice["band"], "care", "{advice}");
    let left = advice["budget_left"].as_f64().unwrap();
    // 12 failed checkouts of 4032 against a budget of 0.5 %: 40 % left. In
    // the first ten minutes of a UTC day the last day is not complete yet,
    // and 12 of 3744 leave 36 %.
    assert!((0.35..=0.45).contains(&left), "{advice}");
    assert!(
        advice["reason"].as_str().unwrap().ends_with(CARE),
        "{advice}"
    );
    assert_eq!(checkout["evaluation"]["met"], true, "{checkout}");
}

#[tokio::test]
async fn the_made_up_traffic_makes_the_orders_and_teaching_api_slos_read_room() {
    let srv = demo_stack_server().await;

    let pages = set_up(&srv, now_ns() / NS).await;

    for id in ["lab-orders-availability", "lab-teaching-api-availability"] {
        let slo = &page(&pages, id)["slo"];
        assert_eq!(slo["test_advice"]["band"], "room", "{id}: {slo}");
        assert_eq!(slo["evaluation"]["met"], true, "{id}: {slo}");
    }
}

#[tokio::test]
async fn each_day_counts_an_event_every_five_minutes_and_only_the_bad_day_has_failures() {
    let srv = demo_stack_server().await;
    let now_s = now_ns() / NS;

    let pages = set_up(&srv, now_s).await;

    for (id, on_the_bad_day) in [
        ("lab-checkout-availability", 12),
        ("lab-orders-availability", 6),
        ("lab-teaching-api-availability", 6),
    ] {
        let days = counted_days(page(&pages, id));
        // 14 days, or 13 while the last one is not complete yet.
        assert!(days.len() >= 13, "{id}: {days:?}");
        for (day, good, valid) in days {
            let bad = if day == date(now_s, BAD_DAY) {
                on_the_bad_day
            } else {
                0
            };
            assert_eq!(
                (good, valid),
                (EVENTS_A_DAY - bad, EVENTS_A_DAY),
                "{id} {day}"
            );
        }
    }
}

/// The traffic is of the services of the lab in the environment `lab`: it
/// leaves the DORA view of Demo Firm byte for byte as it was.
#[tokio::test]
async fn the_made_up_traffic_leaves_demo_firm_as_it_was() {
    let srv = demo_stack_server().await;
    let admin = add_scoped_token(&srv, "admin-reader", "viewer", &[]).await;
    let now_s = now_ns() / NS;
    let year = chrono::DateTime::from_timestamp(now_s, 0).unwrap().year();
    let before = demo_view(&srv, &admin, year).await;

    send(&srv, made_up_traffic(now_s)).await;

    assert_eq!(demo_view(&srv, &admin, year).await, before);
}
