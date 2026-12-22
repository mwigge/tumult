//! E-stop (`RunQueue::stop`).

use tumult_lake::run_state;

use super::{RunQueue, StopError};
use crate::runs::{exec_write, read_run_state};

impl RunQueue {
    /// Cancel a run and persist stop on the single writer. Waiting runs abort;
    /// started runs retain their cleanup responsibility until the runner ends.
    ///
    /// # Errors
    /// See [`StopError`].
    pub async fn stop(&self, run_id: &str, actor: Option<&str>) -> Result<(), StopError> {
        let state = read_run_state(&self.shared.db_path, run_id).ok_or(StopError::NotFound)?;
        if run_state::TERMINAL.contains(&state.as_str()) {
            return Err(StopError::Terminal(state));
        }
        if state == run_state::ROLLBACK_PENDING {
            return Err(StopError::RollbackPending);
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
        exec_write(&self.shared.ingest, move |writer| {
            writer
                .request_run_stop(&id, actor.as_deref())
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(StopError::Store)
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
