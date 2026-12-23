//! The packages that Tumult installed for a run, on its audit trail. The
//! lake keeps no column for them: the trail answers who asked and when.

use tumult_core::types::Journal;
use tumult_lake::{rollback_status, run_state};

use super::exec_write;
use crate::IngestWriter;

/// The audit event that says which packages were installed for the run.
const INSTALLED: &str = "packages_installed";

/// Write [`INSTALLED`] for the run `run_id`, when its `journal` holds a
/// package. The steps ran already, so a write that fails is logged.
pub(super) async fn note(ingest: &IngestWriter, run_id: &str, journal: &Journal) {
    let Some(detail) = detail_of(journal) else {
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

/// Each package of `journal` with its version, its manager and who asked.
pub(super) fn detail_of(journal: &Journal) -> Option<String> {
    let packages = &journal.tool_policy.as_ref()?.packages;
    let named: Vec<String> = packages
        .iter()
        .map(|package| {
            format!(
                "{} {} with {}, asked by the {}",
                package.name,
                package.version,
                package.manager,
                package.asked_by.as_str()
            )
        })
        .collect();
    (!named.is_empty()).then(|| named.join("; "))
}
