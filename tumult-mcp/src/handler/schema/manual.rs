//! Manual registry tool schemas: list and read the records and the plans,
//! and draft a record. No tool submits, signs off, verifies or attaches
//! evidence: an agent may draft, a person signs (segregation of duties).

use super::{default_list_limit, default_store_path};

tool!(
    ManualListTool,
    name = "tumult_manual_list",
    description = "List the manual records, such as a failover or a tabletop, newest first, in pages. Rule: an agent may draft, a person signs. Not while a daemon holds the lake.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_manual_list` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualListTool {
    /// `draft`, `submitted`, `verified` or `rejected`.
    pub status: Option<String>,
    /// Such as `failover` or `restore`.
    pub exercise_type: Option<String>,
    /// The target system.
    pub target: Option<String>,
    /// Executed from this date (`YYYY-MM-DD`) or RFC 3339 time.
    pub from: Option<String>,
    /// Executed before this time; a date counts its whole day.
    pub to: Option<String>,
    /// Default 100, at most 1000.
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ManualGetTool,
    name = "tumult_manual_get",
    description = "Read one manual record with its steps, actions, sign-offs and audit trail. Rule: an agent may draft, a person signs. Not while a daemon holds the lake.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_manual_get` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualGetTool {
    pub id: String,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

/// One person who took part in the exercise, and their role.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualParticipantArg {
    pub name: String,
    pub role: Option<String>,
}

/// One step of the timeline of the exercise.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualStepArg {
    pub title: String,
    pub actor: Option<String>,
    pub started_at_ns: Option<i64>,
    pub ended_at_ns: Option<i64>,
    /// `done`, `failed` or `skipped`.
    pub result: Option<String>,
    pub note: Option<String>,
}

/// One action that came out of the exercise, with the person who owns it.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualActionArg {
    pub title: String,
    pub owner: String,
    pub due_at_ns: Option<i64>,
    /// A ticket key or URL.
    pub ticket: Option<String>,
    /// `low`, `medium`, `high` or `critical`.
    pub severity: Option<String>,
    pub retest: Option<ManualRetestArg>,
}

/// The run or the record that retested an action.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualRetestArg {
    /// `run` or `record`.
    pub kind: String,
    pub id: String,
}

/// Who ran the test.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualTesterArg {
    pub name: String,
    /// `internal` or `external`.
    pub kind: String,
}

/// The TLPT facts of a record of type `tlpt`: the attestation of the TLPT
/// authority and its date, and the test summary report.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualTlptArg {
    pub attestation_ref: Option<String>,
    pub attested_at_ns: Option<i64>,
    pub summary_report_ref: Option<String>,
}

/// One link to what the exercise tested.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualLinkArg {
    /// `function`, `entity`, `registry`, `run` or `gameday`.
    pub kind: String,
    pub linked_id: String,
    pub label: Option<String>,
}

tool!(
    ManualCreateDraftTool,
    name = "tumult_manual_create_draft",
    description = "Write a draft of a manual record for an exercise a person ran. entered_by names that person, who may not sign it. Rule: an agent may draft, a person signs. Not while a daemon holds the lake.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = false
);

/// Arguments for the `tumult_manual_create_draft` tool: the record body of
/// `POST /api/manual/experiments`.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualCreateDraftTool {
    pub experiment_name: String,
    /// `gameday`, `tabletop`, `failover`, `pentest`, `tlpt`, `drill`,
    /// `restore`, `backup` or `other`.
    pub exercise_type: String,
    /// When the exercise ran, in unix nanoseconds.
    pub executed_at_ns: i64,
    pub hypothesis: String,
    pub method: String,
    /// `passed`, `failed`, `partial` or `inconclusive`.
    pub outcome_status: String,
    pub hypothesis_met: Option<bool>,
    pub findings: Option<String>,
    pub target_system: Option<String>,
    pub target_environment: Option<String>,
    pub blast_radius: Option<String>,
    /// The RTO that was measured.
    pub recovery_time_s: Option<f64>,
    pub duration_s: Option<f64>,
    /// The person who ran it. They may not sign it.
    pub entered_by: String,
    /// The statement the submitter stands by.
    pub attestation: String,
    pub renewal_due_ns: Option<i64>,
    /// Requirement ids, such as `dora.art24.6`.
    pub framework_refs: Option<Vec<String>>,
    pub rto_target_s: Option<f64>,
    pub rpo_target_s: Option<f64>,
    /// Seconds of committed writes that were lost.
    pub rpo_measured_s: Option<f64>,
    /// Whether the data was complete; absent: not checked.
    pub data_verified: Option<bool>,
    pub participants: Option<Vec<ManualParticipantArg>>,
    /// In the order they were taken.
    pub steps: Option<Vec<ManualStepArg>>,
    pub actions: Option<Vec<ManualActionArg>>,
    /// What was tested.
    pub links: Option<Vec<ManualLinkArg>>,
    /// The plan it fulfils.
    pub plan_id: Option<String>,
    /// `low`, `medium`, `high` or `critical`.
    pub findings_severity: Option<String>,
    pub tester: Option<ManualTesterArg>,
    /// Only for type `tlpt`.
    pub tlpt: Option<ManualTlptArg>,
    /// Plan scenarios of RTS 2024/1774, such as `power_outage`.
    pub scenarios: Option<Vec<String>>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ManualPlansListTool,
    name = "tumult_manual_plans_list",
    description = "List the planned manual exercises, the first due first, in pages. Rule: an agent may draft, a person signs. For all that is due, use tumult_due.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_manual_plans_list` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManualPlansListTool {
    /// `planned`, `fulfilled` or `cancelled`.
    pub status: Option<String>,
    /// The target system.
    pub target: Option<String>,
    /// Default 100, at most 1000.
    #[serde(default = "default_list_limit")]
    pub limit: u64,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}
