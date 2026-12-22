use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use tumult_core::runner::ActivityExecutor;
use tumult_core::types::Experiment;
use tumult_lake::{rollback_status, run_state, Store};

use super::queue::{build_controls, prepare_rollback, ServerSources};
use super::recovery_plan::{traces_in, RecoveryPlan};
use super::{exec_write, ExecutorFactory};
use crate::IngestWriter;

/// Held while a rollback of a run of an earlier process runs: the
/// reconcile at a start of the daemon and a retry of an admin take it, so
/// one such rollback runs at a time.
pub(crate) static ROLLBACKS: std::sync::LazyLock<tokio::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

/// The definition of an orphan: filled with its values, and as written,
/// whose names a caller may read.
struct Stored {
    experiment: Experiment,
    written: Experiment,
}

/// A [`Stored`], or why it can not be filled.
type Prepared = Result<Stored, String>;

/// Rollback outcome of one orphaned run.
enum OrphanOutcome {
    /// Never started executing — nothing to unwind.
    NothingExecuted,
    RolledBack,
    RollbackFailed(String),
}

/// Reconcile runs left active by a previous process lifetime. Called once at
/// daemon startup, before the servers accept traffic. It holds the lock of
/// the rollbacks of earlier runs, as a retry of an admin does. Returns the
/// number of orphaned runs processed.
///
/// Fault cleanup is the primary duty: rollbacks are attempted even when the
/// state/audit writes themselves fail (a store error never skips a rollback
/// — the fault may still be live; write failures are logged and the run row
/// keeps its active state so the next start retries).
///
/// # Errors
/// Returns an error if the store cannot be read.
pub async fn reconcile_orphans(
    ingest: &IngestWriter,
    db_path: &Path,
    factory: &ExecutorFactory,
    sources: &ServerSources,
) -> Result<usize, String> {
    let _one = ROLLBACKS.lock().await;
    let orphans = {
        let reader = Store::at(db_path)
            .read_only()
            .map_err(|e| format!("open store read-only: {e}"))?;
        reader.active_runs().map_err(|e| e.to_string())?
    };
    if orphans.is_empty() {
        return Ok(0);
    }
    let count = orphans.len();
    for orphan in orphans {
        let run_id = orphan["id"].as_str().unwrap_or_default().to_string();
        let prior = orphan["state"].as_str().unwrap_or_default().to_string();
        let toon = orphan["definition_toon"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        tracing::warn!(run_id = %run_id, prior_state = %prior, "orphaned run from previous process lifetime");

        let id = run_id.clone();
        // Best-effort: a broken store must never skip the rollback — the
        // fault may still be live in the target system. The run row keeps
        // its active state, so the next daemon start retries.
        if let Err(e) = exec_write(ingest, move |writer| {
            writer
                .set_run_state_with(
                    &id,
                    run_state::ORPHANED,
                    Some("orphan_detected"),
                    Some("daemon restarted; run was owned by a previous process"),
                    None,
                )
                .map_err(|e| e.to_string())
        })
        .await
        {
            tracing::error!(run_id = %run_id, error = %e, "orphan state write failed; attempting rollback anyway");
        }

        let execution_started = orphan["started_at_ns"].is_number()
            || matches!(
                prior.as_str(),
                run_state::RUNNING | run_state::STOPPING | run_state::ROLLBACK_PENDING
            );
        let outcome = if execution_started {
            recover(
                ingest,
                db_path,
                factory,
                &orphan,
                prepare_orphan(&orphan, &toon, sources),
                "orphan recovery",
            )
            .await
        } else {
            OrphanOutcome::NothingExecuted
        };
        record(
            ingest,
            &run_id,
            &outcome,
            "orphaned; rollback completed after restart",
        )
        .await;
    }
    Ok(count)
}

/// End what the run `orphan` left on this host, then run its rollback,
/// unless its method never started and it asks for none then.
async fn recover(
    ingest: &IngestWriter,
    db_path: &Path,
    factory: &ExecutorFactory,
    orphan: &serde_json::Value,
    prepared: Prepared,
    why: &'static str,
) -> OrphanOutcome {
    let run_id = orphan["id"].as_str().unwrap_or_default();
    // A step gets a value of the server only where its own argument or env
    // value names it, so the executor adds no variable.
    let executor = factory(HashMap::new());
    // First, as the policy or a step may refuse the rollback: the end of a
    // run ends its sessions whatever its rollbacks did.
    let left = end_left_behind(orphan, &executor).await;
    if injected_nothing(&prepared, db_path, run_id) {
        return match left {
            Ok(()) => OrphanOutcome::NothingExecuted,
            Err(reason) => still_active(ingest, run_id, &reason, &reason).await,
        };
    }
    attempt_orphan_rollback(ingest, run_id, prepared, &executor, left, why).await
}

/// End the processes that the run `orphan` left on this host, from the
/// traces in its recovery plan.
///
/// # Errors
///
/// Why one may still run.
async fn end_left_behind(
    orphan: &serde_json::Value,
    executor: &Arc<dyn ActivityExecutor>,
) -> Result<(), String> {
    let Some(traces) = traces_in(&orphan["recovery_plan_json"])? else {
        return Ok(());
    };
    let executor = Arc::clone(executor);
    tokio::task::spawn_blocking(move || executor.end_left_behind(&traces))
        .await
        .map_err(|error| format!("the end of what the run left: {error}"))?
}

/// Whether the orphan `run_id` rolls back only once its method started and
/// its method never started: its audit holds no
/// [`super::worker::METHOD_STARTED`]. Its target is as the run found it. An
/// orphan whose plan or audit can not be read is rolled back.
fn injected_nothing(prepared: &Prepared, db_path: &Path, run_id: &str) -> bool {
    let Ok(Stored { experiment, .. }) = prepared else {
        return false;
    };
    if !experiment.rollbacks_only_after_method {
        return false;
    }
    let trail = Store::at(db_path)
        .read_only()
        .and_then(|reader| reader.run_audit_trail(run_id));
    match trail {
        Ok(trail) => !trail
            .iter()
            .any(|row| row["event"] == super::worker::METHOD_STARTED),
        Err(error) => {
            tracing::error!(
                name: "runs.orphan.audit_unreadable",
                { resilience.run.id = %run_id, error.message = %error },
                "the audit of an orphan can not be read; it is rolled back"
            );
            false
        }
    }
}

/// Write the state `outcome` leaves the run `run_id` in; `completed` says
/// how a rollback that ran came about.
async fn record(
    ingest: &IngestWriter,
    run_id: &str,
    outcome: &OrphanOutcome,
    completed: &'static str,
) {
    let id = run_id.to_string();
    let failed = match outcome {
        OrphanOutcome::RollbackFailed(e) => Some(e.clone()),
        _ => None,
    };
    let ran = matches!(outcome, OrphanOutcome::RolledBack);
    if let Err(e) = exec_write(ingest, move |writer| {
        let result = match (failed, ran) {
            (Some(e), _) => writer.finish_run(
                &id,
                run_state::ROLLBACK_PENDING,
                None,
                Some(rollback_status::FAILED),
                Some(&e),
            ),
            (None, true) => writer.finish_run(
                &id,
                run_state::ABORTED,
                None,
                Some(rollback_status::COMPLETED),
                Some(completed),
            ),
            (None, false) => writer.finish_run(
                &id,
                run_state::ABORTED,
                None,
                Some(rollback_status::NOT_NEEDED),
                Some("orphaned before execution"),
            ),
        };
        result.map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(run_id = %run_id, error = %e, "orphan terminal state write failed");
    }
}

/// What a retry of the pending rollback of one run came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetriedRollback {
    /// The rollback ran to its end; the run left `rollback_pending`.
    Completed,
    /// The rollback can still not run, or a step of it failed; the run
    /// keeps `rollback_pending`, and the log of the service says why.
    StillPending,
    /// The run is in this state, not in `rollback_pending`.
    NotPending(String),
    /// No run has this id.
    NotFound,
}

/// Run the stored rollback of the run `run_id`, in `rollback_pending`,
/// once more: by the path a start of the daemon takes, at the request of
/// `actor`, whose request is in the audit trail of the run.
///
/// # Errors
///
/// The store can not be read.
pub(crate) async fn retry_rollback(
    ingest: &IngestWriter,
    db_path: &Path,
    factory: &ExecutorFactory,
    sources: &ServerSources,
    run_id: &str,
    actor: Option<&str>,
) -> Result<RetriedRollback, String> {
    let _one = ROLLBACKS.lock().await;
    let Some(state) = super::read_run_state(db_path, run_id) else {
        return Ok(RetriedRollback::NotFound);
    };
    if state != run_state::ROLLBACK_PENDING {
        return Ok(RetriedRollback::NotPending(state));
    }
    let run = {
        let reader = Store::at(db_path)
            .read_only()
            .map_err(|e| format!("open store read-only: {e}"))?;
        reader
            .active_runs()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|run| run["id"].as_str() == Some(run_id))
    };
    let Some(run) = run else {
        return Ok(RetriedRollback::NotFound);
    };
    let id = run_id.to_string();
    let who = actor.map(str::to_string);
    if let Err(error) = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, "rollback_retry_requested", None, who.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(%run_id, %error, "rollback retry audit failed");
    }
    let toon = run["definition_toon"].as_str().unwrap_or_default();
    let prepared = prepare_orphan(&run, toon, sources);
    let outcome = recover(
        ingest,
        db_path,
        factory,
        &run,
        prepared,
        "retry by an admin",
    )
    .await;
    record(
        ingest,
        run_id,
        &outcome,
        "rollback completed on a retry by an admin",
    )
    .await;
    Ok(match outcome {
        OrphanOutcome::RolledBack | OrphanOutcome::NothingExecuted => RetriedRollback::Completed,
        OrphanOutcome::RollbackFailed(_) => RetriedRollback::StillPending,
    })
}

/// Run the rollback phase of an orphaned run's definition; audit the attempt.
/// It is complete only when `left`, the end of what the run left on this
/// host, is `Ok` too. A step that the tool policy refuses does not keep the
/// others from their undo; the reason of the attempt then names it.
async fn attempt_orphan_rollback(
    ingest: &IngestWriter,
    run_id: &str,
    prepared: Prepared,
    executor: &Arc<dyn ActivityExecutor>,
    left: Result<(), String>,
    why: &'static str,
) -> OrphanOutcome {
    let id = run_id.to_string();
    if let Err(error) = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, "rollback_started", Some(why), None)
            .map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(%run_id, %error, "rollback start audit failed");
    }

    let Stored {
        experiment,
        written,
    } = match prepared {
        Ok(stored) => stored,
        Err(error) => return trapped(ingest, run_id, &error, &error).await,
    };
    // The rollbacks only: a step of the method does not run here.
    let refusal = executor
        .clear_plan(&Experiment {
            rollbacks: experiment.rollbacks.clone(),
            ..Experiment::default()
        })
        .err()
        .map(|refusal| (refusal.named_in(&written), refusal.named_in(&experiment)));
    let executor = Arc::clone(executor);
    let controls = build_controls(&experiment, &executor);
    let results = tokio::task::spawn_blocking(move || {
        tumult_core::runner::run_orphan_rollback(&experiment, &executor, &controls)
    })
    .await;
    if let Some((caller, full)) = refusal {
        return trapped(ingest, run_id, &caller, &full).await;
    }

    let (event, outcome) = match results {
        Ok(results) => {
            let failures: Vec<String> = results
                .iter()
                .filter(|r| r.status != tumult_core::types::ActivityStatus::Succeeded)
                .map(|r| r.name.clone())
                .collect();
            if failures.is_empty() {
                if let Err(reason) = left {
                    return still_active(ingest, run_id, &reason, &reason).await;
                }
                ("rollback_completed", OrphanOutcome::RolledBack)
            } else {
                (
                    "rollback_failed",
                    OrphanOutcome::RollbackFailed(format!(
                        "rollback activities failed: {}",
                        failures.join(", ")
                    )),
                )
            }
        }
        Err(e) => (
            "rollback_failed",
            OrphanOutcome::RollbackFailed(format!("rollback task: {e}")),
        ),
    };
    let id = run_id.to_string();
    if let Err(error) = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, event, None, None)
            .map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(%run_id, %error, "rollback outcome audit failed");
    }
    outcome
}

/// The outcome of a stored rollback that can not run, because of `error`:
/// a fault of the run may still be active, whatever kept the rollback from
/// running (the tool policy, a listed variable that is now unset, a stored
/// plan that can not be read). The caller reads `error`, and the log of the
/// service holds `full`, which may name a value.
async fn trapped(ingest: &IngestWriter, run_id: &str, error: &str, full: &str) -> OrphanOutcome {
    let cause = if error.starts_with("parse:") {
        format!("definition unparseable: {error}")
    } else {
        error.to_string()
    };
    let reason = format!("the stored rollback can not run: {cause}");
    still_active(ingest, run_id, &reason, full).await
}

/// The outcome of a recovery after which a fault of the run may still be
/// active, because of `reason`; `full` is for the log of the service. The
/// run keeps `rollback_pending`,
/// its audit trail says why, and the log of the service names what the
/// admin may do: fix the cause, then retry the rollback
/// (`tumult rollback retry`) or start the daemon again, which runs the
/// rollback of each run in `rollback_pending`.
async fn still_active(
    ingest: &IngestWriter,
    run_id: &str,
    reason: &str,
    full: &str,
) -> OrphanOutcome {
    let reason = format!("a fault may still be active: {reason}");
    tracing::error!(
        name: "run.rollback.trapped",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        { run_id = %run_id, reason = %full },
        "a fault may still be active: the recovery of the run is not complete; when the cause is \
         gone, such as a value or a step the tool policy of this server does not list ({}; {}; \
         {}), run `tumult rollback retry` with the id of the run, or restart the daemon",
        tumult_core::tool_policy::HOW_TO_ALLOW,
        tumult_core::tool_policy::HOW_TO_ALLOW_ENV,
        tumult_core::tool_policy::HOW_TO_ALLOW_SECRET_FOLDER
    );
    let id = run_id.to_string();
    let detail = reason.clone();
    if let Err(write) = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, "rollback_failed", Some(&detail), None)
            .map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(%run_id, error = %write, "rollback outcome audit failed");
    }
    OrphanOutcome::RollbackFailed(reason)
}

/// New runs use their durable snapshot. Legacy runs resolve saved variables;
/// failures retain rollback_pending instead of dispatching unresolved targets.
fn prepare_orphan(orphan: &serde_json::Value, toon: &str, sources: &ServerSources) -> Prepared {
    if !orphan["recovery_plan_json"].is_null() {
        let plan: RecoveryPlan = serde_json::from_value(orphan["recovery_plan_json"].clone())
            .map_err(|e| format!("invalid persisted recovery plan: {e}"))?;
        let policy = super::queue::taken(sources)?;
        let plan = plan.without_load();
        let (experiment, _) = plan.prepare(&policy)?;
        return Ok(Stored {
            experiment,
            written: plan.written().clone(),
        });
    }
    let vars = if orphan["params_json"].is_null() {
        HashMap::new()
    } else {
        serde_json::from_value(orphan["params_json"].clone())
            .map_err(|e| format!("invalid saved parameters: {e}"))?
    };
    let (experiment, _) = prepare_rollback(toon, &vars, sources)?;
    Ok(Stored {
        experiment,
        written: tumult_core::engine::parse_experiment(toon).map_err(|e| format!("parse: {e}"))?,
    })
}
