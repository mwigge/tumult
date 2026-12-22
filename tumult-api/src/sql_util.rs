//! Shared helpers: time windows, SQL predicates with bound values,
//! per-user environment scoping, the read-only-reader wrapper and small
//! row→JSON reducers used by the query handlers.

use crate::error::ApiError;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use sea_query::{Expr, ExprTrait, IntoColumnRef};
use serde_json::{json, Value};
use tumult_core::types::ExperimentStatus;
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query::{fragment, Built};
use tumult_lake::{scope, Reader, RunVerdict, SqlParam, Store};

// ---------------------------------------------------------------------------
// helpers

/// Current time as epoch nanoseconds.
pub(crate) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

/// Every `range` the API accepts, shortest first, with its length in
/// seconds and the [`INTERVALS`] bucket a chart over it is cut into. One
/// table for every endpoint, so a page never offers a window its
/// neighbour refuses, and a chart of a range has the same bars on every
/// page: from 7 bars for a week to 72 for 6 hours.
pub(crate) const RANGES: [(&str, i64, &str); 7] = [
    ("15m", 15 * 60, "15s"),
    ("1h", 3_600, "1m"),
    ("6h", 6 * 3_600, "5m"),
    ("24h", 86_400, "1h"),
    ("7d", 7 * 86_400, "1d"),
    ("14d", 14 * 86_400, "1d"),
    ("30d", 30 * 86_400, "1d"),
];

/// Every `interval` a bucketed read accepts, with its width in seconds.
pub(crate) const INTERVALS: [(&str, i64); 5] = [
    ("15s", 15),
    ("1m", 60),
    ("5m", 300),
    ("1h", 3_600),
    ("1d", 86_400),
];

/// A [`RANGES`] token → seconds.
pub(crate) fn parse_range(range: &str) -> Option<i64> {
    RANGES
        .iter()
        .find(|(token, ..)| *token == range)
        .map(|(_, seconds, _)| *seconds)
}

/// The tokens of [`RANGES`] as a refusal names them, such as `15m|1h`.
pub(crate) fn range_tokens() -> String {
    let accepted: Vec<&str> = RANGES.iter().map(|(token, ..)| *token).collect();
    accepted.join("|")
}

/// The one message for a `range` outside [`RANGES`].
pub(crate) fn invalid_range(range: &str) -> String {
    format!("invalid range {range:?}; expected {}", range_tokens())
}

/// The bucket of a bucketed read over `range`: the `interval` the request
/// names, else the one [`RANGES`] gives the range. Its token and its width
/// in seconds.
///
/// # Errors
///
/// The message of the `400` answer for a range outside [`RANGES`], an
/// interval outside [`INTERVALS`], or more than [`MAX_BUCKETS`] buckets.
pub(crate) fn read_bucket<'a>(
    range: &str,
    interval: Option<&'a str>,
) -> Result<(&'a str, i64), String> {
    let Some((_, length, own)) = RANGES.iter().find(|(token, ..)| *token == range) else {
        return Err(invalid_range(range));
    };
    let interval = interval.unwrap_or(own);
    let seconds = parse_interval(interval).ok_or_else(|| invalid_interval(interval))?;
    let buckets = length / seconds;
    if buckets > MAX_BUCKETS {
        return Err(format!(
            "interval {interval:?} over range {range:?} gives {buckets} buckets; at most {MAX_BUCKETS}"
        ));
    }
    Ok((interval, seconds))
}

/// How far before a window a parent span may start and still be joined to
/// a child inside it. Bounds the parent side of the span self-joins.
pub(crate) use tumult_lake::calls::PARENT_LOOKBACK_NS;

/// SQL for one Star Map id segment of `expr`: `%`, `/` and `|` are
/// percent-encoded, as `tumult_graph::starmap` encodes them.
pub(crate) fn id_segment_sql(expr: &str) -> String {
    format!("replace(replace(replace({expr}, '%', '%25'), '/', '%2F'), '|', '%7C')")
}

/// SQL for the environment segment of a Star Map id: `-` when `expr` is
/// missing, so an environment literally named `-` is encoded.
pub(crate) fn env_segment_sql(expr: &str) -> String {
    format!(
        "CASE WHEN {expr} IS NULL OR {expr} = '' THEN '-' WHEN {expr} = '-' THEN '%2D' \
         ELSE {} END",
        id_segment_sql(expr)
    )
}

/// The most buckets one read cuts its range into: five minutes over
/// thirty days, the finest the API took before the short ranges.
pub(crate) const MAX_BUCKETS: i64 = 30 * 288;

/// An [`INTERVALS`] token → seconds.
pub(crate) fn parse_interval(interval: &str) -> Option<i64> {
    INTERVALS
        .iter()
        .find(|(token, _)| *token == interval)
        .map(|(_, seconds)| *seconds)
}

/// The one message for an `interval` outside [`INTERVALS`].
pub(crate) fn invalid_interval(interval: &str) -> String {
    let accepted: Vec<&str> = INTERVALS.iter().map(|(token, _)| *token).collect();
    format!(
        "invalid interval {interval:?}; expected {}",
        accepted.join("|")
    )
}

/// Window `[from, to)` for `range` ending at now, and the previous equal
/// window before it.
pub(crate) fn windows(range: &str) -> Option<((i64, i64), (i64, i64))> {
    let secs = parse_range(range)?;
    let to = now_ns();
    let from = to - secs * 1_000_000_000;
    Some(((from, to), (from - secs * 1_000_000_000, from)))
}

/// How a run can end, in the spelling of the journal.
const RUN_ENDINGS: [&str; 6] = [
    "completed",
    "deviated",
    "failed",
    "aborted",
    "interrupted",
    "halted",
];

/// The predicate of the `outcome` filter on a list of runs: one of
/// [`RUN_ENDINGS`] in any case, or `incomplete` for a run that has not
/// ended. `span` and `log` are the aliases that
/// [`tumult_lake::run_outcome_sql`] takes; the ending is bound in `binds`.
///
/// # Errors
/// The message of the `400` answer when `outcome` is neither.
pub(crate) fn run_outcome_where(
    outcome: &str,
    span: &str,
    log: &str,
    binds: &mut Binds,
) -> Result<String, String> {
    let wanted = outcome.to_ascii_lowercase();
    let status = tumult_lake::run_outcome_sql(span, log);
    if wanted == "incomplete" {
        return Ok(format!("{status} IS NULL"));
    }
    if RUN_ENDINGS.contains(&wanted.as_str()) {
        return Ok(format!("{status} = {}", binds.text(&wanted)));
    }
    Err(format!(
        "invalid outcome {wanted:?}; expected {}|incomplete",
        RUN_ENDINGS.join("|")
    ))
}

/// The `outcome` filter of [`run_outcome_where`] for a statement built at
/// run time, its ending bound.
///
/// # Errors
/// The message of the `400` answer when `outcome` is no ending of a run.
pub(crate) fn run_outcome_filter(outcome: &str, span: &str, log: &str) -> Result<Expr, String> {
    let mut binds = Binds::new();
    let sql = run_outcome_where(outcome, span, log, &mut binds)?;
    Ok(fragment(Bound { sql, binds }))
}

/// Time-window predicate on `ts_ns`.
pub(crate) fn w(from: i64, to: i64) -> String {
    format!("ts_ns >= {from} AND ts_ns < {to}")
}

/// The rows whose time `column` falls in the window `[from, to)`, for a
/// statement built at run time: the two ends, each bound.
pub(crate) fn in_window<C>(column: C, (from, to): (i64, i64)) -> [Expr; 2]
where
    C: IntoColumnRef + Clone,
{
    [
        Expr::col(column.clone()).gte(from),
        Expr::col(column).lt(to),
    ]
}

/// The run pass rate, as an SQL aggregate over runs, by the rule of the
/// lake ([`tumult_lake::run_pass_rate_sql`]). `span` is the alias of a row
/// of `run_roots` and `log` the alias of its row of `run_completions`, as
/// for [`tumult_lake::run_outcome_sql`]. The card of the home page, its
/// sparkline, its targets and the answer of `/api/ask` all read this one.
pub(crate) fn run_pass_rate_sql(span: &str, log: &str) -> String {
    let verdict = tumult_lake::run_verdict_sql(&tumult_lake::run_outcome_sql(span, log));
    tumult_lake::run_pass_rate_sql(&verdict)
}

/// The deviation rate, as an SQL aggregate over runs: the share of the
/// runs that deviated among the runs that passed or failed, the runs of
/// [`run_pass_rate_sql`]. It reads the status each run ended with, so a
/// run stored only as a journal counts as much as a run that sent its
/// trace. A failed or halted run is a fail but no deviation. NULL when no
/// run passed or failed. `span` and `log` are as for [`run_pass_rate_sql`].
pub(crate) fn run_deviation_rate_sql(span: &str, log: &str) -> String {
    let outcome = tumult_lake::run_outcome_sql(span, log);
    let verdict = tumult_lake::run_verdict_sql(&outcome);
    format!(
        "count(*) FILTER (WHERE {outcome} = '{deviated}') \
         / nullif(count(*) FILTER (WHERE {verdict} IN ('{pass}', '{fail}')), 0)",
        deviated = ExperimentStatus::Deviated,
        pass = RunVerdict::Pass.as_str(),
        fail = RunVerdict::Fail.as_str(),
    )
}

/// The principal's scopes as one bound parameter: a JSON list, or null for
/// every environment. Read in the statement with [`in_scopes`].
pub(crate) fn scopes_param(scopes: &[String]) -> SqlParam {
    if scopes.is_empty() {
        return SqlParam::Null;
    }
    SqlParam::text_list(scopes)
}

/// `$n` holds [`scopes_param`]: the predicate that keeps `column` inside
/// the principal's scopes.
pub(crate) fn in_scopes(n: usize, column: &str) -> String {
    format!(
        "(${n} IS NULL OR list_contains(\
         from_json(CAST(${n} AS VARCHAR), '[\"VARCHAR\"]'), {column}))"
    )
}

/// EXISTS predicate scoping spans/logs rows to an in-scope experiment
/// trace: `target_environment` lives only on the root span, so child spans
/// and log rows reach it through `trace_id` correlation. Rows with no
/// in-scope linkage are hidden from scoped principals (fail closed). The
/// names of `scopes` are bound in `binds`.
pub(crate) fn env_trace_exists(
    alias: &str,
    scopes: &[String],
    binds: &mut Binds,
) -> Option<String> {
    scope::in_list("se.target_environment", scopes, binds).map(|env| {
        format!("EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = {alias}.trace_id AND {env})")
    })
}

/// Parse a click-to-filter `k=v` parameter into (key, value); the key must
/// be non-empty (the value may be, to filter for empty attrs).
pub(crate) fn attr_kv(s: &str) -> Option<(&str, &str)> {
    let (k, v) = s.split_once('=')?;
    if k.is_empty() {
        None
    } else {
        Some((k, v))
    }
}

/// Click-to-filter predicates on the attribute maps, for the logs list
/// (`log_attrs` / `resource_attrs` columns) and — via `span_alias` — for the
/// traces list (`EXISTS` over any span of the trace). `attr` keeps only
/// rows where the key has exactly the value in either map; `attr_not`
/// excludes them (NULL-safe: rows lacking the key survive `attr_not`). The
/// keys and values are bound in `binds`. A map is read with
/// `map_extract_value`, which is what `map[key]` reads, so a statement
/// built at run time can hold the predicates as a fragment.
pub(crate) fn attr_wheres(
    attr: Option<&str>,
    attr_not: Option<&str>,
    key_cols: (&str, &str),
    binds: &mut Binds,
) -> Result<Vec<String>, String> {
    let (a, b) = key_cols;
    let mut wheres = Vec::new();
    if let Some(raw) = attr.filter(|s| !s.is_empty()) {
        let Some((k, v)) = attr_kv(raw) else {
            return Err(format!("invalid attr {raw:?}; expected k=v"));
        };
        let (k, v) = (binds.text(k), binds.text(v));
        wheres.push(format!(
            "(map_extract_value({a}, {k}) = {v} OR map_extract_value({b}, {k}) = {v})"
        ));
    }
    if let Some(raw) = attr_not.filter(|s| !s.is_empty()) {
        let Some((k, v)) = attr_kv(raw) else {
            return Err(format!("invalid attr_not {raw:?}; expected k=v"));
        };
        let (k, v) = (binds.text(k), binds.text(v));
        wheres.push(format!(
            "NOT (COALESCE(map_extract_value({a}, {k}) = {v}, false) \
             OR COALESCE(map_extract_value({b}, {k}) = {v}, false))"
        ));
    }
    Ok(wheres)
}

/// 500 JSON error response. The full error is logged server-side — store
/// errors carry schema, file paths and internal state that must not reach
/// clients, so the body is a fixed generic message.
pub fn internal(msg: String) -> ApiError {
    tracing::error!(error = %msg, "internal error");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": "internal error"})),
    )
        .into_response()
        .into()
}

/// Run `f` with a fresh read-only reader on a blocking thread; map any
/// failure to a 500 JSON error (details logged, never returned).
pub(crate) async fn with_reader<T>(
    db_path: &std::path::Path,
    f: impl FnOnce(&Reader) -> Result<T, String> + Send + 'static,
) -> Result<T, ApiError>
where
    T: Send + 'static,
{
    let db = db_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let store = Store::at(&db);
        let reader = store.read_only().map_err(|e| e.to_string())?;
        f(&reader)
    })
    .await
    .map_err(|e| internal(format!("query task failed: {e}")))?
    .map_err(internal)
}

/// Run `read` as [`with_reader`] does, close the lake, and only then
/// `build` the answer from what it gave. No process can write a lake that
/// another one reads, so what takes time without the lake is done after.
pub(crate) async fn read_then_build<R, T>(
    db_path: &std::path::Path,
    read: impl FnOnce(&Reader) -> Result<R, String> + Send + 'static,
    build: impl FnOnce(R) -> Result<T, String> + Send + 'static,
) -> Result<T, ApiError>
where
    R: Send + 'static,
    T: Send + 'static,
{
    let found = with_reader(db_path, read).await?;
    tokio::task::spawn_blocking(move || build(found))
        .await
        .map_err(|e| internal(format!("build task failed: {e}")))?
        .map_err(internal)
}

/// The rows of the statement `stmt`, run with its bound values.
pub(crate) fn bound_rows(reader: &Reader, stmt: &Bound) -> Result<Vec<Value>, String> {
    reader
        .query_json_rows_bound(&stmt.sql, stmt.binds.params())
        .map_err(|e| e.to_string())
}

/// The rows of the statement `stmt` built at run time, run with its bound
/// values.
pub(crate) fn built_rows(reader: &Reader, stmt: &Built) -> Result<Vec<Value>, String> {
    reader
        .query_json_rows_bound(&stmt.sql, &stmt.params)
        .map_err(|e| e.to_string())
}

/// First row's `v` column as `f64` (`None` when no rows or NULL).
pub(crate) fn scalar(reader: &Reader, stmt: &Built) -> Result<Option<f64>, String> {
    let rows = built_rows(reader, stmt)?;
    Ok(rows
        .first()
        .and_then(|r| r.get("v"))
        .and_then(Value::as_f64))
}

/// `{ts, v}` rows as a JSON array (bucketed series).
pub(crate) fn series(reader: &Reader, stmt: &Built) -> Result<Vec<Value>, String> {
    let rows = built_rows(reader, stmt)?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let ts = r.get("ts")?.as_i64()?;
            let v = r.get("v").and_then(Value::as_f64)?;
            Some(json!({"ts": ts, "v": v}))
        })
        .collect())
}

/// The start of the bucket of `bucket_s` seconds that holds the time
/// `column`, in epoch seconds, for a statement built at run time: the
/// width of the bucket is bound.
pub(crate) fn bucket(column: Expr, bucket_s: i64) -> Expr {
    let ns = bucket_s * 1_000_000_000;
    Expr::cust_with_exprs("($1 // $2) * $2 // 1000000000", [column, Expr::val(ns)])
}

/// The predicates of this module in the statements that read them, for the
/// SQL corpus. The others are in the statements of the handlers.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use tumult_test_utils::sql_fragment;
    vec![
        sql_fragment!(
            "SELECT count(*) AS n FROM run_roots AS s \
             LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id WHERE {}",
            run_outcome_where("incomplete", "s", "l", &mut Binds::new()).expect("an outcome")
        ),
        sql_fragment!(
            "SELECT count(*) AS n FROM run_roots WHERE {}",
            in_scopes(1, "target_environment")
        ),
        sql_fragment!("SELECT {} AS id FROM spans", id_segment_sql("service_name")),
        sql_fragment!(
            "SELECT {} AS env FROM spans",
            env_segment_sql("target_environment")
        ),
        sql_fragment!(
            "SELECT count(*) AS n FROM logs WHERE {}",
            attr_wheres(
                Some("k=v"),
                Some("a=b"),
                ("log_attrs", "resource_attrs"),
                &mut Binds::new()
            )
            .expect("valid filters")
            .join(" AND ")
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_range_is_cut_into_buckets_that_give_a_chart_seven_bars_or_more() {
        for (range, seconds, interval) in RANGES {
            let width = parse_interval(interval).expect("a bucket of the intervals");

            assert!(seconds / width >= 7, "{range} in buckets of {interval}");
            assert!(seconds / width <= 72, "{range} in buckets of {interval}");
        }
    }

    #[test]
    fn a_read_takes_at_most_as_many_buckets_as_five_minutes_over_thirty_days() {
        assert_eq!(read_bucket("30d", Some("5m")), Ok(("5m", 300)));
        assert_eq!(read_bucket("6h", Some("15s")), Ok(("15s", 15)));

        let refused = read_bucket("30d", Some("15s")).expect_err("too many buckets");

        assert_eq!(
            refused,
            "interval \"15s\" over range \"30d\" gives 172800 buckets; at most 8640"
        );
        assert!(read_bucket("7d", Some("1m")).is_err());
    }

    #[test]
    fn the_ranges_come_shortest_first() {
        let lengths: Vec<i64> = RANGES.iter().map(|(_, seconds, _)| *seconds).collect();

        assert!(lengths.is_sorted(), "{lengths:?}");
        assert_eq!(range_tokens(), "15m|1h|6h|24h|7d|14d|30d");
    }

    #[test]
    fn the_window_before_a_range_is_as_long_as_the_range_and_ends_where_it_starts() {
        for (range, seconds, _) in RANGES {
            let ((from, to), (before_from, before_to)) = windows(range).expect("a range");

            assert_eq!(to - from, seconds * 1_000_000_000, "{range}");
            assert_eq!(before_to, from, "{range}");
            assert_eq!(before_to - before_from, seconds * 1_000_000_000, "{range}");
        }
    }
}
