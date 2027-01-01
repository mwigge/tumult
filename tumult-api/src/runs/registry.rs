//! Registry reads and definition registration (`GET /api/registry*`,
//! `POST /api/runs/validate`).

use crate::error::ApiError;
use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_core::types::Experiment;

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

/// The most files the registry lists, and the most drafts beside them.
const LISTED: u32 = 500;

/// `GET /api/registry` — registered definitions (metadata only), newest
/// first: the UI's registry picker. It lists only what the run queue can
/// run, so a GameDay is not on it. A definition that is only a draft has its
/// `draft`, with the `id` and the `environment`, and is listed for those who
/// see that environment.
pub async fn registry_list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let rows = with_reader(&state.db_path, move |reader| {
        reader
            .runnable_definitions(LISTED, &principal.env_scopes)
            .map_err(|e| e.to_string())
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "definitions": rows})))
}

/// `GET /api/registry/{id}` — one definition including the `.toon` source
/// (the UI parses `${var}` placeholders from it for the parameter form).
pub async fn registry_detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let def = super::registry_or_404(&state, &principal, &id, None, None).await?;
    let suggested = super::suggested_environment(
        &principal,
        super::environment_of(&def.definition_toon),
        &state,
    );
    Ok(Json(
        json!({"definition": def, "suggested_environment": suggested}),
    ))
}

/// `POST /api/runs/validate` — run the full parse/resolve/validate pipeline
/// and register the definition (content-hash dedup) so it can be dry-run or
/// enqueued by `registry_id`. A definition whose objective names a retired
/// SLO, or one the lake does not keep, is not valid and is not registered.
/// Nor is one the daemon could not start: the answer then has each refusal
/// with its rule. `warnings` holds what to write now when the definition is
/// in a form that a later release will not read.
pub async fn validate(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<ValidateRequest>,
) -> Result<Json<Value>, ApiError> {
    if req.toon.chars().count() > 256_000 {
        return Err(bad_request("definition too large (max 256k chars)"));
    }
    let preview = match checked(&state, &req.toon, &req.vars).await? {
        Ok(preview) => preview,
        Err(refused) => return Ok(Json(refused)),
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
        "warnings": Vec::from_iter(super::old_form(&req.toon)),
    })))
}

/// The definition `toon` with the values `vars`, as a page shows it, when it
/// passes every check the daemon makes before it keeps one; else the answer
/// that says why not. A file and a draft go through the same checks.
pub(crate) async fn checked(
    state: &ApiState,
    toon: &str,
    vars: &HashMap<String, String>,
) -> Result<Result<Experiment, Value>, ApiError> {
    let not_valid = |error: String| Ok(Err(json!({"valid": false, "error": error})));
    let prepared = super::prepared(state, toon, vars).await?;
    let (experiment, _injected) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return not_valid(error),
    };
    // A placeholder that no value fills ends here, so the judge gets a plan
    // with every value.
    match super::previewed(toon, vars).await? {
        Ok(preview) => judged(state, toon, vars, &experiment, preview).await,
        Err(error) => not_valid(error),
    }
}

/// [`checked`] for the draft `toon` of a suggestion, which no one asked to run
/// yet: no secret is read of this server, and one that the tool policy does not
/// list is no reason against the draft. Its start is refused until then.
pub(crate) async fn checked_unread(
    state: &ApiState,
    toon: &str,
) -> Result<Result<Experiment, Value>, ApiError> {
    let vars = HashMap::new();
    match super::previewed(toon, &vars).await? {
        Ok(preview) => judged(state, toon, &vars, &preview.clone(), preview).await,
        Err(error) => Ok(Err(json!({"valid": false, "error": error}))),
    }
}

/// `preview`, when the daemon could start `experiment`, the plan of `toon` with
/// its values; else the answer that says why not.
async fn judged(
    state: &ApiState,
    toon: &str,
    vars: &HashMap<String, String>,
    experiment: &Experiment,
    preview: Experiment,
) -> Result<Result<Experiment, Value>, ApiError> {
    if let Some(refusal) = super::slo_refusal(state, experiment, toon).await? {
        return Ok(Err(json!({"valid": false, "error": refusal})));
    }
    let refusals = super::refusals_of(state, toon, vars, experiment, None).await?;
    if refusals.is_empty() {
        return Ok(Ok(preview));
    }
    let error = tumult_ingest::runs::Refusal::all_in_words(&refusals);
    Ok(Err(
        json!({"valid": false, "error": error, "refusals": refusals}),
    ))
}
