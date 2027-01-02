//! Reusable JSON Schema fragment builders shared by the output-schema table.

use std::sync::Arc;

use rmcp::model::JsonObject;
use serde_json::{json, Value};

/// The one schema of the tools that answer from the facts of Tumult (see
/// `crate::facts::answer`).
pub(super) fn facts_schema() -> Arc<JsonObject> {
    schema_object(
        &["facts", "links", "cut", "empty", "outside_text"],
        json!({
            "facts": { "type": ["object", "null"] },
            "links": { "type": "array", "items": { "type": "string" } },
            "cut": { "type": "array", "items": { "type": "string" } },
            "empty": { "type": "object" },
            "outside_text": { "type": "string" },
        }),
    )
}

/// Schema for a `ChaosGraph` node summary (`{id, kind, label}`).
pub(super) fn graph_node_summary_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "kind", "label"],
        "properties": {
            "id": { "type": "string" },
            "kind": {
                "type": "string",
                "enum": ["experiment", "fault", "service", "journal", "deviation", "compliance_article", "coverage_gap", "fault_domain"],
            },
            "label": { "type": "string" },
        },
    })
}

/// Schema for one row of a manual registry table, as the lake gives it:
/// an object with at least the `required` columns.
pub(super) fn manual_row_schema(required: &[&str]) -> Value {
    json!({
        "type": "object",
        "description": "One row, every column of its table by name.",
        "required": required,
    })
}

/// Schema for the rows of one part of a manual record.
pub(super) fn manual_rows_schema(description: &str) -> Value {
    json!({
        "type": "array",
        "description": description,
        "items": { "type": "object" },
    })
}

/// Schema for one ranked injection recommendation
/// (`tumult_graph::recommend::Recommendation`), shared by the topology
/// map and `tumult_recommend_injection` schemas.
pub(super) fn recommendation_schema() -> Value {
    json!({
        "type": "object",
        "required": ["service_id", "plugin", "action", "article_id", "strength", "score", "reasons"],
        "properties": {
            "service_id": { "type": "string", "description": "Service node id to inject on (svc:<name>)." },
            "plugin": { "type": "string", "description": "Plugin owning the recommended action." },
            "action": { "type": "string", "description": "Recommended fault action." },
            "article_id": { "type": "string", "description": "Compliance article the injection informs." },
            "strength": { "type": "string", "description": "Citation strength used in scoring (direct / supporting / indirect)." },
            "score": { "type": "number", "description": "Composite score (product of the documented factors)." },
            "reasons": {
                "type": "array",
                "description": "One human-readable reason per scoring factor, and a last one that starts with `fits:` and says why the fault fits the service.",
                "items": { "type": "string" },
            },
        },
    })
}

/// Schema for the hint of a fault catalog with no script plugin, shared by
/// the coverage-gap and recommendation schemas.
pub(super) fn catalog_hint_schema() -> Value {
    json!({
        "type": "string",
        "description": "Present only when no script plugin was found: the folders looked in, and any discovery warning.",
    })
}

/// Schema for one autopilot decision summary, shared by the
/// `tumult_autopilot_run` and `tumult_autopilot_status` output schemas.
/// Required keys are the common subset both tools emit; run additionally
/// carries `plugin/action/score/detail/run_status` and status carries
/// `trigger/policy_hash/last_event/decided_at_ns`.
pub(super) fn autopilot_decision_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "verdict", "service", "article"],
        "properties": {
            "id": { "type": "string", "description": "Decision id (UUID); use with tumult_autopilot_respond." },
            "verdict": { "type": "string", "enum": ["enact", "downgrade", "propose", "veto"] },
            "service": { "type": "string", "description": "Target service node id (svc:<name>)." },
            "article": { "type": "string", "description": "Compliance article the injection informs." },
            "plugin": { "type": "string", "description": "Plugin of the candidate fault (run only)." },
            "action": { "type": "string", "description": "Action of the candidate fault (run only)." },
            "score": { "type": "number", "description": "Composite recommendation score (run only)." },
            "detail": { "type": "string", "description": "Gate reasons / veto rule; empty for enact (run only)." },
            "run_status": {
                "type": ["string", "null"],
                "description": "Playbook journal status when the decision was enacted this pass; null otherwise (run only).",
            },
            "trigger": { "type": "string", "description": "staleness | broken_control | manual (status only)." },
            "policy_hash": { "type": "string", "description": "sha256 of the policy text that produced the decision (status only)." },
            "last_event": {
                "type": ["string", "null"],
                "description": "Latest lifecycle event (run_started / run_completed / run_failed / human_approved / human_denied); null when none (status only).",
            },
            "decided_at_ns": { "type": "integer", "description": "Decision timestamp in ns (status only)." },
        },
    })
}

/// Schema for one lineage cell (`tumult_graph::lineage::LineageCell`).
pub(super) fn lineage_cell_schema() -> Value {
    json!({
        "type": "object",
        "required": ["article_id", "service_id", "status", "experiments"],
        "properties": {
            "article_id": { "type": "string", "description": "Compliance article node id (compliance:<FW>/<control>)." },
            "service_id": { "type": "string", "description": "Service node id (svc:<name>)." },
            "status": { "type": "string", "enum": ["evidenced", "broken", "untested"] },
            "evidence_strength": {
                "type": ["string", "null"],
                "description": "Citation strength of the winning evidences edge; null unless evidenced.",
            },
            "cause": {
                "type": ["object", "null"],
                "description": "Break attribution; null unless broken.",
                "properties": {
                    "deviation_id": { "type": "string" },
                    "fault_id": { "type": ["string", "null"] },
                    "guard_name": { "type": ["string", "null"] },
                    "failing_actions": { "type": "array", "items": { "type": "string" } },
                    "run_id": { "type": "string" },
                },
            },
            "experiments": {
                "type": "array",
                "description": "Experiment node ids contributing to this cell.",
                "items": { "type": "string" },
            },
        },
    })
}

/// Compact schema for `tumult_core::types::Journal` (`snake_case` serde
/// serialization). Nested result payloads that are not stable API surface
/// are documented as opaque nullable objects.
pub(super) fn journal_schema() -> Value {
    json!({
        "type": "object",
        "description": "Tumult experiment journal (tumult_core::types::Journal).",
        "required": [
            "experiment_title", "experiment_id", "status",
            "started_at_ns", "ended_at_ns", "duration_ms",
            "method_results", "rollback_results",
        ],
        "properties": {
            "experiment_title": { "type": "string" },
            "experiment_id": { "type": "string" },
            "status": {
                "type": "string",
                "enum": ["completed", "deviated", "aborted", "failed", "interrupted"],
            },
            "started_at_ns": { "type": "integer" },
            "ended_at_ns": { "type": "integer" },
            "duration_ms": { "type": "integer" },
            "steady_state_before": hypothesis_schema(),
            "steady_state_after": hypothesis_schema(),
            "method_results": { "type": "array", "items": activity_result_schema() },
            "rollback_results": { "type": "array", "items": activity_result_schema() },
            "rollback_failures": { "type": "integer" },
            "estimate": opaque_nullable_object("Pre-run outcome estimate, if declared."),
            "baseline_result": opaque_nullable_object("Baseline phase result, if run."),
            "during_result": opaque_nullable_object("During-phase result, if run."),
            "post_result": opaque_nullable_object("Post-phase result, if run."),
            "load_result": opaque_nullable_object("Load-generation result, if run."),
            "analysis": opaque_nullable_object("Statistical analysis result, if computed."),
            "regulatory": opaque_nullable_object("Regulatory/compliance mapping, if declared."),
            "looks": looks_schema(),
        },
    })
}

/// Schema for the compact summary object returned by `tumult_read_journal`.
pub(super) fn journal_summary_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "experiment_title", "experiment_id", "status", "started_at_ns",
            "duration_ms", "method_count", "rollback_count", "rollback_failures",
        ],
        "properties": {
            "experiment_title": { "type": "string" },
            "experiment_id": { "type": "string" },
            "status": {
                "type": "string",
                "enum": ["completed", "deviated", "aborted", "failed", "interrupted"],
            },
            "started_at_ns": { "type": "integer" },
            "duration_ms": { "type": "integer" },
            "method_count": { "type": "integer" },
            "rollback_count": { "type": "integer" },
            "rollback_failures": { "type": "integer" },
            "looks": looks_schema(),
        },
    })
}

/// Schema for where the checks of a run looked from.
fn looks_schema() -> Value {
    json!({
        "type": ["array", "null"],
        "description": "Where each check that ran looked from. null or left out: the run is older than 3.2.0 and does not say it.",
        "items": {
            "type": "object",
            "required": ["step"],
            "properties": {
                "step": { "type": "string" },
                "layer": {
                    "type": "string",
                    "enum": ["black", "grey", "white", "none"],
                    "description": "black: outside, as a user does. grey: told, what the service says about itself. white: inside, its code through traces. none: it looks at nothing. Left out: not said.",
                },
                "by": {
                    "type": "string",
                    "enum": ["step"],
                    "description": "step: the author of the test said it. Left out: the plugin did.",
                },
            },
        },
    })
}

/// Schema for the coverage by layer of `tumult_coverage`.
pub(super) fn layers_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "description": "From where each tested service was looked at in the last `days` days, those with most gaps first. null when no analytics store exists.",
        "properties": {
            "as_of_ns": { "type": "integer" },
            "days": { "type": "integer" },
            "targets": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["target", "environment", "places", "gaps"],
                    "properties": {
                        "target": { "type": "string" },
                        "environment": { "type": ["string", "null"] },
                        "places": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["layer", "state"],
                                "properties": {
                                    "layer": {
                                        "type": "string",
                                        "enum": ["black", "grey", "white"],
                                        "description": "black: outside, as a user does. grey: told, what the service says about itself. white: inside, its code through traces.",
                                    },
                                    "state": {
                                        "type": "string",
                                        "enum": ["checked", "recorded", "stale", "gap", "not_said", "not_recorded", "none"],
                                        "description": "checked: a check read it. recorded: the lake has signals, no check read them. Only gap asks for something to do.",
                                    },
                                    "checked_ns": { "type": ["integer", "null"] },
                                    "recorded_ns": { "type": ["integer", "null"] },
                                },
                            },
                        },
                        "gaps": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["rule", "text", "what_to_do", "guide"],
                                "properties": {
                                    "rule": {
                                        "type": "string",
                                        "enum": ["never_from_outside", "nothing_says_why"],
                                    },
                                    "text": { "type": "string" },
                                    "what_to_do": { "type": "string" },
                                    "guide": { "type": "string" },
                                },
                            },
                        },
                    },
                },
            },
        },
    })
}

/// Schema for `tumult_core::types::ActivityResult`. `output` and `error`
/// are opaque free-form provider text, omitted when absent.
fn activity_result_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "name", "activity_type", "status",
            "started_at_ns", "duration_ms", "trace_id", "span_id",
        ],
        "properties": {
            "name": { "type": "string" },
            "activity_type": { "type": "string", "enum": ["action", "probe"] },
            "status": { "type": "string", "enum": ["succeeded", "failed", "skipped"] },
            "started_at_ns": { "type": "integer" },
            "duration_ms": { "type": "integer" },
            "output": {
                "type": "string",
                "description": "Opaque free-form activity output (raw provider text); omitted when absent.",
            },
            "error": {
                "type": "string",
                "description": "Opaque free-form error text; omitted when absent.",
            },
            "trace_id": { "type": "string" },
            "span_id": { "type": "string" },
        },
    })
}

fn hypothesis_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "description": "Steady-state hypothesis result; null when the experiment declares none.",
        "properties": {
            "title": { "type": "string" },
            "met": { "type": "boolean" },
            // Each as a row of `method_results`.
            "probe_results": { "type": "array", "items": { "type": "object" } },
        },
    })
}

fn opaque_nullable_object(description: &str) -> Value {
    json!({ "type": ["object", "null"], "description": description })
}

/// The output schema with these required property names, from a JSON object
/// that maps property names to their schemas.
// `json!` takes the properties as its own value.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn schema_object(required: &[&str], properties: Value) -> Arc<JsonObject> {
    let Value::Object(mut schema) = json!({ "type": "object", "properties": properties }) else {
        unreachable!("the literal is a JSON object");
    };
    if !required.is_empty() {
        schema.insert("required".into(), json!(required));
    }
    Arc::new(schema)
}
