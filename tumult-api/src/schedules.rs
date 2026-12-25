//! Schedule CRUD endpoints (`/api/schedules*`) — interval-based recurring
//! runs (schema v10 `run_schedules`; the daemon's schedule scheduler fires
//! them). Reads run on a fresh read-only connection; mutations ride the
//! daemon's single-writer channel.

use crate::error::ApiError;
use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::ScheduleRow;

use crate::auth::Principal;
use crate::error::{bad_request, forbidden, not_found, unavailable};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// Fire-interval bounds: below 60s the 30s scheduler tick cannot keep up
/// meaningfully; above 30 days is almost certainly a typo.
const MIN_INTERVAL_S: i64 = 60;
const MAX_INTERVAL_S: i64 = 30 * 86_400;

/// One schedule as JSON, with the registry name joined for display.
fn schedule_json(s: &ScheduleRow, definition_name: Option<&str>) -> Value {
    json!({
        "id": s.id,
        "name": s.name,
        "registry_id": s.registry_id,
        "definition_name": definition_name,
        "interval_s": s.interval_s,
        "vars_json": s.vars_json,
        "env": s.environment(),
        "env_stated": !s.env.is_empty(),
        "target": s.target,
        "enabled": s.enabled,
        "next_run_at_ns": s.next_run_at_ns,
        "last_run_at_ns": s.last_run_at_ns,
        "last_run_id": s.last_run_id,
        "created_by": s.created_by,
        "created_at_ns": s.created_at_ns,
    })
}

/// Fetch one schedule by id, or a 404 response.
async fn schedule_or_404(
    state: &ApiState,
    principal: &Principal,
    id: &str,
) -> Result<ScheduleRow, ApiError> {
    if id.chars().count() > 100 {
        return Err(bad_request("schedule id too long"));
    }
    let lookup = id.to_string();
    let found = with_reader(&state.db_path, move |reader| {
        Ok(reader
            .list_schedules()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|s| s.id == lookup))
    })
    .await?;
    found
        .filter(|s| principal.env_allowed(s.environment()))
        .ok_or_else(|| not_found("unknown schedule"))
}

/// `GET /api/schedules` — every schedule with its definition name and the
/// state of its last run (`last_run_state`), ordered by name.
pub async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let rows = with_reader(&state.db_path, move |reader| {
        let mut out = Vec::new();
        for s in reader.list_schedules().map_err(|e| e.to_string())? {
            if !principal.env_allowed(s.environment()) {
                continue;
            }
            let definition = reader
                .registry_definition(&s.registry_id)
                .map_err(|e| e.to_string())?;
            let definition = definition
                .as_ref()
                .map(|definition| definition.name.as_str());
            let mut told = schedule_json(&s, definition);
            told["last_run_state"] = match &s.last_run_id {
                Some(id) => reader
                    .run_get(id)
                    .map_err(|e| e.to_string())?
                    .map_or(Value::Null, |run| run["state"].clone()),
                None => Value::Null,
            };
            out.push(told);
        }
        Ok(out)
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "schedules": rows})))
}

/// JSON body for `POST /api/schedules`.
#[derive(Debug, Deserialize)]
pub struct CreateScheduleRequest {
    name: String,
    registry_id: String,
    interval_s: i64,
    #[serde(default)]
    vars: HashMap<String, String>,
    #[serde(default)]
    env: crate::asked_env::AskedEnv,
    #[serde(default)]
    target: Option<String>,
}

/// `POST /api/schedules` — create an enabled interval schedule. Validates
/// the interval bounds, that the registry id resolves, and that the
/// definition resolves with the supplied variables (the same pipeline the
/// scheduler fires, so a bad schedule fails fast with 400 instead of
/// erroring every tick). A plan the daemon could not start, as the tool
/// policy refuses a step or a program is missing, is a 422 with each
/// refusal, as for a run. A GameDay is a 422: it does not run on a
/// schedule. The first fire is one interval from creation.
/// A scoped principal may only schedule into its own environments: any
/// other `env` is a 403.
pub async fn create(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<CreateScheduleRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    if !principal.env_allowed(&req.env) {
        return Err(forbidden(format!(
            "environment {:?} is outside the principal's scopes",
            req.env.name
        )));
    }
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err(bad_request("name must not be empty"));
    }
    if name.chars().count() > 100 {
        return Err(bad_request("name too long (max 100 chars)"));
    }
    if !(MIN_INTERVAL_S..=MAX_INTERVAL_S).contains(&req.interval_s) {
        return Err(bad_request(format!(
            "interval_s must be between {MIN_INTERVAL_S} and {MAX_INTERVAL_S} seconds"
        )));
    }
    let def = crate::runs::registry_or_404(
        &state,
        &principal,
        &req.registry_id,
        Some(&*req.env),
        req.target.as_deref(),
    )
    .await?;
    crate::runs::require_runnable(&state, &def).await?;
    let (experiment, injected) = crate::runs::prepared(&state, &def.definition_toon, &req.vars)
        .await?
        .map_err(bad_request)?;
    refuse_a_fault_of_an_agent(&principal, &experiment)?;
    let refusals = crate::runs::refusals_of(
        &state,
        &def.definition_toon,
        &req.vars,
        &experiment,
        Some(&*req.env),
    )
    .await?;
    if !refusals.is_empty() {
        return Err(crate::runs::can_not_start(&refusals));
    }
    tumult_ingest::execution_policy::classify_execution(
        &state.db_path,
        &experiment,
        &injected,
        &req.env,
        req.target.as_deref(),
        !principal.env_scopes.is_empty(),
        state.daemon().environment.as_deref(),
    )
    .map_err(forbidden)?;

    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "schedule storage is not wired (no ingest handle)",
        ));
    };
    let vars_json = if req.vars.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&req.vars).unwrap_or_default())
    };
    let now = now_ns();
    let row = ScheduleRow {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        registry_id: def.id,
        interval_s: req.interval_s,
        vars_json,
        // Empty: the runs go to `dev`, and no one said so.
        env: if req.env.stated {
            req.env.name
        } else {
            String::new()
        },
        target: req.target,
        enabled: true,
        next_run_at_ns: now + req.interval_s * 1_000_000_000,
        last_run_at_ns: None,
        last_run_id: None,
        created_by: principal.actor(),
        created_at_ns: now,
    };
    let row2 = row.clone();
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer.create_schedule(&row2).map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok((
        StatusCode::CREATED,
        Json(schedule_json(&row, Some(&def.name))),
    ))
}

/// What an agent reads that may not let a schedule run a fault.
const NOT_FOR_AN_AGENT: &str =
    "An agent can not make a schedule of a test with a fault, or turn a schedule on: its runs could \
     start without a person who looks at them. Open the page Schedules in Krönika and do it there.";

/// Refuse a schedule of a plan with a fault to an agent. A run that an agent
/// asks for waits for a person, and the runs of a schedule may not.
fn refuse_a_fault_of_an_agent(
    principal: &Principal,
    experiment: &tumult_core::types::Experiment,
) -> Result<(), ApiError> {
    if !principal.is_an_agent() || experiment.only_measures() {
        return Ok(());
    }
    Err(forbidden(NOT_FOR_AN_AGENT))
}

/// JSON body for `POST /api/schedules/{id}/enable`.
#[derive(Debug, Deserialize)]
pub struct EnableScheduleRequest {
    enabled: bool,
}

/// `POST /api/schedules/{id}/enable {enabled}` — flip a schedule on or off.
pub async fn set_enabled(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<EnableScheduleRequest>,
) -> Result<Json<Value>, ApiError> {
    schedule_or_404(&state, &principal, &id).await?;
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "schedule storage is not wired (no ingest handle)",
        ));
    };
    let enabled = req.enabled;
    if enabled && principal.is_an_agent() {
        return Err(forbidden(NOT_FOR_AN_AGENT));
    }
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer
                .set_schedule_enabled(&id, enabled)
                .map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok(Json(json!({"ok": true})))
}

/// `POST /api/schedules/{id}/delete` — remove a schedule. Runs it already
/// fired are untouched.
pub async fn delete(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    schedule_or_404(&state, &principal, &id).await?;
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "schedule storage is not wired (no ingest handle)",
        ));
    };
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer.delete_schedule(&id).map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok(Json(json!({"ok": true})))
}
