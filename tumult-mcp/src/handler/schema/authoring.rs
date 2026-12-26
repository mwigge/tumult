//! Authoring tool schemas (fault catalog + scaffolding).

tool!(
    FaultCatalogTool,
    name = "tumult_fault_catalog",
    description = "Every fault and probe a run may use, by domain, with its arguments: actions:[{plugin, name, kind, args:[{name, kind, required, description}]}]. takes_no_arguments marks one that declares none; on_a_service says when an admin must allow it first. Large: tumult://fault-catalog is the short list.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_fault_catalog` tool (takes none).
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FaultCatalogTool {}

tool!(
    ScaffoldExperimentTool,
    name = "tumult_scaffold_experiment",
    description = "Build an experiment for one fault and check it. Give action as plugin::action, args, a target, and probe_url with probe_expect for the steady state. It returns the file text and saves nothing.",
    destructive_hint = false,
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_scaffold_experiment` tool.
///
/// Pure generation — the validated TOON is returned, nothing is persisted.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScaffoldExperimentTool {
    /// The plugin, when `action` does not name it.
    pub plugin: Option<String>,
    /// `plugin::action`, or the name of the action.
    pub action: String,
    /// Its arguments, by name.
    #[serde(default)]
    pub args: serde_json::Map<String, serde_json::Value>,
    /// The host, container or service.
    pub target: String,
    /// Refused: give `probe_url`.
    pub probe_command: Option<String>,
    /// The URL that shows the steady state.
    pub probe_url: Option<String>,
    /// A regex the answer must match.
    pub probe_expect: Option<String>,
    pub title: Option<String>,
}
