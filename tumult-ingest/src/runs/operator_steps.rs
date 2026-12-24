//! The steps of a run that are under an entry of the operator, on its audit
//! trail. The journal records them; the lake keeps no column for them, so a
//! page of the run reads the trail.

use tumult_core::types::Journal;

use super::exec_write;
use crate::IngestWriter;

/// The audit event that says which steps of a run are under an entry of
/// the operator: its detail has one line for each.
pub const UNDER_OPERATOR_ENTRIES: &str = "under_operator_entries";

/// Write [`UNDER_OPERATOR_ENTRIES`] for the run `run_id`, when its `journal`
/// records such steps. `lines` names each as the definition is written, so
/// no value that was filled in is told. A write that fails is logged.
pub(super) async fn note(ingest: &IngestWriter, run_id: &str, journal: &Journal, lines: &[String]) {
    let recorded = journal
        .tool_policy
        .as_ref()
        .is_some_and(|record| !record.admin_steps.is_empty());
    if !recorded {
        return;
    }
    let (id, detail) = (run_id.to_string(), lines.join("\n"));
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
