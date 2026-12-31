//! What the Reports page reads to offer its choices, on a real lake.
//!
//! The page offers R3 the runs of `GET /api/experiments?origin=automated`
//! and R5 the manual tests of `GET /api/dr?from=0`, so it offers only what
//! `POST /api/reports/v2/generate` takes. Its quick digests offer the
//! metrics of `GET /api/metrics` and list `GET /api/reports` in the order
//! the API gives.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};
use tumult_lake::{ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment};

use crate::common::*;

const DAY: i64 = 86_400 * NS;

const HOUR: Duration = Duration::from_secs(3_600);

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

/// The `field` of each row of the list `rows`.
fn each<'a>(rows: &'a Value, field: &str) -> Vec<&'a str> {
    rows.as_array()
        .expect("a list")
        .iter()
        .filter_map(|row| row[field].as_str())
        .collect()
}

// ---------------------------------------------------------------------------
// The quick digests

/// Write the digest `name` into `dir`, last changed at `at`.
fn digest_written(dir: &Path, name: &str, at: SystemTime) {
    let path = dir.join(name);
    std::fs::write(&path, "<html>digest</html>").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(at).unwrap();
}

#[tokio::test]
async fn digests_are_listed_newest_first_whatever_their_name() {
    let srv = spawn_server().await;
    let now = SystemTime::now();
    // By name, the scheduled digests would come before the manual one.
    digest_written(
        &srv.reports_dir,
        "2026-01-01T00-00_digest.html",
        now - 3 * HOUR,
    );
    digest_written(&srv.reports_dir, "report_1000.html", now - 2 * HOUR);
    digest_written(&srv.reports_dir, "report_1060.html", now - 2 * HOUR);
    digest_written(&srv.reports_dir, "manual_mttr_2000.html", now - HOUR);

    let (status, body) = get(&srv.base, "/api/reports").await;

    assert_eq!(status, 200, "{body}");
    // Two digests of the same second: the later name first.
    assert_eq!(
        each(&body["reports"], "name"),
        [
            "manual_mttr_2000.html",
            "report_1060.html",
            "report_1000.html",
            "2026-01-01T00-00_digest.html",
        ]
    );
}

/// The server on a store that holds nothing, which reads its metric
/// definitions from `metrics_dir`. Returns its base URL.
pub(crate) async fn spawn_with_metrics_dir(
    tmp: &tempfile::TempDir,
    metrics_dir: PathBuf,
) -> String {
    let db_path = tmp.path().join("k.duckdb");
    tumult_lake::Store::open(&db_path).unwrap();
    // An LLM at a closed port: the metric list never asks it.
    let llm = std::sync::Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        db_path,
        metrics_dir,
        tmp.path().join("reports"),
        llm,
        tumult_compliance::OrgTree::empty(),
        None,
        None,
        None,
        false,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, tumult_api::router(state))
            .await
            .unwrap();
    });
    format!("http://{addr}")
}

/// The metric list is empty and says why, without the path of the folder
/// on the server.
fn assert_no_metric_and_the_notice(body: &Value, tmp: &tempfile::TempDir, notice: &str) {
    assert_eq!(body["metrics"], json!([]), "{body}");
    assert_eq!(body["notice"], notice, "{body}");
    let folder = tmp.path().display().to_string();
    assert!(!body.to_string().contains(&folder), "{body}");
}

#[tokio::test]
async fn without_a_metrics_folder_the_metric_list_is_empty_and_says_what_to_do() {
    let tmp = tempfile::TempDir::new().unwrap();
    let base = spawn_with_metrics_dir(&tmp, tmp.path().join("metrics")).await;

    let (status, body) = get(&base, "/api/metrics").await;

    assert_eq!(status, 200, "{body}");
    assert_no_metric_and_the_notice(
        &body,
        &tmp,
        "No quick digests: the metrics folder of tumultd is missing. Set \
         KRONIKA_METRICS_DIR to the folder of your metric definitions, or start \
         tumultd in the folder that holds metrics/.",
    );
}

#[tokio::test]
async fn a_metrics_folder_with_no_definition_gives_an_empty_list_that_says_what_to_do() {
    let tmp = tempfile::TempDir::new().unwrap();
    let folder = tmp.path().join("metrics");
    std::fs::create_dir(&folder).unwrap();
    let base = spawn_with_metrics_dir(&tmp, folder).await;

    let (status, body) = get(&base, "/api/metrics").await;

    assert_eq!(status, 200, "{body}");
    assert_no_metric_and_the_notice(
        &body,
        &tmp,
        "No quick digests: the metrics folder of tumultd holds no metric \
         definition. Add one as a .yaml file, or set KRONIKA_METRICS_DIR to the \
         folder that holds them.",
    );
}

#[tokio::test]
async fn a_metrics_path_that_is_a_file_is_a_server_error_and_not_a_missing_folder() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = tmp.path().join("metrics");
    std::fs::write(&file, "not a folder").unwrap();
    let base = spawn_with_metrics_dir(&tmp, file).await;

    let (status, body) = get(&base, "/api/metrics").await;

    assert_eq!(status, 500, "{body}");
    assert_eq!(body, json!({"error": "internal error"}));
}

#[tokio::test]
async fn a_metric_list_with_definitions_has_no_notice() {
    let srv = spawn_server().await;

    let (status, body) = get(&srv.base, "/api/metrics").await;

    assert_eq!(status, 200, "{body}");
    assert!(!each(&body["metrics"], "name").is_empty(), "{body}");
    assert!(body.get("notice").is_none(), "{body}");
}

// ---------------------------------------------------------------------------
// The records R3 and R5 are offered

/// How far a manual record got in its review.
#[derive(Clone, Copy)]
enum Review {
    Draft,
    Submitted,
    Verified,
}

/// A manual record of `kind` on `ledger` in `prod`, executed `ago` before
/// now and taken as far as `review`. Returns its id.
async fn record(srv: &TestServer, kind: ExerciseType, ago: i64, review: Review) -> String {
    let new = NewManualExperiment {
        experiment_name: format!("ledger {}", kind.as_str()),
        exercise_type: kind,
        executed_at_ns: now_ns() - ago,
        hypothesis: "The ledger comes back within its RTO".into(),
        method: "Follow the runbook".into(),
        outcome: ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("ledger".into()),
        target_environment: Some("prod".into()),
        blast_radius: None,
        recovery_time_s: Some(600.0),
        duration_s: None,
        entered_by: "carol".into(),
        attestation: "I attest this record reflects the exercise as executed.".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: ExerciseDetail::default(),
    };
    let id = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let stored = std::sync::Arc::clone(&id);
    exec_write(srv, move |w| {
        let id = w.create_manual_draft(&new).map_err(|e| e.to_string())?;
        *stored.lock().unwrap() = id.clone();
        if matches!(review, Review::Draft) {
            return Ok(());
        }
        w.submit_manual(&id, None, "carol")
            .map_err(|e| e.to_string())?;
        if matches!(review, Review::Submitted) {
            return Ok(());
        }
        w.verify_manual(&id, "bob", None)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    let id = id.lock().unwrap().clone();
    id
}

/// One passed run `id` of `queue-drain` on the target `queue`, started
/// `ago` before now.
async fn run(srv: &TestServer, id: &'static str, ago: i64) {
    let ts = now_ns() - ago;
    exec_write(srv, move |writer| {
        writer
            .insert_spans(&[tumult_lake::SpanRow {
                ts_ns: ts,
                trace_id: format!("trace-{id}"),
                span_id: format!("span-{id}-root"),
                span_name: "resilience.experiment".into(),
                span_kind: "Internal".into(),
                duration_ns: 5 * NS,
                service_name: "tumult".into(),
                experiment_id: Some(id.into()),
                experiment_name: Some("queue-drain".into()),
                outcome_status: Some("completed".into()),
                target_system: Some("queue".into()),
                target_environment: Some("demo".into()),
                events: "[]".into(),
                ..Default::default()
            }])
            .map_err(|e| e.to_string())
    })
    .await;
}

#[tokio::test]
async fn r3_is_offered_every_run_on_record_and_no_manual_record() {
    let srv = spawn_server().await;
    // Forty days ago is before the longest range of the list.
    run(&srv, "exp-forty-days", 40 * DAY).await;
    let gameday = record(&srv, ExerciseType::GameDay, 2 * DAY, Review::Verified).await;
    let (_, everything) = get(&srv.base, "/api/experiments").await;
    assert!(
        each(&everything["experiments"], "id").contains(&gameday.as_str()),
        "{everything}"
    );

    let (status, body) = get(&srv.base, "/api/experiments?origin=automated").await;

    assert_eq!(status, 200, "{body}");
    let offered = each(&body["experiments"], "id");
    assert!(offered.contains(&"exp-forty-days"), "{body}");
    assert!(!offered.contains(&gameday.as_str()), "{body}");
    for id in offered {
        let (status, meta) =
            generate(&srv.base, json!({"type": "game-day", "experiment_id": id})).await;
        assert_eq!(status, 200, "{id}: {meta}");
    }
    let (status, body) = generate(
        &srv.base,
        json!({"type": "game-day", "experiment_id": gameday}),
    )
    .await;
    assert_eq!(status, 404, "{body}");
}

#[tokio::test]
async fn r5_is_offered_the_dr_records_of_all_time_and_no_other_record() {
    let srv = spawn_server().await;
    let failover = record(&srv, ExerciseType::Failover, 5 * DAY, Review::Verified).await;
    // Older than the year the DR view reads by default.
    let restore = record(&srv, ExerciseType::Restore, 400 * DAY, Review::Submitted).await;
    // The house does not count a TLPT as DR, and a draft is not reviewed.
    let tlpt = record(&srv, ExerciseType::Tlpt, 2 * DAY, Review::Verified).await;
    let draft = record(&srv, ExerciseType::Failover, DAY, Review::Draft).await;

    let (status, view) = get(&srv.base, "/api/dr?from=0&limit=1000").await;

    assert_eq!(status, 200, "{view}");
    let offered: Vec<&str> = view["tests"]
        .as_array()
        .expect("the tests")
        .iter()
        .filter(|test| test["origin"] == "manual")
        .filter_map(|test| test["evidence_id"].as_str())
        .collect();
    assert_eq!(offered, [failover.as_str(), restore.as_str()], "{view}");
    for id in offered {
        let (status, meta) =
            generate(&srv.base, json!({"type": "dr-exercise", "record_id": id})).await;
        assert_eq!(status, 200, "{id}: {meta}");
    }
    for id in [tlpt, draft] {
        let (status, body) =
            generate(&srv.base, json!({"type": "dr-exercise", "record_id": id})).await;
        assert_eq!(status, 404, "{id}: {body}");
    }
}
