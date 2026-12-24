//! The steps under an entry of the operator, before the run and after it:
//! the dry run says them, and the run says them once it ended.

use serde_json::json;

use crate::approval_binding::{Tools, PLUGIN_TOON};
use crate::common::*;
use crate::one_approver::{approve, ask_t3, detail, ended, people, register};

const LINE: &str = "activity 'say-it' runs under an allow_plugins entry of the tool policy";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_of_a_plugin_of_the_operator_is_named_before_the_run_and_after_it() {
    let tools = Tools::new();
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, PLUGIN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "dev"});

    let (_, seen) = post_auth(base, "/api/runs/dry-run", &p.olga, ask).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let waits = detail(base, &p.olga, &run_id).await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;

    assert_eq!(seen["operator_steps"], json!([LINE]), "{seen}");
    assert_eq!(waits["operator_steps"], json!([]), "{waits}");
    assert_eq!(tools.said(), "first\n");
    assert_eq!(done["operator_steps"], json!([LINE]), "{done}");
    assert!(!done.to_string().contains(tools.folder()), "{done}");
}

#[tokio::test]
async fn a_run_of_the_tools_tumult_provides_names_no_such_step() {
    let tools = Tools::new();
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let base = &p.srv.base;
    let rests = "
title: a rest
method[1]:
  - name: rest
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: nothing
";
    let registry_id = register(base, &p.olga, rests).await;
    let ask = json!({"registry_id": registry_id, "env": "dev"});

    let (_, seen) = post_auth(base, "/api/runs/dry-run", &p.olga, ask).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;

    assert_eq!(seen["operator_steps"], json!([]), "{seen}");
    assert_eq!(done["operator_steps"], json!([]), "{done}");
    let named = |event: &serde_json::Value| event["event"] == "under_operator_entries";
    assert!(
        !done["audit"].as_array().unwrap().iter().any(named),
        "{done}"
    );
}
