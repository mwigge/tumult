//! Lists tools and dispatches tool calls.

use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, GetPromptRequestParams, GetPromptResult,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResult, RequestMetaObject,
    Resource,
};
use rmcp::ErrorData;

use crate::facts::places::{templates, Place};
use crate::tools;
use tumult_core::tool_policy::Written;

use super::caller::rule_for_fact;
use super::output_schema::listed_output_schema;
use super::schema::{
    AgenticListScenariosTool, AgenticRunExperimentTool, AgenticSmokeTool, AgentsTool,
    AnalyzeStoreTool, AnalyzeTool, AutopilotExportTool, AutopilotNotifyTool, AutopilotRespondTool,
    AutopilotRunTool, AutopilotStatusTool, BacklogTool, ChaosGraphCoverageGapsTool,
    ChaosGraphCypherTool, ChaosGraphNeighborsTool, ChaosGraphQueryTool, CompareRunsTool,
    ComplianceLineageTool, ComplianceTool, CoverageTool, CreateExperimentTool, DiscoverTool,
    DraftExperimentTool, DraftTextTool, DryRunTool, DueTool, EvidenceTool, FaultCatalogTool,
    GameDayAnalyzeTool, GameDayCreateTool, GameDayListTool, GameDayRunTool, ListExperimentsTool,
    ListJournalsTool, ManualCreateDraftTool, ManualGetTool, ManualListTool, ManualPlansListTool,
    QueryTracesTool, ReadJournalTool, RecommendInjectionTool, RecommendTool, ReportTool, RisksTool,
    RunExperimentTool, RunFindingsTool, RunStatusTool, ScaffoldExperimentTool, StoreStatsTool,
    SubmitRunTool, SuggestExperimentsTool, TopologyImportTool, TopologyMapTool, TrendTool,
    ValidateTool, WhoamiTool,
};
use super::{authorization, client_name, CallToolError, Caller, Role, Sender, TumultHandler};

// Per-tool-family dispatch bodies. Each module adds `tool_*` methods to
// `TumultHandler`; `handle_call_tool_request` below routes to them.
mod agentic;
mod analytics;
mod autopilot;
mod experiment;
mod facts;
mod gameday;
mod graph;
mod journal;
mod manual;
mod meta;
mod requests;
mod topology;

/// Minimum [`Role`] required to invoke a tool: the least role of its rule
/// in [`super::caller::rule_for_tool`], the one table the dispatcher reads.
/// Every tool the server lists has a rule.
#[cfg(test)]
pub(crate) fn required_role_for_tool(name: &str) -> Role {
    super::caller::rule_for_tool(name)
        .unwrap_or_else(|| panic!("the tool {name} has no rule"))
        .least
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
        return Err(CallToolError::invalid_arguments(format!(
            "limit {limit} exceeds the maximum of {LIST_LIMIT_MAX}"
        )));
    }
    let limit =
        usize::try_from(limit).map_err(|_| CallToolError::invalid_arguments("limit too large"))?;
    let offset = usize::try_from(offset)
        .map_err(|_| CallToolError::invalid_arguments("offset too large"))?;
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
            .map_err(|e| CallToolError::invalid_argument("path", self.said_of(&e)))?;
        let lake = super::schema::default_store_path();
        if tools::is_file_of_lake(&resolved, std::path::Path::new(&lake)) {
            return Err(CallToolError::invalid_argument(
                "path",
                format!(
                    "{} is a file of the lake of the server; choose another path",
                    resolved.display()
                ),
            ));
        }
        self.refuse_a_kept_place("path", user_path, &resolved, written)?;
        resolved
            .to_str()
            .map(std::string::ToString::to_string)
            .ok_or_else(|| {
                CallToolError::invalid_argument(
                    "path",
                    format!("path contains non-UTF-8 characters: {}", resolved.display()),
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
            Err(CallToolError::invalid_argument(
                argument,
                format!("{user_path} is refused: {why}"),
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
        // Over HTTP the transport limited the caller already, with a 429.
        if sender.caller.is_some() || self.rate_limiter.check(&self.client_key(meta, sender)) {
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
        let refused = |reason: String| CallToolError::invalid_argument("store_path", reason);
        let resolved =
            tools::safe_resolve_output_path(&self.workspace_root, requested).map_err(|e| {
                refused(format!(
                    "{}; a store_path is the configured lake or a store in the workspace",
                    self.said_of(&e)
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
        let caller = self
            .caller_of(meta, &sender)
            .map_err(|refusal| ErrorData::invalid_request(refusal, None))?;
        if let Some(refusal) = caller.refusal("tools/list") {
            return Err(ErrorData::invalid_request(refusal, None));
        }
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
            RisksTool,
            DueTool,
            RunFindingsTool,
            CompareRunsTool,
            EvidenceTool,
            DryRunTool,
            SubmitRunTool,
            RunStatusTool,
            SuggestExperimentsTool,
            DraftExperimentTool,
            BacklogTool,
            DraftTextTool,
        ];
        // The hand-written schemas of the tools that return structured
        // content.
        for tool in &mut tools {
            tool.output_schema = listed_output_schema(&tool.name);
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    pub(crate) async fn handle_call_tool_request(
        &self,
        params: CallToolRequestParams,
        sender: Sender,
    ) -> std::result::Result<CallToolResult, CallToolError> {
        let started = std::time::Instant::now();
        let client = client_name(sender.client.as_deref());
        let caller = self.caller_of(params.meta.as_ref(), &sender);
        let (outcome, answer) = match &caller {
            Err(refusal) => (
                Outcome::Refused,
                Err(CallToolError::from_message(refusal.clone())),
            ),
            Ok(caller) => self.call_as(caller, &params, sender).await,
        };
        crate::telemetry::audit_tool_call(&crate::telemetry::Audit {
            caller: caller.as_ref().ok(),
            client: &client,
            tool: &params.name,
            arguments: params.arguments.as_ref(),
            outcome: outcome.as_str(),
            duration: started.elapsed(),
        });
        answer
    }

    /// Call a tool as `caller`: the rate limit, the rule of the tool, then
    /// the tool. Says how the call ended, for the audit.
    async fn call_as(
        &self,
        caller: &Caller,
        params: &CallToolRequestParams,
        sender: Sender,
    ) -> (Outcome, std::result::Result<CallToolResult, CallToolError>) {
        // Shed floods cheaply, before any dispatch work.
        if let Err(e) = self.check_rate_limit(params.meta.as_ref(), &sender) {
            return (
                Outcome::Limited,
                Err(CallToolError::from_message(e.message)),
            );
        }
        // The rule of the tool: its least role, and the environments it
        // reaches. `Open` (no auth configured) has full access.
        if let Some(refusal) = caller.refusal(&params.name) {
            return (Outcome::Refused, Err(CallToolError::from_message(refusal)));
        }
        // Over HTTP a run goes through the daemon, never past it.
        if let Some(refusal) = self.refusal_of_a_direct_run(params) {
            return (Outcome::Refused, Err(CallToolError::from_message(refusal)));
        }
        match self.dispatch(caller, params, &sender).await {
            Ok(result) if result.is_error == Some(true) => {
                let result = match self.host_paths() {
                    Some(paths) => paths.hidden_in_result(result),
                    None => result,
                };
                (Outcome::Failed, Ok(result))
            }
            Ok(result) => (Outcome::Done, Ok(result)),
            Err(error) => {
                let error = error.of_the_tool(&params.name);
                let error = match self.host_paths() {
                    Some(paths) => CallToolError::from_message(paths.hidden_in(&error.to_string())),
                    None => error,
                };
                (Outcome::Invalid, Err(error))
            }
        }
    }

    /// Why the call `params` may not run steps in this process: over HTTP
    /// the daemon judges and starts every run. `None` for a call that runs
    /// none, and over stdio.
    fn refusal_of_a_direct_run(&self, params: &CallToolRequestParams) -> Option<String> {
        if self.direct_runs {
            return None;
        }
        let run = super::caller::direct_run_of(&params.name)?;
        if !run.asked_by(params.arguments.as_ref()) {
            return None;
        }
        let instead = if self.facts.is_a_daemon() {
            run.instead
        } else {
            "This server has no daemon, so over HTTP it reads and validates only: its operator \
             sets TUMULT_DAEMON_URL. On your own machine, use the server over stdio"
        };
        Some(format!(
            "{} runs steps on the machine of the server, which is off over HTTP. {instead}",
            params.name
        ))
    }

    /// Run the tool a call names, for a caller the rule allows.
    async fn dispatch(
        &self,
        caller: &Caller,
        params: &CallToolRequestParams,
        sender: &Sender,
    ) -> std::result::Result<CallToolResult, CallToolError> {
        let params = params.clone();
        let principal_role = caller.role();
        // Acquire the concurrency permit only after the caller is
        // authenticated and authorized: unauthenticated work must not hold
        // execution slots. A tool of the facts waits for a source that may
        // be slow, so it takes a place of its own kind, in `dispatch_facts`,
        // and so does one that asks the daemon for a run.
        let _permit = if facts::is_one(&params.name) || requests::is_one(&params.name) {
            None
        } else {
            let permit = self
                .semaphore
                .acquire()
                .await
                .map_err(|_| CallToolError::from_message("semaphore closed".to_string()))?;
            Some(permit)
        };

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
            "tumult_whoami" => meta::whoami(&params, caller)?,
            "tumult_risks"
            | "tumult_due"
            | "tumult_run_findings"
            | "tumult_compare_runs"
            | "tumult_evidence"
            | "tumult_suggest_experiments"
            | "tumult_backlog"
            | "tumult_draft_text" => self.dispatch_facts(caller, &params, sender).await?,
            "tumult_dry_run"
            | "tumult_submit_run"
            | "tumult_run_status"
            | "tumult_draft_experiment" => self.dispatch_request(caller, &params, sender).await?,
            _ => return Err(CallToolError::unknown_tool(&params.name)),
        };

        Ok(finish_tool_call(&params.name, result))
    }

    /// Run a tool that answers from the facts of Tumult.
    async fn dispatch_facts(
        &self,
        caller: &Caller,
        params: &CallToolRequestParams,
        sender: &Sender,
    ) -> Dispatched {
        // A wrong argument is told before anything is waited for.
        let question = facts::Question::of(params)?;
        let answer = async {
            let facts = self.facts_for(caller, params.meta.as_ref(), sender)?;
            let _place = self.facts_places.take(caller, facts.deadline()).await?;
            question.answer(&facts).await
        };
        Ok(facts::output(answer.await))
    }

    /// Run a tool that asks the daemon for a run or a draft, with the token
    /// of the caller.
    async fn dispatch_request(
        &self,
        caller: &Caller,
        params: &CallToolRequestParams,
        sender: &Sender,
    ) -> Dispatched {
        // A wrong argument is told before anything is waited for.
        let request = requests::Request::of(params)?;
        let answer = async {
            let facts = self.facts_for(caller, params.meta.as_ref(), sender)?;
            let _place = self.facts_places.take(caller, facts.deadline()).await?;
            request.answer(self, &facts).await
        };
        Ok(facts::output(answer.await))
    }

    /// The files of the workspace the caller may read, and the facts there
    /// is one of.
    pub(crate) async fn handle_list_resources_request(
        &self,
        params: Option<PaginatedRequestParams>,
        sender: Sender,
    ) -> std::result::Result<ListResourcesResult, ErrorData> {
        let params = params.unwrap_or_default();
        let asked = Asked::page("resources/list", &params, &sender);
        self.gated(&asked, async {
            let files = self.caller_of(asked.meta, &sender).is_ok_and(|caller| {
                // A listed file is one the caller may read.
                caller.refusal("resources/read").is_none()
            });
            tokio::task::block_in_place(|| {
                self.list_resources_page(params.cursor.as_deref(), files)
            })
        })
        .await
    }

    /// The addresses of the facts there are more of: a risk, a run, a node.
    pub(crate) async fn handle_list_resource_templates_request(
        &self,
        params: Option<PaginatedRequestParams>,
        sender: Sender,
    ) -> std::result::Result<ListResourceTemplatesResult, ErrorData> {
        let params = params.unwrap_or_default();
        let asked = Asked::page("resources/templates/list", &params, &sender);
        self.gated(&asked, async {
            Ok(ListResourceTemplatesResult::with_all_items(templates()))
        })
        .await
    }

    /// Read a file of the workspace, or a fact.
    pub(crate) async fn handle_read_resource_request(
        &self,
        params: ReadResourceRequestParams,
        sender: Sender,
    ) -> std::result::Result<ReadResourceResult, ErrorData> {
        let place = Place::at(&params.uri);
        let asked = Asked {
            method: "resources/read",
            fact: place.as_ref().ok().and_then(Option::as_ref),
            meta: params.meta.as_ref(),
            arguments: [("uri".to_string(), params.uri.clone().into())]
                .into_iter()
                .collect(),
            sender: &sender,
        };
        self.gated(&asked, async {
            let Some(place) = asked.fact else {
                return match &place {
                    Err(reason) => Err(ErrorData::invalid_params(reason.clone(), None)),
                    Ok(_) => tokio::task::block_in_place(|| self.read_resource_uri(&params.uri)),
                };
            };
            let caller = self
                .caller_of(asked.meta, &sender)
                .map_err(|refusal| ErrorData::invalid_request(refusal, None))?;
            self.read_fact(place, &caller, asked.meta, &sender).await
        })
        .await
    }

    pub(crate) async fn handle_list_prompts_request(
        &self,
        params: Option<PaginatedRequestParams>,
        sender: Sender,
    ) -> std::result::Result<ListPromptsResult, ErrorData> {
        let params = params.unwrap_or_default();
        let asked = Asked::page("prompts/list", &params, &sender);
        self.gated(&asked, async { Ok(super::prompts::list()) })
            .await
    }

    pub(crate) async fn handle_get_prompt_request(
        &self,
        params: GetPromptRequestParams,
        sender: Sender,
    ) -> std::result::Result<GetPromptResult, ErrorData> {
        let given = params.arguments.clone().unwrap_or_default();
        let asked = Asked {
            method: "prompts/get",
            fact: None,
            meta: params.meta.as_ref(),
            arguments: [
                ("arguments".to_string(), given.into()),
                ("name".to_string(), params.name.clone().into()),
            ]
            .into_iter()
            .collect(),
            sender: &sender,
        };
        self.gated(&asked, async { super::prompts::get(&params) })
            .await
    }

    /// A request that is no tool call goes through the gate of one: the
    /// rate limit, the caller, the rule of the request or of the fact it
    /// names in the one table, then `answer`, which does nothing until then.
    /// It writes the audit line, with the request method as the tool and
    /// its arguments digested.
    async fn gated<T>(
        &self,
        asked: &Asked<'_>,
        answer: impl std::future::Future<Output = std::result::Result<T, ErrorData>>,
    ) -> std::result::Result<T, ErrorData> {
        let started = std::time::Instant::now();
        // Shed floods cheaply, before the caller is looked at.
        let rate = self.check_rate_limit(asked.meta, asked.sender);
        let caller = self.caller_of(asked.meta, asked.sender);
        let refusal = match &caller {
            Err(refusal) => Some(refusal.clone()),
            Ok(caller) => match asked.fact {
                Some(place) => caller.refusal_by(rule_for_fact(place), asked.method),
                None => caller.refusal(asked.method),
            },
        };
        let (outcome, result) = match (rate, refusal) {
            (Err(limited), _) => (Outcome::Limited, Err(limited)),
            (Ok(()), Some(refusal)) => (
                Outcome::Refused,
                Err(ErrorData::invalid_request(refusal, None)),
            ),
            (Ok(()), None) => match answer.await {
                Ok(answer) => (Outcome::Done, Ok(answer)),
                Err(mut error) => {
                    if let Some(paths) = self.host_paths() {
                        error.message = paths.hidden_in(&error.message).into();
                    }
                    (Outcome::Invalid, Err(error))
                }
            },
        };
        crate::telemetry::audit_tool_call(&crate::telemetry::Audit {
            caller: caller.as_ref().ok(),
            client: &client_name(asked.sender.client.as_deref()),
            tool: asked.method,
            arguments: Some(&asked.arguments),
            outcome: outcome.as_str(),
            duration: started.elapsed(),
        });
        result
    }
}

/// A request that is no tool call, as the gate and the audit see it.
struct Asked<'a> {
    method: &'static str,
    /// The fact it names, whose rule it then has.
    fact: Option<&'a Place>,
    meta: Option<&'a RequestMetaObject>,
    arguments: serde_json::Map<String, serde_json::Value>,
    sender: &'a Sender,
}

impl<'a> Asked<'a> {
    /// A request for a page of a list.
    fn page(method: &'static str, params: &'a PaginatedRequestParams, sender: &'a Sender) -> Self {
        let cursor = params
            .cursor
            .iter()
            .map(|cursor| ("cursor".to_string(), cursor.clone().into()));
        Self {
            method,
            fact: None,
            meta: params.meta.as_ref(),
            arguments: cursor.collect(),
            sender,
        }
    }
}

/// How a tool call ended, as the audit line says it.
#[derive(Clone, Copy)]
enum Outcome {
    /// The tool ran and answered.
    Done,
    /// The tool ran and failed.
    Failed,
    /// The caller may not call the tool, or the server has no token of it.
    Refused,
    /// The caller is over its rate.
    Limited,
    /// The arguments are not those of the tool, or it is unknown.
    Invalid,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::Limited => "limited",
            Self::Invalid => "invalid",
        }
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
            let said = format!("Error: {e}");
            CallToolResult::error(vec![ContentBlock::text(if tells_of_a_file(&e) {
                crate::facts::from_the_definition(&said)
            } else {
                said
            })])
        }
    }
}

/// Whether `error` is about what a file holds, such as an experiment, a
/// `GameDay` or a journal: then it may repeat a name that someone else wrote.
fn tells_of_a_file(error: &crate::error::ToolError) -> bool {
    use crate::error::ToolError;
    match error {
        ToolError::Parse(_) | ToolError::Validation(_) | ToolError::Execution(_) => true,
        // These name what the caller sent. A fact and a request for a run
        // mark their own refusals.
        ToolError::Io(_)
        | ToolError::Store(_)
        | ToolError::NotFound(_)
        | ToolError::Path(_)
        | ToolError::Outside(_)
        | ToolError::InvalidInput(_)
        | ToolError::AlreadyExists(_) => false,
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
        .map_err(|e| CallToolError::invalid_arguments(e.to_string()))
}

#[cfg(test)]
// `vec![…]` is used to build expected tool name lists inline; the verbosity aids readability in tests.
#[allow(clippy::useless_vec)]
mod tests;
