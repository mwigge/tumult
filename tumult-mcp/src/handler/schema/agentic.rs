//! Agentic AI tool schemas.

tool!(
    AgenticListScenariosTool,
    name = "tumult_agentic_list_scenarios",
    description = "List the fault packs for testing an AI agent, each with its adapters, faults and contracts. Use it before tumult_agentic_run_experiment.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_agentic_list_scenarios` tool (takes none).
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgenticListScenariosTool {}

tool!(
    AgenticSmokeTool,
    name = "tumult_agentic_smoke",
    description = "A quick local check of one pack against a built-in fake model. Use it to see that agentic testing works. No prompt or payload is taken or returned.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_agentic_smoke` tool.
///
/// Metadata only — raw payloads are neither accepted nor returned.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgenticSmokeTool {
    /// An adapter of the pack (default: the first).
    pub adapter: Option<String>,
    /// The pack (default `malformed-json-recovery`).
    #[serde(default = "default_agentic_scenario")]
    pub scenario: String,
    /// A fault of the pack. A run injects all of them.
    pub fault: Option<String>,
    /// A contract of the pack. A run checks all of them.
    pub contract: Option<String>,
}

tool!(
    AgenticRunExperimentTool,
    name = "tumult_agentic_run_experiment",
    description = "Run one pack against a built-in fake of the adapter: every fault, every contract. Local, no model is called. No prompt or payload is taken or returned.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_agentic_run_experiment` tool.
///
/// Metadata only — raw payloads are neither accepted nor returned.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgenticRunExperimentTool {
    /// An adapter of the pack (default: the first).
    pub adapter: Option<String>,
    /// The pack (default `malformed-json-recovery`).
    #[serde(default = "default_agentic_scenario")]
    pub scenario: String,
    /// A fault of the pack. A run injects all of them.
    pub fault: Option<String>,
    /// A contract of the pack. A run checks all of them.
    pub contract: Option<String>,
}
fn default_agentic_scenario() -> String {
    "malformed-json-recovery".into()
}
