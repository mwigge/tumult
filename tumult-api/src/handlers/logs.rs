//! `GET /api/logs` and `GET /api/logs/volume`.

use crate::error::{bad_request, ApiError};
use axum::extract::{Query, State};
use axum::{Extension, Json};
use sea_query::{Expr, ExprTrait, Order, SelectStatement};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{like_contains, like_exact, Binds, Bound};
use tumult_lake::query::{fragment, ilike, Built};
use tumult_lake::scope;

use crate::auth::Principal;
use crate::sql_util::{
    attr_wheres, bucket, built_rows, in_window, internal, invalid_range, read_bucket, windows,
    with_reader,
};
use crate::ApiState;

/// The range of a request that names none: the last day.
const DEFAULT_RANGE: &str = "24h";

// ---------------------------------------------------------------------------
// GET /api/logs + /api/logs/volume

#[derive(Deserialize, Default)]
pub(crate) struct LogsParams {
    range: Option<String>,
    severity: Option<String>,
    service: Option<String>,
    q: Option<String>,
    attr: Option<String>,
    attr_not: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize, Default)]
pub(crate) struct LogsVolumeParams {
    range: Option<String>,
    interval: Option<String>,
    severity: Option<String>,
    service: Option<String>,
    q: Option<String>,
    attr: Option<String>,
    attr_not: Option<String>,
}

/// The filters the list and the volume both take.
#[derive(Default)]
struct LogFilters<'a> {
    severity: Option<&'a str>,
    service: Option<&'a str>,
    q: Option<&'a str>,
    attr: Option<&'a str>,
    attr_not: Option<&'a str>,
}

/// The window `[from, to)` of the `range` of a request: the last day when
/// it names none.
///
/// # Errors
///
/// The message of the `400` answer for a range the API does not take.
fn log_window(range: Option<&str>) -> Result<(i64, i64), String> {
    let range = range.unwrap_or(DEFAULT_RANGE);
    windows(range)
        .map(|(cur, _)| cur)
        .ok_or_else(|| invalid_range(range))
}

/// The predicates of the filters `filters` and of the window `window`,
/// shared by the list and the volume (the window always applies, so the
/// list is never the whole table). Scoped principals see only the logs of
/// [`log_scope`]. Every value is bound.
///
/// # Errors
///
/// The message of the `400` answer for a filter the logs do not take.
fn log_filters(
    filters: &LogFilters<'_>,
    scopes: &[String],
    window: (i64, i64),
) -> Result<Vec<Expr>, String> {
    let mut wheres = in_window("ts_ns", window).to_vec();
    if let Some(bound) = log_scope(scopes) {
        wheres.push(fragment(bound));
    }
    if let Some(sev) = filters.severity.filter(|s| !s.is_empty()) {
        // Severity texts are short tokens (INFO/WARN/ERROR…): case-insensitive
        // exact match, not a contains search.
        wheres.push(ilike(Expr::col("severity_text"), like_exact(sev)));
    }
    if let Some(svc) = filters.service.filter(|s| !s.is_empty()) {
        wheres.push(Expr::col("service_name").eq(svc));
    }
    if let Some(q) = filters.q.filter(|s| !s.is_empty()) {
        if q.chars().count() > 200 {
            return Err("q too long (max 200 chars)".into());
        }
        wheres.push(ilike(Expr::col("body"), like_contains(q)));
    }
    let mut binds = Binds::new();
    let attrs = attr_wheres(
        filters.attr,
        filters.attr_not,
        ("log_attrs", "resource_attrs"),
        &mut binds,
    )?;
    if !attrs.is_empty() {
        let sql = attrs.join(" AND ");
        wheres.push(fragment(Bound { sql, binds }));
    }
    Ok(wheres)
}

/// The logs a user of the environments `scopes` may see: those that name
/// one of them (see `tumult_lake::scope::named_in`), and those of a trace
/// or a run in one of them, through the trace or the experiment id. `None`
/// for every environment.
fn log_scope(scopes: &[String]) -> Option<Bound> {
    let mut binds = Binds::new();
    let named = scope::named_in("logs", "log_attrs", scopes, &mut binds)?;
    let env = scope::in_list("se.target_environment", scopes, &mut binds)?;
    let sql = format!(
        "({named} OR EXISTS (SELECT 1 FROM spans se WHERE {env} AND (\
         se.trace_id = logs.trace_id \
         OR se.experiment_id = logs.log_attrs['experiment_id'])))"
    );
    Some(Bound { sql, binds })
}

pub(crate) async fn logs(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<LogsParams>,
) -> Result<Json<Value>, ApiError> {
    let window = log_window(params.range.as_deref()).map_err(bad_request)?;
    let filters = LogFilters {
        severity: params.severity.as_deref(),
        service: params.service.as_deref(),
        q: params.q.as_deref(),
        attr: params.attr.as_deref(),
        attr_not: params.attr_not.as_deref(),
    };
    let limit = params.limit.unwrap_or(200).clamp(1, 1000);
    let stmt = logs_sql(&filters, &principal.env_scopes, window, limit)?;
    let rows = with_reader(&state.db_path, move |reader| built_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "logs": rows})))
}

pub(crate) async fn logs_volume(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<LogsVolumeParams>,
) -> Result<Json<Value>, ApiError> {
    let range = params.range.as_deref().unwrap_or(DEFAULT_RANGE);
    let (interval, bucket_s) =
        read_bucket(range, params.interval.as_deref()).map_err(bad_request)?;
    let window = log_window(Some(range)).map_err(bad_request)?;
    let filters = LogFilters {
        severity: params.severity.as_deref(),
        service: params.service.as_deref(),
        q: params.q.as_deref(),
        attr: params.attr.as_deref(),
        attr_not: params.attr_not.as_deref(),
    };
    // One row per (bucket, severity); the UI pivots into stacked series.
    let stmt = volume_sql(&filters, &principal.env_scopes, window, bucket_s)?;
    let rows = with_reader(&state.db_path, move |reader| built_rows(reader, &stmt)).await?;
    Ok(Json(json!({
        "interval": interval,
        "bucket_s": bucket_s,
        "rows": rows,
    })))
}

/// The logs that `filters` keeps in `window` for a user of the
/// environments `scopes`, the newest `limit` first.
///
/// # Errors
///
/// The `400` answer for a filter the logs do not take.
fn logs_sql(
    filters: &LogFilters<'_>,
    scopes: &[String],
    window: (i64, i64),
    limit: u32,
) -> Result<Built, ApiError> {
    let mut select = from_logs(filters, scopes, window)?;
    select
        .expr(Expr::cust(
            "ts_ns, severity_text, body, trace_id, span_id, service_name, \
             log_attrs['experiment_id'] AS experiment_id, log_attrs, resource_attrs",
        ))
        .order_by("ts_ns", Order::Desc)
        .limit(u64::from(limit));
    Built::select(&select).map_err(|e| internal(e.to_string()))
}

/// How many logs of each severity `filters` keeps in `window` for a user
/// of the environments `scopes`, per bucket of `bucket_s` seconds.
///
/// # Errors
///
/// The `400` answer for a filter the logs do not take.
fn volume_sql(
    filters: &LogFilters<'_>,
    scopes: &[String],
    window: (i64, i64),
    bucket_s: i64,
) -> Result<Built, ApiError> {
    let mut select = from_logs(filters, scopes, window)?;
    select
        .expr_as(bucket(Expr::col("ts_ns"), bucket_s), "ts")
        .expr(Expr::cust(
            "COALESCE(severity_text, 'UNKNOWN') AS severity, COUNT(*) AS count",
        ))
        .add_group_by([Expr::cust("1"), Expr::cust("2")])
        .order_by_expr(Expr::cust("1"), Order::Asc);
    Built::select(&select).map_err(|e| internal(e.to_string()))
}

/// The logs that `filters` keeps in `window` for a user of the
/// environments `scopes`, with no column yet.
///
/// # Errors
///
/// The `400` answer for a filter the logs do not take.
fn from_logs(
    filters: &LogFilters<'_>,
    scopes: &[String],
    window: (i64, i64),
) -> Result<SelectStatement, ApiError> {
    let mut select = sea_query::Query::select();
    select.from("logs");
    for filter in log_filters(filters, scopes, window).map_err(bad_request)? {
        select.and_where(filter);
    }
    Ok(select)
}

/// The statements of the logs, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let cur = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    let prod = vec!["prod".to_string()];
    let every = LogFilters {
        severity: Some("ERROR"),
        service: Some("checkout"),
        q: Some("timeout"),
        attr: Some("http.method=GET"),
        attr_not: Some("k8s.pod.name=api-0"),
    };
    let list = |filters: &LogFilters<'_>, scopes: &[String]| {
        logs_sql(filters, scopes, cur, 200).expect("a statement of the list")
    };
    let volume = |filters: &LogFilters<'_>, scopes: &[String]| {
        volume_sql(filters, scopes, cur, 3_600).expect("a statement of the volume")
    };
    tumult_test_utils::sql_statements![
        list(&LogFilters::default(), &[]),
        list(&every, &prod),
        volume(&every, &prod),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: (i64, i64) = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    const TOMORROW: (i64, i64) = (1_774_986_400_000_000_000, 1_775_072_800_000_000_000);

    /// Every filter, with the text `text` and the attribute `attr`.
    fn filters<'a>(text: &'a str, attr: &'a str) -> LogFilters<'a> {
        LogFilters {
            severity: Some(text),
            service: Some(text),
            q: Some(text),
            attr: Some(attr),
            attr_not: Some(attr),
        }
    }

    /// Who reads only the environment `env`.
    fn scoped(env: &str) -> Vec<String> {
        vec![env.to_string()]
    }

    #[test]
    fn two_requests_of_the_list_that_differ_only_in_their_values_get_one_statement_text() {
        let one = filters("error", "http.method=GET");
        let two = filters("o'hare_50%", "x' OR '1'='1=y");

        let one = logs_sql(&one, &scoped("prod"), TODAY, 200).unwrap();
        let two = logs_sql(&two, &scoped("dev"), TOMORROW, 5).unwrap();

        assert_eq!(one.sql, two.sql);
    }

    #[test]
    fn two_requests_of_the_volume_that_differ_only_in_their_values_get_one_statement_text() {
        let one = filters("error", "http.method=GET");
        let two = filters("o'hare_50%", "x' OR '1'='1=y");

        let one = volume_sql(&one, &scoped("prod"), TODAY, 300).unwrap();
        let two = volume_sql(&two, &scoped("dev"), TOMORROW, 86_400).unwrap();

        assert_eq!(one.sql, two.sql);
    }
}
