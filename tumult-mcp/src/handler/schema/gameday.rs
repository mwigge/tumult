//! `GameDay` tool schemas.

use super::default_list_limit;

tool!(
    GameDayRunTool,
    name = "tumult_gameday_run",
    description = "Run a GameDay: execute all experiments in a .gameday.toon file under shared load. Returns the GameDay score and compliance status. Refuses, before any experiment runs, while the journal of an earlier run (the .journal.toon alongside the file) is there: set force to replace it. The experiments the file names must be in the workspace. The k6 script it names is a bundled one or in a folder of load_scripts of the tool policy; a relative one starts at the workspace. An objective that names an SLO needs its SLO file in slo_paths. A GameDay that stops before its last experiment fails, and says where and why. With TUMULT_DAEMON_URL on the server, each run of the day is sent to that daemon, and the report has an Ingestion line per run.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = true
);

/// Arguments for the `tumult_gameday_run` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayRunTool {
    /// Path to the `.gameday.toon` file.
    pub gameday_path: String,
    /// Replace the journal of an earlier run (parity with the CLI
    /// `--force`). Without it that journal is kept and the run refused.
    #[serde(default)]
    pub force: bool,
    /// SLO files in the workspace, as `--slo` of `tumult gameday run`: an
    /// objective of an experiment that names an SLO by its id needs the
    /// file of that SLO.
    pub slo_paths: Option<Vec<String>>,
}

tool!(
    GameDayAnalyzeTool,
    name = "tumult_gameday_analyze",
    description = "Analyze a completed GameDay journal: returns the GameDay score, per-experiment results, and compliance article mapping.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_gameday_analyze` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayAnalyzeTool {
    /// Path to the `.gameday.toon` file (reads the .journal.toon alongside it).
    pub gameday_path: String,
}

tool!(
    GameDayCreateTool,
    name = "tumult_gameday_create",
    description = "Create a .gameday.toon campaign file (<name>.gameday.toon in the workspace root) from experiment paths, with optional shared load config (load_tool k6 or oha with its load_script, and load_vus) and compliance framework mapping. Fails if the file already exists.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = false
);

/// Arguments for the `tumult_gameday_create` tool.
///
/// Fails if `<name>.gameday.toon` already exists.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayCreateTool {
    /// `GameDay` name; the file is written as `<name>.gameday.toon`.
    pub name: String,
    /// Experiment `.toon` paths referenced by the campaign (resolved
    /// relative to the gameday file when it is run).
    pub experiments: Vec<String>,
    /// Load tool to run during the campaign: `k6`, `oha`, or `none`
    /// (default: no load).
    pub load_tool: Option<String>,
    /// Load script path recorded in the load config; for `oha`, the URL to
    /// hit. Required with a load tool.
    pub load_script: Option<String>,
    /// Virtual users for the load test (needs a load tool).
    pub load_vus: Option<u32>,
    /// Compliance framework to map: one of `dora`, `nis2`, `pci-dss`,
    /// `iso-22301`, `iso-27001`, `soc2`, `basel-iii`.
    pub framework: Option<String>,
}

tool!(
    GameDayListTool,
    name = "tumult_gameday_list",
    description = "List available GameDay files (.gameday.toon) in the workspace (sorted by path). Supports limit (default 100, max 1000) and offset; structured content is {items, total, offset, limit}.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_gameday_list` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayListTool {
    /// Optional subdirectory to search within.
    pub path: Option<String>,
    /// Maximum number of entries returned (default 100, max 1000).
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    /// Number of entries to skip before the returned page.
    #[serde(default)]
    pub offset: u64,
}
