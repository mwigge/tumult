//! The drafts of experiments: what the generator suggests, and what a user,
//! most often through an agent, made of a suggestion for a person to read.
//!
//! * `GET /api/candidates` (Viewer): the faults worth a run on the targets of
//!   the environments the caller sees, each with why and where its values
//!   came from ([`tumult_intelligence::generator`]), and the `drafts` made
//!   of it.
//! * `GET /api/candidates/{id}` (Viewer): one candidate as its draft would be,
//!   with nothing kept, for a person who looks before they ask for a run.
//! * `POST /api/drafts` (Operator): the draft of one candidate. The body
//!   names the candidate and the few values its fault lets a caller set, and
//!   no path, program, address or text of its own. The draft goes through
//!   the checks of `POST /api/runs/validate`.
//! * `GET /api/drafts/{id}` (Viewer): a draft with its text, its reasons, its
//!   versions, what a person has to do, and what came of it
//!   ([`crate::backlog`]). `version` names one; without it the answer is the
//!   version that was asked for last, as the answer that made it said.
//!
//! A draft is a definition of the registry with the kind `draft`, beside a
//! file of the same text that someone registers. Who sees
//! its environment sees it; to anyone else it does not exist, here, in the
//! registry and in a request for a run. It is asked for as any run is, in
//! its own environment only. Making one starts nothing and approves nothing.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_intelligence::generator::{Candidate, Lake, NotDrafted, DEFAULT_LIMIT, MAX_LIMIT};
use tumult_lake::{DraftOf, KeptDraft, NewDraft, RegisteredDefinition, StoreError, StoredDraft};

use crate::auth::Principal;
use crate::error::{bad_request, not_found, store_error, unavailable, unprocessable, ApiError};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// The longest id of a candidate or a draft that is looked up.
const MAX_ID_CHARS: usize = 100;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CandidatesQuery {
    env: Option<String>,
    limit: Option<usize>,
}

/// What a caller may say of a draft: which candidate, and how hard or how
/// long its fault acts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DraftRequest {
    candidate: String,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

/// The lake as the generator reads it for the environments `envs`.
pub(crate) async fn read_lake(state: &ApiState, envs: Vec<String>) -> Result<Lake, ApiError> {
    let path = state.db_path.as_ref().clone();
    let readers = state.connectors.readers();
    tokio::task::spawn_blocking(move || Lake::read_beside(&path, &envs, readers.as_ref()))
        .await
        .map_err(|e| internal(format!("the generator failed: {e}")))?
        .map_err(internal)
}

/// `GET /api/candidates`: see the module docs.
pub(crate) async fn candidates(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<CandidatesQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(bad_request(format!("limit is 1 to {MAX_LIMIT}")));
    }
    let envs = crate::handlers::risks::envs_for(&principal, query.env)?;
    let drafts = crate::backlog::by_candidate(&state, envs.clone()).await?;
    let lake = read_lake(&state, envs).await?;
    let mut found = tokio::task::spawn_blocking(move || {
        let generated = lake.suggest(limit);
        json!({
            "targets": lake.targets(),
            "candidates": generated.candidates,
            "candidates_total": generated.candidates_total,
            "not_offered": generated.not_offered,
            "unreadable": lake.unreadable(),
        })
    })
    .await
    .map_err(|e| internal(format!("the generator failed: {e}")))?;
    let candidates = found["candidates"].as_array().into_iter().flatten();
    let texts = candidates.map(|one| one["draft"].as_str().unwrap_or_default().to_string());
    let reads = crate::runs::secrets_read(&state, texts.collect()).await?;
    let candidates = found["candidates"].as_array_mut().into_iter().flatten();
    for (candidate, reads) in candidates.zip(reads) {
        candidate["reads"] = reads;
        let made = candidate["id"].as_str().and_then(|id| drafts.get(id));
        candidate["drafts"] = json!(made.unwrap_or(&Vec::new()));
    }
    Ok(Json(found))
}

/// The candidate `id` with `values` set, among those that `principal` sees.
async fn drafted(
    state: &ApiState,
    principal: &Principal,
    id: String,
    values: BTreeMap<String, String>,
) -> Result<Candidate, ApiError> {
    if id.chars().count() > MAX_ID_CHARS {
        return Err(bad_request("candidate id too long"));
    }
    let lake = read_lake(state, principal.env_scopes.clone()).await?;
    let drafted = tokio::task::spawn_blocking(move || lake.draft(&id, &values))
        .await
        .map_err(|e| internal(format!("the generator failed: {e}")))?;
    drafted.map_err(|not| match not {
        NotDrafted::NoSuchCandidate => not_found(
            "no candidate with this id that you may see. Ask for the candidates again: a run \
             since may have answered it",
        ),
        NotDrafted::Refused(reason) => unprocessable(reason.to_string()),
    })
}

/// `GET /api/candidates/{id}`: see the module docs.
pub(crate) async fn candidate(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let candidate = drafted(&state, &principal, id, BTreeMap::new()).await?;
    let environment = &candidate.environment.value;
    let mut answer = test_of(&state, &principal, &candidate.draft, environment).await?;
    let mut drafts = crate::backlog::by_candidate(&state, vec![environment.clone()]).await?;
    answer["drafts"] = json!(drafts.remove(&candidate.id).unwrap_or_default());
    answer["candidate"] = json!(candidate.id);
    answer["reasons"] = reasons_of(&candidate)?;
    Ok(Json(answer))
}

/// The definition that the draft of the candidate `id` would be, for a dry run
/// in `env` on `target`. It is not kept.
pub(crate) async fn definition_of(
    state: &ApiState,
    principal: &Principal,
    id: &str,
    env: &str,
    target: Option<&str>,
) -> Result<RegisteredDefinition, ApiError> {
    let candidate = drafted(state, principal, id.to_string(), BTreeMap::new()).await?;
    let hash = tumult_lake::definition_hash(&candidate.draft);
    let definition = RegisteredDefinition {
        id: tumult_lake::draft_definition_id(&hash),
        name: candidate.summary.does,
        definition_toon: candidate.draft,
        content_hash: hash,
        registered_at_ns: now_ns(),
        registered_by: None,
    };
    let draft = DraftOf {
        id: candidate.id,
        version: 0,
        environment: candidate.environment.value,
    };
    require_its_environment(Some(&draft), Some(env))?;
    require_its_target(Some(&draft), &definition, target)?;
    Ok(definition)
}

/// Why `candidate` is suggested, and what its steps are.
fn reasons_of(candidate: &Candidate) -> Result<Value, ApiError> {
    let mut reasons = serde_json::to_value(candidate).map_err(|e| internal(e.to_string()))?;
    if let Some(reasons) = reasons.as_object_mut() {
        // The text and the id have places of their own.
        reasons.remove("draft");
        reasons.remove("id");
    }
    Ok(reasons)
}

/// The id of the draft that `principal` has of `candidate`: the same for
/// the same user, so another text of it is another version.
fn draft_id(principal: &Principal, candidate: &str) -> String {
    let named = json!(["draft", principal.user_id, candidate]).to_string();
    format!("draft-{}", &crate::registry::content_hash(&named)[..16])
}

/// `POST /api/drafts`: see the module docs. The answer is that of
/// `GET /api/drafts/{id}`, with `made`: `false` when the user has the same
/// draft already. A draft the daemon would not run is not kept: the answer
/// has `valid: false` and each refusal, as the answer of validate.
pub(crate) async fn create(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<DraftRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let DraftRequest { candidate, values } = request;
    let candidate = drafted(&state, &principal, candidate, values).await?;

    let toon = &candidate.draft;
    let name = match crate::runs::checked(&state, toon, &std::collections::HashMap::new()).await? {
        Ok(preview) => preview.title,
        Err(refused) => return Ok((StatusCode::OK, Json(refused))),
    };
    let (draft, kept) = keep_candidate(&state, &principal, &candidate, toon, &name).await?;
    let stored = versions_of(&state, &principal, &draft.id).await?;
    let mut answer = shown(&state, &principal, &stored, Some(kept.version)).await?;
    answer["valid"] = json!(true);
    answer["made"] = json!(kept.made);
    let status = if kept.made {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(answer)))
}

/// Keep `toon`, the text of `candidate` with the title `name`, as a draft of
/// `principal`, and write the line of it in the log.
pub(crate) async fn keep_candidate(
    state: &ApiState,
    principal: &Principal,
    candidate: &Candidate,
    toon: &str,
    name: &str,
) -> Result<(NewDraft, KeptDraft), ApiError> {
    let draft = NewDraft {
        id: draft_id(principal, &candidate.id),
        kind: "experiment".to_string(),
        environment: candidate.environment.value.clone(),
        candidate: candidate.id.clone(),
        drafted_by: principal.username.clone(),
        drafted_by_id: principal.user_id.clone(),
        client: principal
            .through_agent
            .as_ref()
            .map(|agent| agent.client.clone()),
        reasons_json: reasons_of(candidate)?.to_string(),
    };
    let kept = keep(state, &draft, toon, name).await?;
    log_the_draft(principal, &draft, &kept);
    Ok((draft, kept))
}

/// Keep the text `toon` as a version of `draft`, on the single writer.
async fn keep(
    state: &ApiState,
    draft: &NewDraft,
    toon: &str,
    name: &str,
) -> Result<KeptDraft, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable("drafts are not wired (no ingest handle)"));
    };
    let hash = tumult_lake::definition_hash(toon);
    let definition = RegisteredDefinition {
        id: tumult_lake::draft_definition_id(&hash),
        name: name.to_string(),
        definition_toon: toon.to_string(),
        content_hash: hash,
        registered_at_ns: now_ns(),
        registered_by: Some(draft.drafted_by.clone()),
    };
    let draft = draft.clone();
    // A refusal of the lake is an answer, not a fault of the writer.
    let (send, kept) = tokio::sync::oneshot::channel::<Result<KeptDraft, StoreError>>();
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            // The one who asked may be gone.
            let _ = send.send(writer.keep_draft(&draft, &definition));
            Ok(())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    kept.await
        .map_err(|e| internal(format!("the draft was not kept: {e}")))?
        .map_err(store_error)
}

/// The line in the log for a draft: who asked, through which agent, and
/// what came of it.
fn log_the_draft(principal: &Principal, draft: &NewDraft, kept: &KeptDraft) {
    let agent = principal.through_agent.as_ref();
    tracing::info!(
        name: "api.draft.kept",
        {
            enduser.id = principal.user_id.as_str(),
            enduser.name = principal.username.as_str(),
            tumult.token.id = agent.map(|agent| agent.token_id.as_str()),
            mcp.client.name = agent.map(|agent| agent.client.as_str()),
            tumult.draft.id = draft.id.as_str(),
            tumult.draft.version = kept.version,
            tumult.draft.made = kept.made,
        },
        "a draft of an experiment was asked for"
    );
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DraftQuery {
    version: Option<i64>,
}

/// `GET /api/drafts/{id}`: see the module docs.
pub(crate) async fn detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(query): Query<DraftQuery>,
) -> Result<Json<Value>, ApiError> {
    let versions = versions_of(&state, &principal, &id).await?;
    let mut answer = shown(&state, &principal, &versions, query.version).await?;
    answer["came_of_it"] = crate::backlog::of_the_draft(&state, &principal, &versions).await?;
    Ok(Json(answer))
}

/// The versions of the draft `id`, the newest first, when `principal` sees
/// its environment.
async fn versions_of(
    state: &ApiState,
    principal: &Principal,
    id: &str,
) -> Result<Vec<StoredDraft>, ApiError> {
    if id.chars().count() > MAX_ID_CHARS {
        return Err(bad_request("draft id too long"));
    }
    let id = id.to_string();
    let versions = with_reader(&state.db_path, move |reader| {
        reader.draft_versions(&id).map_err(|e| e.to_string())
    })
    .await?;
    // The environment is part of the candidate, so each version has it.
    let seen = versions
        .first()
        .is_some_and(|draft| principal.env_allowed(&draft.environment));
    if !seen {
        return Err(not_found("no draft with this id that you may see"));
    }
    Ok(versions)
}

/// The version `version` of a draft, else the one that was asked for last, as
/// the API answers it.
async fn shown(
    state: &ApiState,
    principal: &Principal,
    versions: &[StoredDraft],
    version: Option<i64>,
) -> Result<Value, ApiError> {
    let draft = match version {
        Some(version) => versions
            .iter()
            .find(|draft| draft.version == version)
            .ok_or_else(|| not_found(format!("the draft has no version {version}")))?,
        None => tumult_lake::asked_last(versions)
            .ok_or_else(|| internal("a draft has no version".to_string()))?,
    };
    let reasons: Value =
        serde_json::from_str(&draft.reasons_json).map_err(|e| internal(e.to_string()))?;
    let kept: Vec<Value> = versions
        .iter()
        .map(|one| {
            json!({
                "version": one.version,
                "registry_id": one.registry_id,
                "content_hash": one.content_hash,
                "drafted_at_ns": one.drafted_at_ns,
            })
        })
        .collect();
    let mut answer = test_of(state, principal, &draft.definition_toon, &draft.environment).await?;
    let of_the_draft = json!({
        "id": draft.id,
        "version": draft.version,
        "kind": draft.kind,
        "name": draft.name,
        "registry_id": draft.registry_id,
        "content_hash": draft.content_hash,
        "drafted_by": draft.drafted_by,
        "client": draft.client,
        "drafted_at_ns": draft.drafted_at_ns,
        "candidate": draft.candidate,
        "reasons": reasons,
        "versions": kept,
        "newest_version": versions.first().map(|newest| newest.version),
    });
    if let (Some(answer), Value::Object(more)) = (answer.as_object_mut(), of_the_draft) {
        answer.extend(more);
    }
    Ok(answer)
}

/// What the text `toon` of a draft says for a run in `environment`, kept or
/// not: its target, its tier there and what a person has to do.
async fn test_of(
    state: &ApiState,
    principal: &Principal,
    toon: &str,
    environment: &str,
) -> Result<Value, ApiError> {
    let experiment =
        tumult_core::engine::parse_experiment(toon).map_err(|e| internal(e.to_string()))?;
    let target = experiment.target.as_ref().map(|t| t.system.clone());
    // The queue binds the plan with its values: a draft has none to fill in.
    let bound = tumult_ingest::execution_policy::is_bound(
        &state.db_path,
        &experiment,
        &std::collections::HashMap::new(),
        environment,
        target.as_deref(),
    );
    let tier = match &bound {
        Ok(true) => bound_tier(state, experiment.clone(), environment, target.clone()).await?,
        Ok(false) => json!("T3"),
        Err(_) => Value::Null,
    };
    let reads = crate::runs::secrets_read(state, vec![toon.to_string()]).await?;
    let reads = reads.into_iter().next().unwrap_or_default();
    let mut next = next_of(
        environment,
        bound.as_ref().ok().copied(),
        !principal.env_scopes.is_empty(),
    );
    next.splice(1..1, crate::runs::to_do_first(&reads).map(str::to_string));
    Ok(json!({
        "name": experiment.title,
        "environment": environment,
        "target": target,
        "definition_toon": toon,
        "tier": tier,
        "bound": bound.as_ref().ok(),
        "reads": reads,
        "next": next,
    }))
}

/// The tier of a run of the bound plan `experiment` in `env`, as the daemon
/// gives it now; `null` when it can not be told.
async fn bound_tier(
    state: &ApiState,
    experiment: tumult_core::types::Experiment,
    env: &str,
    target: Option<String>,
) -> Result<Value, ApiError> {
    let run = crate::runs::Run {
        plan: experiment,
        injected: std::collections::HashMap::new(),
        env: env.to_string(),
        target,
    };
    let (judged, _) = crate::runs::judge(state, run, false, false).await?;
    Ok(match judged {
        Ok(judged) => json!(judged.tier.as_str()),
        Err(error) => {
            tracing::warn!("error.message" = %error, "cannot tell the tier of a draft");
            Value::Null
        }
    })
}

/// What a person has to do before the draft runs, for a caller who may act
/// only in some environments when `scoped`.
fn next_of(environment: &str, bound: Option<bool>, scoped: bool) -> Vec<String> {
    let read = "A person reads the draft and its reasons.".to_string();
    let decide = match bound {
        None => "The bindings of the daemon cannot be read, so no run of it starts: an admin \
                 repairs them."
            .to_string(),
        Some(true) => format!(
            "An admin bound it to {environment}. Dry-run it and ask for the run: the dry run \
             says who approves it."
        ),
        Some(false) if scoped => format!(
            "An admin binds it to {environment} first: you may act only in some environments, \
             so the daemon takes no run of yours that is not bound."
        ),
        Some(false) => format!(
            "Dry-run it and ask for the run, both by the id of the draft: it runs in {environment} \
             only. It waits until an admin approves it: the dry run says whether that may be you."
        ),
    };
    vec![read, decide]
}

/// The draft that the definition `registry_id` is, when it is only a draft.
///
/// # Errors
///
/// Returns the 404 of a definition that is not there when `principal` does
/// not see its environment.
pub(crate) async fn draft_for(
    state: &ApiState,
    principal: &Principal,
    registry_id: &str,
) -> Result<Option<DraftOf>, ApiError> {
    let draft = with_reader(&state.db_path, {
        let id = registry_id.to_string();
        move |reader| {
            let mut drafts = reader.draft_definitions().map_err(|e| e.to_string())?;
            Ok(drafts.remove(&id))
        }
    })
    .await?;
    match draft {
        Some(draft) if !principal.env_allowed(&draft.environment) => {
            Err(crate::runs::unknown_definition(registry_id))
        }
        draft => Ok(draft),
    }
}

/// Refuse a run of the draft `def` on another target than its own: the
/// approver reads its reasons and its blast radius, and they are of that one.
/// The names are compared as the approval compares them.
pub(crate) fn require_its_target(
    draft: Option<&DraftOf>,
    def: &tumult_lake::RegisteredDefinition,
    target: Option<&str>,
) -> Result<(), ApiError> {
    let (Some(_), Some(target)) = (draft, target) else {
        return Ok(());
    };
    let its_own = tumult_core::engine::parse_experiment(&def.definition_toon)
        .ok()
        .and_then(|experiment| experiment.target)
        .map(|declared| declared.system);
    if its_own.as_deref() == Some(target) {
        return Ok(());
    }
    Err(unprocessable(format!(
        "this is a draft for the target {}, and it runs on no other. Leave the target out, or ask \
         for a draft for the other one",
        its_own.unwrap_or_default()
    )))
}

/// Refuse a run of `draft` in another environment than its own: its reasons
/// and its target hold there only.
pub(crate) fn require_its_environment(
    draft: Option<&DraftOf>,
    environment: Option<&str>,
) -> Result<(), ApiError> {
    let (Some(draft), Some(environment)) = (draft, environment) else {
        return Ok(());
    };
    if draft.environment == environment {
        return Ok(());
    }
    Err(unprocessable(format!(
        "this is a draft for the environment {}, and it runs nowhere else",
        draft.environment
    )))
}
