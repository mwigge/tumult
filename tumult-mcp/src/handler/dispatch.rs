//! Lists tools and dispatches tool calls.

use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResult, RequestMetaObject,
    Resource,
};
use rmcp::ErrorData;

use crate::tools;
use tumult_core::tool_policy::Written;

use super::output_schema::output_schema_for;
use super::schema::{
    AgenticListScenariosTool, AgenticRunExperimentTool, AgenticSmokeTool, AgentsTool,
    AnalyzeStoreTool, AnalyzeTool, AutopilotExportTool, AutopilotNotifyTool, AutopilotRespondTool,
    AutopilotRunTool, AutopilotStatusTool, ChaosGraphCoverageGapsTool, ChaosGraphCypherTool,
    ChaosGraphNeighborsTool, ChaosGraphQueryTool, ComplianceLineageTool, ComplianceTool,
    CoverageTool, CreateExperimentTool, DiscoverTool, FaultCatalogTool, GameDayAnalyzeTool,
    GameDayCreateTool, GameDayListTool, GameDayRunTool, ListExperimentsTool, ListJournalsTool,
    ManualCreateDraftTool, ManualGetTool, ManualListTool, ManualPlansListTool, QueryTracesTool,
    ReadJournalTool, RecommendInjectionTool, RecommendTool, ReportTool, RunExperimentTool,
    ScaffoldExperimentTool, StoreStatsTool, TopologyImportTool, TopologyMapTool, TrendTool,
    ValidateTool, WhoamiTool,
};
use super::{authorization, CallToolError, Role, Sender, TumultHandler};

// Per-tool-family dispatch bodies. Each module adds `tool_*` methods to
// `TumultHandler`; `handle_call_tool_request` below routes to them.
mod agentic;
mod analytics;
mod autopilot;
mod experiment;
mod gameday;
mod graph;
mod journal;
mod manual;
mod meta;
mod topology;

/// Minimum [`Role`] required to invoke a tool.
///
/// Derived from each tool's `read_only_hint` (the source of truth): a tool
/// whose hint is `true` needs [`Role::Viewer`]; everything else — fault
/// injection, execution, file writes, agent spawning — needs
/// [`Role::Operator`], and the import of a topology [`Role::Admin`].
/// **Fail-closed**: any tool not listed here (including an
/// unknown name) requires `Operator`. The `required_roles_match_annotations`
/// test cross-checks this table against every tool's declared `read_only_hint`,
/// so the two can never silently diverge.
pub(crate) fn required_role_for_tool(name: &str) -> Role {
    match name {
        "tumult_validate"
        | "tumult_analyze"
        | "tumult_read_journal"
        | "tumult_list_journals"
        | "tumult_discover"
        | "tumult_query_traces"
        | "tumult_store_stats"
        | "tumult_analyze_store"
        | "tumult_list_experiments"
        | "tumult_compliance"
        | "tumult_trend"
        | "tumult_agents"
        | "tumult_gameday_analyze"
        | "tumult_gameday_list"
        | "tumult_coverage"
        | "tumult_agentic_list_scenarios"
        | "tumult_agentic_smoke"
        | "tumult_agentic_run_experiment"
        | "tumult_chaosgraph_query"
        | "tumult_chaosgraph_neighbors"
        | "tumult_chaosgraph_coverage_gaps"
        | "tumult_chaosgraph_cypher"
        | "tumult_fault_catalog"
        | "tumult_scaffold_experiment"
        | "tumult_topology_map"
        | "tumult_compliance_lineage"
        | "tumult_recommend_injection"
        | "tumult_autopilot_status"
        | "tumult_manual_list"
        | "tumult_manual_get"
        | "tumult_manual_plans_list"
        | "tumult_whoami" => Role::Viewer,
        // As POST /api/topology: the import replaces the declared topology.
        "tumult_topology_import" => Role::Admin,
        // Operator-only (read_only_hint == false), plus any unknown tool:
        // tumult_run_experiment, tumult_create_experiment, tumult_report,
        // tumult_gameday_run, tumult_gameday_create, tumult_recommend,
        // tumult_autopilot_run, tumult_autopilot_respond,
        // tumult_autopilot_export, tumult_manual_create_draft.
        _ => Role::Operator,
    }
}

/// Journal file name used when `tumult_run_experiment` receives no
/// `journal_path` — mirrors the CLI's `--journal-path` default.
const DEFAULT_JOURNAL_PATH: &str = "journal.toon";

/// Maximum accepted value for the list tools' `limit` parameter.
const LIST_LIMIT_MAX: u64 = 1000;

/// Result of a per-family dispatch body: the outer `Result` carries a
/// protocol-level [`CallToolError`] (argument parsing, path validation),
/// while the inner `Result` is the tool-level outcome fed to
/// [`finish_tool_call`]. Routing arms unwrap the outer `Result` with `?`.
type Dispatched =
    std::result::Result<std::result::Result<ToolOutput, crate::error::ToolError>, CallToolError>;

/// Internal result of a dispatched tool call: text content plus the
/// optional structured-content object and any `resource_link` content
/// items appended after the text.
struct ToolOutput {
    text: String,
    structured: Option<serde_json::Map<String, serde_json::Value>>,
    links: Vec<Resource>,
}

impl ToolOutput {
    /// Attach `resource_link` content items to this output.
    fn with_links(mut self, links: Vec<Resource>) -> Self {
        self.links = links;
        self
    }
}

impl From<String> for ToolOutput {
    fn from(text: String) -> Self {
        Self {
            text,
            structured: None,
            links: Vec::new(),
        }
    }
}

impl From<tools::StructuredReport> for ToolOutput {
    fn from(report: tools::StructuredReport) -> Self {
        Self {
            text: report.text,
            structured: Some(report.structured),
            links: Vec::new(),
        }
    }
}

/// Validate the list tools' `limit`/`offset` parameters and convert them
/// to `usize` (limit defaults to 100 via serde, max [`LIST_LIMIT_MAX`]).
fn validate_page(limit: u64, offset: u64) -> std::result::Result<(usize, usize), CallToolError> {
    if limit > LIST_LIMIT_MAX {
        return Err(CallToolError::invalid_arguments(
            "limit",
            Some(format!(
                "limit {limit} exceeds the maximum of {LIST_LIMIT_MAX}"
            )),
        ));
    }
    let limit = usize::try_from(limit)
        .map_err(|_| CallToolError::invalid_arguments("limit", Some("limit too large".into())))?;
    let offset = usize::try_from(offset)
        .map_err(|_| CallToolError::invalid_arguments("offset", Some("offset too large".into())))?;
    Ok((limit, offset))
}

impl TumultHandler {
    /// Validate and resolve a user-supplied *output* path against the
    /// workspace root, for one file the tool writes. See
    /// [`Self::resolve_written`].
    ///
    /// # Errors
    ///
    /// As [`Self::resolve_written`].
    fn resolve_output_path(&self, user_path: &str) -> std::result::Result<String, CallToolError> {
        self.resolve_written(user_path, Written::File)
    }

    /// Validate and resolve a user-supplied folder in which the tool writes
    /// files. See [`Self::resolve_written`].
    ///
    /// # Errors
    ///
    /// As [`Self::resolve_written`].
    fn resolve_output_folder(&self, user_path: &str) -> std::result::Result<String, CallToolError> {
        self.resolve_written(user_path, Written::FilesIn)
    }

    /// The one way a path a call names becomes a path the server writes.
    /// Unlike `resolve_path`, the leaf may not exist yet: only the parent
    /// directory is canonicalized and containment checked (see
    /// `tools::safe_resolve_output_path`). The files of the configured lake
    /// are refused: a lake may be in the workspace, and no tool writes
    /// another file there. So is a path the tool policy keeps from writes
    /// (see [`Self::refuse_a_kept_place`]).
    ///
    /// # Errors
    ///
    /// Returns `CallToolError` if the path escapes the workspace root, is
    /// one of the lake, is kept from writes, or contains non-UTF-8
    /// characters once resolved.
    fn resolve_written(
        &self,
        user_path: &str,
        written: Written,
    ) -> std::result::Result<String, CallToolError> {
        let resolved = tools::safe_resolve_output_path(&self.workspace_root, user_path)
            .map_err(|e| CallToolError::invalid_arguments("path", Some(e.to_string())))?;
        let lake = super::schema::default_store_path();
        if tools::is_file_of_lake(&resolved, std::path::Path::new(&lake)) {
            return Err(CallToolError::invalid_arguments(
                "path",
                Some(format!(
                    "{} is a file of the lake of the server; choose another path",
                    resolved.display()
                )),
            ));
        }
        self.refuse_a_kept_place("path", user_path, &resolved, written)?;
        resolved
            .to_str()
            .map(std::string::ToString::to_string)
            .ok_or_else(|| {
                CallToolError::invalid_arguments(
                    "path",
                    Some(format!(
                        "path contains non-UTF-8 characters: {}",
                        resolved.display()
                    )),
                )
            })
    }

    /// Refuse a write at `resolved`, which a call named as `user_path` in
    /// its argument `argument`, when the tool policy of the server keeps it
    /// from writes: a folder of load scripts, a secret folder, a plugin
    /// folder, a folder of the `PATH` of the steps, a folder of a run, or a
    /// file or folder of Tumult itself (see
    /// `tumult_core::tool_policy::ToolPolicy::may_write`). When the policy
    /// can not be read, nothing is written, and the error names the policy
    /// file as the cause, not the path of the call. The refusal names the
    /// path as the call wrote it, and no folder of the host.
    ///
    /// # Errors
    ///
    /// Returns `CallToolError` when the server does not write there.
    pub(super) fn refuse_a_kept_place(
        &self,
        argument: &str,
        user_path: &str,
        resolved: &std::path::Path,
        written: Written,
    ) -> std::result::Result<(), CallToolError> {
        let refused = |why: &str| {
            Err(CallToolError::invalid_arguments(
                argument,
                Some(format!("{user_path} is refused: {why}")),
            ))
        };
        match self.tool_policy() {
            Ok(policy) if policy.may_write(resolved, written) => Ok(()),
            Ok(_) => refused(tumult_core::tool_policy::WRITE_RULE),
            // The cause is the policy file, not the path of the call.
            Err(cause) => Err(CallToolError::from_message(format!(
                "{cause}; nothing is written"
            ))),
        }
    }

    /// Shed floods cheaply, before authentication or dispatch work: one
    /// token from the caller's bucket. Disabled entirely when the limiter is
    /// configured with RPS 0.
    fn check_rate_limit(
        &self,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> std::result::Result<(), ErrorData> {
        if self.rate_limiter.check(&self.client_key(meta, sender)) {
            return Ok(());
        }
        Err(ErrorData::invalid_request(
            "rate limit exceeded: too many requests; slow down",
            None,
        ))
    }

    /// The bucket of a request: the one of its session, else the one of its
    /// token. Every request without a session and without a valid token
    /// shares one bucket, so a flood of them can not open more.
    fn client_key(&self, meta: Option<&RequestMetaObject>, sender: &Sender) -> String {
        if let Some(session) = &sender.session {
            return format!("session {session}");
        }
        self.auth
            .token_place(authorization(meta, sender))
            .map(|place| format!("token {place}"))
            .unwrap_or_default()
    }
}

impl TumultHandler {
    /// Resolve the analytics store path for a tool call. A viewer-role caller
    /// may not point `DuckDB` at another file (store errors relay host
    /// filesystem layout), so a viewer always gets the configured store.
    /// Every other caller gets the store it asks for, under the rule of
    /// `confined_store_path`.
    ///
    /// # Errors
    ///
    /// Returns `CallToolError` for a store outside the workspace that is not
    /// the configured lake.
    pub(super) fn store_path_for(
        &self,
        role: Option<Role>,
        requested: &str,
    ) -> std::result::Result<String, CallToolError> {
        if role == Some(Role::Viewer) {
            return Ok(super::schema::default_store_path());
        }
        self.confined_store_path(requested)
    }

    /// `requested` when it names the lake the server is set up with
    /// (`TUMULT_LAKE_PATH` or the default path), or a store in the
    /// workspace. Like the other file arguments, a store path that leaves
    /// the workspace is refused, so a call cannot make, read or write a
    /// lake anywhere else on the host. The store, its `.wal` file and its
    /// `.tmp` folder are judged by the rule of the tool policy.
    ///
    /// # Errors
    ///
    /// Returns `CallToolError` for any other path.
    pub(super) fn confined_store_path(
        &self,
        requested: &str,
    ) -> std::result::Result<String, CallToolError> {
        let configured = super::schema::default_store_path();
        if std::path::Path::new(requested) == std::path::Path::new(&configured) {
            return Ok(configured);
        }
        let refused = |reason: String| CallToolError::invalid_arguments("store_path", Some(reason));
        let resolved =
            tools::safe_resolve_output_path(&self.workspace_root, requested).map_err(|e| {
                refused(format!(
                    "{e}; a store_path is the configured lake or a store in the workspace"
                ))
            })?;
        self.refuse_a_kept_place("store_path", requested, &resolved, Written::File)?;
        // DuckDB writes beside the store: its log and a folder of temp files.
        for (ending, written) in [(".wal", Written::File), (".tmp", Written::FilesIn)] {
            let mut beside = resolved.clone().into_os_string();
            beside.push(ending);
            self.refuse_a_kept_place("store_path", requested, beside.as_ref(), written)?;
        }
        resolved
            .to_str()
            .map(std::string::ToString::to_string)
            .ok_or_else(|| refused("store_path contains non-UTF-8 characters".to_string()))
    }
}

/// The requests the server answers. The SDK calls these through its trait, in
/// `super::service`.
impl TumultHandler {
    // Part of the shape the edge calls: every request handler is async.
    #[allow(clippy::unused_async)]
    pub(crate) async fn handle_list_tools_request(
        &self,
        params: Option<PaginatedRequestParams>,
        sender: Sender,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        let meta = params.as_ref().and_then(|params| params.meta.as_ref());
        self.check_rate_limit(meta, &sender)?;
        // tools/list reveals the callable surface (including the destructive
        // tools), so it goes through the same bearer gate as resources/list:
        // when auth is configured a valid token (any role) is required; with
        // no auth configured (loopback-only mode) it stays open.
        self.role_of(meta, &sender)
            .map_err(|refusal| ErrorData::invalid_request(refusal, None))?;
        macro_rules! listed {
            ($($tool:ty),* $(,)?) => {
                vec![$(<$tool>::tool()),*]
            };
        }
        let mut tools = listed![
            RunExperimentTool,
            ValidateTool,
            AnalyzeTool,
            ReadJournalTool,
            ListJournalsTool,
            DiscoverTool,
            CreateExperimentTool,
            QueryTracesTool,
            StoreStatsTool,
            AnalyzeStoreTool,
            ListExperimentsTool,
            ReportTool,
            ComplianceTool,
            TrendTool,
            AgentsTool,
            GameDayCreateTool,
            GameDayRunTool,
            GameDayAnalyzeTool,
            GameDayListTool,
            RecommendTool,
            CoverageTool,
            AgenticListScenariosTool,
            AgenticSmokeTool,
            AgenticRunExperimentTool,
            ChaosGraphQueryTool,
            ChaosGraphNeighborsTool,
            ChaosGraphCoverageGapsTool,
            ChaosGraphCypherTool,
            FaultCatalogTool,
            ScaffoldExperimentTool,
            TopologyImportTool,
            TopologyMapTool,
            ComplianceLineageTool,
            RecommendInjectionTool,
            AutopilotRunTool,
            AutopilotStatusTool,
            AutopilotRespondTool,
            AutopilotExportTool,
            AutopilotNotifyTool,
            ManualListTool,
            ManualGetTool,
            ManualCreateDraftTool,
            ManualPlansListTool,
            WhoamiTool,
        ];
        // The hand-written schemas of the tools that return structured
        // content.
        for tool in &mut tools {
            tool.output_schema = output_schema_for(&tool.name);
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    pub(crate) async fn handle_call_tool_request(
        &self,
        params: CallToolRequestParams,
        sender: Sender,
    ) -> std::result::Result<CallToolResult, CallToolError> {
        // Shed floods cheaply, before any auth or dispatch work.
        self.check_rate_limit(params.meta.as_ref(), &sender)
            .map_err(|e| CallToolError::from_message(e.message))?;

        // Enforce bearer-token authentication and role-based access control.
        let principal_role = self
            .role_of(params.meta.as_ref(), &sender)
            .map_err(CallToolError::from_message)?;
        // `None` == open mode (no auth configured) → full access. Otherwise the
        // resolved role must meet the tool's required role (Operator ⊇ Viewer).
        if let Some(role) = principal_role {
            let required = required_role_for_tool(&params.name);
            if role < required {
                return Err(CallToolError::from_message(format!(
                    "Unauthorized: tool {} requires the '{}' role; token has '{}'",
                    params.name,
                    required.as_str(),
                    role.as_str()
                )));
            }
        }

        // Acquire the concurrency permit only after the caller is
        // authenticated and authorized — unauthenticated work must not hold
        // execution slots.
        let _permit = self
            .semaphore
            .acquire()
            .await
            .map_err(|_| CallToolError::from_message("semaphore closed".to_string()))?;

        crate::telemetry::log_tool_call(&params.name);
        // SpanGuard contains a non-Send OTel context guard. Capture the active
        // context while the span is alive, then drop the guard so the future
        // remains Send. The captured context is passed to run_experiment as
        // parent_context so the resilience.experiment span is linked here, and
        // to the agentic tools for the span of their own.
        let mcp_context = {
            let _span = crate::telemetry::begin_tool_call(&params.name, &sender.trace);
            crate::telemetry::current_context()
        };

        let result = match params.name.as_ref() {
            "tumult_run_experiment" => experiment::run_experiment(self, &params, mcp_context)?,
            "tumult_validate" => experiment::validate(self, &params)?,
            "tumult_analyze" => analytics::analyze(self, &params)?,
            "tumult_read_journal" => journal::read_journal(self, &params)?,
            "tumult_list_journals" => journal::list_journals(self, &params)?,
            "tumult_discover" => meta::discover(&params)?,
            "tumult_create_experiment" => experiment::create_experiment(self, &params)?,
            "tumult_query_traces" => journal::query_traces(self, &params)?,
            "tumult_store_stats" => analytics::store_stats(self, &params, principal_role)?,
            "tumult_analyze_store" => analytics::analyze_store(self, &params, principal_role)?,
            "tumult_list_experiments" => experiment::list_experiments(self, &params)?,
            "tumult_report" => journal::report(self, &params)?,
            "tumult_compliance" => analytics::compliance(self, &params)?,
            "tumult_trend" => analytics::trend(self, &params)?,
            "tumult_agents" => agentic::agents(&params)?,
            "tumult_gameday_create" => gameday::gameday_create(self, &params)?,
            "tumult_gameday_run" => gameday::gameday_run(self, &params)?,
            "tumult_gameday_analyze" => gameday::gameday_analyze(self, &params)?,
            "tumult_gameday_list" => gameday::gameday_list(self, &params)?,
            "tumult_recommend" => analytics::recommend(self, &params)?,
            "tumult_coverage" => analytics::coverage(self, &params, principal_role)?,
            "tumult_agentic_list_scenarios" => agentic::agentic_list_scenarios(&params)?,
            "tumult_agentic_smoke" => agentic::agentic_smoke(&params, mcp_context)?,
            "tumult_agentic_run_experiment" => {
                agentic::agentic_run_experiment(&params, mcp_context)?
            }
            "tumult_chaosgraph_query" => graph::chaosgraph_query(self, &params, principal_role)?,
            "tumult_chaosgraph_neighbors" => {
                graph::chaosgraph_neighbors(self, &params, principal_role)?
            }
            "tumult_chaosgraph_coverage_gaps" => {
                graph::chaosgraph_coverage_gaps(self, &params, principal_role)?
            }
            "tumult_chaosgraph_cypher" => graph::chaosgraph_cypher(self, &params, principal_role)?,
            "tumult_fault_catalog" => meta::fault_catalog(&params)?,
            "tumult_scaffold_experiment" => experiment::scaffold_experiment(&params)?,
            "tumult_topology_import" => topology::topology_import(self, &params)?,
            "tumult_topology_map" => topology::topology_map(self, &params, principal_role)?,
            "tumult_compliance_lineage" => {
                topology::compliance_lineage(self, &params, principal_role)?
            }
            "tumult_recommend_injection" => {
                topology::recommend_injection(self, &params, principal_role)?
            }
            "tumult_autopilot_run" => autopilot::autopilot_run(self, &params)?,
            "tumult_autopilot_status" => {
                autopilot::autopilot_status(self, &params, principal_role)?
            }
            "tumult_autopilot_respond" => autopilot::autopilot_respond(self, &params)?,
            "tumult_autopilot_export" => autopilot::autopilot_export(self, &params)?,
            "tumult_autopilot_notify" => autopilot::autopilot_notify(self, &params)?,
            "tumult_manual_list" => manual::manual_list(self, &params, principal_role)?,
            "tumult_manual_get" => manual::manual_get(self, &params, principal_role)?,
            "tumult_manual_create_draft" => manual::manual_create_draft(self, &params)?,
            "tumult_manual_plans_list" => manual::manual_plans_list(self, &params, principal_role)?,
            "tumult_whoami" => meta::whoami(&params, principal_role)?,
            _ => return Err(CallToolError::unknown_tool(&params.name)),
        };

        Ok(finish_tool_call(&params.name, result))
    }

    #[allow(clippy::unused_async)] // as `handle_list_tools_request`
    pub(crate) async fn handle_list_resources_request(
        &self,
        params: Option<PaginatedRequestParams>,
        sender: Sender,
    ) -> std::result::Result<ListResourcesResult, ErrorData> {
        let params = params.unwrap_or_default();
        self.check_resource_access(params.meta.as_ref(), &sender)?;
        tokio::task::block_in_place(|| self.list_resources_page(params.cursor.as_deref()))
    }

    #[allow(clippy::unused_async)] // as `handle_list_tools_request`
    pub(crate) async fn handle_read_resource_request(
        &self,
        params: ReadResourceRequestParams,
        sender: Sender,
    ) -> std::result::Result<ReadResourceResult, ErrorData> {
        self.check_resource_access(params.meta.as_ref(), &sender)?;
        tokio::task::block_in_place(|| self.read_resource_uri(&params.uri))
    }

    /// Resources go through the same gate as `tools/list`: the rate limit,
    /// then a valid token of any role where tokens are configured.
    fn check_resource_access(
        &self,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> std::result::Result<(), ErrorData> {
        self.check_rate_limit(meta, sender)?;
        self.role_of(meta, sender)
            .map(|_| ())
            .map_err(|refusal| ErrorData::invalid_request(refusal, None))
    }
}

/// Convert a dispatched tool outcome into a `CallToolResult`, emitting the
/// completion/error telemetry event.
fn finish_tool_call(
    tool_name: &str,
    result: std::result::Result<ToolOutput, crate::error::ToolError>,
) -> CallToolResult {
    match result {
        Ok(output) => {
            crate::telemetry::event_tool_completed(tool_name, true);
            let mut result = CallToolResult::default();
            result.content.push(ContentBlock::text(output.text));
            result.structured_content = output.structured.map(serde_json::Value::Object);
            // resource_link content items follow the text block so
            // text-only clients keep working unchanged.
            result
                .content
                .extend(output.links.into_iter().map(ContentBlock::ResourceLink));
            result
        }
        Err(e) => {
            crate::telemetry::event_tool_error(tool_name, &e.to_string());
            // Per MCP spec, tool-level failures are reported inside the
            // result with `isError: true`, not as protocol errors.
            CallToolResult::error(vec![ContentBlock::text(format!("Error: {e}"))])
        }
    }
}

/// The arguments of a call as the tool takes them; a call without
/// `arguments` gives none. A tool refuses a name it does not know (each
/// schema has `deny_unknown_fields`): a call that asks for something the
/// server does not do must not run as if it had not asked.
fn parse_args<T: serde::de::DeserializeOwned>(
    params: &CallToolRequestParams,
) -> std::result::Result<T, CallToolError> {
    let arguments = params.arguments.clone().unwrap_or_default();
    serde_json::from_value(serde_json::Value::Object(arguments))
        .map_err(|e| CallToolError::invalid_arguments("parse_args", Some(e.to_string())))
}

#[cfg(test)]
// `vec![…]` is used to build expected tool name lists inline; the verbosity aids readability in tests.
#[allow(clippy::useless_vec)]
mod tests;
