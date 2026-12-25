//! Recurring runs: the schedule scheduler (schema v10 `run_schedules`).
//!
//! A tokio interval task mirrors the daemon's report/lake schedulers: every
//! tick fires each due, enabled schedule through the **normal run path** —
//! the same parse/resolve/validate pipeline, tier classification and
//! approval gating as `POST /api/runs` — so a scheduled production run still
//! parks for approval. Fired runs retain the authenticated schedule author;
//! fire bookkeeping (last run, next fire) rides the
//! daemon's single-writer channel.
//!
//! Missed-fire policy: each fire advances `next_run_at_ns` to
//! `now + interval`, so a daemon that was down fires a schedule exactly once
//! on its first tick back — missed fires collapse, they never pile up. A
//! full run queue skips the fire (retried next tick); a broken definition
//! advances the schedule anyway (no error loop every tick).
//!
//! A fire is held when an SLO the run names is in freeze and the policy of
//! that SLO sets `freeze_holds`: no run starts, the schedule moves to its
//! next fire, and the event `schedule.run.held` names the SLO and its error
//! budget left.
//!
//! A fire whose plan the daemon could not run now, as the tool policy refuses
//! a step or a program is missing, makes a run that has failed already, with
//! each step and its rule as its error. No one is asked to approve it, and no
//! step starts. The event `schedule.run.refused` says the same.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tumult_core::slo::named_slos;
use tumult_core::types::Experiment;
use tumult_lake::{ScheduleRow, Store};

use crate::execution_policy::judge_execution;
use crate::runs::{held_by, prepare_run, Held, RunQueue, RunRequest, ServerSources};
use crate::{Batch, IngestWriter};

fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

/// The scheduler's tick interval from `TUMULTD_SCHEDULE_TICK_S` (default
/// 30s, minimum 1s); invalid values fall back to the default.
#[must_use]
pub fn tick_from_env() -> Duration {
    crate::daemon_task::tick_from_env("TUMULTD_SCHEDULE_TICK_S", Duration::from_secs(30))
}

/// Spawn the schedule scheduler: fires due schedules every `tick` until
/// `shutdown` is cancelled. The task holds an `IngestWriter` clone, so the
/// daemon must cancel the token and await the returned handle before
/// draining the writer channel (same contract as the lake scheduler).
pub fn spawn_schedule_scheduler(
    db_path: PathBuf,
    ingest: IngestWriter,
    runs: RunQueue,
    tick: Duration,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    crate::daemon_task::spawn_ticker("schedule scheduler", tick, shutdown, move || {
        let db_path = db_path.clone();
        let ingest = ingest.clone();
        let runs = runs.clone();
        async move {
            crate::daemon_metrics::supervisor_tick();
            fire_due_schedules(&db_path, &ingest, &runs)
                .await
                .map(|_| ())
        }
    })
}

/// One scheduler tick: fire every due enabled schedule. Returns the number
/// of schedules fired. A failure to *read* the store aborts the tick;
/// per-schedule failures are logged and isolated to that schedule.
pub async fn fire_due_schedules(
    db_path: &Path,
    ingest: &IngestWriter,
    runs: &RunQueue,
) -> Result<usize, String> {
    let now = now_ns();
    let due = Store::at(db_path)
        .read_only()
        .map_err(|e| e.to_string())?
        .due_schedules(now)
        .map_err(|e| e.to_string())?;
    let mut fired = 0usize;
    for schedule in due {
        let fire = fire_one(db_path, runs, &schedule).await;
        if matches!(fire, Fire::NotStarted) && !schedule_broken(db_path, &schedule, &runs.sources())
        {
            // Queue full (or a transient store error): leave next_run_at_ns
            // alone so the fire is retried next tick.
            continue;
        }
        // Fired, held by an SLO in freeze, waiting still, or a broken definition (advanced
        // anyway, so a bad schedule does not error every tick — fire
        // attempts resume once the operator fixes the definition). A crash
        // between fire and advance refires on the next tick: at-least-once,
        // like the run queue itself.
        let fired_run = match fire {
            Fire::Started(run_id) => Some(run_id),
            Fire::Held | Fire::Waits | Fire::NotStarted => None,
        };
        fired += usize::from(fired_run.is_some());
        if fired_run.is_some() {
            crate::daemon_metrics::schedule_fired();
        }
        let id = schedule.id.clone();
        let next = now + schedule.interval_s.max(1) * 1_000_000_000;
        ingest
            .write(Batch::Exec(Box::new(move |writer| {
                match fired_run {
                    Some(run_id) => writer.schedule_fired(&id, &run_id, now, next),
                    None => writer.schedule_moved_on(&id, next),
                }
                .map_err(|e| e.to_string())
            })))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(fired)
}

/// Whether the schedule's definition fails to resolve — checked cheaply
/// after a failed fire to distinguish "broken" from "queue full".
fn schedule_broken(db_path: &Path, schedule: &ScheduleRow, sources: &ServerSources) -> bool {
    let Ok(reader) = Store::at(db_path).read_only() else {
        return false;
    };
    let Ok(Some(def)) = reader.registry_definition(&schedule.registry_id) else {
        return true;
    };
    let vars = parse_vars(schedule);
    prepare_run(&def.definition_toon, &vars, sources).is_err()
}

fn parse_vars(schedule: &ScheduleRow) -> HashMap<String, String> {
    schedule
        .vars_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

/// What a fire of a schedule did.
enum Fire {
    /// A run was enqueued, parked for approval, or failed at once as the
    /// daemon could not run its plan: its id.
    Started(String),
    /// Held: an SLO the run names is in freeze and its policy holds a
    /// scheduled run.
    Held,
    /// Nothing new: the run of an earlier fire still waits for an approval.
    Waits,
    /// Nothing was enqueued: a broken definition, a full queue or an error.
    NotStarted,
}

/// Fire one schedule: classify its definition into a risk tier exactly like
/// `POST /api/runs` and enqueue (T0) or park for approval (T1–T3), unless an
/// SLO it names holds it.
async fn fire_one(db_path: &Path, runs: &RunQueue, schedule: &ScheduleRow) -> Fire {
    match still_waits(db_path, schedule) {
        Ok(false) => {}
        Ok(true) => {
            tracing::info!(
                name: "schedule.run.waits",
                {
                    schedule.id = %schedule.id,
                    resilience.run.id = schedule.last_run_id.as_deref(),
                },
                "a schedule asks for no second run while its last one waits for an approval"
            );
            return Fire::Waits;
        }
        Err(error) => {
            tracing::warn!(schedule = %schedule.id, %error, "the last run of a schedule could not be read; retrying next tick");
            return Fire::NotStarted;
        }
    }
    let definition = match Store::at(db_path).read_only() {
        Ok(reader) => match reader.registry_definition(&schedule.registry_id) {
            Ok(Some(def)) => def,
            Ok(None) => {
                tracing::warn!(schedule = %schedule.id, registry_id = %schedule.registry_id, "scheduled definition no longer registered");
                return Fire::NotStarted;
            }
            Err(e) => {
                tracing::warn!(schedule = %schedule.id, error = %e, "schedule registry read failed");
                return Fire::NotStarted;
            }
        },
        Err(e) => {
            tracing::warn!(schedule = %schedule.id, error = %e, "schedule store open failed");
            return Fire::NotStarted;
        }
    };
    let actor = schedule.created_by.clone();
    let require_binding = match crate::execution_policy::actor_requires_binding(
        db_path,
        actor.as_deref(),
        schedule.environment(),
    ) {
        Ok(required) => required,
        Err(error) => {
            tracing::warn!(schedule = %schedule.id, %error, "scheduled execution owner rejected");
            return Fire::NotStarted;
        }
    };
    let request = RunRequest {
        registry_id: definition.id,
        definition_toon: definition.definition_toon,
        vars: parse_vars(schedule),
        env: schedule.environment().to_string(),
        env_stated: !schedule.env.is_empty(),
        target: schedule.target.clone(),
    };
    let (experiment, injected) = match prepare_run(
        &request.definition_toon,
        &request.vars,
        &runs.sources(),
    ) {
        Ok(prepared) => prepared,
        Err(_) => {
            // Resolved parser/validation errors can quote credential values.
            tracing::warn!(schedule = %schedule.id, "scheduled definition failed to resolve; check definition and configured sources");
            return Fire::NotStarted;
        }
    };
    match held(db_path, &experiment) {
        Ok(None) => {}
        Ok(Some(held)) => {
            tracing::warn!(
                name: "schedule.run.held",
                {
                    schedule.id = %schedule.id,
                    slo.id = %held.slo_id,
                    slo.budget_left = held.advice.budget_left,
                    slo.burn_rate = held.advice.burn_rate,
                },
                "a scheduled run is held: an SLO it names is in freeze and its policy holds such runs"
            );
            return Fire::Held;
        }
        Err(error) => {
            tracing::warn!(schedule = %schedule.id, %error, "schedule hold check failed; retrying next tick");
            return Fire::NotStarted;
        }
    }
    // The plan was judged when the schedule was made; the policy of the
    // operator may have changed since.
    if let Err(reason) =
        runs.judge_stored(&request.definition_toon, &request.vars, Some(&request.env))
    {
        tracing::warn!(
            name: "schedule.run.refused",
            { schedule.id = %schedule.id, error.message = %reason },
            "a scheduled run is refused: the daemon can not run its plan"
        );
        return match runs
            .record_refused(request, actor, (&experiment, &injected), reason)
            .await
        {
            Ok(run_id) => Fire::Started(run_id),
            Err(error) => {
                tracing::warn!(schedule = %schedule.id, %error, "the refused run could not be stored; retrying next tick");
                Fire::NotStarted
            }
        };
    }
    let judged = match judge_execution(
        db_path,
        &experiment,
        &injected,
        schedule.environment(),
        schedule.target.as_deref(),
        require_binding,
        runs.own_environment().as_deref(),
    ) {
        Ok(judged) => judged,
        Err(e) => {
            tracing::warn!(schedule = %schedule.id, error = %e, "scheduled execution binding rejected");
            return Fire::NotStarted;
        }
    };
    let expected_hash = match crate::execution_policy::execution_hash(&experiment, &injected) {
        Ok(hash) => hash,
        Err(error) => {
            tracing::warn!(%error, "schedule fingerprint failed");
            return Fire::NotStarted;
        }
    };
    let outcome = if judged.starts_alone(false).is_some() {
        runs.enqueue_checked(request, actor, Some(expected_hash))
            .await
    } else {
        runs.request_gated_checked(request, judged.tier, actor, Some(expected_hash))
            .await
    };
    match outcome {
        Ok(run_id) => Fire::Started(run_id),
        Err(e) => {
            let reason = match e {
                crate::runs::EnqueueError::Full => "run queue full; retrying next tick".to_string(),
                crate::runs::EnqueueError::Store(e) | crate::runs::EnqueueError::Refused(e) => e,
            };
            tracing::warn!(schedule = %schedule.id, error = %reason, "scheduled fire rejected");
            Fire::NotStarted
        }
    }
}

/// Whether the last run of `schedule` waits for an approval.
fn still_waits(db_path: &Path, schedule: &ScheduleRow) -> Result<bool, String> {
    let Some(run_id) = &schedule.last_run_id else {
        return Ok(false);
    };
    let reader = Store::at(db_path).read_only().map_err(|e| e.to_string())?;
    let run = reader.run_get(run_id).map_err(|e| e.to_string())?;
    Ok(run.is_some_and(|run| run["state"] == tumult_lake::run_state::PENDING_APPROVAL))
}

/// Why the scheduled run of `experiment` is held now, read from the lake at
/// `db_path` ([`held_by`]). The lake is opened only when an objective names
/// an SLO.
fn held(db_path: &Path, experiment: &Experiment) -> Result<Option<Held>, String> {
    if named_slos(&experiment.nfr).is_empty() {
        return Ok(None);
    }
    let reader = Store::at(db_path).read_only().map_err(|e| e.to_string())?;
    held_by(&reader, experiment, now_ns()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod hold_tests;
