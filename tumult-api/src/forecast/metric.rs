//! `GET /api/forecast?metric=&target=&env=&range=&horizon=` — a semantic
//! metric's series and its forecast.
//!
//! With `service=` and `route=` it is the series of one service under test:
//! see [`super::service`] for its steps, and for why the time of a run is not
//! in what its forecast learns from.
//!
//! Forecasts are cached in the lake's `forecasts` table with their
//! provenance. A row is reused only for the same series (metric, target,
//! environments), the same provider kind, step and horizon bucket, and
//! exactly the same context window: a day and a fortnight share a step
//! but not a forecast.
//!
//! The table is kept small three ways. A forecast is fitted at the
//! smallest of [`HORIZON_BUCKETS`] that holds the asked horizon and served
//! cut to the asked length, so the horizons a client can invent share a
//! handful of rows. The window end is aligned to the step, and to a
//! minute in the one-second tier, so a chart that polls adds at most one
//! row a minute. And each write keeps only the newest
//! [`FORECAST_ROWS_PER_SERIES`] rows of its series and deletes up to
//! [`FORECAST_PRUNE_BATCH`] rows older than [`FORECAST_RETENTION_NS`].
//!
//! The cache is an optimisation: a failed lookup is a miss and a failed
//! write is logged, and the forecast is served either way.

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_forecast::resample::{resample, step_for_window, RegularSeries};
use tumult_forecast::{Forecast, MIN_HISTORY};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{
    scope, ForecastLookup, ForecastRow, ModelFilter, RunTime, FORECAST_PRUNE_BATCH,
    FORECAST_RETENTION_NS, FORECAST_ROWS_PER_SERIES,
};
use tumult_metrics::{Measure, MetricDef};

use super::service::{self, Served};
use super::{
    chart_series, nullable, produce, provenance_json, sidecar_skip_reason, telemetry,
    BUILT_IN_MODEL, MS_NS, SECOND_NS,
};
use crate::auth::Principal;
use crate::error::{bad_request, forbidden, not_found, ApiError};
use crate::sql_util::{bound_rows, internal, now_ns, with_reader};
use crate::ApiState;

const DEFAULT_HORIZON: usize = 24;
const MAX_HORIZON: usize = 1_024;
/// The horizons a forecast is fitted and cached at. Any asked horizon is
/// served from the smallest bucket that holds it.
const HORIZON_BUCKETS: [usize; 4] = [DEFAULT_HORIZON, 96, 384, MAX_HORIZON];
/// The coarsest the window end moves in the one-second tier.
const CACHE_ALIGN_NS: i64 = 60 * SECOND_NS;

#[derive(Deserialize)]
pub(crate) struct ForecastQuery {
    metric: Option<String>,
    service: Option<String>,
    route: Option<String>,
    target: Option<String>,
    env: Option<String>,
    range: Option<String>,
    horizon: Option<usize>,
}

/// A validated request.
pub(super) struct Asked {
    pub(super) metric: String,
    pub(super) service: Option<Served>,
    target: Option<String>,
    pub(super) envs: Vec<String>,
    pub(super) range: String,
    secs: i64,
    /// Zero, which only the numbers of a service take, asks no model.
    horizon: usize,
}

impl Asked {
    pub(super) fn window(&self, now_ns: i64) -> Window {
        if self.service.is_some() {
            return window_in_steps(service::step_ns(self.secs), self.secs, now_ns);
        }
        window(self.secs, now_ns)
    }

    /// The definition of the metric, which must be of a service when the
    /// request names one.
    pub(super) fn definition(&self, state: &ApiState) -> Result<MetricDef, ApiError> {
        let defs = tumult_metrics::load_dir(&state.metrics_dir)
            .map_err(|e| internal(format!("load metrics: {e}")))?;
        let Some(def) = defs.into_iter().find(|d| d.name == self.metric) else {
            return Err(not_found(format!("metric {:?} not found", self.metric)));
        };
        if self.service.is_some() && !service::is_of_a_service(&def) {
            return Err(bad_request(format!(
                "metric {:?} is not a number of a service; ask for it without service",
                self.metric
            )));
        }
        Ok(def)
    }
}

/// `1h` / `6h` / `24h` / `7d` / `14d` / `30d` / `90d` → seconds.
pub(super) fn parse_forecast_range(range: &str) -> Option<i64> {
    match range {
        "1h" => Some(3_600),
        "6h" => Some(6 * 3_600),
        "24h" => Some(86_400),
        "7d" => Some(7 * 86_400),
        "14d" => Some(14 * 86_400),
        "30d" => Some(30 * 86_400),
        "90d" => Some(90 * 86_400),
        _ => None,
    }
}

pub(super) fn invalid_range(range: &str) -> ApiError {
    bad_request(format!(
        "invalid range {range:?}; expected 1h|6h|24h|7d|14d|30d|90d"
    ))
}

/// The environments the request covers: the one asked for when the
/// principal may see it, the principal's scopes otherwise.
fn asked_envs(env: Option<String>, principal: &Principal) -> Result<Vec<String>, ApiError> {
    let Some(env) = env.filter(|e| !e.is_empty()) else {
        return Ok(principal.env_scopes.clone());
    };
    if !principal.env_allowed(&env) {
        return Err(forbidden(format!(
            "environment {env} is outside the principal's scopes"
        )));
    }
    Ok(vec![env])
}

pub(super) fn asked(q: ForecastQuery, principal: &Principal) -> Result<Asked, ApiError> {
    let Some(metric) = q.metric.filter(|m| !m.is_empty()) else {
        return Err(bad_request("missing query parameter: metric"));
    };
    let range = q.range.unwrap_or_else(|| "24h".into());
    let secs = parse_forecast_range(&range).ok_or_else(|| invalid_range(&range))?;
    let service = Served::named(q.service, q.route)?;
    let (least, usual) = match service {
        Some(_) => (0, service::horizon(secs)),
        None => (1, DEFAULT_HORIZON),
    };
    let horizon = q.horizon.unwrap_or(usual);
    if !(least..=MAX_HORIZON).contains(&horizon) {
        return Err(bad_request(format!(
            "horizon must be between {least} and {MAX_HORIZON} steps"
        )));
    }
    Ok(Asked {
        metric,
        service,
        target: q.target.filter(|t| !t.is_empty()),
        envs: asked_envs(q.env, principal)?,
        range,
        secs,
        horizon,
    })
}

/// The horizon a forecast asked for at `asked` steps is fitted at.
fn fitted_horizon(asked: usize) -> usize {
    HORIZON_BUCKETS
        .into_iter()
        .find(|bucket| *bucket >= asked)
        .unwrap_or(MAX_HORIZON)
}

/// The first `horizon` steps of a forecast fitted at its bucket.
fn first_steps(mut forecast: Forecast, horizon: usize) -> Forecast {
    forecast.quantiles.truncate(horizon);
    forecast
}

/// The context window on its step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) step_ns: i64,
    pub(super) from_ns: i64,
    pub(super) to_ns: i64,
}

/// The `secs` up to `now_ns` in the steps of the series contract.
fn window(secs: i64, now_ns: i64) -> Window {
    window_in_steps(step_for_window(secs * SECOND_NS), secs, now_ns)
}

/// The `secs` up to `now_ns`, with the end aligned to the step — and to
/// [`CACHE_ALIGN_NS`] when the step is finer — so the window, and with it
/// the cache entry, holds still between alignments.
pub(super) fn window_in_steps(step_ns: i64, secs: i64, now_ns: i64) -> Window {
    let align = step_ns.max(CACHE_ALIGN_NS);
    let to_ns = (now_ns / align) * align;
    Window {
        step_ns,
        from_ns: to_ns - secs * SECOND_NS,
        to_ns,
    }
}

/// Why a window of the series at `step_ns` has no point: it ends at the
/// last whole minute, or hour for the long ranges, so a point newer than
/// that is not in it yet. The window stays put this way, so a chart that
/// polls reuses the cached forecast and never fits a part of a step.
fn no_points(asked: &Asked, step_ns: i64) -> String {
    if let Some(service) = &asked.service {
        return format!(
            "no requests to {:?} in the last {}",
            service.name, asked.range
        );
    }
    let step = if step_ns > CACHE_ALIGN_NS {
        "hour"
    } else {
        "minute"
    };
    format!(
        "no points for metric {:?} in the last {} up to the last whole {step}; a newer point \
         counts once its {step} is over",
        asked.metric, asked.range
    )
}

/// Predicate confining a metric definition's source rows to one target:
/// `spans` and `run_roots` carry `target_system`; the metric tables reach
/// it through the root span's `experiment_name`. The target is bound in
/// `binds`.
fn target_table_predicate(table: &str, target: &str, binds: &mut Binds) -> String {
    let t = binds.text(target);
    if table == "spans" || table == "run_roots" {
        return format!("target_system = {t}");
    }
    format!(
        "EXISTS (SELECT 1 FROM spans se WHERE se.experiment_name = {table}.experiment_name \
         AND se.target_system = {t})"
    )
}

/// The metric's bucketed series over the window, confined to the asked
/// environments, target and service.
fn series_sql(def: &MetricDef, asked: &Asked, window: Window) -> Result<Bound, ApiError> {
    let range = Some((window.from_ns, window.to_ns));
    let mut binds = Binds::new();
    let sql = tumult_metrics::to_sql_bucketed(def, window.step_ns, &[], range, &mut binds)
        .map_err(|e| internal(e.to_string()))?;
    let mut preds: Vec<String> = Vec::new();
    if let Some(env) = scope::table_predicate(&def.source_table, &asked.envs, &mut binds) {
        preds.push(env);
    }
    if let Some(t) = &asked.target {
        preds.push(target_table_predicate(&def.source_table, t, &mut binds));
    }
    if let Some(service) = &asked.service {
        preds.extend(service.predicates(&mut binds));
    }
    let sql = confined(&sql, &def.source_table, &preds);
    Ok(Bound { sql, binds })
}

/// `sql` over the rows of `table` for which all of `preds` hold.
pub(super) fn confined(sql: &str, table: &str, preds: &[String]) -> String {
    if preds.is_empty() {
        return sql.to_string();
    }
    let rows = format!("FROM (SELECT * FROM {table} WHERE {})", preds.join(" AND "));
    sql.replacen(&format!("FROM {table}"), &rows, 1)
}

/// The cache key of a series. A JSON array, so a metric, target or
/// environment holding any separator cannot be read as another series.
pub(super) fn series_key(asked: &Asked) -> String {
    let Some(service) = &asked.service else {
        return json!([asked.metric, asked.target, asked.envs]).to_string();
    };
    let of = [Some(&service.name), service.route.as_ref()];
    json!([asked.metric, asked.target, asked.envs, of]).to_string()
}

/// The rows a cache lookup accepts: the sidecar's (it names its own
/// model) while it is in use, the built-in provider's otherwise.
fn cache_filter(sidecar_in_use: bool) -> ModelFilter<'static> {
    if sidecar_in_use {
        ModelFilter::IsNot(BUILT_IN_MODEL)
    } else {
        ModelFilter::Is(BUILT_IN_MODEL)
    }
}

fn forecast_from_row(row: &ForecastRow) -> Forecast {
    Forecast {
        levels: row.quantile_levels.clone(),
        quantiles: row.quantiles.clone(),
        context_points: usize::try_from(row.context_points).unwrap_or_default(),
        insufficient_history: row.insufficient_history,
        degenerate_band: row.degenerate_band,
        provenance: tumult_forecast::Provenance {
            model: row.model.clone(),
            version: row.model_version.clone(),
            weights_hash: row.weights_hash.clone(),
        },
    }
}

fn row_from_forecast(
    key: &str,
    series: &RegularSeries,
    forecast: &Forecast,
    created_at_ns: i64,
) -> ForecastRow {
    ForecastRow {
        series_key: key.to_string(),
        model: forecast.provenance.model.clone(),
        model_version: forecast.provenance.version.clone(),
        weights_hash: forecast.provenance.weights_hash.clone(),
        context_start_ns: series.start_ns,
        context_end_ns: series.end_ns(),
        context_points: i64::try_from(forecast.context_points).unwrap_or_default(),
        insufficient_history: forecast.insufficient_history,
        degenerate_band: forecast.degenerate_band,
        horizon: i64::try_from(forecast.horizon()).unwrap_or_default(),
        step_ns: series.step_ns,
        quantile_levels: forecast.levels.clone(),
        quantiles: forecast.quantiles.clone(),
        created_at_ns,
    }
}

/// `bucket_s`/`value` rows → `(ts_ns, value)` points.
fn points(rows: &[Value]) -> Vec<(i64, f64)> {
    rows.iter()
        .filter_map(|r| {
            let bucket_s = r.get("bucket_s")?.as_i64()?;
            let v = r.get("value")?.as_f64()?;
            Some((bucket_s * SECOND_NS, v))
        })
        .collect()
}

/// What a cache lookup needs besides the series itself.
struct CacheQuery {
    key: String,
    model: ModelFilter<'static>,
    horizon: usize,
}

/// What the lake holds for a request.
pub(super) struct Loaded {
    pub(super) series: RegularSeries,
    cached: Option<ForecastRow>,
    /// The runs in the time and the environments of a service, oldest first.
    /// None for a metric that is not of a service.
    pub(super) runs: Vec<RunTime>,
}

/// The series of `def` over the window, and the runs of that time when it is
/// of a service.
pub(super) async fn load(
    state: &ApiState,
    def: &MetricDef,
    asked: &Asked,
    window: Window,
) -> Result<Loaded, ApiError> {
    load_with(state, def, asked, window, None).await
}

/// [`load`], and the cached forecast fitted on exactly that window when
/// `cache` asks for one and there is one. A lookup that fails is a miss.
async fn load_with(
    state: &ApiState,
    def: &MetricDef,
    asked: &Asked,
    window: Window,
    cache: Option<CacheQuery>,
) -> Result<Loaded, ApiError> {
    let sql = series_sql(def, asked, window)?;
    let runs_of = asked.service.is_some().then(|| asked.envs.clone());
    let is_rate = asked.service.is_some() && matches!(def.measure, Measure::PerSecond);
    with_reader(&state.db_path, move |reader| {
        let rows = bound_rows(reader, &sql)?;
        let mut series = resample(&points(&rows), window.from_ns, window.to_ns, window.step_ns);
        if is_rate {
            service::fill_quiet_steps(&mut series.values);
        }
        let runs = match runs_of {
            Some(envs) => reader
                .run_times(&envs, window.from_ns, window.to_ns)
                .map_err(|e| e.to_string())?,
            None => Vec::new(),
        };
        let cached = cache.and_then(|cache| lookup(reader, &series, &cache));
        Ok(Loaded {
            series,
            cached,
            runs,
        })
    })
    .await
}

fn lookup(
    reader: &tumult_lake::Reader,
    series: &RegularSeries,
    cache: &CacheQuery,
) -> Option<ForecastRow> {
    let lookup = ForecastLookup {
        series_key: &cache.key,
        model: cache.model,
        step_ns: series.step_ns,
        horizon: i64::try_from(fitted_horizon(cache.horizon)).unwrap_or_default(),
        context_start_ns: series.start_ns,
        context_end_ns: series.end_ns(),
    };
    reader.latest_forecast(&lookup).unwrap_or_else(|e| {
        tracing::warn!(
            error.type = "cache_lookup",
            error.message = %e,
            "forecast cache lookup failed; fitting afresh"
        );
        None
    })
}

/// Insert `row`, then keep its series at the row cap and delete a batch
/// of the rows past their retention.
fn insert_and_trim(writer: &tumult_lake::Writer, row: &ForecastRow) -> Result<(), String> {
    let cutoff_ns = row.created_at_ns - FORECAST_RETENTION_NS;
    writer.insert_forecast(row).map_err(|e| e.to_string())?;
    writer
        .cap_forecasts(&row.series_key, FORECAST_ROWS_PER_SERIES)
        .map_err(|e| e.to_string())?;
    writer
        .prune_forecasts(cutoff_ns, FORECAST_PRUNE_BATCH)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Cache `row` and trim the table. Failing to is logged, never the
/// request's problem.
async fn store(state: &ApiState, row: ForecastRow) {
    let Some(ingest) = state.ingest_handle() else {
        return;
    };
    let written = ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            insert_and_trim(writer, &row)
        })))
        .await;
    if let Err(e) = written {
        tracing::warn!(
            error.type = "cache_write",
            error.message = %e,
            "forecast cache write failed; serving the forecast uncached"
        );
    }
}

/// A forecast ready to serve.
struct Answer {
    forecast: Forecast,
    fallback_reason: Option<&'static str>,
    cached: bool,
}

/// Fit a forecast for `series` at the asked horizon's bucket, cache it
/// whole and answer with the asked number of steps.
async fn fresh(
    state: &ApiState,
    asked: &Asked,
    key: &str,
    loaded: &Loaded,
) -> Result<Answer, ApiError> {
    let series = &loaded.series;
    let context = service::usual(
        &series.values,
        &service::steps_of(&loaded.runs, series),
        MIN_HISTORY,
    );
    let fitted = fitted_horizon(asked.horizon);
    let produced = produce(state, key, &context, fitted, None)
        .await
        .map_err(|e| internal(e.to_string()))?;
    let row = row_from_forecast(key, series, &produced.forecast, now_ns());
    store(state, row).await;
    Ok(Answer {
        forecast: first_steps(produced.forecast, asked.horizon),
        fallback_reason: produced.fallback_reason,
        cached: false,
    })
}

fn body(
    asked: &Asked,
    def: &MetricDef,
    window: Window,
    series: &RegularSeries,
    answer: Option<&Answer>,
) -> Value {
    let chart = match answer {
        Some(answer) => chart_series(series, &answer.forecast, series.len()),
        None => json!({ "ts": series.ts_ms(), "observed": nullable(&series.values) }),
    };
    json!({
        "metric": asked.metric,
        "description": def.description,
        "unit": def.unit,
        "service": asked.service.as_ref().map(|service| &service.name),
        "route": asked.service.as_ref().and_then(|service| service.route.as_ref()),
        "target": asked.target,
        "env": asked.envs,
        "range": asked.range,
        "horizon": asked.horizon,
        "step_ns": window.step_ns,
        "from_ns": window.from_ns,
        "to_ns": window.to_ns,
        "from_ms": window.from_ns / MS_NS,
        "to_ms": window.to_ns / MS_NS,
        "series": chart,
        "forecast": answer.map(|Answer { forecast, .. }| json!({
            "levels": forecast.levels,
            "quantiles": forecast.quantiles.iter().map(|row| nullable(row)).collect::<Vec<_>>(),
            "context_points": forecast.context_points,
            "insufficient_history": forecast.insufficient_history,
            "degenerate_band": forecast.degenerate_band,
        })),
        "provenance": answer.map(|a| provenance_json(&a.forecast, a.fallback_reason)),
        "cached": answer.is_some_and(|answer| answer.cached),
    })
}

/// `GET /api/forecast?metric=&service=&route=&target=&env=&range=&horizon=`.
pub(crate) async fn forecast(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(q): Query<ForecastQuery>,
) -> Result<Json<Value>, ApiError> {
    let asked = asked(q, &principal)?;
    let def = asked.definition(&state)?;
    let window = asked.window(now_ns());
    let skip_reason = sidecar_skip_reason(&state);
    let key = series_key(&asked);
    let cache = (asked.horizon != 0).then(|| CacheQuery {
        key: key.clone(),
        model: cache_filter(state.forecast_client().is_some() && skip_reason.is_none()),
        horizon: asked.horizon,
    });
    let mut loaded = load_with(&state, &def, &asked, window, cache).await?;
    let cached = loaded.cached.take();
    if cached.is_none() && !loaded.series.values.iter().any(|v| v.is_finite()) {
        return Err(not_found(no_points(&asked, window.step_ns)));
    }
    if asked.horizon == 0 {
        return Ok(Json(body(&asked, &def, window, &loaded.series, None)));
    }
    telemetry::cache_lookup(cached.is_some());
    let mut answer = match cached {
        Some(row) => Answer {
            forecast: first_steps(forecast_from_row(&row), asked.horizon),
            fallback_reason: skip_reason,
            cached: true,
        },
        None => fresh(&state, &asked, &key, &loaded).await?,
    };
    if asked.service.is_some() {
        service::keep_possible(&mut answer.forecast, def.unit);
    }
    Ok(Json(body(
        &asked,
        &def,
        window,
        &loaded.series,
        Some(&answer),
    )))
}

/// The statements of the metric forecasts, for the SQL corpus: the series
/// of each shipped metric definition, of one target in one environment.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    let defs = tumult_metrics::load_dir(&shipped).expect("the shipped metrics");
    let asked = |service| Asked {
        metric: String::new(),
        service,
        target: Some("checkout".to_string()),
        envs: vec!["prod".to_string()],
        range: "24h".to_string(),
        secs: 86_400,
        horizon: 24,
    };
    let window = || Window {
        step_ns: 3_600 * 1_000_000_000,
        from_ns: 1_774_900_000_000_000_000,
        to_ns: 1_774_986_400_000_000_000,
    };
    defs.iter()
        .map(|def| {
            let service = service::is_of_a_service(def).then(|| Served {
                name: "demo-app".to_string(),
                route: Some("GET /orders".to_string()),
            });
            tumult_test_utils::sql_corpus::Statement::new(
                format!("{}:series_sql({})", file!(), def.name),
                series_sql(def, &asked(service), window()).expect("the SQL of a shipped metric"),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE_NS: i64 = 60 * SECOND_NS;

    fn asked_for(metric: &str, target: Option<&str>, envs: &[&str]) -> Asked {
        Asked {
            metric: metric.into(),
            service: None,
            target: target.map(str::to_owned),
            envs: envs.iter().map(|e| (*e).to_string()).collect(),
            range: "24h".into(),
            secs: 86_400,
            horizon: 1,
        }
    }

    fn of_service(metric: &str, name: &str, route: Option<&str>, envs: &[&str]) -> Asked {
        Asked {
            service: Some(Served {
                name: name.into(),
                route: route.map(str::to_owned),
            }),
            ..asked_for(metric, None, envs)
        }
    }

    #[test]
    fn ranges_and_target_predicates() {
        assert_eq!(parse_forecast_range("1h"), Some(3_600));
        assert_eq!(parse_forecast_range("90d"), Some(90 * 86_400));
        assert_eq!(parse_forecast_range("2w"), None);
        let mut binds = Binds::new();
        assert_eq!(
            target_table_predicate("spans", "o'db", &mut binds),
            "target_system = $1"
        );
        assert_eq!(binds.params(), ["o'db"]);
        assert!(target_table_predicate("metric_sums", "db", &mut binds)
            .contains("metric_sums.experiment_name"));
    }

    /// A poll every second in the one-second tier would otherwise fit and
    /// store a forecast per second.
    #[test]
    fn the_one_second_tier_moves_its_window_once_a_minute() {
        let now = 1_700_000_000 * SECOND_NS + 17 * SECOND_NS + 5;
        let hour = window(3_600, now);
        assert_eq!(hour.step_ns, SECOND_NS);
        assert_eq!(hour.to_ns % MINUTE_NS, 0);
        assert!(now - hour.to_ns < MINUTE_NS);
        assert_eq!(hour.to_ns - hour.from_ns, 3_600 * SECOND_NS);
        assert_eq!(window(3_600, now + 20 * SECOND_NS), hour, "same minute");
        assert_ne!(window(3_600, now + 60 * SECOND_NS), hour);
    }

    #[test]
    fn coarser_tiers_align_to_their_own_step() {
        let now = 1_700_000_000 * SECOND_NS + 5;
        let day = window(86_400, now);
        assert_eq!(day.step_ns, MINUTE_NS);
        assert_eq!(day.to_ns % MINUTE_NS, 0);
        let quarter = window(90 * 86_400, now);
        assert_eq!(quarter.step_ns, 3_600 * SECOND_NS);
        assert_eq!(quarter.to_ns % (3_600 * SECOND_NS), 0);
    }

    /// With `;` and `=` as separators, target `a;env=b` and env `b` were
    /// one key.
    #[test]
    fn series_keys_cannot_collide_through_separators() {
        let plain = series_key(&asked_for("m", Some("a"), &["b"]));
        assert_eq!(plain, r#"["m","a",["b"]]"#);
        let hostile = [
            asked_for("m", Some("a;env=b"), &[]),
            asked_for("m;target=a", None, &["b"]),
            asked_for("m", Some("a\",[\"b"), &[]),
            asked_for("m", Some("a"), &["b,c"]),
            asked_for("m", Some("a"), &["b", "c"]),
            asked_for("m", None, &["a", "b"]),
            asked_for("m", Some(""), &["b"]),
            asked_for("m", None, &["b"]),
            of_service("m", "a", None, &["b"]),
            of_service("m", "a", Some("b"), &[]),
            of_service("m", "a\",\"b", None, &[]),
        ];
        let mut keys: Vec<String> = hostile.iter().map(series_key).collect();
        keys.push(plain);
        let distinct: std::collections::BTreeSet<&String> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len(), "{keys:?}");
    }

    #[test]
    fn a_horizon_is_fitted_at_the_smallest_bucket_that_holds_it() {
        let expected = [
            (1, 24),
            (24, 24),
            (25, 96),
            (96, 96),
            (97, 384),
            (385, 1_024),
            (MAX_HORIZON, MAX_HORIZON),
        ];
        for (asked, bucket) in expected {
            assert_eq!(fitted_horizon(asked), bucket, "asked {asked}");
        }
        let used: std::collections::BTreeSet<usize> =
            (1..=MAX_HORIZON).map(fitted_horizon).collect();
        assert_eq!(used.len(), HORIZON_BUCKETS.len(), "{used:?}");
        assert!((1..=MAX_HORIZON).all(|h| fitted_horizon(h) >= h));
    }

    #[test]
    fn a_bucketed_forecast_is_served_at_the_asked_length() {
        let values: Vec<f64> = (0..200).map(|i| f64::from(i % 7)).collect();
        let fitted = tumult_forecast::ForecastProvider::forecast(
            &tumult_forecast::HoltWinters::new(),
            &tumult_forecast::ForecastRequest::new(&values, fitted_horizon(6)),
        )
        .unwrap();
        assert_eq!(fitted.horizon(), 24);
        let served = first_steps(fitted.clone(), 6);
        assert_eq!(served.horizon(), 6);
        assert_eq!(served.quantiles[..], fitted.quantiles[..6]);
        assert_eq!(served.levels, fitted.levels);
        assert_eq!(served.provenance, fitted.provenance);
        assert_eq!(first_steps(fitted.clone(), 24), fitted);
    }

    #[test]
    fn a_row_round_trips_the_degenerate_flag() {
        let series = RegularSeries {
            start_ns: 0,
            step_ns: SECOND_NS,
            values: vec![5.0; 12],
        };
        let forecast = tumult_forecast::ForecastProvider::forecast(
            &tumult_forecast::HoltWinters::new(),
            &tumult_forecast::ForecastRequest::new(&series.values, 2),
        )
        .unwrap();
        assert!(forecast.degenerate_band, "a constant context has no band");
        let row = row_from_forecast("k", &series, &forecast, 9);
        assert!(row.degenerate_band);
        assert_eq!(row.context_end_ns, series.end_ns());
        assert_eq!(forecast_from_row(&row), forecast);
    }
}
