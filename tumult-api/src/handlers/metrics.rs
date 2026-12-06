//! `GET /api/timeseries`, `GET /api/metrics` and the raw-metric explorer
//! (`/api/metrics/catalog`, `/api/metrics/query`). The catalog lists every
//! raw metric name the reader may see; a query finds the table of its name
//! by asking the tables, not the catalog.

use crate::error::ApiError;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use sea_query::{Expr, ExprTrait, Order, SelectStatement};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query::{self, Built};
use tumult_lake::{scope, Reader};
use tumult_metrics::MetricDef;

use crate::auth::Principal;
use crate::sql_util::{
    bound_rows, bucket, built_rows, in_window, internal, invalid_range, read_bucket, windows,
    with_reader,
};
use crate::ApiState;

// ---------------------------------------------------------------------------
// GET /api/timeseries

#[derive(Deserialize)]
pub(crate) struct TimeseriesParams {
    metric: Option<String>,
    interval: Option<String>,
    range: Option<String>,
}

pub(crate) async fn timeseries(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<TimeseriesParams>,
) -> Result<Json<Value>, ApiError> {
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };
    let Some(metric) = params.metric.filter(|m| !m.is_empty()) else {
        return Err(bad("missing query parameter: metric".into()));
    };
    let range = params.range.unwrap_or_else(|| "24h".into());
    let (interval, bucket_s) = read_bucket(&range, params.interval.as_deref()).map_err(bad)?;
    let interval = interval.to_string();
    let Some((cur, _)) = windows(&range) else {
        return Err(bad(invalid_range(&range)));
    };

    let metrics_dir = state.metrics_dir.as_ref().clone();
    let defs = tumult_metrics::load_dir(&metrics_dir)
        .map_err(|e| internal(format!("load metrics: {e}")))?;
    let Some(def) = defs.iter().find(|d| d.name == metric) else {
        let available = defs
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("metric {metric:?} not found; available: {available}")})),
        )
            .into_response()
            .into());
    };
    let stmt = series_sql(def, bucket_s, cur, &principal.env_scopes)?;
    let description = def.description.clone();
    let unit = def.unit;
    let body = with_reader(&state.db_path, move |reader| {
        let rows = built_rows(reader, &stmt)?;
        Ok(json!({
            "metric": metric,
            "description": description,
            "unit": unit,
            "interval": interval,
            "range": range,
            "points": rows,
        }))
    })
    .await?;
    Ok(Json(body))
}

// ---------------------------------------------------------------------------
// GET /api/metrics

/// What `GET /api/metrics` says when the metrics folder is missing. It
/// names no path: the path is in the log of the daemon.
const NO_METRICS_FOLDER: &str = "No quick digests: the metrics folder of tumultd is missing. \
     Set KRONIKA_METRICS_DIR to the folder of your metric definitions, or start tumultd \
     in the folder that holds metrics/.";

/// What `GET /api/metrics` says when the metrics folder holds no metric
/// definition.
const NO_METRIC_DEFINITIONS: &str = "No quick digests: the metrics folder of tumultd holds no \
     metric definition. Add one as a .yaml file, or set KRONIKA_METRICS_DIR to the folder \
     that holds them.";

/// `GET /api/metrics`: the metric definitions of the metrics folder. When
/// the folder is missing or holds none, the list is empty and `notice`
/// says why and what to do about it.
pub(crate) async fn list_metrics(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let dir = state.metrics_dir.as_ref();
    let defs = match tumult_metrics::load_dir(dir) {
        Err(tumult_metrics::MetricsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            tracing::warn!(dir = %dir.display(), "the metrics folder is missing");
            return Ok(no_metrics(NO_METRICS_FOLDER));
        }
        loaded => loaded.map_err(|e| internal(format!("load metrics: {e}")))?,
    };
    if defs.is_empty() {
        return Ok(no_metrics(NO_METRIC_DEFINITIONS));
    }
    let metrics: Vec<Value> = defs
        .iter()
        .map(|d| json!({"name": d.name, "description": d.description, "unit": d.unit}))
        .collect();
    Ok(Json(json!({"metrics": metrics})))
}

/// An empty list of metrics, with the `notice` that says why.
fn no_metrics(notice: &str) -> Json<Value> {
    Json(json!({"metrics": [], "notice": notice}))
}

// ---------------------------------------------------------------------------
// GET /api/metrics/catalog + /api/metrics/query

/// Raw metric tables and their UI-facing type names, in preference order
/// (a name reused across tables resolves to the first match).
const METRIC_TABLES: [(&str, &str); 3] = [
    ("metric_sums", "sum"),
    ("metric_gauges", "gauge"),
    ("metric_histograms", "histogram"),
];

/// Catalog of raw metrics: every name → table types it appears in +
/// attribute keys of all its points, read from every row of the tables.
/// Scoped principals see only the points that name one of their
/// environments (`tumult_lake::scope::named_in`).
fn load_catalog(reader: &Reader, scopes: &[String]) -> Result<Vec<Value>, String> {
    let mut names: std::collections::BTreeMap<
        String,
        (Vec<String>, std::collections::BTreeSet<String>),
    > = std::collections::BTreeMap::new();
    for (table, kind) in METRIC_TABLES {
        let rows = bound_rows(reader, &catalog_sql(table, scopes))?;
        for row in rows {
            let Some(name) = row.get("metric_name").and_then(Value::as_str) else {
                continue;
            };
            let entry = names.entry(name.to_string()).or_default();
            let kind = kind.to_string();
            if !entry.0.contains(&kind) {
                entry.0.push(kind);
            }
            if let Some(keys) = row.get("k").and_then(Value::as_array) {
                for key in keys.iter().filter_map(Value::as_str) {
                    entry.1.insert(key.to_string());
                }
            }
        }
    }
    Ok(names
        .into_iter()
        .map(|(name, (types, dims))| {
            json!({
                "name": name,
                "types": types,
                "dimensions": dims.into_iter().collect::<Vec<_>>(),
            })
        })
        .collect())
}

/// The table of `name` and its type: the first of [`METRIC_TABLES`] with a
/// point of that name the reader may see, or `None`. One probe per table on
/// the indexed name column, inside the reader's scope, so a name outside
/// the scope is not found and its existence does not leak.
fn metric_table(
    reader: &Reader,
    name: &str,
    scopes: &[String],
) -> Result<Option<(&'static str, &'static str)>, String> {
    for (table, kind) in METRIC_TABLES {
        let hit = bound_rows(reader, &metric_hit_sql(table, name, scopes))?;
        if !hit.is_empty() {
            return Ok(Some((table, kind)));
        }
    }
    Ok(None)
}

pub(crate) async fn metrics_catalog(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let scopes = principal.env_scopes.clone();
    let metrics = with_reader(&state.db_path, move |reader| load_catalog(reader, &scopes)).await?;
    Ok(Json(json!({"metrics": metrics})))
}

/// Attribute keys may become part of a SQL expression, so they get the
/// same strict charset as metric identifiers (the metrics crate's own
/// check is private).
pub fn valid_attr_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 100
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

/// Approximate a quantile from histogram bucket counts with linear
/// interpolation inside the target bucket. `bounds` has one fewer entry
/// than `counts` (OTel explicit bounds); a quantile landing in the
/// overflow bucket clamps to the last explicit bound.
pub fn hist_quantile(counts: &[f64], bounds: &[f64], q: f64) -> Option<f64> {
    let total: f64 = counts.iter().sum();
    if total <= 0.0 {
        return None;
    }
    let target = q * total;
    let mut cum = 0.0;
    for (i, &c) in counts.iter().enumerate() {
        if c <= 0.0 {
            continue;
        }
        if cum + c >= target {
            let lo = if i == 0 {
                0.0
            } else {
                bounds.get(i - 1).copied().unwrap_or(0.0)
            };
            let hi = bounds
                .get(i)
                .copied()
                .unwrap_or_else(|| bounds.last().copied().unwrap_or(lo));
            return Some(lo + (target - cum) / c * (hi - lo));
        }
        cum += c;
    }
    bounds.last().copied()
}

#[derive(Deserialize)]
pub(crate) struct MetricQueryParams {
    name: Option<String>,
    group_by: Option<String>,
    range: Option<String>,
    interval: Option<String>,
}

/// Running aggregation for one histogram (bucket, group) cell.
#[derive(Default)]
struct HistAcc {
    count: u64,
    sum: f64,
    buckets: Vec<f64>,
    bounds: Vec<f64>,
}

pub(crate) async fn metrics_query(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<MetricQueryParams>,
) -> Result<Json<Value>, ApiError> {
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };
    let Some(name) = params.name.filter(|n| !n.is_empty()) else {
        return Err(bad("missing query parameter: name".into()));
    };
    if name.len() > 200 {
        return Err(bad("metric name too long".into()));
    }
    let range = params.range.unwrap_or_else(|| "24h".into());
    let (interval, bucket_s) = read_bucket(&range, params.interval.as_deref()).map_err(bad)?;
    let interval = interval.to_string();
    let Some((cur, _)) = windows(&range) else {
        return Err(bad(invalid_range(&range)));
    };
    let group_by = match params.group_by.as_deref().filter(|g| !g.is_empty()) {
        Some(g) if valid_attr_key(g) => Some(g.to_string()),
        Some(g) => {
            return Err(bad(format!(
                "invalid group_by {g:?}; expected lowercase [a-z0-9_.]+"
            )))
        }
        None => None,
    };

    let metric_name = name.clone();
    let scopes = principal.env_scopes.clone();
    let body = with_reader(&state.db_path, move |reader| {
        let Some((table, kind)) = metric_table(reader, &metric_name, &scopes)? else {
            return Ok(None);
        };

        // Pivot (bucket, group) rows into one series per group.
        let mut groups: std::collections::BTreeMap<Option<String>, Vec<Value>> =
            std::collections::BTreeMap::new();
        if kind == "histogram" {
            // Fetch raw rows and aggregate in Rust: elementwise bucket sums
            // per (bucket, group), then interpolate p95. Bounds are assumed
            // stable per metric — mixed schemas degrade to first-seen.
            let query = MetricQuery {
                table,
                name: &metric_name,
                cur,
                bucket_s,
                group_by: group_by.as_deref(),
            };
            let rows = built_rows(reader, &histogram_sql(&query, &scopes)?)?;
            let mut cells: std::collections::BTreeMap<(i64, Option<String>), HistAcc> =
                std::collections::BTreeMap::new();
            for row in &rows {
                let Some(ts) = row.get("ts").and_then(Value::as_i64) else {
                    continue;
                };
                let grp = row.get("grp").and_then(Value::as_str).map(str::to_owned);
                let acc = cells.entry((ts, grp)).or_default();
                acc.count += row.get("count").and_then(Value::as_u64).unwrap_or(0);
                acc.sum += row.get("sum").and_then(Value::as_f64).unwrap_or(0.0);
                if let Some(bc) = row.get("bucket_counts").and_then(Value::as_array) {
                    for (i, b) in bc.iter().enumerate() {
                        let v = b.as_f64().unwrap_or(0.0);
                        if i < acc.buckets.len() {
                            acc.buckets[i] += v;
                        } else {
                            acc.buckets.push(v);
                        }
                    }
                }
                if acc.bounds.is_empty() {
                    if let Some(eb) = row.get("explicit_bounds").and_then(Value::as_array) {
                        acc.bounds = eb.iter().filter_map(Value::as_f64).collect();
                    }
                }
            }
            for ((ts, grp), acc) in cells {
                if acc.count == 0 {
                    continue;
                }
                groups.entry(grp).or_default().push(json!({
                    "ts": ts,
                    "avg": acc.sum / acc.count as f64,
                    "p95": hist_quantile(&acc.buckets, &acc.bounds, 0.95),
                }));
            }
        } else {
            let query = MetricQuery {
                table,
                name: &metric_name,
                cur,
                bucket_s,
                group_by: group_by.as_deref(),
            };
            let rows = built_rows(reader, &points_sql(&query, kind, &scopes)?)?;
            for row in rows {
                let Some(ts) = row.get("ts").and_then(Value::as_i64) else {
                    continue;
                };
                let grp = row.get("grp").and_then(Value::as_str).map(str::to_owned);
                groups.entry(grp).or_default().push(json!({
                    "ts": ts,
                    "v": row.get("v").cloned().unwrap_or(Value::Null),
                }));
            }
        }

        let series: Vec<Value> = groups
            .into_iter()
            .map(|(grp, mut points)| {
                points.sort_by_key(|p| p.get("ts").and_then(Value::as_i64).unwrap_or(0));
                json!({"group": grp, "points": points})
            })
            .collect();
        Ok(Some(json!({
            "name": metric_name,
            "type": kind,
            "interval": interval,
            "range": range,
            "group_by": group_by,
            "series": series,
        })))
    })
    .await?;
    match body {
        Some(body) => Ok(Json(body)),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("metric {name:?} not found; see /api/metrics/catalog")})),
        )
            .into_response()
            .into()),
    }
}

/// The series of the metric `def` in buckets of `bucket_s` seconds over
/// `window`, for a user of the environments `scopes`. tumult-metrics writes
/// the SQL of the metric with no window, and its generator has no predicate
/// hook: the rows of its table are read through a subquery that keeps
/// those in the scopes and the window (the table and its time column are
/// validated `[a-z0-9_.]` identifiers). The values of the metric, the width
/// of a bucket and the scopes are bound in their order, then the two ends
/// of the window.
///
/// # Errors
///
/// The `500` answer when the metric has no SQL.
fn series_sql(
    def: &MetricDef,
    bucket_s: i64,
    window: (i64, i64),
    scopes: &[String],
) -> Result<Built, ApiError> {
    let mut binds = Binds::new();
    let sql = tumult_metrics::to_sql_bucketed(def, bucket_s * 1_000_000_000, &[], None, &mut binds)
        .map_err(|e| internal(e.to_string()))?;
    let (table, time) = (&def.source_table, &def.time_col);
    let mut keep: Vec<String> = scope::table_predicate(table, scopes, &mut binds)
        .into_iter()
        .collect();
    let from = binds.params().len() + 1;
    keep.push(format!("{time} >= ${from} AND {time} < ${}", from + 1));
    let sql = sql.replacen(
        &format!("FROM {table}"),
        &format!("FROM (SELECT * FROM {table} WHERE {})", keep.join(" AND ")),
        1,
    );
    let mut values: Vec<sea_query::Value> = binds
        .params()
        .iter()
        .map(|text| text.clone().into())
        .collect();
    values.extend([window.0.into(), window.1.into()]);
    let params = query::bind(sea_query::Values(values)).map_err(|e| internal(e.to_string()))?;
    Ok(Built { sql, params })
}

/// The metric names of `table` in the environments `scopes`, each with the
/// attribute keys of its points.
fn catalog_sql(table: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let env = scope::table_predicate(table, scopes, &mut binds)
        .map_or_else(String::new, |pred| format!(" WHERE {pred}"));
    let sql = format!(
        "SELECT metric_name, list_distinct(flatten(list(k))) AS k \
         FROM (SELECT DISTINCT metric_name, map_keys(attrs) AS k FROM {table}{env}) AS key_lists \
         GROUP BY metric_name"
    );
    Bound { sql, binds }
}

/// Whether `table` has a point of the metric `name` in the environments
/// `scopes`.
fn metric_hit_sql(table: &str, name: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let name = binds.text(name);
    let env = scope::and(scope::table_predicate(table, scopes, &mut binds));
    let sql = format!("SELECT 1 AS hit FROM {table} WHERE metric_name = {name}{env} LIMIT 1");
    Bound { sql, binds }
}

/// What a query of one raw metric asks for.
struct MetricQuery<'a> {
    /// The table of the metric, one of [`METRIC_TABLES`].
    table: &'a str,
    name: &'a str,
    /// The window, in unix nanoseconds.
    cur: (i64, i64),
    bucket_s: i64,
    /// The attribute the points are grouped by, a valid key.
    group_by: Option<&'a str>,
}

impl MetricQuery<'_> {
    /// The points of the metric in its window and in the environments
    /// `scopes`, with the start of their bucket as `ts`, the first column.
    fn points(&self, scopes: &[String]) -> SelectStatement {
        let mut select = sea_query::Query::select();
        select
            .expr_as(bucket(Expr::col("ts_ns"), self.bucket_s), "ts")
            .from(self.table.to_string())
            .and_where(Expr::col("metric_name").eq(self.name));
        for bound in in_window("ts_ns", self.cur) {
            select.and_where(bound);
        }
        let mut binds = Binds::new();
        if let Some(sql) = scope::table_predicate(self.table, scopes, &mut binds) {
            select.and_where(query::fragment(Bound { sql, binds }));
        }
        select
    }

    /// The group column `grp` of `select`, its key bound, when the points
    /// are grouped. `map_extract_value` is what `attrs[key]` reads.
    fn group_column(&self, select: &mut SelectStatement) {
        if let Some(key) = self.group_by {
            select.expr_as(
                Expr::cust_with_values("map_extract_value(attrs, $1)", [key]),
                "grp",
            );
        }
    }
}

/// The most histogram points a query reads.
const HISTOGRAM_LIMIT: u64 = 10_000;

/// The histogram points of a query in the environments `scopes`, the first
/// by bucket. Every value is bound.
///
/// # Errors
///
/// When a value cannot be bound.
fn histogram_sql(query: &MetricQuery<'_>, scopes: &[String]) -> Result<Built, String> {
    let mut select = query.points(scopes);
    select.expr(Expr::cust("count, sum, bucket_counts, explicit_bounds"));
    query.group_column(&mut select);
    select
        .order_by_expr(Expr::cust("1"), Order::Asc)
        .limit(HISTOGRAM_LIMIT);
    Built::select(&select).map_err(|e| e.to_string())
}

/// The sum or gauge points of a query of the type `kind`, per bucket, in
/// the environments `scopes`. Every value is bound.
///
/// # Errors
///
/// When a value cannot be bound.
fn points_sql(query: &MetricQuery<'_>, kind: &str, scopes: &[String]) -> Result<Built, String> {
    let mut select = query.points(scopes);
    let agg = if kind == "sum" {
        "SUM(value) AS v"
    } else {
        "AVG(value) AS v"
    };
    select.expr(Expr::cust(agg));
    query.group_column(&mut select);
    select.add_group_by([Expr::cust("1")]);
    if query.group_by.is_some() {
        select.add_group_by([Expr::cust("3")]);
    }
    select.order_by_expr(Expr::cust("1"), Order::Asc);
    Built::select(&select).map_err(|e| e.to_string())
}

/// The statements of the metrics, for the SQL corpus: each shipped metric
/// definition over a day, and each raw metric table.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use tumult_test_utils::sql_corpus::Statement;
    let prod = vec!["prod".to_string()];
    let cur = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    let defs = tumult_metrics::load_dir(&shipped).expect("the shipped metrics");
    let mut out: Vec<Statement> = defs
        .iter()
        .map(|def| {
            Statement::new(
                format!("{}:series_sql({})", file!(), def.name),
                series_sql(def, 3_600, cur, &prod).expect("the SQL of a shipped metric"),
            )
        })
        .collect();
    for (table, kind) in METRIC_TABLES {
        let query = MetricQuery {
            table,
            name: "http.server.duration",
            cur,
            bucket_s: 3_600,
            group_by: Some("http.route"),
        };
        let mut statements = vec![
            Statement::new(
                format!("{}:catalog_sql({table})", file!()),
                catalog_sql(table, &prod),
            ),
            Statement::new(
                format!("{}:metric_hit_sql({table})", file!()),
                metric_hit_sql(table, "http.server.duration", &prod),
            ),
        ];
        let (builder, points) = if kind == "histogram" {
            (
                "histogram_sql",
                histogram_sql(&query, &prod).expect("histogram points"),
            )
        } else {
            (
                "points_sql",
                points_sql(&query, kind, &prod).expect("points"),
            )
        };
        statements.push(Statement::new(
            format!("{}:{builder}({table})", file!()),
            points,
        ));
        out.extend(statements);
    }
    let ungrouped = MetricQuery {
        table: "metric_gauges",
        name: "process.cpu",
        cur,
        bucket_s: 300,
        group_by: None,
    };
    let gauges = |scopes: &[String]| points_sql(&ungrouped, "gauge", scopes).expect("points");
    out.extend(tumult_test_utils::sql_statements![
        catalog_sql("metric_sums", &[]),
        gauges(&[]),
    ]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: (i64, i64) = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    const TOMORROW: (i64, i64) = (1_774_986_400_000_000_000, 1_775_072_800_000_000_000);

    /// Who reads only the environment `env`.
    fn scoped(env: &str) -> Vec<String> {
        vec![env.to_string()]
    }

    /// A query of the raw metric `name` of `table` over `cur`, in buckets of
    /// `bucket_s` seconds, grouped by `group_by`.
    fn query<'a>(
        table: &'a str,
        name: &'a str,
        cur: (i64, i64),
        bucket_s: i64,
        group_by: &'a str,
    ) -> MetricQuery<'a> {
        MetricQuery {
            table,
            name,
            cur,
            bucket_s,
            group_by: Some(group_by),
        }
    }

    #[test]
    fn two_queries_of_a_raw_metric_that_differ_only_in_their_values_get_one_statement_text() {
        for (table, kind) in METRIC_TABLES {
            let one = query(table, "http.server.duration", TODAY, 300, "http.route");
            let two = query(table, "x' OR '1'='1", TOMORROW, 86_400, "k8s.pod.name");

            let (one, two) = if kind == "histogram" {
                let one = histogram_sql(&one, &scoped("prod")).unwrap();
                (one, histogram_sql(&two, &scoped("dev")).unwrap())
            } else {
                let one = points_sql(&one, kind, &scoped("prod")).unwrap();
                (one, points_sql(&two, kind, &scoped("dev")).unwrap())
            };

            assert_eq!(one.sql, two.sql, "{table}");
        }
    }

    #[test]
    fn two_series_of_a_metric_over_different_windows_get_one_statement_text() {
        let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
        for def in tumult_metrics::load_dir(&shipped).unwrap() {
            let one = series_sql(&def, 3_600, TODAY, &scoped("prod")).unwrap();
            let two = series_sql(&def, 3_600, TOMORROW, &scoped("dev")).unwrap();

            assert_eq!(one.sql, two.sql, "{}", def.name);
        }
    }

    #[test]
    fn two_series_of_a_metric_in_buckets_of_different_widths_get_one_statement_text() {
        let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
        for def in tumult_metrics::load_dir(&shipped).unwrap() {
            let seconds = series_sql(&def, 15, TODAY, &scoped("prod")).unwrap();
            let days = series_sql(&def, 86_400, TODAY, &scoped("prod")).unwrap();

            assert_eq!(seconds.sql, days.sql, "{}", def.name);
        }
    }
}
