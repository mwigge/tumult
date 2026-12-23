//! `GameDay` tool schemas.

use super::default_list_limit;

tool!(
    GameDayRunTool,
    name = "tumult_gameday_run",
    description = "Run every experiment of a GameDay file under its shared load: it injects real faults. Ask a person first. Returns the GameDay score. An earlier journal is refused unless force. Its k6 script is a bundled one or in a load_scripts folder of the tool policy. An objective that names an SLO needs its file in slo_paths.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = true
);

/// Arguments for the `tumult_gameday_run` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayRunTool {
    /// The `.gameday.toon` file.
    pub gameday_path: String,
    /// Replace the journal of an earlier run.
    #[serde(default)]
    pub force: bool,
    /// The SLO files the objectives name.
    pub slo_paths: Option<Vec<String>>,
}

tool!(
    GameDayAnalyzeTool,
    name = "tumult_gameday_analyze",
    description = "Read the journal of a finished GameDay: its GameDay score, each experiment and the articles it covers. It runs nothing.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_gameday_analyze` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayAnalyzeTool {
    /// The `.gameday.toon` file.
    pub gameday_path: String,
}

tool!(
    GameDayCreateTool,
    name = "tumult_gameday_create",
    description = "Write a new GameDay file from experiment files, with an optional shared load and framework. It runs nothing.",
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
    /// Writes `<name>.gameday.toon`.
    pub name: String,
    /// The experiment files, in order.
    pub experiments: Vec<String>,
    /// `k6`, `oha` or `none` (default).
    pub load_tool: Option<String>,
    /// The k6 script, or the URL for `oha`.
    pub load_script: Option<String>,
    /// Virtual users.
    pub load_vus: Option<u32>,
    /// `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or
    /// `basel-iii`.
    pub framework: Option<String>,
}

tool!(
    GameDayListTool,
    name = "tumult_gameday_list",
    description = "List the GameDay files of the workspace, in pages. For scores, read tumult://gameday-board.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_gameday_list` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameDayListTool {
    /// A folder of the workspace.
    pub path: Option<String>,
    /// Default 100, at most 1000.
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    #[serde(default)]
    pub offset: u64,
}
