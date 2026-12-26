//! Autopilot tool schemas: one pass of the decision loop, the status/log
//! readback, the human approve/deny response, and the Parquet export.

use super::default_store_path;

tool!(
    AutopilotRunTool,
    name = "tumult_autopilot_run",
    description = "One pass of autopilot: judge candidates against the policy file and store each decision. With execute=true it INJECTS FAULTS: ask a person first. Without it, it only runs the guard probes against the target. To read past decisions, use tumult_autopilot_status.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = true
);

/// Arguments for the `tumult_autopilot_run` tool.
///
/// Every decision is persisted before any action runs; with `execute`
/// unset or false the pass only decides and records — nothing is injected.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutopilotRunTool {
    /// The autopilot policy file (TOML).
    pub policy_path: String,
    /// true injects faults (default false).
    pub execute: Option<bool>,
    /// How many candidates, 1 to 10 (default 3).
    pub limit: Option<u32>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    AutopilotStatusTool,
    name = "tumult_autopilot_status",
    description = "List the stored autopilot decisions with their last event, newest first. It starts nothing.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_autopilot_status` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutopilotStatusTool {
    /// `enact`, `downgrade`, `propose` or `veto`.
    pub verdict: Option<String>,
    /// Default 20.
    pub limit: Option<u32>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    AutopilotRespondTool,
    name = "tumult_autopilot_respond",
    description = "Record a person's answer to an autopilot decision. Only a person decides: never call it on your own. approve=true checks the whole policy again and then RUNS THE FAULT; it needs policy_path. A deny is final.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = true
);

/// Arguments for the `tumult_autopilot_respond` tool.
///
/// Approving re-evaluates the full gate against current state; the
/// playbook experiment runs only when it answers enact. A deny is final, an
/// approval the re-gate refused may be given again.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutopilotRespondTool {
    /// The id from `tumult_autopilot_status`.
    pub decision_id: String,
    /// true runs the fault, false denies it.
    pub approve: bool,
    /// The reason the person gave.
    pub reason: Option<String>,
    /// The policy file of the decision. An approval needs it.
    pub policy_path: Option<String>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    AutopilotExportTool,
    name = "tumult_autopilot_export",
    description = "Write the autopilot decisions and events as Parquet files into a folder, over an earlier export. To read them here, use tumult_autopilot_status.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_autopilot_export` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutopilotExportTool {
    /// The folder, made when it is not there.
    pub dir: String,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    AutopilotNotifyTool,
    name = "tumult_autopilot_notify",
    description = "Record that a service changed, such as a deploy. The next autopilot pass then treats its evidence as stale. It starts nothing.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = false
);

/// Arguments for the `tumult_autopilot_notify` tool.
///
/// Insert-only — recording the change event runs nothing itself.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutopilotNotifyTool {
    /// The service that changed.
    pub service: String,
    /// What reported it, such as `deploy-webhook`.
    pub source: String,
    /// What changed.
    pub detail: Option<String>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}
