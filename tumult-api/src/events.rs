//! Event feed endpoint (`GET /api/events`) — the cross-run audit feed over
//! the hash-chained `run_audit` table (schema v7), newest first, with the
//! definition name joined. The chain links (`prev_hash` / `new_hash`) ride
//! along so the UI can show the trail is tamper-evident; per-run chain
//! verification stays on `/api/runs/{id}/audit/verify`.

use crate::error::ApiError;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::Principal;
use crate::sql_util::{bound_rows, with_reader};
use crate::ApiState;
use tumult_lake::bind::{Binds, Bound};

fn bad_request(msg: String) -> ApiError {
    (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
        .into_response()
        .into()
}

/// Query params: `run_id` and `event` are exact-match filters, `limit`
/// (default 100, cap 200) bounds the page, `before` is the cursor (only
/// events older than this `at_ns`).
#[derive(Debug, Deserialize)]
pub struct ListParams {
    run_id: Option<String>,
    event: Option<String>,
    limit: Option<u32>,
    before: Option<i64>,
}

/// `GET /api/events` — every run's audit events, newest first. Scoped
/// principals see only runs in their environments (same rule as the run
/// list, including queued runs with durable request context).
pub async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<ListParams>,
) -> Result<Json<Value>, ApiError> {
    if params
        .run_id
        .as_deref()
        .is_some_and(|id| id.chars().count() > 100)
    {
        return Err(bad_request("run id too long".into()));
    }
    if params
        .event
        .as_deref()
        .is_some_and(|e| e.chars().count() > 100)
    {
        return Err(bad_request("event name too long".into()));
    }
    let limit = params.limit.unwrap_or(100).clamp(1, 200);
    let scopes = principal.env_scopes.clone();
    let rows = with_reader(&state.db_path, move |reader| {
        bound_rows(reader, &events_sql(&params, &scopes, limit))
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "events": rows})))
}

/// The audit events `params` asks for in the environments `scopes`,
/// newest first.
fn events_sql(params: &ListParams, scopes: &[String], limit: u32) -> Bound {
    let mut binds = Binds::new();
    let mut clauses = Vec::new();
    if let Some(run_id) = params.run_id.as_deref().filter(|s| !s.is_empty()) {
        clauses.push(format!("a.run_id = {}", binds.text(run_id)));
    }
    if let Some(event) = params.event.as_deref().filter(|s| !s.is_empty()) {
        clauses.push(format!("a.event = {}", binds.text(event)));
    }
    if let Some(before) = params.before {
        clauses.push(format!("a.at_ns < {before}"));
    }
    if !scopes.is_empty() {
        clauses.push(crate::auth::scopes::run_scope_sql(scopes, &mut binds));
    }
    let where_clause = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT a.*, g.name AS definition_name FROM run_audit a \
         LEFT JOIN runs r ON r.id = a.run_id \
         LEFT JOIN run_registry g ON g.id = r.registry_id \
         LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env \
                    FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id \
         {where_clause} ORDER BY a.at_ns DESC LIMIT {limit}"
    );
    Bound { sql, binds }
}

/// The statements of the audit events, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let every = ListParams {
        run_id: Some("run-1".into()),
        event: Some("enqueued".into()),
        limit: Some(100),
        before: Some(1_774_986_400_000_000_000),
    };
    let none = ListParams {
        run_id: None,
        event: None,
        limit: None,
        before: None,
    };
    tumult_test_utils::sql_statements![
        events_sql(&none, &[], 100),
        events_sql(&every, &["prod".to_string()], 100),
    ]
}
