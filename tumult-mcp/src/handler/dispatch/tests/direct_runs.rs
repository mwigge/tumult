//! Which tools run the steps of an experiment in this process, on both
//! transports: over stdio they do, as the CLI does, and over HTTP the
//! daemon judges and starts every run.

use super::*;
use crate::facts::Source;
use crate::handler::caller::direct_run_of;

/// What a tool does with the steps of an experiment.
enum Steps {
    /// It starts none in this process: what it does instead.
    None(&'static str),
    /// It runs them when a call has these arguments.
    Runs(fn() -> serde_json::Value),
}

use Steps::{None as Never, Runs};

/// Every tool, written out by hand. A new tool needs a row: does it start a
/// step, a probe among them? Then it needs one in `direct_run_of` too.
const TOOLS: &[(&str, Steps)] = &[
    (
        "tumult_run_experiment",
        Runs(|| serde_json::json!({ "experiment_path": "test.toon", "no_ingest": true })),
    ),
    (
        "tumult_gameday_run",
        Runs(|| serde_json::json!({ "gameday_path": "day.gameday.toon" })),
    ),
    (
        "tumult_autopilot_run",
        Runs(|| serde_json::json!({ "policy_path": "none.toml", "execute": true })),
    ),
    (
        "tumult_autopilot_respond",
        Runs(|| serde_json::json!({ "decision_id": "d-1", "approve": true })),
    ),
    (
        "tumult_submit_run",
        Never("the daemon starts the run, once it is approved"),
    ),
    ("tumult_dry_run", Never("checks")),
    ("tumult_suggest_experiments", Never("reads")),
    ("tumult_backlog", Never("reads")),
    ("tumult_draft_text", Never("gives a text")),
    (
        "tumult_draft_experiment",
        Never("the daemon checks and keeps a text"),
    ),
    ("tumult_run_status", Never("reads")),
    ("tumult_validate", Never("checks")),
    (
        "tumult_agentic_smoke",
        Never("plays a pack against a fake in this process"),
    ),
    (
        "tumult_agentic_run_experiment",
        Never("plays a pack against a fake in this process"),
    ),
    (
        "tumult_agents",
        Never("asks each agent CLI for its version"),
    ),
    ("tumult_autopilot_status", Never("reads")),
    ("tumult_autopilot_export", Never("writes files")),
    ("tumult_autopilot_notify", Never("writes a row")),
    ("tumult_create_experiment", Never("writes a file")),
    ("tumult_scaffold_experiment", Never("gives a text")),
    ("tumult_gameday_create", Never("writes a file")),
    ("tumult_report", Never("writes a file")),
    ("tumult_recommend", Never("writes files")),
    ("tumult_topology_import", Never("writes rows")),
    ("tumult_manual_create_draft", Never("writes a row")),
    ("tumult_analyze", Never("reads")),
    ("tumult_read_journal", Never("reads")),
    ("tumult_list_journals", Never("reads")),
    ("tumult_discover", Never("reads")),
    ("tumult_query_traces", Never("reads")),
    ("tumult_store_stats", Never("reads")),
    ("tumult_analyze_store", Never("reads")),
    ("tumult_list_experiments", Never("reads")),
    ("tumult_compliance", Never("reads")),
    ("tumult_trend", Never("reads")),
    ("tumult_gameday_analyze", Never("reads")),
    ("tumult_gameday_list", Never("reads")),
    ("tumult_coverage", Never("reads")),
    ("tumult_agentic_list_scenarios", Never("reads")),
    ("tumult_chaosgraph_query", Never("reads")),
    ("tumult_chaosgraph_neighbors", Never("reads")),
    ("tumult_chaosgraph_coverage_gaps", Never("reads")),
    ("tumult_chaosgraph_cypher", Never("reads")),
    ("tumult_fault_catalog", Never("reads")),
    ("tumult_topology_map", Never("reads")),
    ("tumult_compliance_lineage", Never("reads")),
    ("tumult_recommend_injection", Never("reads")),
    ("tumult_manual_list", Never("reads")),
    ("tumult_manual_get", Never("reads")),
    ("tumult_manual_plans_list", Never("reads")),
    ("tumult_whoami", Never("reads")),
    ("tumult_risks", Never("reads")),
    ("tumult_due", Never("reads")),
    ("tumult_run_findings", Never("reads")),
    ("tumult_compare_runs", Never("reads")),
    ("tumult_evidence", Never("reads")),
];

/// What `tool` says to a call with `arguments`: an answer, a tool error or
/// a refusal, as text.
async fn said(handler: &TumultHandler, tool: &str, arguments: serde_json::Value) -> String {
    let params = call_params(tool, arguments, None);
    match handler
        .handle_call_tool_request(params, stub_runtime())
        .await
    {
        Ok(result) => result_text(&result),
        Err(error) => error.to_string(),
    }
}

/// A workspace whose experiment leaves the mark `ran`, alone and in a
/// `GameDay`, and a server for one of the transports.
fn workspace_server(root: &std::path::Path, over_http: bool) -> TumultHandler {
    crate::tools::test_support::write_marking_experiment(root, &root.join("ran"));
    std::fs::write(
        root.join("day.gameday.toon"),
        "title: day\nexperiments[1]:\n  - path: test.toon\n",
    )
    .unwrap();
    let mut handler = open_handler(root);
    handler.direct_runs = !over_http;
    handler
}

const OFF: &str = "is off over HTTP";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_tool_that_runs_a_step_runs_it_over_stdio_and_is_refused_over_http() {
    for over_http in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let _env = private_home(tmp.path());
        let handler = workspace_server(tmp.path(), over_http);
        let mark = tmp.path().join("ran");
        let listed = handler
            .handle_list_tools_request(None, stub_runtime())
            .await
            .unwrap();
        assert_eq!(listed.tools.len(), TOOLS.len());

        for tool in &listed.tools {
            let name = tool.name.as_ref();
            let (_, steps) = TOOLS
                .iter()
                .find(|(listed, _)| *listed == name)
                .unwrap_or_else(|| panic!("{name}: say in the table if it starts a step"));
            let Runs(arguments) = steps else {
                assert!(!matches!(steps, Never("")), "{name}: say what it does");
                assert_eq!(direct_run_of(name), None, "{name}");
                // The call stops at its arguments, not at the rule.
                let wrong = serde_json::json!({ "no_tool_takes_this": true });
                let answer = said(&handler, name, wrong).await;
                assert!(!answer.contains(OFF), "{name}: {answer}");
                continue;
            };
            assert!(direct_run_of(name).is_some(), "{name}");
            let answer = said(&handler, name, arguments()).await;
            assert_eq!(answer.contains(OFF), over_http, "{name}: {answer}");
            let leaves_a_mark = name == "tumult_run_experiment" || name == "tumult_gameday_run";
            let ran = std::fs::remove_file(&mark).is_ok();
            assert_eq!(ran, leaves_a_mark && !over_http, "{name}: {answer}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_run_names_the_tool_to_use_or_the_daemon_that_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut env = private_home(tmp.path());
    env.set("TUMULT_DAEMON_URL", "http://127.0.0.1:1");
    let mut handler = workspace_server(tmp.path(), true);
    for (tool, steps) in TOOLS {
        let Runs(arguments) = steps else { continue };
        handler.facts = Source::Lake;
        let alone = said(&handler, tool, arguments()).await;
        assert!(alone.contains("sets TUMULT_DAEMON_URL"), "{alone}");
        handler.facts = Source::from_env(false).expect("no link is set");
        let beside = said(&handler, tool, arguments()).await;
        assert!(beside.contains("tumult_submit_run"), "{beside}");
        assert!(beside.contains(tool), "{beside}");
    }
}

/// A person says no to a decision of the autopilot: nothing runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deny_of_an_autopilot_decision_stays_open_over_http() {
    let run = direct_run_of("tumult_autopilot_respond").unwrap();
    let asked = |value: serde_json::Value| {
        let arguments = serde_json::json!({ "decision_id": "d", "approve": value });
        run.asked_by(arguments.as_object())
    };
    assert!(!asked(false.into()));
    assert!(!asked(serde_json::Value::Null));
    assert!(!run.asked_by(None));
    for yes in [serde_json::json!(true), "true".into(), 1.into()] {
        assert!(asked(yes.clone()), "{yes}");
    }
}
