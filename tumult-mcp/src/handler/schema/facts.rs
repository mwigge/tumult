//! The schemas of the tools that answer from the facts of Tumult: the open
//! risks, what is due, what a run found, two runs side by side, and the
//! evidence for a DORA article.

tool!(
    RisksTool,
    name = "tumult_risks",
    description = "The open risks, ranked, each with its evidence and the kind of test that would retire it. Use it for what broke and what to test next. For dates that passed, use tumult_due.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_risks` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RisksTool {
    /// Only this environment.
    pub environment: Option<String>,
    /// How many risks, 1 to 100 (default 20).
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u64>,
}

tool!(
    DueTool,
    name = "tumult_due",
    description = "What is due or overdue: DR tests, SLOs with no recent test, stale evidence, planned exercises and re-tests after a change. Use it to plan. For failures, use tumult_risks.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_due` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DueTool {
    /// Only this environment.
    pub environment: Option<String>,
}

tool!(
    RunFindingsTool,
    name = "tumult_run_findings",
    description = "What a run found: outcome, recovery, objectives, what it cost each SLO, and the steps that failed. Without run_id, the 20 latest runs with their ids. For a journal file, use tumult_read_journal.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_run_findings` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunFindingsTool {
    /// The run. Leave it out to list runs; the others filter that list.
    pub run_id: Option<String>,
    /// `completed`, `deviated`, `failed`, `aborted`, `interrupted`,
    /// `halted` or `incomplete`.
    pub outcome: Option<String>,
    /// The target system.
    pub target: Option<String>,
    pub environment: Option<String>,
}

tool!(
    CompareRunsTool,
    name = "tumult_compare_runs",
    description = "Each value that changed between two runs: outcome, recovery, objectives, SLO cost, load and steps. Use it after a fix or a release. For a trend over many runs, use tumult_trend.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_compare_runs` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareRunsTool {
    /// The run id of the first run.
    pub before: String,
    /// The run id of the second run.
    pub after: String,
}

tool!(
    EvidenceTool,
    name = "tumult_evidence",
    description = "The evidence for one DORA article: the runs and records it rests on, a SHA-256 of what the lake holds of each run, and what is missing. Facts only. For other frameworks, use tumult_compliance.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_evidence` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceTool {
    /// The article, such as `25`.
    pub article: String,
    /// The legal entity, by its LEI.
    pub lei: Option<String>,
    /// Only this function, by its id.
    pub function: Option<String>,
    pub environment: Option<String>,
    /// Only the evidence of this year, such as `2026`.
    pub year: Option<String>,
}
