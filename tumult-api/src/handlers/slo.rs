//! `GET /api/slo/suggest?service=&range=`: the SLIs the telemetry of a
//! window proposes for each service, as `tumult slo suggest` prints them.
//! Each proposal is an SLO for a person to review; nothing is stored. A
//! principal with environment scopes gets the proposals of its own
//! environments only. See `tumult_lake::Reader::suggest_slis`.

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Principal;
use crate::error::{bad_request, ApiError};
use crate::sql_util::{invalid_range, windows, with_reader};
use crate::ApiState;

#[derive(Deserialize)]
pub(crate) struct SuggestParams {
    service: Option<String>,
    range: Option<String>,
}

/// The window used when the request names none: a week holds each
/// weekday once.
const DEFAULT_RANGE: &str = "7d";

/// The proposed SLIs of the window `range` (default the last seven days),
/// of `service` when given: `{ "range", "slis": [...] }`.
pub(crate) async fn suggest(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<SuggestParams>,
) -> Result<Json<Value>, ApiError> {
    let range = params.range.unwrap_or_else(|| DEFAULT_RANGE.to_string());
    let Some(((from_ns, to_ns), _)) = windows(&range) else {
        return Err(bad_request(invalid_range(&range)));
    };
    let service = params.service.filter(|service| !service.is_empty());
    let envs = principal.env_scopes;
    let slis = with_reader(&state.db_path, move |reader| {
        reader
            .suggest_slis(from_ns, to_ns, service.as_deref(), &envs)
            .map_err(|e| e.to_string())
    })
    .await?;
    Ok(Json(json!({ "range": range, "slis": slis })))
}
