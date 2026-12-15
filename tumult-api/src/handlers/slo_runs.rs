//! The tests of an SLO: the runs that named it.
//!
//! * `GET /api/slos/{id}/runs?limit=` (Viewer): the runs whose objectives
//!   named the SLO, newest first, `limit` at most (50 by default, 500 at
//!   most). Each run gives its id, its experiment, when it started, how it
//!   ended and its verdict by the rule of the lake, the band of the test
//!   advice of the SLO when it started (`null` when the run kept none), the
//!   share of the error budget it burned and its bad events.
//!
//! `run_slo_impacts` keeps one row for each SLO a run named. A caller with
//! environment scopes reads only the runs of its environments, and only an
//! SLO it may see: to it an SLO outside its scopes does not exist.

use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use sea_query::{Expr, ExprTrait, JoinType, Order};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query::{fragment, Built};
use tumult_lake::scope;

use crate::auth::Principal;
use crate::error::{not_found, ApiError};
use crate::sql_util::{built_rows, internal, with_reader};
use crate::ApiState;

/// The query of `GET /api/slos/{id}/runs`.
#[derive(Deserialize, Default)]
pub(crate) struct RunsParams {
    limit: Option<u32>,
}

/// How many runs the answer holds when the request names no limit.
const DEFAULT_LIMIT: u32 = 50;

/// The most runs a request may ask for.
const MAX_LIMIT: u32 = 500;

/// The columns of a run that named an SLO: the run, its experiment, when it
/// started, how it ended and its verdict by the rule of the lake, and what
/// it did to the SLO, with the band of its test advice at the start.
fn run_cols() -> String {
    let outcome = tumult_lake::run_outcome_sql("s", "l");
    format!(
        "i.experiment_id AS run_id, s.experiment_name AS experiment, \
         s.ts_ns AS started_at_ns, {outcome} AS status, {} AS verdict, \
         i.band_at_start, i.budget_burned, i.bad_events",
        tumult_lake::run_verdict_sql(&outcome)
    )
}

/// The runs that named the SLO `slo_id` in the environments `scopes`, the
/// newest `limit` first. A run reaches its environment, its start and its
/// ending through its root, and every value is bound.
fn runs_sql(slo_id: &str, scopes: &[String], limit: u32) -> Result<Built, ApiError> {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust(run_cols()))
        .from_as("run_slo_impacts", "i")
        .join_as(
            JoinType::InnerJoin,
            "run_roots",
            "s",
            Expr::cust("s.experiment_id = i.experiment_id"),
        )
        .join_as(
            JoinType::LeftJoin,
            tumult_lake::RUN_COMPLETIONS,
            "l",
            Expr::cust(tumult_lake::run_completion_on_sql("s", "l")),
        )
        .and_where(Expr::col(("i", "slo_id")).eq(slo_id));
    let mut binds = Binds::new();
    if let Some(sql) = scope::in_list("s.target_environment", scopes, &mut binds) {
        select.and_where(fragment(Bound { sql, binds }));
    }
    select
        .order_by(("s", "ts_ns"), Order::Desc)
        .order_by(("i", "experiment_id"), Order::Asc)
        .limit(u64::from(limit));
    Built::select(&select).map_err(|e| internal(e.to_string()))
}

/// `GET /api/slos/{id}/runs`: see the module docs.
pub(crate) async fn runs(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(params): Query<RunsParams>,
) -> Result<Json<Value>, ApiError> {
    let limit = params.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let stmt = runs_sql(&id, &principal.env_scopes, limit)?;
    let wanted = id.clone();
    let found = with_reader(&state.db_path, move |reader| {
        let versions = reader.slo_versions(&wanted).map_err(|e| e.to_string())?;
        let Some(newest) = versions.last() else {
            return Ok(None);
        };
        if !super::slos::visible(&principal, newest.definition.environment()) {
            return Ok(None);
        }
        built_rows(reader, &stmt).map(Some)
    })
    .await?;
    found
        .map(|runs| Json(json!({ "runs": runs })))
        .ok_or_else(|| not_found(format!("no SLO {id}")))
}

/// The statements of the tests of an SLO, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let prod = vec!["prod".to_string()];
    let runs = |scopes: &[String]| {
        runs_sql("orders-availability", scopes, DEFAULT_LIMIT).expect("a statement of the runs")
    };
    tumult_test_utils::sql_statements![runs(&[]), runs(&prod)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_requests_that_differ_only_in_their_values_get_one_statement_text() {
        let prod = vec!["prod".to_string()];
        let lab = vec!["lab".to_string()];

        let one = runs_sql("orders-availability", &prod, 50).unwrap();
        let two = runs_sql("x' OR '1'='1", &lab, 7).unwrap();

        assert_eq!(one.sql, two.sql);
        assert!(!one.sql.contains("orders-availability"), "{}", one.sql);
    }
}
