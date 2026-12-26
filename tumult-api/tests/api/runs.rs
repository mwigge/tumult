use crate::common::*;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// /api/runs* — validate, dry-run, enqueue, e-stop, inspect

/// Register RUN_TOON via the validate endpoint; returns its registry id.
async fn register_run_def(base: &str) -> String {
    register_toon(base, RUN_TOON).await
}

/// Register an experiment TOON via the validate endpoint; returns its
/// registry id.
pub(crate) async fn register_toon(base: &str, toon: &str) -> String {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/runs/validate"))
        .json(&json!({"toon": toon}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], true, "{body}");
    body["registry_id"].as_str().unwrap().to_string()
}

/// Poll a run's detail until it reaches a terminal state (10s budget).
pub(crate) async fn await_terminal_run(base: &str, run_id: &str) -> Value {
    const TERMINAL: [&str; 8] = [
        "passed",
        "deviated",
        "failed",
        "aborted",
        "orphaned",
        "rollback_pending",
        "rejected",
        "expired",
    ];
    for _ in 0..200 {
        let resp = reqwest::Client::new()
            .get(format!("{base}/api/runs/{run_id}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let body: Value = resp.json().await.unwrap();
        let state = body["run"]["state"].as_str().unwrap_or_default();
        if TERMINAL.contains(&state) {
            return body;
        }
        // sleep: poll interval while the run finishes
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("run {run_id} never reached a terminal state");
}

/// Make every request that waits one of olga. While sign-in is off there is
/// one identity, which asked for the run: in production it may not approve.
pub(crate) async fn asked_by_another_person(srv: &TestServer) {
    exec_write(srv, |writer| {
        writer
            .execute("UPDATE approval_requests SET requested_by = 'olga'", [])
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .await;
}

/// Create a run from a registered definition and clear its T1 approval,
/// returning the run id once queued (RUN_TOON — one fault kind with a
/// rollback on the default "dev" env — classifies T1 and gates).
pub(crate) async fn enqueue_approved(srv: &TestServer, registry_id: &str) -> String {
    let base = srv.base.as_str();
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/api/runs"))
        .json(&json!({"registry_id": registry_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 202);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["state"], "pending_approval", "{body}");
    assert_eq!(body["tier"], "T1", "{body}");
    let run_id = body["run_id"].as_str().unwrap().to_string();
    asked_by_another_person(srv).await;
    let resp = client
        .post(format!("{base}/api/runs/{run_id}/approve"))
        .json(&crate::one_approver::shown_without_sign_in(base, &run_id).await)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["state"], "queued", "{body}");
    run_id
}

#[tokio::test]
async fn validate_registers_and_dedups_definitions() {
    let srv = spawn_server().await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("{}/api/runs/validate", srv.base))
        .json(&json!({"toon": RUN_TOON}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], true, "{body}");
    assert_eq!(body["registered"], true, "{body}");
    assert_eq!(body["name"], "api run test experiment");
    let registry_id = body["registry_id"].as_str().unwrap();
    assert!(registry_id.starts_with("reg-"), "{registry_id}");

    // Same TOON again: deduped onto the same registry row.
    let resp = client
        .post(format!("{}/api/runs/validate", srv.base))
        .json(&json!({"toon": RUN_TOON}))
        .send()
        .await
        .unwrap();
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], true, "{body}");
    assert_eq!(body["registered"], false, "{body}");
    assert_eq!(body["registry_id"], registry_id);

    // Empty method: parses but fails validation — diagnostics, no 5xx.
    let resp = client
        .post(format!("{}/api/runs/validate", srv.base))
        .json(&json!({"toon": "title: no method here"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], false, "{body}");
    assert!(
        body["error"].as_str().unwrap().starts_with("validate:"),
        "{body}"
    );
}

/// POST `toon` and `vars` to the validate endpoint; returns the body.
async fn validate_toon(base: &str, toon: &str, vars: Value) -> Value {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/runs/validate"))
        .json(&json!({"toon": toon, "vars": vars}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    resp.json().await.unwrap()
}

/// What the validate endpoint says when a definition reads its secrets
/// or its configuration from the daemon and the result does not hold up.
const HIDDEN: &str = "definition could not be resolved; check its syntax, parameters and \
                      configured sources";

/// A definition with a placeholder in its title and one native step.
const TEMPLATED: &str =
    "title: kill ${svc}\nmethod[1]:\n  - name: a\n    activity_type: action\n    \
                         provider:\n      type: native\n      plugin: test\n      function: noop\n";

/// A structural fault is named as `tumult validate` names it: the reason
/// is found on the definition with every secret and every configuration
/// value read from the environment replaced by a placeholder.
#[tokio::test]
async fn validate_names_a_structural_fault() {
    let srv = spawn_server().await;

    let body = validate_toon(&srv.base, "title: broken\n", json!({})).await;
    assert_eq!(body["valid"], false, "{body}");
    assert_eq!(
        body["error"],
        "validate: the experiment has no steps. Add at least one step under method"
    );

    // A placeholder with no value, with and without other variables.
    for vars in [json!({"other": "x"}), json!({})] {
        let body = validate_toon(&srv.base, TEMPLATED, vars).await;
        assert_eq!(body["valid"], false, "{body}");
        let error = body["error"].as_str().unwrap();
        assert!(error.starts_with("template: "), "{body}");
        assert!(error.contains("svc"), "{body}");
    }

    let body = validate_toon(&srv.base, "{{{ not toon", json!({})).await;
    assert_eq!(body["valid"], false, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.starts_with("parse: "), "{body}");
    assert!(!error.contains(HIDDEN), "{body}");
}

/// A fault of the written form that holds a secret placeholder stays
/// hidden, and the value never reaches the answer. A listed variable that
/// is not set names neither the variable nor the cause.
#[tokio::test]
async fn validate_hides_a_fault_that_comes_from_a_secret() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.remove("API_3C_NOT_SET");
    let dir = tempfile::tempdir().unwrap();
    let policy = tumult_test_utils::tool_policy_listing(dir.path(), &["API_3C_NOT_SET"], &[], &[]);
    let srv = spawn_server_reading(std::sync::Arc::new(move || {
        Ok(std::sync::Arc::clone(&policy))
    }))
    .await;
    let secret = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(secret.path(), "leak-123(").unwrap();
    let toon = format!(
        "title: secret pattern\nsecrets:\n  demo:\n    token:\n      type: file\n      path: {}\n\
         method[1]:\n  - name: check\n    activity_type: probe\n    provider:\n      type: process\n      \
         path: echo\n    tolerance:\n      type: regex\n      pattern: \"${{secrets.demo.token}}\"\n",
        secret.path().display()
    );
    let body = validate_toon(&srv.base, &toon, json!({})).await;
    assert_eq!(body["valid"], false, "{body}");
    assert_eq!(body["error"], format!("validate: {HIDDEN}"), "{body}");
    assert!(!body.to_string().contains("leak-123"), "{body}");

    let missing = "title: secret pattern\nsecrets:\n  demo:\n    token:\n      type: env\n      \
                   key: API_3C_NOT_SET\nmethod[1]:\n  - name: check\n    activity_type: probe\n    \
                   provider:\n      type: process\n      path: echo\n      arguments[1]: \
                   \"${secrets.demo.token}\"\n";
    let body = validate_toon(&srv.base, missing, json!({})).await;
    assert_eq!(body["error"], format!("secrets: {HIDDEN}"), "{body}");
}

#[tokio::test]
async fn registry_list_and_detail_roundtrip() {
    let srv = spawn_server().await;
    let registry_id = register_run_def(&srv.base).await;
    let client = reqwest::Client::new();

    let resp = client
        .get(format!("{}/api/registry", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    let defs = body["definitions"].as_array().unwrap();
    let entry = defs
        .iter()
        .find(|d| d["id"] == registry_id)
        .expect("registered definition is listed");
    assert_eq!(entry["name"], "api run test experiment");
    assert!(entry["content_hash"].as_str().unwrap().len() == 64);
    // The list carries metadata only; the TOON comes from the detail.
    assert!(entry.get("definition_toon").is_none(), "{entry}");

    let resp = client
        .get(format!("{}/api/registry/{registry_id}", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["definition"]["id"], registry_id);
    assert_eq!(body["definition"]["definition_toon"], RUN_TOON);

    let resp = client
        .get(format!("{}/api/registry/reg-nope", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);
}

#[tokio::test]
async fn dry_run_returns_resolved_plan() {
    let srv = spawn_server().await;
    let registry_id = register_run_def(&srv.base).await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("{}/api/runs/dry-run", srv.base))
        .json(&json!({"registry_id": registry_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], true, "{body}");
    assert_eq!(body["plan"]["title"], "api run test experiment");
    let method = body["plan"]["method"].as_array().unwrap();
    assert_eq!(method.len(), 3);
    assert_eq!(method[0]["name"], "action-1");
    assert_eq!(body["plan"]["rollbacks"].as_array().unwrap().len(), 1);
    assert_eq!(body["plan"]["rollbacks_only_after_method"], false);

    // Unknown registry id: 404.
    let resp = client
        .post(format!("{}/api/runs/dry-run", srv.base))
        .json(&json!({"registry_id": "reg-does-not-exist"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);
}

#[tokio::test]
async fn run_lifecycle_end_to_end() {
    let srv = spawn_server().await;
    let registry_id = register_run_def(&srv.base).await;
    let client = reqwest::Client::new();

    // Unknown registry id: 404, nothing enqueued.
    let resp = client
        .post(format!("{}/api/runs", srv.base))
        .json(&json!({"registry_id": "reg-does-not-exist"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);

    // RUN_TOON (one fault kind with rollback, default "dev" env) classifies
    // T1: the create gates, one approval dispatches.
    let run_id = enqueue_approved(&srv, &registry_id).await;

    // The run executes to passed; the audit trail records the transitions.
    let detail = await_terminal_run(&srv.base, &run_id).await;
    assert_eq!(detail["run"]["state"], "passed", "{detail}");
    assert_eq!(detail["run"]["rollback_status"], "not_needed");
    assert!(!detail["run"]["experiment_id"].as_str().unwrap().is_empty());
    let events: Vec<&str> = detail["audit"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["event"].as_str())
        .collect();
    assert!(events.contains(&"requested"), "{events:?}");
    assert!(events.contains(&"passed"), "{events:?}");

    // List filter finds it under passed; a bogus state is a 400.
    let resp = client
        .get(format!("{}/api/runs?state=passed", srv.base))
        .send()
        .await
        .unwrap();
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["count"], 1, "{body}");
    assert_eq!(body["runs"][0]["id"], json!(run_id));
    assert_eq!(
        body["runs"][0]["definition_name"],
        "api run test experiment"
    );

    let resp = client
        .get(format!("{}/api/runs?state=bogus", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400);

    // Unknown run id: 404.
    let resp = client
        .get(format!("{}/api/runs/run-does-not-exist", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);
}

#[tokio::test]
async fn run_audit_verify_reports_chain_validity() {
    let srv = spawn_server().await;
    let registry_id = register_run_def(&srv.base).await;

    // A run executed to a terminal state has an intact hash chain.
    let run_id = enqueue_approved(&srv, &registry_id).await;
    let detail = await_terminal_run(&srv.base, &run_id).await;
    assert_eq!(detail["run"]["state"], "passed", "{detail}");

    let (status, body) = get(&srv.base, &format!("/api/runs/{run_id}/audit/verify")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["run_id"], json!(run_id));
    assert_eq!(body["chain_valid"], true, "{body}");

    // Unknown run id: 404 (tamper detection itself is covered at the lake
    // layer by `verify_run_audit_chain`'s test).
    let (status, _body) = get(&srv.base, "/api/runs/run-does-not-exist/audit/verify").await;
    assert_eq!(status, 404);
}

/// The vars of a run come back as a JSON object, not as a string of JSON:
/// in the run, in the run list and in the approval queue. The web reads
/// them in this shape.
#[tokio::test]
async fn the_vars_of_a_run_are_an_object_on_every_read() {
    let srv = spawn_server().await;
    let registry_id = register_run_def(&srv.base).await;
    let resp = reqwest::Client::new()
        .post(format!("{}/api/runs", srv.base))
        .json(&json!({"registry_id": registry_id, "vars": {"region": "eu-north"}}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 202);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["state"], "pending_approval", "{body}");
    let run_id = body["run_id"].as_str().unwrap().to_string();
    let vars = json!({"region": "eu-north"});

    let (status, detail) = get(&srv.base, &format!("/api/runs/{run_id}")).await;
    assert_eq!(status, 200, "{detail}");
    assert_eq!(detail["run"]["params_json"], vars, "{detail}");

    let (status, list) = get(&srv.base, "/api/runs").await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(list["runs"][0]["id"], json!(run_id), "{list}");
    assert_eq!(list["runs"][0]["params_json"], vars, "{list}");

    let (status, queue) = get(&srv.base, "/api/approvals").await;
    assert_eq!(status, 200, "{queue}");
    assert_eq!(queue["queue"][0]["run_id"], json!(run_id), "{queue}");
    assert_eq!(queue["queue"][0]["params_json"], vars, "{queue}");
}

/// A bound definition that only measures classifies T0 and enqueues directly.
/// The held executor pins its first probe while the backpressure test fills
/// every waiting slot, independent of HTTP scheduling or machine speed.
pub(crate) const PROBE_ONLY_TOON: &str = r#"
title: probe-only health check
method[2]:
  - name: hold-1
    activity_type: probe
    provider:
      type: native
      plugin: test
      function: noop
  - name: hold-2
    activity_type: probe
    provider:
      type: native
      plugin: test
      function: noop
"#;

#[tokio::test]
async fn run_create_backpressure_returns_429_on_overload() {
    let (srv, hold) = spawn_server_with_held_activity().await;
    let client = reqwest::Client::new();
    let registry_id = register_toon(&srv.base, PROBE_ONLY_TOON).await;

    // Occupy the sole worker before filling its four waiting slots.
    let first = client
        .post(format!("{}/api/runs", srv.base))
        .json(&json!({"registry_id": registry_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(first.status().as_u16(), 202);
    let first: Value = first.json().await.unwrap();
    let mut accepted = vec![first["run_id"].as_str().unwrap().to_string()];
    hold.wait_until_entered().await;

    // Eight total requests against capacity five: exactly three are rejected.
    // The blocked worker cannot free a waiting slot while this burst runs.
    let mut handles = Vec::new();
    for _ in 0..7 {
        let client = client.clone();
        let base = srv.base.clone();
        let rid = registry_id.clone();
        handles.push(tokio::spawn(async move {
            client
                .post(format!("{base}/api/runs"))
                .json(&json!({"registry_id": rid}))
                .send()
                .await
                .unwrap()
        }));
    }
    let mut overloaded = 0;
    for handle in handles {
        let resp = handle.await.unwrap();
        match resp.status().as_u16() {
            202 => {
                let body: Value = resp.json().await.unwrap();
                accepted.push(body["run_id"].as_str().unwrap().to_string());
            }
            429 => overloaded += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(accepted.len(), 5);
    assert_eq!(overloaded, 3);
    let (status, body) = get(&srv.base, "/api/runs").await;
    assert_eq!(status, 200);
    let runs = body["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 5, "rejected requests must not persist runs");
    for id in &accepted {
        assert!(runs.iter().any(|run| run["id"] == *id));
    }
    assert_eq!(
        runs.iter().filter(|run| run["state"] == "running").count(),
        1
    );
    assert_eq!(
        runs.iter().filter(|run| run["state"] == "queued").count(),
        4
    );

    hold.release();
    for id in accepted {
        let detail = await_terminal_run(&srv.base, &id).await;
        assert_eq!(detail["run"]["state"], "passed", "{detail}");
    }
}

#[tokio::test]
async fn stop_unknown_terminal_and_running_runs() {
    let (srv, hold) = spawn_server_with_held_activity().await;
    let registry_id = register_run_def(&srv.base).await;
    let client = reqwest::Client::new();
    // Every enqueue gates (T1) and clears through the approval flow.
    let enqueue = || enqueue_approved(&srv, &registry_id);

    // Unknown run: 404.
    let resp = client
        .post(format!("{}/api/runs/run-does-not-exist/stop", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);

    // A finished run: 409 with its terminal state.
    let done_id = enqueue().await;
    let detail = await_terminal_run(&srv.base, &done_id).await;
    assert_eq!(detail["run"]["state"], "passed");
    let resp = client
        .post(format!("{}/api/runs/{done_id}/stop", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 409);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["state"], "passed");

    // A running run: e-stop cancels mid-method, the runner's rollback path
    // unwinds, terminal state is aborted with the audit trail to prove it.
    // Wait for provider entry, then keep it blocked until stop is persisted.
    let stop_registry = register_toon(&srv.base, STOP_TOON).await;
    let stop_id = enqueue_approved(&srv, &stop_registry).await;
    hold.wait_until_entered().await;
    let (_, detail) = get(&srv.base, &format!("/api/runs/{stop_id}")).await;
    assert_eq!(detail["run"]["state"], "running");
    let resp = client
        .post(format!("{}/api/runs/{stop_id}/stop", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    hold.release();
    let detail = await_terminal_run(&srv.base, &stop_id).await;
    assert_eq!(detail["run"]["state"], "aborted", "{detail}");
    assert_eq!(detail["run"]["rollback_status"], "completed");
    let events: Vec<&str> = detail["audit"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["event"].as_str())
        .collect();
    assert!(events.contains(&"stop_requested"), "{events:?}");
}

/// Definition with a declared blast radius, a guard, a fault cap and one
/// targeted action (plus a probe step and a non-target argument) to exercise
/// the dry-run scope summary.
pub(crate) const SCOPE_TOON: &str = r#"
title: scope preview experiment
blast_radius: demo stack only
max_concurrent_faults: 2
guards[1]:
  - name: latency guard
    min_breaches: 2
    probe:
      name: p95
      activity_type: probe
      provider:
        type: process
        path: sh
      tolerance:
        type: range
        from: 0.0
        to: 500.0
method[2]:
  - name: pause db
    activity_type: action
    provider:
      type: native
      plugin: docker
      function: pause
      arguments:
        container: demo-postgres
        duration_s: 30
  - name: watch
    activity_type: probe
    provider:
      type: process
      path: sh
rollbacks[1]:
  - name: unpause db
    activity_type: action
    provider:
      type: native
      plugin: docker
      function: unpause
      arguments:
        container: demo-postgres
"#;

/// The dry-run plan carries a `scope` summary for the blast-radius preview:
/// the declared note, the targeted fault actions (probes excluded; only
/// identifying arguments surface as targets), the guards and the fault cap.
#[tokio::test]
async fn dry_run_scope_summarizes_targets_and_guards() {
    let srv = spawn_server().await;
    let registry_id = register_toon(&srv.base, SCOPE_TOON).await;

    let resp = reqwest::Client::new()
        .post(format!("{}/api/runs/dry-run", srv.base))
        .json(&json!({"registry_id": registry_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], true, "{body}");

    let scope = &body["plan"]["scope"];
    assert_eq!(scope["blast_radius"], "demo stack only", "{body}");
    assert_eq!(scope["max_concurrent_faults"], 2, "{body}");
    assert_eq!(scope["only_measures"], false, "{body}");

    let actions = scope["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "probe steps are excluded: {body}");
    assert_eq!(actions[0]["step"], "pause db");
    assert_eq!(actions[0]["provider"], "docker");
    assert_eq!(actions[0]["action"], "pause");
    // Only identifying arguments surface as targets — `duration_s` does not.
    assert_eq!(actions[0]["targets"], json!({"container": "demo-postgres"}));

    let guards = scope["guards"].as_array().unwrap();
    assert_eq!(guards.len(), 1);
    assert_eq!(guards[0]["name"], "latency guard");
    assert_eq!(guards[0]["probe"], "p95");
    assert_eq!(guards[0]["min_breaches"], 2);
}

/// Definitions without a declared blast radius, guards or fault cap still
/// get a scope block — with nulls and empty lists, not a missing field.
#[tokio::test]
async fn dry_run_scope_defaults_when_nothing_declared() {
    let srv = spawn_server().await;
    let registry_id = register_run_def(&srv.base).await;

    let resp = reqwest::Client::new()
        .post(format!("{}/api/runs/dry-run", srv.base))
        .json(&json!({"registry_id": registry_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["valid"], true, "{body}");

    let scope = &body["plan"]["scope"];
    assert!(scope.is_object(), "scope is always present: {body}");
    assert_eq!(scope["blast_radius"], Value::Null, "{body}");
    assert_eq!(scope["max_concurrent_faults"], Value::Null, "{body}");
    assert_eq!(scope["guards"], json!([]), "{body}");
    // RUN_TOON's three native noops are actions with no targets.
    let actions = scope["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 3, "{body}");
    assert_eq!(actions[0]["provider"], "test");
    assert_eq!(actions[0]["action"], "noop");
    assert_eq!(actions[0]["targets"], json!({}));
}

/// `POST /api/runs/stop-all` e-stops every active run — queued/running runs
/// are cancelled (mid-method or before start), gated runs are cancelled
/// before dispatch — and is a no-op 200 when nothing is active.
#[tokio::test]
async fn stop_all_halts_every_active_run() {
    let (srv, hold) = spawn_server_with_held_activity().await;
    let client = reqwest::Client::new();

    // Keep one provider blocked and one run parked in pending_approval.
    // Neither can become terminal before the stop-all request is persisted.
    let gated_reg = register_run_def(&srv.base).await;
    let resp = client
        .post(format!("{}/api/runs", srv.base))
        .json(&json!({"registry_id": gated_reg}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 202);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["state"], "pending_approval", "{body}");
    let gated = body["run_id"].as_str().unwrap().to_string();

    let stop_reg = register_toon(&srv.base, STOP_TOON).await;
    let run_a = enqueue_approved(&srv, &stop_reg).await;
    hold.wait_until_entered().await;

    let resp = client
        .post(format!("{}/api/runs/stop-all", srv.base))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["requested"], 2, "{body}");
    assert_eq!(body["stopped"], 2, "{body}");

    hold.release();

    for id in [&run_a, &gated] {
        let detail = await_terminal_run(&srv.base, id).await;
        assert_eq!(detail["run"]["state"], "aborted", "{detail}");
    }
    // Both halt paths record the stop request on the run's audit trail.
    for id in [&run_a, &gated] {
        let detail = await_terminal_run(&srv.base, id).await;
        let events: Vec<&str> = detail["audit"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["event"].as_str())
            .collect();
        assert!(events.contains(&"stop_requested"), "{id}: {events:?}");
    }

    // Nothing active now: the kill switch is a no-op.
    let resp = client
        .post(format!("{}/api/runs/stop-all", srv.base))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["requested"], 0, "{body}");
    assert_eq!(body["stopped"], 0, "{body}");
}
