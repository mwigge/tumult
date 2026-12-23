use super::*;

#[test]
fn all_tools_listed() {
    let tools = vec![
        RunExperimentTool::tool(),
        ValidateTool::tool(),
        AnalyzeTool::tool(),
        ReadJournalTool::tool(),
        ListJournalsTool::tool(),
        DiscoverTool::tool(),
        CreateExperimentTool::tool(),
        QueryTracesTool::tool(),
        StoreStatsTool::tool(),
        AnalyzeStoreTool::tool(),
        ListExperimentsTool::tool(),
        ReportTool::tool(),
        ComplianceTool::tool(),
        TrendTool::tool(),
        AgentsTool::tool(),
        GameDayCreateTool::tool(),
        GameDayRunTool::tool(),
        GameDayAnalyzeTool::tool(),
        GameDayListTool::tool(),
        RecommendTool::tool(),
        CoverageTool::tool(),
        AgenticListScenariosTool::tool(),
        AgenticSmokeTool::tool(),
        AgenticRunExperimentTool::tool(),
        ChaosGraphQueryTool::tool(),
        ChaosGraphNeighborsTool::tool(),
        ChaosGraphCoverageGapsTool::tool(),
        ChaosGraphCypherTool::tool(),
        FaultCatalogTool::tool(),
        ScaffoldExperimentTool::tool(),
        TopologyImportTool::tool(),
        TopologyMapTool::tool(),
        ComplianceLineageTool::tool(),
        RecommendInjectionTool::tool(),
        AutopilotRunTool::tool(),
        AutopilotStatusTool::tool(),
        AutopilotRespondTool::tool(),
        AutopilotExportTool::tool(),
        AutopilotNotifyTool::tool(),
        ManualListTool::tool(),
        ManualGetTool::tool(),
        ManualCreateDraftTool::tool(),
        ManualPlansListTool::tool(),
        WhoamiTool::tool(),
        RisksTool::tool(),
        DueTool::tool(),
        RunFindingsTool::tool(),
        CompareRunsTool::tool(),
        EvidenceTool::tool(),
        DryRunTool::tool(),
        SubmitRunTool::tool(),
        RunStatusTool::tool(),
        SuggestExperimentsTool::tool(),
        DraftExperimentTool::tool(),
        BacklogTool::tool(),
        DraftTextTool::tool(),
    ];
    assert_eq!(tools.len(), 56);
}

#[test]
fn handler_has_semaphore_with_correct_limit() {
    let handler = TumultHandler::with_auth(
        std::env::current_dir().unwrap_or_else(|_| "/".into()),
        McpAuth::none(),
    );
    assert_eq!(
        handler.semaphore.available_permits(),
        MAX_CONCURRENT_TOOL_CALLS
    );
}

#[test]
fn tool_names_follow_convention() {
    let tools = vec![
        RunExperimentTool::tool(),
        ValidateTool::tool(),
        AnalyzeTool::tool(),
        ReadJournalTool::tool(),
        ListJournalsTool::tool(),
        DiscoverTool::tool(),
        CreateExperimentTool::tool(),
        QueryTracesTool::tool(),
        StoreStatsTool::tool(),
        AnalyzeStoreTool::tool(),
        ListExperimentsTool::tool(),
        ReportTool::tool(),
        ComplianceTool::tool(),
        TrendTool::tool(),
        AgentsTool::tool(),
        GameDayCreateTool::tool(),
        GameDayRunTool::tool(),
        GameDayAnalyzeTool::tool(),
        GameDayListTool::tool(),
        RecommendTool::tool(),
        CoverageTool::tool(),
        AgenticListScenariosTool::tool(),
        AgenticSmokeTool::tool(),
        AgenticRunExperimentTool::tool(),
        ChaosGraphQueryTool::tool(),
        ChaosGraphNeighborsTool::tool(),
        ChaosGraphCoverageGapsTool::tool(),
        ChaosGraphCypherTool::tool(),
        FaultCatalogTool::tool(),
        ScaffoldExperimentTool::tool(),
        TopologyImportTool::tool(),
        TopologyMapTool::tool(),
        ComplianceLineageTool::tool(),
        RecommendInjectionTool::tool(),
        AutopilotRunTool::tool(),
        AutopilotStatusTool::tool(),
        AutopilotRespondTool::tool(),
        AutopilotExportTool::tool(),
        AutopilotNotifyTool::tool(),
        ManualListTool::tool(),
        ManualGetTool::tool(),
        ManualCreateDraftTool::tool(),
        ManualPlansListTool::tool(),
        WhoamiTool::tool(),
        RisksTool::tool(),
        DueTool::tool(),
        RunFindingsTool::tool(),
        CompareRunsTool::tool(),
        EvidenceTool::tool(),
        DryRunTool::tool(),
        SubmitRunTool::tool(),
        RunStatusTool::tool(),
        SuggestExperimentsTool::tool(),
        DraftExperimentTool::tool(),
        BacklogTool::tool(),
        DraftTextTool::tool(),
    ];
    for tool in &tools {
        assert!(
            tool.name.starts_with("tumult_"),
            "tool name '{}' must start with tumult_",
            tool.name
        );
    }
}

/// Verify that the handler struct carries an `auth` field.
/// This ensures authentication is structurally wired in, not just declared.
#[test]
fn auth_wired_into_handler() {
    // A handler with a configured token must carry it in the auth field.
    let handler = TumultHandler::with_auth(
        "/tmp".into(),
        McpAuth::single_operator("handler-secret".into()),
    );
    // Auth check without token should fail (token is set on handler).
    assert!(handler.auth.check(None).is_err());
    // Auth check with correct bearer should pass.
    assert!(handler.auth.check(Some("Bearer handler-secret")).is_ok());
}

/// Verify the handler accepts requests when the correct bearer token is supplied.
#[test]
fn auth_wired_accepts_valid_token() {
    let handler = TumultHandler::with_auth(
        "/tmp".into(),
        McpAuth::single_operator("valid-token-xyz".into()),
    );
    assert!(handler.auth.check(Some("Bearer valid-token-xyz")).is_ok());
    assert!(handler.auth.check(Some("Bearer wrong")).is_err());
}

#[test]
fn handler_with_workspace_root_sets_path() {
    let handler = TumultHandler::with_workspace_root("/tmp".into());
    assert_eq!(handler.workspace_root, std::path::PathBuf::from("/tmp"));
}

#[test]
fn workspace_root_str_returns_valid_path_for_utf8_root() {
    let handler = TumultHandler::with_workspace_root("/tmp".into());
    let result = handler.workspace_root_str();
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), "/tmp");
}

#[test]
fn resolve_path_returns_error_for_traversal() {
    let tmp = tempfile::tempdir().unwrap();
    let handler = TumultHandler::with_workspace_root(tmp.path().to_path_buf());
    let result = handler.resolve_path("../../etc/passwd");
    assert!(result.is_err(), "path traversal must be rejected");
}

// ── ServerHandler round trips (dispatch) ─────────────────────
//
// These tests invoke `handle_list_tools_request` / `handle_call_tool_request`
// directly against a stub `McpServer` runtime — no transport, no network.

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_tools_round_trip_returns_all_registered_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let handler = open_handler(tmp.path());
    let result = handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("list_tools must succeed");

    // Every name dispatched in handle_call_tool_request must be listed.
    let expected = [
        "tumult_run_experiment",
        "tumult_validate",
        "tumult_analyze",
        "tumult_read_journal",
        "tumult_list_journals",
        "tumult_discover",
        "tumult_create_experiment",
        "tumult_query_traces",
        "tumult_store_stats",
        "tumult_analyze_store",
        "tumult_list_experiments",
        "tumult_report",
        "tumult_compliance",
        "tumult_trend",
        "tumult_agents",
        "tumult_gameday_create",
        "tumult_gameday_run",
        "tumult_gameday_analyze",
        "tumult_gameday_list",
        "tumult_recommend",
        "tumult_coverage",
        "tumult_agentic_list_scenarios",
        "tumult_agentic_smoke",
        "tumult_agentic_run_experiment",
        "tumult_chaosgraph_query",
        "tumult_chaosgraph_neighbors",
        "tumult_chaosgraph_coverage_gaps",
        "tumult_fault_catalog",
        "tumult_scaffold_experiment",
        "tumult_chaosgraph_cypher",
        "tumult_topology_import",
        "tumult_topology_map",
        "tumult_compliance_lineage",
        "tumult_recommend_injection",
        "tumult_autopilot_run",
        "tumult_autopilot_status",
        "tumult_autopilot_respond",
        "tumult_autopilot_export",
        "tumult_autopilot_notify",
        "tumult_manual_list",
        "tumult_manual_get",
        "tumult_manual_create_draft",
        "tumult_manual_plans_list",
        "tumult_whoami",
        "tumult_risks",
        "tumult_due",
        "tumult_run_findings",
        "tumult_compare_runs",
        "tumult_evidence",
        "tumult_dry_run",
        "tumult_submit_run",
        "tumult_run_status",
        "tumult_suggest_experiments",
        "tumult_draft_experiment",
        "tumult_backlog",
        "tumult_draft_text",
    ];
    let names: Vec<&str> = result.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names.len(),
        expected.len(),
        "listed tool count must match dispatch arms: {names:?}"
    );
    for name in expected {
        assert!(names.contains(&name), "tool '{name}' missing from list");
    }
    let unique: std::collections::HashSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len(), "tool names must be unique");
    assert!(result.next_cursor.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_tools_every_tool_has_description_and_object_schema() {
    let tmp = tempfile::tempdir().unwrap();
    let handler = open_handler(tmp.path());
    let result = handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("list_tools must succeed");

    for tool in &result.tools {
        assert!(
            tool.description.as_deref().is_some_and(|d| !d.is_empty()),
            "tool '{}' must have a non-empty description",
            tool.name
        );
        let schema = serde_json::to_value(&tool.input_schema)
            .unwrap_or_else(|e| panic!("schema for '{}' must serialize: {e}", tool.name));
        assert_eq!(
            schema.get("type").and_then(serde_json::Value::as_str),
            Some("object"),
            "input schema for '{}' must be a JSON object schema: {schema}",
            tool.name
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_tool_description_calls_every_experiment_a_chaos_experiment() {
    let tmp = tempfile::tempdir().unwrap();
    let handler = open_handler(tmp.path());
    let result = handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("list_tools must succeed");

    for tool in &result.tools {
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            !description.contains("chaos experiment"),
            "{}: {description}",
            tool.name
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_game_day_tools_name_the_game_day_score_and_no_tool_a_resilience_score() {
    let tmp = tempfile::tempdir().unwrap();
    let handler = open_handler(tmp.path());
    let result = handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("list_tools must succeed");

    for tool in &result.tools {
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            !description.to_lowercase().contains("resilience score"),
            "{}: {description}",
            tool.name
        );
    }
    for name in ["tumult_gameday_run", "tumult_gameday_analyze"] {
        let tool = result
            .tools
            .iter()
            .find(|tool| tool.name == name)
            .expect("the tool is listed");
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.contains("GameDay score"),
            "{name}: {description}"
        );
    }
}

#[test]
fn tool_annotations_reflect_tool_behavior() {
    // Read-only, idempotent, closed-world tools. The agentic tools are
    // deterministic in-memory simulations (fake adapters only), so they
    // are classified read-only despite their "run" names.
    let read_only = [
        ValidateTool::tool(),
        AnalyzeTool::tool(),
        ReadJournalTool::tool(),
        ListJournalsTool::tool(),
        DiscoverTool::tool(),
        QueryTracesTool::tool(),
        StoreStatsTool::tool(),
        AnalyzeStoreTool::tool(),
        ListExperimentsTool::tool(),
        ComplianceTool::tool(),
        TrendTool::tool(),
        AgentsTool::tool(),
        GameDayAnalyzeTool::tool(),
        GameDayListTool::tool(),
        CoverageTool::tool(),
        AgenticListScenariosTool::tool(),
        AgenticSmokeTool::tool(),
        AgenticRunExperimentTool::tool(),
        ChaosGraphQueryTool::tool(),
        ChaosGraphNeighborsTool::tool(),
        ChaosGraphCoverageGapsTool::tool(),
        ChaosGraphCypherTool::tool(),
        FaultCatalogTool::tool(),
        ScaffoldExperimentTool::tool(),
        TopologyMapTool::tool(),
        ComplianceLineageTool::tool(),
        RecommendInjectionTool::tool(),
        AutopilotStatusTool::tool(),
        WhoamiTool::tool(),
        RisksTool::tool(),
        DueTool::tool(),
        RunFindingsTool::tool(),
        CompareRunsTool::tool(),
        EvidenceTool::tool(),
        RunStatusTool::tool(),
        SuggestExperimentsTool::tool(),
        BacklogTool::tool(),
        DraftTextTool::tool(),
    ];
    for tool in &read_only {
        let a = tool
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("'{}' must carry annotations", tool.name));
        assert_eq!(a.read_only_hint, Some(true), "read_only: {}", tool.name);
        assert_eq!(a.idempotent_hint, Some(true), "idempotent: {}", tool.name);
        assert_eq!(a.open_world_hint, Some(false), "open_world: {}", tool.name);
    }

    // Chaos executors: destructive and open-world.
    for tool in &[RunExperimentTool::tool(), GameDayRunTool::tool()] {
        let a = tool
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("'{}' must carry annotations", tool.name));
        assert_eq!(a.destructive_hint, Some(true), "destructive: {}", tool.name);
        assert_eq!(a.read_only_hint, Some(false), "read_only: {}", tool.name);
        assert_eq!(a.idempotent_hint, Some(false), "idempotent: {}", tool.name);
        assert_eq!(a.open_world_hint, Some(true), "open_world: {}", tool.name);
    }

    // A dry run starts nothing, but beside a daemon it registers the
    // definition: that is a write, and the same one each time.
    let look = DryRunTool::tool().annotations.expect("annotations");
    assert_eq!(look.read_only_hint, Some(false));
    assert_eq!(look.destructive_hint, Some(false));
    assert_eq!(look.idempotent_hint, Some(true));
    assert_eq!(look.open_world_hint, Some(false));

    // A request for a run: destructive and open-world, as the run is, and
    // one key asks once.
    let submit = SubmitRunTool::tool().annotations.expect("annotations");
    assert_eq!(submit.destructive_hint, Some(true));
    assert_eq!(submit.read_only_hint, Some(false));
    assert_eq!(submit.idempotent_hint, Some(true));
    assert_eq!(submit.open_world_hint, Some(true));

    // create_experiment and gameday_create write a new local file:
    // additive, not idempotent (second call errors), closed-world.
    for tool in &[CreateExperimentTool::tool(), GameDayCreateTool::tool()] {
        let a = tool
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("'{}' must carry annotations", tool.name));
        assert_eq!(
            a.destructive_hint,
            Some(false),
            "destructive: {}",
            tool.name
        );
        assert_eq!(a.read_only_hint, Some(false), "read_only: {}", tool.name);
        assert_eq!(a.idempotent_hint, Some(false), "idempotent: {}", tool.name);
        assert_eq!(a.open_world_hint, Some(false), "open_world: {}", tool.name);
    }

    // topology_import replaces the declared-topology sub-graph of the
    // store: destructive, but idempotent (re-import converges) and
    // closed-world.
    let import = TopologyImportTool::tool();
    let a = import.annotations.as_ref().expect("import annotations");
    assert_eq!(a.destructive_hint, Some(true));
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));

    // report may write a new file (output_path): additive, not idempotent
    // (a second call on the same path errors), closed-world. Annotations
    // are static, so the write-capable classification wins over the
    // inline-only path.
    let report = ReportTool::tool();
    let a = report.annotations.as_ref().expect("report annotations");
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));

    // recommend can spawn a local agent CLI (which may reach its model
    // API over the network) and can write validated experiment files.
    let recommend = RecommendTool::tool();
    let a = recommend
        .annotations
        .as_ref()
        .expect("recommend annotations");
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(true));

    // autopilot_run persists new decision records on every pass (not
    // idempotent) and, with execute=true, runs playbook experiments
    // against real targets (open-world) — real fault injection, so the
    // annotation is honest about the destructive potential even though
    // the default (execute=false) only decides and records.
    let run = AutopilotRunTool::tool();
    let a = run.annotations.as_ref().expect("autopilot run annotations");
    assert_eq!(a.destructive_hint, Some(true));
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(true));

    // autopilot_respond appends exactly one human event per decision (a
    // second response errors — not idempotent); approval runs the
    // playbook experiment (open-world) after the gate re-evaluation, so
    // it is destructive exactly like autopilot_run with execute=true.
    let respond = AutopilotRespondTool::tool();
    let a = respond
        .annotations
        .as_ref()
        .expect("autopilot respond annotations");
    assert_eq!(a.destructive_hint, Some(true));
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(true));

    // autopilot_export re-writes the same Parquet files into the target
    // directory: a converging local file write.
    let export = AutopilotExportTool::tool();
    let a = export
        .annotations
        .as_ref()
        .expect("autopilot export annotations");
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_tools_advertises_output_schema_for_exactly_the_structured_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let handler = open_handler(tmp.path());
    let result = handler
        .handle_list_tools_request(None, stub_runtime())
        .await
        .expect("list_tools must succeed");

    for tool in &result.tools {
        let expected =
            crate::handler::output_schema::STRUCTURED_TOOLS.contains(&tool.name.as_ref());
        assert_eq!(
            tool.output_schema.is_some(),
            expected,
            "output schema advertisement mismatch for '{}'",
            tool.name
        );
        assert!(
            tool.annotations.is_some(),
            "tool '{}' must carry annotations",
            tool.name
        );
    }
}

/// An import replaces the whole declared topology, so it takes the role
/// that `POST /api/topology` of the daemon takes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_an_admin_imports_a_topology() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let lake = tmp.path().join("lake.duckdb");
    drop(tumult_lake::AnalyticsStore::open(&lake).unwrap());
    let roles = [
        ("op-tok", Role::Operator),
        ("approve-tok", Role::Approver),
        ("admin-tok", Role::Admin),
    ];
    let handler = TumultHandler::with_auth(
        tmp.path().to_path_buf(),
        McpAuth::from_tokens(
            roles
                .iter()
                .map(|(token, role)| ((*token).to_string(), *role))
                .collect(),
        ),
    );
    let services = || {
        tumult_query::graph_query(
            &tumult_lake::AnalyticsStore::open_read_only(&lake).unwrap(),
            "service",
            None,
        )
        .unwrap()
        .len()
    };

    for (token, role) in roles {
        let answer = handler
            .handle_call_tool_request(
                call_params(
                    "tumult_topology_import",
                    serde_json::json!({"toml_content": "[[service]]\nname = \"db\"\n"}),
                    Some(&format!("Bearer {token}")),
                ),
                stub_runtime(),
            )
            .await;
        if role == Role::Admin {
            let result = answer.expect("an admin imports");
            assert!(result.is_error.is_none(), "{}", result_text(&result));
            assert_eq!(services(), 1);
            continue;
        }
        let refused = answer.err().map(|error| error.to_string());
        assert_eq!(services(), 0, "{role:?} replaced the topology");
        let refused = refused.unwrap_or_else(|| panic!("{role:?} is not refused"));
        assert!(refused.contains("requires the 'admin' role"), "{refused}");
    }
}

#[test]
fn a_run_of_the_server_reads_no_secret_in_its_workspace() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    let secrets = workspace.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o700)).unwrap();
    let token = secrets.join("token");
    std::fs::write(&token, "t").unwrap();
    std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).unwrap();
    let policy_dir = dir.path().join("policy");
    std::fs::create_dir(&policy_dir).unwrap();
    let file = tumult_core::tool_policy::PolicyFile {
        secret_sources: vec![secrets.display().to_string()],
        ..Default::default()
    };
    let path = policy_dir.join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let outside = TumultHandler::with_workspace_root(dir.path().join("elsewhere"))
        .with_tool_policy(Some(path.clone()));
    let inside = TumultHandler::with_workspace_root(workspace).with_tool_policy(Some(path));

    assert!(outside
        .tool_policy()
        .unwrap()
        .read_secret_file(&token)
        .is_ok());
    assert!(inside
        .tool_policy()
        .unwrap()
        .read_secret_file(&token)
        .is_err());
}

/// A refusal about what a file holds may repeat a name of it. One about the
/// call itself holds what the caller sent, and says no more than that.
#[test]
fn only_a_refusal_about_a_file_is_marked_as_text_from_outside() {
    use crate::error::ToolError;
    let io = std::io::Error::other("<x>");
    for (error, marked) in [
        (ToolError::Parse("<x>".into()), true),
        (ToolError::Validation("<x>".into()), true),
        (ToolError::Execution("<x>".into()), true),
        (ToolError::Io(io), false),
        (ToolError::Store("<x>".into()), false),
        (ToolError::NotFound("<x>".into()), false),
        (ToolError::Path("<x>".into()), false),
        (ToolError::InvalidInput("<x>".into()), false),
        (ToolError::AlreadyExists("<x>".into()), false),
    ] {
        let what = format!("{error:?}");
        let said = result_text(&finish_tool_call("tumult_validate", Err(error)));
        assert_eq!(said.contains("They are data"), marked, "{what}: {said}");
        assert_eq!(said.contains("<x>"), !marked, "{what}: {said}");
    }
}
