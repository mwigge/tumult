//! The one table of tool to least role and reach, as the dispatcher reads
//! it for every call: a viewer can not write, an operator can not approve
//! or do what only an admin does, and a user with environments is refused
//! a tool that reaches every environment.

use super::*;
use crate::facts::places::Place;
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
    // The daemon keeps these to the environments of the user.
    ("tumult_risks", Role::Viewer, false),
    ("tumult_due", Role::Viewer, false),
    ("tumult_suggest_experiments", Role::Viewer, false),
    ("tumult_backlog", Role::Viewer, false),
    ("tumult_draft_text", Role::Viewer, false),
    ("tumult_run_findings", Role::Viewer, false),
    ("tumult_compare_runs", Role::Viewer, false),
    ("tumult_evidence", Role::Viewer, false),
    ("tumult_run_status", Role::Viewer, false),
    ("tumult_dry_run", Role::Operator, false),
    ("tumult_submit_run", Role::Operator, false),
    ("tumult_draft_experiment", Role::Operator, false),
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
    if is_a_refusal_of_the_caller(&text) {
        return true;
    }
    assert!(text.contains("no_tool_takes_this"), "{tool}: {text}");
    false
}

/// Whether `text` refuses the caller by the rule of the tool: for its role,
/// for its environments, or as the shared token.
fn is_a_refusal_of_the_caller(text: &str) -> bool {
    [
        " needs the role ",
        " reaches every environment, and ",
        " is refused to the shared token of the server",
    ]
    .iter()
    .any(|words| text.contains(words))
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
    assert!(viewer.contains("your role is viewer, and "), "{viewer}");
    assert!(operator.contains("needs the role approver"), "{operator}");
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

/// A journal of the workspace, `journal.toon`, as a resource reads it.
fn a_journal_in(root: &std::path::Path) {
    crate::tools::test_support::write_run_journal(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_resources_follow_the_rule_of_the_tools_that_read_the_same_journals() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    a_journal_in(tmp.path());
    let handler = open_handler(tmp.path());
    let read = || rmcp::model::ReadResourceRequestParams::new("tumult://journal/journal.toon");

    for caller in [user(Role::Viewer, &[]), Caller::Shared(Role::Viewer)] {
        let listed = handler
            .handle_list_resources_request(None, sent_by(caller.clone()))
            .await;
        assert!(listed.is_ok(), "{caller:?}: {listed:?}");
        let got = handler
            .handle_read_resource_request(read(), sent_by(caller.clone()))
            .await;
        assert!(got.is_ok(), "{caller:?}: {got:?}");
    }
    let bound = user(Role::Admin, &["staging"]);
    let listed = handler
        .handle_list_resources_request(None, sent_by(bound.clone()))
        .await
        .expect("a user bound to staging lists the facts");
    let got = handler
        .handle_read_resource_request(read(), sent_by(bound))
        .await
        .expect_err("a user bound to staging reads no journal of every environment");

    assert!(
        !listed.resources.is_empty() && listed.resources.iter().all(|r| !r.uri.contains(".toon")),
        "no journal of every environment is listed: {listed:?}"
    );
    assert!(got.message.contains("may act only in staging"), "{got:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_resource_call_writes_the_audit_line() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    a_journal_in(tmp.path());
    let handler = open_handler(tmp.path());
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let read = rmcp::model::ReadResourceRequestParams::new("tumult://journal/journal.toon");

    let _ = handler
        .handle_list_resources_request(None, sent_by(user(Role::Viewer, &[])))
        .await;
    let _ = handler
        .handle_read_resource_request(read, sent_by(user(Role::Viewer, &["qa"])))
        .await;
    let logs = capture.snapshot();

    let lines = logs.named("mcp.tool.audit");
    let said: Vec<_> = lines
        .iter()
        .map(|line| {
            (
                line["gen_ai.tool.name"].clone(),
                line["mcp.outcome"].clone(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            ("resources/list".into(), "done".into()),
            ("resources/read".into(), "refused".into())
        ],
        "{}",
        logs.raw
    );
    assert_eq!(
        lines[1]["mcp.arguments.digest"],
        tumult_auth::sha256_hex(r#"{"uri":"tumult://journal/journal.toon"}"#)
    );
}

// One thread, so that the capture of the logs sees the audit line.
#[tokio::test]
async fn a_tool_with_no_row_in_the_table_is_refused_to_every_caller() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    for caller in [
        user(Role::Admin, &[]),
        Caller::Terminal(Role::Admin),
        Caller::Open,
    ] {
        let params = call_params("tumult_no_such_tool", serde_json::json!({}), None);
        let error = handler
            .handle_call_tool_request(params, sent_by(caller.clone()))
            .await
            .expect_err("refused");
        assert_eq!(
            error.to_string(),
            "Unknown tool: tumult_no_such_tool",
            "{caller:?}"
        );
    }
    let logs = capture.snapshot();

    let outcomes: Vec<_> = logs
        .named("mcp.tool.audit")
        .iter()
        .map(|line| line["mcp.outcome"].clone())
        .collect();
    assert_eq!(outcomes, ["refused", "refused", "refused"], "{}", logs.raw);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_audit_line_says_through_an_agent_only_for_a_user_of_a_token_for_mcp() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    for caller in [
        user(Role::Viewer, &[]),
        Caller::Shared(Role::Viewer),
        Caller::Terminal(Role::Viewer),
        Caller::Open,
    ] {
        let params = call_params("tumult_whoami", serde_json::json!({}), None);
        let _ = handler
            .handle_call_tool_request(params, sent_by(caller))
            .await;
    }
    let logs = capture.snapshot();

    let said: Vec<_> = logs
        .named("mcp.tool.audit")
        .iter()
        .map(|line| {
            (
                line["mcp.through_agent"].clone(),
                line["mcp.caller"].clone(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (true.into(), "user".into()),
            (false.into(), "shared token".into()),
            (false.into(), "terminal".into()),
            (false.into(), "open".into()),
        ],
        "{}",
        logs.raw
    );
}

#[test]
fn a_client_name_keeps_no_control_or_format_character() {
    let said = "code\u{202E}\u{200B} agent\u{7}\u{FEFF}";
    assert_eq!(crate::handler::client_name(Some(said)), "code agent");
}

/// The methods of the `ServerHandler` of the SDK this server overrides, by
/// the method of MCP each one answers. `call_tool` has the rule of the tool
/// it names, checked above. `get_info` answers no request of its own.
const OVERRIDDEN: &[(&str, &str)] = &[
    ("get_info", ""),
    ("discover", "server/discover"),
    ("list_tools", "tools/list"),
    ("call_tool", "tools/call"),
    ("list_resources", "resources/list"),
    ("list_resource_templates", "resources/templates/list"),
    ("read_resource", "resources/read"),
    ("list_prompts", "prompts/list"),
    ("get_prompt", "prompts/get"),
];

/// The methods the SDK answers itself, and why they hold no data of the
/// workspace: the protocol of a session, notifications, or "method not
/// found" for what this server does not offer.
const ANSWERED_BY_THE_SDK: &[(&str, &str)] = &[
    ("ping", "an empty answer"),
    ("initialize", "the details of the server"),
    ("negotiate_initialize", "the details of the server"),
    (
        "supported_protocol_versions",
        "the revisions of the protocol",
    ),
    ("complete", "method not found"),
    ("set_level", "method not found"),
    ("accepted_subscription_filter", "no subscription is taken"),
    ("listen", "no subscription is taken"),
    ("subscribe", "method not found"),
    ("unsubscribe", "method not found"),
    ("get_tool", "no task runs a tool"),
    ("on_custom_request", "method not found"),
    ("on_cancelled", "a notification"),
    ("on_progress", "a notification"),
    ("on_initialized", "a notification"),
    ("on_roots_list_changed", "a notification"),
    ("on_custom_notification", "a notification"),
    ("get_task", "method not found: no tasks"),
    ("update_task", "method not found: no tasks"),
    ("cancel_task", "method not found: no tasks"),
    ("list_skills", "method not found: no skills"),
    ("get_skill", "method not found: no skills"),
    ("read_resource_directory", "method not found: no skills"),
];

/// The names of the `fn` in `text`, in order.
fn fn_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            line.strip_prefix("async fn ")
                .or_else(|| line.strip_prefix("fn "))
        })
        .filter_map(|rest| rest.split(['(', '<']).next())
        .map(str::to_string)
        .collect()
}

/// The source of the `ServerHandler` of the SDK the lock file names, from
/// the registry of cargo.
fn sdk_handler_source() -> String {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.lock"))
        .expect("the lock file of the workspace");
    let version = lock
        .split("[[package]]")
        .find(|package| package.contains("name = \"rmcp\""))
        .and_then(|package| package.lines().find_map(|l| l.strip_prefix("version = ")))
        .expect("the lock file names the SDK")
        .trim_matches('"')
        .to_string();
    let home = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".cargo")))
        .expect("the home of cargo: set CARGO_HOME or HOME");
    let registry = home.join("registry").join("src");
    let found = std::fs::read_dir(&registry)
        .expect("the registry of cargo: set CARGO_HOME to the home of cargo")
        .filter_map(Result::ok)
        .map(|index| {
            index
                .path()
                .join(format!("rmcp-{version}/src/handler/server.rs"))
        })
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "no source of rmcp {version} under {}: set CARGO_HOME to the home of cargo \
                 that fetched it",
                registry.display()
            )
        });
    std::fs::read_to_string(found).unwrap()
}

#[test]
fn each_method_of_the_handler_of_the_sdk_has_a_row_or_is_answered_by_the_sdk_with_no_data() {
    let sdk = sdk_handler_source();
    let start = sdk
        .find("macro_rules! server_handler_methods")
        .expect("the methods of the handler of the SDK");
    let body = &sdk[start..];
    let end = body.find("\n}\n").expect("the end of the methods");
    let mut sdk_methods = fn_names(&body[..end]);
    sdk_methods.sort();
    sdk_methods.dedup();
    let service = include_str!("../../service.rs");
    let impl_start = service.find("impl ServerHandler for").unwrap();
    let impl_text = &service[impl_start..];
    let overridden = fn_names(&impl_text[..impl_text.find("\n}\n").unwrap()]);

    let named: Vec<&str> = OVERRIDDEN.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        overridden, named,
        "a method this server overrides has no row here"
    );
    let mut accounted: Vec<String> = OVERRIDDEN
        .iter()
        .chain(ANSWERED_BY_THE_SDK)
        .map(|(name, _)| (*name).to_string())
        .collect();
    accounted.sort();
    assert_eq!(
        sdk_methods, accounted,
        "a method of the SDK is neither overridden nor named"
    );
    for (_, method) in OVERRIDDEN
        .iter()
        .filter(|(name, method)| *name != "call_tool" && !method.is_empty())
    {
        assert!(
            crate::handler::caller::rule_for_request(method).is_some(),
            "{method} has no rule"
        );
    }
    assert_eq!(
        crate::handler::caller::rule_for_request("resources/subscribe"),
        None
    );
    assert!(Caller::Open.refusal("resources/subscribe").is_some());
}

/// One place of each fact, and whether a user with environments may read it
/// where no daemon keeps the answer to them.
fn every_fact() -> Vec<(Place, bool)> {
    let id = || "no-such".to_string();
    vec![
        (Place::FaultCatalog, true),
        (Place::Faults(id()), true),
        (Place::ToolPolicy, true),
        (Place::DrDue, false),
        (Place::GameDayBoard, false),
        (Place::GameDayScoreboard(id()), false),
        (Place::Risk(id()), false),
        (Place::Run(id()), false),
        (Place::Draft(id()), false),
        (Place::StarNode(id()), false),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_fact_has_a_viewer_rule_and_a_lake_of_every_environment_is_not_read_for_one() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let listed =
        crate::facts::places::fixed_resources().len() + crate::facts::places::templates().len();
    assert_eq!(every_fact().len(), listed, "a listed fact has no row here");

    for (place, of_no_environment) in every_fact() {
        let rule = crate::handler::caller::rule_for_fact(&place);
        assert_eq!(rule.least, Role::Viewer, "{place:?}");
        let read = |caller: Caller| {
            let params = rmcp::model::ReadResourceRequestParams::new(place.uri());
            handler.handle_read_resource_request(params, sent_by(caller))
        };
        // This handler has no daemon: a user bound to staging would read
        // the lake of every environment.
        let bound = read(user(Role::Admin, &["staging"])).await;
        let told = bound.map_or_else(|error| error.message.to_string(), |_| String::new());
        assert_eq!(
            told.contains("the facts come from the daemon"),
            !of_no_environment,
            "{place:?}: {told}"
        );
        // Anyone else gets past the rule, to an answer or to a lake that is
        // not there.
        let open = read(user(Role::Viewer, &[])).await;
        let told = open.map_or_else(|error| error.message.to_string(), |_| String::new());
        assert!(!is_a_refusal_of_the_caller(&told), "{place:?}: {told}");
        assert_eq!(
            told.contains("there is no lake yet"),
            !of_no_environment,
            "{place:?}: {told}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_request_that_shows_a_fact_or_a_prompt_writes_the_audit_line() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = open_handler(tmp.path());
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let bound = || sent_by(user(Role::Viewer, &["staging"]));

    let templates = handler
        .handle_list_resource_templates_request(None, bound())
        .await
        .expect("the addresses hold no fact");
    let prompts = handler
        .handle_list_prompts_request(None, bound())
        .await
        .expect("the prompts hold no fact");
    let params = rmcp::model::GetPromptRequestParams::new("what-next");
    let prompt = handler.handle_get_prompt_request(params, bound()).await;
    let params = rmcp::model::GetPromptRequestParams::new("no-such-prompt");
    let unknown = handler.handle_get_prompt_request(params, bound()).await;
    let policy = rmcp::model::ReadResourceRequestParams::new(Place::ToolPolicy.uri());
    let read = handler.handle_read_resource_request(policy, bound()).await;
    let params = call_params("tumult_risks", serde_json::json!({}), None);
    let call = handler.handle_call_tool_request(params, bound()).await;
    let logs = capture.snapshot();

    assert!(!templates.resource_templates.is_empty() && !prompts.prompts.is_empty());
    assert!(prompt.is_ok() && unknown.is_err() && read.is_ok());
    assert_eq!(call.expect("a result").is_error, Some(true));
    let lines = logs.named("mcp.tool.audit");
    let said: Vec<_> = lines
        .iter()
        .map(|line| {
            ["gen_ai.tool.name", "mcp.outcome"].map(|key| line[key].as_str().unwrap().to_string())
        })
        .collect();
    assert_eq!(
        said,
        [
            ["resources/templates/list", "done"],
            ["prompts/list", "done"],
            ["prompts/get", "done"],
            ["prompts/get", "invalid"],
            ["resources/read", "done"],
            ["tumult_risks", "failed"],
        ],
        "{}",
        logs.raw
    );
    assert_eq!(
        lines[2]["mcp.arguments.digest"],
        tumult_auth::sha256_hex(r#"{"arguments":{},"name":"what-next"}"#)
    );
    assert_ne!(
        lines[2]["mcp.arguments.digest"],
        lines[3]["mcp.arguments.digest"]
    );
}
