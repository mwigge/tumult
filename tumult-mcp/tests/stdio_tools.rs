//! The tools of the real `tumult-mcp` server, spoken to over stdio: the
//! server starts in a temp workspace, with a home and a lake of its own,
//! and every call goes through the same JSON-RPC framing a client uses.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

/// A `tumult-mcp` server on stdio, started in a workspace of its own.
struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Server {
    /// Start the server in `workspace`, with `home` as its home and `lake`
    /// as its configured lake, and finish the `initialize` handshake.
    fn start(workspace: &Path, home: &Path, lake: &Path) -> Self {
        Self::start_with(workspace, home, lake, &[])
    }

    /// [`Server::start`], with the variables of `env` set as well.
    fn start_with(workspace: &Path, home: &Path, lake: &Path, env: &[(&str, &str)]) -> Self {
        Self::start_given(workspace, home, lake, env, &[])
    }

    /// [`Server::start_with`], with the flags `args`.
    fn start_given(
        workspace: &Path,
        home: &Path,
        lake: &Path,
        env: &[(&str, &str)],
        args: &[&str],
    ) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tumult-mcp"))
            .args(args)
            .current_dir(workspace)
            .env("HOME", home)
            .env("TUMULT_LAKE_PATH", lake)
            .env("TUMULT_PLUGIN_PATH", home.join("plugins"))
            .env_remove("TUMULT_ANALYTICS_PATH")
            .env_remove("TUMULT_MCP_TOKEN")
            .env_remove("TUMULT_MCP_AUTH_CONFIG")
            .env_remove("TUMULT_MCP_WORKSPACE")
            .env_remove("TUMULT_DAEMON_URL")
            .env_remove("TUMULT_DAEMON_TOKEN")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .env_remove("RUST_LOG")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tumult-mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut server = Self {
            child,
            stdin,
            stdout,
            next_id: 0,
        };
        server.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "stdio-test", "version": "0.0.0" },
            }),
        );
        server.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        server
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").expect("write a request");
        self.stdin.flush().expect("flush a request");
    }

    /// Send one request and return its answer: the `result` or the `error`.
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        message["params"] = params;
        self.send(&message);
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("read an answer");
            assert!(
                read > 0,
                "the server closed stdout before answering {method}"
            );
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message["id"] == id {
                return message;
            }
        }
    }

    /// Call `tool` with `arguments` and return its result.
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let mut params = json!({ "name": tool });
        params["arguments"] = arguments;
        let answer = self.request("tools/call", params);
        answer
            .get("result")
            .cloned()
            .unwrap_or_else(|| panic!("{tool} answered no result: {answer}"))
    }

    /// The tools the server lists.
    fn tools(&mut self) -> Vec<Value> {
        let answer = self.request("tools/list", json!({}));
        answer["result"]["tools"]
            .as_array()
            .unwrap_or_else(|| panic!("tools/list answered no tools: {answer}"))
            .clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The text of a tool result.
fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn is_error(result: &Value) -> bool {
    result["isError"] == true
}

/// A temp folder with a workspace, a home and a lake path outside the
/// workspace, as a user has them.
struct Setup {
    _root: tempfile::TempDir,
    workspace: PathBuf,
    home: PathBuf,
    lake: PathBuf,
    outside: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("temp dir");
        let workspace = root.path().join("ws");
        let home = root.path().join("home");
        let lakes = root.path().join("lakes");
        let outside = root.path().join("outside");
        for dir in [&workspace, &home, &lakes, &outside] {
            std::fs::create_dir_all(dir).expect("create a folder");
        }
        Self {
            workspace,
            home,
            lake: lakes.join("lake.duckdb"),
            outside,
            _root: root,
        }
    }

    fn server(&self) -> Server {
        Server::start(&self.workspace, &self.home, &self.lake)
    }

    /// [`Setup::server`], with the variables of `env` set as well.
    fn server_with(&self, env: &[(&str, &str)]) -> Server {
        Server::start_with(&self.workspace, &self.home, &self.lake, env)
    }
}

/// Write, as `name` in `dir`, an experiment whose one action echoes.
fn write_experiment(dir: &Path, name: &str) {
    let experiment = tumult_core::types::Experiment {
        title: "Stdio test experiment".into(),
        method: vec![tumult_core::types::Activity {
            name: "echo-action".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "echo".into(),
                arguments: vec!["hello".into()],
                env: std::collections::HashMap::new(),
                timeout_s: Some(5.0),
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let toon = toon_format::encode_default(&experiment).expect("encode the experiment");
    std::fs::write(dir.join(name), toon).expect("write the experiment");
}

#[test]
fn every_agentic_combination_the_list_offers_runs_with_the_adapter_asked_for() {
    let setup = Setup::new();
    let mut server = setup.server();

    let list = server.call("tumult_agentic_list_scenarios", json!({}));
    let packs = list["structuredContent"]["packs"]
        .as_array()
        .expect("the list has packs")
        .clone();
    assert!(!packs.is_empty(), "the list offers no pack");

    let mut refused = Vec::new();
    let mut combinations = 0;
    for pack in &packs {
        let scenario = pack["name"].as_str().unwrap();
        for adapter in pack["adapters"].as_array().unwrap() {
            for fault in pack["faults"].as_array().unwrap() {
                combinations += 1;
                let args = json!({ "scenario": scenario, "adapter": adapter, "fault": fault });
                let result = server.call("tumult_agentic_run_experiment", args.clone());
                if is_error(&result) {
                    refused.push(format!("{args}: {}", text(&result)));
                    continue;
                }
                let report = &result["structuredContent"];
                assert_eq!(report["scenario"], scenario, "{args}");
                let shown = report["adapter"].as_str().unwrap();
                assert!(
                    shown.ends_with(adapter.as_str().unwrap()),
                    "the report of {args} names the adapter {shown}"
                );
                let next = report["next_diagnostic_command"].as_str().unwrap();
                assert!(!next.contains("cargo"), "{args}: {next}");
            }
        }
    }
    assert!(combinations > 0);
    assert!(
        refused.is_empty(),
        "{} of {combinations} listed combinations were refused:\n{}",
        refused.len(),
        refused.join("\n")
    );
}

#[test]
fn an_agentic_fault_or_adapter_the_list_does_not_offer_is_refused() {
    let setup = Setup::new();
    let mut server = setup.server();

    let result = server.call(
        "tumult_agentic_run_experiment",
        json!({ "scenario": "malformed-json-recovery", "fault": "rate_limit" }),
    );
    assert!(is_error(&result), "{result}");
    assert!(
        text(&result).contains("malformed_output"),
        "{}",
        text(&result)
    );

    let result = server.call(
        "tumult_agentic_run_experiment",
        json!({ "scenario": "tool-timeout-fallback", "adapter": "http" }),
    );
    assert!(is_error(&result), "{result}");
    assert!(text(&result).contains("mcp"), "{}", text(&result));
}

#[test]
fn the_agentic_smoke_points_at_a_tool_call_and_not_at_the_source_tree() {
    let setup = Setup::new();
    let mut server = setup.server();

    let result = server.call("tumult_agentic_smoke", json!({}));
    assert!(!is_error(&result), "{}", text(&result));
    let next = result["structuredContent"]["next_diagnostic_command"]
        .as_str()
        .unwrap();
    assert!(!next.contains("cargo"), "{next}");
    assert!(next.contains("tumult"), "{next}");
}

#[test]
fn a_run_refuses_a_store_path_outside_the_workspace_and_writes_no_lake_there() {
    let setup = Setup::new();
    write_experiment(&setup.workspace, "exp.toon");
    let mut server = setup.server();
    let outside_lake = setup.outside.join("lake.duckdb");

    let result = server.call(
        "tumult_run_experiment",
        json!({
            "experiment_path": "exp.toon",
            "journal_path": "j1.toon",
            "store_path": outside_lake.to_str().unwrap(),
        }),
    );
    let answer = format!("{result} {}", text(&result));
    assert!(
        is_error(&result) || answer.contains("store_path"),
        "{answer}"
    );
    assert!(answer.contains("outside"), "{answer}");
    assert!(
        !outside_lake.exists(),
        "a lake was made outside the workspace"
    );
    assert!(
        !setup.workspace.join("j1.toon").exists(),
        "the run went ahead"
    );
}

#[test]
fn a_read_refuses_a_store_path_outside_the_workspace() {
    let setup = Setup::new();
    let outside_lake = setup.outside.join("other.duckdb");
    drop(tumult_lake::AnalyticsStore::open(&outside_lake).expect("make a lake"));
    let mut server = setup.server();

    for tool in ["tumult_store_stats", "tumult_chaosgraph_query"] {
        let mut args = json!({ "store_path": outside_lake.to_str().unwrap() });
        if tool == "tumult_chaosgraph_query" {
            args["kind"] = json!("experiment");
        }
        let result = server.call(tool, args);
        let answer = format!("{result} {}", text(&result));
        assert!(answer.contains("outside"), "{tool}: {answer}");
        assert!(!answer.contains("schema_version"), "{tool}: {answer}");
    }
}

#[test]
fn the_configured_lake_and_a_lake_in_the_workspace_stay_usable() {
    let setup = Setup::new();
    write_experiment(&setup.workspace, "exp.toon");
    let mut server = setup.server();

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "exp.toon", "journal_path": "j1.toon" }),
    );
    assert!(!is_error(&result), "{}", text(&result));
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    assert!(setup.lake.exists(), "the configured lake was not written");

    let result = server.call(
        "tumult_store_stats",
        json!({ "store_path": setup.lake.to_str().unwrap() }),
    );
    assert!(!is_error(&result), "{}", text(&result));
    assert_eq!(result["structuredContent"]["experiments"], 1);

    let result = server.call(
        "tumult_run_experiment",
        json!({
            "experiment_path": "exp.toon",
            "journal_path": "j2.toon",
            "store_path": "local.duckdb",
        }),
    );
    assert!(!is_error(&result), "{}", text(&result));
    assert!(setup.workspace.join("local.duckdb").exists());
}

#[test]
fn the_list_tools_return_only_their_own_kind_of_file() {
    let setup = Setup::new();
    write_experiment(&setup.workspace, "exp.toon");
    let mut server = setup.server();
    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "exp.toon", "journal_path": "run.toon", "no_ingest": true }),
    );
    assert!(!is_error(&result), "{}", text(&result));

    let experiments = server.call("tumult_list_experiments", json!({}));
    let names: Vec<&str> = experiments["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["exp.toon"], "{}", text(&experiments));

    let journals = server.call("tumult_list_journals", json!({ "path": "." }));
    let items: Vec<&str> = journals["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap())
        .collect();
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].ends_with("run.toon"), "{items:?}");
    assert_eq!(journals["structuredContent"]["total"], 1);
}

#[test]
fn the_input_schemas_mark_only_the_fields_a_call_needs() {
    let setup = Setup::new();
    let mut server = setup.server();
    let tools = server.tools();
    let required = |name: &str| -> Vec<String> {
        let tool = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not listed"));
        tool["inputSchema"]["required"]
            .as_array()
            .map(|fields| {
                fields
                    .iter()
                    .map(|field| field.as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };

    assert_eq!(required("tumult_list_journals"), ["path"]);
    assert_eq!(required("tumult_list_experiments"), Vec::<String>::new());
    assert_eq!(
        required("tumult_agentic_run_experiment"),
        Vec::<String>::new()
    );
    assert_eq!(required("tumult_agentic_smoke"), Vec::<String>::new());
    assert_eq!(required("tumult_chaosgraph_query"), ["kind"]);
    assert_eq!(required("tumult_topology_import"), Vec::<String>::new());
    assert_eq!(required("tumult_autopilot_export"), ["dir"]);
    assert_eq!(required("tumult_run_experiment"), ["experiment_path"]);
    assert_eq!(required("tumult_store_stats"), Vec::<String>::new());
    assert_eq!(required("tumult_scaffold_experiment"), ["action", "target"]);
    assert_eq!(required("tumult_gameday_create"), ["name", "experiments"]);

    // A call with only the required fields gets past the parse of its
    // arguments.
    for (tool, args) in [
        ("tumult_list_journals", json!({ "path": "." })),
        ("tumult_list_experiments", json!({})),
        ("tumult_agentic_run_experiment", json!({})),
    ] {
        let result = server.call(tool, args);
        assert!(!is_error(&result), "{tool}: {}", text(&result));
    }
}

/// A topology of one service.
const TOPOLOGY: &str = "[[service]]\nname = \"api\"\n";

/// An autopilot policy that is turned off: a pass that reads it stops with
/// "autopilot is disabled".
const POLICY_OFF: &str = "[autopilot]\nenabled = false\n";

/// The text the server gives when a path leaves the workspace.
const REFUSED: &str = "is outside";

/// The text and the raw answer of a result, for one assert message.
fn answer(result: &Value) -> String {
    format!("{result} {}", text(result))
}

#[test]
fn a_topology_file_outside_the_workspace_is_refused_before_it_is_read() {
    let setup = Setup::new();
    let file = setup.outside.join("topology.toml");
    std::fs::write(&file, TOPOLOGY).expect("write the topology");
    let mut server = setup.server();

    let result = server.call(
        "tumult_topology_import",
        json!({ "path": file.to_str().unwrap() }),
    );
    assert!(is_error(&result), "{}", answer(&result));
    assert!(answer(&result).contains(REFUSED), "{}", answer(&result));
    assert!(!setup.lake.exists(), "the import wrote the lake");
}

#[test]
fn a_topology_file_in_the_workspace_is_imported() {
    let setup = Setup::new();
    std::fs::write(setup.workspace.join("topology.toml"), TOPOLOGY).expect("write the topology");
    let mut server = setup.server();

    let result = server.call("tumult_topology_import", json!({ "path": "topology.toml" }));
    assert!(!is_error(&result), "{}", answer(&result));
    assert_eq!(result["structuredContent"]["services"], 1);
    assert!(setup.lake.exists(), "the import did not write the lake");
}

#[test]
fn an_autopilot_policy_outside_the_workspace_is_refused_before_it_is_read() {
    let setup = Setup::new();
    drop(tumult_lake::AnalyticsStore::open(&setup.lake).expect("make the lake"));
    let policy = setup.outside.join("autopilot.toml");
    std::fs::write(&policy, POLICY_OFF).expect("write the policy");
    let mut server = setup.server();

    let result = server.call(
        "tumult_autopilot_run",
        json!({ "policy_path": policy.to_str().unwrap() }),
    );
    let run = answer(&result);
    assert!(is_error(&result), "{run}");
    assert!(run.contains(REFUSED), "{run}");
    assert!(!run.contains("disabled"), "the policy was read: {run}");

    let result = server.call(
        "tumult_autopilot_respond",
        json!({
            "decision_id": "d-1",
            "approve": true,
            "policy_path": policy.to_str().unwrap(),
        }),
    );
    let respond = answer(&result);
    assert!(is_error(&result), "{respond}");
    assert!(respond.contains(REFUSED), "{respond}");
    assert!(
        !respond.contains("no decision"),
        "the lake was read: {respond}"
    );
}

#[test]
fn an_autopilot_policy_in_the_workspace_is_read() {
    let setup = Setup::new();
    drop(tumult_lake::AnalyticsStore::open(&setup.lake).expect("make the lake"));
    std::fs::write(setup.workspace.join("autopilot.toml"), POLICY_OFF).expect("write the policy");
    let mut server = setup.server();

    let result = server.call(
        "tumult_autopilot_run",
        json!({ "policy_path": "autopilot.toml" }),
    );
    let run = answer(&result);
    assert!(run.contains("disabled"), "the policy was not read: {run}");
    assert!(!run.contains(REFUSED), "{run}");

    let result = server.call(
        "tumult_autopilot_respond",
        json!({ "decision_id": "d-1", "approve": true, "policy_path": "autopilot.toml" }),
    );
    let respond = answer(&result);
    assert!(respond.contains("no decision"), "{respond}");
    assert!(!respond.contains(REFUSED), "{respond}");
}

#[test]
fn an_autopilot_export_outside_the_workspace_is_refused_and_writes_nothing() {
    let setup = Setup::new();
    drop(tumult_lake::AnalyticsStore::open(&setup.lake).expect("make the lake"));
    let dir = setup.outside.join("export");
    let mut server = setup.server();

    let result = server.call(
        "tumult_autopilot_export",
        json!({ "dir": dir.to_str().unwrap() }),
    );
    assert!(is_error(&result), "{}", answer(&result));
    assert!(answer(&result).contains(REFUSED), "{}", answer(&result));
    assert!(!dir.exists(), "the export wrote outside the workspace");
}

#[test]
fn an_autopilot_export_in_the_workspace_writes_both_tables() {
    let setup = Setup::new();
    drop(tumult_lake::AnalyticsStore::open(&setup.lake).expect("make the lake"));
    let mut server = setup.server();

    let result = server.call("tumult_autopilot_export", json!({ "dir": "export" }));
    assert!(!is_error(&result), "{}", answer(&result));
    for table in ["autopilot_decisions", "autopilot_events"] {
        let file = setup
            .workspace
            .join("export")
            .join(format!("{table}.parquet"));
        assert!(file.exists(), "{} is missing", file.display());
    }
}

/// Set the status of the journal at `path`, and give it a post phase that
/// recovered in `mttr_s` seconds when `mttr_s` is set.
fn rewrite_journal(path: &Path, status: tumult_core::types::ExperimentStatus, mttr_s: Option<f64>) {
    let mut journal = tumult_core::journal::read_journal(path).expect("read the journal");
    journal.status = status;
    journal.post_result = mttr_s.map(|mttr_s| tumult_core::types::PostResult {
        started_at_ns: 0,
        ended_at_ns: 0,
        duration_s: 0.0,
        samples: 1,
        probes: vec![],
        recovery_time_s: mttr_s,
        full_recovery: true,
        mttr_s: Some(mttr_s),
        impact_observed: None,
        outage_started_at_ns: None,
        recovered_at_ns: None,
    });
    tumult_core::journal::write_journal(&journal, path).expect("write the journal");
}

#[test]
fn the_compliance_tool_gives_the_numbers_of_the_cli_and_no_verdict() {
    use tumult_core::types::ExperimentStatus;
    let setup = Setup::new();
    write_experiment(&setup.workspace, "exp.toon");
    let runs = setup.workspace.join("runs");
    std::fs::create_dir_all(&runs).expect("make the runs folder");
    let mut server = setup.server();
    for name in ["fast", "slow", "cut"] {
        let result = server.call(
            "tumult_run_experiment",
            json!({ "experiment_path": "exp.toon", "journal_path": format!("runs/{name}.toon") }),
        );
        assert!(!is_error(&result), "{}", answer(&result));
    }
    rewrite_journal(
        &runs.join("fast.toon"),
        ExperimentStatus::Completed,
        Some(10.0),
    );
    rewrite_journal(
        &runs.join("slow.toon"),
        ExperimentStatus::Failed,
        Some(50.0),
    );
    rewrite_journal(&runs.join("cut.toon"), ExperimentStatus::Aborted, None);

    let result = server.call(
        "tumult_compliance",
        json!({ "journals_path": "runs", "framework": "dora" }),
    );

    assert!(!is_error(&result), "{}", answer(&result));
    let numbers = &result["structuredContent"];
    assert_eq!(numbers["journals_evaluated"], 3, "{numbers}");
    assert_eq!(numbers["passed"], 1, "{numbers}");
    assert_eq!(numbers["failed"], 1, "{numbers}");
    assert_eq!(numbers["no_evidence"], 1, "{numbers}");
    assert_eq!(numbers["pass_rate"], 0.5, "{numbers}");
    assert_eq!(numbers["recovered_within_target"], 1, "{numbers}");
    assert_eq!(numbers["recoveries_measured"], 2, "{numbers}");
    assert_eq!(numbers["recovery_compliance"], 0.5, "{numbers}");
    assert!(numbers.get("verdict").is_none(), "{numbers}");
    assert!(!numbers.to_string().contains("COMPLIANT"), "{numbers}");
    assert!(
        text(&result).contains("Pass rate: 50.0% (1 passed, 1 failed, 1 with no evidence)"),
        "{}",
        text(&result)
    );
}

#[test]
fn the_compliance_tool_refuses_a_folder_with_no_journal() {
    let setup = Setup::new();
    std::fs::create_dir_all(setup.workspace.join("empty")).expect("make the empty folder");
    let mut server = setup.server();

    let result = server.call(
        "tumult_compliance",
        json!({ "journals_path": "empty", "framework": "dora" }),
    );

    assert!(is_error(&result), "{}", answer(&result));
    let said = text(&result);
    assert!(
        said.contains("no journal to count in "),
        "{}",
        answer(&result)
    );
    assert!(
        said.contains(
            "empty: run an experiment first, or name a folder that holds its .toon journal"
        ),
        "{}",
        answer(&result)
    );
    assert!(
        !answer(&result).contains("COMPLIANT"),
        "{}",
        answer(&result)
    );
}

#[test]
fn the_compliance_output_schema_has_the_numbers_and_no_verdict() {
    let setup = Setup::new();
    let mut server = setup.server();
    let tools = server.tools();
    let tool = tools
        .iter()
        .find(|tool| tool["name"] == "tumult_compliance")
        .expect("tumult_compliance is listed");
    let schema = &tool["outputSchema"];

    assert!(schema["properties"].get("verdict").is_none(), "{schema}");
    assert!(!schema.to_string().contains("COMPLIANT"), "{schema}");
    let required = schema["required"].as_array().expect("required fields");
    for field in [
        "passed",
        "failed",
        "no_evidence",
        "recovered_within_target",
        "recoveries_measured",
    ] {
        assert!(required.contains(&json!(field)), "{field}: {schema}");
    }
    let description = tool["description"].as_str().expect("a description");
    assert!(!description.contains("verdict"), "{description}");
}

/// The shipped plugins folder of the workspace.
fn shipped_plugins() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../plugins")
        .canonicalize()
        .expect("the shipped plugins folder")
}

/// Each `plugin::name` of the shipped plugins with the arguments its script
/// reads, and whether each is required.
fn shipped_script_reads() -> Vec<(String, Vec<(String, bool)>)> {
    let found = tumult_plugin::discovery::discover_plugins_in_dir(&shipped_plugins());
    assert!(!found.plugins.is_empty());
    let mut entries = Vec::new();
    for plugin in found.plugins {
        let manifest = &plugin.manifest;
        let scripts = manifest
            .actions
            .iter()
            .map(|action| (&action.name, &action.script))
            .chain(
                manifest
                    .probes
                    .iter()
                    .map(|probe| (&probe.name, &probe.script)),
            );
        for (name, script) in scripts {
            let reads =
                tumult_authoring::script_args::read_script_arguments(&plugin.root.join(script))
                    .expect("read a script")
                    .into_iter()
                    .map(|argument| (argument.name, argument.required))
                    .collect();
            entries.push((format!("{}::{name}", manifest.name), reads));
        }
    }
    entries.sort();
    entries
}

#[test]
fn the_fault_catalog_names_the_arguments_each_script_reads() {
    let setup = Setup::new();
    std::os::unix::fs::symlink(shipped_plugins(), setup.home.join("plugins"))
        .expect("link the shipped plugins");
    let mut server = setup.server();

    let result = server.call("tumult_fault_catalog", json!({}));

    assert!(!is_error(&result), "{result}");
    let mut answered: Vec<(String, Vec<(String, bool)>)> = result["structuredContent"]["domains"]
        .as_array()
        .expect("the catalog has domains")
        .iter()
        .flat_map(|domain| domain["actions"].as_array().expect("actions").clone())
        .map(|action| {
            let args = action["args"]
                .as_array()
                .expect("args")
                .iter()
                .map(|arg| {
                    (
                        arg["name"].as_str().unwrap().to_string(),
                        arg["required"].as_bool().unwrap(),
                    )
                })
                .collect();
            (
                format!(
                    "{}::{}",
                    action["plugin"].as_str().unwrap(),
                    action["name"].as_str().unwrap()
                ),
                args,
            )
        })
        .collect();
    answered.sort();
    assert_eq!(answered, shipped_script_reads());
}

// ── Beside a daemon that holds the lake ───────────────────────

/// The daemon of a test: the API of tumultd on a loopback port, over a lake
/// it holds with its single writer, as tumultd does. Its one user is an
/// operator, and `token` is the token of that user.
struct Daemon {
    base: String,
    token: String,
    runtime: tokio::runtime::Runtime,
}

impl Daemon {
    fn hold(lake: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let (base, token) = runtime.block_on(serve_the_lake(lake));
        Self {
            base,
            token,
            runtime,
        }
    }

    /// The ids of the runs that `GET /api/experiments` lists.
    fn listed_runs(&self) -> Vec<String> {
        let url = format!("{}/api/experiments", self.base);
        let token = self.token.clone();
        let list: Value = self.runtime.block_on(async move {
            reqwest::Client::new()
                .get(&url)
                .bearer_auth(token)
                .send()
                .await
                .expect("an answer")
                .json()
                .await
                .expect("a JSON answer")
        });
        list["experiments"]
            .as_array()
            .unwrap_or_else(|| panic!("no list of runs: {list}"))
            .iter()
            .filter_map(|run| run["id"].as_str().map(str::to_string))
            .collect()
    }
}

/// Serve the API of the daemon over the lake at `lake`, which it makes and
/// holds. Its base URL and the token of its operator.
async fn serve_the_lake(lake: &Path) -> (String, String) {
    let store = tumult_lake::Store::open(lake).expect("a new lake");
    let writer = store.writer().expect("the writer of the lake");
    let token = an_operator(&writer);
    let ingest = tumult_ingest::IngestWriter::spawn(writer, 16).0;
    let reports = lake.with_file_name("reports");
    std::fs::create_dir_all(&reports).expect("reports dir");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = std::sync::Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        lake.to_path_buf(),
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
        Some(ingest),
        None,
        None,
        false,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        axum::serve(listener, tumult_api::router(state))
            .await
            .expect("the API serves");
    });
    (format!("http://{addr}"), token)
}

/// Make an operator with a token in the lake of `writer`; the token. With a
/// user in the lake, the API asks every request for a token.
fn an_operator(writer: &tumult_lake::Writer) -> String {
    let now_ns = chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range");
    let user = tumult_lake::UserRow {
        id: "u-operator".into(),
        username: "operator".into(),
        password_hash: tumult_auth::hash_password("a long test password").expect("a hash"),
        role: "operator".into(),
        must_change: false,
        disabled: false,
        created_at_ns: now_ns,
    };
    let token = tumult_auth::new_token();
    let row = tumult_lake::TokenRow {
        id: "t-operator".into(),
        user_id: user.id.clone(),
        name: "operator".into(),
        token_hash: tumult_auth::sha256_hex(&token),
        created_at_ns: now_ns,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
    };
    writer.create_user(&user).expect("an operator");
    writer.create_token(&row).expect("a token");
    token
}

/// Write `counts.toon` in `dir`: an experiment whose one action adds a line
/// to the file `steps` in `dir`. That file is there once a step has run.
fn write_counting_experiment(dir: &Path) -> PathBuf {
    let steps = dir.join("steps");
    let experiment = tumult_core::types::Experiment {
        title: "Counts its steps".into(),
        method: vec![tumult_core::types::Activity {
            name: "count".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "sh".into(),
                arguments: vec!["-c".into(), format!("echo step >> '{}'", steps.display())],
                env: std::collections::HashMap::new(),
                timeout_s: Some(5.0),
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let toon = toon_format::encode_default(&experiment).expect("encode the experiment");
    std::fs::write(dir.join("counts.toon"), toon).expect("write the experiment");
    steps
}

/// The id of the run that a `tumult_run_experiment` result holds.
fn run_id(result: &Value) -> String {
    result["structuredContent"]["journal"]["experiment_id"]
        .as_str()
        .unwrap_or_else(|| panic!("no run id: {result}"))
        .to_string()
}

#[test]
fn a_run_beside_a_daemon_that_holds_the_lake_is_refused_before_any_step() {
    let setup = Setup::new();
    let steps = write_counting_experiment(&setup.workspace);
    let daemon = Daemon::hold(&setup.lake);
    let mut server = setup.server();

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon" }),
    );

    let message = text(&result);
    assert!(is_error(&result), "{result}");
    assert!(
        message.contains(&format!(
            "the lake at {} is in use by another Tumult process",
            setup.lake.display()
        )),
        "{message}"
    );
    assert!(
        message.contains(
            "The run did not start, and no step ran: set TUMULT_DAEMON_URL on the server to \
             send its journal to the daemon, or pass no_ingest: true to run it without \
             storing it"
        ),
        "{message}"
    );
    assert!(!steps.exists(), "a step ran");
    assert!(
        !setup.workspace.join("journal.toon").exists(),
        "a refused run wrote a journal"
    );
    assert_eq!(daemon.listed_runs(), Vec::<String>::new());
}

#[test]
fn a_run_with_no_ingest_beside_a_daemon_that_holds_the_lake_runs_and_stores_nothing() {
    let setup = Setup::new();
    let steps = write_counting_experiment(&setup.workspace);
    let daemon = Daemon::hold(&setup.lake);
    let mut server = setup.server();

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon", "no_ingest": true }),
    );

    assert!(!is_error(&result), "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "skipped");
    assert_eq!(std::fs::read_to_string(&steps).unwrap(), "step\n");
    assert_eq!(daemon.listed_runs(), Vec::<String>::new());
}

#[test]
fn a_run_beside_a_daemon_that_holds_the_lake_sends_its_journal_to_that_daemon() {
    let setup = Setup::new();
    let steps = write_counting_experiment(&setup.workspace);
    let daemon = Daemon::hold(&setup.lake);
    let mut server = setup.server_with(&[
        ("TUMULT_DAEMON_URL", &daemon.base),
        ("TUMULT_DAEMON_TOKEN", &daemon.token),
    ]);

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon" }),
    );

    assert!(!is_error(&result), "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    assert_eq!(std::fs::read_to_string(&steps).unwrap(), "step\n");
    assert_eq!(daemon.listed_runs(), vec![run_id(&result)]);
}

#[test]
fn a_journal_the_daemon_refuses_is_said_in_the_result_of_the_run() {
    let setup = Setup::new();
    write_counting_experiment(&setup.workspace);
    let daemon = Daemon::hold(&setup.lake);
    let mut server = setup.server_with(&[("TUMULT_DAEMON_URL", &daemon.base)]);

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon" }),
    );

    assert!(!is_error(&result), "{result}");
    let ingestion = result["structuredContent"]["ingestion"]
        .as_str()
        .expect("an ingestion outcome");
    assert!(
        ingestion.starts_with(&format!(
            "failed: store error: the daemon at {} did not take the journal: HTTP 401",
            daemon.base
        )),
        "{ingestion}"
    );
    assert_eq!(daemon.listed_runs(), Vec::<String>::new());
}

#[test]
fn a_run_sends_its_journal_to_the_daemon_of_the_url_while_its_own_lake_is_free() {
    let setup = Setup::new();
    write_counting_experiment(&setup.workspace);
    let daemon = Daemon::hold(&setup.lake.with_file_name("daemon.duckdb"));
    let mut server = setup.server_with(&[
        ("TUMULT_DAEMON_URL", &daemon.base),
        ("TUMULT_DAEMON_TOKEN", &daemon.token),
    ]);

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon" }),
    );

    assert!(!is_error(&result), "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    assert_eq!(daemon.listed_runs(), vec![run_id(&result)]);
    assert!(!setup.lake.exists(), "the run wrote the lake of the server");
}

#[test]
fn a_run_with_no_daemon_url_stores_into_the_free_lake_of_the_server() {
    let setup = Setup::new();
    write_counting_experiment(&setup.workspace);
    let mut server = setup.server();

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon" }),
    );

    assert!(!is_error(&result), "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    let lake = tumult_lake::AnalyticsStore::open_read_only(&setup.lake).expect("the lake");
    assert_eq!(lake.experiment_count().unwrap(), 1);
}

// ── The runs of a GameDay ─────────────────────────────────────

/// Make `day.gameday.toon` in the workspace of `server`: one experiment,
/// `counts.toon`, which [`write_counting_experiment`] writes.
fn create_counting_gameday(setup: &Setup, server: &mut Server) {
    write_counting_experiment(&setup.workspace);
    let created = server.call(
        "tumult_gameday_create",
        json!({ "name": "day", "experiments": ["counts.toon"] }),
    );
    assert!(!is_error(&created), "{created}");
}

#[test]
fn a_gameday_sends_each_of_its_runs_to_the_daemon_of_the_url() {
    let setup = Setup::new();
    let daemon = Daemon::hold(&setup.lake.with_file_name("daemon.duckdb"));
    let mut server = setup.server_with(&[
        ("TUMULT_DAEMON_URL", &daemon.base),
        ("TUMULT_DAEMON_TOKEN", &daemon.token),
    ]);
    create_counting_gameday(&setup, &mut server);

    let result = server.call(
        "tumult_gameday_run",
        json!({ "gameday_path": "day.gameday.toon" }),
    );

    let report = text(&result);
    assert!(!is_error(&result), "{result}");
    assert!(report.contains("\nIngestion #1: ingested\n"), "{report}");
    assert_eq!(daemon.listed_runs().len(), 1, "{report}");
    assert!(
        !setup.lake.exists(),
        "the GameDay wrote the lake of the server"
    );
}

#[test]
fn a_gameday_run_the_daemon_refuses_is_said_in_the_report() {
    let setup = Setup::new();
    let daemon = Daemon::hold(&setup.lake.with_file_name("daemon.duckdb"));
    let mut server = setup.server_with(&[("TUMULT_DAEMON_URL", &daemon.base)]);
    create_counting_gameday(&setup, &mut server);

    let result = server.call(
        "tumult_gameday_run",
        json!({ "gameday_path": "day.gameday.toon" }),
    );

    let report = text(&result);
    assert!(!is_error(&result), "{result}");
    assert!(
        report.contains(&format!(
            "\nIngestion #1: failed: store error: the daemon at {} did not take the journal: \
             HTTP 401",
            daemon.base
        )),
        "{report}"
    );
    assert_eq!(daemon.listed_runs(), Vec::<String>::new());
}

#[test]
fn a_gameday_with_no_daemon_url_stores_none_of_its_runs() {
    let setup = Setup::new();
    let mut server = setup.server();
    create_counting_gameday(&setup, &mut server);

    let result = server.call(
        "tumult_gameday_run",
        json!({ "gameday_path": "day.gameday.toon" }),
    );

    let report = text(&result);
    assert!(!is_error(&result), "{result}");
    assert!(report.contains("Experiments: 1/1 passed"), "{report}");
    assert!(!report.contains("Ingestion"), "{report}");
    assert!(
        !setup.lake.exists(),
        "the GameDay wrote the lake of the server"
    );
}

// ── The band at the start of a run that names an SLO ──────────

/// The SLO the counted steps are read against: 99 % of them good over 28
/// days.
const COUNTED_SLO: &str = "id: counts-availability
name: The steps are counted
service: counter
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
";

/// Write the SLO file `counts.slo.yaml` and the experiment `slo-counts.toon`
/// in `dir`: one counting step, and an objective that names the SLO.
fn write_experiment_naming_the_slo(dir: &Path) {
    std::fs::write(dir.join("counts.slo.yaml"), COUNTED_SLO).expect("write the SLO");
    let experiment = tumult_core::types::Experiment {
        title: "Counts its steps for an SLO".into(),
        nfr: vec![tumult_core::types::NfrObjective {
            id: "steps-up".into(),
            kind: tumult_core::types::NfrKind::ErrorRate,
            metric: "during.error_rate".into(),
            operator: tumult_core::types::NfrOperator::Lte,
            threshold: 0.5,
            window_s: None,
            criticality: tumult_core::types::NfrCriticality::default(),
            description: None,
            slo: Some("counts-availability".into()),
        }],
        method: vec![tumult_core::types::Activity {
            name: "count".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "echo".into(),
                arguments: vec!["step".into()],
                env: std::collections::HashMap::new(),
                timeout_s: Some(5.0),
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let toon = toon_format::encode_default(&experiment).expect("encode the experiment");
    std::fs::write(dir.join("slo-counts.toon"), toon).expect("write the experiment");
}

/// Keep the counted SLO in the lake at `lake` as an active SLO, with `bad`
/// of 1,000 events bad on the last complete day: its window has a budget
/// to read. 3 bad of 1,000 at 99 % leaves 70 % of the budget: room. 7 bad
/// leave 30 %: care.
fn keep_the_counted_slo(lake: &Path, bad: u64) {
    let slo = tumult_core::slo::SloDefinition::from_yaml(COUNTED_SLO).expect("the SLO");
    let store = tumult_lake::Store::open(lake).expect("a lake");
    let writer = store.writer().expect("the writer of the lake");
    let now_ns = chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range");
    let version = writer
        .save_slo(&slo, tumult_lake::SloStatus::Active, "operator", now_ns)
        .expect("save the SLO");
    let key = tumult_lake::SloDayKey {
        slo_id: slo.id().to_string(),
        version,
        environment: None,
    };
    let day = tumult_lake::SloDay {
        day: tumult_lake::last_complete_day(now_ns),
        counts: tumult_core::slo::EventCounts::new(1_000 - bad, 1_000).expect("counts"),
    };
    writer
        .store_slo_days(&key, &[day], now_ns)
        .expect("keep the day");
}

/// Run `slo-counts.toon` with its SLO file on `server`; the result.
fn run_naming_the_slo(server: &mut Server) -> Value {
    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "slo-counts.toon", "slo_paths": ["counts.slo.yaml"] }),
    );
    assert!(!is_error(&result), "{result}");
    result
}

/// The band at the start the journal of a run result keeps for its SLO.
fn band_at_start(result: &Value) -> Value {
    let impacts = &result["structuredContent"]["journal"]["slo_impacts"];
    assert_eq!(impacts[0]["slo_id"], "counts-availability", "{impacts}");
    impacts[0]["advice_at_start"]["band"].clone()
}

#[test]
fn a_run_beside_a_daemon_keeps_the_band_the_daemon_gives_its_slo_at_the_start() {
    let setup = Setup::new();
    write_experiment_naming_the_slo(&setup.workspace);
    let lake = setup.lake.with_file_name("daemon.duckdb");
    keep_the_counted_slo(&lake, 7);
    let daemon = Daemon::hold(&lake);
    let mut server = setup.server_with(&[
        ("TUMULT_DAEMON_URL", &daemon.base),
        ("TUMULT_DAEMON_TOKEN", &daemon.token),
    ]);

    let result = run_naming_the_slo(&mut server);

    assert_eq!(band_at_start(&result), "care", "{result}");
    let advice = &result["structuredContent"]["journal"]["slo_impacts"][0]["advice_at_start"];
    assert_eq!(
        advice["reason"],
        "30 % of the error budget is left, under 50 %: test with care, with a small blast \
         radius and off peak.",
        "{advice}"
    );
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    assert_eq!(daemon.listed_runs(), vec![run_id(&result)]);
}

#[test]
fn a_run_beside_a_daemon_that_does_not_keep_its_slo_keeps_no_band_and_runs() {
    let setup = Setup::new();
    write_experiment_naming_the_slo(&setup.workspace);
    let daemon = Daemon::hold(&setup.lake.with_file_name("daemon.duckdb"));
    let mut server = setup.server_with(&[
        ("TUMULT_DAEMON_URL", &daemon.base),
        ("TUMULT_DAEMON_TOKEN", &daemon.token),
    ]);

    let result = run_naming_the_slo(&mut server);

    assert_eq!(band_at_start(&result), Value::Null, "{result}");
    assert_eq!(
        result["structuredContent"]["journal"]["status"],
        "completed"
    );
    assert_eq!(daemon.listed_runs(), vec![run_id(&result)]);
}

#[test]
fn a_run_with_no_daemon_keeps_the_band_its_free_lake_gives_its_slo_at_the_start() {
    let setup = Setup::new();
    write_experiment_naming_the_slo(&setup.workspace);
    keep_the_counted_slo(&setup.lake, 3);
    let mut server = setup.server();

    let result = run_naming_the_slo(&mut server);

    assert_eq!(band_at_start(&result), "room", "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    drop(server);
    let lake = tumult_lake::Store::at(&setup.lake)
        .read_only()
        .expect("the lake");
    let rows = lake
        .query_json_rows("SELECT slo_id, band_at_start FROM run_slo_impacts")
        .expect("the impacts of the run");
    assert_eq!(
        rows,
        vec![json!({ "slo_id": "counts-availability", "band_at_start": "room" })]
    );
}

#[test]
fn a_run_with_no_ingest_reads_the_band_from_the_lake_it_does_not_write() {
    let setup = Setup::new();
    write_experiment_naming_the_slo(&setup.workspace);
    keep_the_counted_slo(&setup.lake, 7);
    let mut server = setup.server();

    let result = server.call(
        "tumult_run_experiment",
        json!({
            "experiment_path": "slo-counts.toon",
            "slo_paths": ["counts.slo.yaml"],
            "no_ingest": true,
        }),
    );

    assert!(!is_error(&result), "{result}");
    assert_eq!(band_at_start(&result), "care", "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "skipped");
}

/// Make `slo-day.gameday.toon` in the workspace of `server`: one
/// experiment, `slo-counts.toon`, whose objective names the counted SLO.
/// Run it with the file of that SLO; the journal of the day.
fn run_a_gameday_naming_the_slo(
    setup: &Setup,
    server: &mut Server,
) -> tumult_core::types::GameDayJournal {
    write_experiment_naming_the_slo(&setup.workspace);
    let created = server.call(
        "tumult_gameday_create",
        json!({ "name": "slo-day", "experiments": ["slo-counts.toon"] }),
    );
    assert!(!is_error(&created), "{created}");
    let result = server.call(
        "tumult_gameday_run",
        json!({ "gameday_path": "slo-day.gameday.toon", "slo_paths": ["counts.slo.yaml"] }),
    );
    assert!(!is_error(&result), "{result}");
    let toon = std::fs::read_to_string(setup.workspace.join("slo-day.gameday.journal.toon"))
        .expect("the journal of the day");
    toon_format::decode_default(&toon).expect("a journal of a day")
}

/// The band at the start the first run of `day` keeps for its SLO.
fn band_of_the_day(day: &tumult_core::types::GameDayJournal) -> Option<tumult_core::slo::TestBand> {
    let impact = &day.experiment_journals[0].slo_impacts[0];
    assert_eq!(impact.slo_id, "counts-availability", "{impact:?}");
    impact.advice_at_start.as_ref().map(|advice| advice.band)
}

#[test]
fn a_gameday_beside_a_daemon_keeps_the_band_the_daemon_gives_each_named_slo() {
    let setup = Setup::new();
    let lake = setup.lake.with_file_name("daemon.duckdb");
    keep_the_counted_slo(&lake, 7);
    let daemon = Daemon::hold(&lake);
    let mut server = setup.server_with(&[
        ("TUMULT_DAEMON_URL", &daemon.base),
        ("TUMULT_DAEMON_TOKEN", &daemon.token),
    ]);

    let day = run_a_gameday_naming_the_slo(&setup, &mut server);

    assert_eq!(
        band_of_the_day(&day),
        Some(tumult_core::slo::TestBand::Care)
    );
    assert_eq!(daemon.listed_runs().len(), 1);
}

#[test]
fn a_gameday_with_no_daemon_keeps_the_band_the_lake_of_the_server_gives() {
    let setup = Setup::new();
    keep_the_counted_slo(&setup.lake, 3);
    let mut server = setup.server();

    let day = run_a_gameday_naming_the_slo(&setup, &mut server);

    assert_eq!(
        band_of_the_day(&day),
        Some(tumult_core::slo::TestBand::Room)
    );
}

#[test]
fn a_run_with_an_empty_daemon_url_stores_into_the_free_lake_of_the_server() {
    let setup = Setup::new();
    write_counting_experiment(&setup.workspace);
    let mut server = setup.server_with(&[("TUMULT_DAEMON_URL", "")]);

    let result = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "counts.toon" }),
    );

    assert!(!is_error(&result), "{result}");
    assert_eq!(result["structuredContent"]["ingestion"], "ingested");
    let lake = tumult_lake::AnalyticsStore::open_read_only(&setup.lake).expect("the lake");
    assert_eq!(lake.experiment_count().unwrap(), 1);
}

/// The paths of the experiments `server` lists.
fn listed_experiments(server: &mut Server) -> Vec<String> {
    let result = server.call("tumult_list_experiments", json!({}));
    result["structuredContent"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {result}"))
        .iter()
        .map(|item| item["path"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn the_workspace_setting_decides_the_folder_of_the_tools_and_the_flag_wins() {
    let setup = Setup::new();
    let set = setup.outside.join("set");
    let flag = setup.outside.join("flag");
    for (dir, name) in [
        (&setup.workspace, "start-folder.toon"),
        (&set, "set.toon"),
        (&flag, "flag.toon"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
        write_experiment(dir, name);
    }
    let set_env = [("TUMULT_MCP_WORKSPACE", set.to_str().unwrap())];
    let empty_env = [("TUMULT_MCP_WORKSPACE", "")];
    let flag_args = ["--workspace", flag.to_str().unwrap()];

    for (env, args, workspace, name) in [
        (
            &empty_env[..],
            &[][..],
            &setup.workspace,
            "start-folder.toon",
        ),
        (&set_env[..], &[][..], &set, "set.toon"),
        (&set_env[..], &flag_args[..], &flag, "flag.toon"),
    ] {
        let mut server = Server::start_given(&setup.workspace, &setup.home, &setup.lake, env, args);

        let listed = listed_experiments(&mut server);
        assert_eq!(listed.len(), 1, "{name}: {listed:?}");
        assert!(listed[0].ends_with(name), "{name}: {listed:?}");

        let run = server.call("tumult_run_experiment", json!({ "experiment_path": name }));
        assert!(!is_error(&run), "{name}: {}", text(&run));
        assert!(
            workspace.join("journal.toon").exists(),
            "{name}: the journal goes into the workspace"
        );
    }
}

#[test]
fn a_workspace_that_is_no_folder_stops_the_start_and_is_named() {
    let setup = Setup::new();
    let file = setup.outside.join("a-file");
    std::fs::write(&file, "").unwrap();
    for named in [setup.outside.join("missing"), file] {
        let output = Command::new(env!("CARGO_BIN_EXE_tumult-mcp"))
            .current_dir(&setup.workspace)
            .env("HOME", &setup.home)
            .env("TUMULT_LAKE_PATH", &setup.lake)
            .env("TUMULT_MCP_WORKSPACE", &named)
            .env_remove("TUMULT_MCP_AUTH_CONFIG")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .output()
            .expect("run tumult-mcp");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{named:?}: {stderr}");
        assert!(stderr.contains("MCP workspace"), "{named:?}: {stderr}");
        assert!(
            stderr.contains(&*named.to_string_lossy()),
            "{named:?}: {stderr}"
        );
    }
}

#[test]
fn over_stdio_a_run_takes_the_rollback_strategy_never_and_no_ingest() {
    let setup = Setup::new();
    write_experiment(&setup.workspace, "quiet.toon");
    let mut server = setup.server();

    let run = server.call(
        "tumult_run_experiment",
        json!({ "experiment_path": "quiet.toon", "rollback_strategy": "never", "no_ingest": true }),
    );

    assert!(!is_error(&run), "{}", text(&run));
    assert!(setup.workspace.join("journal.toon").exists());
    assert!(!setup.lake.exists(), "nothing is stored");
}
