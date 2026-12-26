//! Journal import endpoint (`/api/import/journal`).
//!
//! The CLI's daemon-first auto-ingest (`TUMULT_DAEMON_URL`) POSTs a finished
//! experiment journal here instead of opening the `DuckDB` store itself —
//! a direct open would lose to the daemon's single-writer lock. The write
//! rides the daemon's single-writer channel via [`tumult_ingest::Batch::Exec`];
//! this handler never opens a write connection of its own.

use crate::error::ApiError;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_core::types::{Experiment, Journal};
use tumult_ingest::Batch;
use tumult_lake::Writer;

use crate::sql_util::internal;
use crate::ApiState;

/// JSON body: the journal plus its experiment definition when the caller has
/// it (the definition enriches the `ChaosGraph` with the full
/// fault/service model). The run keeps the target the journal records;
/// the definition gives the target only to a journal that records none.
/// `tumultd import` stores a journal file the same way, without a
/// definition.
#[derive(Debug, Deserialize)]
pub struct ImportJournalRequest {
    journal: Journal,
    experiment: Option<Experiment>,
}

/// `POST /api/import/journal` — ingest one experiment journal into the
/// analytics tables. Idempotent: a known `experiment_id` is skipped as a
/// duplicate and reported as `{"ingested": false}`. The id of a run of this
/// daemon, in any state, is a 409: the daemon stores that journal itself.
pub async fn import_journal(
    State(state): State<ApiState>,
    Json(req): Json<ImportJournalRequest>,
) -> Result<Json<Value>, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "journal import is not wired (no ingest handle)"})),
        )
            .into_response()
            .into());
    };
    let experiment_id = req.journal.experiment_id.clone();
    let journal = stored_journal(req.journal);
    let experiment = req.experiment;

    // The `Batch::Exec` closure itself always "succeeds" so the channel ack
    // stays clean; the real outcome travels in `slot`.
    let slot = Arc::new(Mutex::new(None));
    let slot2 = Arc::clone(&slot);
    ingest
        .write(Batch::Exec(Box::new(move |writer: &Writer| {
            *slot2.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(writer.import_journal(&journal, experiment.as_ref()));
            Ok(())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;

    let result = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    match result {
        Some(Ok(ingested)) => {
            if ingested {
                // The run is new evidence on the Star Map.
                state.starmap_cache.clear();
            }
            Ok(Json(json!({
                "ingested": ingested,
                "experiment_id": experiment_id,
            })))
        }
        Some(Err(e)) => Err(crate::error::store_error(e)),
        None => Err(internal("journal import did not run".into())),
    }
}

/// The journal as the daemon takes it. A journal of the CLI names the
/// admin folder of a plugin on the host it ran on; the daemon keeps the
/// kind of origin and the digest, not the folder, so no reader of the
/// daemon gets a path of that host. It keeps no names of who asked for the
/// run and who approved it either: only the daemon that ran it knows them.
/// A journal of any version loads.
fn stored_journal(mut journal: Journal) -> Journal {
    const ADMIN: &str = "admin folder";
    let plugins = journal
        .tool_policy
        .iter_mut()
        .flat_map(|policy| policy.plugins.iter_mut());
    for plugin in plugins {
        if plugin.origin.starts_with(ADMIN) {
            plugin.origin = ADMIN.to_string();
        }
    }
    journal.people = None;
    journal
}

#[cfg(test)]
mod tests {
    use tumult_core::tool_policy::{PluginRecord, ToolPolicyRecord};
    /// A journal of the CLI names the admin folder of a plugin; the import
    /// keeps the plugin, its kind of origin and its digest, not the folder.
    /// It keeps no name of an approver.
    #[test]
    fn an_imported_journal_keeps_no_folder_of_the_host_and_no_approver() {
        let record = |origin: &str| PluginRecord {
            name: "acme".into(),
            origin: origin.into(),
            tree_sha256: "ab".repeat(32),
        };
        let mut journal = tumult_lake::duckdb_store::sample_journal(
            "imported",
            tumult_core::types::ExperimentStatus::Completed,
        );
        journal.tool_policy = Some(ToolPolicyRecord {
            plugins: vec![record("admin folder /srv/plugins/acme"), record("bundled")],
            ..ToolPolicyRecord::default()
        });

        journal.people = Some(tumult_core::types::RunPeople {
            approved_by: Some("root".into()),
            ..tumult_core::types::RunPeople::default()
        });

        let stored = super::stored_journal(journal);

        assert_eq!(stored.people, None, "a name in a file proves no approval");

        let plugins = stored.tool_policy.unwrap().plugins;
        assert_eq!(plugins, [record("admin folder"), record("bundled")]);
    }
}
