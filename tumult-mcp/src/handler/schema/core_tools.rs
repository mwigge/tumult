//! Core tool schemas: experiment execution, validation, analysis, journals,
//! discovery, reporting, compliance, trends, and access.

use super::{default_list_limit, default_store_path};

tool!(
    RunExperimentTool,
    name = "tumult_run_experiment",
    description = "Execute a Tumult experiment. Persists the journal (journal_path, default journal.toon in the workspace root), stores it unless no_ingest is set (in the daemon of TUMULT_DAEMON_URL when the server has one, else in the analytics store), and returns the run as JSON (format=json, default) or the journal as TOON (format=toon). Refuses, before anything runs, a journal_path that already holds a journal: choose another journal_path, or set force to replace it. Force replaces a journal and no other file. Over HTTP, rollback_strategy=never and no_ingest are refused unless the operator of the server allows them. An objective that names an SLO needs its SLO file in slo_paths.",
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
    /// Path to the experiment `.toon` file.
    pub experiment_path: String,
    /// One of `on-deviation` (default), `always`, `never`. Over HTTP the
    /// server refuses `never` unless its operator allows it.
    #[serde(default = "default_strategy")]
    pub rollback_strategy: String,
    /// Where to write the journal, relative to the workspace root.
    /// Defaults to `journal.toon` (CLI parity).
    pub journal_path: Option<String>,
    /// Replace a journal already at `journal_path` (parity with the CLI
    /// `--force`). Without it such a journal is kept and the run refused.
    /// A file that is not a journal is kept in any case.
    #[serde(default)]
    pub force: bool,
    /// Skip analytics-store ingestion (parity with the CLI `--no-ingest`).
    /// Over HTTP the server refuses it unless its operator allows it.
    #[serde(default)]
    pub no_ingest: bool,
    /// Analytics store the journal is ingested into, when the server has
    /// no `TUMULT_DAEMON_URL`.
    #[serde(default = "default_store_path")]
    pub store_path: String,
    /// Text content format: `json` (default) or `toon`.
    #[serde(default = "default_journal_format")]
    pub format: String,
    /// SLO files in the workspace, as `--slo` of `tumult run`: an
    /// objective that names an SLO by its id needs the file of that SLO,
    /// and the journal says what the run cost it.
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
    description = "Validate an experiment file for syntax and provider support.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_validate` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidateTool {
    /// Path to the experiment `.toon` file.
    pub experiment_path: String,
}

tool!(
    AnalyzeTool,
    name = "tumult_analyze",
    description = "SQL query over experiment journals via embedded DuckDB.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_analyze` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeTool {
    /// Journal `.toon` file or directory of journals to query.
    pub journals_path: String,
    /// SQL query executed over the journals via `DuckDB`.
    pub query: String,
}

tool!(
    ReadJournalTool,
    name = "tumult_read_journal",
    description = "Read a journal file and return it as JSON (format=json, default) or raw TOON (format=toon). Set summary=true for a compact summary instead of the full journal. Text content is capped at 512 KiB.",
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
    /// Path to the journal `.toon` file.
    pub journal_path: String,
    /// Text content format: `json` (default) or `toon`.
    #[serde(default = "default_journal_format")]
    pub format: String,
    /// Return only a compact summary (title, status, timing, counts).
    #[serde(default)]
    pub summary: bool,
}

tool!(
    ListJournalsTool,
    name = "tumult_list_journals",
    description = "List .toon journal files in a directory (sorted). Supports limit (default 100, max 1000) and offset; structured content is {items, total, offset, limit}.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_list_journals` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListJournalsTool {
    /// Directory to list. `directory` is accepted as a legacy alias.
    #[serde(alias = "directory")]
    pub path: String,
    /// Maximum number of entries returned (default 100, max 1000).
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    /// Number of entries to skip before the returned page.
    #[serde(default)]
    pub offset: u64,
}

tool!(
    DiscoverTool,
    name = "tumult_discover",
    description = "List the plugins Tumult can run: each native plugin with its functions, and each script plugin with its actions. Script probes are not listed.",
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
    description = "Create a new experiment from a template.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = false
);

/// Arguments for the `tumult_create_experiment` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateExperimentTool {
    /// Where to write the new experiment file.
    pub output_path: String,
    /// Optional script plugin: the first step of the starter reads one of
    /// its probes.
    pub plugin: Option<String>,
}

tool!(
    QueryTracesTool,
    name = "tumult_query_traces",
    description = "Query trace data from a journal — returns activity spans with trace/span IDs for observability correlation.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_query_traces` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueryTracesTool {
    /// Path to the journal `.toon` file.
    pub journal_path: String,
}

tool!(
    StoreStatsTool,
    name = "tumult_store_stats",
    description = "Get persistent analytics store statistics — experiment count, activity count, schema version, file size.",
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
        "SQL query over the persistent analytics store (accumulated history from all runs).",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_analyze_store` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeStoreTool {
    /// SQL query executed over the analytics store.
    pub query: String,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ListExperimentsTool,
    name = "tumult_list_experiments",
    description = "List all .toon experiment files recursively from the workspace or a given path (sorted by relative path). Supports limit (default 100, max 1000) and offset; structured content is {items, total, offset, limit}.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_list_experiments` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListExperimentsTool {
    /// Optional subdirectory to search within (relative to workspace root).
    pub path: Option<String>,
    /// Maximum number of entries returned (default 100, max 1000).
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    /// Number of entries to skip before the returned page.
    #[serde(default)]
    pub offset: u64,
}

tool!(
    ReportTool,
    name = "tumult_report",
    description = "Render an experiment journal as a report: format=json (raw journal JSON, default) or format=junit (JUnit XML, one testcase per step, one per check of the steady state and one per objective). With output_path the report is written inside the workspace, as a new file, and the path is returned: a file that exists is refused. Otherwise the content is returned inline (capped at 512 KiB). HTML/PDF reports are CLI-only.",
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
    /// Path to the journal `.toon` file.
    pub journal_path: String,
    /// Report format: `json` (default) or `junit`.
    #[serde(default = "default_journal_format")]
    pub format: String,
    /// Where to write the report, relative to the workspace root. When
    /// omitted the report content is returned inline.
    pub output_path: Option<String>,
}

tool!(
    ComplianceTool,
    name = "tumult_compliance",
    description = "Regulatory compliance summary over journals (a .toon journal file or a directory of them): the runs that passed, failed or prove nothing, the pass rate, and the runs that recovered within target, for a target framework. Numbers only. A folder with no journal is an error. Valid frameworks: dora, nis2, pci-dss, iso-22301, iso-27001, soc2, basel-iii.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_compliance` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComplianceTool {
    /// Journal `.toon` file or directory containing journal files.
    pub journals_path: String,
    /// Target framework: one of `dora`, `nis2`, `pci-dss`, `iso-22301`,
    /// `iso-27001`, `soc2`, `basel-iii`.
    pub framework: String,
}

tool!(
    TrendTool,
    name = "tumult_trend",
    description = "Cross-run metric trend over journals (a .toon journal file or a directory of them): metric one of resilience_score (default), duration_ms, estimate_accuracy, method_step_count, rto_measured_s, rto_margin_s, rpo_measured_s, rpo_margin_s; optional last window (e.g. 30d) and target (the system or the technology the journal names). Returns time-ordered points and a direction verdict. A run that did not recover is a point with recovered false and a bound; runs that saw no outage or measured nothing are counted, not points.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_trend` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrendTool {
    /// Journal `.toon` file or directory containing journal files.
    pub journals_path: String,
    /// Metric to track: `resilience_score` (default), `duration_ms`,
    /// `estimate_accuracy`, `method_step_count`, `rto_measured_s`,
    /// `rto_margin_s`, `rpo_measured_s` or `rpo_margin_s`.
    #[serde(default = "default_trend_metric")]
    pub metric: String,
    /// Time window in days (e.g. `30d`).
    pub last: Option<String>,
    /// Only the runs on this target: the system or the technology the
    /// journal names, whole and in any case.
    pub target: Option<String>,
}
fn default_trend_metric() -> String {
    "resilience_score".into()
}

tool!(
    AgentsTool,
    name = "tumult_agents",
    description = "List agent CLI adapters (claude-code, codex) with install, version, and auth state. Probes local binaries by spawning short version checks (no network access, no prompts).",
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
    description = "Return the caller's resolved access role. Structured content is {role: 'viewer'|'operator'|'approver'|'admin', authenticated: bool}: `role` is the role this request's bearer token maps to (viewer = read-only tools only, operator-or-above = every tool including fault injection/execution), and `authenticated` is true when a configured token validated the request (false in loopback open mode, where every caller has full access without a token). Read-only and viewer-callable — a client uses it to discover its own permissions and adapt its UI to them.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_whoami` tool (takes none).
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WhoamiTool {}
