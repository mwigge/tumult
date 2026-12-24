//! Approval workflow endpoints (`/api/approvals`, `/api/runs/{id}/approve`,
//! `/api/runs/{id}/reject`, `/api/runs/{id}/break-glass`) — the HTTP layer
//! of the T10 gated-run flow (ADR-013).
//!
//! Gated runs (tiers T1–T3, classified at request time by `POST /api/runs`)
//! wait in `pending_approval` with a canonical pin and a TTL. One approval
//! releases a run. Who may give it is the rule of `crate::release`: the one
//! who asked only outside production (the writer checks that too), and an
//! admin for T3.
//!
//! An approval binds the exact plan of the request, its environment, its
//! target and the tools it uses, each with its digest. They are read again
//! before the approval is recorded and once more when the run starts. When
//! one of them changed, nothing starts and the run waits for a new
//! approval. A T3 run without an execution binding gets no more than that:
//! no bindings file is written, so the next run of the plan waits again.
//!
//! T3 approvals re-run the tumult-autopilot gate against current ambient
//! facts. A rule that holds the run refuses the approval (422) and an
//! approval never overrides it (break-glass only). A daemon without a policy
//! has no limits of that kind; a policy that did not load refuses every T3
//! approval, as its limits are not known.
//!
//! Dispatch funnels through [`RunQueue::dispatch_approved`], which re-reads
//! every check from the store; break-glass (Admin, mandatory justification)
//! bypasses the approval and the TTL there, never the binding, and opens a
//! retrospective manual-evidence draft as compliance debt. All reads run on
//! a fresh read-only connection, all mutations ride the daemon's
//! single-writer channel: this module never opens a write connection.

use crate::error::{forbidden, store_error, ApiError};
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_autopilot::gate;
use tumult_core::types::RunPeople;
use tumult_ingest::approvals::{evaluate_t3_gate, introspect, GateOutcome};
use tumult_ingest::own_run::Place;
use tumult_ingest::runs::{held_by, DispatchError, Held, Refusal as PlanRefusal, Reread};
use tumult_ingest::{Batch, RunQueue};
use tumult_lake::approvals::decision;
use tumult_lake::{
    rollback_status, run_state, ApprovalDecision, BoundTo, ExerciseType, ManualOutcome,
    NewManualExperiment, Reader, Refusal, Release, StoreError, Writer,
};

use crate::auth::Principal;
use crate::release::{Approver, Lack, Request, BROKEN_POLICY};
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
        return Err(not_found(crate::error::unknown_run(id)));
    };
    let run_state_str = run["state"].as_str().unwrap_or_default().to_string();
    if run_state_str != run_state::PENDING_APPROVAL {
        return Err(conflict(
            json!({"error": "this run does not wait for an approval any more. Open its page to see what \
                          happened", "state": run_state_str}),
        ));
    }
    Ok(run)
}

/// The hours of a day, in UTC, that the T3 gate takes for business hours.
const BUSINESS_HOURS: std::ops::Range<i64> = 7..19;

/// Whether `now_ns` is in [`BUSINESS_HOURS`]: the ambient fact
/// `within_business_hours` of the T3 gate.
fn within_business_hours(now_ns: i64) -> bool {
    let hour = now_ns.div_euclid(3_600 * 1_000_000_000).rem_euclid(24);
    BUSINESS_HOURS.contains(&hour)
}

/// What stands between an approver and the approval, read before anything
/// is recorded.
enum ApprovalCheck {
    /// Nothing. `policy_hash` names the policy a T3 approval was checked
    /// against. `binds` says to what the approval binds the plan of a run
    /// without an execution binding, in words.
    Clear {
        policy_hash: Option<String>,
        binds: Option<String>,
        /// The person who asked for the run may approve it.
        outside_production: bool,
        /// What the trail says of the approver, when no other person is
        /// known to approve it.
        who: Option<&'static str>,
    },
    /// The approver read another state of the request, or does not say
    /// which.
    ReadAgain,
    /// The plan can not be read any more; the reason holds no value.
    Unreadable(String),
    /// The approval TTL lapsed; the run is flipped terminal before the 409.
    Expired,
    /// The approver may not approve this run; the reason says why.
    Forbidden(String),
    /// A rule holds the run: no approval can override it (break-glass only).
    Held { rule: String, reason: String },
    /// The autopilot policy the daemon is told to use did not load.
    BrokenPolicy,
}

/// Why `rule` of the T3 gate holds a run, for the one who approves it.
fn held_reason(rule: &str) -> String {
    match rule {
        gate::RULE_ENABLED => "the autopilot policy is turned off".into(),
        gate::RULE_ENROLLED => "the autopilot policy does not enroll the target of this run".into(),
        gate::RULE_NO_CONCURRENT => {
            "another run is active, and the autopilot policy allows one at a time".into()
        }
        gate::RULE_DAILY_BUDGET => {
            "the runs of the last 24 hours reached the daily limit of the autopilot policy".into()
        }
        gate::RULE_BUSINESS_HOURS => format!(
            "it is outside business hours ({:02}:00 to {:02}:00 UTC), and the autopilot policy \
             asks for them",
            BUSINESS_HOURS.start, BUSINESS_HOURS.end
        ),
        _ => format!("the rule {rule} of the autopilot policy does not pass"),
    }
}

/// The refusal of a run that `rule` holds. A hold by the SLO rule carries
/// the reason of `hold`, and is logged as a held run.
fn held(rule: String, hold: Option<Held>, run_id: &str) -> ApprovalCheck {
    let frozen = hold.filter(|_| rule == gate::RULE_SLO_FREEZE);
    let Some(frozen) = frozen else {
        let reason = held_reason(&rule);
        log_refusal(run_id, "autopilot_rule", &reason);
        return ApprovalCheck::Held { rule, reason };
    };
    tracing::warn!(
        name: "approval.run.held",
        {
            run.id = run_id,
            slo.id = %frozen.slo_id,
            slo.budget_left = frozen.advice.budget_left,
            slo.burn_rate = frozen.advice.burn_rate,
        },
        "a run is held: an SLO it names is in freeze and its policy holds such runs"
    );
    ApprovalCheck::Held {
        rule,
        reason: frozen.reason(),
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

/// Why `approver` may not approve `request` for want of `lack`.
fn forbidden_reason(lack: Lack, approver: &Approver, request: &Request<'_>) -> String {
    let (tier, env) = (request.tier, request.env);
    match lack {
        Lack::Distance => request.place.needs_another_person().unwrap_or_default(),
        Lack::Requester => request.place.needs_a_known_requester().unwrap_or_default(),
        Lack::Role => format!(
            "A run of tier {tier} needs an admin to approve it, and your role is {}. Ask an admin to \
             open the page of this run.",
            approver.role
        ),
        Lack::Environment => format!(
            "This run is for the environment {env:?}, and your user may not act there. Ask an \
             admin who may."
        ),
        Lack::EveryEnvironment => format!(
            "No admin bound this plan to the environment {env:?} before, so its approval does \
             that. Ask an admin who may act in every environment to open the page of this run."
        ),
    }
}

/// Check the approval of the run `id` by `approver`: the request has not
/// expired, the rule of [`crate::release`] lets them approve it, and for T3
/// no rule of the gate holds the run now. A missing approval request is a
/// 500 via [`with_reader`]'s error mapping.
async fn check_approval(
    state: &ApiState,
    id: &str,
    run: &Value,
    approver: Approver,
    shown: Option<BoundTo>,
) -> Result<ApprovalCheck, ApiError> {
    let lookup = id.to_string();
    let run = run.clone();
    let policy = state.autopilot_policy();
    let daemon = state.daemon();
    with_reader(&state.db_path, move |reader| {
        let approval = reader
            .approval_request(&lookup)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no approval request for run {lookup}"))?;
        let request = crate::release::stored(reader, &daemon, &approval);
        let outside_production = request.place == Place::NotProduction;
        let who = RunPeople::who_approved(Some(request.requested_by), Some(&approver.username));
        let who = who.in_words();
        let now_ns = now_ns();
        if request.expired(now_ns) {
            return Ok(ApprovalCheck::Expired);
        }
        if let Some(lack) = crate::release::lack(&approver, &request) {
            let reason = forbidden_reason(lack, &approver, &request);
            return Ok(ApprovalCheck::Forbidden(reason));
        }
        // The role above is the one of the tier the approver read: the
        // write compares the same number.
        if shown.as_ref() != Some(&bound_to(&approval)) {
            return Ok(ApprovalCheck::ReadAgain);
        }
        if !request.gated() {
            return Ok(ApprovalCheck::Clear {
                policy_hash: None,
                binds: None,
                outside_production,
                who,
            });
        }
        if daemon.broken_policy {
            return Ok(ApprovalCheck::BrokenPolicy);
        }
        let (experiment, _) = match crate::release::plan(reader, &run, &daemon.sources) {
            Ok(plan) => plan,
            Err(reason) => return Ok(ApprovalCheck::Unreadable(reason)),
        };
        let target = approval["target"].as_str();
        let gate = T3Gate {
            policy: policy.as_deref(),
            run_id: &lookup,
            env: request.env,
            target,
            now_ns,
        };
        let policy_hash = match gate.holds(reader, &experiment)? {
            (GateOutcome::Clear { policy_hash }, _) => policy_hash,
            (GateOutcome::Veto { rule }, hold) => return Ok(held(rule, hold, &lookup)),
        };
        let binds = (!request.bound).then(|| {
            format!(
                "to environment {:?} and target {}",
                request.env,
                target.map_or_else(|| "none".into(), |target| format!("{target:?}")),
            )
        });
        Ok(ApprovalCheck::Clear {
            policy_hash,
            binds,
            outside_production,
            who,
        })
    })
    .await
}

/// The gate of tier T3 for one run, against the state of the lake now.
pub(crate) struct T3Gate<'a> {
    pub(crate) policy: Option<&'a tumult_autopilot::LoadedPolicy>,
    pub(crate) run_id: &'a str,
    pub(crate) env: &'a str,
    pub(crate) target: Option<&'a str>,
    pub(crate) now_ns: i64,
}

impl T3Gate<'_> {
    /// What the gate says of a run of `experiment`, and the SLO that holds
    /// it when one does. An SLO that cannot be read is an error, so the
    /// gate fails closed.
    pub(crate) fn holds(
        &self,
        reader: &Reader,
        experiment: &tumult_core::types::Experiment,
    ) -> Result<(GateOutcome, Option<Held>), String> {
        let hold = held_by(reader, experiment, self.now_ns).map_err(|e| e.to_string())?;
        let ambient = tumult_autopilot::AmbientContext {
            open_deviation_for_target: false,
            runs_today: runs_today(reader, self.now_ns)?,
            hours_since_last_run_on_service: None,
            within_business_hours: within_business_hours(self.now_ns),
            concurrent_experiments: reader.active_runs().map_err(|e| e.to_string())?.len() as u32,
            guard_telemetry_ok: None,
            slo_freeze_hold: hold.as_ref().map(Held::reason),
        };
        let outcome = evaluate_t3_gate(
            self.policy,
            self.run_id,
            &introspect(experiment),
            self.env,
            self.target,
            &ambient,
        );
        Ok((outcome, hold))
    }

    /// The rule that would hold the approval of a run of `experiment` now,
    /// and why, for a dry run. It logs nothing.
    pub(crate) fn hold_now(
        &self,
        reader: &Reader,
        experiment: &tumult_core::types::Experiment,
    ) -> Result<Option<(String, String)>, String> {
        let (GateOutcome::Veto { rule }, hold) = self.holds(reader, experiment)? else {
            return Ok(None);
        };
        let slo = hold.filter(|_| rule == gate::RULE_SLO_FREEZE);
        let reason = slo.map_or_else(|| held_reason(&rule), |frozen| frozen.reason());
        Ok(Some((rule, reason)))
    }
}

/// What a release of a waiting run binds, read again: the pin, and the tools
/// a request of an older version does not know yet and gets with it.
struct BoundNow {
    pin: String,
    missing_tools: Option<tumult_ingest::runs::Tools>,
    /// The files a break-glass binds as they are now.
    files: Option<tumult_lake::NewBinding>,
    /// Those files, in words.
    changed: Vec<String>,
}

impl BoundNow {
    /// The release of the run `run_id` by `actor`, who read `shown`.
    fn release(
        self,
        run_id: &str,
        shown: BoundTo,
        detail: Option<String>,
        actor: Option<String>,
    ) -> Release {
        Release {
            run_id: run_id.to_string(),
            shown,
            missing_tools: self.missing_tools.map(|tools| (self.pin, tools)),
            files: self.files,
            held: false,
            detail,
            actor,
        }
    }
}

/// What the stored approval request `stored` binds now.
fn bound_to(stored: &Value) -> BoundTo {
    BoundTo {
        pin: stored["pin_hash"].as_str().unwrap_or_default().to_string(),
        binding: stored["binding"].as_i64().unwrap_or_default(),
    }
}

/// `body` with what the request of the run `id` binds now, for the one who
/// has to read it again.
async fn with_what_it_binds(
    state: &ApiState,
    id: &str,
    mut body: Value,
) -> Result<Value, ApiError> {
    let lookup = id.to_string();
    let request = with_reader(&state.db_path, move |reader| {
        reader.approval_request(&lookup).map_err(|e| e.to_string())
    })
    .await?
    .unwrap_or_default();
    body["pin"] = request["pin_hash"].clone();
    body["binding"] = request["binding"].clone();
    body["tools"] = request["tools"].clone();
    Ok(body)
}

/// The 409 of a release that does not say what the person read, or says
/// something else than what waits: nothing is stored.
async fn read_again(state: &ApiState, id: &str) -> Result<ApiError, ApiError> {
    let error =
        "this request changed after you read it, or your answer does not say which version \
                 you read. Read it again, then approve it. A program sends the pin and the binding \
                 of what it read";
    log_refusal(id, "request_not_read", error);
    let body = json!({"error": error, "reason": "read_again"});
    Ok(conflict(with_what_it_binds(state, id, body).await?))
}

/// The answer to a release that the store refused with `error`.
async fn not_released(state: &ApiState, id: &str, error: StoreError) -> Result<ApiError, ApiError> {
    if matches!(
        error,
        StoreError::Refused {
            reason: Refusal::BoundAgain
        }
    ) {
        return read_again(state, id).await;
    }
    Ok(store_error(error))
}

/// Read the plan and the tools of the waiting run `id` again, for the
/// person `actor` who releases it. When one of them changed since the
/// request, bind the request to what they are now and refuse with a 409:
/// the person has not seen them. A run that could not start, or whose plan
/// can not be read any more, is a 422. For a break-glass, `glass`, a file
/// that a `process` argument names may have changed: the run binds it as it
/// is now.
async fn bound_now(
    state: &ApiState,
    queue: &RunQueue,
    id: &str,
    actor: Option<String>,
    glass: bool,
) -> Result<BoundNow, ApiError> {
    let (lookup, reads) = (id.to_string(), queue.clone());
    let found = with_reader(&state.db_path, move |reader| {
        Ok(reads.read_binding_again(reader, &lookup, actor.as_deref()))
    })
    .await?;
    let (changed, rebind) = match found {
        Ok(Reread::Same { pin }) => {
            return Ok(BoundNow {
                pin,
                missing_tools: None,
                files: None,
                changed: Vec::new(),
            })
        }
        Ok(Reread::WithoutTools { pin, tools }) => {
            return Ok(BoundNow {
                pin,
                missing_tools: Some(tools),
                files: None,
                changed: Vec::new(),
            })
        }
        Ok(Reread::Changed { changed, rebind }) if glass && changed.files_only => {
            return Ok(BoundNow {
                pin: rebind.pin_hash.clone(),
                missing_tools: None,
                files: Some(*rebind),
                changed: changed.words,
            })
        }
        Ok(Reread::Changed { changed, rebind }) => (changed, rebind),
        Ok(Reread::Refused(refusals)) => {
            let reasons = PlanRefusal::all_in_words(&refusals);
            log_refusal(id, "plan_can_not_start", &reasons);
            return Err(crate::runs::can_not_start(&refusals));
        }
        Err(reason) => {
            log_refusal(id, "plan_not_readable", &reason);
            return Err(unprocessable(json!({"error": reason})));
        }
    };
    let bound = exec_write(state, move |writer| writer.bind_again(&rebind)).await?;
    if let Err(error) = bound {
        return Err(not_released(state, id, error).await?);
    }
    let error = Reread::refusal(&changed);
    log_refusal(id, "plan_or_tool_changed", &error);
    let body = json!({
        "error": error,
        "reason": "changed",
        "changed": changed.words,
        "state": run_state::PENDING_APPROVAL,
    });
    Err(conflict(with_what_it_binds(state, id, body).await?))
}

/// Dispatch an approved (or break-glass-overridden) run and shape the
/// response: 200 `queued`, for a broken glass with the files that `changed`
/// since the request; a request that no longer clears dispatch (it was
/// rejected, used, bound anew or it expired in the meantime) → 409 with the
/// reason; overload → 429; anything else 500.
async fn dispatch_response(
    state: &ApiState,
    queue: &RunQueue,
    id: &str,
    changed_under_glass: Option<Vec<String>>,
) -> Result<Response, ApiError> {
    match queue.dispatch_approved(id).await {
        Ok(()) => {
            let mut body = json!({"run_id": id, "state": run_state::QUEUED});
            if let Some(changed) = changed_under_glass {
                body["break_glass"] = json!(true);
                body["changed"] = json!(changed);
            }
            Ok((StatusCode::OK, Json(body)).into_response())
        }
        Err(DispatchError::BoundAgain) => Err(read_again(state, id).await?),
        Err(DispatchError::Approval(reason)) => Err(conflict(json!({"error": reason}))),
        Err(DispatchError::Full) => Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "too many runs wait to start. Try again in a minute, before the approval ends"})),
        )
            .into_response()
            .into()),
        Err(DispatchError::NotPending) => Err(conflict(
            json!({"error": "this run does not wait for an approval any more. Open its page to see what \
                          happened"}),
        )),
        Err(DispatchError::Store(e)) => Err(internal(e)),
    }
}

// ---------------------------------------------------------------------------
// GET /api/approvals

/// A sentence for each name of an environment that does not say whether it
/// is production, for an admin who may act in every environment. No one
/// else: it can name an environment they do not see.
fn environment_notes(daemon: &crate::release::Daemon, principal: &Principal) -> Vec<String> {
    if principal.role != tumult_auth::Role::Admin || !principal.env_scopes.is_empty() {
        return Vec::new();
    }
    let own = daemon.environment.as_deref();
    let names = tumult_ingest::own_run::names_not_clear(&daemon.db_path, own);
    let told = names.iter();
    told.map(|name| tumult_core::environment::not_clear_in_words(name))
        .collect()
}

/// `GET /api/approvals` — `environment_notes`: for an admin, what is not
/// clear of the names of the environments, `daemon_environment`: where the operator says that
/// the daemon runs, or `null`, and the pending approval queue (oldest
/// first), each entry carrying its request, definition name and approvals collected,
/// `approver_role`: who approves it, `asked_by_you`, `needs_another_person`:
/// why the one who asked for it may not approve it, or `null`, and
/// `cannot_approve`: why no approval can release the run, or `null` (the
/// rule of `crate::release`).
pub async fn queue(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let daemon = state.daemon();
    let environment = daemon.environment.clone();
    let username = Approver::from(&principal).username;
    let notes = environment_notes(&daemon, &principal);
    let rows = with_reader(&state.db_path, move |reader| {
        let mut rows = reader.approvals_queue().map_err(|e| e.to_string())?;
        rows.retain(|row| principal.env_allowed(row["env"].as_str().unwrap_or_default()));
        crate::release::annotate_queue(reader, &daemon, &mut rows, &username)?;
        Ok(rows)
    })
    .await?;
    Ok(Json(json!({
        "count": rows.len(),
        "queue": rows,
        "daemon_environment": environment,
        "environment_notes": notes,
    })))
}

// ---------------------------------------------------------------------------
// POST /api/runs/{id}/approve

/// JSON body for a reject: an optional reviewer note. Any other
/// field, such as `reason`, is refused (422) rather than dropped.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    note: Option<String>,
}

/// JSON body of an approval: an optional note, and what the approver read
/// of the request, its `pin_hash` and `binding`. Without both the answer is
/// a 409 that gives them. Any other field is refused (422).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproveRequest {
    note: Option<String>,
    pin: Option<String>,
    binding: Option<i64>,
}

/// What a person read of a request, when they say all of it.
fn as_read(pin: Option<&String>, binding: Option<i64>) -> Option<BoundTo> {
    Some(BoundTo {
        pin: pin?.clone(),
        binding: binding?,
    })
}

/// `POST /api/runs/{id}/approve`: record an approval and dispatch the run.
/// 404 unknown run, 409 not awaiting approval (or TTL lapsed: the run is
/// then flipped to terminal `expired`), 403 for someone who may not approve
/// it: the one who asked for it in production, a user who is no admin for T3, or a user
/// with environment scopes for a run without a binding. T3 re-runs the
/// autopilot gate first: a rule that holds the run can never be approved
/// past (422, break-glass only), nor can a policy that did not load. 409
/// with the reason `changed` when the plan or a tool changed since the
/// request: the run waits for a new approval of what they are now. 409 with
/// the reason `read_again` when the approver read another state of the
/// request than the one that waits, or does not say which. 429
/// when the run queue is full: the approval is kept, and the next approve
/// dispatches the run.
pub async fn approve(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<ApproveRequest>,
) -> Result<Response, ApiError> {
    let Some(queue) = state.runs_handle() else {
        return Err(unavailable("run queue is not wired"));
    };
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    let run = pending_run(&state, &id).await?;
    refuse_an_agent(&state, &principal, &id, "approve").await?;
    let shown = as_read(req.pin.as_ref(), req.binding);
    let approver = Approver::from(&principal);
    let approved_by = approver.username.clone();
    let checked = check_approval(&state, &id, &run, approver, shown.clone()).await?;
    let (policy_hash, binds, outside_production, who) = match checked {
        ApprovalCheck::Clear {
            policy_hash,
            binds,
            outside_production,
            who,
        } => (policy_hash, binds, outside_production, who),
        ApprovalCheck::Expired => {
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
                json!({"error": "no one approved this run in time. Start it again to ask again", "state": run_state::EXPIRED}),
            ));
        }
        ApprovalCheck::Forbidden(reason) => {
            log_refusal(&id, "approver_not_allowed", &reason);
            return Err(forbidden(reason));
        }
        ApprovalCheck::ReadAgain => return Err(read_again(&state, &id).await?),
        ApprovalCheck::Unreadable(reason) => {
            log_refusal(&id, "plan_not_readable", &reason);
            return Err(unprocessable(json!({"error": reason})));
        }
        ApprovalCheck::Held { rule, reason } => {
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
            return Err(unprocessable(json!({
                "error": format!(
                    "This run is held: {reason}. An approval can not start it. In an emergency, an \
                     admin can start it without one: Break glass on the page of the run."
                ),
                "rule": rule,
                "reason": reason,
            })));
        }
        ApprovalCheck::BrokenPolicy => {
            log_refusal(&id, "autopilot_policy_broken", BROKEN_POLICY);
            return Err(unprocessable(
                json!({"error": format!("no one can approve this run: {BROKEN_POLICY}")}),
            ));
        }
    };

    let Some(shown) = shown else {
        return Err(read_again(&state, &id).await?);
    };
    let bound = bound_now(&state, queue, &id, principal.actor(), false).await?;
    let mut detail: Vec<String> = policy_hash
        .map(|hash| format!("policy_hash {hash}"))
        .into_iter()
        .collect();
    if let Some(binds) = binds {
        detail.push(format!("binds plan {} {binds} for this run", bound.pin));
    }
    detail.extend(who.map(str::to_string));
    let decision_row = ApprovalDecision {
        run_id: id.clone(),
        approver: approved_by,
        decision: decision::APPROVED.into(),
        note: req.note.clone(),
        decided_at_ns: now_ns(),
        outside_production,
    };
    // A note alone is the detail as it is; next to what T3 keeps, it is
    // named.
    if let Some(note) = &req.note {
        detail.push(if detail.is_empty() {
            note.clone()
        } else {
            format!("note: {note}")
        });
    }
    let detail = (!detail.is_empty()).then(|| detail.join("; "));
    let release = bound.release(&id, shown, detail, principal.actor());
    let stored = exec_write(&state, move |writer| {
        writer.approve_as_read(&decision_row, &release)
    })
    .await?;
    if let Err(error) = stored {
        return Err(not_released(&state, &id, error).await?);
    }
    dispatch_response(&state, queue, &id, None).await
}

// ---------------------------------------------------------------------------
// POST /api/runs/{id}/reject

/// Refuse the decision `how` on the run `id` to a client that says it is an
/// agent, whatever token it holds, and keep on the trail that it tried. It
/// stops no agent that hides what it is.
async fn refuse_an_agent(
    state: &ApiState,
    principal: &Principal,
    id: &str,
    how: &'static str,
) -> Result<(), ApiError> {
    if !principal.is_an_agent() {
        return Ok(());
    }
    let (run_id, actor) = (id.to_string(), principal.actor());
    let noted = exec_write(state, move |writer| {
        writer.insert_run_audit(&run_id, "agent_refused", Some(how), actor.as_deref())
    })
    .await?;
    if let Err(error) = noted {
        return Err(internal(error.to_string()));
    }
    let reason = "An agent can not decide on a run, also not for its user. Open the page of this \
                  run in Krönika and decide there.";
    log_refusal(id, "agent_not_allowed", reason);
    Err(forbidden(reason))
}

/// Whether the waiting run `id` is outside production, and why `username`
/// may not decide on it when they asked for it.
async fn place_of_run(
    state: &ApiState,
    id: &str,
    username: &str,
) -> Result<(bool, Option<String>), ApiError> {
    let (lookup, username, daemon) = (id.to_string(), username.to_string(), state.daemon());
    with_reader(&state.db_path, move |reader| {
        // The writer says that a run has no request.
        let Some(stored) = reader
            .approval_request(&lookup)
            .map_err(|e| e.to_string())?
        else {
            return Ok((false, None));
        };
        let request = crate::release::stored(reader, &daemon, &stored);
        let own = request.asked_by(&username);
        let refused = request.place.needs_another_person().filter(|_| own);
        Ok((request.place == Place::NotProduction, refused))
    })
    .await
}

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
    refuse_an_agent(&state, &principal, &id, "reject").await?;
    let approver = Approver::from(&principal);
    let (outside_production, refused) = place_of_run(&state, &id, &approver.username).await?;
    if let Some(reason) = refused {
        log_refusal(&id, "approver_not_allowed", &reason);
        return Err(forbidden(reason));
    }
    let decision_row = ApprovalDecision {
        run_id: id.clone(),
        approver: approver.username,
        decision: decision::REJECTED.into(),
        note: req.note.clone(),
        decided_at_ns: now_ns(),
        outside_production,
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
/// As an approval, it says what the admin read of the request.
#[derive(Debug, Deserialize)]
pub struct BreakGlassRequest {
    justification: String,
    pin: Option<String>,
    binding: Option<i64>,
}

/// `POST /api/runs/{id}/break-glass`: admin override of the approval and
/// its TTL (ADR-013): stamps the request `break_glass`, audits the
/// override, opens a retrospective manual-evidence draft (unscored,
/// status stays `draft`) as compliance debt, then dispatches. A plan or a
/// tool that changed since the request is a 409, as for an approval, but the
/// file of a `process` argument is bound as it is now, and the 200 lists it
/// in `changed`. It can be the script that runs. Another state of the
/// request than the admin read is a 409, and so is an approval that stands
/// and can start the run already. 403 for an admin with
/// environment scopes on a run without a binding. 400 on a justification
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
        return Err(bad_request("say why in at least 10 characters".into()));
    }
    crate::auth::scopes::authorize_run(&state, &principal, &id).await?;
    pending_run(&state, &id).await?;
    refuse_an_agent(&state, &principal, &id, "break-glass").await?;

    if let Some(reason) = no_glass_for(&state, &id, Approver::from(&principal)).await? {
        log_refusal(&id, "break_glass_not_allowed", &reason);
        return Err(forbidden(reason));
    }
    let Some(shown) = as_read(req.pin.as_ref(), req.binding) else {
        return Err(read_again(&state, &id).await?);
    };
    let held = held_under_an_approval(&state, &id, &principal, &shown).await?;
    let mut bound = bound_now(&state, queue, &id, principal.actor(), true).await?;
    let changed = std::mem::take(&mut bound.changed);

    // The override and its audit event.
    let why = req.justification.clone();
    let detail = format!("{}; note: {why}", RunPeople::BY_BREAK_GLASS);
    let release = Release {
        held,
        ..bound.release(&id, shown, Some(detail), principal.actor())
    };
    let username = principal.username.clone();
    let stored = exec_write(&state, move |writer| {
        writer.break_glass_as_read(&username, &why, &release)
    })
    .await?;
    if let Err(error) = stored {
        return Err(not_released(&state, &id, error).await?);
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
            "Approval and TTL bypassed by break-glass dispatch of run {id} (pin {pin} at that \
             moment; its audit trail has the pin that ran)"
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

    dispatch_response(&state, queue, &id, Some(changed)).await
}

/// Whether an approval of the waiting run `id` stands and `principal` could
/// still not start the run by approving it once more: a rule holds it, or
/// they asked for the run. Break-glass is the way out then.
async fn held_under_an_approval(
    state: &ApiState,
    id: &str,
    principal: &Principal,
    shown: &BoundTo,
) -> Result<bool, ApiError> {
    let lookup = id.to_string();
    let stands = with_reader(&state.db_path, move |reader| {
        reader
            .approval_stands(&lookup, now_ns())
            .map_err(|e| e.to_string())
    })
    .await?;
    if !stands {
        return Ok(false);
    }
    let run = pending_run(state, id).await?;
    let approver = Approver::from(principal);
    let checked = check_approval(state, id, &run, approver, Some(shown.clone())).await?;
    Ok(!matches!(checked, ApprovalCheck::Clear { .. }))
}

/// Why `admin` may not start the waiting run `id` without an approval. The
/// environment of an unbound run is only what its request says, so an admin
/// with environment scopes may not start it. An admin may start a run they
/// asked for: break-glass is the emergency way.
async fn no_glass_for(
    state: &ApiState,
    id: &str,
    admin: Approver,
) -> Result<Option<String>, ApiError> {
    let (lookup, daemon) = (id.to_string(), state.daemon());
    with_reader(&state.db_path, move |reader| {
        let stored = reader
            .approval_request(&lookup)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no approval request for run {lookup}"))?;
        let request = Request {
            requested_by: "",
            ..crate::release::stored(reader, &daemon, &stored)
        };
        Ok(
            crate::release::lack(&admin, &request).map(|lack| match lack {
                Lack::EveryEnvironment => format!(
                    "No admin bound the plan of this run to an environment, so {:?} is only what \
                     the request says. Ask an admin who may act in every environment: only they \
                     can start it without an approval.",
                    request.env
                ),
                other => forbidden_reason(other, &admin, &request),
            }),
        )
    })
    .await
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
    use tumult_auth::Role;
    use tumult_lake::{NewRun, Store};

    const HOUR_NS: i64 = 3_600 * 1_000_000_000;

    #[test]
    fn who_may_not_approve_is_told_why_and_whom_to_ask() {
        let request = Request {
            tier: "T3",
            env: "eu",
            bound: false,
            requested_by: "dave",
            place: Place::NotProduction,
            expires_at_ns: None,
            break_glass: false,
        };
        let bob = Approver {
            username: "bob".into(),
            role: Role::Approver,
            scopes: vec!["dev".into()],
        };
        for (lack, why, ask) in [
            (
                Lack::Role,
                "A run of tier T3 needs an admin to approve it, and your role is approver.",
                "Ask an admin to open the page of this run.",
            ),
            (
                Lack::Environment,
                "This run is for the environment \"eu\", and your user may not act there.",
                "Ask an admin who may.",
            ),
            (
                Lack::EveryEnvironment,
                "No admin bound this plan to the environment \"eu\" before, so its approval does \
                 that.",
                "Ask an admin who may act in every environment to open the page of this run.",
            ),
        ] {
            assert_eq!(
                forbidden_reason(lack, &bob, &request),
                format!("{why} {ask}")
            );
        }
    }

    #[test]
    fn business_hours_are_from_seven_to_nineteen() {
        let day = 20_000 * 24 * HOUR_NS;
        for (at, within) in [
            (7 * HOUR_NS - 1, false),
            (7 * HOUR_NS, true),
            (19 * HOUR_NS - 1, true),
            (19 * HOUR_NS, false),
        ] {
            assert_eq!(within_business_hours(day + at), within, "{at}");
        }
    }

    #[test]
    fn each_rule_that_holds_a_run_says_why_in_words() {
        for (rule, why) in [
            (gate::RULE_ENABLED, "the autopilot policy is turned off"),
            (gate::RULE_ENROLLED, "does not enroll the target"),
            (gate::RULE_NO_CONCURRENT, "another run is active"),
            (gate::RULE_DAILY_BUDGET, "the runs of the last 24 hours"),
            (
                gate::RULE_BUSINESS_HOURS,
                "outside business hours (07:00 to 19:00 UTC)",
            ),
            ("a.new_rule", "the rule a.new_rule of the autopilot policy"),
        ] {
            let reason = held_reason(rule);
            assert!(reason.contains(why), "{rule}: {reason}");
        }
    }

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
