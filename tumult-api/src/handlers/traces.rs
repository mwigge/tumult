//! `GET /api/traces` (+ `/durations`, `/{id}`).

use crate::error::ApiError;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::scope;

use crate::auth::Principal;
use crate::sql_util::{
    attr_kv, bound_rows, env_trace_exists, invalid_range, run_outcome_where, w, windows,
    with_reader,
};
use crate::ApiState;

// ---------------------------------------------------------------------------
// GET /api/traces + /api/traces/durations + /api/traces/{id}

#[derive(Deserialize)]
pub(crate) struct TracesParams {
    range: Option<String>,
    service: Option<String>,
    min_duration_ms: Option<f64>,
    outcome: Option<String>,
    attr: Option<String>,
    attr_not: Option<String>,
}

/// The outcome predicate on a trace `t` and the completed log `l` of its
/// run, with the outcome bound in `binds`; `None` passes everything.
fn outcome_where(outcome: Option<&str>, binds: &mut Binds) -> Result<Option<String>, String> {
    outcome
        .filter(|o| !o.is_empty())
        .map(|outcome| run_outcome_where(outcome, "t", "l", binds))
        .transpose()
}

pub(crate) async fn traces(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<TracesParams>,
) -> Result<Json<Value>, ApiError> {
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };

    // Span-level window (traces are grouped only from spans inside it).
    let mut span_wheres = Vec::new();
    if let Some(range) = &params.range {
        let Some((cur, _)) = windows(range) else {
            return Err(bad(invalid_range(range)));
        };
        span_wheres.push(w(cur.0, cur.1));
    }
    let span_where = if span_wheres.is_empty() {
        "TRUE".to_string()
    } else {
        span_wheres.join(" AND ")
    };

    // Trace-level filters (they must not shrink the span set being grouped).
    let mut binds = Binds::new();
    let mut trace_wheres = Vec::new();
    // Scoped principals see only traces carrying an in-scope environment.
    if let Some(exists) = env_trace_exists("t", &principal.env_scopes, &mut binds) {
        trace_wheres.push(exists);
    }
    if let Some(service) = params.service.as_deref().filter(|s| !s.is_empty()) {
        trace_wheres.push(service_trace_sql(service, &mut binds));
    }
    if let Some(min_ms) = params.min_duration_ms {
        if !(min_ms.is_finite() && min_ms >= 0.0) {
            return Err(bad("min_duration_ms must be a non-negative number".into()));
        }
        trace_wheres.push(min_duration_sql(min_ms));
    }
    if let Some(ow) = outcome_where(params.outcome.as_deref(), &mut binds).map_err(bad)? {
        trace_wheres.push(ow);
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
            return Err(bad(format!("invalid attr filter {raw:?}; expected k=v")));
        };
        trace_wheres.push(attr_trace_sql(k, v, negate, &mut binds));
    }
    let trace_where = if trace_wheres.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", trace_wheres.join(" AND "))
    };

    // Group spans into traces. The display root is the (earliest) span with
    // no parent; traces without one fall back to the earliest span. Only
    // experiment runs have an outcome.
    let stmt = Bound {
        sql: traces_sql(&span_where, &trace_where),
        binds,
    };
    let rows = with_reader(&state.db_path, move |reader| bound_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "traces": rows})))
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
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };
    let mut cur = None;
    if let Some(range) = &params.range {
        let Some((window, _)) = windows(range) else {
            return Err(bad(invalid_range(range)));
        };
        cur = Some(window);
    }
    // Both statements read the same roots, so they share their values.
    let mut binds = Binds::new();
    let span_where = durations_where(&principal.env_scopes, cur, &mut binds);
    let body = with_reader(&state.db_path, move |reader| {
        let points = reader
            .query_json_rows_bound(&durations_sql(&span_where), binds.params())
            .map_err(|e| e.to_string())?;
        let pct = reader
            .query_json_rows_bound(&quantiles_sql(&span_where), binds.params())
            .map_err(|e| e.to_string())?;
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

/// The traces `t` that took at least `min_ms` milliseconds.
fn min_duration_sql(min_ms: f64) -> String {
    format!("t.duration_ns >= {}", (min_ms * 1e6) as i64)
}

/// The traces with a span of the service `service`, bound in `binds`, as a
/// predicate on a trace `t`.
fn service_trace_sql(service: &str, binds: &mut Binds) -> String {
    format!(
        "EXISTS (SELECT 1 FROM spans sx WHERE sx.trace_id = t.trace_id \
         AND sx.service_name = {})",
        binds.text(service)
    )
}

/// The traces with a span whose attribute `k` is `v`, or, with `negate`,
/// those without one, as a predicate on a trace `t`. `k` and `v` are bound
/// in `binds`.
fn attr_trace_sql(k: &str, v: &str, negate: bool, binds: &mut Binds) -> String {
    let not = if negate { "NOT " } else { "" };
    let (k, v) = (binds.text(k), binds.text(v));
    format!(
        "{not}EXISTS (SELECT 1 FROM spans sx WHERE sx.trace_id = t.trace_id \
         AND (sx.span_attrs[{k}] = {v} OR sx.resource_attrs[{k}] = {v}))"
    )
}

/// The newest 200 traces grouped from the spans `span_where` keeps, that
/// `trace_where` keeps. Group spans into traces. The display root is the
/// (earliest) span with no parent; traces without one fall back to the
/// earliest span. Only experiment runs have an outcome.
fn traces_sql(span_where: &str, trace_where: &str) -> String {
    let status = tumult_lake::run_outcome_sql("t", "l");
    format!(
        "SELECT t.trace_id, t.started_ns, t.duration_ns, t.span_count, t.error_count, \
         COALESCE(r.span_name, t.first_span) AS root_name, \
         COALESCE(r.service_name, t.first_service) AS service_name, \
         t.experiment_id, t.experiment_name, \
         {status} AS status \
         FROM ( \
           SELECT trace_id, MIN(ts_ns) AS started_ns, \
                  MAX(ts_ns + duration_ns) - MIN(ts_ns) AS duration_ns, \
                  COUNT(*) AS span_count, \
                  COUNT(*) FILTER (WHERE status_code = 'Error') AS error_count, \
                  MAX(experiment_id) AS experiment_id, \
                  MAX(experiment_name) AS experiment_name, \
                  MAX(outcome_status) AS outcome_status, \
                  arg_min(span_name, ts_ns) AS first_span, \
                  arg_min(service_name, ts_ns) AS first_service \
           FROM spans WHERE {span_where} GROUP BY trace_id \
         ) t \
         LEFT JOIN ( \
           SELECT trace_id, span_name, service_name, \
                  ROW_NUMBER() OVER (PARTITION BY trace_id ORDER BY ts_ns) AS rn \
           FROM spans WHERE parent_span_id IS NULL \
         ) r ON r.trace_id = t.trace_id AND r.rn = 1 \
         {} \
         {trace_where} ORDER BY t.started_ns DESC LIMIT 200",
        tumult_lake::run_completion_join_sql("t", "l", None)
    )
}

/// The root spans of the traces in the environments `scopes`, bound in
/// `binds`, in the window `cur` when there is one.
fn durations_where(scopes: &[String], cur: Option<(i64, i64)>, binds: &mut Binds) -> String {
    let mut span_where = "parent_span_id IS NULL".to_string();
    if let Some(exists) = env_trace_exists("spans", scopes, binds) {
        span_where.push_str(&format!(" AND {exists}"));
    }
    if let Some(cur) = cur {
        span_where.push_str(&format!(" AND {}", w(cur.0, cur.1)));
    }
    span_where
}

/// The durations of the root spans `span_where` keeps.
fn durations_sql(span_where: &str) -> String {
    format!(
        "SELECT trace_id, ts_ns, duration_ns / 1000000.0 AS duration_ms \
         FROM spans WHERE {span_where} ORDER BY ts_ns LIMIT 1000"
    )
}

/// The quantiles of the durations of the root spans `span_where` keeps.
fn quantiles_sql(span_where: &str) -> String {
    format!(
        "SELECT quantile_cont(duration_ns, 0.5) / 1000000.0 AS p50, \
         quantile_cont(duration_ns, 0.95) / 1000000.0 AS p95, \
         quantile_cont(duration_ns, 0.99) / 1000000.0 AS p99 \
         FROM spans WHERE {span_where}"
    )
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
    let mut binds = Binds::new();
    let trace_where = format!(
        "WHERE {} AND {} AND {} AND {}",
        env_trace_exists("t", &prod, &mut binds).expect("a scope"),
        min_duration_sql(5.0),
        service_trace_sql("checkout", &mut binds),
        outcome_where(Some("failed"), &mut binds)
            .expect("an outcome")
            .expect("a predicate"),
    );
    let attr_where = format!(
        "WHERE {}",
        attr_trace_sql("http.method", "GET", true, &mut Binds::new())
    );
    let unscoped = durations_where(&[], None, &mut Binds::new());
    let scoped = durations_where(&prod, Some(cur), &mut Binds::new());
    tumult_test_utils::sql_statements![
        traces_sql("TRUE", ""),
        traces_sql(&w(cur.0, cur.1), &trace_where),
        traces_sql("TRUE", &attr_where),
        durations_sql(&unscoped),
        durations_sql(&scoped),
        quantiles_sql(&scoped),
        trace_spans_sql("trace-1", &[]),
        trace_spans_sql("trace-1", &prod),
        trace_logs_sql("trace-1"),
    ]
}
