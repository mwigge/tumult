//! `GET /api/starmap/dependants?target=&target=&env=&range=`: what the
//! Star Map knows to depend on the targets of a plan.
//!
//! It is the map of `GET /api/starmap`, read by the same rules: the
//! environments of the principal, the cache, and the limits on builds. The
//! answer says which node each target is, so no page has to guess an id,
//! and with which focus, depth and environment the map shows the rest.

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::Extension;
use serde_json::json;
use tumult_graph::starmap::{dependants, Sight};

use super::starmap::{build_with, cache_key, cached, max_age, respond, validate, StarMapParams};
use super::starmap_cache::CachedMap;
use crate::auth::Principal;
use crate::error::{bad_request, ApiError};
use crate::ApiState;

/// Most targets one request asks for.
const MAX_TARGETS: usize = 10;
/// Most characters of the name of a target: those of a host name.
const MAX_NAME: usize = 253;

/// The value of the last `key` among the pairs of a query.
fn last(pairs: &[(String, String)], key: &str) -> Option<String> {
    let mut found = pairs.iter().rev().filter(|(name, _)| name == key);
    found.next().map(|(_, value)| value.clone())
}

/// Each `target` of a query once, in the order they came.
fn targets(pairs: &[(String, String)]) -> Result<Vec<String>, ApiError> {
    let mut names: Vec<String> = Vec::new();
    for (_, name) in pairs.iter().filter(|(key, _)| key == "target") {
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(bad_request(format!(
                "a target is a name of 1 to {MAX_NAME} characters"
            )));
        }
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    if names.is_empty() || names.len() > MAX_TARGETS {
        return Err(bad_request(format!(
            "name 1 to {MAX_TARGETS} targets, each as target=<name>"
        )));
    }
    Ok(names)
}

/// The answer, for a role that may read the Star Map.
pub(crate) async fn of_targets(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(pairs): Query<Vec<(String, String)>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let names = targets(&pairs)?;
    let params = StarMapParams::of_window(last(&pairs, "range"), last(&pairs, "env"));
    let plan = validate(params, &principal)?;
    let map_key = cache_key(&plan.query, &principal.env_scopes);
    let key = json!({"dependants": names, "map": map_key}).to_string();
    let only_with_env = !principal.env_scopes.is_empty();
    let org_version = state.score_runtime().org_version();
    state.starmap_cache.follow_org(org_version);
    let read = |query: tumult_graph::starmap::StarQuery, window| {
        build_with(&state, window, move |inputs| {
            let sight = Sight {
                envs: query.scope.as_deref(),
                only_with_env,
            };
            let answer = json!({
                "as_of_ns": inputs.as_of_ns,
                "range": query.range,
                "env": query.env,
                "truncated": inputs.truncated,
                "targets": dependants(&inputs, sight, &names),
            });
            serde_json::to_vec(&answer)
                .map(CachedMap::new)
                .map_err(|e| e.to_string())
        })
    };
    let answer = cached(&state.starmap_cache, &key, max_age(&headers), plan, read).await?;
    Ok(respond(&answer, &headers))
}
