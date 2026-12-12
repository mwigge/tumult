//! GameDay endpoints (`/api/gamedays*`) — registration and inspection of
//! GameDay campaigns (schema v12 `run_registry.kind = 'gameday'`).
//!
//! Registration mirrors `POST /api/runs/validate`: each experiment TOON the
//! campaign references is run through the same parse/resolve/validate
//! pipeline and registered (content-hash dedup, `kind` NULL = experiment),
//! then the campaign itself is registered with `kind = 'gameday'`. The
//! gameday's `definition_toon` cell holds a JSON envelope:
//! `{"toon": <campaign toon>, "experiments": [{path, registry_id}]}` — the
//! resolved mapping the campaign runner (separate change) dispatches from.

use crate::error::ApiError;
use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Principal;
use crate::error::{bad_request, conflict, forbidden, not_found, unavailable};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// JSON body for `POST /api/gamedays/validate`: the campaign TOON plus its
/// referenced experiment TOONs keyed by the exact `path` strings the
/// campaign uses.
#[derive(Debug, Deserialize)]
pub struct ValidateGameDayRequest {
    toon: String,
    #[serde(default)]
    experiments: HashMap<String, String>,
}

/// The resolved experiment mapping inside a gameday's JSON envelope.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GameDayStep {
    path: String,
    registry_id: String,
}

/// `POST /api/gamedays/validate` — parse the campaign, validate and register
/// every referenced experiment (deduped), and register the campaign itself.
/// Returns the gameday registry id and the ordered experiment steps.
pub async fn validate(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<ValidateGameDayRequest>,
) -> Result<Json<Value>, ApiError> {
    if req.toon.chars().count() > 256_000 {
        return Err(bad_request("gameday too large (max 256k chars)"));
    }
    let gameday: tumult_core::types::GameDay = toon_format::decode_default(&req.toon)
        .map_err(|e| bad_request(format!("gameday does not parse: {e}")))?;
    if gameday.experiments.is_empty() {
        return Err(bad_request("gameday has no experiments"));
    }
    tumult_core::engine::validate_gameday_requirements(&gameday)
        .map_err(|e| bad_request(e.to_string()))?;
    if let Some(plan) = &gameday.plan {
        plan.check().map_err(bad_request)?;
    }
    // Every referenced path must come with its TOON; validate each through
    // the normal run pipeline, with the SLOs its objectives name, before
    // anything is registered.
    for step in &gameday.experiments {
        let path = step.path.to_string_lossy().into_owned();
        let Some(toon) = req.experiments.get(&path) else {
            return Err(bad_request(format!(
                "experiment {path:?} referenced by the gameday was not supplied"
            )));
        };
        let (experiment, _) = crate::runs::prepare_for_api(toon, &HashMap::new())
            .map_err(|e| bad_request(format!("experiment {path:?}: {e}")))?;
        if let Some(refusal) = crate::runs::slo_refusal(&state, &experiment).await? {
            return Err(bad_request(format!("experiment {path:?}: {refusal}")));
        }
    }

    // Register each experiment (content-hash dedup, kind NULL = experiment).
    let mut steps = Vec::with_capacity(gameday.experiments.len());
    for step in &gameday.experiments {
        let path = step.path.to_string_lossy().into_owned();
        let toon = req.experiments[&path].clone();
        let experiment =
            crate::runs::preview_experiment(&toon, &HashMap::new()).map_err(bad_request)?;
        let registration = crate::registry::register_definition(
            &state,
            &toon,
            &experiment.title,
            principal.actor(),
            /* gameday */ false,
            "gameday registration is not wired (no ingest handle)",
        )
        .await?;
        steps.push(GameDayStep {
            path,
            registry_id: registration.id,
        });
    }

    // Register the campaign envelope itself (kind = 'gameday'). The
    // scoring config rides along so the supervisor needs no TOON parse.
    let envelope =
        json!({"toon": req.toon, "experiments": steps, "scoring": gameday.scoring}).to_string();
    let gameday_id = crate::registry::register_definition(
        &state,
        &envelope,
        &gameday.title,
        principal.actor(),
        true,
        "gameday registration is not wired (no ingest handle)",
    )
    .await?;
    Ok(Json(json!({
        "valid": true,
        "gameday_registry_id": gameday_id.id,
        "experiments": steps,
    })))
}

/// `GET /api/gamedays` — registered campaigns (metadata only), newest first.
pub async fn list(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let rows = with_reader(&state.db_path, |reader| {
        reader
            .query_json_rows(crate::sql::GAMEDAYS)
            .map_err(|e| e.to_string())
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "gamedays": rows})))
}

/// Fetch one gameday registry row, or a 404 response.
async fn gameday_or_404(state: &ApiState, id: &str) -> Result<Value, ApiError> {
    if id.chars().count() > 100 {
        return Err(bad_request("gameday id too long"));
    }
    let lookup = id.to_string();
    let rows = with_reader(&state.db_path, move |reader| {
        reader
            .query_json_rows_bound(GAMEDAY, &[lookup.as_str()])
            .map_err(|e| e.to_string())
    })
    .await?;
    rows.into_iter()
        .next()
        .ok_or_else(|| not_found("unknown gameday"))
}

/// `GET /api/gamedays/{id}` — the parsed campaign plan: title, description,
/// tags, regulatory mapping, scoring thresholds, and the ordered experiment
/// steps with their registry ids and names.
pub async fn detail(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let row = gameday_or_404(&state, &id).await?;
    let envelope: Value = serde_json::from_str(row["definition_toon"].as_str().unwrap_or("{}"))
        .map_err(|e| internal(e.to_string()))?;
    let gameday: tumult_core::types::GameDay =
        toon_format::decode_default(envelope["toon"].as_str().unwrap_or_default())
            .map_err(|e| internal(format!("stored gameday failed to re-parse: {e}")))?;
    // Resolve step names from the registry (the campaign TOON only has paths).
    let steps = envelope["experiments"].clone();
    let step_ids: Vec<String> = steps
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s["registry_id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let names = with_reader(&state.db_path, move |reader| {
        let mut out = HashMap::new();
        for id in step_ids {
            if let Ok(Some(def)) = reader.registry_definition(&id) {
                out.insert(id, def.name);
            }
        }
        Ok(out)
    })
    .await?;
    let experiments: Vec<Value> = gameday
        .experiments
        .iter()
        .zip(steps.as_array().into_iter().flatten())
        .map(|(step, resolved)| {
            let registry_id = resolved["registry_id"].as_str().unwrap_or_default();
            json!({
                "path": step.path,
                "compliance_maps": step.compliance_maps,
                "registry_id": registry_id,
                "name": names.get(registry_id),
            })
        })
        .collect();
    Ok(Json(json!({
        "id": row["id"],
        "title": gameday.title,
        "description": gameday.description,
        "tags": gameday.tags,
        "regulatory": gameday.regulatory,
        "scoring": gameday.scoring,
        "plan": gameday.plan,
        "experiments": experiments,
        "registered_at_ns": row["registered_at_ns"],
        "registered_by": row["registered_by"],
    })))
}

/// JSON body for `POST /api/gamedays/{id}/runs`.
#[derive(Debug, Deserialize)]
pub struct CreateCampaignRequest {
    #[serde(default = "default_env")]
    env: String,
}

fn default_env() -> String {
    "dev".into()
}

/// `POST /api/gamedays/{id}/runs {env?}` — start a campaign: a parent run
/// the daemon's gameday supervisor advances through the campaign's
/// experiments as sequential child runs (each with the campaign's env, so
/// tier classification and approvals apply per step). 409 while another
/// campaign of the same gameday is active — the check rides the same
/// single-writer closure as the insert, so two concurrent launches cannot
/// both win. A scoped principal may only launch into its own environments:
/// any other `env` is a 403.
pub async fn start_campaign(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<CreateCampaignRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    if !principal.env_allowed(&req.env) {
        return Err(forbidden(format!(
            "environment {:?} is outside the principal's scopes",
            req.env
        )));
    }
    let row = gameday_or_404(&state, &id).await?;
    let envelope: Value = serde_json::from_str(row["definition_toon"].as_str().unwrap_or("{}"))
        .map_err(|e| internal(e.to_string()))?;
    for step in envelope["experiments"].as_array().into_iter().flatten() {
        let definition =
            crate::runs::registry_or_404(&state, step["registry_id"].as_str().unwrap_or_default())
                .await?;
        let (experiment, injected) =
            crate::runs::prepare_for_api(&definition.definition_toon, &HashMap::new())
                .map_err(bad_request)?;
        tumult_ingest::execution_policy::classify_execution(
            &state.db_path,
            &experiment,
            &injected,
            &req.env,
            None,
            !principal.env_scopes.is_empty(),
        )
        .map_err(forbidden)?;
    }
    let steps = envelope["experiments"].as_array().map_or(0, Vec::len);

    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable("run creation is not wired (no ingest handle)"));
    };
    let run_id = uuid::Uuid::new_v4().to_string();
    let new_run = tumult_lake::NewRun {
        id: run_id.clone(),
        registry_id: id,
        params_json: Some(json!({"env": req.env}).to_string()),
        queued_at_ns: now_ns(),
        actor: principal.actor(),
    };
    // Check-and-insert on the single writer: the conflict check cannot race
    // another launch because every write is serialized through this channel.
    let conflicted = std::sync::Arc::new(std::sync::Mutex::new(false));
    let conflicted2 = std::sync::Arc::clone(&conflicted);
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            if writer
                .active_gameday_campaign(&new_run.registry_id)
                .map_err(|e| e.to_string())?
                .is_some()
            {
                *conflicted2.lock().unwrap_or_else(|e| e.into_inner()) = true;
                return Ok(());
            }
            writer.insert_run(&new_run).map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    if *conflicted.lock().unwrap_or_else(|e| e.into_inner()) {
        return Err(conflict("a campaign is already active for this gameday"));
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"run_id": run_id, "state": "queued", "steps": steps})),
    ))
}

/// The registered GameDay `row` as its plan.
fn plan_of(row: &Value) -> Result<tumult_core::types::GameDay, String> {
    let envelope: Value = serde_json::from_str(row["definition_toon"].as_str().unwrap_or("{}"))
        .map_err(|e| e.to_string())?;
    toon_format::decode_default(envelope["toon"].as_str().unwrap_or_default())
        .map_err(|e| format!("stored gameday failed to re-parse: {e}"))
}

/// The campaigns of `rows` that `principal` may see: every one for a
/// principal with no environment scope, else those of its environments.
fn visible(principal: &Principal, rows: &[Value]) -> Vec<crate::gameday_score::Campaign> {
    crate::gameday_score::campaigns(rows)
        .into_iter()
        .filter(|campaign| principal.env_allowed(campaign.env.as_deref().unwrap_or("dev")))
        .collect()
}

/// `GET /api/gamedays/{id}/scoreboard`: the campaigns of one GameDay,
/// newest first, each finished one with its score against the bar of
/// 0.90 (for a campaign that stopped, times the share of its plan that
/// ran, and where it stopped), its medal, its change since the campaign
/// before and the achievements it earned; and every achievement of the
/// GameDay. The score
/// is computed from the runs of the campaign by the rules of
/// `tumult gameday run` (see `gameday_score`).
pub async fn scoreboard(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let row = gameday_or_404(&state, &id).await?;
    let gameday = plan_of(&row).map_err(internal)?;
    let rows = with_reader(&state.db_path, move |reader| {
        reader
            .query_json_rows_bound(crate::gameday_score::CAMPAIGN_STEPS, &[id.as_str()])
            .map_err(|e| e.to_string())
    })
    .await?;
    let campaigns = visible(&principal, &rows);
    Ok(Json(crate::gameday_score::scoreboard(
        &gameday,
        &campaigns,
        &state.org(),
    )))
}

/// `GET /api/gamedays/board`: every GameDay with its latest and its best
/// score, and the teams of the org file ranked by the points their
/// experiments earned in finished campaigns: 1 for a step that came to a
/// verdict, 2 more when it passed (in a campaign that stopped, times the
/// share of its plan that ran, rounded down), 1 more when it recovered
/// within its target.
pub async fn board(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let (days, rows) = with_reader(&state.db_path, |reader| {
        let days = reader
            .query_json_rows(GAMEDAY_PLANS)
            .map_err(|e| e.to_string())?;
        let rows = reader
            .query_json_rows(crate::gameday_score::ALL_CAMPAIGN_STEPS)
            .map_err(|e| e.to_string())?;
        Ok((days, rows))
    })
    .await?;
    let gamedays: Vec<(String, String, tumult_core::types::GameDay)> = days
        .iter()
        .filter_map(|row| {
            let plan = plan_of(row).ok()?;
            Some((
                row["id"].as_str()?.to_string(),
                row["name"].as_str().unwrap_or_default().to_string(),
                plan,
            ))
        })
        .collect();
    let campaigns = visible(&principal, &rows);
    Ok(Json(crate::gameday_score::board(
        &gamedays,
        &campaigns,
        &state.org(),
    )))
}

/// Every GameDay with its definition, newest first.
const GAMEDAY_PLANS: &str = "SELECT id, name, definition_toon FROM run_registry \
    WHERE kind = 'gameday' ORDER BY registered_at_ns DESC LIMIT 500";

/// The gameday definition with the id `?`.
const GAMEDAY: &str = "SELECT * FROM run_registry WHERE id = ? AND kind = 'gameday'";

/// The statements of the gamedays, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![GAMEDAY, GAMEDAY_PLANS]
}
