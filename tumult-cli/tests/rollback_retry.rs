//! `tumult rollback retry` asks the daemon to run a pending rollback once
//! more, and says the outcome in fixed words. A stand-in for the daemon
//! API on loopback answers as the daemon does.

use std::process::{Command, Output};

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};

/// The answer of the daemon for the run `id`, as the API gives it.
async fn retry(
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let bearer = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if bearer != "Bearer kro_admin" {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "forbidden"})));
    }
    match id.as_str() {
        "done" => (
            StatusCode::OK,
            Json(json!({"run_id": id, "rollback": "completed"})),
        ),
        "unchecked" => (
            StatusCode::OK,
            Json(json!({"run_id": id, "rollback": "completed",
                        "note": "the rollback steps ran; nobody could check"})),
        ),
        "held" if body["close"] == true => (
            StatusCode::OK,
            Json(json!({"run_id": id, "rollback": "closed", "note": "closed by root"})),
        ),
        "held" => (
            StatusCode::OK,
            Json(json!({"run_id": id, "rollback": "still pending",
                        "reason": "the stored rollback did not run to its end; the log of the service says why"})),
        ),
        _ => (
            StatusCode::CONFLICT,
            Json(json!({"error": "the run has no pending rollback", "state": "passed"})),
        ),
    }
}

fn tumult(base: &str, args: &[&str]) -> Output {
    let home = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_tumult"))
        .args(args)
        .env("HOME", home.path())
        .env("TUMULT_LAKE_PATH", home.path().join("lake.duckdb"))
        .env("TUMULT_DAEMON_URL", base)
        .env("TUMULT_DAEMON_TOKEN", "kro_admin")
        .env_remove("RUST_LOG")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .output()
        .unwrap()
}

#[test]
fn rollback_retry_says_the_outcome_and_fails_while_the_rollback_is_pending() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let base = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().route("/api/runs/{id}/retry-rollback", post(retry));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    });

    let done = tumult(&base, &["rollback", "retry", "done"]);
    let held = tumult(&base, &["rollback", "retry", "held"]);
    let passed = tumult(&base, &["rollback", "retry", "passed"]);
    let closed = tumult(&base, &["rollback", "retry", "held", "--close"]);
    let unchecked = tumult(&base, &["rollback", "retry", "unchecked"]);

    let said = |output: &Output| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    assert!(done.status.success(), "{}", said(&done));
    assert!(
        said(&done).contains("the rollback of run done ran to its end"),
        "{}",
        said(&done)
    );
    assert!(!held.status.success());
    assert!(
        said(&held).contains("the rollback of run held is still pending"),
        "{}",
        said(&held)
    );
    assert!(closed.status.success(), "{}", said(&closed));
    assert!(
        said(&closed).contains("run held ended: closed by root"),
        "{}",
        said(&closed)
    );
    assert!(unchecked.status.success(), "{}", said(&unchecked));
    assert!(
        said(&unchecked).contains("nobody could check"),
        "{}",
        said(&unchecked)
    );
    assert!(!passed.status.success());
    assert!(
        said(&passed).contains("the run has no pending rollback"),
        "{}",
        said(&passed)
    );
}
