//! Dispatch of approved gated runs (`RunQueue::dispatch_approved`).

use tumult_lake::{run_state, Refusal, Store, StoreError};

use super::{DispatchError, RunQueue};
use crate::runs::{now_ns, store_write, WorkItem};
use crate::IngestError;

impl RunQueue {
    /// Dispatch a run whose approval cleared: flips `pending_approval` back
    /// to `queued` and hands the worker a `WorkItem` carrying the approved
    /// pin (re-verified before execution). All approval checks are re-read
    /// from the store here — the approve endpoint and break-glass both funnel
    /// through this one gate. One approval and no reject release a run,
    /// whatever quorum an older version stored with the request. Break-glass
    /// requests bypass the approval and the TTL (the override's whole point)
    /// but never the check of the binding in the worker. A run whose request
    /// was bound anew since it was read here stays waiting.
    ///
    /// # Errors
    /// See [`DispatchError`].
    pub async fn dispatch_approved(&self, run_id: &str) -> Result<(), DispatchError> {
        let (request, approval) = {
            let reader = Store::at(&self.shared.db_path)
                .read_only()
                .map_err(|e| DispatchError::Store(e.to_string()))?;
            let run = reader
                .run_get(run_id)
                .map_err(|e| DispatchError::Store(e.to_string()))?
                .ok_or(DispatchError::NotPending)?;
            if run["state"].as_str() != Some(run_state::PENDING_APPROVAL) {
                return Err(DispatchError::NotPending);
            }
            let approval = reader
                .approval_request(run_id)
                .map_err(|e| DispatchError::Store(e.to_string()))?
                .ok_or_else(|| DispatchError::Approval("no approval request".into()))?;
            let break_glass = approval["break_glass"].as_bool().unwrap_or(false);
            if approval["consumed_at_ns"].is_number() {
                return Err(DispatchError::Approval(
                    "approval already consumed — a second run needs a fresh approval".into(),
                ));
            }
            if !break_glass {
                let decisions = reader
                    .approval_decisions(run_id)
                    .map_err(|e| DispatchError::Store(e.to_string()))?;
                if decisions.iter().any(|d| d["decision"] == "rejected") {
                    return Err(DispatchError::Approval("request was rejected".into()));
                }
                if !decisions.iter().any(|d| d["decision"] == "approved") {
                    return Err(DispatchError::Approval(
                        "no one approved this run yet".into(),
                    ));
                }
                if now_ns() > approval["expires_at_ns"].as_i64().unwrap_or(0) {
                    return Err(DispatchError::Approval(
                        "approval expired before dispatch".into(),
                    ));
                }
            }
            let (request, approval) = crate::runs::binding::stored_request(&reader, run_id)
                .map_err(DispatchError::Store)?;
            (request, crate::runs::binding::bound_to(&approval))
        };
        let permit = self
            .waiting
            .clone()
            .try_acquire_owned()
            .map_err(|_| DispatchError::Full)?;
        let (id, released) = (run_id.to_string(), approval.clone());
        store_write(&self.shared.ingest, move |writer| {
            writer.queue_as_released(&id, &released)
        })
        .await
        .map_err(|error| match error {
            // Another release, a reject or a stop came first.
            IngestError::Store(StoreError::TransitionRefused { .. }) => DispatchError::NotPending,
            IngestError::Store(StoreError::Refused {
                reason: Refusal::BoundAgain,
            }) => DispatchError::BoundAgain,
            other => DispatchError::Store(other.to_string()),
        })?;
        let item = WorkItem {
            run_id: run_id.to_string(),
            request,
            approval: Some(approval),
            _permit: permit,
        };
        self.tx
            .send(item)
            .await
            .map_err(|_| DispatchError::Store("run queue stopped".into()))
    }
}
