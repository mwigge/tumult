//! `tumult slo suggest` as the real binary. It prints what the daemon's
//! router on loopback answers at `GET /api/slo/suggest`: as text, or as
//! the JSON answer itself. With no daemon it says how to name one.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use tumult_lake::{SpanRow, Store};

const NS: i64 = 1_000_000_000;

fn now_ns() -> i64 {
    chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range")
}

/// `count` server spans of `route` of `service`, `age_s` seconds ago, that
/// answered 200 in 20 ms.
fn spans(count: usize, service: &str, route: &str, age_s: i64) -> Vec<SpanRow> {
    (0..count)
        .map(|n| SpanRow {
            ts_ns: now_ns() - age_s * NS,
            trace_id: format!("trace-{service}-{n}"),
            span_id: format!("span-{service}-{n}"),
            span_name: format!("GET {route}"),
            span_kind: "Server".into(),
            duration_ns: NS / 50,
            status_code: "Unset".into(),
            service_name: service.into(),
            span_attrs: vec![
                ("http.route".into(), route.into()),
                ("http.response.status_code".into(), "200".into()),
            ],
            events: "[]".into(),
            ..SpanRow::default()
        })
        .collect()
}

/// A lake in `dir` with the spans of `demo-app` two days ago and of
/// `billing` five minutes ago. No process holds it.
fn stopped_lake(dir: &Path) -> PathBuf {
    let lake = dir.join("lake.duckdb");
    let store = Store::open(&lake).expect("a new lake");
    let rows = [
        spans(10, "demo-app", "/orders", 2 * 86_400),
        spans(10, "billing", "/pay", 300),
    ]
    .concat();
    store
        .writer()
        .expect("a writer")
        .insert_spans(&rows)
        .expect("spans");
    lake
}

/// `tumult` with `args` in `dir`, with a home of its own and no daemon.
fn tumult(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
    command
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("no-lake.duckdb"))
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("TUMULT_DAEMON_TOKEN")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT");
    command
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Assert that `output` is a success and give its stdout.
fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        stdout(output),
        stderr(output)
    );
    stdout(output)
}

/// The router of the daemon over `lake`, on a loopback port, with no
/// writer of its own: its base URL, and the runtime that serves it.
fn serve(dir: &Path, lake: &Path) -> (String, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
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
    let base = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let addr = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            axum::serve(listener, tumult_api::router(state))
                .await
                .expect("the API serves");
        });
        format!("http://{addr}")
    });
    (base, runtime)
}

/// What the daemon at `base` answers at `path`, as JSON.
fn answer(runtime: &tokio::runtime::Runtime, base: &str, path: &str) -> serde_json::Value {
    runtime.block_on(async {
        reqwest::get(format!("{base}{path}"))
            .await
            .expect("an answer")
            .json()
            .await
            .expect("JSON")
    })
}

#[test]
fn the_json_of_the_cli_is_the_answer_of_the_daemon() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = stopped_lake(dir.path());
    let (base, runtime) = serve(dir.path(), &lake);
    let answered = answer(&runtime, &base, "/api/slo/suggest?range=7d");
    assert_eq!(
        answered["slis"].as_array().map(Vec::len),
        Some(4),
        "{answered}"
    );

    let printed = ok(&tumult(dir.path(), &["slo", "suggest", "--json"])
        .env("TUMULT_DAEMON_URL", &base)
        .output()
        .expect("run tumult"));

    let printed: serde_json::Value = serde_json::from_str(&printed).expect("JSON");
    assert_eq!(printed, answered);
}

#[test]
fn the_text_lists_the_proposals_of_the_service_and_window_it_names() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = stopped_lake(dir.path());
    let (base, _runtime) = serve(dir.path(), &lake);

    let week = ok(
        &tumult(dir.path(), &["slo", "suggest", "--daemon-url", &base])
            .output()
            .expect("run tumult"),
    );
    let billing = ok(&tumult(
        dir.path(),
        &[
            "slo",
            "suggest",
            "--service",
            "billing",
            "--daemon-url",
            &base,
        ],
    )
    .output()
    .expect("run tumult"));
    let day = ok(&tumult(
        dir.path(),
        &["slo", "suggest", "--range", "24h", "--daemon-url", &base],
    )
    .output()
    .expect("run tumult"));

    assert!(
        week.starts_with("Proposed SLIs from the telemetry of the last 7d."),
        "{week}"
    );
    assert!(week.contains("\nbilling\n"), "{week}");
    assert!(week.contains("\ndemo-app\n"), "{week}");
    assert!(
        week.contains(
            "  /orders availability: target 99.9 %, from 10 good of 10 events in 1 day\n"
        ),
        "{week}"
    );
    assert!(
        week.contains("    SLO id: demo-app-orders-latency\n"),
        "{week}"
    );
    assert!(billing.contains("\nbilling\n"), "{billing}");
    assert!(!billing.contains("demo-app"), "{billing}");
    assert!(day.contains("of the last 24h."), "{day}");
    assert!(!day.contains("demo-app"), "{day}");
}

#[test]
fn without_a_daemon_the_cli_says_how_to_name_one() {
    let dir = tempfile::tempdir().expect("a temp dir");

    let output = tumult(dir.path(), &["slo", "suggest"])
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("no daemon URL: pass --daemon-url or set TUMULT_DAEMON_URL"),
        "{}",
        stderr(&output)
    );
    assert_eq!(stdout(&output), "");
}
