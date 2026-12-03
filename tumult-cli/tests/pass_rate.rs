//! One pass rate for the same runs, wherever it is read.
//!
//! A lake in a temp dir holds four runs: one passed, one failed, one
//! aborted and one interrupted. An aborted or interrupted run proves
//! nothing, so it is neither a pass nor a failure
//! (`tumult_lake::run_verdict`). The web API, `tumult analyze`, the
//! intelligence report and the MCP coverage tool read that lake, and each
//! gives the pass rate of one run passed out of two judged: 50%.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde_json::Value;
use tumult_core::types::ExperimentStatus;
use tumult_lake::AnalyticsStore;

const MINUTE_NS: i64 = 60_000_000_000;

/// The line each text surface prints for the four runs.
const PASS_RATE: &str = "50% (1 passed, 1 failed, 2 with no evidence)";

/// A lake in `dir` with one run of each ending, the newest five minutes
/// old, so the last day of the web holds them all.
fn seeded_lake(dir: &Path) -> PathBuf {
    let lake = dir.join("lake.duckdb");
    let store = AnalyticsStore::open(&lake).expect("a new lake");
    let now = chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range");
    let endings = [
        ("run-passed", ExperimentStatus::Completed),
        ("run-failed", ExperimentStatus::Failed),
        ("run-aborted", ExperimentStatus::Aborted),
        ("run-interrupted", ExperimentStatus::Interrupted),
    ];
    for (age, (id, status)) in (5..).zip(endings) {
        let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
        journal.started_at_ns = now - age * MINUTE_NS;
        journal.ended_at_ns = journal.started_at_ns + MINUTE_NS / 2;
        store.ingest_journal(&journal).expect("a stored run");
    }
    lake
}

/// The pass rate card of `GET /api/overview` over the last day, from the
/// router of the daemon over `lake`, served on a loopback port.
fn web_pass_rate(dir: &Path, lake: &Path) -> Value {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let reports = dir.join("reports");
        std::fs::create_dir_all(&reports).expect("reports dir");
        let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
        // No model is asked anything here: a closed port stands in for one.
        let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
            "http://127.0.0.1:1".into(),
            None,
            "test-model".into(),
        ));
        let state = tumult_api::ApiState::new(
            lake.to_path_buf(),
            metrics,
            reports,
            llm,
            tumult_compliance::OrgTree::empty(),
            None,
            None,
            None,
            false,
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let addr = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            axum::serve(listener, tumult_api::router(state))
                .await
                .expect("the API serves");
        });
        let body: Value = reqwest::get(format!("http://{addr}/api/overview?range=24h"))
            .await
            .expect("an answer")
            .json()
            .await
            .expect("a JSON answer");
        body["kpis"]
            .as_array()
            .and_then(|kpis| kpis.iter().find(|kpi| kpi["name"] == "pass_rate"))
            .unwrap_or_else(|| panic!("no pass rate card: {body}"))["value"]
            .clone()
    })
}

/// What `tumult analyze --all` prints over `lake`, with a home of its own.
fn analyze_all(dir: &Path, lake: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_tumult"))
        .args(["analyze", "--all"])
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", lake)
        .env_remove("TUMULT_ANALYTICS_PATH")
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .output()
        .expect("run tumult");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "exit {:?}\nstdout: {stdout}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

#[test]
fn the_web_the_cli_the_report_and_the_mcp_tool_give_one_pass_rate_for_the_same_runs() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = seeded_lake(dir.path());

    let web = web_pass_rate(dir.path(), &lake);
    let cli = analyze_all(dir.path(), &lake);
    let report = tumult_intelligence::heuristic_report(&lake);
    let coverage = tumult_mcp::tools::coverage(lake.to_str().expect("a UTF-8 path"))
        .expect("a coverage report");

    assert_eq!(web, 0.5, "the web pass rate");
    assert!(
        cli.contains(&format!("  Pass rate:   {PASS_RATE}\n")),
        "tumult analyze --all:\n{cli}"
    );
    assert!(
        report.contains(&format!("\nPass rate: {PASS_RATE}\n")),
        "the intelligence report:\n{report}"
    );
    assert!(
        coverage
            .text
            .contains(&format!("  Pass rate: {PASS_RATE}\n")),
        "the MCP coverage tool:\n{}",
        coverage.text
    );
    assert_eq!(
        coverage.structured["store"]["pass_rate"], web,
        "the MCP coverage tool: {:?}",
        coverage.structured
    );
}
