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
    // The home of the server holds a file that would allow the step too.
    let _home = private_home(&tmp.path().join("own-home"));
    assert!(tmp.path().join("own-home/.tumult/tools.toon").exists());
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
        text.contains("step 'write-a-file'") && text.contains("Tumult starts nothing"),
        "the refusal names the step and the rule: {text}"
    );
    assert!(!text.contains(&own.display().to_string()), "{text}");
}

/// The operator file others may write is not taken. The caller learns that
/// much and nothing of the path or of why.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_file_that_is_not_taken_refuses_the_run_and_names_no_path() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let _home = private_home(tmp.path());
    let mark = tmp.path().join("mark");
    crate::tools::test_support::write_marking_experiment(tmp.path(), &mark);
    let operator = crate::handler::test_support::operator_policy_of(tmp.path())
        .expect("a file that allows the step");
    std::fs::set_permissions(&operator, std::fs::Permissions::from_mode(0o666)).unwrap();
    let handler = TumultHandler::with_auth(tmp.path().to_path_buf(), McpAuth::none())
        .with_tool_policy(Some(operator.clone()));

    // Nothing is written either: the journal of the run is refused first.
    let text = match handler
        .handle_call_tool_request(
            call_params(
                "tumult_run_experiment",
                serde_json::json!({ "experiment_path": "test.toon", "no_ingest": true }),
                None,
            ),
            stub_runtime(),
        )
        .await
    {
        Err(error) => error.to_string(),
        Ok(result) => {
            assert_eq!(result.is_error, Some(true), "{}", result_text(&result));
            result_text(&result)
        }
    };
    assert!(!mark.exists(), "the step ran");
    assert!(!tmp.path().join("journal.toon").exists());
    assert!(text.contains(tumult_exec::POLICY_NOT_TAKEN), "{text}");
    for hidden in [operator.display().to_string(), "written by others".into()] {
        assert!(!text.contains(&hidden), "{text}");
    }
}

/// A broken policy file is the cause the caller learns: which file, which
/// line and that it is not valid. Not the journal path, and nothing more
/// of the file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_policy_file_is_the_cause_the_caller_learns_with_its_line() {
    let tmp = tempfile::tempdir().unwrap();
    let _home = private_home(tmp.path());
    let mark = tmp.path().join("mark");
    crate::tools::test_support::write_marking_experiment(tmp.path(), &mark);
    let operator =
        crate::handler::test_support::operator_policy_of(tmp.path()).expect("a policy file");
    std::fs::write(
        &operator,
        "images[1]: x\nstep_path[1]: relative-folder-of-the-admin\n",
    )
    .unwrap();
    let handler = TumultHandler::with_auth(tmp.path().to_path_buf(), McpAuth::none())
        .with_tool_policy(Some(operator.clone()));

    let text = match handler
        .handle_call_tool_request(
            call_params(
                "tumult_run_experiment",
                serde_json::json!({ "experiment_path": "test.toon", "no_ingest": true }),
                None,
            ),
            stub_runtime(),
        )
        .await
    {
        Err(error) => error.to_string(),
        Ok(result) => {
            assert_eq!(result.is_error, Some(true), "{}", result_text(&result));
            result_text(&result)
        }
    };

    assert!(!mark.exists(), "the step ran");
    assert!(text.contains(tumult_exec::POLICY_NOT_TAKEN), "{text}");
    assert!(
        text.contains("the tool policy file the operator names is not valid at line 2"),
        "{text}"
    );
    for hidden in [
        operator.display().to_string(),
        "relative-folder-of-the-admin".into(),
        "journal".into(),
    ] {
        assert!(!text.contains(&hidden), "{hidden}: {text}");
    }
}
