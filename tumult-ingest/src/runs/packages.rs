//! The packages that Tumult installed for a run, on its audit trail. The
//! lake keeps no column for them: the trail answers who asked and when.

use tumult_core::tool_policy::PackageRecord;
use tumult_lake::{rollback_status, run_state};

use super::exec_write;
use crate::IngestWriter;

/// The audit event that says which packages were installed for the run.
const INSTALLED: &str = "packages_installed";

/// Write [`INSTALLED`] for the run `run_id`, when `packages`, those that
/// were installed for it, are any. A write that fails is logged.
pub(super) async fn note(ingest: &IngestWriter, run_id: &str, packages: &[PackageRecord]) {
    let Some(detail) = PackageRecord::all_in_words(packages) else {
        return;
    };
    let id = run_id.to_string();
    let written = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, INSTALLED, Some(&detail), None)
            .map_err(|e| e.to_string())
    });
    if let Err(error) = written.await {
        tracing::error!(
            name: "run.packages.not_recorded",
            { resilience.run.id = %run_id, error.message = %error },
            "the packages installed for a run could not be written to its audit trail"
        );
    }
}

/// End the started run `run_id` as failed for `error`, with no rollback:
/// none of its steps ran. A failure after a step waits for its rollback.
pub(super) async fn fail_before_a_step(ingest: &IngestWriter, run_id: &str, error: String) {
    crate::daemon_metrics::run_failed();
    let id = run_id.to_string();
    let written = exec_write(ingest, move |writer| {
        let not_needed = Some(rollback_status::NOT_NEEDED);
        writer
            .finish_run(&id, run_state::FAILED, None, not_needed, Some(&error))
            .map_err(|e| e.to_string())
    });
    if let Err(error) = written.await {
        tracing::error!(
            name: "run.failure.not_recorded",
            { resilience.run.id = %run_id, error.message = %error },
            "the failure of a run could not be stored; the run stays recoverable"
        );
    }
}

/// `error`, and the packages that were installed for the run all the same.
pub(super) fn and_installed(error: String, packages: &[PackageRecord]) -> String {
    match PackageRecord::all_in_words(packages) {
        Some(named) => format!("{error}. Installed for the run: {named}"),
        None => error,
    }
}
