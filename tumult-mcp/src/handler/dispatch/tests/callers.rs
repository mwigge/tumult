//! The one table of tool to least role and reach, as the dispatcher reads
//! it for every call: a viewer can not write, an operator can not approve
//! or do what only an admin does, and a user with environments is refused
//! a tool that reaches every environment.

use super::*;
use crate::handler::{Caller, User};

/// What each tool asks of its caller: its least role, and whether it
/// reaches every environment. Each tool of the list must be here.
const TABLE: &[(&str, Role, bool)] = &[
    ("tumult_discover", Role::Viewer, false),
    ("tumult_fault_catalog", Role::Viewer, false),
    ("tumult_scaffold_experiment", Role::Viewer, false),
    ("tumult_agents", Role::Viewer, false),
    ("tumult_agentic_list_scenarios", Role::Viewer, false),
    ("tumult_agentic_smoke", Role::Viewer, false),
    ("tumult_agentic_run_experiment", Role::Viewer, false),
    ("tumult_validate", Role::Viewer, false),
    ("tumult_list_experiments", Role::Viewer, false),
    ("tumult_whoami", Role::Viewer, false),
    ("tumult_analyze", Role::Viewer, true),
    ("tumult_read_journal", Role::Viewer, true),
    ("tumult_list_journals", Role::Viewer, true),
    ("tumult_query_traces", Role::Viewer, true),
    ("tumult_store_stats", Role::Viewer, true),
    ("tumult_analyze_store", Role::Viewer, true),
    ("tumult_compliance", Role::Viewer, true),
    ("tumult_trend", Role::Viewer, true),
    ("tumult_gameday_analyze", Role::Viewer, true),
    ("tumult_gameday_list", Role::Viewer, true),
    ("tumult_coverage", Role::Viewer, true),
    ("tumult_chaosgraph_query", Role::Viewer, true),
    ("tumult_chaosgraph_neighbors", Role::Viewer, true),
    ("tumult_chaosgraph_coverage_gaps", Role::Viewer, true),
    ("tumult_chaosgraph_cypher", Role::Viewer, true),
    ("tumult_topology_map", Role::Viewer, true),
    ("tumult_compliance_lineage", Role::Viewer, true),
    ("tumult_recommend_injection", Role::Viewer, true),
    ("tumult_autopilot_status", Role::Viewer, true),
    ("tumult_manual_list", Role::Viewer, true),
    ("tumult_manual_get", Role::Viewer, true),
    ("tumult_manual_plans_list", Role::Viewer, true),
    ("tumult_create_experiment", Role::Operator, false),
    ("tumult_run_experiment", Role::Operator, true),
    ("tumult_report", Role::Operator, true),
    ("tumult_gameday_create", Role::Operator, true),
    ("tumult_gameday_run", Role::Operator, true),
    ("tumult_recommend", Role::Operator, true),
    ("tumult_autopilot_run", Role::Operator, true),
    ("tumult_autopilot_export", Role::Operator, true),
    ("tumult_autopilot_notify", Role::Operator, true),
    ("tumult_manual_create_draft", Role::Operator, true),
    ("tumult_autopilot_respond", Role::Approver, true),
    ("tumult_topology_import", Role::Admin, true),
];

fn sent_by(caller: Caller) -> Sender {
    Sender {
        caller: Some(caller),
        ..Sender::default()
    }
}

fn user(role: Role, environments: &[&str]) -> Caller {
    Caller::User(User {
        id: format!("u-{}", role.as_str()),
        name: role.as_str().to_string(),
        role,
        environments: environments.iter().map(|e| (*e).to_string()).collect(),
    })
}

/// Whether `caller` is refused `tool`. The call carries an argument no
/// tool takes, so a call the rule lets through stops at its arguments and
/// no tool runs.
async fn refused(handler: &TumultHandler, caller: Caller, tool: &str) -> bool {
    let params = call_params(
        tool,
        serde_json::json!({ "no_tool_takes_this": true }),
        None,
    );
    let answer = handler
        .handle_call_tool_request(params, sent_by(caller))
        .await;
    let Err(error) = answer else {
        panic!("{tool}: the call stops at its arguments or at the rule");
    };
    let text = error.to_string();
    if text.contains("Unauthorized") {
        return true;
    }
    assert!(text.contains("no_tool_takes_this"), "{tool}: {text}");
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_tool_is_refused_below_its_least_role_and_outside_the_environments_of_the_user() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let listed = handler
        .handle_list_tools_request(None, sent_by(Caller::Open))
        .await
        .unwrap();
    assert_eq!(listed.tools.len(), TABLE.len());

    for tool in &listed.tools {
        let &(_, least, every) = TABLE
            .iter()
            .find(|(name, _, _)| *name == tool.name)
            .unwrap_or_else(|| panic!("{} has no row in the table", tool.name));
        for role in [Role::Viewer, Role::Operator, Role::Approver, Role::Admin] {
            for environments in [&[][..], &["staging"][..]] {
                let caller = user(role, environments);
                let expected = role < least || (every && !environments.is_empty());
                assert_eq!(
                    refused(&handler, caller, &tool.name).await,
                    expected,
                    "{} for a {} in {environments:?}",
                    tool.name,
                    role.as_str()
                );
            }
        }
        assert!(
            !refused(&handler, Caller::Open, &tool.name).await,
            "{}: a server without tokens refuses no one",
            tool.name
        );
        assert_eq!(
            refused(&handler, Caller::Shared(Role::Admin), &tool.name).await,
            least > Role::Viewer,
            "{}: the shared token only reads",
            tool.name
        );
        assert_eq!(
            refused(&handler, Caller::Terminal(Role::Operator), &tool.name).await,
            least > Role::Operator,
            "{}: over stdio the role of the token counts",
            tool.name
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_says_how_far_the_user_may_act_and_the_rule_the_tool_has() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let ask = |caller: Caller, tool: &str| {
        let params = call_params(tool, serde_json::json!({}), None);
        let handler = &handler;
        async move {
            handler
                .handle_call_tool_request(params, sent_by(caller))
                .await
                .expect_err("refused")
                .to_string()
        }
    };

    let scoped = ask(user(Role::Admin, &["staging", "qa"]), "tumult_store_stats").await;
    let viewer = ask(user(Role::Viewer, &[]), "tumult_run_experiment").await;
    let operator = ask(user(Role::Operator, &[]), "tumult_autopilot_respond").await;
    let shared = ask(Caller::Shared(Role::Admin), "tumult_create_experiment").await;

    assert!(scoped.contains("may act only in staging, qa"), "{scoped}");
    assert!(
        viewer.contains("requires the 'operator' role; token has 'viewer'"),
        "{viewer}"
    );
    assert!(
        operator.contains("requires the 'approver' role"),
        "{operator}"
    );
    assert!(shared.contains("\"kind\": \"mcp\""), "{shared}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_audit_line_says_how_each_call_ended() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    std::fs::write(tmp.path().join("broken.toon"), "{ not a journal").unwrap();
    let handler = open_handler(tmp.path());
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let viewer = || user(Role::Viewer, &[]);

    for (tool, arguments) in [
        ("tumult_whoami", serde_json::json!({})),
        (
            "tumult_read_journal",
            serde_json::json!({ "journal_path": "broken.toon" }),
        ),
        (
            "tumult_run_experiment",
            serde_json::json!({ "experiment_path": "none.toon" }),
        ),
        (
            "tumult_whoami",
            serde_json::json!({ "no_tool_takes_this": true }),
        ),
    ] {
        let params = call_params(tool, arguments, None);
        let _ = handler
            .handle_call_tool_request(params, sent_by(viewer()))
            .await;
    }
    let logs = capture.snapshot();

    let outcomes: Vec<_> = logs
        .named("mcp.tool.audit")
        .iter()
        .map(|line| line["mcp.outcome"].clone())
        .collect();
    assert_eq!(
        outcomes,
        ["done", "failed", "refused", "invalid"],
        "{}",
        logs.raw
    );
}
