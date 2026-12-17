use crate::common::*;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// The hint of a gated run that no approval can release: the approval queue,
// the run detail and the dry run say so, with what to do, and name no one.

/// A harmless fault the test harness leaves unbound: the daemon treats it
/// as tier T3 whatever its environment.
const UNBOUND_TOON: &str = "
title: unbound hint step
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

/// Make the users `people` (name, role) and return a bearer token each.
async fn tokens(srv: &TestServer, people: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for (name, role) in people {
        add_user(srv, name, &format!("{name}-password-1"), role, false).await;
        let (token, _) = add_token(srv, &format!("u-{name}"), &format!("t-{name}")).await;
        out.push(token);
    }
    out
}

/// Register `toon` as `token`; returns its registry id.
async fn register(base: &str, token: &str, toon: &str) -> String {
    let (status, body) = post_auth(base, "/api/runs/validate", token, json!({"toon": toon})).await;
    assert_eq!(status, 200, "{body}");
    body["registry_id"].as_str().unwrap().to_string()
}

/// Ask for a run of `registry_id` in `env` as `token`; returns (run id, tier).
async fn ask(base: &str, token: &str, registry_id: &str, env: &str) -> (String, String) {
    let (status, body) = post_auth(
        base,
        "/api/runs",
        token,
        json!({"registry_id": registry_id, "env": env}),
    )
    .await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["state"], "pending_approval", "{body}");
    let run_id = body["run_id"].as_str().unwrap().to_string();
    (run_id, body["tier"].as_str().unwrap().to_string())
}

/// The `cannot_approve` of the run in the queue, as `token` reads it. The
/// field is always there: `null` when an approval can release the run.
async fn queue_hint(base: &str, token: &str, run_id: &str) -> Value {
    let (status, body) = get_auth(base, "/api/approvals", token).await;
    assert_eq!(status, 200, "{body}");
    let row = body["queue"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["run_id"] == run_id)
        .unwrap_or_else(|| panic!("run {run_id} is not in the queue: {body}"))
        .clone();
    row.get("cannot_approve")
        .cloned()
        .unwrap_or_else(|| panic!("the row has no cannot_approve: {row}"))
}

/// The `cannot_approve` of the run detail, as `token` reads it.
async fn detail_hint(base: &str, token: &str, run_id: &str) -> Value {
    let (status, body) = get_auth(base, &format!("/api/runs/{run_id}"), token).await;
    assert_eq!(status, 200, "{body}");
    body["approval"]
        .get("cannot_approve")
        .cloned()
        .unwrap_or_else(|| panic!("the approval has no cannot_approve: {body}"))
}

/// The hint names none of `names`: it shows no one what they could not
/// read before.
fn assert_names_no_one(hint: &Value, names: &[&str]) {
    let text = hint["hint"].as_str().unwrap();
    for name in names {
        assert!(!text.contains(name), "{name} in {hint}");
    }
}

#[tokio::test]
async fn a_t3_run_without_a_second_admin_says_who_is_missing_until_one_exists() {
    let srv = spawn_server().await;
    let people = [
        ("root", "admin"),
        ("anna", "approver"),
        ("boris", "approver"),
        ("vicky", "viewer"),
    ];
    let t = tokens(&srv, &people).await;
    let registry_id = register(&srv.base, &t[0], UNBOUND_TOON).await;
    let (run_id, tier) = ask(&srv.base, &t[0], &registry_id, "dev").await;
    assert_eq!(tier, "T3");

    for reader in [&t[1], &t[3]] {
        for hint in [
            queue_hint(&srv.base, reader, &run_id).await,
            detail_hint(&srv.base, reader, &run_id).await,
        ] {
            assert_eq!(hint["reason"], "approvers", "{hint}");
            let text = hint["hint"].as_str().unwrap();
            assert!(text.contains("tier T3"), "{hint}");
            assert!(text.contains("admin role"), "{hint}");
            assert!(text.contains("\"dev\""), "{hint}");
            assert!(text.contains("break-glass"), "{hint}");
            assert_names_no_one(&hint, &["root", "anna", "boris", "vicky"]);
        }
    }

    // An admin for one environment cannot bind an unbound run to it.
    add_scoped_token(&srv, "petra", "admin", &["dev"]).await;
    let hint = queue_hint(&srv.base, &t[1], &run_id).await;
    assert_eq!(hint["reason"], "approvers", "{hint}");
    let text = hint["hint"].as_str().unwrap();
    assert!(text.contains("every environment"), "{hint}");

    add_scoped_token(&srv, "ruth", "admin", &[]).await;
    assert_eq!(queue_hint(&srv.base, &t[1], &run_id).await, Value::Null);
    assert_eq!(detail_hint(&srv.base, &t[1], &run_id).await, Value::Null);
}

#[tokio::test]
async fn a_bound_t3_run_waits_for_an_admin_of_its_environment() {
    let srv = spawn_server().await;
    let t = tokens(&srv, &[("olga", "operator"), ("anna", "approver")]).await;
    add_scoped_token(&srv, "petra", "admin", &["staging"]).await;
    let registry_id = register(&srv.base, &t[0], RUN_TOON).await;
    let (run_id, tier) = ask(&srv.base, &t[0], &registry_id, "prod").await;
    assert_eq!(tier, "T3");

    let hint = queue_hint(&srv.base, &t[1], &run_id).await;
    assert_eq!(hint["reason"], "approvers", "{hint}");
    assert_eq!(detail_hint(&srv.base, &t[1], &run_id).await, hint);

    add_scoped_token(&srv, "paul", "admin", &["prod"]).await;
    assert_eq!(queue_hint(&srv.base, &t[1], &run_id).await, Value::Null);
    assert_eq!(detail_hint(&srv.base, &t[1], &run_id).await, Value::Null);
}

/// A reader sees who may approve a waiting run: the pages offer Approve
/// only to them.
#[tokio::test]
async fn a_waiting_run_says_which_role_approves_it() {
    let srv = spawn_server().await;
    let t = tokens(&srv, &[("olga", "operator"), ("anna", "approver")]).await;
    let registry_id = register(&srv.base, &t[0], RUN_TOON).await;
    for (env, tier, role) in [("dev", "T1", "approver"), ("prod", "T3", "admin")] {
        let (run_id, found) = ask(&srv.base, &t[0], &registry_id, env).await;
        assert_eq!(found, tier);
        let (_, queue) = get_auth(&srv.base, "/api/approvals", &t[1]).await;
        let row = queue["queue"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["run_id"] == run_id.as_str())
            .unwrap_or_else(|| panic!("{run_id} is not in {queue}"));
        assert_eq!(row["approver_role"], role, "{row}");
        let (_, run) = get_auth(&srv.base, &format!("/api/runs/{run_id}"), &t[1]).await;
        assert_eq!(run["approval"]["request"]["approver_role"], role, "{run}");
    }
}

#[tokio::test]
async fn a_run_an_approver_can_release_has_no_hint() {
    let srv = spawn_server().await;
    let t = tokens(&srv, &[("root", "admin"), ("anna", "approver")]).await;
    let registry_id = register(&srv.base, &t[0], RUN_TOON).await;
    let (run_id, tier) = ask(&srv.base, &t[0], &registry_id, "dev").await;
    assert_eq!(tier, "T1");

    assert_eq!(queue_hint(&srv.base, &t[1], &run_id).await, Value::Null);
    assert_eq!(detail_hint(&srv.base, &t[1], &run_id).await, Value::Null);
}

#[tokio::test]
async fn a_run_with_no_approver_left_but_its_requester_says_so_until_one_exists() {
    let srv = spawn_server().await;
    let t = tokens(&srv, &[("root", "admin"), ("vicky", "viewer")]).await;
    let registry_id = register(&srv.base, &t[0], RUN_TOON).await;
    let (run_id, tier) = ask(&srv.base, &t[0], &registry_id, "dev").await;
    assert_eq!(tier, "T1");

    // The only admin asked for the run, and no one approves their own run.
    let hint = queue_hint(&srv.base, &t[1], &run_id).await;
    assert_eq!(hint["reason"], "approvers", "{hint}");
    let text = hint["hint"].as_str().unwrap();
    assert!(text.contains("one approval from an approver"), "{hint}");
    assert!(text.contains("\"dev\""), "{hint}");
    assert_names_no_one(&hint, &["root", "vicky", "anna", "boris"]);

    // An approver who may act only in staging cannot approve a run in dev.
    add_scoped_token(&srv, "anna", "approver", &["staging"]).await;
    let hint = detail_hint(&srv.base, &t[1], &run_id).await;
    assert_eq!(hint["reason"], "approvers", "{hint}");

    // An approver for every environment can.
    add_scoped_token(&srv, "boris", "approver", &[]).await;
    assert_eq!(queue_hint(&srv.base, &t[1], &run_id).await, Value::Null);
    assert_eq!(detail_hint(&srv.base, &t[1], &run_id).await, Value::Null);
}

#[tokio::test]
async fn a_dry_run_says_before_the_start_when_no_one_could_approve_the_run() {
    let srv = spawn_server().await;
    let t = tokens(&srv, &[("olga", "operator"), ("anna", "approver")]).await;
    let unbound = register(&srv.base, &t[0], UNBOUND_TOON).await;
    let bound = register(&srv.base, &t[0], RUN_TOON).await;

    let dry_run = |registry_id: String| {
        let token = t[0].clone();
        let base = srv.base.clone();
        async move {
            let (status, body) = post_auth(
                &base,
                "/api/runs/dry-run",
                &token,
                json!({"registry_id": registry_id, "env": "dev"}),
            )
            .await;
            assert_eq!(status, 200, "{body}");
            body["execution_context"].clone()
        }
    };

    let context = dry_run(unbound.clone()).await;
    assert_eq!(context["tier"], "T3", "{context}");
    let hint = &context["cannot_approve"];
    assert_eq!(hint["reason"], "approvers", "{context}");
    assert!(
        hint["hint"].as_str().unwrap().contains("admin role"),
        "{context}"
    );
    add_scoped_token(&srv, "root", "admin", &[]).await;
    let context = dry_run(unbound).await;
    assert_eq!(context["cannot_approve"], Value::Null, "{context}");

    let context = dry_run(bound).await;
    assert_eq!(context["tier"], "T1", "{context}");
    assert_eq!(
        context.get("cannot_approve"),
        Some(&Value::Null),
        "{context}"
    );
}
