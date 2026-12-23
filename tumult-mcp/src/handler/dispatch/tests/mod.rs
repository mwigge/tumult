use super::*;
use crate::handler::{McpAuth, Role, TumultHandler, MAX_CONCURRENT_TOOL_CALLS};

mod agent_child;
mod arguments;
mod callers;
mod direct_runs;
mod dispatch_roundtrip;
mod gameday_autopilot;
mod manual;
mod meta;
mod named_files;
mod overwrites;
mod resource_links;
mod store_reads;
mod tool_policy;
mod written_paths;

use crate::handler::test_support::{
    meta_with_authorization, stub_runtime, stub_runtime_with_bearer,
};

/// Build `CallToolRequestParams` from a tool name, JSON arguments, and an
/// optional `_meta.authorization` value (how stdio clients pass the bearer).
fn call_params(
    name: &str,
    arguments: serde_json::Value,
    authorization: Option<&str>,
) -> CallToolRequestParams {
    let arguments = match arguments {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    };
    let mut params = CallToolRequestParams::new(name.to_owned());
    params.arguments = arguments;
    params.meta = authorization.map(meta_with_authorization);
    params
}

/// Concatenate all text content blocks of a `CallToolResult`
/// (`resource_link` blocks may follow the text).
fn result_text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Collect the `resource_link` content blocks of a `CallToolResult`.
fn result_links(result: &CallToolResult) -> Vec<&Resource> {
    result
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::ResourceLink(link) => Some(link),
            _ => None,
        })
        .collect()
}

/// Handler with no auth token, rooted at the given directory. Its operator
/// allows the steps of the experiments in the directory now.
fn open_handler(root: &std::path::Path) -> TumultHandler {
    TumultHandler::with_auth(root.to_path_buf(), McpAuth::none())
        .with_tool_policy(crate::handler::test_support::operator_policy_of(root))
}

/// Point the home directory and the store at `dir` for as long as the
/// guard lives, so no run of a test can reach the store of the user.
fn private_home(dir: &std::path::Path) -> tumult_test_utils::EnvGuard {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir)
        .set("TUMULT_LAKE_PATH", dir.join("lake.duckdb"));
    env
}

/// Assert `structured` conforms to the schema advertised for `tool_name`:
/// every required property is present and no undeclared keys appear.
fn assert_conforms(tool_name: &str, structured: &serde_json::Value) {
    let schema = listed_output_schema(tool_name)
        .unwrap_or_else(|| panic!("'{tool_name}' must advertise an output schema"));
    let properties = schema["properties"].as_object().unwrap();
    let structured = structured.as_object().unwrap();
    let required = schema.get("required").and_then(|names| names.as_array());
    for required in required.into_iter().flatten() {
        let required = required.as_str().unwrap();
        assert!(
            structured.contains_key(required),
            "'{tool_name}' structured content missing required property '{required}'"
        );
    }
    for key in structured.keys() {
        assert!(
            properties.contains_key(key),
            "'{tool_name}' structured content has undeclared property '{key}'"
        );
    }
}
