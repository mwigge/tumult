//! Core tool schemas: experiment execution, validation, analysis, journals,
//! discovery, reporting, compliance, trends, and access.

use super::{default_list_limit, default_store_path};

tool!(
    RunExperimentTool,
    name = "tumult_run_experiment",
    description = "Run an experiment on this machine: it injects real faults. Ask a person first. Over HTTP it is refused: use tumult_submit_run. It writes the journal (default journal.toon) and stores the run unless no_ingest. An existing journal is refused unless force. An objective that names an SLO needs its file in slo_paths. To check a file without a run, use tumult_validate.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = true
);

/// Arguments for the `tumult_run_experiment` tool.
///
/// The journal is persisted and stored unless `no_ingest` is set: in the
/// daemon of `TUMULT_DAEMON_URL` when the server has one, else in the
/// analytics store.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunExperimentTool {
    /// The experiment file.
    pub experiment_path: String,
    /// `on-deviation` (default), `always` or `never`.
    #[serde(default = "default_strategy")]
    pub rollback_strategy: String,
    /// The journal to write (default `journal.toon`).
    pub journal_path: Option<String>,
    /// Replace a journal that is there.
    #[serde(default)]
    pub force: bool,
    /// Do not store the run.
    #[serde(default)]
    pub no_ingest: bool,
    #[serde(default = "default_store_path")]
    pub store_path: String,
    /// `json` (default) or `toon`.
    #[serde(default = "default_journal_format")]
    pub format: String,
    /// The SLO files the objectives name.
    pub slo_paths: Option<Vec<String>>,
}
fn default_strategy() -> String {
    "on-deviation".into()
}
fn default_journal_format() -> String {
    "json".into()
}

tool!(
    ValidateTool,
    name = "tumult_validate",
    description = "Check an experiment file: its syntax and whether each step may run. It starts nothing. For the risk tier and the approver, use tumult_dry_run.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_validate` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidateTool {
    /// The experiment file.
    pub experiment_path: String,
}

tool!(
    AnalyzeTool,
    name = "tumult_analyze",
    description = "SQL over journal files. Use it for files that are not in the lake. For the runs in the lake, use tumult_analyze_store.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_analyze` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeTool {
    /// A journal file or a folder of them.
    pub journals_path: String,
    pub query: String,
}

tool!(
    ReadJournalTool,
    name = "tumult_read_journal",
    description = "Read one journal file, as JSON or TOON, up to 512 KiB. Start with summary=true. For a run in the lake, use tumult_run_findings.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_read_journal` tool.
///
/// Returned text is capped at 512 KiB.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadJournalTool {
    /// The journal file.
    pub journal_path: String,
    /// `json` (default) or `toon`.
    #[serde(default = "default_journal_format")]
    pub format: String,
    /// Only title, status, times and counts.
    #[serde(default)]
    pub summary: bool,
}

tool!(
    ListJournalsTool,
    name = "tumult_list_journals",
    description = "List the journal files of a folder, in pages. For the runs in the lake, use tumult_run_findings.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_list_journals` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListJournalsTool {
    /// The folder. `directory` is taken too.
    #[serde(alias = "directory")]
    pub path: String,
    /// Default 100, at most 1000.
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    #[serde(default)]
    pub offset: u64,
}

tool!(
    DiscoverTool,
    name = "tumult_discover",
    description = "List each plugin with the names of its functions. For their arguments, use tumult_fault_catalog.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_discover` tool (takes none).
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoverTool {}

tool!(
    CreateExperimentTool,
    name = "tumult_create_experiment",
    description = "Write a starter experiment file. For one built around a chosen fault, use tumult_scaffold_experiment.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = false
);

/// Arguments for the `tumult_create_experiment` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateExperimentTool {
    /// The file to write.
    pub output_path: String,
    /// A plugin whose probe the first step reads.
    pub plugin: Option<String>,
}

tool!(
    QueryTracesTool,
    name = "tumult_query_traces",
    description = "The spans of a journal file with their trace and span ids. Use it to find a run in your tracing tool.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_query_traces` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueryTracesTool {
    /// The journal file.
    pub journal_path: String,
}

tool!(
    StoreStatsTool,
    name = "tumult_store_stats",
    description = "How many runs and steps the lake holds, its schema version and size. Not for questions about runs.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_store_stats` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoreStatsTool {
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    AnalyzeStoreTool,
    name = "tumult_analyze_store",
    description =
        "SQL over the evidence tables of the lake. Use it when no other tool answers the question; tumult_risks, tumult_due and tumult_run_findings need no SQL.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_analyze_store` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeStoreTool {
    pub query: String,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ListExperimentsTool,
    name = "tumult_list_experiments",
    description =
        "List the experiment files of the workspace, in pages. For runs, use tumult_run_findings.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_list_experiments` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListExperimentsTool {
    /// A folder of the workspace.
    pub path: Option<String>,
    /// Default 100, at most 1000.
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    #[serde(default)]
    pub offset: u64,
}

tool!(
    ReportTool,
    name = "tumult_report",
    description = "Render a journal as JSON or JUnit XML, inline or into a new file of the workspace. Use it for a CI system. To read a journal, use tumult_read_journal.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = false
);

/// Arguments for the `tumult_report` tool.
///
/// Inline output is capped at 512 KiB; HTML/PDF reports are CLI-only.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportTool {
    /// The journal file.
    pub journal_path: String,
    /// `json` (default) or `junit`.
    #[serde(default = "default_journal_format")]
    pub format: String,
    /// The new file. Left out: the answer holds the report.
    pub output_path: Option<String>,
}

tool!(
    ComplianceTool,
    name = "tumult_compliance",
    description = "Count the journal files that passed, failed or prove nothing, and the recoveries within target, for one framework. For the evidence of a DORA article, use tumult_evidence.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_compliance` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComplianceTool {
    /// A journal file or a folder of them.
    pub journals_path: String,
    /// `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or
    /// `basel-iii`.
    pub framework: String,
}

tool!(
    TrendTool,
    name = "tumult_trend",
    description = "One metric over many journal files, oldest first, with its direction. A run that did not recover is a point with recovered false and a bound. For two runs, use tumult_compare_runs.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_trend` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrendTool {
    /// A journal file or a folder of them.
    pub journals_path: String,
    /// `resilience_score` (default), `duration_ms`, `estimate_accuracy`,
    /// `method_step_count`, `rto_measured_s`, `rto_margin_s`, `rpo_measured_s`
    /// or `rpo_margin_s`.
    #[serde(default = "default_trend_metric")]
    pub metric: String,
    /// Only the last days, such as `30d`.
    pub last: Option<String>,
    /// The system or the technology the journal names.
    pub target: Option<String>,
}
fn default_trend_metric() -> String {
    "resilience_score".into()
}

tool!(
    AgentsTool,
    name = "tumult_agents",
    description = "List the agent CLIs on the server (claude-code, codex), with version and sign-in. Use it before tumult_recommend with agent.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_agents` tool (takes none).
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentsTool {}

tool!(
    WhoamiTool,
    name = "tumult_whoami",
    description = "Your role, and your user and environments when a token names them. Use it when a tool is refused.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_whoami` tool (takes none).
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WhoamiTool {}
