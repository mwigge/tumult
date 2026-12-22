//! What the daemon says to a dry run: the tier, who approves it, the tools
//! and each refusal with its rule. It starts nothing and stores nothing.
//! The server has the executor and the checks of the daemon.

use serde_json::{json, Value};
use tumult_lake::Store;

use crate::approval_binding::{Tools, PLUGIN_TOON};
use crate::common::*;
use crate::one_approver::{approve, ask_t3, ended, people, register, People};

async fn asked(tools: &Tools) -> People {
    people(spawn_server_under_the_policy_file(tools.policy_file()).await).await
}

async fn dry_run(p: &People, token: &str, toon: &str) -> (String, Value) {
    let registry_id = register(&p.srv.base, &p.olga, toon).await;
    let body = json!({"registry_id": registry_id, "env": "dev"});
    let (status, body) = post_auth(&p.srv.base, "/api/runs/dry-run", token, body).await;
    assert_eq!(status, 200, "{body}");
    (registry_id, body)
}

/// The rules of the refusals of `body`, each with what it stops.
fn rules(body: &Value) -> Vec<(&str, &str)> {
    body["refusals"]
        .as_array()
        .expect("the refusals")
        .iter()
        .map(|refusal| {
            let text = |key: &str| refusal[key].as_str().expect("text");
            (text("rule"), text("stops"))
        })
        .collect()
}

/// How many rows each table that a run writes has.
fn rows_of_runs(p: &People) -> Vec<Value> {
    let sql = "SELECT (SELECT count(*) FROM runs) AS runs, \
               (SELECT count(*) FROM run_audit) AS audit, \
               (SELECT count(*) FROM run_registry) AS registry, \
               (SELECT count(*) FROM run_execution_pins) AS pins, \
               (SELECT count(*) FROM approval_requests) AS requests, \
               (SELECT count(*) FROM experiments) AS experiments";
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    reader.query_json_rows(sql).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_gives_the_tier_the_approver_and_the_tools_and_stores_nothing() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    register(&p.srv.base, &p.olga, PLUGIN_TOON).await;
    let before = rows_of_runs(&p);
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    let (registry_id, body) = dry_run(&p, &p.olga, PLUGIN_TOON).await;

    let logs = capture.snapshot();
    assert_eq!(body["allowed"], true, "{body}");
    assert_eq!(body["refusals"], json!([]), "{body}");
    assert_eq!(body["tier"], "T3", "{body}");
    assert_eq!(body["needs_approval"], true, "{body}");
    assert_eq!(body["approver_role"], "admin", "{body}");
    let digest = tumult_plugin::tree::folder_digest(&tools.plugin()).unwrap();
    assert_eq!(body["tools"]["admin-plugin"], digest, "{body}");
    assert!(!body.to_string().contains(tools.folder()), "{body}");
    assert_eq!(rows_of_runs(&p), before);
    assert_eq!(tools.said(), "", "no step ran");
    let lines = logs.named("api.run.dry_run");
    assert_eq!(lines.len(), 1, "{}", logs.raw);
    assert_eq!(lines[0]["enduser.id"], "u-olga", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.registry.id"], json!(registry_id));
    assert_eq!(lines[0]["tumult.run.tier"], "T3", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.run.allowed"], true, "{}", logs.raw);
}

/// A step that no entry of the policy allows, and a plugin no one provides.
const REFUSED_TOON: &str = "
title: steps the daemon refuses
method[2]:
  - name: free-step
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: free
  - name: unknown-tool
    activity_type: action
    provider:
      type: script
      plugin: not-there
      function: say
rollbacks[1]:
  - name: rest
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: nothing to undo
";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_names_each_refusal_with_its_rule_and_the_run_is_refused_for_it() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let base = &p.srv.base;
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    let (registry_id, body) = dry_run(&p, &p.olga, REFUSED_TOON).await;

    let logs = capture.snapshot();
    assert_eq!(body["valid"], true, "{body}");
    assert_eq!(body["allowed"], false, "{body}");
    assert_eq!(
        rules(&body),
        [
            ("definition", "run"),
            ("tool.process_not_listed", "run"),
            ("tool.plugin_not_provided", "run"),
        ],
        "{body}"
    );
    let reasons = body["refusals"].to_string();
    assert!(reasons.contains("activity 'free-step'"), "{body}");
    assert!(reasons.contains("activity 'unknown-tool'"), "{body}");
    assert!(!body.to_string().contains(tools.folder()), "{body}");
    let line = &logs.named("api.run.dry_run")[0];
    assert_eq!(
        line["tumult.run.refused_by"],
        "definition,tool.process_not_listed,tool.plugin_not_provided"
    );
    assert_eq!(line["tumult.run.allowed"], false);

    // The run it speaks of ends with the first of these refusals.
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let (status, approved) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{approved}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "failed", "{done}");
    assert_eq!(
        done["run"]["error"], body["refusals"][0]["reason"],
        "{done}"
    );
}

/// The policy file is there and can not be taken: no tool is known.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_policy_that_is_not_taken_refuses_a_dry_run_and_a_request_and_names_no_folder() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let registry_id = register(&p.srv.base, &p.olga, PLUGIN_TOON).await;
    std::fs::write(tools.policy_file(), "not a policy").unwrap();
    let ask = json!({"registry_id": registry_id, "env": "dev"});

    let (_, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    let (status, refused) = post_auth(&p.srv.base, "/api/runs", &p.olga, ask).await;

    assert_eq!(body["allowed"], false, "{body}");
    assert_eq!(rules(&body), [("definition", "run")], "{body}");
    let reason = body["refusals"][0]["reason"].as_str().unwrap();
    assert!(reason.starts_with(tumult_exec::POLICY_NOT_TAKEN), "{body}");
    assert_eq!(body["tools"], json!({}), "{body}");
    assert_eq!(status, 422, "{refused}");
    assert_eq!(refused["error"], reason, "{refused}");
    for answer in [&body, &refused] {
        assert!(!answer.to_string().contains(tools.folder()), "{answer}");
    }
}

/// A plan that names a secret file of the host the policy does not list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_never_gives_a_secret_and_refuses_one_the_policy_does_not_list() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let secrets = tools.secret_folder("the-secret-value");
    let toon = format!(
        "secrets:\n  account:\n    token:\n      type: file\n      path: {}\n{}",
        secrets.join("token").display(),
        PLUGIN_TOON.replace("nothing to undo", "\"${account.token}\"")
    );
    let listed = register_directly(&p, &toon).await;
    let ask = json!({"registry_id": listed, "env": "dev"});
    let path = "/api/runs/dry-run";

    let (status, body) = post_auth(&p.srv.base, path, &p.olga, ask.clone()).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], false, "{body}");
    assert_eq!(rules(&body), [("tool.server_source", "run")], "{body}");
    assert!(!body.to_string().contains("the-secret-value"), "{body}");

    tools.list_secrets(&secrets);
    let (status, body) = post_auth(&p.srv.base, path, &p.olga, ask).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
    assert!(!body.to_string().contains("the-secret-value"), "{body}");
}

/// Store the definition `toon`: the API registers none the policy refuses.
async fn register_directly(p: &People, toon: &str) -> String {
    let toon = toon.to_string();
    exec_write(&p.srv, move |writer| {
        writer
            .register_definition(&tumult_lake::RegisteredDefinition {
                id: "reg-secret".into(),
                name: "a plan with a secret".into(),
                definition_toon: toon,
                content_hash: "hash-secret".into(),
                registered_at_ns: 0,
                registered_by: None,
            })
            .map_err(|e| e.to_string())
    })
    .await;
    "reg-secret".into()
}

/// A rule of the autopilot policy holds the approval, not the request.
#[tokio::test]
async fn a_dry_run_says_which_rule_would_hold_the_approval_now() {
    let policy = "[autopilot]\nenabled = false\n";
    let p = people(spawn_server_with_autopilot_policy(policy, &[]).await).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    let ask = |env: &str| json!({"registry_id": registry_id, "env": env});
    let path = "/api/runs/dry-run";

    let (_, prod) = post_auth(&p.srv.base, path, &p.olga, ask("prod")).await;
    let (_, dev) = post_auth(&p.srv.base, path, &p.olga, ask("dev")).await;

    assert_eq!(prod["tier"], "T3", "{prod}");
    assert_eq!(prod["allowed"], true, "{prod}");
    assert_eq!(rules(&prod), [("policy.enabled", "approval")], "{prod}");
    assert_eq!(
        prod["refusals"][0]["reason"],
        "the autopilot policy is turned off"
    );
    assert_eq!(dev["tier"], "T1", "{dev}");
    assert_eq!(dev["approver_role"], "approver", "{dev}");
    assert_eq!(dev["refusals"], json!([]), "{dev}");

    let p = people(spawn_server_with_a_broken_autopilot_policy().await).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "prod"});
    let (_, body) = post_auth(&p.srv.base, path, &p.olga, ask).await;
    assert_eq!(rules(&body), [("autopilot_policy", "approval")], "{body}");
}

#[tokio::test]
async fn a_dry_run_that_only_reads_needs_no_approval_and_one_without_an_environment_has_no_tier() {
    let p = people(spawn_server().await).await;
    let registry_id = register(&p.srv.base, &p.olga, crate::runs::PROBE_ONLY_TOON).await;
    let path = "/api/runs/dry-run";

    let ask = json!({"registry_id": registry_id, "env": "dev"});
    let (_, reads) = post_auth(&p.srv.base, path, &p.olga, ask).await;
    let ask = json!({"registry_id": registry_id});
    let (_, nowhere) = post_auth(&p.srv.base, path, &p.olga, ask).await;

    assert_eq!(reads["tier"], "T0", "{reads}");
    assert_eq!(reads["needs_approval"], false, "{reads}");
    assert_eq!(reads["approver_role"], Value::Null, "{reads}");
    assert_eq!(nowhere["tier"], Value::Null, "{nowhere}");
    assert_eq!(nowhere["needs_approval"], Value::Null, "{nowhere}");
    assert_eq!(nowhere["allowed"], true, "{nowhere}");
}

/// The execution is bound to other environments than the one asked for.
#[tokio::test]
async fn a_dry_run_of_an_execution_bound_elsewhere_is_refused_with_its_rule() {
    let p = people(spawn_server().await).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "lab"});

    let (_, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.olga, ask).await;

    assert_eq!(body["allowed"], false, "{body}");
    assert_eq!(rules(&body), [("execution.not_bound", "run")], "{body}");
    assert_eq!(body["tier"], Value::Null, "{body}");
}
