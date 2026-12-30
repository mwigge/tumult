//! E-stop (`RunQueue::stop`).

use tumult_lake::{run_state, Store, StoreError};

use super::{RunQueue, StopError};
use crate::runs::{read_run_state, store_write};
use crate::IngestError;

/// Why a run in `state` takes no stop, or `None` when it takes one.
fn no_stop_for(state: &str) -> Option<StopError> {
    if run_state::TERMINAL.contains(&state) {
        return Some(StopError::Terminal(state.to_string()));
    }
    match state {
        run_state::ROLLBACK_PENDING => Some(StopError::RollbackPending),
        run_state::ORPHANED => Some(StopError::Orphaned),
        _ => None,
    }
}

impl RunQueue {
    /// The runs of this daemon that wait for a worker or run, oldest first. A
    /// run that waits for a person is none: it survives a restart.
    ///
    /// # Errors
    /// Returns why the lake can not be read.
    pub fn unfinished(&self) -> Result<Vec<String>, String> {
        let store = Store::at(&self.shared.db_path);
        let active = store
            .read_only()
            .and_then(|reader| reader.active_runs())
            .map_err(|error| error.to_string())?;
        let is_ours = |run: &serde_json::Value| {
            let state = run["state"].as_str().unwrap_or_default();
            run_state::FAILABLE.contains(&state)
        };
        Ok(active
            .iter()
            .filter(|run| is_ours(run))
            .filter_map(|run| run["id"].as_str().map(str::to_string))
            .collect())
    }

    /// Cancel a run and persist stop on the single writer. Waiting runs abort;
    /// started runs retain their cleanup responsibility until the runner ends.
    ///
    /// # Errors
    /// See [`StopError`].
    pub async fn stop(&self, run_id: &str, actor: Option<&str>) -> Result<(), StopError> {
        let state = read_run_state(&self.shared.db_path, run_id).ok_or(StopError::NotFound)?;
        if let Some(ended) = no_stop_for(&state) {
            return Err(ended);
        }
        let token = self
            .shared
            .tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(run_id)
            .cloned();
        if let Some(token) = token {
            token.cancel();
        }
        let id = run_id.to_string();
        let actor = actor.map(str::to_string);
        let stopped = store_write(&self.shared.ingest, move |writer| {
            writer.request_run_stop(&id, actor.as_deref())
        })
        .await;
        match stopped {
            Ok(()) => Ok(()),
            // The run ended after its state was read above.
            Err(IngestError::Store(StoreError::TransitionRefused { .. })) => {
                let state = read_run_state(&self.shared.db_path, run_id);
                let state = state.ok_or(StopError::NotFound)?;
                Err(no_stop_for(&state).unwrap_or_else(|| {
                    StopError::Store(format!("a run in {state} is not stopped"))
                }))
            }
            Err(other) => Err(StopError::Store(other.to_string())),
        }
    }

    /// Run the stored rollback of the run `run_id`, in `rollback_pending`,
    /// once more, at the request of `actor`: an admin who fixed what kept
    /// it from running. One rollback of a run of an earlier process runs at
    /// a time: a retry waits for another, and for the reconcile at a start.
    ///
    /// # Errors
    ///
    /// The store can not be read.
    pub async fn retry_rollback(
        &self,
        run_id: &str,
        actor: Option<&str>,
    ) -> Result<crate::runs::RetriedRollback, String> {
        crate::runs::reconcile::retry_rollback(
            &self.shared.ingest,
            &self.shared.db_path,
            &self.shared.factory,
            &self.shared.sources,
            run_id,
            actor,
            false,
        )
        .await
    }

    /// [`Self::retry_rollback`], and when the rollback can still not run to
    /// its end, close the run as it is, at the request of `actor`: its error
    /// and its audit say who closed it and what may still be active.
    ///
    /// # Errors
    ///
    /// The store can not be read.
    pub async fn close_rollback(
        &self,
        run_id: &str,
        actor: Option<&str>,
    ) -> Result<crate::runs::RetriedRollback, String> {
        crate::runs::reconcile::retry_rollback(
            &self.shared.ingest,
            &self.shared.db_path,
            &self.shared.factory,
            &self.shared.sources,
            run_id,
            actor,
            true,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_ended_or_waits_for_its_rollback_takes_no_stop() {
        for state in run_state::TERMINAL {
            assert!(matches!(no_stop_for(state), Some(StopError::Terminal(of)) if of == *state));
        }
        assert!(matches!(
            no_stop_for(run_state::ROLLBACK_PENDING),
            Some(StopError::RollbackPending)
        ));
        assert!(matches!(
            no_stop_for(run_state::ORPHANED),
            Some(StopError::Orphaned)
        ));
        assert!(no_stop_for(run_state::RUNNING).is_none());
    }
}
