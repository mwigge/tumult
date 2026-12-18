//! Agentic AI tool schemas.

tool!(
    AgenticListScenariosTool,
    name = "tumult_agentic_list_scenarios",
    description = "List deterministic agentic AI fault-injection scenario packs, each with the adapters, faults and contracts that tumult_agentic_run_experiment takes for it. Returns metadata only; no prompts or raw payloads.",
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
    description = "Run a deterministic local agentic AI smoke check with clear fault, contract, expected/actual, and diagnostic feedback. Metadata only; raw payloads are not accepted or returned.",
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
    /// Adapter to run against: one of the adapters
    /// `tumult_agentic_list_scenarios` gives for the pack (default: the
    /// first one).
    pub adapter: Option<String>,
    /// Scenario pack to exercise (default `malformed-json-recovery`).
    #[serde(default = "default_agentic_scenario")]
    pub scenario: String,
    /// A fault the pack lists. Every run injects all faults of the pack.
    pub fault: Option<String>,
    /// A contract the pack lists. Every run checks all contracts of the pack.
    pub contract: Option<String>,
}

tool!(
    AgenticRunExperimentTool,
    name = "tumult_agentic_run_experiment",
    description = "Run a deterministic bundled agentic AI experiment: a local run of the pack against a built-in fake of the adapter, which injects every fault of the pack and checks every contract. Takes the adapters, faults and contracts tumult_agentic_list_scenarios gives for the pack. Metadata only; raw payloads are not accepted or returned.",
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
    /// Adapter to run against: one of the adapters
    /// `tumult_agentic_list_scenarios` gives for the pack (default: the
    /// first one).
    pub adapter: Option<String>,
    /// Scenario pack to exercise (default `malformed-json-recovery`).
    #[serde(default = "default_agentic_scenario")]
    pub scenario: String,
    /// A fault the pack lists. Every run injects all faults of the pack.
    pub fault: Option<String>,
    /// A contract the pack lists. Every run checks all contracts of the pack.
    pub contract: Option<String>,
}
fn default_agentic_scenario() -> String {
    "malformed-json-recovery".into()
}
