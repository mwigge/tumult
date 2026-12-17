//! The arguments of a call: a name the tool does not know is refused.

use super::*;

/// Every tool the server lists, in the order of the list.
async fn listed_tools(handler: &TumultHandler) -> Vec<rust_mcp_sdk::schema::Tool> {
    handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("the tools are listed")
        .tools
}

/// Call `tool` with `arguments` and give the text of the refusal, or what
/// came back when the call was not refused.
async fn refusal(
    handler: &TumultHandler,
    tool: &str,
    arguments: serde_json::Value,
) -> Result<String, String> {
    match handler
        .handle_call_tool_request(call_params(tool, arguments, None), stub_runtime())
        .await
    {
        Err(error) => Ok(error.to_string()),
        Ok(result) if result.is_error == Some(true) => Ok(result_text(&result)),
        Ok(result) => Err(result_text(&result)),
    }
}

/// The list comes from the server, so a tool that is added later is walked
/// too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_tool_refuses_an_argument_it_does_not_know_and_names_it() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let tools = listed_tools(&handler).await;
    assert!(tools.len() > 40, "{} tools are listed", tools.len());

    let mut silent = Vec::new();
    for tool in &tools {
        let answer = refusal(
            &handler,
            &tool.name,
            serde_json::json!({"no_such_argument": true}),
        )
        .await;
        match answer {
            Ok(text) if text.contains("no_such_argument") => {}
            Ok(text) => silent.push(format!("{}: {text}", tool.name)),
            Err(_) => silent.push(format!("{}: the call was carried out", tool.name)),
        }
    }
    assert!(
        silent.is_empty(),
        "{} tools do not name the argument:\n{}",
        silent.len(),
        silent.join("\n")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_with_an_argument_that_is_not_known_starts_no_fault() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let mark = tmp.path().join("ran");
    crate::tools::test_support::write_marking_experiment(tmp.path(), &mark);
    let handler = open_handler(tmp.path());

    let text = refusal(
        &handler,
        "tumult_run_experiment",
        serde_json::json!({"experiment_path": "test.toon", "dry_run": true}),
    )
    .await;

    assert!(!mark.exists(), "the fault ran: {text:?}");
    assert!(text.expect("the call is refused").contains("`dry_run`"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_with_no_needed_argument_takes_a_call_with_no_arguments() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    for tool in [
        "tumult_discover",
        "tumult_whoami",
        "tumult_fault_catalog",
        "tumult_list_experiments",
    ] {
        // `null` stands for a call with no `arguments` at all.
        let result = handler
            .handle_call_tool_request(
                call_params(tool, serde_json::Value::Null, None),
                stub_runtime(),
            )
            .await
            .unwrap_or_else(|error| panic!("{tool}: {error}"));
        assert!(
            result.is_error.is_none(),
            "{tool}: {}",
            result_text(&result)
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_journals_still_takes_the_folder_under_its_second_name() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    std::fs::create_dir(tmp.path().join("runs")).unwrap();
    let handler = open_handler(tmp.path());
    let result = handler
        .handle_call_tool_request(
            call_params(
                "tumult_list_journals",
                serde_json::json!({"directory": "runs"}),
                None,
            ),
            stub_runtime(),
        )
        .await
        .unwrap();
    assert!(result.is_error.is_none(), "{}", result_text(&result));
}
