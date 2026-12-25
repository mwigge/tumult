//! GameDay campaigns: the supervisor that advances each active campaign
//! through its experiments as sequential child runs (schema v12).
//!
//! A campaign is a parent run whose registry row has `kind = 'gameday'`
//! (`runs.gameday_id IS NULL`); its children are ordinary runs linked via
//! `runs.gameday_id`. Every tick, each active campaign either enqueues its
//! next experiment — through the normal run path, so a gated experiment
//! parks the campaign at an approval — or, when every child is terminal,
//! takes the campaign outcome: `failed` when any child failed or orphaned,
//! else `passed` when the fraction of passed children meets the
//! campaign's `scoring.pass_threshold` (default 0.75), else `deviated`.
//!
//! Shared k6 load and the aggregate `GameDayJournal` remain deferred —
//! campaigns here are the sequential child-run model only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tumult_lake::{rollback_status, run_state, Reader, Store};

use crate::execution_policy::judge_execution;
use crate::runs::{prepare_run, EnqueueError, RunQueue, RunRequest};
use crate::IngestWriter;

/// The supervisor's tick interval from `TUMULTD_GAMEDAY_TICK_S` (default
/// 15s, minimum 1s); invalid values fall back to the default.
#[must_use]
pub fn tick_from_env() -> Duration {
    crate::daemon_task::tick_from_env("TUMULTD_GAMEDAY_TICK_S", Duration::from_secs(15))
}

/// Spawn the campaign supervisor (same shutdown contract as the other
/// daemon background tasks).
pub fn spawn_gameday_supervisor(
    db_path: PathBuf,
    ingest: IngestWriter,
    runs: RunQueue,
    tick: Duration,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    crate::daemon_task::spawn_ticker("gameday supervisor", tick, shutdown, move || {
        let db_path = db_path.clone();
        let ingest = ingest.clone();
        let runs = runs.clone();
        async move {
            crate::daemon_metrics::supervisor_tick();
            advance_campaigns(&db_path, &ingest, &runs)
                .await
                .map(|_| ())
        }
    })
}

/// One supervisor tick: advance every active campaign. Returns the number
/// of child runs enqueued.
pub async fn advance_campaigns(
    db_path: &Path,
    ingest: &IngestWriter,
    runs: &RunQueue,
) -> Result<usize, String> {
    let parents = Store::at(db_path)
        .read_only()
        .map_err(|e| e.to_string())?
        .query_json_rows(
            "SELECT r.*, g.definition_toon AS gameday_definition FROM runs r \
             JOIN run_registry g ON g.id = r.registry_id \
             WHERE g.kind = 'gameday' AND r.gameday_id IS NULL \
               AND r.state IN ('queued', 'running')",
        )
        .map_err(|e| e.to_string())?;
    crate::daemon_metrics::set_active_campaigns(parents.len() as u64);
    let mut enqueued = 0usize;
    for parent in &parents {
        match advance_one(db_path, ingest, runs, parent).await {
            Ok(n) => enqueued += n,
            Err(e) => tracing::warn!(run = %parent["id"], error = %e, "campaign advance failed"),
        }
    }
    Ok(enqueued)
}

/// Advance one campaign: finish it when every step is terminal, wait while
/// the current child is active, otherwise enqueue the next step.
async fn advance_one(
    db_path: &Path,
    ingest: &IngestWriter,
    runs: &RunQueue,
    parent: &Value,
) -> Result<usize, String> {
    let parent_id = parent["id"].as_str().unwrap_or_default().to_string();
    let env = parent["params_json"]["env"]
        .as_str()
        .unwrap_or("dev")
        .to_string();
    let env_stated =
        parent["params_json"]["env"].is_string() && parent["params_json"]["env_stated"] != false;
    let envelope: Value =
        serde_json::from_str(parent["gameday_definition"].as_str().unwrap_or("{}"))
            .map_err(|e| e.to_string())?;
    let steps = envelope["experiments"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let pass_threshold = envelope["scoring"]["pass_threshold"]
        .as_f64()
        .unwrap_or(0.75);
    let reader = Store::at(db_path).read_only().map_err(|e| e.to_string())?;
    let children = reader
        .query_json_rows_bound(
            "SELECT * FROM runs WHERE gameday_id = ? ORDER BY queued_at_ns",
            &[parent_id.as_str()],
        )
        .map_err(|e| e.to_string())?;

    if children.len() >= steps.len() {
        if children.iter().all(is_terminal) {
            let outcome = campaign_outcome(&children, pass_threshold);
            finish_parent(ingest, &parent_id, outcome).await?;
        }
        return Ok(0);
    }
    if children.last().is_some_and(|c| !is_terminal(c)) {
        return Ok(0); // current step still executing (or parked for approval)
    }
    if children.is_empty() {
        if let Err(reason) = check_every_step(&reader, runs, &steps, &env) {
            fail_parent(ingest, &parent_id, reason).await?;
            return Ok(0);
        }
    }

    // Enqueue the next step through the normal run path.
    let registry_id = steps[children.len()]["registry_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let def = reader
        .registry_definition(&registry_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("campaign step registry row {registry_id} missing"))?;
    let actor = reader
        .run_audit_trail(&parent_id)
        .map_err(|e| e.to_string())?
        .iter()
        .find(|event| event["event"] == "enqueued")
        .and_then(|event| event["actor"].as_str())
        .map(str::to_string);
    let require_binding =
        crate::execution_policy::actor_requires_binding(db_path, actor.as_deref(), &env)?;
    let (experiment, injected) =
        prepare_run(&def.definition_toon, &HashMap::new(), &runs.sources()).map_err(|_| {
            "campaign definition failed to resolve; check definition and configured sources"
                .to_string()
        })?;
    let judged = judge_execution(
        db_path,
        &experiment,
        &injected,
        &env,
        None,
        require_binding,
        runs.own_environment().as_deref(),
    )?;
    let request = RunRequest {
        registry_id: def.id,
        definition_toon: def.definition_toon,
        vars: HashMap::new(),
        env,
        env_stated,
        target: None,
    };
    let expected_hash = crate::execution_policy::execution_hash(&experiment, &injected)?;
    // An agent started the campaign: its faults wait for a person.
    let by_an_agent = parent["params_json"]["by_an_agent"] == true;
    let child_id = match if judged.starts_alone(by_an_agent).is_some() {
        runs.enqueue_checked(request, actor, Some(expected_hash))
            .await
    } else {
        runs.request_gated_checked(request, judged.tier, actor, Some(expected_hash))
            .await
    } {
        Ok(id) => id,
        Err(EnqueueError::Full) => {
            tracing::warn!(parent = %parent_id, "run queue full; campaign step retries next tick");
            return Ok(0);
        }
        Err(EnqueueError::Store(e) | EnqueueError::Refused(e)) => return Err(e),
    };

    // Link the child and mark the parent running.
    let parent_state = parent["state"].as_str().unwrap_or_default().to_string();
    let parent_for_write = parent_id.clone();
    let child_for_write = child_id.clone();
    ingest
        .write(crate::Batch::Exec(Box::new(move |writer| {
            writer
                .set_run_gameday(&child_for_write, &parent_for_write)
                .map_err(|e| e.to_string())?;
            if parent_state == "queued" {
                writer
                    .set_run_state_with(
                        &parent_for_write,
                        "running",
                        Some("campaign_started"),
                        None,
                        None,
                    )
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })))
        .await
        .map_err(|e| e.to_string())?;
    Ok(1)
}

/// The check of every experiment of a campaign, as each run of them gets
/// it, before the first one starts. The error names the experiment that
/// fails it.
fn check_every_step(
    reader: &Reader,
    runs: &RunQueue,
    steps: &[Value],
    env: &str,
) -> Result<(), String> {
    for step in steps {
        let registry_id = step["registry_id"].as_str().unwrap_or_default();
        let def = reader
            .registry_definition(registry_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("campaign step registry row {registry_id} missing"))?;
        runs.check_definition(&def.definition_toon, &HashMap::new(), Some(env))
            .map_err(|e| format!("experiment '{}' ({registry_id}): {e}", def.name))?;
    }
    Ok(())
}

/// Fail a campaign that did not start, with `reason`.
async fn fail_parent(ingest: &IngestWriter, parent_id: &str, reason: String) -> Result<(), String> {
    let id = parent_id.to_string();
    ingest
        .write(crate::Batch::Exec(Box::new(move |writer| {
            writer.fail_run(&id, &reason).map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| e.to_string())
}

/// Whether a child run is done (any terminal state counts — the campaign
/// moves on from aborted/rejected/expired steps too).
fn is_terminal(run: &Value) -> bool {
    run["state"]
        .as_str()
        .is_some_and(|s| run_state::TERMINAL.contains(&s))
}

/// The campaign outcome of its `children`, by the rule of
/// [`run_state::campaign_outcome`].
fn campaign_outcome(children: &[Value], pass_threshold: f64) -> &'static str {
    let states: Vec<&str> = children
        .iter()
        .map(|c| c["state"].as_str().unwrap_or_default())
        .collect();
    run_state::campaign_outcome(&states, pass_threshold)
}

/// Finish the parent run with the campaign outcome.
async fn finish_parent(
    ingest: &IngestWriter,
    parent_id: &str,
    outcome: &str,
) -> Result<(), String> {
    let id = parent_id.to_string();
    let outcome = outcome.to_string();
    ingest
        .write(crate::Batch::Exec(Box::new(move |writer| {
            writer
                .finish_run(&id, &outcome, None, Some(rollback_status::NOT_NEEDED), None)
                .map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| e.to_string())
}
