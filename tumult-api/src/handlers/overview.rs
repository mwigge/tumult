//! `GET /api/overview` — KPI cards, experiments per day, target
//! leaderboard, fault injection steps.

use crate::error::{bad_request, ApiError};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use sea_query::{Expr, ExprTrait, IntoColumnRef, JoinType, Order, SelectStatement};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query::{self, fragment, Built};
use tumult_lake::scope;

use crate::auth::Principal;
use crate::sql_util::{
    bucket, built_rows, env_trace_exists, in_window, invalid_range, ratio_series, read_bucket,
    run_pass_rate_sql, scalar, series, windows, with_reader,
};
use crate::ApiState;

/// The span the runner opens over the rollback of a run; the steps of the
/// rollback are its children.
const ROLLBACK: &str = "resilience.rollback";

/// `select` rendered with its values bound.
///
/// # Errors
///
/// When a value cannot be bound.
fn built(select: &SelectStatement) -> Result<Built, String> {
    Built::select(select).map_err(|e| e.to_string())
}

/// Keep the rows of `select` whose time `column` falls in `[f, t)`.
fn in_range<C>(select: &mut SelectStatement, column: C, f: i64, t: i64)
where
    C: IntoColumnRef + Clone,
{
    for bound in in_window(column, (f, t)) {
        select.and_where(bound);
    }
}

/// Keep the rows of `select` whose environment `column` is in the scopes.
/// The names of `scopes` are bound, as in every predicate here.
fn in_scopes(select: &mut SelectStatement, column: &str, scopes: &[String]) {
    let mut binds = Binds::new();
    if let Some(sql) = scope::in_list(column, scopes, &mut binds) {
        select.and_where(fragment(Bound { sql, binds }));
    }
}

/// Keep the spans `alias` of `select` whose trace carries an environment
/// in the scopes.
fn traces_in_scopes(select: &mut SelectStatement, alias: &str, scopes: &[String]) {
    let mut binds = Binds::new();
    if let Some(sql) = env_trace_exists(alias, scopes, &mut binds) {
        select.and_where(fragment(Bound { sql, binds }));
    }
}

/// `select` per bucket of `b` seconds of the time `column`: the start of
/// the bucket is its first column, `ts`, and its rows come in its order.
fn per_bucket(mut select: SelectStatement, column: Expr, b: i64) -> SelectStatement {
    select
        .expr_as(bucket(column, b), "ts")
        .add_group_by([Expr::cust("1")])
        .order_by_expr(Expr::cust("1"), Order::Asc);
    select
}

/// The roots of the runs that started in `[f, t)` in the scopes. A root
/// names its own environment.
fn run_roots(f: i64, t: i64, scopes: &[String]) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select.from("run_roots");
    in_range(&mut select, "ts_ns", f, t);
    in_scopes(&mut select, "target_environment", scopes);
    select
}

/// The roots `s` of the runs that started in `[f, t)` in the scopes.
fn roots_in(f: i64, t: i64, scopes: &[String]) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select.from_as("run_roots", "s");
    in_range(&mut select, ("s", "ts_ns"), f, t);
    in_scopes(&mut select, "s.target_environment", scopes);
    select
}

/// The runs that started in `[f, t)` in the scopes: each root `s` with its
/// completion log `l`, for [`run_pass_rate_sql`]. A run completes after it
/// starts, so only the logs since `f` are read; `f` is bound.
fn runs_from(f: i64, t: i64, scopes: &[String]) -> SelectStatement {
    let completions = Expr::cust_with_values(tumult_lake::run_completions_since_sql("$1"), [f]);
    let mut select = roots_in(f, t, scopes);
    select.join(
        JoinType::LeftJoin,
        query::table(completions, "l"),
        Expr::cust(tumult_lake::run_completion_on_sql("s", "l")),
    );
    select
}

/// The traced runs that started in `[f, t)` in the scopes, as their root
/// spans. The deviation counter comes only with a trace, so a run stored
/// only as a journal is not one of them.
fn traced_runs(f: i64, t: i64, scopes: &[String]) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select
        .from("spans")
        .and_where(Expr::cust(tumult_lake::run_root_sql("spans")));
    in_range(&mut select, "ts_ns", f, t);
    traces_in_scopes(&mut select, "spans", scopes);
    select
}

/// The points of the deviation counter in `[f, t)` in the scopes.
fn deviations(f: i64, t: i64, scopes: &[String]) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select.from("metric_sums").and_where(Expr::cust(
        "metric_name = 'tumult.hypothesis.deviations.total'",
    ));
    in_range(&mut select, "ts_ns", f, t);
    let mut binds = Binds::new();
    if let Some(sql) = scope::table_predicate("metric_sums", scopes, &mut binds) {
        select.and_where(fragment(Bound { sql, binds }));
    }
    select
}

/// The spans that name a target, in `[f, t)` in the scopes.
fn targeted_spans(f: i64, t: i64, scopes: &[String]) -> SelectStatement {
    let mut select = sea_query::Query::select();
    select
        .from("spans")
        .and_where(Expr::col("target_system").is_not_null());
    in_range(&mut select, "ts_ns", f, t);
    traces_in_scopes(&mut select, "spans", scopes);
    select
}

/// The fault injection steps of the runs in `[f, t)` in the scopes, per
/// fault type and subtype, for the pie. The runner marks an action
/// "injection" and a probe sample "observation", and sets no subtype: the
/// plugin of the step takes its place. A step of the rollback undoes a
/// fault and is left out. A span of a manual import counts with the type
/// and subtype it was given.
fn sql_faults(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust(
            "s.fault_type, COALESCE(s.fault_subtype, s.plugin_name) AS fault_subtype, \
             COUNT(*) AS count",
        ))
        .from_as("spans", "s")
        .and_where(Expr::cust(
            "s.fault_type IS NOT NULL AND s.fault_type <> 'observation'",
        ))
        .and_where(Expr::cust(format!(
            "NOT EXISTS (SELECT 1 FROM spans AS r WHERE r.trace_id = s.trace_id \
             AND r.span_id = s.parent_span_id AND r.span_name = '{ROLLBACK}')"
        )));
    in_range(&mut select, ("s", "ts_ns"), f, t);
    traces_in_scopes(&mut select, "s", scopes);
    select
        .add_group_by([Expr::cust("1"), Expr::cust("2")])
        .order_by_expr(Expr::cust("3"), Order::Desc)
        .limit(10);
    built(&select)
}

// ---------------------------------------------------------------------------
// GET /api/overview

#[derive(Deserialize)]
pub(crate) struct OverviewParams {
    range: Option<String>,
}

/// KPI single-value query builder: (from_ns, to_ns, env scopes) → SQL.
type KpiValueSql = fn(i64, i64, &[String]) -> Result<Built, String>;

/// KPI sparkline query builder: (from_ns, to_ns, bucket_s, env scopes) → SQL.
type KpiSparkSql = fn(i64, i64, i64, &[String]) -> Result<Built, String>;

/// SQL building blocks for one KPI card: single-value query per window, and
/// a bucketed sparkline query (either one series or a num/den pair). Every
/// query takes the principal's environment scopes and filters its rows.
/// Every statement is built with sea-query, its window and the width of its
/// buckets bound.
struct Kpi {
    name: &'static str,
    label: &'static str,
    /// `"count"`, `"ratio"` or `"seconds"` — the UI formats accordingly.
    unit: &'static str,
    value: KpiValueSql,
    spark_num: KpiSparkSql,
    spark_den: Option<KpiSparkSql>,
}

fn sql_experiments_value(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    built(run_roots(f, t, scopes).expr(Expr::cust("COUNT(*) AS v")))
}

fn sql_experiments_spark(f: i64, t: i64, b: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = per_bucket(run_roots(f, t, scopes), Expr::col("ts_ns"), b);
    built(select.expr(Expr::cust("COUNT(*) AS v")))
}

fn sql_pass_rate_value(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    let rate = format!("{} AS v", run_pass_rate_sql("s", "l"));
    built(runs_from(f, t, scopes).expr(Expr::cust(rate)))
}

fn sql_pass_rate_spark(f: i64, t: i64, b: i64, scopes: &[String]) -> Result<Built, String> {
    let rate = format!("{} AS v", run_pass_rate_sql("s", "l"));
    let mut select = per_bucket(runs_from(f, t, scopes), Expr::col(("s", "ts_ns")), b);
    built(select.expr(Expr::cust(rate)))
}

fn sql_deviation_value(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    let mut num = deviations(f, t, scopes);
    num.expr(Expr::cust("COALESCE(SUM(CAST(value AS DOUBLE)), 0)"));
    let mut den = traced_runs(f, t, scopes);
    den.expr(Expr::cust("COUNT(*)"));
    let mut select = sea_query::Query::select();
    select.expr_as(
        Expr::cust_with_exprs("$1 / NULLIF($2, 0)", [Expr::from(num), Expr::from(den)]),
        "v",
    );
    built(&select)
}

fn sql_traced_runs_spark(f: i64, t: i64, b: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = per_bucket(traced_runs(f, t, scopes), Expr::col("ts_ns"), b);
    built(select.expr(Expr::cust("COUNT(*) AS v")))
}

fn sql_deviation_num(f: i64, t: i64, b: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = per_bucket(deviations(f, t, scopes), Expr::col("ts_ns"), b);
    built(select.expr(Expr::cust("COALESCE(SUM(CAST(value AS DOUBLE)), 0) AS v")))
}

fn sql_mttr_value(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    let mttr = format!("{} AS v", tumult_lake::mean_recovery_time_sql("s"));
    built(roots_in(f, t, scopes).expr(Expr::cust(mttr)))
}

fn sql_mttr_spark(f: i64, t: i64, b: i64, scopes: &[String]) -> Result<Built, String> {
    let mttr = format!("{} AS v", tumult_lake::mean_recovery_time_sql("s"));
    let mut select = per_bucket(roots_in(f, t, scopes), Expr::col(("s", "ts_ns")), b);
    built(select.expr(Expr::cust(mttr)))
}

fn sql_coverage_value(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    built(targeted_spans(f, t, scopes).expr(Expr::cust("COUNT(DISTINCT target_system) AS v")))
}

fn sql_coverage_spark(f: i64, t: i64, b: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = per_bucket(targeted_spans(f, t, scopes), Expr::col("ts_ns"), b);
    built(select.expr(Expr::cust("COUNT(DISTINCT target_system) AS v")))
}

const KPIS: &[Kpi] = &[
    Kpi {
        name: "experiments",
        label: "Experiments",
        unit: "count",
        value: sql_experiments_value,
        spark_num: sql_experiments_spark,
        spark_den: None,
    },
    Kpi {
        name: "pass_rate",
        label: "Run pass rate",
        unit: "ratio",
        value: sql_pass_rate_value,
        spark_num: sql_pass_rate_spark,
        spark_den: None,
    },
    Kpi {
        name: "deviation_rate",
        label: "Deviation rate",
        unit: "ratio",
        value: sql_deviation_value,
        spark_num: sql_deviation_num,
        spark_den: Some(sql_traced_runs_spark),
    },
    Kpi {
        name: "mttr_s",
        label: "Mean time to recover",
        unit: "seconds",
        value: sql_mttr_value,
        spark_num: sql_mttr_spark,
        spark_den: None,
    },
    Kpi {
        name: "coverage",
        label: "Target coverage",
        unit: "count",
        value: sql_coverage_value,
        spark_num: sql_coverage_spark,
        spark_den: None,
    },
];

pub(crate) async fn overview(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<OverviewParams>,
) -> Result<Json<Value>, ApiError> {
    let range = params.range.unwrap_or_else(|| "24h".into());
    let Some((cur, prev)) = windows(&range) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": invalid_range(&range)})),
        )
            .into_response()
            .into());
    };
    // The sparklines have the buckets of the range.
    let (_, bucket_s) = read_bucket(&range, None).map_err(bad_request)?;
    let scopes = principal.env_scopes.clone();

    let body = with_reader(&state.db_path, move |reader| {
        let mut kpis = Vec::new();
        for kpi in KPIS {
            let value = scalar(reader, &(kpi.value)(cur.0, cur.1, &scopes)?)?;
            let prev_value = scalar(reader, &(kpi.value)(prev.0, prev.1, &scopes)?)?;
            let delta = value.zip(prev_value).map(|(v, p)| v - p);
            let num = series(reader, &(kpi.spark_num)(cur.0, cur.1, bucket_s, &scopes)?)?;
            let spark = match kpi.spark_den {
                Some(den_fn) => {
                    let den = series(reader, &den_fn(cur.0, cur.1, bucket_s, &scopes)?)?;
                    ratio_series(&num, &den)
                }
                None => num,
            };
            kpis.push(json!({
                "name": kpi.name,
                "label": kpi.label,
                "unit": kpi.unit,
                "value": value,
                "delta": delta,
                "spark": spark,
            }));
        }

        let per_day = series(reader, &sql_per_day(cur.0, cur.1, &scopes)?)?;

        // Every run of a target, and its run pass rate as the card counts it.
        let targets = built_rows(reader, &sql_targets(cur.0, cur.1, &scopes)?)?;

        let faults = built_rows(reader, &sql_faults(cur.0, cur.1, &scopes)?)?;

        Ok(json!({
            "range": range,
            "from_ns": cur.0,
            "to_ns": cur.1,
            "kpis": kpis,
            "experiments_per_day": per_day,
            "targets": targets,
            "faults": faults,
        }))
    })
    .await?;
    Ok(Json(body))
}

/// The runs per day in `[f, t)` in the scopes.
fn sql_per_day(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = per_bucket(run_roots(f, t, scopes), Expr::col("ts_ns"), 86_400);
    built(select.expr(Expr::cust("COUNT(*) AS v")))
}

/// The ten targets with the most runs in `[f, t)` in the scopes, with the
/// run pass rate of each.
fn sql_targets(f: i64, t: i64, scopes: &[String]) -> Result<Built, String> {
    let mut select = runs_from(f, t, scopes);
    select
        .expr(Expr::cust(format!(
            "s.target_system AS target, count(*) AS experiments, {} AS pass_rate",
            run_pass_rate_sql("s", "l")
        )))
        .and_where(Expr::col(("s", "target_system")).is_not_null())
        .add_group_by([Expr::cust("1")])
        .order_by("experiments", Order::Desc)
        .limit(10);
    built(&select)
}

/// The statements of the overview, for the SQL corpus: the value and the
/// sparkline of each card, in every scope, then the lists of the page.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use tumult_test_utils::sql_corpus::Statement;
    let (f, t) = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    let mut out = Vec::new();
    for (label, scopes) in [("all", Vec::new()), ("prod", vec!["prod".to_string()])] {
        for kpi in KPIS {
            let name = |part: &str| format!("{}:KPIS[{}].{part} in {label}", file!(), kpi.name);
            let value = (kpi.value)(f, t, &scopes).expect("the value of a card");
            out.push(Statement::new(name("value"), value));
            let num = (kpi.spark_num)(f, t, 3_600, &scopes).expect("a sparkline");
            out.push(Statement::new(name("spark_num"), num));
            if let Some(den) = kpi.spark_den {
                let den = den(f, t, 3_600, &scopes).expect("a sparkline");
                out.push(Statement::new(name("spark_den"), den));
            }
        }
    }
    let prod = vec!["prod".to_string()];
    let list = |statement: KpiValueSql, scopes: &[String]| {
        statement(f, t, scopes).expect("a list of the page")
    };
    out.extend(tumult_test_utils::sql_statements![
        list(sql_per_day, &prod),
        list(sql_targets, &prod),
        list(sql_faults, &[]),
        list(sql_faults, &prod),
    ]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_lake::Store;
    use tumult_test_utils::recorded;

    #[test]
    fn the_runs_of_a_window_read_the_completion_logs_since_its_start() {
        let hour = 3_600 * 1_000_000_000_i64;
        let q = built(&runs_from(2 * hour, 3 * hour, &[])).unwrap();
        assert!(
            q.sql
                .contains(&tumult_lake::run_completions_since_sql("$1")),
            "the completion log join is bounded: {}",
            q.sql
        );
        let since = tumult_lake::query::bind(sea_query::Values(vec![(2 * hour).into()])).unwrap();
        assert_eq!(q.params[..1], since[..]);
    }

    /// The recording is what the runner sent for real runs: 78 probe
    /// samples, 4 actions of the methods (2 in prod, 2 in staging) and 2
    /// steps of rollbacks, every step served by the process plugin.
    #[test]
    fn the_fault_pie_of_the_recorded_runs_counts_the_actions_of_their_methods() {
        let dir = tempfile::tempdir().expect("a directory");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        let journals = recorded::load(&store.writer().expect("a writer"));
        let reader = store.read_only().expect("a reader");
        let end = recorded::day_after(&journals);
        let pie = |scopes: &[&str]| {
            let scopes: Vec<String> = scopes.iter().map(ToString::to_string).collect();
            built_rows(&reader, &sql_faults(0, end, &scopes).unwrap()).expect("the query")
        };
        let injections = |count: u64| {
            vec![json!({"fault_type": "injection", "fault_subtype": "process", "count": count})]
        };

        assert_eq!(pie(&[]), injections(4));
        assert_eq!(pie(&["prod"]), injections(2));
        assert_eq!(pie(&["staging"]), injections(2));
        assert_eq!(pie(&["lab"]), Vec::<Value>::new());
    }

    const TODAY: (i64, i64) = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    const WEEK: (i64, i64) = (1_774_381_600_000_000_000, 1_774_986_400_000_000_000);

    /// Who reads only the environment `env`.
    fn scoped(env: &str) -> Vec<String> {
        vec![env.to_string()]
    }

    #[test]
    fn each_statement_over_two_windows_and_two_scopes_gets_one_statement_text() {
        let (prod, dev) = (scoped("prod"), scoped("dev"));
        for kpi in KPIS {
            let one = (kpi.value)(TODAY.0, TODAY.1, &prod).unwrap();
            let two = (kpi.value)(WEEK.0, WEEK.1, &dev).unwrap();
            assert_eq!(one.sql, two.sql, "{}", kpi.name);
            for spark in std::iter::once(kpi.spark_num).chain(kpi.spark_den) {
                let one = spark(TODAY.0, TODAY.1, 3_600, &prod).unwrap();
                let two = spark(WEEK.0, WEEK.1, 86_400, &dev).unwrap();
                assert_eq!(one.sql, two.sql, "{}", kpi.name);
            }
        }
        let lists: [KpiValueSql; 3] = [sql_per_day, sql_targets, sql_faults];
        for list in lists {
            let one = list(TODAY.0, TODAY.1, &prod).unwrap();
            let two = list(WEEK.0, WEEK.1, &dev).unwrap();
            assert_eq!(one.sql, two.sql);
        }
    }
}
