//! A daemon run takes the SLOs the lake keeps in use, a draft or active.
//! A run that names a retired SLO, or one the lake does not keep, is
//! refused before anything is registered, approved or started: at
//! `POST /api/runs/validate`, at the dry run, at `POST /api/runs` and at
//! `POST /api/gamedays/validate`. Each case has its own words.

use serde_json::{json, Value};

use crate::common::*;

/// One native step, with an objective that names the SLO
/// `orders-availability`.
const NAMING: &str = "
title: slo api experiment
nfr[1]:
  - id: errors
    kind: error_rate
    metric: during.error_rate
    operator: lte
    threshold: 0.5
    slo: orders-availability
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

/// What a run that names a retired SLO is told.
const RETIRED: &str = "objective errors names the SLO orders-availability, which is retired: \
                       save it again as a draft to use it in a run";

/// What a run that names an SLO the lake does not keep is told.
const UNKNOWN: &str = "objective errors names the SLO orders-availability, and the lake keeps \
                       no SLO of that id: save the SLO first, on the SLOs page or with \
                       POST /api/slos";

/// POST `body` to `path` with no token; the status and the body.
async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

/// Save the orders SLO as a draft.
async fn save_orders_slo(base: &str) {
    let slo = json!({
        "id": "orders-availability",
        "name": "Orders answer",
        "service": "orders-api",
        "environment": "dev",
        "sli": {"kind": "availability", "source": "spans"},
        "objective": {"target": 0.99, "window_days": 28},
    });
    let (status, body) = post(base, "/api/slos", slo).await;
    assert_eq!(status, 201, "{body}");
}

async fn retire_orders_slo(base: &str) {
    let (status, body) = post(base, "/api/slos/orders-availability/retire", json!({})).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn validate_refuses_a_run_that_names_an_slo_the_lake_does_not_keep() {
    let srv = spawn_server().await;

    let (status, body) = post(&srv.base, "/api/runs/validate", json!({"toon": NAMING})).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body, json!({"valid": false, "error": UNKNOWN}));
    let (_, registry) = get(&srv.base, "/api/registry").await;
    assert_eq!(registry["count"], 0, "{registry}");
}

#[tokio::test]
async fn validate_takes_a_run_that_names_an_slo_in_use() {
    let srv = spawn_server().await;
    save_orders_slo(&srv.base).await;

    let (status, body) = post(&srv.base, "/api/runs/validate", json!({"toon": NAMING})).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
}

#[tokio::test]
async fn validate_dry_run_and_launch_refuse_a_run_that_names_a_retired_slo() {
    let srv = spawn_server().await;
    save_orders_slo(&srv.base).await;
    let (_, registered) = post(&srv.base, "/api/runs/validate", json!({"toon": NAMING})).await;
    let registry_id = registered["registry_id"].as_str().unwrap().to_string();
    retire_orders_slo(&srv.base).await;

    let (status, validated) = post(&srv.base, "/api/runs/validate", json!({"toon": NAMING})).await;
    assert_eq!(status, 200, "{validated}");
    assert_eq!(validated, json!({"valid": false, "error": RETIRED}));

    let (status, dry_run) = post(
        &srv.base,
        "/api/runs/dry-run",
        json!({"registry_id": registry_id}),
    )
    .await;
    assert_eq!(status, 200, "{dry_run}");
    assert_eq!(dry_run, json!({"valid": false, "error": RETIRED}));

    let (status, launched) =
        post(&srv.base, "/api/runs", json!({"registry_id": registry_id})).await;
    assert_eq!(status, 400, "{launched}");
    assert_eq!(launched["error"], RETIRED, "{launched}");
    let (_, runs) = get(&srv.base, "/api/runs").await;
    assert_eq!(runs["runs"], json!([]), "{runs}");
}

#[tokio::test]
async fn gameday_validate_refuses_an_experiment_that_names_an_slo_the_lake_does_not_keep() {
    let srv = spawn_server().await;
    let gameday = "title: slo campaign\n\nexperiments[2]:\n  - path: a.toon\n    \
                   compliance_maps[0]:\n  - path: slo.toon\n    compliance_maps[0]:\n";
    let experiments = json!({
        "a.toon": crate::gamedays::EXP_A,
        "slo.toon": NAMING,
    });

    let (status, body) = post(
        &srv.base,
        "/api/gamedays/validate",
        json!({"toon": gameday, "experiments": experiments}),
    )
    .await;

    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["error"],
        format!("experiment \"slo.toon\": {UNKNOWN}"),
        "{body}"
    );
    let (_, gamedays) = get(&srv.base, "/api/gamedays").await;
    assert_eq!(gamedays["gamedays"], json!([]), "{gamedays}");
}

/// An SLO id that a value of the daemon fills in (a secret, or a
/// configuration value from its environment) comes back to the caller of
/// the API as its placeholder, never as the value.
#[tokio::test]
async fn a_refused_slo_id_from_a_value_of_the_daemon_is_named_by_its_placeholder() {
    const VALUE: &str = "slo-value-of-the-daemon";
    const SECRET: &str = "slo-secret-of-the-daemon";
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("slo");
    std::fs::write(&secret, SECRET).unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("API_LAB_SLO", VALUE);
    let srv = spawn_server().await;
    let sources = format!(
        "configuration:\n  slo:\n    type: env\n    key: API_LAB_SLO\nsecrets:\n  vault:\n    \
         slo:\n      type: file\n      path: {}\n",
        secret.display()
    );

    for placeholder in ["${config.slo}", "${secrets.vault.slo}"] {
        let toon = format!(
            "{sources}{}",
            NAMING.replace(
                "slo: orders-availability",
                &format!("slo: \"{placeholder}\"")
            )
        );
        let (status, body) = post(&srv.base, "/api/runs/validate", json!({"toon": toon})).await;

        assert_eq!(status, 200, "{body}");
        assert_eq!(body["valid"], false, "{body}");
        let said = body["error"].as_str().unwrap_or_default();
        assert!(!body.to_string().contains(VALUE), "{placeholder}: {body}");
        assert!(!body.to_string().contains(SECRET), "{placeholder}: {body}");
        assert!(said.contains(placeholder), "{placeholder}: {body}");
    }
}

/// A caller value in `vars` that overlaps the start of a value of the
/// daemon reads no part of it back from the SLO refusal.
#[tokio::test]
async fn an_slo_refusal_gives_no_part_of_a_server_value_to_an_overlapping_guess() {
    const SERVER: &str = "Q7J9VZK3W8";
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("API_ORACLE_TOK", SERVER);
    let srv = spawn_server().await;
    let slo = format!("{}${{config.tok}}", "P".repeat(40));
    let toon = format!(
        "configuration:\n  tok:\n    type: env\n    key: API_ORACLE_TOK\n{}",
        NAMING.replace("slo: orders-availability", &format!("slo: \"{slo}\""))
    );
    let vars: serde_json::Map<String, Value> = tumult_test_utils::overlap_guesses()
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();

    let (status, body) = post(
        &srv.base,
        "/api/runs/validate",
        json!({"toon": toon, "vars": vars}),
    )
    .await;

    assert_eq!(status, 200, "{body}");
    let said = body["error"].as_str().unwrap_or_default();
    assert_eq!(
        tumult_test_utils::parts_beyond(SERVER, said, &toon),
        Vec::<String>::new(),
        "{said}"
    );
    assert!(said.contains(&format!("names the SLO {slo}")), "{said}");
}

/// The daemon keeps the full text of an SLO refusal for the log of the
/// service: the event that holds the value is never exported.
#[tokio::test]
async fn the_full_text_of_an_slo_refusal_stays_in_the_log_of_the_service() {
    const SERVER: &str = "Q7J9VZK3W8";
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("API_LOCAL_TOK", SERVER);
    let srv = spawn_server().await;
    let toon = format!(
        "configuration:\n  tok:\n    type: env\n    key: API_LOCAL_TOK\n{}",
        NAMING.replace("slo: orders-availability", "slo: \"slo-${config.tok}\"")
    );
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumultd"),
    );

    let (status, body) = post(&srv.base, "/api/runs/validate", json!({"toon": toon})).await;

    assert_eq!(status, 200, "{body}");
    assert!(!body.to_string().contains(SERVER), "{body}");
    let local = capture.local();
    let holding: Vec<_> = local
        .events
        .iter()
        .filter(|event| event.to_string().contains(SERVER))
        .collect();
    assert!(!holding.is_empty(), "the service log keeps the full text");
    for event in holding {
        assert_eq!(
            event["target"],
            tumult_otel::logging::SERVICE_ONLY,
            "{event}"
        );
    }
    for exported in capture.exported() {
        assert_ne!(exported.target, tumult_otel::logging::SERVICE_ONLY);
        assert!(!exported.body.unwrap_or_default().contains(SERVER));
    }
}
