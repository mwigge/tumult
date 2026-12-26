//! Run control: enqueue (`POST /api/runs`), e-stop (`POST /api/runs/{id}/stop`)
//! and the global halt (`POST /api/runs/stop-all`).

use crate::error::ApiError;
use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_ingest::{EnqueueError, RunRequest, StopError};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::run_state;

use crate::auth::Principal;
use crate::error::{bad_request, forbidden, not_found, unavailable};
use crate::sql_util::{bound_rows, internal, with_reader};
use crate::ApiState;

/// JSON body: which registered definition to run, plus template variables
/// and the approval-relevant execution context (`env` defaults to `"dev"`).
#[derive(Debug, Deserialize)]
pub struct CreateRunRequest {
    registry_id: String,
    #[serde(default)]
    vars: HashMap<String, String>,
    #[serde(default)]
    env: crate::asked_env::AskedEnv,
    #[serde(default)]
    target: Option<String>,
    execution_hash: Option<String>,
    /// The name of the request, chosen by the caller: a second one of the
    /// same user with the same name gives the first run back.
    request_key: Option<String>,
}

/// The longest name of a request, in characters.
const MAX_KEY_CHARS: usize = 128;

/// The id of the run that `principal` asks for under `key`: the same for
/// the same user and key, so a second request finds the first.
fn run_id_for(principal: &Principal, key: &str) -> Result<String, ApiError> {
    use sha2::Digest as _;
    if key.trim().is_empty() || key.chars().count() > MAX_KEY_CHARS {
        return Err(bad_request(format!(
            "request_key has 1 to {MAX_KEY_CHARS} characters"
        )));
    }
    let named = json!(["request for a run", principal.user_id, key]).to_string();
    let digest = sha2::Sha256::digest(named.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    let id = uuid::Builder::from_custom_bytes(bytes).into_uuid();
    Ok(id.to_string())
}

/// The answer to a second request of `principal` for the run `run_id`, or
/// `None` when it was not asked for yet. A key that named another request
/// is a 409 that names the first run, when `principal` may read it.
async fn already_asked(
    state: &ApiState,
    principal: &Principal,
    run_id: &str,
    req: &CreateRunRequest,
) -> Result<Option<Response>, ApiError> {
    let lookup = run_id.to_string();
    let found = with_reader(&state.db_path, move |reader| {
        let Some(run) = reader.run_get(&lookup).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let trail = reader.run_audit_trail(&lookup).map_err(|e| e.to_string())?;
        let context = trail
            .iter()
            .find(|event| event["event"] == "requested_context")
            .and_then(|event| event["detail"].as_str())
            .and_then(|detail| serde_json::from_str::<Value>(detail).ok())
            .unwrap_or_default();
        Ok(Some((run, context)))
    })
    .await?;
    let Some((run, context)) = found else {
        return Ok(None);
    };
    let vars = run["params_json"].as_object().cloned().unwrap_or_default();
    let same = run["registry_id"] == json!(req.registry_id)
        && Value::Object(vars) == json!(req.vars)
        && context["env"] == json!(req.env.name)
        && context["target"] == json!(req.target);
    if !same {
        let may_read = context["env"]
            .as_str()
            .is_some_and(|env| principal.env_allowed(env));
        let first = if may_read {
            let now = run["state"].as_str().unwrap_or_default();
            format!(", the run {run_id}, which is {now}")
        } else {
            String::new()
        };
        return Err(crate::error::conflict(format!(
            "this request_key names another request of yours{first}: choose a new one for this run"
        )));
    }
    let body = json!({"run_id": run_id, "state": run["state"], "already_asked": true});
    Ok(Some((StatusCode::OK, Json(body)).into_response()))
}

/// `POST /api/runs` — classify the definition into a risk tier (T0–T3,
/// [`tumult_ingest::approvals::classify`], ADR-013) at request time. T0, and
/// outside production a T1 or T2 run of a test that an admin allowed,
/// enqueues directly onto the daemon's bounded run queue: 202 with the run
/// id, 429 when the waiting queue is at capacity (backpressure, never
/// silent unbounded queueing). Any other run parks in `pending_approval` (202 with
/// the tier) until one person approves them, see
/// [`crate::approvals`]. The definition is re-validated here, so an invalid
/// definition now fails with 400 at request time instead of failing the run
/// at dispatch; so does one whose objective names a retired SLO, or one the
/// lake does not keep. A run that could not start, as the tool policy
/// refuses a step or a program is missing, is a 422 with each refusal, so
/// no one is asked to approve it; so is one that an agent asks for with a
/// fault that lacks what an agent has to give it
/// ([`tumult_intelligence::agent_policy`]). A GameDay is a 422: it starts on its own page. The
/// `enqueued`/`requested` audit event records the authenticated principal
/// as actor. A scoped principal may only launch into its own environments:
/// any other `env` is a 403. A `request_key` names the request: a second one
/// with it starts nothing and is a 200 with the first run.
pub async fn create(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<CreateRunRequest>,
) -> Result<Response, ApiError> {
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    // A scoped principal may only launch into its own environments (same
    // rule as the run reads); checked before anything else resolves.
    if !principal.env_allowed(&req.env) {
        return Err(forbidden(format!(
            "environment {:?} is outside the principal's scopes",
            req.env.name
        )));
    }
    let run_id = match req.request_key.as_deref() {
        Some(key) => Some(run_id_for(&principal, key)?),
        None => None,
    };
    let Some(asked) = run_id.clone() else {
        return ask(&state, queue, &principal, None, &req).await;
    };
    if let Some(answer) = already_asked(&state, &principal, &asked, &req).await? {
        return Ok(answer);
    }
    match ask(&state, queue, &principal, run_id, &req).await {
        Ok(answer) => Ok(answer),
        // The same request came at the same moment, and was first.
        Err(error) => already_asked(&state, &principal, &asked, &req)
            .await?
            .ok_or(error),
    }
}

/// Refuse the plan with the private hash `actual` when the preview token
/// `expected`, which a dry run gave, is not of it in `env` on `target`.
pub(crate) fn require_the_seen_plan(
    expected: &str,
    actual: &str,
    env: &str,
    target: Option<&str>,
) -> Result<(), ApiError> {
    let token = tumult_ingest::execution_policy::preview_token(actual, Some(env), target);
    if tumult_auth::constant_time_eq(expected, &token) {
        return Ok(());
    }
    Err(crate::error::conflict(
        "this is not the run that was seen: the execution_hash is of another plan, \
         environment or target, or the daemon restarted since; dry-run again with the \
         environment and the target of the run",
    ))
}

/// Check the run `req` of `principal` and ask the run queue for it, under
/// the id `run_id` when the request has a name.
async fn ask(
    state: &ApiState,
    queue: &tumult_ingest::RunQueue,
    principal: &Principal,
    run_id: Option<String>,
    req: &CreateRunRequest,
) -> Result<Response, ApiError> {
    let def = super::registry_or_404(
        state,
        principal,
        &req.registry_id,
        Some(&*req.env),
        req.target.as_deref(),
    )
    .await?;
    super::require_runnable(state, &def).await?;
    let (experiment, injected) = super::prepared(state, &def.definition_toon, &req.vars)
        .await?
        .map_err(bad_request)?;
    if let Some(refusal) = super::slo_refusal(state, &experiment, &def.definition_toon).await? {
        return Err(bad_request(refusal));
    }
    let mut refusals = super::refusals_of(
        state,
        &def.definition_toon,
        &req.vars,
        &experiment,
        Some(&*req.env),
    )
    .await?;
    if principal.is_an_agent() {
        let preview = super::previewed(&def.definition_toon, &req.vars)
            .await?
            .map_err(bad_request)?;
        refusals.extend(super::lacks_for_an_agent(state, preview, &experiment, &req.env).await?);
    }
    if !refusals.is_empty() {
        return Err(super::can_not_start(&refusals));
    }
    if let Some(expected) = req.execution_hash.as_deref() {
        let actual = tumult_ingest::execution_policy::execution_hash(&experiment, &injected)
            .map_err(bad_request)?;
        require_the_seen_plan(expected, &actual, &req.env, req.target.as_deref())?;
    }
    let run = super::Run {
        plan: experiment.clone(),
        injected: injected.clone(),
        env: req.env.name.clone(),
        target: req.target.clone(),
    };
    let scoped = !principal.env_scopes.is_empty();
    let (judged, _) = super::judge(state, run, scoped, principal.is_an_agent()).await?;
    let judged = judged.map_err(forbidden)?;
    let expected_hash = tumult_ingest::execution_policy::execution_hash(&experiment, &injected)
        .map_err(bad_request)?;
    let request = RunRequest {
        registry_id: def.id,
        definition_toon: def.definition_toon,
        vars: req.vars.clone(),
        env: req.env.name.clone(),
        env_stated: req.env.stated,
        target: req.target.clone(),
    };
    if judged.starts_alone(principal.is_an_agent()).is_none() {
        let tier = judged.tier;
        return match queue
            .request_gated_through(
                run_id,
                request,
                tier,
                principal.actor(),
                principal.through_agent_detail(),
                Some(expected_hash),
            )
            .await
        {
            Ok(run_id) => {
                log_the_agent(principal, &run_id);
                Ok((
                    StatusCode::ACCEPTED,
                    Json(json!({
                        "run_id": run_id,
                        "state": run_state::PENDING_APPROVAL,
                        "tier": tier.as_str(),
                    })),
                )
                    .into_response())
            }
            Err(EnqueueError::Full) => Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({"error": "run queue full; retry later"})),
            )
                .into_response()
                .into()),
            Err(EnqueueError::Store(e)) => Err(internal(e)),
            Err(EnqueueError::Refused(reason)) => Err(refused_source(&reason)),
        };
    }
    match queue
        .enqueue_through(
            run_id,
            request,
            principal.actor(),
            principal.through_agent_detail(),
            Some(expected_hash),
        )
        .await
    {
        Ok(run_id) => {
            log_the_agent(principal, &run_id);
            Ok((
                StatusCode::ACCEPTED,
                Json(json!({"run_id": run_id, "state": run_state::QUEUED})),
            )
                .into_response())
        }
        Err(EnqueueError::Full) => Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "run queue full; retry later"})),
        )
            .into_response()
            .into()),
        Err(EnqueueError::Store(e)) => Err(internal(e)),
        Err(EnqueueError::Refused(reason)) => Err(refused_source(&reason)),
    }
}

/// When the user asked for the run through an agent, with a token for MCP,
/// the daemon writes its own audit line: the user, the id of the token and
/// the client name the caller stated. The trail of the run keeps the same
/// name, marked as stated, in the transaction of the run. The user is the
/// requester, as for any request of theirs, so in production the user may
/// not approve the run.
fn log_the_agent(principal: &Principal, run_id: &str) {
    let Some(agent) = &principal.through_agent else {
        return;
    };
    tracing::info!(
        name: "api.run.through_agent",
        {
            enduser.id = principal.user_id.as_str(),
            enduser.name = principal.username.as_str(),
            tumult.token.id = agent.token_id.as_str(),
            mcp.client.name = agent.client.as_str(),
            tumult.run.id = run_id,
        },
        "a run asked for with a token for MCP"
    );
}

/// `POST /api/runs/{id}/stop` — e-stop a run: a running experiment's token
/// is cancelled (the runner ends a running process or script step, starts
/// no further step and runs rollbacks); a still-queued run is cancelled
/// before it starts. 404 when the run is unknown, 409 when it already
/// reached a terminal state or waits for its rollback.
pub async fn stop(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    match queue.stop(&id, principal.actor().as_deref()).await {
        Ok(()) => Ok(Json(json!({"run_id": id, "stop": "requested"}))),
        Err(StopError::NotFound) => Err(not_found(crate::error::unknown_run(&id))),
        Err(StopError::Terminal(state)) => Err((
            StatusCode::CONFLICT,
            Json(json!({"error": "this run ended already, so there is nothing to stop", "state": state})),
        )
            .into_response()
            .into()),
        Err(StopError::RollbackPending) => Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "the run ended and waits for its rollback; retry it",
                "state": "rollback_pending",
            })),
        )
            .into_response()
            .into()),
        Err(StopError::Orphaned) => Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": "an earlier process of the daemon left the run; its rollback comes first",
                "state": "orphaned",
            })),
        )
            .into_response()
            .into()),
        Err(StopError::Store(e)) => Err(internal(e)),
    }
}

/// The body of [`retry_rollback`]. It may be left out.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryRollbackRequest {
    /// End the run as it is when its rollback can still not run to its end.
    #[serde(default)]
    close: bool,
}

/// `POST /api/runs/{id}/retry-rollback` (admin): run the stored rollback
/// of a run in `rollback_pending` once more, after the admin fixed what
/// kept it from running, without a restart of the daemon. The audit trail
/// of the run names who asked. The answer is in fixed words: it holds no
/// value and no path of the host; the log of the service says why a
/// rollback is still pending. With `close`, such a run ends as it is, and
/// its error says who closed it and what may still be active.
pub async fn retry_rollback(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    body: Option<Json<RetryRollbackRequest>>,
) -> Result<Json<Value>, ApiError> {
    use tumult_ingest::RetriedRollback;
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    let actor = principal.actor();
    let Json(request) = body.unwrap_or_default();
    let retried = if request.close {
        queue.close_rollback(&id, actor.as_deref()).await
    } else {
        queue.retry_rollback(&id, actor.as_deref()).await
    };
    match retried {
        Ok(RetriedRollback::Completed) => Ok(Json(json!({"run_id": id, "rollback": "completed"}))),
        Ok(RetriedRollback::Unchecked(note)) => Ok(Json(
            json!({"run_id": id, "rollback": "completed", "note": note}),
        )),
        Ok(RetriedRollback::Closed(note)) => Ok(Json(
            json!({"run_id": id, "rollback": "closed", "note": note}),
        )),
        Ok(RetriedRollback::StillPending) => Ok(Json(json!({
            "run_id": id,
            "rollback": "still pending",
            "reason": "the stored rollback did not run to its end; the log of the service says why",
        }))),
        Ok(RetriedRollback::NotPending(state)) => Err((
            StatusCode::CONFLICT,
            Json(json!({"error": "the run has no pending rollback", "state": state})),
        )
            .into_response()
            .into()),
        Ok(RetriedRollback::NotFound) => Err(not_found(crate::error::unknown_run(&id))),
        Err(e) => Err(internal(e)),
    }
}

/// Active (non-terminal) run states the global halt e-stops.
const HALTABLE_STATES: &[&str] = &[
    run_state::QUEUED,
    run_state::VALIDATING,
    run_state::RUNNING,
    run_state::STOPPING,
    run_state::PENDING_APPROVAL,
];

/// `POST /api/runs/stop-all` — the global halt: e-stop every active run.
/// Running experiments cancel at the next activity boundary and run their
/// rollbacks; queued runs are cancelled before they start; gated runs parked
/// in `pending_approval` are aborted before dispatch. Each stopped run's
/// audit trail records the halting principal on its `stop_requested` event.
/// Runs in an environment outside the principal's scopes are not touched
/// (same rule as the run list). Idempotent: a run that reached a terminal
/// state between listing and stopping is counted as skipped, not an error.
/// A store error on one run does not abort the halt: the response is always
/// a 200 summary — `{requested, stopped, skipped_terminal, failed}` with
/// `failed` listing `{run_id, error}` for each run that could not be
/// stopped (retry the call to halt them).
pub async fn stop_all(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    let scopes = principal.env_scopes.clone();
    let ids = with_reader(&state.db_path, move |reader| {
        bound_rows(reader, &haltable_sql(&scopes))
    })
    .await?;
    let actor = principal.actor();
    let summary = halt_runs(&ids, |id| {
        let actor = actor.clone();
        async move { queue.stop(&id, actor.as_deref()).await }
    })
    .await;
    tracing::warn!(
        requested = summary.requested,
        stopped = summary.stopped,
        skipped_terminal = summary.skipped_terminal,
        failed = summary.failed.len(),
        actor = actor.as_deref().unwrap_or("synthetic"),
        "global halt requested"
    );
    Ok(Json(json!({
        "requested": summary.requested,
        "stopped": summary.stopped,
        "skipped_terminal": summary.skipped_terminal,
        "failed": summary.failed,
    })))
}

/// The outcome of one `stop-all` pass: per-run results, never an early
/// abort — one run's store error must not leave the remaining runs active
/// behind a misleading 500.
struct HaltSummary {
    requested: usize,
    stopped: usize,
    skipped_terminal: usize,
    /// `{run_id, error}` for each run whose stop failed at the store.
    failed: Vec<Value>,
}

/// E-stop every listed run, collecting per-run outcomes. Store errors are
/// recorded against the run and the loop continues; runs that turned
/// terminal (or vanished) between listing and stopping count as skipped.
async fn halt_runs<F, Fut>(ids: &[Value], stop: F) -> HaltSummary
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), StopError>>,
{
    let mut summary = HaltSummary {
        requested: ids.len(),
        stopped: 0,
        skipped_terminal: 0,
        failed: Vec::new(),
    };
    for row in ids {
        let id = row["id"].as_str().unwrap_or_default().to_string();
        match stop(id.clone()).await {
            Ok(()) => summary.stopped += 1,
            Err(
                StopError::Terminal(_)
                | StopError::RollbackPending
                | StopError::Orphaned
                | StopError::NotFound,
            ) => summary.skipped_terminal += 1,
            Err(StopError::Store(e)) => {
                tracing::warn!(run = %id, error = %e, "global halt: stop failed; continuing with the remaining runs");
                summary.failed.push(json!({"run_id": id, "error": e}));
            }
        }
    }
    summary
}

// ---------------------------------------------------------------------------
// Tests

/// The runs that can be halted in the environments `scopes`.
fn haltable_sql(scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let state_list = HALTABLE_STATES
        .iter()
        .map(|s| binds.text(s))
        .collect::<Vec<_>>()
        .join(", ");
    if scopes.is_empty() {
        let sql = format!("SELECT id FROM runs WHERE state IN ({state_list})");
        return Bound { sql, binds };
    }
    let scope_predicate = crate::auth::scopes::run_scope_sql(scopes, &mut binds);
    let sql = format!(
        "SELECT r.id FROM runs r {} \
         WHERE r.state IN ({state_list}) \
           AND ({scope_predicate})",
        crate::auth::scopes::run_telemetry_join()
    );
    Bound { sql, binds }
}

/// The answer to a run whose tool policy refuses a value of the host it
/// names. The text holds no value: see [`EnqueueError::Refused`].
fn refused_source(reason: &str) -> ApiError {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"error": reason})),
    )
        .into_response()
        .into()
}

/// The statements of the run controls, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![haltable_sql(&[]), haltable_sql(&["prod".to_string()])]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One run's store failure must not abort the halt: the remaining runs
    /// are still stopped and the failure is reported per-run.
    #[tokio::test]
    async fn halt_runs_continues_past_a_failing_run() {
        let ids = vec![
            json!({"id": "run-a"}),
            json!({"id": "run-broken"}),
            json!({"id": "run-gone"}),
            json!({"id": "run-terminal"}),
            json!({"id": "run-b"}),
        ];
        let summary = halt_runs(&ids, |id| async move {
            match id.as_str() {
                "run-broken" => Err(StopError::Store("writer down".into())),
                "run-gone" => Err(StopError::NotFound),
                "run-terminal" => Err(StopError::Terminal("passed".into())),
                _ => Ok(()),
            }
        })
        .await;
        assert_eq!(summary.requested, 5);
        assert_eq!(summary.stopped, 2, "run-a and run-b are both stopped");
        assert_eq!(summary.skipped_terminal, 2);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0]["run_id"], json!("run-broken"));
        assert_eq!(summary.failed[0]["error"], json!("writer down"));
    }
}
