//! The schemas of the tools that suggest an experiment and draft it, write a
//! draft text, and say what came of a draft.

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

tool!(
    DraftTextTool,
    name = "tumult_draft_text",
    description = "Write a draft for a person to finish, by fixed rules from the facts. kind dr_test: the plan of a DR test of target. kind gameday: a GameDay of 1 to 4 drafts of tumult_draft_experiment. kind evidence: the text for a DORA article, with run ids and digests. Nothing is kept, signed or attached.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// What `tumult_draft_text` writes.
#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextKind {
    DrTest,
    Gameday,
    Evidence,
}

/// Arguments for the `tumult_draft_text` tool. One that is not for the kind
/// is refused.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftTextTool {
    pub kind: TextKind,
    /// For `dr_test`: the system, as `tumult://dr-due` names it.
    pub target: Option<String>,
    /// For `dr_test` and `evidence`: only this environment.
    pub environment: Option<String>,
    /// For `gameday`: the ids of the drafts, in the order they are played.
    pub drafts: Option<Vec<String>>,
    /// For `evidence`: the DORA article, such as `25`.
    pub article: Option<String>,
    /// For `evidence`: only this function, by its id.
    pub function: Option<String>,
}

tool!(
    BacklogTool,
    name = "tumult_backlog",
    description = "Did we test this, and what came of it? Each draft with its candidate, its runs, the risks they left open and the re-test. Pick by draft, candidate, run, risk or target. For runs of other files, use tumult_run_findings.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_backlog` tool. Each picks some of the drafts.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BacklogTool {
    pub environment: Option<String>,
    /// The system a draft is for.
    pub target: Option<String>,
    /// The id of a draft.
    pub draft: Option<String>,
    /// The id of a candidate.
    pub candidate: Option<String>,
    /// A `run_id`, or the `experiment_id` of its evidence.
    pub run: Option<String>,
    /// The id of a risk.
    pub risk: Option<String>,
}
