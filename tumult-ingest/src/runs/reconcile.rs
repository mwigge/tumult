use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize as _;
use tumult_core::runner::{ActivityExecutor, NotEnded};
use tumult_core::types::Experiment;
use tumult_lake::{rollback_status, run_state, Store};

use super::places::Places;
use super::queue::{build_controls, prepare_rollback, ServerSources};
use super::recovery_plan::RecoveryPlan;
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
    /// A person ended the run when nobody could check for processes left
    /// behind; `text` says so. `ran` is whether its rollback steps ran.
    Unchecked {
        ran: bool,
        text: String,
    },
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
        let (outcome, places) = if execution_started {
            let prepared = prepare_orphan(&orphan, &toon, sources);
            let (outcome, places) =
                recover(ingest, db_path, factory, &orphan, prepared, Asked::AStart).await;
            (outcome, Some(places))
        } else {
            (OrphanOutcome::NothingExecuted, None)
        };
        record(
            ingest,
            &run_id,
            &outcome,
            "orphaned; rollback completed after restart",
            None,
        )
        .await;
        forget(&outcome, places).await;
    }
    Ok(count)
}

/// Remove the folders at `places` once their run is over. A run that waits
/// keeps them for its next look.
async fn forget(outcome: &OrphanOutcome, places: Option<Places>) {
    match (outcome, places) {
        (OrphanOutcome::RollbackFailed(_), _) | (_, None) => {}
        (_, Some(places)) => places.forget().await,
    }
}

/// Who asked for a recovery.
#[derive(Clone, Copy)]
enum Asked<'a> {
    /// A start of the daemon: nobody looks at what it can not tell.
    AStart,
    /// A person, by the name of the sign-in, when there is one.
    APerson(Option<&'a str>),
}

impl Asked<'_> {
    fn why(self) -> &'static str {
        match self {
            Self::AStart => "orphan recovery",
            Self::APerson(_) => "retry by an admin",
        }
    }
}

/// The name of a person who asked, for a text.
fn named(actor: Option<&str>) -> &str {
    actor.unwrap_or("a person without a sign-in")
}

/// Bring the run `orphan` to its end ([`tumult_core::runner::settle`]): end
/// what it left on this host and run its rollback, unless its method never
/// started and it asks for none then.
///
/// When nothing tells whether a process of the run is left, a start of the
/// daemon leaves the run pending. A person who asks ends it: the run and
/// its audit then say what nobody checked, and who asked.
async fn recover(
    ingest: &IngestWriter,
    db_path: &Path,
    factory: &ExecutorFactory,
    orphan: &serde_json::Value,
    prepared: Prepared,
    asked: Asked<'_>,
) -> (OrphanOutcome, Places) {
    // A step gets a value of the server only where its own argument or env
    // value names it, so the executor adds no variable.
    let executor = factory(HashMap::new());
    let ran = !injected_nothing(
        &prepared,
        db_path,
        orphan["id"].as_str().unwrap_or_default(),
    );
    let places = Places::of(orphan, Arc::clone(&executor));
    let outcome = recovered(ingest, orphan, prepared, asked, (&places, &executor, ran)).await;
    if matches!(outcome, OrphanOutcome::RollbackFailed(_)) {
        places.keep_open(ingest, orphan).await;
    }
    (outcome, places)
}

/// [`recover`] at the `places` of the run, with the `executor` of its
/// rollback, which is due when the method `ran`.
async fn recovered(
    ingest: &IngestWriter,
    orphan: &serde_json::Value,
    prepared: Prepared,
    asked: Asked<'_>,
    (places, executor, ran): (&Places, &Arc<dyn ActivityExecutor>, bool),
) -> OrphanOutcome {
    let run_id = orphan["id"].as_str().unwrap_or_default();
    let stored = places.store(ingest, orphan).await;
    let undo = if ran {
        audit(ingest, run_id, "rollback_started", Some(asked.why()), None).await;
        if let Ok(stored) = &prepared {
            note_changed_tools(ingest, run_id, &stored.experiment, executor).await;
        }
        Undo::of(prepared, executor)
    } else {
        Undo::default()
    };
    // The sessions of the run end also when its rollback can not run.
    let settled = places.clone().settle(undo.steps).await;
    if let Some((caller, full)) = undo.kept_back {
        return trapped(ingest, run_id, &caller, &full).await;
    }
    let settled = match settled {
        Ok(settled) => settled,
        Err(reason) => return failed(ingest, run_id, reason).await,
    };
    let failures: Vec<&str> = settled
        .rollbacks
        .iter()
        .filter(|r| r.status != tumult_core::types::ActivityStatus::Succeeded)
        .map(|r| r.name.as_str())
        .collect();
    if !failures.is_empty() {
        let reason = format!("rollback activities failed: {}", failures.join(", "));
        return failed(ingest, run_id, reason).await;
    }
    if let Err(full) = stored {
        let reason = "the service could not store where to look for the processes of this recovery";
        return still_active(ingest, run_id, reason, &full).await;
    }
    match (settled.left, asked) {
        (None, _) if ran => {
            audit(ingest, run_id, "rollback_completed", None, None).await;
            OrphanOutcome::RolledBack
        }
        (None, _) => OrphanOutcome::NothingExecuted,
        (Some(NotEnded::Unknown(_)), Asked::APerson(name)) => {
            let text = unchecked(ran, named(name));
            if ran {
                audit(ingest, run_id, "rollback_completed", Some(&text), name).await;
            }
            OrphanOutcome::Unchecked { ran, text }
        }
        (Some(NotEnded::StillRuns(reason) | NotEnded::Unknown(reason)), _) => {
            still_active(ingest, run_id, &reason, &reason).await
        }
    }
}

/// The outcome of a rollback that ran and failed with `reason`.
async fn failed(ingest: &IngestWriter, run_id: &str, reason: String) -> OrphanOutcome {
    audit(ingest, run_id, "rollback_failed", None, None).await;
    OrphanOutcome::RollbackFailed(reason)
}

/// Runs the rollback steps of a run once.
type Steps = Box<dyn FnMut() -> Vec<tumult_core::types::ActivityResult> + Send>;

/// The rollback of an orphaned run.
#[derive(Default)]
struct Undo {
    steps: Option<Steps>,
    /// Why it can not run, or not as a whole: for a caller, and in full. A
    /// step that the tool policy refuses does not keep the others from their
    /// undo.
    kept_back: Option<(String, String)>,
}

impl Undo {
    fn of(prepared: Prepared, executor: &Arc<dyn ActivityExecutor>) -> Self {
        let Stored {
            experiment,
            written,
        } = match prepared {
            Ok(stored) => stored,
            Err(error) => {
                return Self {
                    steps: None,
                    kept_back: Some((error.clone(), error)),
                }
            }
        };
        // The rollbacks only: a step of the method does not run here.
        let kept_back = executor
            .clear_plan(&Experiment {
                rollbacks: experiment.rollbacks.clone(),
                ..Experiment::default()
            })
            .err()
            .map(|refusal| (refusal.named_in(&written), refusal.named_in(&experiment)));
        let executor = Arc::clone(executor);
        let controls = build_controls(&experiment, &executor);
        Self {
            steps: Some(Box::new(move || {
                tumult_core::runner::run_orphan_rollback(&experiment, &executor, &controls)
            })),
            kept_back,
        }
    }
}

/// What a run says that a person ended when nobody could check for
/// processes left behind.
fn unchecked(ran: bool, who: &str) -> String {
    let steps = if ran {
        "the rollback steps ran"
    } else {
        "no step of the method started, so no rollback step ran"
    };
    format!(
        "{steps}, on a retry by {who}; nobody could check for processes left behind on the host"
    )
}

/// Append `event` to the audit of the run. A failure is logged: it never
/// keeps a recovery from its work.
async fn audit(
    ingest: &IngestWriter,
    run_id: &str,
    event: &'static str,
    detail: Option<&str>,
    actor: Option<&str>,
) {
    let id = run_id.to_string();
    let detail = detail.map(str::to_string);
    let actor = actor.map(str::to_string);
    if let Err(error) = exec_write(ingest, move |writer| {
        writer
            .insert_run_audit(&id, event, detail.as_deref(), actor.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(%run_id, %event, %error, "rollback audit failed");
    }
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
/// how a rollback that ran came about, and `actor` who ended the run.
async fn record(
    ingest: &IngestWriter,
    run_id: &str,
    outcome: &OrphanOutcome,
    completed: &'static str,
    actor: Option<&str>,
) {
    let (state, status, error) = match outcome {
        OrphanOutcome::RollbackFailed(error) => (
            run_state::ROLLBACK_PENDING,
            rollback_status::FAILED,
            error.as_str(),
        ),
        OrphanOutcome::RolledBack => (run_state::ABORTED, rollback_status::COMPLETED, completed),
        OrphanOutcome::Unchecked { ran: true, text } => (
            run_state::ABORTED,
            rollback_status::COMPLETED,
            text.as_str(),
        ),
        OrphanOutcome::Unchecked { ran: false, text } => (
            run_state::ABORTED,
            rollback_status::NOT_NEEDED,
            text.as_str(),
        ),
        OrphanOutcome::NothingExecuted => (
            run_state::ABORTED,
            rollback_status::NOT_NEEDED,
            "orphaned before execution",
        ),
    };
    finish(ingest, run_id, state, status, error, actor).await;
}

/// End the run `run_id`, or leave it pending, in `state` with the rollback
/// `status` and `error`. A failed write is logged: the run keeps its state,
/// so the next start tries again.
async fn finish(
    ingest: &IngestWriter,
    run_id: &str,
    state: &'static str,
    status: &'static str,
    error: &str,
    actor: Option<&str>,
) {
    let id = run_id.to_string();
    let error = error.to_string();
    let actor = actor.map(str::to_string);
    if let Err(e) = exec_write(ingest, move |writer| {
        writer
            .finish_run_by(
                &id,
                state,
                None,
                Some(status),
                Some(&error),
                actor.as_deref(),
            )
            .map_err(|e| e.to_string())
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
    /// As `Completed`, but nobody could check for processes left behind.
    /// The text says so, and who asked; the run and its audit hold it too.
    Unchecked(String),
    /// The rollback can still not run to its end, and the person who asked
    /// closed the run. The text says who, and what may still be active.
    Closed(String),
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
/// `actor`, whose request is in the audit trail of the run. With `close`,
/// a run whose rollback can still not run to its end is ended as it is: no
/// run waits for good.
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
    close: bool,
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
    let (outcome, places) = recover(
        ingest,
        db_path,
        factory,
        &run,
        prepared,
        Asked::APerson(actor),
    )
    .await;
    if let (OrphanOutcome::RollbackFailed(reason), true) = (&outcome, close) {
        let text = format!(
            "closed by {} with its rollback not complete: {reason}",
            named(actor)
        );
        audit(ingest, run_id, "rollback_closed", Some(&text), actor).await;
        finish(
            ingest,
            run_id,
            run_state::ABORTED,
            rollback_status::FAILED,
            &text,
            actor,
        )
        .await;
        places.forget().await;
        return Ok(RetriedRollback::Closed(text));
    }
    record(
        ingest,
        run_id,
        &outcome,
        "rollback completed on a retry by an admin",
        actor,
    )
    .await;
    forget(&outcome, Some(places)).await;
    Ok(match outcome {
        OrphanOutcome::RolledBack | OrphanOutcome::NothingExecuted => RetriedRollback::Completed,
        OrphanOutcome::Unchecked { text, .. } => RetriedRollback::Unchecked(text),
        OrphanOutcome::RollbackFailed(_) => RetriedRollback::StillPending,
    })
}

/// A rollback of a run of an earlier process runs with the tools of now: a
/// fault may be active, so a changed tool does not hold it. Write each tool
/// that is not the one the run was approved with to its audit trail.
async fn note_changed_tools(
    ingest: &IngestWriter,
    run_id: &str,
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
) {
    // A method step that the tool policy refuses by now does not run.
    let rollback = Experiment {
        rollbacks: experiment.rollbacks.clone(),
        ..Experiment::default()
    };
    // Without its tools the rollback is refused, and says why itself.
    let Ok(now) = executor.tools_of(&rollback) else {
        return;
    };
    let id = run_id.to_string();
    let written = exec_write(ingest, move |writer| {
        writer
            .note_tools_of_rollback(&id, &now)
            .map_err(|e| e.to_string())
    });
    if let Err(error) = written.await {
        tracing::error!(%run_id, %error, "rollback tools audit failed");
    }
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
    audit(ingest, run_id, "rollback_failed", Some(&reason), None).await;
    OrphanOutcome::RollbackFailed(reason)
}

/// New runs use their durable snapshot. Legacy runs resolve saved variables;
/// failures retain rollback_pending instead of dispatching unresolved targets.
fn prepare_orphan(orphan: &serde_json::Value, toon: &str, sources: &ServerSources) -> Prepared {
    if !super::places::holds_no_plan(&orphan["recovery_plan_json"]) {
        let plan = plan_of(orphan["recovery_plan_json"].clone())?;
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
    let written = tumult_core::engine::parse_for_recovery(toon, !vars.is_empty())
        .map_err(|e| format!("parse: {e}"))?;
    let (experiment, _) = prepare_rollback(written.clone(), &vars, sources)?;
    Ok(Stored {
        experiment,
        written,
    })
}

/// The recovery plan `stored` of a run. One without traces is of 3.1.1 or
/// earlier, and its steps got the values that version made of the plan.
fn plan_of(mut stored: serde_json::Value) -> Result<RecoveryPlan, String> {
    let read = |stored: &serde_json::Value| {
        RecoveryPlan::deserialize(stored)
            .map_err(|e| format!("invalid persisted recovery plan: {e}"))
    };
    let plan = read(&stored)?;
    if stored.get("traces").is_some() || !plan.is_filled() {
        return Ok(plan);
    }
    let definition = stored["definition"].take();
    stored["definition"] = tumult_core::toon::after_the_fill::<Experiment>(definition);
    read(&stored)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::prepare_orphan;
    use crate::runs::no_server_sources;

    /// The arguments of the rollback that is prepared for `orphan`.
    fn arguments_of(orphan: &Value) -> Value {
        let toon = orphan["definition_toon"].as_str().unwrap_or_default();
        let prepared = prepare_orphan(orphan, toon, &no_server_sources()).unwrap();
        serde_json::to_value(&prepared.experiment.rollbacks[0]).unwrap()["provider"]["arguments"]
            .take()
    }

    /// A plan whose undo has `text` as an argument; `values` stands before its
    /// steps.
    fn definition(text: &str, values: &str) -> String {
        let step = |name: &str, text: &str| {
            format!(
                "  - name: {name}\n    activity_type: action\n    provider:\n      type: native\n      \
                 plugin: tumult-hold\n      function: noop\n      arguments:\n        text: {text}\n"
            )
        };
        let (method, undo) = (step("do", "x"), step("undo", text));
        format!("title: t\n{values}method[1]:\n{method}rollbacks[1]:\n{undo}")
    }

    const WITH_VALUES: &str = "configuration:\n  zone:\n    type: inline\n    value: a\n";

    /// The method ran with the values of 3.1.1, so its undo gets them too. A
    /// run with values to fill in made a text of a very large number.
    #[test]
    fn a_run_of_3_1_1_without_a_stored_plan_is_undone_with_the_values_it_ran_with() {
        let large = json!("100000000000000000000");
        for (text, values, value) in [
            ("1.", "", json!(1)),
            ("on\t", "", json!("on")),
            ("plain", "", json!("plain")),
            ("1e20", "", json!(1e20)),
            ("1e20", WITH_VALUES, large.clone()),
        ] {
            let orphan = json!({"definition_toon": definition(text, values)});

            assert_eq!(arguments_of(&orphan), json!({ "text": value }), "{text:?}");
        }
        let given = json!({
            "definition_toon": definition("1e20", ""),
            "params_json": {"zone": "a"},
        });
        assert_eq!(arguments_of(&given), json!({ "text": large }));
    }

    #[test]
    fn a_stored_plan_of_3_1_1_is_undone_with_the_values_it_ran_with() {
        let written = definition("other", "");
        let experiment = tumult_core::engine::parse_experiment(&written).unwrap();
        let mut plan = json!({
            "definition": experiment,
            "vars": {"zone": "a"},
            // The digest of a configuration with no values.
            "config_hash": "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a",
        });
        plan["definition"]["rollbacks"][0]["provider"]["arguments"]["text"] = json!(1e20);
        let of = |plan: &Value| arguments_of(&json!({ "recovery_plan_json": plan }));
        let mut no_values = plan.clone();
        no_values["vars"] = json!({});
        let mut of_now = plan.clone();
        of_now["traces"] = Value::Null;

        assert_eq!(of(&plan), json!({"text": "100000000000000000000"}));
        assert_eq!(of(&no_values), json!({"text": 1e20}), "nothing to fill in");
        assert_eq!(of(&of_now), json!({"text": 1e20}), "a plan of this version");
    }
}
