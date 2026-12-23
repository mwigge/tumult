//! The schemas of the tools that suggest an experiment and draft it.

use std::collections::BTreeMap;

tool!(
    SuggestExperimentsTool,
    name = "tumult_suggest_experiments",
    description = "Faults worth a run on the systems of your registered experiments: why, what fits, where each value came from, and the risk tier. By fixed rules, no model. Use it for what to test; tumult_draft_experiment makes a draft of one. For open risks, use tumult_risks.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_suggest_experiments` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuggestExperimentsTool {
    /// Only this environment.
    pub environment: Option<String>,
    /// How many candidates, 1 to 50 (default 10).
    #[schemars(range(min = 1, max = 50))]
    pub limit: Option<u64>,
}

tool!(
    DraftExperimentTool,
    name = "tumult_draft_experiment",
    description = "Make a draft experiment of a candidate of tumult_suggest_experiments, for a person to read. The daemon keeps it with its reasons and runs nothing. Asked twice it is one draft; other values make a new version. Then use tumult_dry_run with the draft.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_draft_experiment` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftExperimentTool {
    /// The `id` of the candidate.
    pub candidate: String,
    /// Only names from `may_set` of the candidate, each with a value as text.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}
