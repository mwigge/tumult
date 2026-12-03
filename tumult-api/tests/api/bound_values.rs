//! Values reach the lake bound, never quoted into the statement text. A
//! filter that holds a quote, a percent or an underscore matches only
//! itself, over HTTP on a real lake.

use crate::common::*;
use serde_json::{json, Value};
use tumult_lake::{LogRow, SpanRow};

/// A root span of the run `id` named `name`, on `target` in `env`.
fn root(id: &str, name: &str, target: &str, env: &str, ts: i64) -> SpanRow {
    SpanRow {
        ts_ns: ts,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}"),
        parent_span_id: None,
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: NS,
        status_code: "Unset".into(),
        status_message: String::new(),
        service_name: "tumult".into(),
        service_version: None,
        experiment_id: Some(id.into()),
        experiment_name: Some(name.into()),
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some(target.into()),
        target_technology: None,
        target_environment: Some(env.into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    }
}

/// A log of the service `odd-svc` with the body `body`.
fn log(body: &str, ts: i64) -> LogRow {
    LogRow {
        ts_ns: ts,
        severity_text: "WARN".into(),
        body: body.into(),
        service_name: "odd-svc".into(),
        ..LogRow::default()
    }
}

/// The seeded server plus runs and logs whose names only look alike: a
/// percent, an underscore or a quote in one of them is a wildcard or a
/// broken string if it reaches the statement as text.
async fn odd_server() -> TestServer {
    let srv = spawn_server().await;
    let now = now_ns();
    exec_write(&srv, move |w| {
        w.insert_spans(&[
            root("exp-pct", "cache 50% hit", "cache", "demo", now - 300 * NS),
            root("exp-num", "cache 500 hit", "cache", "demo", now - 290 * NS),
            root(
                "exp-o'neil",
                "o'neil_run",
                "o'hare_db",
                "o'hare",
                now - 280 * NS,
            ),
            root("exp-x", "o'neilXrun", "o'hareXdb", "demo", now - 270 * NS),
        ])
        .map_err(|e| e.to_string())?;
        w.insert_logs(&[
            log("disk 50% full", now - 260 * NS),
            log("disk 500 full", now - 250 * NS),
        ])
        .map_err(|e| e.to_string())
    })
    .await;
    srv
}

/// The ids of the experiments of the answer `body`, sorted.
fn ids(body: &Value) -> Vec<String> {
    let mut ids: Vec<String> = body["experiments"]
        .as_array()
        .expect("a list of experiments")
        .iter()
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn a_search_for_a_percent_or_an_underscore_finds_only_its_own_run() {
    let srv = odd_server().await;

    let (status, body) = get(&srv.base, "/api/experiments?q=50%25").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(ids(&body), ["exp-pct"]);

    let (_, body) = get(&srv.base, "/api/experiments?q=o'neil_").await;
    assert_eq!(ids(&body), ["exp-o'neil"]);

    // The manual records alone read only the values of their own filters.
    let (status, body) = get(&srv.base, "/api/experiments?origin=manual&q=50%25").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(ids(&body), Vec::<String>::new());
}

#[tokio::test]
async fn a_target_and_a_name_with_a_quote_match_only_themselves() {
    let srv = odd_server().await;

    let (status, body) = get(&srv.base, "/api/experiments?target=o'hare_db").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(ids(&body), ["exp-o'neil"]);

    let (_, body) = get(&srv.base, "/api/experiments?name=o'neil_run").await;
    assert_eq!(ids(&body), ["exp-o'neil"]);

    let (_, body) = get(&srv.base, "/api/experiments?name=x'%20OR%20'1'='1").await;
    assert_eq!(ids(&body), Vec::<String>::new());
}

#[tokio::test]
async fn the_detail_of_a_run_whose_id_holds_a_quote_is_found() {
    let srv = odd_server().await;

    let (status, body) = get(&srv.base, "/api/experiments/exp-o'neil").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["experiment"]["name"], "o'neil_run");
}

#[tokio::test]
async fn a_log_search_for_a_percent_finds_only_its_own_log() {
    let srv = odd_server().await;

    let (status, body) = get(&srv.base, "/api/logs?q=50%25&service=odd-svc").await;
    assert_eq!(status, 200, "{body}");
    let bodies: Vec<&str> = body["logs"]
        .as_array()
        .expect("a list of logs")
        .iter()
        .filter_map(|row| row["body"].as_str())
        .collect();
    assert_eq!(bodies, ["disk 50% full"]);
}

#[tokio::test]
async fn a_token_scoped_to_an_environment_with_a_quote_sees_only_its_runs() {
    let srv = odd_server().await;
    let token = add_scoped_token(&srv, "hare-viewer", "viewer", &["o'hare"]).await;

    let (status, body) = get_auth(&srv.base, "/api/experiments", &token).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(ids(&body), ["exp-o'neil"]);

    let (status, _) = get_auth(&srv.base, "/api/experiments/exp-pct", &token).await;
    assert_eq!(status, 404, "a run outside the scope is not found");
}

#[tokio::test]
async fn a_user_whose_name_holds_a_quote_a_percent_and_an_underscore_logs_in() {
    let srv = spawn_server().await;
    add_user(&srv, "o'neil_50%", "odd-password", "viewer", false).await;
    add_user(&srv, "o'neilX50%x", "other-password", "viewer", false).await;

    let login = |username: &'static str, password: &'static str| {
        let base = srv.base.clone();
        async move {
            let resp = reqwest::Client::new()
                .post(format!("{base}/api/auth/login"))
                .json(&json!({"username": username, "password": password}))
                .send()
                .await
                .unwrap();
            resp.status().as_u16()
        }
    };

    assert_eq!(login("o'neil_50%", "odd-password").await, 200);
    assert_eq!(login("o'neil_50%", "other-password").await, 401);
    assert_eq!(login("o'neil__50%", "odd-password").await, 401);
}
