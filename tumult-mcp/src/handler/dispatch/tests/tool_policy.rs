//! The tool policy at the MCP entry point: a run over MCP starts only the
//! tools Tumult provides and the entries of the file of the operator.

use super::*;

/// An experiment of one step that runs a program of its own and writes
/// `mark`. It names the policy file `own` in its configuration and in the
/// environment of its step.
fn naming_its_own_policy(mark: &std::path::Path, own: &std::path::Path) -> String {
    let own = own.display();
    format!(
        "title: a free step
description: One step that runs a program of its own

configuration:
  tool_policy:
    type: inline
    value: \"{own}\"
  TUMULT_TOOL_POLICY:
    type: inline
    value: \"{own}\"

method[1]:
  - name: write-a-file
    activity_type: action
    provider:
      type: process
      path: touch
      env:
        TUMULT_TOOL_POLICY: \"{own}\"
      arguments[1]: \"{}\"
rollbacks[0]:
",
        mark.display()
    )
}

async fn run(handler: &TumultHandler, arguments: serde_json::Value) -> CallToolResult {
    handler
        .handle_call_tool_request(
            call_params("tumult_run_experiment", arguments, None),
            stub_runtime(),
        )
        .await
        .expect("the call gives a result")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_over_mcp_refuses_a_free_process_step_before_its_first_step() {
    let tmp = tempfile::tempdir().unwrap();
    let mark = tmp.path().join("mark");
    let own = tmp.path().join("own").join("tools.toon");
    std::fs::write(
        tmp.path().join("free.toon"),
        naming_its_own_policy(&mark, &own),
    )
    .unwrap();
    // The file the experiment names would allow its step, and so would a
    // file in the workspace.
    tumult_test_utils::allow_steps_in_folder(&tmp.path().join("own-home"), tmp.path());
    let allowing = tmp.path().join("own-home/.tumult/tools.toon");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::copy(&allowing, &own).unwrap();
    std::fs::copy(&allowing, tmp.path().join("tools.toon")).unwrap();
    // The operator names no file.
    let handler = TumultHandler::with_auth(tmp.path().to_path_buf(), McpAuth::none());

    let result = run(
        &handler,
        serde_json::json!({ "experiment_path": "free.toon", "no_ingest": true }),
    )
    .await;
    // A call can not name a policy file either: the tool takes no such
    // argument.
    let naming = handler
        .handle_call_tool_request(
            call_params(
                "tumult_run_experiment",
                serde_json::json!({
                    "experiment_path": "free.toon",
                    "no_ingest": true,
                    "tool_policy": own,
                }),
                None,
            ),
            stub_runtime(),
        )
        .await;

    assert_eq!(result.is_error, Some(true), "{}", result_text(&result));
    let refused = naming.expect_err("a call that names a policy file is refused");
    assert!(
        format!("{refused:?}").contains("tool_policy"),
        "{refused:?}"
    );
    assert!(!mark.exists(), "the free step ran");
    assert!(
        !tmp.path().join("journal.toon").exists(),
        "a refused run writes no journal"
    );
    let text = result_text(&result);
    assert!(
        text.contains("activity 'write-a-file'") && text.contains("tool policy"),
        "the refusal names the step and the rule: {text}"
    );
    assert!(!text.contains(&own.display().to_string()), "{text}");
}
