//! The execution bindings over the API (`/api/bindings`), which Krönika
//! calls allowed tests: an admin lets one test, with its values, run in one
//! environment and on one target.
//!
//! The caller names the test, never a fingerprint: the daemon resolves the
//! plan as a dry run does and binds that. No answer and no log line holds
//! the fingerprint. Outside production a run of an allowed test starts with no
//! approval, when its fault can be undone. A binding made here proves nothing
//! of the place: the operator says that it is not production (see
//! [`tumult_ingest::own_run`]), so an admin gains nothing alone.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_ingest::alone::Ending;
use tumult_ingest::bindings::{self, Binding, NotChanged};
use tumult_ingest::execution_policy::{Judged, Waits};
use tumult_ingest::own_run::Place;

use crate::auth::Principal;
use crate::error::{bad_request, conflict, forbidden, not_found, ApiError};
use crate::sql_util::{internal, now_ns};
use crate::ApiState;

/// JSON body of `POST /api/bindings`: the run that the admin saw in a dry
/// run. Any other field, such as a fingerprint, is a 422.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindRequest {
    registry_id: String,
    #[serde(default)]
    vars: HashMap<String, String>,
    env: String,
    target: Option<String>,
    /// The preview token of the dry run, when the caller made one: another
    /// plan than the one that was seen is not bound.
    execution_hash: Option<String>,
}

/// Whether `principal` may change the bindings: a person who is an admin of
/// every environment.
pub(crate) fn may_change(principal: &Principal) -> bool {
    principal.role == Role::Admin && principal.env_scopes.is_empty() && !principal.is_an_agent()
}

/// Refuse `principal` when they may not change the bindings.
fn require_a_person_who_may(principal: &Principal) -> Result<(), ApiError> {
    if may_change(principal) {
        return Ok(());
    }
    let (reason, words) = if principal.is_an_agent() {
        (
            "agent_not_allowed",
            "An agent can not change which tests are allowed, also not for its user. Open the \
             page Approvals in Krönika and decide there.",
        )
    } else {
        (
            "not_an_admin_of_every_environment",
            "You can not change which tests are allowed: only an admin who may act in every \
             environment can. Ask one of them.",
        )
    };
    tracing::warn!(
        name: "binding.refused",
        { enduser.name = %principal.username, tumult.refusal.reason = reason },
        "a change of the execution bindings was refused"
    );
    Err(forbidden(words))
}

/// The answer for a change that did not happen.
fn not_changed(why: &NotChanged) -> ApiError {
    match why {
        NotChanged::Unknown => not_found(why.to_string()),
        _ => conflict(why.to_string()),
    }
}

/// Run `work`, which reads or writes the bindings file, off the threads of
/// the server.
async fn on_the_file<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| internal(format!("the bindings file task failed: {e}")))
}

/// `binding` as an answer gives it: without its fingerprint. `id` is `null`
/// for a line that the operator wrote, which nobody can remove here.
fn shown(binding: &Binding) -> Value {
    let id = binding.id.as_ref().filter(|_| binding.bound_by.is_some());
    json!({
        "id": id,
        "name": binding.name,
        "registry_id": binding.registry_id,
        "version": binding.version,
        "env": binding.env,
        "target": binding.target,
        "bound_by": binding.bound_by,
        "bound_at_ns": binding.bound_at_ns,
        "with_token": binding.with_token,
        "vars": binding.vars,
    })
}

/// `POST /api/bindings` — let a test run in one environment and on one
/// target. The daemon resolves the plan as a dry run does. A plan it would
/// refuse is a 422 with its `refusals`, and is not bound. So is one that names
/// another environment, or calls a fault a probe. 201 with the
/// `binding`; for a plan that is bound there already, a 200 with that
/// binding. 409 when
/// the list is a file of the operator, or when `execution_hash` is of
/// another plan. Only a person who is an admin of every environment may.
pub async fn create(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<BindRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_a_person_who_may(&principal)?;
    let env = req.env.trim().to_string();
    if env.is_empty() {
        return Err(bad_request(
            "The name of the environment is empty. Give the environment the test may run in, \
             such as dev.",
        ));
    }
    let target = req.target.as_deref();
    let def =
        crate::runs::registry_or_404(&state, &principal, &req.registry_id, Some(&env), target)
            .await?;
    crate::runs::require_runnable(&state, &def).await?;
    let (sha256, tools) = crate::runs::plan_to_bind(&state, &def, &req.vars, &env).await?;
    if let Some(expected) = req.execution_hash.as_deref() {
        crate::runs::require_the_seen_plan(expected, &sha256, &env, target)?;
    }
    let new = Binding {
        sha256,
        env,
        target: req.target,
        id: Some(uuid::Uuid::new_v4().to_string()),
        // While sign-in is off there is one identity, and it has a name too:
        // a line without one would be a word of the operator.
        bound_by: Some(crate::release::Approver::from(&principal).username),
        bound_at_ns: Some(now_ns()),
        name: Some(def.name),
        registry_id: Some(def.id),
        version: Some(def.content_hash),
        tools: Some(tools),
        with_token: principal.by_token,
        vars: req.vars.into_iter().collect(),
    };
    let db_path = std::sync::Arc::clone(&state.db_path);
    let (binding, changed) = on_the_file(move || bindings::add(&db_path, new))
        .await?
        .map_err(|why| not_changed(&why))?;
    if changed {
        log_the_change(&principal, "made", &binding);
    }
    let status = if changed {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(json!({"binding": shown(&binding)}))))
}

/// The line in the log for a change of the bindings: who, and what, with no
/// fingerprint.
fn log_the_change(principal: &Principal, change: &str, binding: &Binding) {
    tracing::info!(
        name: "binding.changed",
        {
            enduser.id = principal.user_id.as_str(),
            enduser.name = principal.username.as_str(),
            tumult.binding.change = change,
            tumult.binding.id = binding.id.as_deref(),
            tumult.binding.made_by = binding.bound_by.as_deref(),
            tumult.registry.id = binding.registry_id.as_deref(),
            tumult.environment = binding.env.as_str(),
            tumult.target = binding.target.as_deref(),
            tumult.binding.with_token = principal.by_token,
        },
        "the execution bindings changed"
    );
}

/// `GET /api/bindings` — the bindings of the environments of the caller,
/// without fingerprints. `you_may_change` says whether the caller may make
/// and remove one, `kept_by_operator` whether the list is a file that only
/// the operator changes, and `daemon_environment` where the operator says
/// that the daemon runs.
pub async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let db_path = std::sync::Arc::clone(&state.db_path);
    let all = on_the_file(move || bindings::load(&db_path))
        .await?
        .map_err(conflict)?;
    let seen: Vec<Value> = all
        .iter()
        .filter(|binding| principal.env_allowed(&binding.env))
        .map(shown)
        .collect();
    let of_the_operator = bindings::is_kept_by_the_operator();
    let environment = state.daemon().environment;
    let how = environment.is_none().then_some(Place::HOW_TO_START_ALONE);
    Ok(Json(json!({
        "count": seen.len(),
        "bindings": seen,
        "kept_by_operator": of_the_operator,
        "you_may_change": may_change(&principal) && !of_the_operator,
        "daemon_environment": environment,
        "how_to_start_alone": how,
    })))
}

/// `POST /api/bindings/{id}/delete` — remove a binding that an admin made
/// here. The next run of its plan is unbound. A line that the operator wrote
/// stays, and is a 409.
pub async fn delete(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_a_person_who_may(&principal)?;
    let db_path = std::sync::Arc::clone(&state.db_path);
    let binding = on_the_file(move || bindings::remove(&db_path, &id))
        .await?
        .map_err(|why| not_changed(&why))?;
    log_the_change(&principal, "removed", &binding);
    Ok(Json(json!({"ok": true})))
}

/// What a dry run says of the binding of its plan. `allowed_here` is whether
/// the plan is bound to the environment and the target, with the tools it has
/// now. The others are what a run waits for with that binding, or once an
/// admin makes one here: `tier`, `needs_approval`, `approver_role`,
/// `needs_another_person`, why the one who asks could not approve it, and
/// `stops`, what of the plan holds it, with what to change, and `ends`, how the
/// fault of a run that starts alone ends.
///
/// `changed` is what changed since an admin allowed the test.
/// `how_to_start_alone` is the setting that is missing when the operator says
/// nothing of the place, and `you_may_change` whether the caller can bind it
/// now.
pub(crate) fn of_a_dry_run(
    principal: &Principal,
    judged: Option<&Judged>,
    once_allowed: Waits,
    place: &Place,
    daemon: Option<&str>,
) -> Value {
    let of_the_operator = bindings::is_kept_by_the_operator();
    let here = judged.filter(|judged| judged.is_allowed);
    let changed = judged.filter(|judged| !judged.is_allowed);
    let waits = here.map_or(once_allowed, |here| here.waits(principal.is_an_agent()));
    let role = waits
        .needs_approval
        .then(|| crate::release::approver_role(waits.tier.as_str()).as_str());
    let may_be_named = daemon.is_none() && !matches!(place, Place::Production(_));
    let how = (may_be_named && waits.needs_approval).then_some(Place::HOW_TO_START_ALONE);
    json!({
        "allowed_here": here.is_some(),
        "changed": changed.map(|judged| &judged.stops),
        "tier": waits.tier.as_str(),
        "needs_approval": waits.needs_approval,
        "approver_role": role,
        "needs_another_person": place.needs_another_person().filter(|_| waits.needs_approval),
        "stops": waits.stops,
        "ends": waits.ends.map(Ending::in_words),
        "how_to_start_alone": how,
        "kept_by_operator": of_the_operator,
        "you_may_change": may_change(principal) && !of_the_operator,
    })
}
