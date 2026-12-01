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
use crate::sql_util::{built_rows, internal, with_reader};
use crate::ApiState;
use sea_query::{Expr, ExprTrait, JoinType, Order};
use tumult_lake::query::Built;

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
    let stmt = events_sql(&params, &principal.env_scopes, limit)?;
    let rows = with_reader(&state.db_path, move |reader| built_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "events": rows})))
}

/// The audit events `params` asks for in the environments `scopes`, the
/// newest `limit` first, each with the name of the definition of its run.
/// Every value is bound. The telemetry of a run is joined only for a
/// scope.
fn events_sql(params: &ListParams, scopes: &[String], limit: u32) -> Result<Built, ApiError> {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust("a.*, g.name AS definition_name"))
        .from_as("run_audit", "a")
        .join_as(
            JoinType::LeftJoin,
            "runs",
            "r",
            Expr::cust("r.id = a.run_id"),
        )
        .join_as(
            JoinType::LeftJoin,
            "run_registry",
            "g",
            Expr::cust("g.id = r.registry_id"),
        );
    if let Some(run_id) = params.run_id.as_deref().filter(|s| !s.is_empty()) {
        select.and_where(Expr::col(("a", "run_id")).eq(run_id));
    }
    if let Some(event) = params.event.as_deref().filter(|s| !s.is_empty()) {
        select.and_where(Expr::col(("a", "event")).eq(event));
    }
    if let Some(before) = params.before {
        select.and_where(Expr::col(("a", "at_ns")).lt(before));
    }
    crate::auth::scopes::scope_runs(&mut select, scopes);
    select
        .order_by(("a", "at_ns"), Order::Desc)
        .limit(u64::from(limit));
    Built::select(&select).map_err(|e| internal(e.to_string()))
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
    let feed = |params: &ListParams, scopes: &[String]| {
        events_sql(params, scopes, 100).expect("a statement of the feed")
    };
    tumult_test_utils::sql_statements![feed(&none, &[]), feed(&every, &["prod".to_string()]),]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request of the feed with these values.
    fn request(run_id: &str, event: &str, before: i64) -> ListParams {
        ListParams {
            run_id: Some(run_id.into()),
            event: Some(event.into()),
            limit: None,
            before: Some(before),
        }
    }

    #[test]
    fn two_requests_of_the_feed_that_differ_only_in_their_values_get_one_statement_text() {
        let prod = vec!["prod".to_string()];
        let dev = vec!["dev".to_string()];
        for (one_scopes, two_scopes) in [(&vec![], &vec![]), (&prod, &dev)] {
            let one = request("run-1", "started", 1_774_900_000_000_000_000);
            let two = request("x' OR '1'='1", "aborted", 7);

            let one = events_sql(&one, one_scopes, 100).unwrap();
            let two = events_sql(&two, two_scopes, 5).unwrap();

            assert_eq!(one.sql, two.sql, "{one_scopes:?}");
        }
    }
}
