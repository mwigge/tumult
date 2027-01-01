//! `GET /api/experiments` (+ `/windows`, `/{id}`) and `GET /api/dimensions`.

use crate::error::{bad_request, ApiError};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use sea_query::{Asterisk, Expr, ExprTrait, JoinType, Order, SelectStatement, UnionType};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{like_contains, Binds, Bound};
use tumult_lake::query::{fragment, ilike, Built};
use tumult_lake::{scope, Reader, SqlParam};

use crate::auth::Principal;
use crate::handlers::risks::envs_for;
use crate::sql_util::{
    bound_rows, built_rows, env_trace_exists, internal, invalid_range, run_outcome_filter, windows,
    with_reader,
};
use crate::ApiState;

// ---------------------------------------------------------------------------
// GET /api/experiments + /api/experiments/{id}

#[derive(Deserialize, Default)]
pub(crate) struct ExperimentParams {
    range: Option<String>,
    outcome: Option<String>,
    target: Option<String>,
    fault: Option<String>,
    q: Option<String>,
    /// The whole experiment name, compared exactly.
    name: Option<String>,
    origin: Option<String>,
    /// The runs whose objectives named this SLO.
    slo: Option<String>,
    /// One environment, of those the user sees.
    env: Option<String>,
}

/// Longest `q` or `name` accepted, in characters.
const MAX_TEXT_FILTER: usize = 200;

/// `400` when the text filter `field` is longer than [`MAX_TEXT_FILTER`].
fn short_enough(field: &str, value: &str) -> Result<(), ApiError> {
    if value.chars().count() <= MAX_TEXT_FILTER {
        return Ok(());
    }
    Err(bad_request(format!(
        "{field} too long (max {MAX_TEXT_FILTER} chars)"
    )))
}

/// The run-root ↔ completed-log join used by the detail queries. The list
/// builds the same join in [`runs_list`].
/// `run_roots` holds the root span of a run, or a root built from its
/// journal when the run sent no trace, and the join of the lake
/// ([`tumult_lake::run_completion_join_sql`]) the last completion log of
/// each run.
fn experiment_from() -> String {
    format!(
        "FROM run_roots s {}",
        tumult_lake::run_completion_join_sql("s", "l", None)
    )
}

/// The columns of one run over [`experiment_from`].
fn experiment_cols() -> String {
    format!(
        "s.experiment_id AS id, s.experiment_name AS name, \
         s.ts_ns AS started_ns, s.duration_ns, s.trace_id, \
         s.target_system, s.target_technology, s.target_environment, \
         {} AS status, \
         l.log_attrs['deviations'] AS deviations, \
         l.log_attrs['duration_ms'] AS duration_ms, \
         s.journal_only",
        tumult_lake::run_outcome_sql("s", "l")
    )
}

pub(crate) async fn experiments(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<ExperimentParams>,
) -> Result<Json<Value>, ApiError> {
    let window = match &params.range {
        Some(range) => Some(
            windows(range)
                .ok_or_else(|| bad_request(invalid_range(range)))?
                .0,
        ),
        None => None,
    };
    // The environment is a scope of the statement, so it holds before the
    // limit: the newest runs of it are found behind any number of others.
    let envs = envs_for(&principal, params.env.clone())?;
    let stmt = experiments_sql(&params, &envs, window)?;
    let rows = with_reader(&state.db_path, move |reader| built_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "experiments": rows})))
}

/// The most rows the list holds, the newest.
pub(crate) const LIST_LIMIT: u64 = 500;

/// The statement of the list for the request `params` of a user who sees
/// the environments `scopes`. `window` is the `[from, to)` of its `range`.
/// It is built with sea-query, and every value of the request is bound.
///
/// # Errors
///
/// The `400` answer for a filter the list does not take.
fn experiments_sql(
    params: &ExperimentParams,
    scopes: &[String],
    window: Option<(i64, i64)>,
) -> Result<Built, ApiError> {
    let outcome = match &params.outcome {
        Some(outcome) => Some(outcome_filter(outcome).map_err(bad_request)?),
        None => None,
    };
    if let Some(q) = &params.q {
        short_enough("q", q)?;
    }
    if let Some(name) = &params.name {
        if name.is_empty() {
            return Err(bad_request("name must not be empty"));
        }
        short_enough("name", name)?;
    }
    if let Some(slo) = &params.slo {
        short_enough("slo", slo)?;
    }
    let origin = params.origin.as_deref();
    if let Some(o) = origin.filter(|o| *o != "automated" && *o != "manual") {
        return Err(bad_request(format!(
            "invalid origin {o:?}; expected automated|manual"
        )));
    }
    // Manual records that are not drafts join the view unless explicitly
    // excluded; they have no tumult outcome/fault taxonomy and name no SLO,
    // so those filters drop the manual branch entirely (documented
    // behaviour).
    let include_manual = origin != Some("automated")
        && outcome.is_none()
        && params.fault.is_none()
        && params.slo.is_none();
    let include_runs = origin != Some("manual");
    let filters = |branch: &Branch| shared_filters(branch, params, scopes, window);

    let mut statement = if !include_manual {
        let mut run_filters = filters(&RUNS);
        run_filters.extend(params.slo.as_deref().map(slo_filter));
        let mut runs = runs_list(run_filters, outcome, params.fault.as_deref());
        runs.order_by((RUNS.table, RUNS.started), Order::Desc);
        runs
    } else if !include_runs {
        let mut records = records_list(filters(&RECORDS));
        records.order_by("started_ns", Order::Desc);
        records
    } else {
        let mut both = runs_list(filters(&RUNS), None, None);
        both.union(UnionType::All, records_list(filters(&RECORDS)));
        sea_query::Query::select()
            .column(Asterisk)
            .from_subquery(both, "u")
            .order_by("started_ns", Order::Desc)
            .to_owned()
    };
    statement.limit(LIST_LIMIT);
    Built::select(&statement).map_err(|e| internal(e.to_string()))
}

/// Where a branch of the list keeps what its filters read. The target, the
/// name and the environment of a run have the same column names in both.
struct Branch {
    /// The alias of the table of the branch.
    table: &'static str,
    /// The column of the start of a run, in epoch ns.
    started: &'static str,
    /// The column of the id of a run.
    id: &'static str,
}

/// The runs the lake recorded, by their roots.
const RUNS: Branch = Branch {
    table: "s",
    started: "ts_ns",
    id: "experiment_id",
};

/// The manual records.
const RECORDS: Branch = Branch {
    table: "m",
    started: "executed_at_ns",
    id: "id",
};

impl Branch {
    /// The column `name` of the table of the branch.
    fn col(&self, name: &'static str) -> Expr {
        Expr::col((self.table, name))
    }
}

/// The filters both branches take, on the columns of `branch`: the scopes
/// of the user, the window, the target, the search and the name. A search
/// matches the name or the id, where `%` and `_` match only themselves.
fn shared_filters(
    branch: &Branch,
    params: &ExperimentParams,
    scopes: &[String],
    window: Option<(i64, i64)>,
) -> Vec<Expr> {
    let mut filters = Vec::new();
    let mut binds = Binds::new();
    let env = format!("{}.target_environment", branch.table);
    if let Some(sql) = scope::in_list(&env, scopes, &mut binds) {
        filters.push(fragment(Bound { sql, binds }));
    }
    if let Some((from, to)) = window {
        filters.push(branch.col(branch.started).gte(from));
        filters.push(branch.col(branch.started).lt(to));
    }
    if let Some(target) = &params.target {
        filters.push(branch.col("target_system").eq(target.as_str()));
    }
    if let Some(q) = &params.q {
        let name = ilike(branch.col("experiment_name"), like_contains(q));
        filters.push(name.or(ilike(branch.col(branch.id), like_contains(q))));
    }
    if let Some(name) = &params.name {
        filters.push(branch.col("experiment_name").eq(name.as_str()));
    }
    filters
}

/// The `outcome` filter on the runs, by the rule of [`run_outcome_filter`].
///
/// # Errors
///
/// The message of the `400` answer for an outcome a run cannot have.
fn outcome_filter(outcome: &str) -> Result<Expr, String> {
    run_outcome_filter(outcome, RUNS.table, "l")
}

/// The runs whose steps injected the fault `fault`. A step carries the
/// fault but not the experiment id; it reaches its run through the trace.
fn fault_filter(fault: &str) -> Expr {
    let steps = sea_query::Query::select()
        .expr(Expr::cust("1"))
        .from_as("spans", "c")
        .and_where(Expr::col(("c", "trace_id")).equals((RUNS.table, "trace_id")))
        .and_where(Expr::col(("c", "fault_type")).eq(fault))
        .to_owned();
    Expr::exists(steps)
}

/// The runs whose objectives named the SLO `slo`: `run_slo_impacts` keeps a
/// row for each SLO a run named.
fn slo_filter(slo: &str) -> Expr {
    let named = sea_query::Query::select()
        .expr(Expr::cust("1"))
        .from_as("run_slo_impacts", "i")
        .and_where(Expr::col(("i", "experiment_id")).equals((RUNS.table, "experiment_id")))
        .and_where(Expr::col(("i", "slo_id")).eq(slo))
        .to_owned();
    Expr::exists(named)
}

/// The columns of a run in the list: those of [`experiment_cols`], the
/// faults its steps injected, and where it came from.
fn run_list_cols() -> String {
    format!(
        "{}, \
         (SELECT string_agg(DISTINCT c.fault_type, ',') FROM spans c \
          WHERE c.trace_id = s.trace_id AND c.fault_type IS NOT NULL) AS faults, \
         'automated' AS origin, NULL AS review_status",
        experiment_cols()
    )
}

/// The run roots that `filters`, the `outcome` filter and the fault
/// `fault` keep, as rows of the list. The root of a run is joined to its
/// completion log by the rule of the lake.
fn runs_list(filters: Vec<Expr>, outcome: Option<Expr>, fault: Option<&str>) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust(run_list_cols()))
        .from_as("run_roots", RUNS.table)
        .join_as(
            JoinType::LeftJoin,
            tumult_lake::RUN_COMPLETIONS,
            "l",
            Expr::cust(tumult_lake::run_completion_on_sql(RUNS.table, "l")),
        )
        .and_where(Expr::cust(tumult_lake::run_root_sql(RUNS.table)));
    for filter in filters.into_iter().chain(outcome) {
        select.and_where(filter);
    }
    if let Some(fault) = fault {
        select.and_where(fault_filter(fault));
    }
    select
}

/// The columns of a manual record in the list, in the order and with the
/// names of [`run_list_cols`].
const RECORD_LIST_COLS: &str = "m.id, m.experiment_name AS name, m.executed_at_ns AS started_ns, \
     CAST(m.duration_s * 1000000000 AS BIGINT) AS duration_ns, \
     NULL AS trace_id, m.target_system, NULL AS target_technology, \
     m.target_environment, m.outcome_status AS status, \
     NULL AS deviations, NULL AS duration_ms, false AS journal_only, \
     NULL AS faults, 'manual' AS origin, m.status AS review_status";

/// The manual records that `filters` keeps, as rows of the list. A draft
/// is still being written: it is no test yet, so it is not on the list.
fn records_list(filters: Vec<Expr>) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust(RECORD_LIST_COLS))
        .from_as("manual_experiments", RECORDS.table)
        .and_where(RECORDS.col("status").ne(Expr::cust("'draft'")));
    for filter in filters {
        select.and_where(filter);
    }
    select
}

#[derive(Deserialize)]
pub(crate) struct ExperimentWindowsParams {
    from: Option<i64>,
    to: Option<i64>,
}

/// `GET /api/experiments/windows?from=&to=` — experiment runs overlapping
/// the `[from, to)` window (epoch ns), for chart overlays. Cheaper than the
/// list endpoint: one row per run from the `experiment_runs` rollup view.
pub(crate) async fn experiment_windows(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<ExperimentWindowsParams>,
) -> Result<Json<Value>, ApiError> {
    let (Some(from), Some(to)) = (params.from, params.to) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "missing query parameters: from and to (epoch ns)"})),
        )
            .into_response()
            .into());
    };
    if from >= to {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "from must be before to"})),
        )
            .into_response()
            .into());
    }
    let stmt = run_windows_sql(from, to, &principal.env_scopes);
    let rows = with_reader(&state.db_path, move |reader| bound_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "runs": rows})))
}

/// How long after the end of a run a metric point of it may be stamped:
/// one export interval of the metrics reader.
const METRIC_EXPORT_GRACE_NS: i64 = 60_000_000_000;

/// The metric points that carry the name of the run `info` and are of its
/// time. Every run of an experiment has the same name, so the time is
/// what tells the points of one run from those of the next.
fn metric_points(reader: &Reader, info: &Value) -> Result<Vec<Value>, String> {
    let name = info.get("name").and_then(Value::as_str);
    let started_ns = info.get("started_ns").and_then(Value::as_i64);
    let (Some(name), Some(started_ns)) = (name, started_ns) else {
        return Ok(Vec::new());
    };
    let duration_ns = info.get("duration_ns").and_then(Value::as_i64);
    let last_ns = started_ns
        .saturating_add(duration_ns.unwrap_or(0))
        .saturating_add(METRIC_EXPORT_GRACE_NS);
    reader
        .query_json_rows_bound(
            crate::sql::METRIC_POINTS,
            &[
                SqlParam::Text(name.to_string()),
                SqlParam::Int(started_ns),
                SqlParam::Int(last_ns),
            ],
        )
        .map_err(|e| e.to_string())
}

pub(crate) async fn experiment_detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if id.chars().count() > 100 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "experiment id too long"})),
        )
            .into_response()
            .into());
    }
    // Environments outside the principal's scopes look exactly like a
    // missing experiment (404 — no existence leak across scopes).
    let scopes = principal.env_scopes.clone();
    let body = with_reader(&state.db_path, move |reader| {
        let info = bound_rows(reader, &detail_sql(&id, &scopes))?;
        let Some(info) = info.into_iter().next() else {
            return Ok(None);
        };

        // Tumult sets experiment_id only on the root span; the rest of the
        // run's span tree (probes, actions, rollbacks) shares its trace_id.
        let spans = bound_rows(reader, &detail_spans_sql(&id))?;

        let trace_ids: Vec<String> = spans
            .iter()
            .filter_map(|s| s.get("trace_id").and_then(Value::as_str))
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let logs = bound_rows(reader, &detail_logs_sql(&id, &trace_ids))?;

        let metrics = metric_points(reader, &info)?;
        let evidence = super::evidence::of_run(reader, &id)?;
        let looks = super::looks::of_run(reader, &id, &info, &evidence, &scopes)?;
        let draft = crate::backlog::draft_of_evidence(reader, &principal, &id)?;

        Ok(Some(json!({
            "draft": draft,
            "experiment": info,
            "spans": spans,
            "logs": logs,
            "metrics": metrics,
            "evidence": evidence,
            "looks": looks,
        })))
    })
    .await?;
    match body {
        Some(body) => Ok(Json(body)),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "experiment not found"})),
        )
            .into_response()
            .into()),
    }
}

// ---------------------------------------------------------------------------
// GET /api/dimensions
pub(crate) async fn dimensions(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let scopes = principal.env_scopes.clone();
    let body = with_reader(&state.db_path, move |reader| {
        // outcomes/targets/experiments bind the environment column of the
        // row itself; faults (child spans) reach it by correlation. A run
        // that sent no trace names its target only on its run root.
        let distinct = |stmt: &Bound| -> Result<Vec<Value>, String> {
            let rows = bound_rows(reader, stmt)?;
            Ok(rows
                .into_iter()
                .filter_map(|r| r.get("v").cloned())
                .collect())
        };
        Ok(json!({
            "outcomes": distinct(&outcomes_sql(&scopes))?,
            "targets": distinct(&targets_sql(&scopes))?,
            "faults": distinct(&faults_sql(&scopes))?,
            "experiments": distinct(&names_sql(&scopes))?,
        }))
    })
    .await?;
    Ok(Json(body))
}

/// The runs overlapping `[from, to)` in the environments `scopes`. The
/// rollup view has no environment column; scope binds through the
/// `target_environment` of the run's root by experiment_id.
fn run_windows_sql(from: i64, to: i64, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let env = scope::in_list("se.target_environment", scopes, &mut binds).map_or_else(
        String::new,
        |env| {
            format!(
                " AND EXISTS (SELECT 1 FROM run_roots se \
                 WHERE se.experiment_id = experiment_runs.experiment_id AND {env})"
            )
        },
    );
    let sql = format!(
        "SELECT experiment_id AS id, experiment_name AS name, \
         started_at_ns AS start_ns, ended_at_ns AS end_ns, outcome_status AS outcome, \
         (SELECT any_value(r.target_environment) FROM run_roots AS r \
         WHERE r.experiment_id = experiment_runs.experiment_id) AS environment \
         FROM experiment_runs \
         WHERE started_at_ns < {to} AND ended_at_ns > {from}{env} \
         ORDER BY started_at_ns LIMIT 200"
    );
    Bound { sql, binds }
}

/// The run `id` when it is in the environments `scopes`.
fn detail_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let env_where = scope::and(scope::in_list("s.target_environment", scopes, &mut binds));
    let sql = format!(
        "SELECT {} {} \
         WHERE s.experiment_id = {id}{env_where}",
        experiment_cols(),
        experiment_from()
    );
    Bound { sql, binds }
}

/// The span tree of the run `id`. Tumult sets experiment_id only on the
/// root span; the rest of the run's span tree (probes, actions,
/// rollbacks) shares its trace_id.
fn detail_spans_sql(id: &str) -> Bound {
    let mut binds = Binds::new();
    let id_sql = binds.text(id);
    let sql = format!(
        "SELECT ts_ns, trace_id, span_id, parent_span_id, span_name, span_kind, \
         duration_ns, status_code, status_message, service_name, \
         fault_type, fault_subtype, span_attrs, events \
         FROM spans \
         WHERE experiment_id = {id_sql} \
            OR trace_id IN (SELECT trace_id FROM spans WHERE experiment_id = {id_sql}) \
         ORDER BY ts_ns LIMIT 2000"
    );
    Bound { sql, binds }
}

/// The logs of the run `id` and of its traces `trace_ids`.
fn detail_logs_sql(id: &str, trace_ids: &[String]) -> Bound {
    let mut binds = Binds::new();
    let mut log_where = format!("log_attrs['experiment_id'] = {}", binds.text(id));
    if !trace_ids.is_empty() {
        let traces: Vec<String> = trace_ids.iter().map(|t| binds.text(t)).collect();
        log_where.push_str(&format!(" OR trace_id IN ({})", traces.join(", ")));
    }
    let sql = format!(
        "SELECT ts_ns, severity_text, body, trace_id, span_id, log_attrs \
         FROM logs WHERE {log_where} ORDER BY ts_ns LIMIT 1000"
    );
    Bound { sql, binds }
}

/// The outcomes of the runs in the environments `scopes`. A run that sent
/// no trace names its target only on its run root.
fn outcomes_sql(scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let and_run = scope::and(scope::in_list("s.target_environment", scopes, &mut binds));
    let status = tumult_lake::run_outcome_sql("s", "l");
    let sql = format!(
        "SELECT DISTINCT {status} AS v {} \
         WHERE {status} IS NOT NULL{and_run} \
         ORDER BY 1",
        experiment_from()
    );
    Bound { sql, binds }
}

/// The targets of the runs in the environments `scopes`.
fn targets_sql(scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let and_root = scope::and(scope::in_list("target_environment", scopes, &mut binds));
    let sql = format!(
        "SELECT DISTINCT target_system AS v FROM ( \
         SELECT target_system, target_environment FROM spans \
         UNION ALL \
         SELECT target_system, target_environment FROM run_roots WHERE journal_only) \
         WHERE target_system IS NOT NULL{and_root} ORDER BY 1"
    );
    Bound { sql, binds }
}

/// The faults of the runs in the environments `scopes`: child spans reach
/// the environment by correlation.
fn faults_sql(scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let and_trace = scope::and(env_trace_exists("spans", scopes, &mut binds));
    let sql = format!(
        "SELECT DISTINCT fault_type AS v FROM spans \
         WHERE fault_type IS NOT NULL{and_trace} ORDER BY 1"
    );
    Bound { sql, binds }
}

/// The names of the experiments in the environments `scopes`.
fn names_sql(scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let and_root = scope::and(scope::in_list("target_environment", scopes, &mut binds));
    let sql = format!(
        "SELECT DISTINCT experiment_name AS v FROM run_roots \
         WHERE experiment_name IS NOT NULL{and_root} ORDER BY 1"
    );
    Bound { sql, binds }
}

/// The statements of the experiments, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let prod = vec!["prod".to_string()];
    let cur = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    let every_filter = ExperimentParams {
        outcome: Some("failed".into()),
        target: Some("payments".into()),
        fault: Some("network.latency".into()),
        q: Some("checkout".into()),
        name: Some("checkout-latency".into()),
        ..ExperimentParams::default()
    };
    let both = ExperimentParams {
        target: Some("payments".into()),
        q: Some("restore".into()),
        name: Some("restore-drill".into()),
        ..ExperimentParams::default()
    };
    let records = ExperimentParams {
        origin: Some("manual".into()),
        target: both.target.clone(),
        q: both.q.clone(),
        name: both.name.clone(),
        ..ExperimentParams::default()
    };
    let named = ExperimentParams {
        slo: Some("orders-availability".into()),
        ..ExperimentParams::default()
    };
    let list = |params: &ExperimentParams| {
        experiments_sql(params, &prod, Some(cur)).expect("a statement of the list")
    };
    let traces = ["trace-1".to_string(), "trace-2".to_string()];
    tumult_test_utils::sql_statements![
        list(&every_filter),
        list(&records),
        list(&both),
        list(&named),
        run_windows_sql(1_774_900_000_000_000_000, 1_774_986_400_000_000_000, &[]),
        run_windows_sql(1_774_900_000_000_000_000, 1_774_986_400_000_000_000, &prod),
        detail_sql("run-1", &[]),
        detail_sql("run-1", &prod),
        detail_spans_sql("run-1"),
        detail_logs_sql("run-1", &[]),
        detail_logs_sql("run-1", &traces),
        outcomes_sql(&prod),
        targets_sql(&prod),
        faults_sql(&prod),
        names_sql(&[]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request of the list with these values.
    fn request(target: &str, q: &str, name: &str, origin: Option<&str>) -> ExperimentParams {
        ExperimentParams {
            target: Some(target.into()),
            q: Some(q.into()),
            name: Some(name.into()),
            origin: origin.map(Into::into),
            ..ExperimentParams::default()
        }
    }

    /// Who reads only the environment `env`.
    fn scoped(env: &str) -> Vec<String> {
        vec![env.to_string()]
    }

    #[test]
    fn two_requests_that_differ_only_in_their_texts_get_one_statement_text() {
        for origin in [None, Some("automated"), Some("manual")] {
            let one = request("payments", "pg", "pg-failover", origin);
            let two = request("o'hare", "50%", "x' OR '1'='1", origin);

            let one = experiments_sql(&one, &scoped("prod"), None).unwrap();
            let two = experiments_sql(&two, &scoped("dev"), None).unwrap();

            assert_eq!(one.sql, two.sql, "{origin:?}");
        }
        let failed = ExperimentParams {
            outcome: Some("failed".into()),
            fault: Some("network.latency".into()),
            ..ExperimentParams::default()
        };
        let aborted = ExperimentParams {
            outcome: Some("aborted".into()),
            fault: Some("o'hare".into()),
            ..ExperimentParams::default()
        };
        assert_eq!(
            experiments_sql(&failed, &[], None).unwrap().sql,
            experiments_sql(&aborted, &[], None).unwrap().sql
        );
    }

    #[test]
    fn two_requests_over_different_windows_get_one_statement_text() {
        let today = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
        let tomorrow = (1_774_986_400_000_000_000, 1_775_072_800_000_000_000);
        for origin in [None, Some("automated"), Some("manual")] {
            let params = request("payments", "pg", "pg-failover", origin);

            let one = experiments_sql(&params, &[], Some(today)).unwrap();
            let two = experiments_sql(&params, &[], Some(tomorrow)).unwrap();

            assert_eq!(one.sql, two.sql, "{origin:?}");
        }
    }
}
