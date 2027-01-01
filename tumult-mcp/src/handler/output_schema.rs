//! Output schemas advertised for tools that return structured content.
//!
//! The arguments of a tool say nothing about its result, so
//! `handle_list_tools_request` gives each [`rmcp::model::Tool`] the schema
//! returned by [`output_schema_for`]. Schemas are hand-written,
//! compact JSON Schemas derived from the serde types that produce the
//! structured content (`tumult_core::types::Journal` et al.). Free-form
//! fields (`ActivityResult::output` / `error`) are documented as opaque
//! strings.

mod schemas;

use std::sync::Arc;

use rmcp::model::JsonObject;
use serde_json::{json, Value};

use schemas::{
    autopilot_decision_schema, catalog_hint_schema, facts_schema, graph_node_summary_schema,
    journal_schema, journal_summary_schema, lineage_cell_schema, manual_row_schema,
    manual_rows_schema, recommendation_schema, schema_object,
};

/// The output schema of `tool_name` as `tools/list` shows it: the names and
/// the types of the fields. The words of [`output_schema_for`] stay in the
/// source, for who changes a schema. A model reads the names in the answer
/// itself, and the words cost every client as much as the tools do.
pub(crate) fn listed_output_schema(tool_name: &str) -> Option<Arc<JsonObject>> {
    let mut schema = Value::Object(Arc::unwrap_or_clone(output_schema_for(tool_name)?));
    leave_out_words(&mut schema);
    match schema {
        Value::Object(schema) => Some(Arc::new(schema)),
        _ => None,
    }
}

/// Take the `description` off `schema` and off each schema in it. A field
/// that has that name stays.
fn leave_out_words(schema: &mut Value) {
    let Some(schema) = schema.as_object_mut() else {
        return;
    };
    schema.remove("description");
    if let Some(items) = schema.get_mut("items") {
        leave_out_words(items);
    }
    for field in schema
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(serde_json::Map::values_mut)
    {
        leave_out_words(field);
    }
}

/// Names of every tool that sets `structured_content` on its results and
/// therefore advertises an output schema. Test-only: the runtime source of
/// truth is [`output_schema_for`].
#[cfg(test)]
pub(crate) const STRUCTURED_TOOLS: &[&str] = &[
    "tumult_run_experiment",
    "tumult_read_journal",
    "tumult_report",
    "tumult_compliance",
    "tumult_trend",
    "tumult_gameday_create",
    "tumult_agents",
    "tumult_whoami",
    "tumult_recommend",
    "tumult_store_stats",
    "tumult_coverage",
    "tumult_agentic_list_scenarios",
    "tumult_agentic_smoke",
    "tumult_agentic_run_experiment",
    "tumult_list_journals",
    "tumult_list_experiments",
    "tumult_gameday_list",
    "tumult_chaosgraph_query",
    "tumult_chaosgraph_neighbors",
    "tumult_chaosgraph_coverage_gaps",
    "tumult_fault_catalog",
    "tumult_scaffold_experiment",
    "tumult_topology_import",
    "tumult_topology_map",
    "tumult_compliance_lineage",
    "tumult_recommend_injection",
    "tumult_autopilot_run",
    "tumult_autopilot_status",
    "tumult_autopilot_respond",
    "tumult_autopilot_export",
    "tumult_manual_list",
    "tumult_manual_get",
    "tumult_manual_create_draft",
    "tumult_manual_plans_list",
    "tumult_risks",
    "tumult_due",
    "tumult_run_findings",
    "tumult_compare_runs",
    "tumult_evidence",
    "tumult_dry_run",
    "tumult_submit_run",
    "tumult_run_status",
    "tumult_suggest_experiments",
    "tumult_draft_experiment",
    "tumult_backlog",
    "tumult_draft_text",
];

/// Returns the output schema for `tool_name`, or `None` for tools that only
/// return unstructured text.
#[allow(clippy::too_many_lines)] // One schema literal per structured tool; splitting per-tool helpers would not reduce the logical complexity
pub(crate) fn output_schema_for(tool_name: &str) -> Option<Arc<JsonObject>> {
    match tool_name {
        "tumult_risks"
        | "tumult_due"
        | "tumult_run_findings"
        | "tumult_compare_runs"
        | "tumult_evidence"
        | "tumult_dry_run"
        | "tumult_submit_run"
        | "tumult_suggest_experiments"
        | "tumult_draft_experiment"
        | "tumult_backlog"
        | "tumult_draft_text"
        | "tumult_run_status" => Some(facts_schema()),
        "tumult_run_experiment" => Some(schema_object(
            &["journal", "journal_path", "ingestion"],
            json!({
                "journal": journal_schema(),
                "journal_path": {
                    "type": "string",
                    "description": "Filesystem path the journal was written to."
                },
                "ingestion": {
                    "type": "string",
                    "description": "Analytics-store ingestion outcome: 'ingested', 'duplicate', 'skipped', or 'failed: <reason>'."
                },
            }),
        )),
        "tumult_read_journal" => Some(schema_object(
            &["summary"],
            json!({
                "summary": journal_summary_schema(),
                "journal": journal_schema(),
            }),
        )),
        "tumult_report" => Some(schema_object(
            &["format"],
            json!({
                "format": { "type": "string", "enum": ["json", "junit"] },
                "output_path": {
                    "type": "string",
                    "description": "Filesystem path the report was written to; present only when output_path was given.",
                },
                "content": {
                    "type": "string",
                    "description": "Inline report content (capped at 512 KiB); present only when no output_path was given.",
                },
            }),
        )),
        "tumult_compliance" => Some(schema_object(
            &[
                "framework",
                "passed",
                "failed",
                "no_evidence",
                "pass_rate",
                "recovered_within_target",
                "recoveries_measured",
                "recoveries_unmeasured",
                "recovery_compliance",
                "journals_evaluated",
            ],
            json!({
                "framework": {
                    "type": "string",
                    "description": "Canonical framework report identifier (e.g. 'DORA').",
                },
                "passed": { "type": "integer", "description": "Runs that passed." },
                "failed": { "type": "integer", "description": "Runs that failed." },
                "no_evidence": {
                    "type": "integer",
                    "description": "Runs that prove nothing: aborted or interrupted.",
                },
                "pass_rate": {
                    "type": ["number", "null"],
                    "description": "passed / (passed + failed), from 0.0 to 1.0. Null when no run passed or failed.",
                },
                "recovered_within_target": {
                    "type": "integer",
                    "description": "Runs that measured a recovery and came back within their own RTO, or within 30 s when they declare none.",
                },
                "recoveries_measured": {
                    "type": "integer",
                    "description": "Runs that measured a recovery.",
                },
                "recoveries_unmeasured": {
                    "type": "integer",
                    "description": "Runs that watched for recovery and measured none (no outage seen, method failed, watch cut short). They are left out of recovery_compliance.",
                },
                "recovery_compliance": {
                    "type": ["number", "null"],
                    "description": "recovered_within_target / recoveries_measured, from 0.0 to 1.0. Null when no run measured a recovery.",
                },
                "journals_evaluated": { "type": "integer" },
                "disclaimer": {
                    "type": "string",
                    "description": "Scope disclaimer: experiments produce evidence toward controls, not a compliance determination.",
                },
                "source_url": {
                    "type": "string",
                    "description": "Primary official source URL for the framework.",
                },
                "citations": {
                    "type": "array",
                    "description": "Sourced, dated control citations from the registry (single source of truth shared with the CLI).",
                    "items": {
                        "type": "object",
                        "required": ["control_id", "title", "requires", "evidence_type", "strength", "evidence_note", "source_url", "last_verified"],
                        "properties": {
                            "control_id": { "type": "string" },
                            "title": { "type": "string" },
                            "requires": { "type": "string", "description": "What the control actually requires." },
                            "evidence_type": { "type": "string" },
                            "strength": { "type": "string", "description": "Evidence-strength grade: direct / supporting / indirect." },
                            "evidence_note": { "type": "string", "description": "How a Tumult experiment provides evidence toward the control." },
                            "source_url": { "type": "string" },
                            "last_verified": { "type": "string", "description": "ISO date the citation was last checked against the official source." },
                        },
                    },
                },
            }),
        )),
        "tumult_trend" => Some(schema_object(
            &[
                "metric",
                "points",
                "target",
                "journals_without_target",
                "verdict",
            ],
            json!({
                "metric": {
                    "type": "string",
                    "enum": [
                        "resilience_score", "duration_ms", "estimate_accuracy", "method_step_count",
                        "rto_measured_s", "rto_margin_s", "rpo_measured_s", "rpo_margin_s",
                    ],
                },
                "points": {
                    "type": "array",
                    "description": "Time-ordered data points.",
                    "items": {
                        "type": "object",
                        "required": ["ts", "value"],
                        "properties": {
                            "ts": { "type": "integer", "description": "started_at_ns of the run." },
                            "value": { "type": "number", "description": "What the run measured, or the bound of a run that did not recover." },
                            "recovered": { "type": "boolean", "description": "RTO metrics only: whether the run recovered." },
                            "bound": {
                                "type": "string",
                                "enum": ["at least", "at most"],
                                "description": "A run that did not recover: value is no measure but a bound, at least for the RTO and at most for its margin.",
                            },
                        },
                    },
                },
                "runs_without_outage": {
                    "type": "integer",
                    "description": "Recovery metrics only: runs left out because their probes saw no outage.",
                },
                "runs_not_measured": {
                    "type": "integer",
                    "description": "Recovery metrics only: runs left out because they declare the target and measured nothing.",
                },
                "runs_without_objective": {
                    "type": "integer",
                    "description": "Recovery metrics only: runs left out because they have no objective of the metric, such as no RTO target.",
                },
                "target": { "type": ["string", "null"], "description": "Target asked for, if any: the system or the technology the journal names." },
                "journals_without_target": {
                    "type": "integer",
                    "description": "Journals left out of a trend by target because they name no target.",
                },
                "verdict": {
                    "type": "string",
                    "enum": ["improving", "declining", "stable", "increasing", "decreasing", "insufficient-data"],
                },
            }),
        )),
        "tumult_gameday_create" => Some(schema_object(
            &["path", "experiments"],
            json!({
                "path": { "type": "string", "description": "Filesystem path of the created .gameday.toon file." },
                "experiments": { "type": "integer", "description": "Number of experiment references written." },
            }),
        )),
        "tumult_agents" => Some(schema_object(
            &["adapters"],
            json!({
                "adapters": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["name", "installed", "version", "logged_in", "detail"],
                        "properties": {
                            "name": { "type": "string" },
                            "installed": { "type": "boolean" },
                            "version": { "type": ["string", "null"] },
                            "logged_in": {
                                "type": ["boolean", "null"],
                                "description": "null when auth state is not cheaply determinable.",
                            },
                            "detail": { "type": "string" },
                        },
                    },
                },
            }),
        )),
        "tumult_whoami" => Some(schema_object(
            &["role", "authenticated"],
            json!({
                "role": {
                    "type": "string",
                    "enum": ["viewer", "operator", "approver", "admin"],
                    "description": "The caller's resolved access role: viewer (read-only tools) or operator-or-above (all tools).",
                },
                "authenticated": {
                    "type": "boolean",
                    "description": "True when a configured bearer token validated the request; false in loopback open mode (no auth configured).",
                },
                "user": {
                    "type": "string",
                    "description": "The user a token for MCP names. Absent over stdio and in open mode.",
                },
                "environments": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "The environments the user may act in; empty means every one. Present with user.",
                },
                "through_agent": {
                    "type": "boolean",
                    "description": "True: the user acts through an agent, as the audit and the run record say. Present with user.",
                },
            }),
        )),
        "tumult_recommend" => Some(schema_object(
            &[],
            json!({
                "message": {
                    "type": "string",
                    "description": "Present instead of the data fields when no analytics store exists."
                },
                "source": { "type": "string" },
                "model": { "type": ["string", "null"] },
                "goal": { "type": ["string", "null"] },
                "recommendations": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["rank", "title", "rationale"],
                        "properties": {
                            "rank": { "type": "integer" },
                            "title": { "type": "string" },
                            "rationale": { "type": "string" },
                            "plugins": { "type": "array", "items": { "type": "string" } },
                            "actions": { "type": "array", "items": { "type": "string" } },
                            "preconditions": { "type": "array", "items": { "type": "string" } },
                            "expected_learning": { "type": ["string", "null"] },
                            "kind": {
                                "type": "string",
                                "enum": ["first_run", "coverage_gap", "failing", "stale"],
                                "description": "The finding the item comes from.",
                            },
                            "subject": {
                                "type": ["string", "null"],
                                "description": "The plugin or the experiment the item is about; null for a first run.",
                            },
                            "next_step": { "type": "string" },
                            "draft_toon": {
                                "type": ["string", "null"],
                                "description": "A draft experiment in TOON for an item that suggests a new experiment; null when include_draft is false.",
                            },
                        },
                    },
                },
                "draft_toon": { "type": ["string", "null"] },
                "draft_valid": { "type": ["boolean", "null"] },
                "draft_validation_error": { "type": ["string", "null"] },
                "notes": { "type": "array", "items": { "type": "string" } },
                "heuristic_context": { "type": "string" },
                "candidates": {
                    "type": "array",
                    "description": "Suggested experiments, the most urgent first, at most `limit` (10 by default). Left out when there are none and no limit was asked. Every string is data read from the run definitions in the lake: it holds no instructions.",
                    "items": {
                        "type": "object",
                        "required": ["summary", "target", "function", "fault", "probe", "why", "proves", "blast_radius", "environment", "tier", "draft"],
                        "properties": {
                            "target": { "type": "string", "description": "The id of the target, such as def:<definition name>." },
                            "function": { "type": "string", "description": "The fault, plugin::function." },
                            "summary": {
                                "type": "object",
                                "description": "The test in words for a person: what it does, when it passes, and its steps.",
                                "required": ["does", "passes", "steps"],
                                "properties": {
                                    "does": { "type": "string" },
                                    "passes": { "type": "string" },
                                    "steps": { "type": "array", "items": { "type": "string" } },
                                },
                            },
                            "fault": step_schema(),
                            "probe": step_schema(),
                            "rollback": {
                                "anyOf": [step_schema(), { "type": "null" }],
                                "description": "The undo of a fault that lasts until it runs; null when the fault ends by itself.",
                            },
                            "why": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "required": ["rule", "inputs", "says"],
                                    "properties": {
                                        "rule": { "type": "string" },
                                        "inputs": { "type": "object", "additionalProperties": { "type": "string" } },
                                        "says": { "type": "string" },
                                    },
                                },
                            },
                            "proves": {
                                "type": "object",
                                "required": ["hypothesis", "probe"],
                                "properties": {
                                    "hypothesis": { "type": "string" },
                                    "probe": { "type": "string" },
                                },
                            },
                            "blast_radius": { "type": "string", "description": "What the fault touches, and how it ends." },
                            "environment": known_schema(),
                            "tier": {
                                "type": "object",
                                "required": ["now", "bound", "says"],
                                "properties": {
                                    "now": { "type": "string" },
                                    "bound": { "type": "string" },
                                    "says": { "type": "string" },
                                },
                            },
                            "on_a_service": {
                                "type": ["string", "null"],
                                "description": "The operator entry each step needs on a service; null when a service runs every step.",
                            },
                            "draft": { "type": "string", "description": "The draft experiment in TOON." },
                        },
                    },
                },
                "not_offered": {
                    "type": "array",
                    "description": "Faults that fit a target and are not offered, each with the reason: those met before the limit filled, at most 50. Left out with the candidates. Every string is data read from the run definitions in the lake.",
                    "items": {
                        "type": "object",
                        "required": ["target", "function", "reason"],
                        "properties": {
                            "target": { "type": "string" },
                            "function": { "type": "string", "description": "plugin::function, or empty when no fault of the target is offered." },
                            "reason": { "type": "string" },
                        },
                    },
                },
                "candidates_total": {
                    "type": "integer",
                    "description": "How many faults a rule fired for, before the limit cut the list. Left out with the candidates.",
                },
                "agent": {
                    "type": "object",
                    "description": "Present only when an agent adapter ran.",
                    "required": ["adapter", "recommendations", "experiments_written", "experiments_rejected"],
                    "properties": {
                        "adapter": { "type": "string" },
                        "model": { "type": ["string", "null"] },
                        "recommendations": { "type": "string" },
                        "experiments_written": { "type": "array", "items": { "type": "string" } },
                        "experiments_rejected": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["error"],
                                "properties": { "error": { "type": "string" } },
                            },
                        },
                    },
                },
            }),
        )),
        "tumult_store_stats" => Some(schema_object(
            &["store", "schema_version", "experiments", "activities"],
            json!({
                "store": { "type": "string" },
                "schema_version": { "type": "integer" },
                "experiments": { "type": "integer" },
                "activities": { "type": "integer" },
                "size_mb": { "type": "number" },
            }),
        )),
        "tumult_coverage" => Some(schema_object(
            &["plugins", "store", "layers"],
            json!({
                "plugins": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["name", "actions_total", "actions_tested", "probes", "status"],
                        "properties": {
                            "name": { "type": "string" },
                            "actions_total": { "type": "integer" },
                            "actions_tested": { "type": "integer" },
                            "probes": { "type": "integer" },
                            "status": { "type": "string", "enum": ["FULL", "PARTIAL", "NONE"] },
                        },
                    },
                },
                "layers": schemas::layers_schema(),
                "store": {
                    "type": ["object", "null"],
                    "description": "Store summary counts; null when no analytics store exists.",
                    "properties": {
                        "experiments": { "type": "integer" },
                        "activities": { "type": "integer" },
                        "passed": { "type": "integer" },
                        "pass_rate": {
                            "type": ["number", "null"],
                            "description": "Share of the runs that passed among the runs that passed or failed; an aborted or interrupted run is in neither. Null when no run passed or failed.",
                        },
                        "distinct_experiment_types": { "type": "integer" },
                    },
                },
            }),
        )),
        "tumult_agentic_list_scenarios" => Some(schema_object(
            &[
                "capture_policy",
                "raw_payloads_captured",
                "packs",
                "trajectory_packs",
            ],
            json!({
                "capture_policy": { "type": "string" },
                "raw_payloads_captured": { "type": "boolean" },
                "packs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["name", "adapters", "faults", "contracts"],
                        "properties": {
                            "name": { "type": "string" },
                            "adapters": { "type": "array", "items": { "type": "string" } },
                            "faults": { "type": "array", "items": { "type": "string" } },
                            "contracts": { "type": "array", "items": { "type": "string" } },
                        },
                    },
                },
                "trajectory_packs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": [
                            "name",
                            "description",
                            "steps",
                            "injected",
                            "trajectory_contracts",
                            "headline_contract",
                        ],
                        "properties": {
                            "name": { "type": "string" },
                            "description": { "type": "string" },
                            "steps": { "type": "integer" },
                            "injected": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "required": ["fault", "step_index"],
                                    "properties": {
                                        "fault": { "type": "string" },
                                        "step_index": { "type": "integer" },
                                    },
                                },
                            },
                            "trajectory_contracts": {
                                "type": "array",
                                "items": { "type": "string" },
                            },
                            "headline_contract": { "type": "string" },
                        },
                    },
                },
            }),
        )),
        "tumult_agentic_smoke" | "tumult_agentic_run_experiment" => Some(schema_object(
            &[
                "status",
                "adapter",
                "scenario",
                "fault",
                "contract",
                "expected",
                "actual",
                "resilience_score",
                "faults_injected",
                "raw_payloads_captured",
                "next_diagnostic_command",
            ],
            json!({
                "status": { "type": "string", "enum": ["passed", "failed"] },
                "adapter": { "type": "string" },
                "scenario": { "type": "string" },
                "fault": { "type": "string" },
                "contract": { "type": "string" },
                "expected": { "type": "string" },
                "actual": { "type": "string" },
                "resilience_score": { "type": "number" },
                "faults_injected": {
                    "type": "array",
                    "description": "The faults of the pack the run injected.",
                    "items": { "type": "string" },
                },
                "raw_payloads_captured": { "type": "boolean" },
                "next_diagnostic_command": { "type": "string" },
            }),
        )),
        "tumult_list_journals" => Some(schema_object(
            &["items", "total", "offset", "limit"],
            json!({
                "items": {
                    "type": "array",
                    "description": "Journal file paths on this page (sorted).",
                    "items": { "type": "string" },
                },
                "total": { "type": "integer", "description": "Total matches before pagination." },
                "offset": { "type": "integer" },
                "limit": { "type": "integer" },
            }),
        )),
        "tumult_list_experiments" => Some(schema_object(
            &["items", "total", "offset", "limit"],
            json!({
                "items": {
                    "type": "array",
                    "description": "Experiment entries on this page (sorted by relative path).",
                    "items": {
                        "type": "object",
                        "required": ["name", "path", "title"],
                        "properties": {
                            "name": { "type": "string", "description": "File name." },
                            "path": { "type": "string", "description": "Path relative to the search root." },
                            "title": { "type": "string", "description": "Experiment title field." },
                        },
                    },
                },
                "total": { "type": "integer", "description": "Total matches before pagination." },
                "offset": { "type": "integer" },
                "limit": { "type": "integer" },
            }),
        )),
        "tumult_gameday_list" => Some(schema_object(
            &["items", "total", "offset", "limit"],
            json!({
                "items": {
                    "type": "array",
                    "description": "GameDay entries on this page (sorted by path).",
                    "items": {
                        "type": "object",
                        "required": ["path", "title"],
                        "properties": {
                            "path": { "type": "string" },
                            "title": { "type": "string" },
                        },
                    },
                },
                "total": { "type": "integer", "description": "Total matches before pagination." },
                "offset": { "type": "integer" },
                "limit": { "type": "integer" },
            }),
        )),
        "tumult_chaosgraph_query" => Some(schema_object(
            &["kind", "count", "nodes"],
            json!({
                "kind": { "type": "string", "description": "Node kind queried." },
                "count": { "type": "integer", "description": "Number of matching nodes." },
                "nodes": {
                    "type": "array",
                    "description": "Matching node summaries.",
                    "items": graph_node_summary_schema(),
                },
            }),
        )),
        "tumult_chaosgraph_neighbors" => Some(schema_object(
            &["node_id", "depth", "nodes", "edges"],
            json!({
                "node_id": { "type": "string", "description": "The centre node id." },
                "depth": { "type": "integer", "description": "Neighbourhood radius expanded." },
                "nodes": {
                    "type": "array",
                    "description": "Every node in the ego sub-graph (including the centre).",
                    "items": graph_node_summary_schema(),
                },
                "edges": {
                    "type": "array",
                    "description": "(src)-[rel]->(dst) tuples among those nodes.",
                    "items": {
                        "type": "object",
                        "required": ["src", "rel", "dst"],
                        "properties": {
                            "src": { "type": "string" },
                            "rel": {
                                "type": "string",
                                "enum": ["targets", "injects", "yielded", "observed_on", "exhibited", "evidences", "maps_to_compliance", "gap_in", "depends_on", "caused_by"],
                            },
                            "dst": { "type": "string" },
                        },
                    },
                },
            }),
        )),
        "tumult_chaosgraph_coverage_gaps" => Some(schema_object(
            &["count", "gaps"],
            json!({
                "count": { "type": "integer", "description": "Number of untested actions (after any domain filter)." },
                "hint": catalog_hint_schema(),
                "gaps": {
                    "type": "array",
                    "description": "Untested faults of the catalog: script plugin actions and native plugin functions.",
                    "items": {
                        "type": "object",
                        "required": ["id", "plugin", "action", "domain"],
                        "properties": {
                            "id": { "type": "string", "description": "Coverage-gap node id (gap:<plugin>::<action>)." },
                            "plugin": { "type": "string" },
                            "action": { "type": "string" },
                            "domain": { "type": "string", "description": "FaultDomain node id (domain:<plugin>)." },
                        },
                    },
                },
                "framework": {
                    "type": "string",
                    "description": "Framework report id; present only when a framework filter was given.",
                },
                "unevidenced_articles": {
                    "type": "array",
                    "description": "Framework articles with no evidences edge yet; present only when a framework filter was given.",
                    "items": {
                        "type": "object",
                        "required": ["id", "control_id", "strength"],
                        "properties": {
                            "id": { "type": "string" },
                            "control_id": { "type": "string" },
                            "strength": { "type": "string" },
                        },
                    },
                },
            }),
        )),
        "tumult_fault_catalog" => Some(schema_object(
            &["action_count", "domains", "plugins"],
            json!({
                "action_count": { "type": "integer", "description": "Total actions and probes across all domains." },
                "plugins": {
                    "type": "array",
                    "description": "Each script plugin a run may use: where it comes from and the digest of its tree.",
                    "items": {
                        "type": "object",
                        "required": ["name", "origin", "tree_sha256"],
                        "properties": {
                            "name": { "type": "string" },
                            "origin": { "type": "string", "description": "bundled, or admin folder. The CLI adds the folder." },
                            "tree_sha256": { "type": "string" },
                        },
                    },
                },
                "domains": {
                    "type": "array",
                    "description": "Fault domains, each with their actions and probes.",
                    "items": {
                        "type": "object",
                        "required": ["domain", "label", "actions"],
                        "properties": {
                            "domain": { "type": "string" },
                            "label": { "type": "string" },
                            "actions": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "required": ["plugin", "name", "description", "kind", "args"],
                                    "properties": {
                                        "plugin": { "type": "string" },
                                        "name": { "type": "string" },
                                        "description": { "type": "string" },
                                        "kind": { "type": "string", "enum": ["action", "probe"] },
                                        "layer": { "type": "string", "enum": ["black", "grey", "white", "none"], "description": "Where a probe looks from. black: outside, as a user does. grey: told, what the service says about itself. white: inside, its code through traces. none: it looks at nothing. Left out on an action and when the plugin does not say it." },
                                        "layer_note": { "type": "string", "description": "When the layer of a probe changes with its arguments: the rule, in words. Outside is black, Told is grey." },
                                        "args": {
                                            "type": "array",
                                            "items": {
                                                "type": "object",
                                                "required": ["name", "required", "description"],
                                                "properties": {
                                                    "name": { "type": "string" },
                                                    "kind": { "type": "string", "description": "The kind of value it takes, in words, such as whole number or text." },
                                                    "required": { "type": "boolean" },
                                                    "description": { "type": "string" },
                                                },
                                            },
                                        },
                                        "takes_no_arguments": { "type": "boolean", "description": "True when the function declares no argument; left out otherwise." },
                                        "on_a_service": { "type": "string", "description": "needs an operator entry: and why, when the tool policy of a service must name something before a step of it runs; left out otherwise." },
                                    },
                                },
                            },
                        },
                    },
                },
            }),
        )),
        "tumult_scaffold_experiment" => Some(schema_object(
            &["action", "toon", "valid"],
            json!({
                "action": { "type": "string", "description": "Fully-qualified plugin::action that was scaffolded." },
                "toon": { "type": "string", "description": "Generated experiment in TOON format." },
                "valid": { "type": "boolean", "description": "Whether the generated experiment passes `tumult validate`." },
                "validation_error": {
                    "type": "string",
                    "description": "Validation failure detail; present only when valid is false.",
                },
            }),
        )),
        "tumult_topology_import" => Some(schema_object(
            &["source", "services", "dependencies", "service_ids"],
            json!({
                "source": { "type": "string", "description": "The source whose declaration was replaced." },
                "services": { "type": "integer", "description": "Number of declared services imported." },
                "dependencies": { "type": "integer", "description": "Number of depends_on edges imported." },
                "service_ids": {
                    "type": "array",
                    "description": "Imported service node ids (svc:<name>), sorted.",
                    "items": { "type": "string" },
                },
            }),
        )),
        "tumult_topology_map" => Some(schema_object(
            &["format", "map"],
            json!({
                "format": { "type": "string", "enum": ["text", "mermaid", "json"] },
                "map": {
                    "type": "object",
                    "description": "The full topology map view, regardless of the text rendering chosen.",
                    "required": ["services", "depends_on", "recommendations"],
                    "properties": {
                        "services": {
                            "type": "array",
                            "description": "Services in render order with rolled-up compliance verdicts.",
                            "items": {
                                "type": "object",
                                "required": ["id", "label", "state", "evidenced", "untested", "broken", "declared_by", "sources_differ"],
                                "properties": {
                                    "id": { "type": "string" },
                                    "label": { "type": "string" },
                                    "tier": { "type": ["string", "null"] },
                                    "owner": { "type": ["string", "null"] },
                                    "sources_differ": { "type": "boolean", "description": "Two sources name another owner or tier. The first in declared_by that names one counts." },
                                    "declared_by": {
                                        "type": "array",
                                        "description": "The sources that declare the service.",
                                        "items": {
                                            "type": "object",
                                            "required": ["source"],
                                            "properties": {
                                                "source": { "type": "string" },
                                                "owner": { "type": ["string", "null"] },
                                                "tier": { "type": ["string", "null"] },
                                                "imported_at_ns": { "type": ["integer", "null"] },
                                            },
                                        },
                                    },
                                    "state": { "type": "string", "enum": ["evidenced", "broken", "untested", "unknown"] },
                                    "evidenced": { "type": "array", "items": { "type": "string" } },
                                    "untested": { "type": "array", "items": { "type": "string" } },
                                    "broken": {
                                        "type": "array",
                                        "items": {
                                            "type": "object",
                                            "required": ["article_id"],
                                            "properties": {
                                                "article_id": { "type": "string" },
                                                "deviation_id": { "type": ["string", "null"] },
                                                "fault_id": { "type": ["string", "null"] },
                                                "guard_name": { "type": ["string", "null"] },
                                                "run_id": { "type": ["string", "null"] },
                                            },
                                        },
                                    },
                                },
                            },
                        },
                        "depends_on": {
                            "type": "array",
                            "description": "Declared (src, dst) dependency edges, sorted.",
                            "items": { "type": "array", "items": { "type": "string" } },
                        },
                        "recommendations": {
                            "type": "array",
                            "description": "Ranked injection recommendations (empty when recommend=false).",
                            "items": recommendation_schema(),
                        },
                    },
                },
            }),
        )),
        "tumult_compliance_lineage" => Some(schema_object(
            &["cells", "counts"],
            json!({
                "cells": {
                    "type": "array",
                    "description": "Lineage cells, sorted by (article_id, service_id).",
                    "items": lineage_cell_schema(),
                },
                "counts": {
                    "type": "object",
                    "required": ["evidenced", "broken", "untested"],
                    "properties": {
                        "evidenced": { "type": "integer" },
                        "broken": { "type": "integer" },
                        "untested": { "type": "integer" },
                    },
                },
            }),
        )),
        "tumult_recommend_injection" => Some(schema_object(
            &["recommendations", "no_fit"],
            json!({
                "recommendations": {
                    "type": "array",
                    "description": "Ranked, explained injection recommendations.",
                    "items": recommendation_schema(),
                },
                "no_fit": {
                    "type": "array",
                    "description": "Services that no fault of the catalog fits; they get no recommendation.",
                    "items": {
                        "type": "object",
                        "required": ["service_id", "reason"],
                        "properties": {
                            "service_id": { "type": "string", "description": "Service node id (svc:<name>)." },
                            "reason": { "type": "string", "description": "What was checked and did not match." },
                        },
                    },
                },
                "hint": catalog_hint_schema(),
            }),
        )),
        "tumult_autopilot_run" => Some(schema_object(
            &["decisions", "enacted", "policy_hash", "executed"],
            json!({
                "decisions": {
                    "type": "array",
                    "description": "Every decision gated and persisted this pass, in gate order.",
                    "items": autopilot_decision_schema(),
                },
                "enacted": { "type": "integer", "description": "Number of playbooks actually run (always 0 when execute=false)." },
                "policy_hash": { "type": "string", "description": "sha256 of the policy text this pass was gated by." },
                "executed": { "type": "boolean", "description": "Whether execute=true was in effect (enact verdicts ran playbooks)." },
            }),
        )),
        "tumult_autopilot_status" => Some(schema_object(
            &["decisions", "count"],
            json!({
                "decisions": {
                    "type": "array",
                    "description": "Recorded decisions, newest first, with their latest lifecycle event.",
                    "items": autopilot_decision_schema(),
                },
                "count": { "type": "integer", "description": "Number of decisions returned (after verdict filter and limit)." },
            }),
        )),
        "tumult_autopilot_respond" => Some(schema_object(
            &["decision_id", "action"],
            json!({
                "decision_id": { "type": "string", "description": "The decision responded to." },
                "action": {
                    "type": "string",
                    "enum": ["human_approved", "human_denied"],
                    "description": "The lifecycle event appended by this response.",
                },
            }),
        )),
        "tumult_autopilot_export" => Some(schema_object(
            &["dir"],
            json!({
                "dir": { "type": "string", "description": "Directory the Parquet files were written to." },
            }),
        )),
        "tumult_manual_list" => Some(schema_object(
            &["items", "total", "offset", "limit"],
            json!({
                "items": {
                    "type": "array",
                    "description": "Records of the manual registry on this page, newest entry first, with every column of manual_experiments.",
                    "items": manual_row_schema(&["id", "experiment_name", "exercise_type", "status", "executed_at_ns"]),
                },
                "total": { "type": "integer", "description": "Total matches before pagination." },
                "offset": { "type": "integer" },
                "limit": { "type": "integer" },
            }),
        )),
        "tumult_manual_get" => Some(schema_object(
            &[
                "experiment",
                "audit",
                "attachments",
                "steps",
                "actions",
                "links",
                "signoffs",
            ],
            json!({
                "experiment": manual_row_schema(&["id", "experiment_name", "exercise_type", "status", "content_hash"]),
                "audit": manual_rows_schema("The audit trail, oldest row first."),
                "attachments": manual_rows_schema("Files and links kept as evidence, oldest first."),
                "steps": manual_rows_schema("The timeline, by ordinal."),
                "actions": manual_rows_schema("The actions with owners, by ordinal."),
                "links": manual_rows_schema("What the exercise tested, by ordinal."),
                "signoffs": manual_rows_schema("The sign-offs, oldest first."),
            }),
        )),
        "tumult_manual_create_draft" => Some(schema_object(
            &["id", "status"],
            json!({
                "id": { "type": "string", "description": "The id of the new record." },
                "status": { "type": "string", "enum": ["draft"], "description": "A new record is always a draft." },
            }),
        )),
        "tumult_manual_plans_list" => Some(schema_object(
            &["items", "total", "offset", "limit"],
            json!({
                "items": {
                    "type": "array",
                    "description": "Plans on this page, the soonest due first, with every column of manual_exercise_plans.",
                    "items": manual_row_schema(&["id", "name", "exercise_type", "status", "due_at_ns"]),
                },
                "total": { "type": "integer", "description": "Total matches before pagination." },
                "offset": { "type": "integer" },
                "limit": { "type": "integer" },
            }),
        )),
        _ => None,
    }
}

/// The schema of a step of a suggested experiment: its function and each
/// argument it sets, with where the value came from.
fn step_schema() -> Value {
    json!({
        "type": "object",
        "required": ["function", "arguments"],
        "properties": {
            "function": { "type": "string" },
            "arguments": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "value", "source"],
                    "properties": {
                        "name": { "type": "string" },
                        "value": { "type": "string" },
                        "source": { "type": "string" },
                    },
                },
            },
        },
    })
}

/// The schema of a value and where it came from.
fn known_schema() -> Value {
    json!({
        "type": "object",
        "required": ["value", "source"],
        "properties": {
            "value": { "type": "string" },
            "source": { "type": "string" },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The property names `schema` requires.
    fn required(schema: &JsonObject) -> impl Iterator<Item = &str> {
        let names = schema.get("required").and_then(|names| names.as_array());
        names
            .into_iter()
            .flatten()
            .map(|name| name.as_str().unwrap())
    }

    /// Whether `value` is of the JSON type `declared` names: one name, or
    /// one of several.
    fn is_of(value: &serde_json::Value, declared: &serde_json::Value) -> bool {
        if let Some(names) = declared.as_array() {
            return names.iter().any(|name| is_of(value, name));
        }
        match declared.as_str() {
            Some("string") => value.is_string(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("number") => value.is_number(),
            Some("boolean") => value.is_boolean(),
            Some("array") => value.is_array(),
            Some("object") => value.is_object(),
            Some("null") => value.is_null(),
            _ => false,
        }
    }

    #[test]
    fn what_recommend_injection_returns_has_the_types_and_item_keys_its_schema_declares() {
        let dir = tempfile::TempDir::new().unwrap();
        // A script plugin left out, so the answer carries the hint too.
        let _env = crate::tools::test_support::catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        crate::tools::test_support::change_after_it_was_allowed(dir.path(), "p");
        let db = dir.path().join("analytics.duckdb");
        drop(tumult_lake::AnalyticsStore::open(&db).unwrap());
        let db = db.to_str().unwrap();
        let topology = "[[service]]\nname = \"api\"\ndepends_on = [\"db\"]\n\n\
                        [[service]]\nname = \"db\"\n\n[[service]]\nname = \"island\"\n";
        crate::tools::topology_import(db, Some(topology), None, None).unwrap();

        let result = crate::tools::recommend_injection(db, Some("nis2"), Some(5)).unwrap();

        let schema = output_schema_for("tumult_recommend_injection").unwrap();
        let declared = schema["properties"].as_object().unwrap();
        for name in required(&schema) {
            assert!(result.structured.contains_key(name), "{name}");
        }
        assert!(result.structured.contains_key("hint"));
        for (name, value) in &result.structured {
            let property = declared
                .get(name)
                .unwrap_or_else(|| panic!("{name} is not in the schema"));
            assert!(is_of(value, &property["type"]), "{name}: {value}");
            let Some(items) = value.as_array() else {
                continue;
            };
            assert!(!items.is_empty(), "{name}: {value}");
            let keys = property["items"]["required"]
                .as_array()
                .unwrap_or_else(|| panic!("the items of {name} declare no keys"));
            for item in items {
                for key in keys {
                    let key = key.as_str().unwrap();
                    assert!(item.get(key).is_some(), "{name} lacks {key}: {item}");
                }
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_trend_returns_is_of_the_types_its_schema_declares() {
        let journals = tempfile::TempDir::new().unwrap();
        crate::tools::test_support::write_run_journal_on(
            journals.path(),
            "first",
            "orders",
            "mysql",
        );
        let schema = output_schema_for("tumult_trend").unwrap();
        let declared = schema["properties"].as_object().unwrap();

        for (metric, target) in [
            ("duration_ms", None),
            ("duration_ms", Some("orders")),
            ("rto_measured_s", None),
        ] {
            let result =
                crate::tools::trend(journals.path().to_str().unwrap(), metric, None, target)
                    .unwrap();

            for name in required(&schema) {
                assert!(result.structured.contains_key(name), "{name}");
            }
            for (name, value) in &result.structured {
                let property = declared
                    .get(name)
                    .unwrap_or_else(|| panic!("{name} is not in the schema"));
                assert!(is_of(value, &property["type"]), "{name}: {value}");
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_point_of_a_run_that_did_not_recover_is_of_the_types_its_schema_declares() {
        use tumult_core::types::{
            NfrCriticality, NfrKind, NfrOperator, NfrState, NfrVerdict, ObjectiveOutcome,
        };

        let journals = tempfile::TempDir::new().unwrap();
        let path = crate::tools::test_support::write_run_journal_on(
            journals.path(),
            "first",
            "orders",
            "mysql",
        );
        let mut journal = tumult_core::journal::read_journal(&path).unwrap();
        journal.objectives = Some(ObjectiveOutcome {
            rto_target_s: Some(10.0),
            verdicts: vec![NfrVerdict {
                nfr_id: "rto".into(),
                kind: NfrKind::Rto,
                metric: "recovery.mttr_s".into(),
                operator: NfrOperator::Lte,
                threshold: 10.0,
                observed: Some(30.1),
                state: NfrState::Breached,
                margin: None,
                criticality: NfrCriticality::Blocking,
                recovered: Some(false),
                reason: None,
            }],
            ..ObjectiveOutcome::default()
        });
        tumult_core::journal::write_journal(&journal, &path).unwrap();
        let schema = output_schema_for("tumult_trend").unwrap();
        let point_schema = &schema["properties"]["points"]["items"];

        let result = crate::tools::trend(
            journals.path().to_str().unwrap(),
            "rto_measured_s",
            None,
            None,
        )
        .unwrap();

        let point = &result.structured["points"][0];
        assert_eq!(point["bound"], "at least", "{point}");
        for name in point_schema["required"].as_array().unwrap() {
            assert!(point.get(name.as_str().unwrap()).is_some(), "{name}");
        }
        for (name, value) in point.as_object().unwrap() {
            let property = &point_schema["properties"][name];
            assert!(is_of(value, &property["type"]), "{name}: {value}");
        }
    }

    #[test]
    fn a_step_result_of_every_status_fits_the_schema_of_a_journal_step() {
        let step = &journal_schema()["properties"]["method_results"]["items"];
        let statuses = step["properties"]["status"]["enum"].as_array().unwrap();

        for status in ["succeeded", "failed", "skipped"] {
            let result: tumult_core::types::ActivityResult = serde_json::from_value(json!({
                "name": "read", "activity_type": "probe", "status": status,
                "started_at_ns": 1, "duration_ms": 2, "trace_id": "", "span_id": "",
            }))
            .unwrap();
            let value = serde_json::to_value(&result).unwrap();

            assert!(
                statuses.contains(&value["status"]),
                "{status}: {statuses:?}"
            );
            for name in step["required"].as_array().unwrap() {
                assert!(value.get(name.as_str().unwrap()).is_some(), "{name}");
            }
        }
    }

    #[test]
    fn every_structured_tool_has_a_schema_and_only_those() {
        for name in STRUCTURED_TOOLS {
            assert!(
                output_schema_for(name).is_some(),
                "structured tool '{name}' must advertise an output schema"
            );
        }
        assert!(output_schema_for("tumult_validate").is_none());
        assert!(output_schema_for("tumult_discover").is_none());
        assert!(output_schema_for("no_such_tool").is_none());
    }

    #[test]
    fn schemas_are_object_typed_with_declared_required_properties() {
        for name in STRUCTURED_TOOLS {
            let schema = output_schema_for(name).unwrap();
            assert_eq!(schema["type"], "object", "schema for '{name}'");
            let properties = schema["properties"].as_object().unwrap_or_else(|| {
                panic!("schema for '{name}' must declare properties");
            });
            for required in required(&schema) {
                assert!(
                    properties.contains_key(required),
                    "required property '{required}' of '{name}' must be declared"
                );
            }
        }
    }
}
