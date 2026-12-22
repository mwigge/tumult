//! Registry reads and definition registration (`GET /api/registry*`,
//! `POST /api/runs/validate`).

use crate::error::ApiError;
use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Principal;
use crate::error::bad_request;
use crate::sql_util::with_reader;
use crate::ApiState;

/// JSON body: the experiment TOON plus optional template variables.
#[derive(Debug, Deserialize)]
pub struct ValidateRequest {
    toon: String,
    #[serde(default)]
    vars: HashMap<String, String>,
}

/// `GET /api/registry` — registered definitions (metadata only), newest
/// first: the UI's registry picker. It lists only what the run queue can
/// run, so a GameDay is not on it.
pub async fn registry_list(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let rows = with_reader(&state.db_path, |reader| {
        super::runnable::runnable_definitions(reader, 500)
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "definitions": rows})))
}

/// `GET /api/registry/{id}` — one definition including the `.toon` source
/// (the UI parses `${var}` placeholders from it for the parameter form).
pub async fn registry_detail(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let def = super::registry_or_404(&state, &id).await?;
    Ok(Json(json!({"definition": def})))
}

/// `POST /api/runs/validate` — run the full parse/resolve/validate pipeline
/// and register the definition (content-hash dedup) so it can be dry-run or
/// enqueued by `registry_id`. A definition whose objective names a retired
/// SLO, or one the lake does not keep, is not valid and is not registered.
/// Nor is one the daemon could not start: the answer then has each refusal
/// with its rule. `judged` is `false` when a placeholder has no value yet,
/// so the steps were not judged.
pub async fn validate(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<ValidateRequest>,
) -> Result<Json<Value>, ApiError> {
    if req.toon.chars().count() > 256_000 {
        return Err(bad_request("definition too large (max 256k chars)"));
    }
    let (experiment, _injected) =
        match crate::runs::prepare_for_api(&state.server_sources(), &req.toon, &req.vars) {
            Ok(prepared) => prepared,
            Err(e) => {
                return Ok(Json(json!({"valid": false, "error": e})));
            }
        };
    if let Some(refusal) = super::slo_refusal(&state, &experiment, &req.toon).await? {
        return Ok(Json(json!({"valid": false, "error": refusal})));
    }
    // A placeholder that no value fills yet leaves the verdict to the dry
    // run and the request, which have the values.
    let judged = every_placeholder_has_a_value(&req);
    if judged {
        let refusals = super::refusals_of(&state, &req.toon, &req.vars, &experiment).await?;
        if !refusals.is_empty() {
            let error = tumult_ingest::runs::Refusal::all_in_words(&refusals);
            let body = json!({"valid": false, "error": error, "refusals": refusals});
            return Ok(Json(body));
        }
    }

    let preview = match super::preview_experiment(&req.toon, &req.vars) {
        Ok(preview) => preview,
        Err(e) => return Ok(Json(json!({"valid": false, "error": e}))),
    };
    // Register through the single-writer channel (content-hash dedup).
    // The authenticated principal when auth is enabled; "api" while open.
    let registration = crate::registry::register_definition(
        &state,
        &req.toon,
        &preview.title,
        principal.actor().or_else(|| Some("api".into())),
        /* gameday */ false,
        "run registration is not wired (no ingest handle)",
    )
    .await?;
    Ok(Json(json!({
        "valid": true,
        "registry_id": registration.id,
        "name": registration.name,
        "registered": registration.registered,
        "judged": judged,
    })))
}

/// Whether the values of `req` fill every placeholder of its definition.
fn every_placeholder_has_a_value(req: &ValidateRequest) -> bool {
    tumult_core::engine::parse_experiment(&req.toon).is_ok_and(|written| {
        tumult_core::engine::validate_placeholders(&written, &req.vars).is_ok()
    })
}
