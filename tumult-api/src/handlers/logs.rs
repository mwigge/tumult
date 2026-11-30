//! `GET /api/logs` and `GET /api/logs/volume`.

use crate::error::ApiError;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{like_contains, like_exact, Binds};
use tumult_lake::scope;

use crate::auth::Principal;
use crate::sql_util::{
    attr_wheres, bucket_expr, invalid_range, parse_interval, w, windows, with_reader,
};
use crate::ApiState;

// ---------------------------------------------------------------------------
// GET /api/logs + /api/logs/volume

#[derive(Deserialize)]
pub(crate) struct LogsParams {
    range: Option<String>,
    severity: Option<String>,
    service: Option<String>,
    q: Option<String>,
    attr: Option<String>,
    attr_not: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
pub(crate) struct LogsVolumeParams {
    range: Option<String>,
    interval: Option<String>,
    severity: Option<String>,
    service: Option<String>,
    q: Option<String>,
    attr: Option<String>,
    attr_not: Option<String>,
}

/// WHERE clauses shared by the logs list and volume endpoints (range always
/// applies, so the list is never empty). Scoped principals see only logs
/// correlated with an in-scope experiment (via trace or experiment_id).
/// Every value is bound in `binds`.
#[allow(clippy::too_many_arguments)]
fn log_wheres(
    range: Option<&str>,
    severity: Option<&str>,
    service: Option<&str>,
    q: Option<&str>,
    attr: Option<&str>,
    attr_not: Option<&str>,
    scopes: &[String],
    binds: &mut Binds,
) -> Result<Vec<String>, String> {
    let range = range.unwrap_or("24h");
    let Some((cur, _)) = windows(range) else {
        return Err(invalid_range(range));
    };
    wheres_in(cur, severity, service, q, attr, attr_not, scopes, binds)
}

/// The clauses of [`log_wheres`] for the window `cur`.
#[allow(clippy::too_many_arguments)]
fn wheres_in(
    cur: (i64, i64),
    severity: Option<&str>,
    service: Option<&str>,
    q: Option<&str>,
    attr: Option<&str>,
    attr_not: Option<&str>,
    scopes: &[String],
    binds: &mut Binds,
) -> Result<Vec<String>, String> {
    let mut wheres = vec![w(cur.0, cur.1)];
    if let Some(env) = scope::in_list("se.target_environment", scopes, binds) {
        wheres.push(format!(
            "EXISTS (SELECT 1 FROM spans se WHERE {env} AND (\
             se.trace_id = logs.trace_id \
             OR se.experiment_id = logs.log_attrs['experiment_id']))"
        ));
    }
    if let Some(sev) = severity.filter(|s| !s.is_empty()) {
        // Severity texts are short tokens (INFO/WARN/ERROR…): case-insensitive
        // exact match, not a contains search.
        let pattern = binds.text(&like_exact(sev));
        wheres.push(format!("severity_text ILIKE {pattern} ESCAPE '\\'"));
    }
    if let Some(svc) = service.filter(|s| !s.is_empty()) {
        wheres.push(format!("service_name = {}", binds.text(svc)));
    }
    if let Some(q) = q.filter(|s| !s.is_empty()) {
        if q.chars().count() > 200 {
            return Err("q too long (max 200 chars)".into());
        }
        let pattern = binds.text(&like_contains(q));
        wheres.push(format!("body ILIKE {pattern} ESCAPE '\\'"));
    }
    wheres.extend(attr_wheres(
        attr,
        attr_not,
        ("log_attrs", "resource_attrs"),
        binds,
    )?);
    Ok(wheres)
}

pub(crate) async fn logs(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<LogsParams>,
) -> Result<Json<Value>, ApiError> {
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };
    let mut binds = Binds::new();
    let wheres = log_wheres(
        params.range.as_deref(),
        params.severity.as_deref(),
        params.service.as_deref(),
        params.q.as_deref(),
        params.attr.as_deref(),
        params.attr_not.as_deref(),
        &principal.env_scopes,
        &mut binds,
    )
    .map_err(bad)?;
    let limit = params.limit.unwrap_or(200).clamp(1, 1000);
    let sql = logs_sql(&wheres, limit);
    let rows = with_reader(&state.db_path, move |reader| {
        reader
            .query_json_rows_bound(&sql, binds.params())
            .map_err(|e| e.to_string())
    })
    .await?;
    Ok(Json(json!({"count": rows.len(), "logs": rows})))
}

pub(crate) async fn logs_volume(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<LogsVolumeParams>,
) -> Result<Json<Value>, ApiError> {
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };
    let interval = params.interval.unwrap_or_else(|| "1h".into());
    let Some(bucket_s) = parse_interval(&interval) else {
        return Err(bad(format!(
            "invalid interval {interval:?}; expected 5m|1h|1d"
        )));
    };
    let mut binds = Binds::new();
    let wheres = log_wheres(
        params.range.as_deref(),
        params.severity.as_deref(),
        params.service.as_deref(),
        params.q.as_deref(),
        params.attr.as_deref(),
        params.attr_not.as_deref(),
        &principal.env_scopes,
        &mut binds,
    )
    .map_err(bad)?;
    // One row per (bucket, severity); the UI pivots into stacked series.
    let sql = volume_sql(bucket_s, &wheres);
    let rows = with_reader(&state.db_path, move |reader| {
        reader
            .query_json_rows_bound(&sql, binds.params())
            .map_err(|e| e.to_string())
    })
    .await?;
    Ok(Json(json!({
        "interval": interval,
        "bucket_s": bucket_s,
        "rows": rows,
    })))
}

/// The newest `limit` logs that `wheres` keeps.
fn logs_sql(wheres: &[String], limit: u32) -> String {
    format!(
        "SELECT ts_ns, severity_text, body, trace_id, span_id, service_name, \
         log_attrs['experiment_id'] AS experiment_id, log_attrs, resource_attrs \
         FROM logs WHERE {} ORDER BY ts_ns DESC LIMIT {limit}",
        wheres.join(" AND ")
    )
}

/// How many logs of each severity `wheres` keeps, per bucket of
/// `bucket_s` seconds.
fn volume_sql(bucket_s: i64, wheres: &[String]) -> String {
    format!(
        "SELECT {} AS ts, COALESCE(severity_text, 'UNKNOWN') AS severity, COUNT(*) AS count \
         FROM logs WHERE {} GROUP BY 1, 2 ORDER BY 1",
        bucket_expr(bucket_s),
        wheres.join(" AND ")
    )
}

/// The statements of the logs, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let every = wheres_in(
        (1_774_900_000_000_000_000, 1_774_986_400_000_000_000),
        Some("ERROR"),
        Some("checkout"),
        Some("timeout"),
        Some("http.method=GET"),
        Some("k8s.pod.name=api-0"),
        &["prod".to_string()],
        &mut Binds::new(),
    )
    .expect("valid filters");
    let window = wheres_in(
        (1_774_900_000_000_000_000, 1_774_986_400_000_000_000),
        None,
        None,
        None,
        None,
        None,
        &[],
        &mut Binds::new(),
    )
    .expect("a window");
    tumult_test_utils::sql_statements![
        logs_sql(&window, 200),
        logs_sql(&every, 200),
        volume_sql(3_600, &every),
    ]
}
