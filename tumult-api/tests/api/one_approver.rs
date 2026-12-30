//! One person approves a run, and the run starts. A tier T3 run needs an
//! admin, who did not ask for it where nothing says that it is no
//! production: the approval binds that exact plan to its
//! environment and target, so no bindings file is edited, and it covers
//! that one run. Each test runs on a real lake in a temp dir.

use crate::common::*;
use crate::runs::PROBE_ONLY_TOON;
use serde_json::{json, Value};
use tumult_lake::{ApprovalDecision, Store};

/// A harmless fault the test harness leaves unbound: the daemon treats it
/// as tier T3 whatever its environment.
const UNBOUND_TOON: &str = "
title: unbound step of one approver
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: rollback-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

/// A server with the operator who asks and the people who may decide.
pub(crate) struct People {
    pub(crate) srv: TestServer,
    /// Asks for the runs.
    pub(crate) olga: String,
    /// An approver.
    pub(crate) anna: String,
    /// An admin.
    pub(crate) root: String,
}

pub(crate) async fn people(srv: TestServer) -> People {
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let anna = add_scoped_token(&srv, "anna", "approver", &[]).await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    People {
        srv,
        olga,
        anna,
        root,
    }
}

pub(crate) async fn register(base: &str, token: &str, toon: &str) -> String {
    let (status, body) = post_auth(base, "/api/runs/validate", token, json!({"toon": toon})).await;
    assert_eq!(status, 200, "{body}");
    let id = body["registry_id"].as_str();
    id.unwrap_or_else(|| panic!("{body}")).to_string()
}

/// Ask for a run of `registry_id` in `env` as `token`; it waits as tier T3.
pub(crate) async fn ask_t3(base: &str, token: &str, registry_id: &str, env: &str) -> String {
    let body = json!({"registry_id": registry_id, "env": env});
    let (status, body) = post_auth(base, "/api/runs", token, body).await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["state"], "pending_approval", "{body}");
    assert_eq!(body["tier"], "T3", "{body}");
    body["run_id"].as_str().unwrap().to_string()
}

pub(crate) async fn approve(base: &str, token: &str, run_id: &str) -> (u16, Value) {
    let shown = shown_with(base, token, run_id, json!({})).await;
    post_auth(base, &format!("/api/runs/{run_id}/approve"), token, shown).await
}

/// `body` with the pin and the binding number that a page shows of the
/// request of the run `run_id` now: what Krönika sends with a release.
pub(crate) async fn shown_with(base: &str, token: &str, run_id: &str, mut body: Value) -> Value {
    let (_, detail) = get_auth(base, &format!("/api/runs/{run_id}"), token).await;
    let request = &detail["approval"]["request"];
    if request["binding"].is_number() {
        body["pin"] = request["pin_hash"].clone();
        body["binding"] = request["binding"].clone();
    }
    body
}

/// [`shown_with`] on a server without sign-in.
pub(crate) async fn shown_without_sign_in(base: &str, run_id: &str) -> Value {
    let (_, detail) = get(base, &format!("/api/runs/{run_id}")).await;
    let request = &detail["approval"]["request"];
    json!({"pin": request["pin_hash"], "binding": request["binding"]})
}

/// A bound plan whose method and steady state only probe, with `beside`. Its
/// probe of the method fails, so a rollback of it would run.
#[cfg(unix)]
fn probes_and(beside: &str) -> String {
    format!(
        "title: probes and more\nsteady_state_hypothesis:\n  title: is there\n  probes[1]:\n    \
         - name: there\n      activity_type: probe\n      provider:\n        type: process\n        \
         path: \"true\"\nmethod[1]:\n  - name: look\n    activity_type: probe\n    provider:\n      \
         type: process\n      path: \"false\"\n{beside}"
    )
}

/// An admin bound both plans to every environment. The one with a rollback
/// and a control that act waits for a person, and nothing of it ran before;
/// the one that only measures starts at once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_nobody_approves_runs_no_action() {
    let dir = tempfile::tempdir().unwrap();
    let mark = |name: &str| dir.path().join(name);
    let leaves = |name: &str| {
        format!(
            "    provider:\n      type: process\n      path: touch\n      arguments[1]: \"{}\"\n",
            mark(name).display()
        )
    };
    let acts = probes_and(&format!(
        "rollbacks[1]:\n  - name: undo\n    activity_type: action\n{}controls[1]:\n  - name: \
         watch\n{}",
        leaves("rollback-ran"),
        leaves("control-ran"),
    ));
    let measures = probes_and("");
    let p = people(spawn_server_with_real_executor(&[&acts, &measures]).await).await;
    let base = &p.srv.base;

    let id = register(base, &p.olga, &acts).await;
    let ask = json!({"registry_id": id, "env": "dev"});
    let (_, seen) = post_auth(base, "/api/runs/dry-run", &p.olga, ask).await;
    assert_eq!(seen["tier"], "T1", "{seen}");
    assert_eq!(seen["needs_approval"], true, "{seen}");
    let run = ask_t3(base, &p.olga, &id, "prod").await;
    assert_eq!(state_of(base, &p.olga, &run).await, "pending_approval");
    assert!(!mark("rollback-ran").exists() && !mark("control-ran").exists());
    assert_eq!(approve(base, &p.root, &run).await.0, 200);
    ended(base, &p.olga, &run).await;
    assert!(mark("rollback-ran").exists() && mark("control-ran").exists());

    let id = register(base, &p.olga, &measures).await;
    let ask = json!({"registry_id": id, "env": "prod"});
    let (status, asked) = post_auth(base, "/api/runs", &p.olga, ask).await;
    assert_eq!(
        (status, &asked["state"]),
        (202, &json!("queued")),
        "{asked}"
    );
    let done = ended(base, &p.olga, asked["run_id"].as_str().unwrap()).await;
    assert_eq!(done["approval"]["request"], Value::Null, "{done}");
}

async fn state_of(base: &str, token: &str, run_id: &str) -> String {
    let body = detail(base, token, run_id).await;
    body["run"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

pub(crate) async fn detail(base: &str, token: &str, run_id: &str) -> Value {
    let (status, body) = get_auth(base, &format!("/api/runs/{run_id}"), token).await;
    assert_eq!(status, 200, "{body}");
    body
}

/// The detail of the run once it ended.
pub(crate) async fn ended(base: &str, token: &str, run_id: &str) -> Value {
    for _ in 0..1200 {
        let body = detail(base, token, run_id).await;
        let state = body["run"]["state"].as_str().unwrap_or_default();
        if tumult_lake::run_state::TERMINAL.contains(&state) {
            return body;
        }
        // sleep: poll interval while the run finishes
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("run {run_id} did not end");
}

/// What the audit trail of the run `done` keeps of its approval.
fn approved_detail(done: &Value) -> &str {
    done["audit"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["event"] == "approved")
        .unwrap_or_else(|| panic!("no approval in the audit trail: {done}"))["detail"]
        .as_str()
        .unwrap_or_default()
}

/// The run still waits and no one's decision is on record.
async fn assert_untouched(base: &str, token: &str, run_id: &str) {
    let body = detail(base, token, run_id).await;
    assert_eq!(body["run"]["state"], "pending_approval", "{body}");
    assert_eq!(body["approval"]["decisions"], json!([]), "{body}");
}

/// Make the stored request of `run_id` the one an older version stored for
/// tier T3, with the approvals of `approvers` on record.
async fn as_an_older_version_stored_it(srv: &TestServer, run_id: &str, approvers: &[&str]) {
    let id = run_id.to_string();
    let approvers: Vec<String> = approvers.iter().map(|a| (*a).to_string()).collect();
    exec_write(srv, move |writer| {
        writer
            .execute(
                &format!("UPDATE approval_requests SET quorum_required = 2 WHERE run_id = '{id}'"),
                [],
            )
            .map_err(|e| e.to_string())?;
        for approver in approvers {
            writer
                .insert_approval_decision(&ApprovalDecision {
                    run_id: id.clone(),
                    approver,
                    decision: "approved".into(),
                    note: None,
                    decided_at_ns: now_ns(),
                    outside_production: false,
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn one_admin_approves_an_unbound_run_and_it_runs_to_the_end() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let bindings = p.srv.db_path.with_extension("execution-bindings.json");
    let before = std::fs::read(&bindings).unwrap();
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "queued", "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    let request = &done["approval"]["request"];
    assert_eq!(request["quorum_required"], 1, "{done}");
    assert_eq!(request["approved_count"], 1, "{done}");
    assert_eq!(request["env"], "dev", "{done}");
    assert!(request["consumed_at_ns"].is_number(), "{done}");
    assert_eq!(done["approval"]["decisions"][0]["approver"], "root");
    assert_eq!(
        std::fs::read(&bindings).unwrap(),
        before,
        "the approval edits no bindings file"
    );
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    assert!(reader.verify_run_audit_chain(&run_id).unwrap());
}

#[tokio::test]
async fn the_audit_trail_says_what_an_approval_bound_and_the_note_of_the_approver() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    for (target, bound) in [(None, "none"), (Some("orders"), "\"orders\"")] {
        let mut body = json!({"registry_id": registry_id, "env": "dev"});
        if let Some(target) = target {
            body["target"] = json!(target);
        }
        let (_, body) = post_auth(base, "/api/runs", &p.olga, body).await;
        let run_id = body["run_id"].as_str().unwrap().to_string();
        let path = format!("/api/runs/{run_id}/approve");
        let (status, body) = post_auth(
            base,
            &path,
            &p.root,
            shown_with(base, &p.root, &run_id, json!({"note": "read it"})).await,
        )
        .await;
        assert_eq!(status, 200, "{body}");

        let done = ended(base, &p.olga, &run_id).await;

        let pin = done["approval"]["request"]["pin_hash"].as_str().unwrap();
        assert_eq!(
            approved_detail(&done),
            format!(
                "binds plan {pin} to environment \"dev\" and target {bound} for this run; \
                 note: read it"
            )
        );
    }

    // A run with a binding is not bound again: the note stands alone.
    let bound = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &bound, "prod").await;
    let path = format!("/api/runs/{run_id}/approve");
    let (status, body) = post_auth(
        base,
        &path,
        &p.root,
        shown_with(base, &p.root, &run_id, json!({"note": "read it"})).await,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(approved_detail(&done), "read it");
}

#[tokio::test]
async fn one_admin_approves_a_production_run_on_a_daemon_without_an_autopilot_policy() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
}

#[tokio::test]
async fn an_approver_who_is_no_admin_cannot_approve_a_t3_run() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::WARN);

    let (status, body) = approve(base, &p.anna, &run_id).await;

    assert_eq!(status, 403, "{body}");
    let logs = capture.snapshot().raw;
    assert!(logs.contains("approver_not_allowed"), "{logs}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("tier T3"), "{body}");
    assert!(error.contains("admin"), "{body}");
    assert_untouched(base, &p.root, &run_id).await;

    // An approver may still refuse it.
    let path = format!("/api/runs/{run_id}/reject");
    let (status, body) = post_auth(base, &path, &p.anna, json!({})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "rejected", "{body}");
}

#[tokio::test]
async fn the_admin_who_asked_for_a_t3_run_cannot_approve_it() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.root, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.root, &registry_id, "dev").await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 403, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("another person has to approve it"),
        "{body}"
    );
    assert_untouched(base, &p.olga, &run_id).await;
}

#[tokio::test]
async fn an_approval_covers_one_run_and_the_next_run_of_the_plan_waits_again() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    let first = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let (status, body) = approve(base, &p.root, &first).await;
    assert_eq!(status, 200, "{body}");
    ended(base, &p.olga, &first).await;

    let second = ask_t3(base, &p.olga, &registry_id, "dev").await;

    assert_untouched(base, &p.olga, &second).await;
}

/// The plan of a waiting run is changed behind it; an approver who has not
/// seen the change does not start it.
#[tokio::test]
async fn a_plan_that_changed_since_the_request_waits_for_a_new_approval() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let changed = UNBOUND_TOON.replace("function: noop", "function: other");
    exec_write(&p.srv, move |writer| {
        writer
            .execute(
                &format!(
                    "UPDATE run_registry SET definition_toon = '{changed}' \
                     WHERE id = '{registry_id}'"
                ),
                [],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["changed"], json!(["the plan"]), "{body}");
    assert_untouched(base, &p.olga, &run_id).await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(
        status, 200,
        "a new approval binds the plan as it is: {body}"
    );
}

#[tokio::test]
async fn a_request_stored_with_a_quorum_of_two_is_released_by_one_admin() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    as_an_older_version_stored_it(&p.srv, &run_id, &[]).await;

    // While it waits, every reader is told one approval is enough.
    let waiting = detail(base, &p.olga, &run_id).await;
    let request = &waiting["approval"]["request"];
    assert_eq!(request["quorum_required"], 1, "{waiting}");
    let (_, queue) = get_auth(base, "/api/approvals", &p.olga).await;
    assert_eq!(queue["queue"][0]["quorum_required"], 1, "{queue}");

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "queued", "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    // Once it ended, the request says what it was stored with.
    assert_eq!(done["approval"]["request"]["quorum_required"], 2, "{done}");
}

#[tokio::test]
async fn a_request_with_one_of_two_approvals_is_released_by_the_same_admin_or_another() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    for earlier in ["root", "anna"] {
        let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
        as_an_older_version_stored_it(&p.srv, &run_id, &[earlier]).await;
        // The approval on record does not start the run by itself.
        let waiting = detail(base, &p.olga, &run_id).await;
        assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");

        let (status, body) = approve(base, &p.root, &run_id).await;

        assert_eq!(status, 200, "approved before by {earlier}: {body}");
        assert_eq!(body["state"], "queued", "{body}");
        let done = ended(base, &p.olga, &run_id).await;
        assert_eq!(done["run"]["state"], "passed", "{done}");
        let decisions = done["approval"]["decisions"].as_array().unwrap();
        let expected = if earlier == "root" { 1 } else { 2 };
        assert_eq!(decisions.len(), expected, "{done}");
    }
}

#[tokio::test]
async fn an_approval_given_while_the_run_queue_was_full_starts_the_run_when_given_again() {
    let (srv, hold) = spawn_server_with_held_activity().await;
    let p = people(srv).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    // Runs that only read need no approval. They wait until `hold` is let go.
    let held = json!({"registry_id": register(base, &p.olga, PROBE_ONLY_TOON).await});
    let mut waiting = Vec::new();
    loop {
        let (status, body) = post_auth(base, "/api/runs", &p.olga, held.clone()).await;
        if status == 429 {
            break;
        }
        assert_eq!(status, 202, "{body}");
        waiting.push(body["run_id"].as_str().unwrap().to_string());
        assert!(waiting.len() < 20, "the queue never fills");
        if waiting.len() == 1 {
            hold.wait_until_entered().await;
        }
    }

    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 429, "{body}");
    hold.release();
    for id in &waiting {
        ended(base, &p.olga, id).await;
    }
    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    let decisions = done["approval"]["decisions"].as_array().unwrap();
    assert_eq!(decisions.len(), 1, "{done}");
}

/// The request is used behind the approver, so the queue refuses the run
/// after the approval is on record.
#[tokio::test]
async fn an_approval_that_comes_too_late_says_why_the_run_does_not_start() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;
    let id = run_id.clone();
    exec_write(&p.srv, move |writer| {
        writer
            .execute(
                &format!("UPDATE approval_requests SET consumed_at_ns = 1 WHERE run_id = '{id}'"),
                [],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 409, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("already consumed"), "{body}");
}

/// The environment of an unbound run is only what its requester says, so a
/// user who may act in some environments cannot bind it.
#[tokio::test]
async fn an_admin_with_environment_scopes_approves_a_bound_t3_run_but_not_an_unbound_one() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let scoped = add_scoped_token(&p.srv, "petra", "admin", &["prod"]).await;
    let unbound = register(base, &p.olga, UNBOUND_TOON).await;
    let run_id = ask_t3(base, &p.olga, &unbound, "prod").await;

    let (status, body) = approve(base, &scoped, &run_id).await;

    assert_eq!(status, 403, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("No admin bound this plan"), "{body}");
    assert!(error.contains("every environment"), "{body}");
    assert_untouched(base, &p.root, &run_id).await;

    let bound = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &bound, "prod").await;
    let (status, body) = approve(base, &scoped, &run_id).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "queued", "{body}");
}

/// The limits of the autopilot policy hold for a run a person asked for:
/// an approval never overrides a veto, and break-glass still does.
#[tokio::test]
async fn a_veto_of_the_autopilot_policy_holds_an_approved_run() {
    for (policy, rule) in [
        ("[autopilot]\nenabled = false\n", "policy.enabled"),
        (
            "[autopilot]\nenabled = true\nmax_runs_per_day = 0\n",
            "budget.daily_runs_remaining",
        ),
        (
            "[autopilot]\nenabled = true\nrequire_enrollment = true\n",
            "target.enrolled",
        ),
    ] {
        let p = people(spawn_server_with_autopilot_policy(policy, &[]).await).await;
        let base = &p.srv.base;
        let registry_id = register(base, &p.olga, RUN_TOON).await;
        let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;

        let (status, body) = approve(base, &p.root, &run_id).await;

        assert_eq!(status, 422, "{body}");
        assert_eq!(body["rule"], rule, "{body}");
        assert_untouched(base, &p.root, &run_id).await;
    }
}

/// The limits of a policy that did not load are not known.
#[tokio::test]
async fn a_policy_that_did_not_load_refuses_a_t3_approval_and_no_other() {
    let p = people(spawn_server_with_a_broken_autopilot_policy().await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;
    let (_, queue) = get_auth(base, "/api/approvals", &p.root).await;
    assert_eq!(
        queue["queue"][0]["cannot_approve"]["reason"], "autopilot_policy",
        "{queue}"
    );
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::WARN);

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 422, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("KRONIKA_AUTOPILOT_POLICY"), "{body}");
    let logs = capture.snapshot().raw;
    assert!(logs.contains("autopilot_policy_broken"), "{logs}");
    assert_untouched(base, &p.root, &run_id).await;

    let body = json!({"registry_id": registry_id, "env": "dev"});
    let (_, body) = post_auth(base, "/api/runs", &p.olga, body).await;
    assert_eq!(body["tier"], "T1", "{body}");
    let (status, body) = approve(base, &p.anna, body["run_id"].as_str().unwrap()).await;
    assert_eq!(status, 200, "{body}");
}

/// What the policy asks before the autopilot acts on its own does not hold
/// a run that a person asked for and an admin approved.
#[tokio::test]
async fn the_limits_of_autonomy_do_not_hold_an_approved_run() {
    let policy = "[autopilot]\nenabled = true\nenact_tiers = []\nrequire_guard = true\n";
    let p = people(spawn_server_with_autopilot_policy(policy, &[]).await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert!(
        approved_detail(&done).starts_with("policy_hash "),
        "the audit names the policy: {done}"
    );
}

/// Ask for a run of `registry_id` in `env` with the token for MCP `token`,
/// as the MCP server does for an agent named `client`.
pub(crate) async fn ask_through_mcp(
    base: &str,
    token: &str,
    client: &str,
    registry_id: &str,
) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/runs"))
        .header("Authorization", format!("Bearer {token}"))
        .header(
            "Tumult-Agent-Client",
            reqwest::header::HeaderValue::from_bytes(client.as_bytes()).unwrap(),
        )
        .json(&json!({"registry_id": registry_id, "env": "dev"}))
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

#[tokio::test]
async fn a_run_asked_for_through_mcp_names_its_user_who_cannot_approve_it() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let ida = add_scoped_token(&p.srv, "ida", "admin", &[]).await;
    let (status, made) = post_auth(
        base,
        "/api/tokens",
        &p.root,
        json!({"name": "agent of root", "kind": "mcp"}),
    )
    .await;
    assert_eq!(status, 201, "{made}");
    let agent = made["token"].as_str().unwrap().to_string();
    let registry_id = register(base, &p.root, crate::agent_policy::WHOLE_FAULT).await;

    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let (status, asked) = ask_through_mcp(
        base,
        &agent,
        "code\t \u{202E}agent\u{200B} (admin)",
        &registry_id,
    )
    .await;
    let logs = capture.snapshot();
    assert_eq!(status, 202, "{asked}");
    assert_eq!(asked["tier"], "T3", "{asked}");
    let run_id = asked["run_id"].as_str().unwrap().to_string();
    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 403, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("another person has to approve it"),
        "{body}"
    );
    assert_untouched(base, &p.olga, &run_id).await;
    let (status, body) = approve(base, &ida, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    let trail = done["audit"].as_array().unwrap();
    let requested = trail
        .iter()
        .find(|event| event["event"] == "requested")
        .unwrap_or_else(|| panic!("no request in the audit trail: {done}"));
    assert_eq!(requested["actor"], "root", "{done}");
    let through = trail
        .iter()
        .find(|event| event["event"] == "through_agent")
        .unwrap_or_else(|| panic!("the trail does not say an agent asked: {done}"));
    assert_eq!(through["actor"], "root", "{done}");
    // No parenthesis of the stated name can look like the mark.
    assert_eq!(
        through["detail"], "client code agent admin (as stated)",
        "{done}"
    );
    let lines = logs.named("api.run.through_agent");
    assert_eq!(lines.len(), 1, "{}", logs.raw);
    assert_eq!(lines[0]["enduser.id"], "u-root", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.token.id"], made["id"], "{}", logs.raw);
    assert_eq!(
        lines[0]["mcp.client.name"], "code agent admin",
        "{}",
        logs.raw
    );
    assert!(!logs.raw.contains(&agent), "the log shows no token");
}

#[tokio::test]
async fn a_queued_run_asked_for_through_mcp_writes_the_audit_line_of_the_daemon() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let (status, made) = post_auth(
        base,
        "/api/tokens",
        &p.olga,
        json!({"name": "agent of olga", "kind": "mcp"}),
    )
    .await;
    assert_eq!(status, 201, "{made}");
    let agent = made["token"].as_str().unwrap().to_string();
    let registry_id = register(base, &p.olga, crate::runs::PROBE_ONLY_TOON).await;

    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let (status, asked) = ask_through_mcp(base, &agent, "code agent", &registry_id).await;
    let logs = capture.snapshot();

    assert_eq!(status, 202, "{asked}");
    assert_eq!(asked["state"], "queued", "{asked}");
    let lines = logs.named("api.run.through_agent");
    assert_eq!(lines.len(), 1, "{}", logs.raw);
    assert_eq!(lines[0]["enduser.id"], "u-olga", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.token.id"], made["id"], "{}", logs.raw);
    assert_eq!(lines[0]["tumult.run.id"], asked["run_id"], "{}", logs.raw);
}
