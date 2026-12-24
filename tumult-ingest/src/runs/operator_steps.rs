//! The steps of a run that are under an entry of the operator, on its audit
//! trail. The journal records them; the lake keeps no column for them, so a
//! page of the run reads the trail.

use super::exec_write;
use crate::IngestWriter;

/// The audit event that says which steps of a run are under an entry of
/// the operator: its detail has one line for each, and [`NONE`] when the run
/// has none. A run without the event keeps no record of them.
pub const UNDER_OPERATOR_ENTRIES: &str = "under_operator_entries";

/// The detail of [`UNDER_OPERATOR_ENTRIES`] for a run with no such step.
const NONE: &str = "none";

/// Write [`UNDER_OPERATOR_ENTRIES`] for the run `run_id`, before its first
/// step. `lines` names each step as the definition is written, so no value
/// that was filled in is told. A write that fails is logged, and the run goes
/// on: its page then says that it is not known.
pub(super) async fn note(ingest: &IngestWriter, run_id: &str, lines: &[String]) {
    let detail = if lines.is_empty() {
        NONE.to_string()
    } else {
        lines.join("\n")
    };
    let id = run_id.to_string();
    let written = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, UNDER_OPERATOR_ENTRIES, Some(&detail), None)
            .map_err(|e| e.to_string())
    });
    if let Err(error) = written.await {
        tracing::error!(
            name: "run.operator_steps.not_recorded",
            { resilience.run.id = %run_id, error.message = %error },
            "the steps of a run under an entry of the operator could not be written to its audit trail"
        );
    }
}

/// The steps that the trail `audit` of a run names, one line each: none for
/// a run with no such step, and `None` for a run that keeps no record.
#[must_use]
pub fn operator_steps_in(audit: &[serde_json::Value]) -> Option<Vec<String>> {
    let event = audit
        .iter()
        .find(|event| event["event"] == UNDER_OPERATOR_ENTRIES)?;
    let detail = event["detail"].as_str()?;
    if detail == NONE {
        return Some(Vec::new());
    }
    Some(detail.lines().map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_record_is_not_the_same_as_no_step() {
        let trail = |detail: &str| {
            vec![
                json!({"event": "started", "detail": null}),
                json!({"event": UNDER_OPERATOR_ENTRIES, "detail": detail}),
            ]
        };
        assert_eq!(operator_steps_in(&trail("a\nb")).unwrap(), ["a", "b"]);
        assert_eq!(operator_steps_in(&trail(NONE)), Some(Vec::new()));
        assert_eq!(operator_steps_in(&trail(NONE)[..1]), None);
    }
}
