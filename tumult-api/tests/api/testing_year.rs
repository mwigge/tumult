//! The testing year: `GET /api/dora?year=` and `GET /api/maturity?year=`
//! score one calendar year (UTC), and `POST /api/reports/v2/generate`
//! makes the R6 report of one function in one year.
//!
//! The lake holds the register of the DORA tests (`crate::dora::REGISTER`),
//! a run of `payments-api` that names the cyber attack scenario in June
//! 2025, and a verified tabletop of `payments-api` that names the backup
//! and restore scenario in March 2026.

use serde_json::{json, Value};
use tumult_compliance::dora::model::{days_from_civil, DAY_NS};
use tumult_compliance::dora::year::Year;
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, RegulatoryMapping, TestKind,
};

use crate::common::*;

/// The first nanosecond of a day, UTC.
fn day(year: i64, month: i64, day: i64) -> i64 {
    days_from_civil(year, month, day) * DAY_NS
}

/// The last nanosecond of `year`, UTC.
fn end_of(year: i64) -> i64 {
    day(year + 1, 1, 1) - 1
}

/// A passed chaos run of `payments-api` at `at_ns` that names `scenario`.
fn run(name: &str, scenario: &str, at_ns: i64) -> (Journal, Experiment) {
    let mut journal = tumult_lake::duckdb_store::sample_journal(name, ExperimentStatus::Completed);
    journal.kind = TestKind::Chaos;
    journal.experiment_title = name.into();
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = at_ns + 60 * NS;
    journal.regulatory = Some(RegulatoryMapping {
        frameworks: vec!["DORA".into()],
        requirements: vec![],
        tester: None,
        scenarios: vec![scenario.into()],
    });
    let definition = Experiment {
        title: name.into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
            technology: None,
            environment: Some("demo".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// A verified tabletop of `payments-api` at `at_ns` that names `scenario`.
async fn tabletop(srv: &TestServer, name: &str, scenario: &str, at_ns: i64) {
    let record = tumult_lake::NewManualExperiment {
        experiment_name: name.into(),
        exercise_type: tumult_lake::ExerciseType::Tabletop,
        executed_at_ns: at_ns,
        hypothesis: "the plan holds".into(),
        method: "walked through the plan".into(),
        outcome: tumult_lake::ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("payments-api".into()),
        target_environment: Some("demo".into()),
        blast_radius: None,
        recovery_time_s: None,
        duration_s: None,
        entered_by: "alice".into(),
        attestation: "attested".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: tumult_lake::ExerciseDetail {
            scenarios: vec![scenario.into()],
            ..tumult_lake::ExerciseDetail::default()
        },
    };
    exec_write(srv, move |w| {
        let id = w.create_manual_draft(&record).map_err(|e| e.to_string())?;
        w.submit_manual(&id, None, "alice")
            .map_err(|e| e.to_string())?;
        w.verify_manual(&id, "bob", None)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

async fn seed(srv: &TestServer) {
    crate::dora::register(srv).await;
    let runs = vec![run("payments-cyber", "cyber_attack", day(2025, 6, 1))];
    crate::risks::store_runs(srv, runs).await;
    tabletop(srv, "payments-restore", "backup_restore", day(2026, 3, 1)).await;
}

/// The state of each plan scenario of the first function.
fn scenarios(body: &Value) -> Vec<(String, String)> {
    body["scenarios"]["functions"][0]["scenarios"]
        .as_array()
        .unwrap_or_else(|| panic!("no scenarios in {body}"))
        .iter()
        .map(|s| {
            (
                s["id"].as_str().unwrap().to_owned(),
                s["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn pair(id: &str, state: &str) -> (String, String) {
    (id.to_owned(), state.to_owned())
}

#[tokio::test]
async fn each_year_of_the_dora_score_counts_the_evidence_of_that_year_only() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, y2025) = get(&srv.base, "/api/dora?year=2025").await;
    assert_eq!(status, 200, "{y2025}");
    let (status, y2026) = get(&srv.base, "/api/dora?year=2026").await;
    assert_eq!(status, 200, "{y2026}");

    assert_eq!(
        scenarios(&y2025),
        [
            pair("cyber_attack", "passed"),
            pair("backup_restore", "missing")
        ]
    );
    assert_eq!(
        scenarios(&y2026),
        [
            pair("cyber_attack", "missing"),
            pair("backup_restore", "passed")
        ]
    );
    assert_eq!(
        y2025["as_of_ns"],
        end_of(2025),
        "a past year ends at its end"
    );
    assert_eq!(
        y2025["year"],
        json!({"year": 2025, "from": "2025-01-01", "to": "2025-12-31", "time_zone": "UTC"})
    );
    assert_eq!(y2026["year"]["year"], 2026);
    let as_of = y2026["as_of_ns"].as_i64().unwrap();
    assert!(as_of <= end_of(2026) && as_of > day(2026, 3, 1), "{as_of}");
}

#[tokio::test]
async fn a_year_without_evidence_answers_with_empty_rows() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, body) = get(&srv.base, "/api/dora?year=2020").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        scenarios(&body),
        [
            pair("cyber_attack", "missing"),
            pair("backup_restore", "missing")
        ]
    );
    let (status, maturity) = get(&srv.base, "/api/maturity?year=2020").await;
    assert_eq!(status, 200, "{maturity}");
    assert_eq!(maturity["year"]["year"], 2020);
}

#[tokio::test]
async fn the_maturity_of_a_year_is_scored_as_of_the_end_of_that_year() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, body) = get(&srv.base, "/api/maturity?year=2025").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["as_of_ns"], end_of(2025));
    assert_eq!(body["year"]["from"], "2025-01-01");
    let (_, without) = get(&srv.base, "/api/maturity").await;
    assert_eq!(without.get("year"), None, "{without}");
}

#[tokio::test]
async fn a_future_or_malformed_year_is_a_client_error() {
    let srv = spawn_server().await;
    crate::dora::register(&srv).await;
    let next = Year::containing(now_ns()).number() + 1;

    for endpoint in ["/api/dora", "/api/maturity"] {
        for year in [next.to_string(), "1969".into(), "26".into(), "2O25".into()] {
            let path = format!("{endpoint}?year={year}");
            let (status, body) = get(&srv.base, &path).await;
            assert_eq!(status, 400, "{path}: {body}");
            assert!(body["error"].is_string(), "{path}: {body}");
        }
    }
    let (_, body) = get(&srv.base, &format!("/api/dora?year={next}")).await;
    assert_eq!(body["error"], format!("year {next} has not started yet"));
}

async fn generate(base: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/reports/v2/generate"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

#[tokio::test]
async fn the_testing_year_report_lists_one_function_in_one_year() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let body = json!({"type": "testing-year", "function": "cif-0001", "year": 2025});
    let (status, meta) = generate(&srv.base, body).await;

    assert_eq!(status, 200, "{meta}");
    let id = meta["doc_id"].as_str().unwrap();
    assert!(id.starts_with("KRK-R6-"), "{id}");
    assert_eq!(meta["type"], "testing-year");
    assert_eq!(meta["title"], "Testing year 2025: Payments");
    assert_eq!(meta["params"]["function"], "cif-0001");
    assert_eq!(meta["params"]["year"], 2025);
    let html = reqwest::get(format!("{}/api/reports/v2/{id}/html", srv.base))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("payments-cyber"), "{html}");
    assert!(!html.contains("payments-restore"), "{html}");
}

#[tokio::test]
async fn a_testing_year_report_needs_a_registered_function_and_a_year_that_started() {
    let srv = spawn_server().await;
    crate::dora::register(&srv).await;
    let next = Year::containing(now_ns()).number() + 1;

    let (status, body) = generate(&srv.base, json!({"type": "testing-year"})).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "testing-year requires function");
    let late = json!({"type": "testing-year", "function": "cif-0001", "year": next});
    let (status, body) = generate(&srv.base, late).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], format!("year {next} has not started yet"));
    let unknown = json!({"type": "testing-year", "function": "cif-9999", "year": 2025});
    let (status, body) = generate(&srv.base, unknown).await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(
        body["error"],
        "function names no critical or important function of the register in your environments"
    );
}
