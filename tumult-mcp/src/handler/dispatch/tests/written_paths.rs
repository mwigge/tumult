//! A path a caller names is never written in a folder the tool policy of
//! the operator lists, nor in a file or folder of Tumult itself. The walk
//! of the tool list keeps a tool that is added later on the same rule.

use std::path::{Path, PathBuf};

use super::*;

/// What a tool does with an argument whose name reads as a path.
#[derive(Clone, Copy)]
enum Use {
    /// The tool writes the file or the folder it names: the arguments of a
    /// call that names `at`, a path in the folder of load scripts.
    Writes(fn(&str) -> serde_json::Value),
    /// The tool reads the file or the folder it names, under the rule of
    /// `resolve_path`.
    Reads,
    /// The name reads as a path, but the value is no path: the tool never
    /// opens it as a file. The text says what it is.
    NoPath(&'static str),
}

/// Each argument of a tool whose name reads as a path, and what the tool
/// does with it.
const ARGUMENTS: &[(&str, &str, Use)] = &[
    ("tumult_run_experiment", "experiment_path", Use::Reads),
    (
        "tumult_run_experiment",
        "journal_path",
        Use::Writes(
            |at| serde_json::json!({"experiment_path": "test.toon", "journal_path": at, "force": true}),
        ),
    ),
    (
        "tumult_run_experiment",
        "store_path",
        Use::Writes(|at| serde_json::json!({"experiment_path": "test.toon", "store_path": at})),
    ),
    ("tumult_run_experiment", "slo_paths", Use::Reads),
    ("tumult_validate", "experiment_path", Use::Reads),
    ("tumult_dry_run", "experiment_path", Use::Reads),
    ("tumult_dry_run", "slo_paths", Use::Reads),
    ("tumult_submit_run", "experiment_path", Use::Reads),
    ("tumult_analyze", "journals_path", Use::Reads),
    ("tumult_read_journal", "journal_path", Use::Reads),
    ("tumult_list_journals", "path", Use::Reads),
    (
        "tumult_create_experiment",
        "output_path",
        Use::Writes(|at| serde_json::json!({"output_path": at})),
    ),
    ("tumult_query_traces", "journal_path", Use::Reads),
    (
        "tumult_store_stats",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_analyze_store",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at, "query": "SELECT 1"})),
    ),
    ("tumult_list_experiments", "path", Use::Reads),
    ("tumult_report", "journal_path", Use::Reads),
    (
        "tumult_report",
        "output_path",
        Use::Writes(|at| serde_json::json!({"journal_path": "journal.toon", "output_path": at})),
    ),
    ("tumult_compliance", "journals_path", Use::Reads),
    ("tumult_trend", "journals_path", Use::Reads),
    // The name of a GameDay is the name of its file in the workspace.
    (
        "tumult_gameday_create",
        "name",
        Use::Writes(|at| serde_json::json!({"name": at, "experiments": ["test.toon"]})),
    ),
    // Its journal is written beside it: see
    // `the_journal_of_a_game_day_is_not_written_in_a_folder_of_load_scripts`.
    ("tumult_gameday_run", "gameday_path", Use::Reads),
    ("tumult_gameday_run", "slo_paths", Use::Reads),
    ("tumult_gameday_analyze", "gameday_path", Use::Reads),
    ("tumult_gameday_list", "path", Use::Reads),
    (
        "tumult_recommend",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_recommend",
        "generate_experiments_dir",
        Use::Writes(|at| serde_json::json!({"generate_experiments_dir": at})),
    ),
    (
        "tumult_coverage",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_chaosgraph_query",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at, "kind": "service"})),
    ),
    (
        "tumult_chaosgraph_neighbors",
        "store_path",
        Use::Writes(
            |at| serde_json::json!({"store_path": at, "node_id": "service:shop", "depth": 1}),
        ),
    ),
    (
        "tumult_chaosgraph_coverage_gaps",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_chaosgraph_cypher",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at, "query": "MATCH (n) RETURN n"})),
    ),
    ("tumult_topology_import", "path", Use::Reads),
    (
        "tumult_topology_import",
        "store_path",
        Use::Writes(
            |at| serde_json::json!({"store_path": at, "toml_content": "[[service]]\nname = \"shop\"\n"}),
        ),
    ),
    (
        "tumult_topology_map",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_compliance_lineage",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_recommend_injection",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    ("tumult_autopilot_run", "policy_path", Use::Reads),
    (
        "tumult_autopilot_run",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at, "policy_path": "test.toon"})),
    ),
    (
        "tumult_autopilot_status",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    ("tumult_autopilot_respond", "policy_path", Use::Reads),
    (
        "tumult_autopilot_respond",
        "store_path",
        Use::Writes(
            |at| serde_json::json!({"store_path": at, "decision_id": "d-1", "approve": false}),
        ),
    ),
    (
        "tumult_autopilot_export",
        "dir",
        Use::Writes(|at| serde_json::json!({"dir": at})),
    ),
    (
        "tumult_autopilot_export",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at, "dir": "."})),
    ),
    (
        "tumult_autopilot_notify",
        "store_path",
        Use::Writes(
            |at| serde_json::json!({"store_path": at, "service": "shop", "source": "test"}),
        ),
    ),
    (
        "tumult_manual_list",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_manual_get",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at, "id": "m-1"})),
    ),
    (
        "tumult_manual_create_draft",
        "store_path",
        Use::Writes(|at| {
            serde_json::json!({
                "store_path": at,
                "attestation": "I ran it",
                "entered_by": "tester",
                "executed_at_ns": 1,
                "exercise_type": "tabletop",
                "experiment_name": "a drill",
                "hypothesis": "it holds",
                "method": "by hand",
                "outcome_status": "passed",
            })
        }),
    ),
    (
        "tumult_manual_plans_list",
        "store_path",
        Use::Writes(|at| serde_json::json!({"store_path": at})),
    ),
    (
        "tumult_trend",
        "target",
        Use::NoPath("a filter on the system a journal names"),
    ),
    (
        "tumult_run_findings",
        "target",
        Use::NoPath("a filter on the target system of a run"),
    ),
    (
        "tumult_backlog",
        "target",
        Use::NoPath("a filter on the system a draft is for"),
    ),
    (
        "tumult_draft_text",
        "target",
        Use::NoPath("the system of the register whose DR test is planned"),
    ),
    (
        "tumult_dry_run",
        "target",
        Use::NoPath("the target a run names, for the daemon to judge"),
    ),
    (
        "tumult_submit_run",
        "target",
        Use::NoPath("the target a run names, for the daemon to judge"),
    ),
    (
        "tumult_scaffold_experiment",
        "target",
        Use::NoPath("the host, container or service of the fault, written into the experiment"),
    ),
    (
        "tumult_manual_list",
        "target",
        Use::NoPath("a filter on the target system of a record"),
    ),
    (
        "tumult_manual_list",
        "from",
        Use::NoPath("a date or time a record is executed at or after"),
    ),
    (
        "tumult_manual_list",
        "to",
        Use::NoPath("a date or time a record is executed before"),
    ),
    (
        "tumult_manual_create_draft",
        "experiment_name",
        Use::NoPath("the name of a record in the lake"),
    ),
    (
        "tumult_manual_plans_list",
        "target",
        Use::NoPath("a filter on the target system of a plan"),
    ),
];

/// Whether the name of an argument reads as a path.
fn reads_as_a_path(name: &str) -> bool {
    const ENDINGS: [&str; 7] = [
        "_path", "_paths", "_dir", "_file", "_folder", "_name", "_uri",
    ];
    const WORDS: [&str; 19] = [
        "output",
        "out",
        "dir",
        "file",
        "path",
        "name",
        "to",
        "from",
        "target",
        "destination",
        "dest",
        "filename",
        "file_name",
        "folder",
        "location",
        "uri",
        "url",
        "prefix",
        "store",
    ];
    ENDINGS.iter().any(|ending| name.ends_with(ending)) || WORDS.contains(&name)
}

/// A server over a workspace in `root` whose operator lists the folder
/// `examples/k6` of the workspace for load scripts.
struct Served {
    handler: TumultHandler,
    loads: PathBuf,
}

fn served(root: &Path) -> Served {
    crate::tools::test_support::write_run_journal(root);
    let loads = root.join("examples").join("k6");
    std::fs::create_dir_all(&loads).unwrap();
    std::fs::write(loads.join("load.js"), "// a load\n").unwrap();
    let policy = crate::handler::test_support::operator_policy_of(root).unwrap_or_else(|| {
        let file = root.join(".admin").join(".tumult").join("tools.toon");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        file
    });
    let mut file = std::fs::read(&policy)
        .ok()
        .map(|bytes| tumult_core::tool_policy::PolicyFile::from_bytes(&bytes).unwrap())
        .unwrap_or_default();
    file.load_scripts = vec![loads.canonicalize().unwrap()];
    std::fs::write(&policy, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&policy, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    Served {
        handler: TumultHandler::with_auth(root.to_path_buf(), McpAuth::none())
            .with_tool_policy(Some(policy)),
        loads,
    }
}

/// The files and folders in `folder` and below it, sorted.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = vec![folder.to_path_buf()];
    let mut next = 0;
    while let Some(at) = found.get(next).cloned() {
        next += 1;
        if let Ok(entries) = std::fs::read_dir(&at) {
            found.extend(entries.filter_map(Result::ok).map(|entry| entry.path()));
        }
    }
    found.sort();
    found
}

/// Call `tool` and give the text of the refusal, or what came back when
/// the call was not refused.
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

/// Call `tool` with `arguments`, and assert that the call is refused with
/// the rule, and that nothing in the folder of load scripts changed.
async fn assert_refused(served: &Served, tool: &str, arguments: serde_json::Value) {
    let before: Vec<(PathBuf, Vec<u8>)> = files_in(&served.loads)
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap_or_default();
            (path, bytes)
        })
        .collect();
    let answer = refusal(&served.handler, tool, arguments.clone()).await;
    let after: Vec<(PathBuf, Vec<u8>)> = files_in(&served.loads)
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap_or_default();
            (path, bytes)
        })
        .collect();
    assert_eq!(before, after, "{tool} {arguments}: the folder changed");
    let text = answer.unwrap_or_else(|text| panic!("{tool} {arguments}: not refused: {text}"));
    assert!(
        text.contains(tumult_core::tool_policy::WRITE_RULE),
        "{tool} {arguments}: {text}"
    );
    assert!(
        !text.contains(served.loads.to_str().unwrap()),
        "{tool} {arguments}: the refusal names a folder of the host: {text}"
    );
}

/// The list comes from the server, so a tool that is added later is
/// walked too: an argument that reads as a path is on [`ARGUMENTS`], and
/// each one a tool writes is refused in a folder the operator lists.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_path_a_tool_writes_is_refused_in_a_folder_the_operator_lists() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());
    let tools = served
        .handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("the tools are listed")
        .tools;

    let mut unknown = Vec::new();
    for tool in &tools {
        let properties = tool
            .input_schema
            .get("properties")
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        for name in properties.keys().filter(|name| reads_as_a_path(name)) {
            if !ARGUMENTS
                .iter()
                .any(|(listed, argument, _)| *listed == tool.name && argument == name)
            {
                unknown.push(format!("{} {name}", tool.name));
            }
        }
    }
    assert!(
        unknown.is_empty(),
        "{} arguments read as a path and are not on the list:\n{}",
        unknown.len(),
        unknown.join("\n")
    );

    for (tool, argument, used) in ARGUMENTS {
        assert!(
            tools.iter().any(|listed| listed.name == *tool),
            "{tool} is not listed"
        );
        assert!(
            reads_as_a_path(argument),
            "{tool} {argument}: on the list, but its name does not read as a path"
        );
        if let Use::NoPath(what) = used {
            assert!(!what.is_empty(), "{tool} {argument}: say what it is");
        }
        let Use::Writes(call) = used else {
            continue;
        };
        for at in ["examples/k6/new.toon", "examples/k6/load.js"] {
            assert_refused(&served, tool, call(at)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_day_file_is_not_made_in_a_folder_of_load_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());

    assert_refused(
        &served,
        "tumult_gameday_create",
        serde_json::json!({"name": "examples/k6/day", "experiments": ["test.toon"]}),
    )
    .await;

    assert!(!served.loads.join("day.gameday.toon").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_in_the_workspace_leads_no_write_into_a_folder_of_load_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());
    std::os::unix::fs::symlink(&served.loads, tmp.path().join("loads")).unwrap();

    assert_refused(
        &served,
        "tumult_gameday_create",
        serde_json::json!({"name": "loads/day", "experiments": ["test.toon"]}),
    )
    .await;
    assert_refused(
        &served,
        "tumult_create_experiment",
        serde_json::json!({"output_path": "loads/new.toon"}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forced_journal_does_not_replace_a_file_in_a_folder_of_load_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());

    assert_refused(
        &served,
        "tumult_run_experiment",
        serde_json::json!({
            "experiment_path": "test.toon",
            "journal_path": "examples/k6/load.js",
            "force": true,
            "no_ingest": true,
        }),
    )
    .await;

    assert_eq!(
        std::fs::read_to_string(served.loads.join("load.js")).unwrap(),
        "// a load\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_journal_of_a_game_day_is_not_written_in_a_folder_of_load_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());
    // The operator put a GameDay there.
    crate::tools::gameday_create(&crate::tools::GameDayCreateRequest {
        output_path: &served.loads.join("day.gameday.toon"),
        name: "day",
        experiments: &["test.toon".to_string()],
        load_tool: None,
        load_script: None,
        load_vus: None,
        framework: None,
    })
    .unwrap();

    assert_refused(
        &served,
        "tumult_gameday_run",
        serde_json::json!({"gameday_path": "examples/k6/day.gameday.toon"}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_journals_of_the_autopilot_are_not_written_in_a_folder_of_load_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());
    std::os::unix::fs::symlink(
        &served.loads,
        tmp.path().join("examples/autopilot-journals"),
    )
    .unwrap();

    for (tool, arguments) in [
        (
            "tumult_autopilot_run",
            serde_json::json!({"store_path": "examples/store.duckdb", "policy_path": "test.toon"}),
        ),
        (
            "tumult_autopilot_respond",
            serde_json::json!({
                "store_path": "examples/store.duckdb",
                "decision_id": "d-1",
                "approve": false,
            }),
        ),
    ] {
        assert_refused(&served, tool, arguments).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_that_writes_files_in_a_folder_may_use_a_folder_above_a_listed_one() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());

    for (tool, arguments) in [
        (
            "tumult_autopilot_export",
            serde_json::json!({"dir": "examples"}),
        ),
        (
            "tumult_recommend",
            serde_json::json!({"generate_experiments_dir": "examples"}),
        ),
    ] {
        let text = match refusal(&served.handler, tool, arguments.clone()).await {
            Ok(text) | Err(text) => text,
        };
        assert!(
            !text.contains(tumult_core::tool_policy::WRITE_RULE),
            "{tool} {arguments}: {text}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_file_that_is_not_taken_lets_no_tool_write() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());
    let policy = crate::handler::test_support::operator_policy_of(tmp.path())
        .unwrap_or_else(|| tmp.path().join(".admin").join(".tumult").join("tools.toon"));
    std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o666)).unwrap();

    let text = refusal(
        &served.handler,
        "tumult_create_experiment",
        serde_json::json!({"output_path": "new.toon"}),
    )
    .await
    .unwrap_or_else(|text| panic!("not refused: {text}"));

    assert!(text.contains(tumult_exec::POLICY_NOT_TAKEN), "{text}");
    assert!(!text.contains(policy.to_str().unwrap()), "{text}");
    assert!(!tmp.path().join("new.toon").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_files_beside_a_store_are_not_written_in_a_folder_of_load_scripts() {
    for (beside, to) in [
        ("store.duckdb.wal", "examples/k6/evil.js"),
        ("store.duckdb.tmp", "examples/k6"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let _env = private_home(tmp.path());
        let served = served(tmp.path());
        std::os::unix::fs::symlink(tmp.path().join(to), tmp.path().join(beside)).unwrap();

        assert_refused(
            &served,
            "tumult_coverage",
            serde_json::json!({"store_path": "store.duckdb"}),
        )
        .await;
        assert!(!served.loads.join("evil.js").exists(), "{beside}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_store_is_not_made_at_or_above_a_folder_of_load_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let served = served(tmp.path());

    // The files beside such a store lie outside the folder: the store
    // itself is judged.
    for store in ["examples/k6", "examples"] {
        assert_refused(
            &served,
            "tumult_coverage",
            serde_json::json!({"store_path": store}),
        )
        .await;
    }
}
