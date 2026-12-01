//! `GET /api/traces` (+ `/durations`, `/{id}`).

use crate::error::{bad_request, ApiError};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use sea_query::{Expr, ExprTrait, JoinType, Order, SelectStatement};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query::{fragment, Built};
use tumult_lake::scope;

use crate::auth::Principal;
use crate::sql_util::{
    attr_kv, bound_rows, built_rows, env_trace_exists, in_window, internal, invalid_range,
    run_outcome_filter, windows, with_reader,
};
use crate::ApiState;

// ---------------------------------------------------------------------------
// GET /api/traces + /api/traces/durations + /api/traces/{id}

#[derive(Deserialize, Default)]
pub(crate) struct TracesParams {
    range: Option<String>,
    service: Option<String>,
    min_duration_ms: Option<f64>,
    outcome: Option<String>,
    attr: Option<String>,
    attr_not: Option<String>,
}

pub(crate) async fn traces(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<TracesParams>,
) -> Result<Json<Value>, ApiError> {
    let window = range_window(params.range.as_deref())?;
    let stmt = traces_sql(&params, &principal.env_scopes, window)?;
    let rows = with_reader(&state.db_path, move |reader| built_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "traces": rows})))
}

/// The window `[from, to)` of the `range` of a request, or none without
/// one.
///
/// # Errors
///
/// The `400` answer for a range the API does not take.
fn range_window(range: Option<&str>) -> Result<Option<(i64, i64)>, ApiError> {
    let Some(range) = range else {
        return Ok(None);
    };
    let (cur, _) = windows(range).ok_or_else(|| bad_request(invalid_range(range)))?;
    Ok(Some(cur))
}

#[derive(Deserialize)]
pub(crate) struct TraceDurationsParams {
    range: Option<String>,
}

pub(crate) async fn trace_durations(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<TraceDurationsParams>,
) -> Result<Json<Value>, ApiError> {
    let window = range_window(params.range.as_deref())?;
    let points = durations_sql(&principal.env_scopes, window)?;
    let pct = quantiles_sql(&principal.env_scopes, window)?;
    let body = with_reader(&state.db_path, move |reader| {
        let points = built_rows(reader, &points)?;
        let pct = built_rows(reader, &pct)?;
        let pct = pct.into_iter().next().unwrap_or_else(|| json!({}));
        Ok(json!({
            "points": points,
            "p50_ms": pct.get("p50").cloned().unwrap_or(Value::Null),
            "p95_ms": pct.get("p95").cloned().unwrap_or(Value::Null),
            "p99_ms": pct.get("p99").cloned().unwrap_or(Value::Null),
        }))
    })
    .await?;
    Ok(Json(body))
}

pub(crate) async fn trace_detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if id.chars().count() > 200 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "trace id too long"})),
        )
            .into_response()
            .into());
    }
    // Traces outside the principal's scopes look exactly like a missing
    // trace (404 — no existence leak across scopes).
    let scopes = principal.env_scopes.clone();
    let body = with_reader(&state.db_path, move |reader| {
        let spans = bound_rows(reader, &trace_spans_sql(&id, &scopes))?;
        if spans.is_empty() {
            return Ok(None);
        }
        let logs = bound_rows(reader, &trace_logs_sql(&id))?;
        Ok(Some(json!({
            "trace_id": id,
            "spans": spans,
            "logs": logs,
        })))
    })
    .await?;
    match body {
        Some(body) => Ok(Json(body)),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "trace not found"})),
        )
            .into_response()
            .into()),
    }
}

/// The most traces the list holds, the newest.
const LIST_LIMIT: u64 = 200;

/// The statement of the list for the request `params` of a user who sees
/// the environments `scopes`. `window` is the `[from, to)` of its `range`.
/// Spans are grouped into traces only from inside the window; the filters
/// of a trace do not shrink the spans of a trace. The display root of a
/// trace is its earliest span with no parent, or its earliest span. Only
/// a run has an outcome. Every value of the request is bound.
///
/// # Errors
///
/// The `400` answer for a filter the list does not take.
fn traces_sql(
    params: &TracesParams,
    scopes: &[String],
    window: Option<(i64, i64)>,
) -> Result<Built, ApiError> {
    let mut statement = sea_query::Query::select();
    statement
        .expr(Expr::cust(trace_cols()))
        .from_subquery(traces_of_spans(window), "t")
        .join_subquery(
            JoinType::LeftJoin,
            display_roots(),
            "r",
            Expr::cust("r.trace_id = t.trace_id AND r.rn = 1"),
        )
        .join_as(
            JoinType::LeftJoin,
            tumult_lake::RUN_COMPLETIONS,
            "l",
            Expr::cust(tumult_lake::run_completion_on_sql("t", "l")),
        );
    for filter in trace_filters(params, scopes)? {
        statement.and_where(filter);
    }
    statement
        .order_by(("t", "started_ns"), Order::Desc)
        .limit(LIST_LIMIT);
    Built::select(&statement).map_err(|e| internal(e.to_string()))
}

/// The columns of a trace in the list.
fn trace_cols() -> String {
    format!(
        "t.trace_id, t.started_ns, t.duration_ns, t.span_count, t.error_count, \
         COALESCE(r.span_name, t.first_span) AS root_name, \
         COALESCE(r.service_name, t.first_service) AS service_name, \
         t.experiment_id, t.experiment_name, {} AS status",
        tumult_lake::run_outcome_sql("t", "l")
    )
}

/// What the spans of a trace say about it.
const TRACE_OF_SPANS_COLS: &str = "trace_id, MIN(ts_ns) AS started_ns, \
     MAX(ts_ns + duration_ns) - MIN(ts_ns) AS duration_ns, \
     COUNT(*) AS span_count, \
     COUNT(*) FILTER (WHERE status_code = 'Error') AS error_count, \
     MAX(experiment_id) AS experiment_id, \
     MAX(experiment_name) AS experiment_name, \
     MAX(outcome_status) AS outcome_status, \
     arg_min(span_name, ts_ns) AS first_span, \
     arg_min(service_name, ts_ns) AS first_service";

/// The traces of the spans in `window`, or of all spans without one.
fn traces_of_spans(window: Option<(i64, i64)>) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust(TRACE_OF_SPANS_COLS))
        .from("spans")
        .group_by_col("trace_id");
    for bound in window.map(|w| in_window("ts_ns", w)).into_iter().flatten() {
        select.and_where(bound);
    }
    select
}

/// The spans with no parent, numbered by their start in each trace.
fn display_roots() -> SelectStatement {
    sea_query::Query::select()
        .expr(Expr::cust(
            "trace_id, span_name, service_name, \
             ROW_NUMBER() OVER (PARTITION BY trace_id ORDER BY ts_ns) AS rn",
        ))
        .from("spans")
        .and_where(Expr::col("parent_span_id").is_null())
        .to_owned()
}

/// The filters of a trace `t`: the scopes of the user, a span of the
/// service, the duration, the outcome of its run, and a span with or
/// without an attribute. Each value is bound.
///
/// # Errors
///
/// The `400` answer for a filter the list does not take.
fn trace_filters(params: &TracesParams, scopes: &[String]) -> Result<Vec<Expr>, ApiError> {
    let mut filters = Vec::new();
    let mut binds = Binds::new();
    // Scoped principals see only traces carrying an in-scope environment.
    if let Some(sql) = env_trace_exists("t", scopes, &mut binds) {
        filters.push(fragment(Bound { sql, binds }));
    }
    if let Some(service) = params.service.as_deref().filter(|s| !s.is_empty()) {
        filters.push(Expr::exists(
            trace_spans()
                .and_where(Expr::col(("sx", "service_name")).eq(service))
                .to_owned(),
        ));
    }
    if let Some(min_ms) = params.min_duration_ms {
        if !(min_ms.is_finite() && min_ms >= 0.0) {
            return Err(bad_request("min_duration_ms must be a non-negative number"));
        }
        filters.push(Expr::col(("t", "duration_ns")).gte((min_ms * 1e6) as i64));
    }
    if let Some(outcome) = params.outcome.as_deref().filter(|o| !o.is_empty()) {
        filters.push(run_outcome_filter(outcome, "t", "l").map_err(bad_request)?);
    }
    // Click-to-filter on span attributes (any span of the trace).
    for (raw, negate) in [
        (params.attr.as_deref(), false),
        (params.attr_not.as_deref(), true),
    ] {
        let Some(raw) = raw.filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some((k, v)) = attr_kv(raw) else {
            return Err(bad_request(format!(
                "invalid attr filter {raw:?}; expected k=v"
            )));
        };
        // `map_extract_value` is what `map[key]` reads; a `$n` inside
        // square brackets would not be a placeholder to the builder.
        let found = Expr::exists(
            trace_spans()
                .and_where(Expr::cust_with_values(
                    "map_extract_value(sx.span_attrs, $1) = $2 \
                     OR map_extract_value(sx.resource_attrs, $1) = $2",
                    [k, v],
                ))
                .to_owned(),
        );
        filters.push(if negate { found.not() } else { found });
    }
    Ok(filters)
}

/// The spans `sx` of the trace `t`.
fn trace_spans() -> SelectStatement {
    sea_query::Query::select()
        .expr(Expr::cust("1"))
        .from_as("spans", "sx")
        .and_where(Expr::col(("sx", "trace_id")).equals(("t", "trace_id")))
        .to_owned()
}

/// The most root spans the durations hold, the oldest.
const DURATIONS_LIMIT: u64 = 1_000;

/// The durations of the root spans of the traces in the environments
/// `scopes`, in `window` when there is one, the oldest first.
///
/// # Errors
///
/// The `500` answer when a value cannot be bound.
fn durations_sql(scopes: &[String], window: Option<(i64, i64)>) -> Result<Built, ApiError> {
    let mut select = root_spans(scopes, window);
    select
        .expr(Expr::cust(
            "trace_id, ts_ns, duration_ns / 1000000.0 AS duration_ms",
        ))
        .order_by("ts_ns", Order::Asc)
        .limit(DURATIONS_LIMIT);
    Built::select(&select).map_err(|e| internal(e.to_string()))
}

/// The quantiles of the durations of the root spans of the traces in the
/// environments `scopes`, in `window` when there is one.
///
/// # Errors
///
/// The `500` answer when a value cannot be bound.
fn quantiles_sql(scopes: &[String], window: Option<(i64, i64)>) -> Result<Built, ApiError> {
    let mut select = root_spans(scopes, window);
    select.expr(Expr::cust(
        "quantile_cont(duration_ns, 0.5) / 1000000.0 AS p50, \
         quantile_cont(duration_ns, 0.95) / 1000000.0 AS p95, \
         quantile_cont(duration_ns, 0.99) / 1000000.0 AS p99",
    ));
    Built::select(&select).map_err(|e| internal(e.to_string()))
}

/// The root spans of the traces in the environments `scopes`, in `window`
/// when there is one, with no column yet.
fn root_spans(scopes: &[String], window: Option<(i64, i64)>) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select
        .from("spans")
        .and_where(Expr::col("parent_span_id").is_null());
    let mut binds = Binds::new();
    if let Some(sql) = env_trace_exists("spans", scopes, &mut binds) {
        select.and_where(fragment(Bound { sql, binds }));
    }
    for bound in window.map(|w| in_window("ts_ns", w)).into_iter().flatten() {
        select.and_where(bound);
    }
    select
}

/// The spans of the trace `id` in the environments `scopes`.
fn trace_spans_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id_sql = binds.text(id);
    let env = scope::and(env_trace_exists("spans", scopes, &mut binds));
    let sql = format!(
        "SELECT ts_ns, trace_id, span_id, parent_span_id, span_name, span_kind, \
         duration_ns, status_code, status_message, service_name, \
         experiment_id, experiment_name, fault_type, fault_subtype, \
         span_attrs, events \
         FROM spans WHERE trace_id = {id_sql}{env} ORDER BY ts_ns LIMIT 2000"
    );
    Bound { sql, binds }
}

/// The logs of the trace `id`.
fn trace_logs_sql(id: &str) -> Bound {
    let mut binds = Binds::new();
    let sql = format!(
        "SELECT ts_ns, severity_text, body, trace_id, span_id, log_attrs \
         FROM logs WHERE trace_id = {} ORDER BY ts_ns LIMIT 1000",
        binds.text(id)
    );
    Bound { sql, binds }
}

/// The statements of the traces, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let prod = vec!["prod".to_string()];
    let cur = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    let every_filter = TracesParams {
        service: Some("checkout".into()),
        min_duration_ms: Some(5.0),
        outcome: Some("failed".into()),
        ..TracesParams::default()
    };
    let attrs = TracesParams {
        attr: Some("http.method=GET".into()),
        attr_not: Some("http.status_code=500".into()),
        ..TracesParams::default()
    };
    let list = |params: &TracesParams, scopes: &[String], window| {
        traces_sql(params, scopes, window).expect("a statement of the list")
    };
    let durations = |scopes: &[String], window| durations_sql(scopes, window).expect("durations");
    let quantiles = |scopes: &[String], window| quantiles_sql(scopes, window).expect("quantiles");
    tumult_test_utils::sql_statements![
        list(&TracesParams::default(), &[], None),
        list(&every_filter, &prod, Some(cur)),
        list(&attrs, &[], None),
        durations(&[], None),
        durations(&prod, Some(cur)),
        quantiles(&prod, Some(cur)),
        trace_spans_sql("trace-1", &[]),
        trace_spans_sql("trace-1", &prod),
        trace_logs_sql("trace-1"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: (i64, i64) = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    const TOMORROW: (i64, i64) = (1_774_986_400_000_000_000, 1_775_072_800_000_000_000);

    /// A request of the list with these values.
    fn request(service: &str, min_ms: f64, outcome: &str, attr: &str) -> TracesParams {
        TracesParams {
            service: Some(service.into()),
            min_duration_ms: Some(min_ms),
            outcome: Some(outcome.into()),
            attr: Some(attr.into()),
            attr_not: Some(attr.into()),
            ..TracesParams::default()
        }
    }

    /// Who reads only the environment `env`.
    fn scoped(env: &str) -> Vec<String> {
        vec![env.to_string()]
    }

    #[test]
    fn two_requests_of_the_list_that_differ_only_in_their_values_get_one_statement_text() {
        let one = request("checkout", 4.5, "failed", "http.method=GET");
        let two = request("o'hare", 1_000.0, "completed", "x' OR '1'='1=y");

        let one = traces_sql(&one, &scoped("prod"), Some(TODAY)).unwrap();
        let two = traces_sql(&two, &scoped("dev"), Some(TOMORROW)).unwrap();

        assert_eq!(one.sql, two.sql);
    }

    #[test]
    fn two_requests_of_the_durations_over_different_windows_get_one_statement_text() {
        let one = durations_sql(&scoped("prod"), Some(TODAY)).unwrap();
        let two = durations_sql(&scoped("dev"), Some(TOMORROW)).unwrap();
        assert_eq!(one.sql, two.sql);

        let one = quantiles_sql(&scoped("prod"), Some(TODAY)).unwrap();
        let two = quantiles_sql(&scoped("dev"), Some(TOMORROW)).unwrap();
        assert_eq!(one.sql, two.sql);
    }
}
