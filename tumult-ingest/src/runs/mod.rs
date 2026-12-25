//! Bounded in-process experiment run queue for tumultd.
//!
//! [`RunQueue`] accepts validated definitions from the API, persists every
//! state transition through the daemon's single-writer channel (schema v5
//! `runs` / `run_audit`), and executes runs on a fixed pool of worker tasks
//! via [`tumult_core::runner::run_experiment`]. Both the worker count and
//! the waiting-queue depth are bounded; overload is rejected, never queued
//! unboundedly. Each running experiment holds a
//! [`tokio_util::sync::CancellationToken`] — tumult-core's e-stop primitive —
//! so `POST /api/runs/{id}/stop` cancels mid-method and the runner's own
//! rollback path unwinds the fault.
//!
//! [`reconcile_orphans`] runs at daemon startup: runs left active by a
//! previous process lifetime are marked `orphaned`, their rollbacks are
//! attempted via [`tumult_core::runner::run_orphan_rollback`], and the
//! outcome is recorded in the run audit trail.

mod binding;
mod judge;
mod operator_steps;
mod packages;
mod places;
mod queue;
mod reconcile;
mod recovery_plan;
mod slos;
#[cfg(test)]
mod sources_tests;
#[cfg(test)]
mod tests;
mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityExecutor;
use tumult_core::types::Experiment;
use tumult_lake::{Store, StoreError, Writer};

use crate::alone::{EffectsOf, Known};
use crate::execution_policy::{judge_execution, Judged, RunToJudge};
use crate::{Batch, IngestError, IngestWriter};

pub(crate) use binding::changed_tools;
pub use binding::{Changes, Reread, Tools};
pub use judge::{Refusal, RULE_DEFINITION};
pub use operator_steps::{operator_steps_in, UNDER_OPERATOR_ENTRIES};
pub use queue::{
    definition_check, no_server_sources, prepare_run, DispatchError, EnqueueError, ExecutorFactory,
    RunCheck, RunQueue, RunQueueConfig, RunRequest, ServerSources, StopError,
};
pub use reconcile::{reconcile_orphans, RetriedRollback};
pub use slos::{held_by, slos_for_run, Held, SlosRefused};

struct Shared {
    db_path: PathBuf,
    ingest: IngestWriter,
    /// Cancellation tokens of runs executing in this process, by run id.
    tokens: Mutex<HashMap<String, CancellationToken>>,
    /// The check a definition passes when its run is dispatched.
    check: RunCheck,
    /// What a run reads of the host of the daemon.
    sources: ServerSources,
    /// The executor of a rollback that an admin retries.
    factory: ExecutorFactory,
    /// Signals the background sweeper to stop on daemon shutdown, releasing
    /// the `IngestWriter` clone inside this struct so the ingest channel
    /// can close and the writer drain can complete.
    shutdown: CancellationToken,
    /// Where the operator says that this daemon runs.
    own_environment: RwLock<Option<String>>,
    /// What the steps of a plan do; `None` until someone who knows says it.
    effects: RwLock<Option<EffectsOf>>,
}

impl Shared {
    fn own_environment(&self) -> Option<String> {
        let own = self.own_environment.read();
        own.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What the executor of a run in `env` knows of `plan`, and what its steps
    /// do.
    fn known(&self, plan: &Experiment, env: &str) -> Known {
        self.known_to(self.executor_in(Some(env)).as_ref(), plan)
    }

    fn known_to(&self, executor: &dyn ActivityExecutor, plan: &Experiment) -> Known {
        let effects = self.effects.read().unwrap_or_else(PoisonError::into_inner);
        Known::of(executor, effects.as_ref(), plan)
    }

    /// Judge `run` with what the executor of such a run knows of it.
    fn judge(&self, run: RunToJudge<'_>, require_binding: bool) -> Result<Judged, String> {
        let known = || self.known(run.plan, run.env);
        self.judge_knowing(run, require_binding, known)
    }

    fn judge_knowing(
        &self,
        run: RunToJudge<'_>,
        require_binding: bool,
        known: impl FnOnce() -> Known,
    ) -> Result<Judged, String> {
        let daemon = self.own_environment();
        judge_execution(
            &self.db_path,
            run,
            require_binding,
            daemon.as_deref(),
            known,
        )
    }

    /// The executor of a run in `env`; `None` when no environment is named
    /// yet.
    fn executor_in(&self, env: Option<&str>) -> Arc<dyn ActivityExecutor> {
        executor_in(&self.factory, env)
    }
}

/// The executor `factory` makes, for a run in `env`.
fn executor_in(factory: &ExecutorFactory, env: Option<&str>) -> Arc<dyn ActivityExecutor> {
    // The values of the run stay in the fingerprint of its approval; a step
    // gets a value of the server only where its own argument or env value
    // names it, so the executor adds no variable.
    let executor = factory(HashMap::new());
    env.and_then(|env| executor.in_environment(env))
        .unwrap_or(executor)
}

struct WorkItem {
    run_id: String,
    request: RunRequest,
    /// What the approval of a gated run binds (`None` for T0 direct
    /// enqueues): checked again before the run starts (T10).
    approval: Option<tumult_lake::BoundTo>,
    /// Held until the worker dequeues: bounds the waiting queue.
    _permit: tokio::sync::OwnedSemaphorePermit,
}

/// Run one state-mutating closure on the single writer (same channel the
/// telemetry batches ride, so run-state writes interleave safely).
async fn exec_write(
    ingest: &IngestWriter,
    f: impl FnOnce(&Writer) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    ingest
        .write(Batch::Exec(Box::new(f)))
        .await
        .map_err(|e| e.to_string())
}

/// Like [`exec_write`], but the caller gets the typed store error back.
async fn store_write(
    ingest: &IngestWriter,
    f: impl FnOnce(&Writer) -> Result<(), StoreError> + Send + 'static,
) -> Result<(), IngestError> {
    ingest.write(Batch::Store(Box::new(f))).await
}

/// Current state of one run, read on a fresh read-only connection.
fn read_run_state(db_path: &Path, run_id: &str) -> Option<String> {
    let result = Store::at(db_path)
        .read_only()
        .and_then(|reader| reader.run_get(run_id));
    match result {
        Ok(run) => run.and_then(|run| run["state"].as_str().map(str::to_string)),
        Err(error) => {
            tracing::error!(%run_id, %error, "failed to read run state");
            None
        }
    }
}

fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}
