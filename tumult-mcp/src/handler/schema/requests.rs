//! The schemas of the tools that ask the daemon for a run: what it says
//! before the run, the request, and where the run stands.

use std::collections::BTreeMap;

tool!(
    DryRunTool,
    name = "tumult_dry_run",
    description = "What Tumult says to a run before it starts: the plan, the risk tier, who has to approve it, each refusal and the tools it uses. It starts nothing; the daemon keeps the definition in its registry. Use it before tumult_submit_run, which takes its execution_hash.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_dry_run` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DryRunTool {
    /// The experiment file. Name this, `registry_id` or `draft`.
    pub experiment_path: Option<String>,
    /// A definition the daemon has. Only with a daemon.
    pub registry_id: Option<String>,
    /// A draft of `tumult_draft_experiment`, by its id, in its environment and
    /// on its target. Only with a daemon.
    pub draft: Option<String>,
    /// The version of the draft; left out, the one asked for last.
    pub version: Option<i64>,
    /// Where the run would go, such as `staging`. A daemon needs it. A draft
    /// has its own, and is refused for another. Without a daemon it is refused.
    pub environment: Option<String>,
    /// What the run aims at. Only with a daemon.
    pub target: Option<String>,
    /// The values of the `${name}` placeholders.
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// The SLO files the objectives name. Only without a daemon.
    pub slo_paths: Option<Vec<String>>,
}

tool!(
    SubmitRunTool,
    name = "tumult_submit_run",
    description = "Ask the daemon for a run, as your user. Call tumult_dry_run first and show its answer to a person. A run that only measures may start at once with no approval; any other waits for another person, and this tool can not approve. Follow it with tumult_run_status.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = true,
    open_world_hint = true
);

/// Arguments for the `tumult_submit_run` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitRunTool {
    /// The experiment file. Name this, `registry_id` or `draft`.
    pub experiment_path: Option<String>,
    /// A definition the daemon has.
    pub registry_id: Option<String>,
    /// A draft, by its id. It runs only in its own environment.
    pub draft: Option<String>,
    /// The version of the draft that the dry run named; left out, the one
    /// asked for last.
    pub version: Option<i64>,
    /// Where the run goes, such as `staging`. A draft has its own, and is
    /// refused for another.
    pub environment: Option<String>,
    pub target: Option<String>,
    /// The values of the `${name}` placeholders.
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// The `execution_hash` of the dry run: another plan, environment or
    /// target is refused.
    pub execution_hash: String,
    /// A name you choose for this request. A second call with it starts
    /// nothing twice, also once the run ended: choose a new one to ask again.
    pub request_key: String,
}

tool!(
    RunStatusTool,
    name = "tumult_run_status",
    description = "Where a run you asked for stands: waiting for approval, queued, running or ended, who may approve it, and its page. An approved run can go back to waiting. For what a run found, use tumult_run_findings.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_run_status` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunStatusTool {
    /// The `run_id` of `tumult_submit_run`.
    pub run_id: String,
}
