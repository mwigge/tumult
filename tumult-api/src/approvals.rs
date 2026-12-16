//! Approval workflow endpoints (`/api/approvals`, `/api/runs/{id}/approve`,
//! `/api/runs/{id}/reject`, `/api/runs/{id}/break-glass`) — the HTTP layer
//! of the T10 gated-run flow (ADR-013).
//!
//! Gated runs (tiers T1–T3, classified at request time by `POST /api/runs`)
//! wait in `pending_approval` with a canonical pin, a quorum and a TTL.
//! Approvers record decisions here; segregation of duties (approver ≠
//! requester) and one-decision-per-approver are enforced by the writer and
//! mapped to 403/409. T3 approvals re-run the tumult-autopilot gate against
//! current ambient facts — fail closed: no policy, a non-Enact verdict, or
//! an error refuses the approval (422), and a Veto can never be overridden
//! by an approval (break-glass only). Dispatch funnels through
//! [`RunQueue::dispatch_approved`], which re-reads every check from the
//! store; break-glass (Admin, mandatory justification) bypasses quorum and
//! TTL there and opens a retrospective manual-evidence draft as compliance
//! debt. All reads run on a fresh read-only connection, all mutations ride
//! the daemon's single-writer channel — this module never opens a write
//! connection.

use crate::error::{store_error, ApiError};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_ingest::approvals::{evaluate_t3_gate, introspect, GateOutcome};
use tumult_ingest::runs::{held_by, DispatchError, Held};
use tumult_ingest::{Batch, RunQueue};
use tumult_lake::approvals::decision;
use tumult_lake::{
    rollback_status, run_state, ApprovalDecision, ExerciseType, ManualOutcome, NewManualExperiment,
    Reader, Writer,
};

use crate::auth::Principal;
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

fn bad_request(msg: String) -> ApiError {
    (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
        .into_response()
        .into()
}

fn not_found(msg: String) -> ApiError {
    (StatusCode::NOT_FOUND, Json(json!({"error": msg})))
        .into_response()
        .into()
}

fn unavailable(msg: &str) -> ApiError {
    (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": msg})))
        .into_response()
        .into()
}

fn conflict(body: Value) -> ApiError {
    (StatusCode::CONFLICT, Json(body)).into_response().into()
}

fn unprocessable(body: Value) -> ApiError {
    (StatusCode::UNPROCESSABLE_ENTITY, Json(body))
        .into_response()
        .into()
}

/// Run `f` on the daemon's single writer; the closure's own outcome travels
/// back in a slot (the `Batch::Exec` ack itself always succeeds), so a
/// write failure keeps its type for the HTTP answer ([`store_error`]).
async fn exec_write<T, E>(
    state: &ApiState,
    f: impl FnOnce(&Writer) -> Result<T, E> + Send + 'static,
) -> Result<Result<T, E>, ApiError>
where
    T: Send + 'static,
    E: Send + 'static,
{
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "approval writes are not wired (no ingest handle)",
        ));
    };
    let slot = Arc::new(Mutex::new(None));
    let slot2 = Arc::clone(&slot);
    ingest
        .write(Batch::Exec(Box::new(move |writer: &Writer| {
            *slot2.lock().unwrap_or_else(|e| e.into_inner()) = Some(f(writer));
            Ok(())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    let result = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    match result {
        Some(r) => Ok(r),
        None => Err(internal("approval write did not run".into())),
    }
}

/// The run row for `id`, requiring it to exist and await approval.
/// Anything else — unknown, queued, running, terminal (including `expired`)
/// — is a 404/409; an expired request must be re-requested.
async fn pending_run(state: &ApiState, id: &str) -> Result<Value, ApiError> {
    let lookup = id.to_string();
    let run = with_reader(&state.db_path, move |reader| {
        reader.run_get(&lookup).map_err(|e| e.to_string())
    })
    .await?;
    let Some(run) = run else {
        return Err(not_found(format!("unknown run id {id:?}")));
    };
    let run_state_str = run["state"].as_str().unwrap_or_default().to_string();
    if run_state_str != run_state::PENDING_APPROVAL {
        return Err(conflict(
            json!({"error": "run not awaiting approval", "state": run_state_str}),
        ));
    }
    Ok(run)
}

/// Whether the current UTC hour is in 7..19 — the T3 gate's
/// `within_business_hours` ambient fact.
fn within_business_hours() -> bool {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let hour = (secs % 86_400) / 3_600;
    (7..19).contains(&hour)
}

/// The T3 gate's pre-decision check, evaluated read-side.
enum GateCheck {
    /// Not T3, or T3 with an Enact verdict (the policy hash rides into the
    /// audit detail).
    Clear(Option<String>),
    /// The approval TTL lapsed; the run is flipped terminal before the 409.
    Expired,
    /// The gate vetoed — no approval can override this (break-glass only).
    /// The reason is there when an SLO the run names holds it.
    Veto {
        rule: String,
        reason: Option<String>,
    },
    /// The gate returned a non-Enact verdict (fail closed).
    NotEnact(String),
    /// No policy loaded (or another gate failure) — fail closed.
    Unavailable(String),
    /// The execution has no operator-owned binding for the run's env and
    /// target, which is why it is T3 at all; no gate verdict can release
    /// it, so the refusal names the missing binding (the env rides along).
    Unbound(String),
}

/// Map a gate outcome one-to-one onto the approval check. Callers go
/// through [`refusal_check`] so an unbound execution is named as such.
fn gate_verdict(outcome: GateOutcome) -> GateCheck {
    match outcome {
        GateOutcome::Enact { policy_hash, .. } => GateCheck::Clear(Some(policy_hash)),
        GateOutcome::Veto { rule } => GateCheck::Veto { rule, reason: None },
        GateOutcome::NotEnact { verdict } => GateCheck::NotEnact(verdict),
        GateOutcome::Unavailable { reason } => GateCheck::Unavailable(reason),
    }
}

/// A refusing gate outcome for a run whose execution is unbound becomes
/// [`GateCheck::Unbound`]; everything else maps as the gate said.
fn refusal_check(outcome: GateOutcome, bound: bool, env: String) -> GateCheck {
    if matches!(
        outcome,
        GateOutcome::Enact { .. } | GateOutcome::Veto { .. }
    ) || bound
    {
        return gate_verdict(outcome);
    }
    GateCheck::Unbound(env)
}

/// A veto by the SLO rule of the gate carries the reason of `hold`, and is
/// logged as a held run; every other check is as the gate said.
fn held_veto(check: GateCheck, hold: Option<Held>, run_id: &str) -> GateCheck {
    let GateCheck::Veto { rule, reason: None } = &check else {
        return check;
    };
    if rule != tumult_autopilot::gate::RULE_SLO_FREEZE {
        return check;
    }
    let Some(held) = hold else {
        return check;
    };
    tracing::warn!(
        name: "approval.run.held",
        {
            run.id = run_id,
            slo.id = %held.slo_id,
            slo.budget_left = held.advice.budget_left,
            slo.burn_rate = held.advice.burn_rate,
        },
        "an autopilot run is held: an SLO it names is in freeze and its policy holds such runs"
    );
    GateCheck::Veto {
        rule: rule.clone(),
        reason: Some(held.reason()),
    }
}

/// Log a refused approval with the structured logger; the HTTP body carries
/// the same reason to the approver.
fn log_refusal(run_id: &str, error_type: &'static str, reason: &str) {
    tracing::warn!(
        "run.id" = run_id,
        "error.type" = error_type,
        "error.message" = reason,
        "approval refused"
    );
}

/// The 422 for an unbound (therefore T3) execution: say what is missing and
/// what to do, instead of only that the autopilot gate refused.
fn unbound_refusal(run_id: &str, env: &str) -> ApiError {
    let error = format!(
        "Cannot approve: this run has no execution binding for environment {env:?}, so it is \
         tier T3, which the approval queue cannot release. An administrator must review its \
         execution fingerprint and add an execution binding; then reject this request and \
         start the run again, or use break-glass."
    );
    log_refusal(run_id, "execution_binding_missing", &error);
    unprocessable(json!({"error": error, "missing": "execution_binding", "env": env}))
}

/// Fetch the approval request and, for T3, re-run the autopilot gate
/// against current ambient facts. A missing approval request is a 500 via
/// [`with_reader`]'s error mapping.
async fn gate_check(state: &ApiState, id: &str, run: &Value) -> Result<GateCheck, ApiError> {
    let lookup = id.to_string();
    let run = run.clone();
    let policy = state.autopilot_policy();
    let db_path = state.db_path.clone();
    with_reader(&state.db_path, move |reader| {
        let approval = reader
            .approval_request(&lookup)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no approval request for run {lookup}"))?;
        if now_ns() > approval["expires_at_ns"].as_i64().unwrap_or(0) {
            return Ok(GateCheck::Expired);
        }
        if approval["tier"].as_str() != Some("T3") {
            return Ok(GateCheck::Clear(None));
        }
        // Rebuild the introspection from the pinned inputs (registry
        // definition + stored params), exactly as dispatch re-resolves them.
        let definition = reader
            .registry_definition(run["registry_id"].as_str().unwrap_or_default())
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "registry row missing".to_string())?;
        let vars: HashMap<String, String> = run["params_json"]
            .as_object()
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let (experiment, injected) =
            crate::runs::prepare_for_api(&definition.definition_toon, &vars)?;
        let intro = introspect(&experiment);
        let runs_today = runs_today(reader, now_ns())?;
        let concurrent_experiments = reader.active_runs().map_err(|e| e.to_string())?.len() as u32;
        // Fail closed: an SLO that cannot be read refuses the approval.
        let hold = held_by(reader, &experiment, now_ns()).map_err(|e| e.to_string())?;
        let ambient = tumult_autopilot::AmbientContext {
            open_deviation_for_target: false,
            runs_today,
            hours_since_last_run_on_service: None,
            within_business_hours: within_business_hours(),
            concurrent_experiments,
            guard_telemetry_ok: None,
            slo_freeze_hold: hold.as_ref().map(Held::reason),
        };
        let env = approval["env"].as_str().unwrap_or("dev").to_string();
        let target = approval["target"].as_str().map(str::to_string);
        let outcome = evaluate_t3_gate(
            policy.as_deref(),
            &lookup,
            &intro,
            &env,
            target.as_deref(),
            &ambient,
        );
        let bound = tumult_ingest::execution_policy::is_bound(
            &db_path,
            &experiment,
            &injected,
            &env,
            target.as_deref(),
        )?;
        Ok(held_veto(refusal_check(outcome, bound, env), hold, &lookup))
    })
    .await
}

/// Dispatch an approved (or break-glass-overridden) run and shape the
/// response: quorum met → 200 `queued`; quorum short → 200
/// `pending_approval` (normal for the first of two T3 approvals); overload
/// → 429; anything else 500.
async fn dispatch_response(
    queue: &RunQueue,
    id: &str,
    break_glass: bool,
) -> Result<Response, ApiError> {
    match queue.dispatch_approved(id).await {
        Ok(()) => {
            let mut body = json!({"run_id": id, "state": run_state::QUEUED});
            if break_glass {
                body["break_glass"] = json!(true);
            }
            Ok((StatusCode::OK, Json(body)).into_response())
        }
        Err(DispatchError::Approval(_)) => Ok((
            StatusCode::OK,
            Json(json!({"run_id": id, "state": run_state::PENDING_APPROVAL})),
        )
            .into_response()),
        Err(DispatchError::Full) => Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "run queue full; retry before the approval TTL lapses"})),
        )
            .into_response()
            .into()),
        Err(DispatchError::NotPending) => Err(conflict(
            json!({"error": "run is no longer pending approval"}),
        )),
        Err(DispatchError::Store(e)) => Err(internal(e)),
    }
}

// ---------------------------------------------------------------------------
// GET /api/approvals

/// `GET /api/approvals` — the pending approval queue (oldest first), each
/// entry carrying its request, definition name and approvals collected,
/// and `cannot_approve`: why no approval can release the run, or `null`
/// (the rule of `crate::release`).
pub async fn queue(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let policy = state.autopilot_policy().is_some();
    let db_path = state.db_path.clone();
    let rows = with_reader(&state.db_path, move |reader| {
        let mut rows = reader.approvals_queue().map_err(|e| e.to_string())?;
        rows.retain(|row| principal.env_allowed(row["env"].as_str().unwrap_or_default()));
        crate::release::annotate_queue(reader, &db_path, &mut rows, policy)?;
        Ok(rows)
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "queue": rows})))
}

// ---------------------------------------------------------------------------
// POST /api/runs/{id}/approve

/// JSON body for approve/reject: an optional reviewer note. Any other
/// field, such as `reason`, is refused (422) rather than dropped.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    note: Option<String>,
}

/// `POST /api/runs/{id}/approve` — record an approval and dispatch when the
/// quorum is met. 404 unknown run, 409 not awaiting approval (or TTL
/// lapsed — the run is then flipped to terminal `expired`), 403
/// self-approval, 409 a second decision by the same approver. T3 re-runs
/// the autopilot gate first: a veto can never be approved past (422,
/// break-glass only), and no policy / a non-Enact verdict fails closed
/// (422). Quorum short after the decision is a normal 200
/// `pending_approval` (the first of two T3 approvals).
pub async fn approve(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<DecisionRequest>,
) -> Result<Response, ApiError> {
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    let run = pending_run(&state, &id).await?;
    let policy_hash = match gate_check(&state, &id, &run).await? {
        GateCheck::Clear(hash) => hash,
        GateCheck::Expired => {
            let id2 = id.clone();
            let result = exec_write(&state, move |writer| {
                writer.finish_run(
                    &id2,
                    run_state::EXPIRED,
                    None,
                    Some(rollback_status::NOT_NEEDED),
                    Some("approval TTL lapsed"),
                )
            })
            .await?;
            if let Err(e) = result {
                return Err(store_error(e));
            }
            return Err(conflict(
                json!({"error": "approval expired", "state": run_state::EXPIRED}),
            ));
        }
        GateCheck::Veto { rule, reason } => {
            let id2 = id.clone();
            let actor = principal.actor();
            let rule2 = rule.clone();
            let result = exec_write(&state, move |writer| {
                writer.insert_run_audit(&id2, "gate_veto", Some(&rule2), actor.as_deref())
            })
            .await?;
            if let Err(e) = result {
                return Err(internal(e.to_string()));
            }
            let mut body = json!({
                "error": "autopilot gate vetoed this run — an approval cannot override a veto (break-glass only)",
                "rule": rule,
            });
            if let Some(reason) = reason {
                body["reason"] = json!(reason);
            }
            return Err(unprocessable(body));
        }
        GateCheck::NotEnact(verdict) => {
            log_refusal(&id, "autopilot_not_enact", &verdict);
            return Err(unprocessable(
                json!({"error": "autopilot gate did not return Enact", "verdict": verdict}),
            ));
        }
        GateCheck::Unavailable(reason) => {
            let error = format!("autopilot gate unavailable (fail closed): {reason}");
            log_refusal(&id, "autopilot_unavailable", &error);
            return Err(unprocessable(json!({"error": error})));
        }
        GateCheck::Unbound(env) => return Err(unbound_refusal(&id, &env)),
    };

    let decision_row = ApprovalDecision {
        run_id: id.clone(),
        approver: principal.username.clone(),
        decision: decision::APPROVED.into(),
        note: req.note.clone(),
        decided_at_ns: now_ns(),
    };
    // The T3 audit detail names the exact policy that enacted the approval.
    let detail = match (&policy_hash, &req.note) {
        (Some(hash), Some(note)) => Some(format!("policy_hash {hash}; note: {note}")),
        (Some(hash), None) => Some(format!("policy_hash {hash}")),
        (None, _) => req.note.clone(),
    };
    let id2 = id.clone();
    let actor = principal.actor();
    let result = exec_write(&state, move |writer| {
        writer.insert_pending_approval_decision(&decision_row)?;
        writer.insert_run_audit(&id2, "approved", detail.as_deref(), actor.as_deref())
    })
    .await?;
    if let Err(e) = result {
        return Err(store_error(e));
    }
    dispatch_response(queue, &id, false).await
}

// ---------------------------------------------------------------------------
// POST /api/runs/{id}/reject

/// `POST /api/runs/{id}/reject` — record a rejection and flip the run
/// terminal `rejected` (no autopilot gate — refusal needs no policy). Same
/// 404/409/403 state and segregation-of-duties checks as approve. The
/// terminal write records the one `rejected` audit event, with the
/// rejecting approver as its actor and the note as its detail.
pub async fn reject(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<DecisionRequest>,
) -> Result<Response, ApiError> {
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    pending_run(&state, &id).await?;
    let decision_row = ApprovalDecision {
        run_id: id.clone(),
        approver: principal.username.clone(),
        decision: decision::REJECTED.into(),
        note: req.note.clone(),
        decided_at_ns: now_ns(),
    };
    let id2 = id.clone();
    let actor = principal.actor();
    let note = req.note.clone();
    let result = exec_write(&state, move |writer| {
        writer.insert_pending_approval_decision(&decision_row)?;
        writer.finish_run_by(
            &id2,
            run_state::REJECTED,
            None,
            Some(rollback_status::NOT_NEEDED),
            note.as_deref(),
            actor.as_deref(),
        )
    })
    .await?;
    if let Err(e) = result {
        return Err(store_error(e));
    }
    Ok((
        StatusCode::OK,
        Json(json!({"run_id": id, "state": run_state::REJECTED})),
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// POST /api/runs/{id}/break-glass

/// JSON body for break-glass: the mandatory justification (min 10 chars).
#[derive(Debug, Deserialize)]
pub struct BreakGlassRequest {
    justification: String,
}

/// `POST /api/runs/{id}/break-glass` — admin override of the approval
/// quorum and TTL (ADR-013): stamps the request `break_glass`, audits the
/// override, opens a retrospective manual-evidence draft (unscored,
/// status stays `draft`) as compliance debt, then dispatches — the pin
/// re-verification in the worker still applies. 400 on a justification
/// under 10 characters, 404 unknown run, 409 when the run is not awaiting
/// approval (an expired request must be re-requested).
pub async fn break_glass(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<BreakGlassRequest>,
) -> Result<Response, ApiError> {
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    if req.justification.trim().chars().count() < 10 {
        return Err(bad_request("justification too short (min 10 chars)".into()));
    }
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    pending_run(&state, &id).await?;

    // The override and its audit event.
    let id2 = id.clone();
    let actor = principal.actor();
    let username = principal.username.clone();
    let justification = req.justification.clone();
    let result = exec_write(&state, move |writer| {
        writer.mark_pending_break_glass(&id2, &username, &justification)?;
        writer.insert_run_audit(&id2, "overridden", Some(&justification), actor.as_deref())
    })
    .await?;
    if let Err(e) = result {
        return Err(store_error(e));
    }

    // The pinned request's env/target/pin flavor the retrospective record.
    let lookup = id.clone();
    let approval = with_reader(&state.db_path, move |reader| {
        reader.approval_request(&lookup).map_err(|e| e.to_string())
    })
    .await?;

    // Compliance debt: the mandatory retrospective review item, as an
    // unscored manual-evidence draft.
    let pin = approval
        .as_ref()
        .and_then(|a| a["pin_hash"].as_str())
        .unwrap_or("unknown")
        .to_string();
    let new = NewManualExperiment {
        experiment_name: format!("Break-glass retrospective — run {id}"),
        exercise_type: ExerciseType::Other,
        executed_at_ns: now_ns(),
        hypothesis: format!("Break-glass override was required: {}", req.justification),
        method: format!(
            "Approval quorum and TTL bypassed by break-glass dispatch of run {id} (pin {pin})"
        ),
        outcome: ManualOutcome::Inconclusive,
        hypothesis_met: None,
        findings: None,
        action_items: vec![],
        target_system: approval
            .as_ref()
            .and_then(|a| a["target"].as_str())
            .map(str::to_string),
        target_environment: approval
            .as_ref()
            .and_then(|a| a["env"].as_str())
            .map(str::to_string),
        blast_radius: None,
        recovery_time_s: None,
        duration_s: None,
        entered_by: principal.username.clone(),
        attestation: format!(
            "I attest this break-glass override was justified: {}",
            req.justification
        ),
        renewal_due_ns: None,
        framework_refs: vec![],
        // The review is an action the admin who broke the glass owns.
        exercise: tumult_lake::ExerciseDetail {
            actions: vec![tumult_lake::ActionItem {
                title: format!("Retrospective review of break-glass dispatch for run {id}"),
                owner: principal.username.clone(),
                due_at_ns: None,
                ticket: None,
                severity: None,
                retest: None,
            }],
            ..tumult_lake::ExerciseDetail::default()
        },
    };
    let result = exec_write(&state, move |writer| writer.create_manual_draft(&new)).await?;
    if let Err(e) = result {
        return Err(internal(e.to_string()));
    }

    dispatch_response(queue, &id, true).await
}

/// How many runs started in the 24 hours before `now_ns`.
fn runs_today(reader: &Reader, now_ns: i64) -> Result<u32, String> {
    let rows = reader
        .query_json_rows(&runs_since_sql(now_ns - 24 * 3_600 * 1_000_000_000))
        .map_err(|e| e.to_string())?;
    Ok(rows.first().and_then(|r| r["n"].as_u64()).unwrap_or(0) as u32)
}

/// How many runs started after `since_ns`.
fn runs_since_sql(since_ns: i64) -> String {
    format!("SELECT COUNT(*) AS n FROM runs WHERE started_at_ns > {since_ns}")
}

/// The statements of the approval gate, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![runs_since_sql(1_774_900_000_000_000_000)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_lake::{NewRun, Store};

    const HOUR_NS: i64 = 3_600 * 1_000_000_000;

    /// A lake with a run started `hours_ago` hours before `now` for each
    /// item of `starts`.
    fn lake_with_runs(now: i64, starts: &[i64]) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("a directory");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        let writer = store.writer().expect("a writer");
        for (n, hours_ago) in starts.iter().enumerate() {
            let id = format!("run-{n}");
            let run = NewRun {
                id: id.clone(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 0,
                actor: None,
            };
            writer.insert_run(&run).expect("a run");
            let started = now - hours_ago * HOUR_NS;
            writer
                .execute(
                    &format!("UPDATE runs SET started_at_ns = {started} WHERE id = '{id}'"),
                    [],
                )
                .expect("a start");
        }
        (dir, store)
    }

    #[test]
    fn the_runs_of_today_are_the_runs_that_started_in_the_last_24_hours() {
        let now = 1_774_980_000_000_000_000;
        let (_dir, store) = lake_with_runs(now, &[1, 23, 25, 48]);
        let reader = store.read_only().expect("a reader");

        assert_eq!(runs_today(&reader, now), Ok(2));
    }
}
