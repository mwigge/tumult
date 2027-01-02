//! The numbers of a service under test: `GET /api/metrics/services` names the
//! services, `GET /api/forecast?service=` (see [`super::metric`]) has a number
//! of one of them, and `GET /api/forecast/runs?service=` compares it with what
//! was expected in the time of each run.
//!
//! * A number of a service is a metric definition with the dimension
//!   `service_name`. The definition says what a request is and leaves out the
//!   spans of Tumult itself.
//! * The steps are wide enough to draw: a range has about 300 of them.
//! * The time of a run is not usual. Its readings are left out of what a
//!   forecast learns from, unless too few would be left ([`usual`]).
//! * The band of a run is the counterfactual of [`impact`], as the page of a
//!   run draws it for a check: a forecast from the readings before the run,
//!   laid over what was measured in it. A run without enough readings before
//!   it has no band. It is never made from the readings after it.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tumult_forecast::impact::{self, FaultWindow, ImpactSample, Plan};
use tumult_forecast::resample::RegularSeries;
use tumult_forecast::{stats, Forecast, ForecastError};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{scope, RunTime};
use tumult_metrics::{Measure, MetricDef, MetricsError, Unit};

use super::metric::{self, asked, ForecastQuery, Window};
use super::{number, produce, provenance_json, MS_NS, SECOND_NS};
use crate::auth::Principal;
use crate::error::{bad_request, ApiError};
use crate::sql_util::{bound_rows, internal, now_ns, with_reader};
use crate::ApiState;

/// The number whose definition says which services there are.
const REQUESTS: &str = "service_requests_per_second";

/// The most routes the answer names of one service, the busiest first.
const ROUTES_SHOWN: usize = 50;

/// The most runs that are compared. Each one asks a model.
const RUNS_COMPARED: usize = 5;

/// The most runs, the newest first, that are looked at to find those worth a
/// model. Each look goes over the times of all runs in the range.
const RUNS_LOOKED_AT: usize = 300;

/// The fewest readings before a run that show what is usual. A model takes
/// fewer ([`tumult_forecast::MIN_HISTORY`]), but the edges of its band are
/// then so rough that one harmless run in ten is outside.
const NEEDED_BEFORE_A_RUN: usize = 20;

/// The fewest readings that are judged by how many of them are outside.
const ENOUGH_TO_JUDGE: usize = 6;

/// How many steps the band goes on after a run, to show how it ended.
const STEPS_AFTER: usize = 5;

/// The steps a service is read in, as (longest range, step), in seconds.
const STEPS: [(i64, i64); 6] = [
    (3_600, 10),
    (6 * 3_600, 60),
    (86_400, 300),
    (7 * 86_400, 1_800),
    (14 * 86_400, 3_600),
    (30 * 86_400, 7_200),
];
/// The step of a longer range, in seconds.
const LONGEST_STEP: i64 = 21_600;

/// The dimension that makes a metric a number of a service.
const SERVICE: &str = "service_name";
/// A server span is named by its method and its route.
const ROUTE: &str = "span_name";
const ENVIRONMENT: &str = "target_environment";

const NO_DEFINITION: &str = "This server has no definition of the numbers of a service. Copy the \
     files service_*.yaml of this version of Tumult to the metrics folder of tumultd, the one \
     KRONIKA_METRICS_DIR names.";

fn step_s(range_s: i64) -> i64 {
    STEPS
        .into_iter()
        .find(|(longest, _)| range_s <= *longest)
        .map_or(LONGEST_STEP, |(_, step)| step)
}

pub(super) fn step_ns(range_s: i64) -> i64 {
    step_s(range_s) * SECOND_NS
}

/// How many steps a forecast goes ahead when nobody says: a quarter of the
/// range, so that it is seen beside it.
pub(super) fn horizon(range_s: i64) -> usize {
    usize::try_from(range_s / step_s(range_s) / 4).unwrap_or(1)
}

pub(super) fn is_of_a_service(def: &MetricDef) -> bool {
    def.dimensions.iter().any(|dimension| dimension == SERVICE)
}

/// The service a request names, and one route of it when it names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Served {
    pub(super) name: String,
    pub(super) route: Option<String>,
}

impl Served {
    pub(super) fn named(
        service: Option<String>,
        route: Option<String>,
    ) -> Result<Option<Self>, ApiError> {
        let route = route.filter(|route| !route.is_empty());
        match service.filter(|name| !name.is_empty()) {
            Some(name) => Ok(Some(Self { name, route })),
            None if route.is_some() => Err(bad_request("route needs the query parameter service")),
            None => Ok(None),
        }
    }

    pub(super) fn predicates(&self, binds: &mut Binds) -> Vec<String> {
        let mut preds = vec![format!("{SERVICE} = {}", binds.text(&self.name))];
        if let Some(route) = &self.route {
            preds.push(format!("{ROUTE} = {}", binds.text(route)));
        }
        preds
    }
}

/// A step without a request has no row. Between the first and the last
/// reading it is a step of no requests, not a gap. Before the first one the
/// service may not have been there, and after the last one its spans may still
/// be on their way.
pub(super) fn fill_quiet_steps(values: &mut [f64]) {
    let read = |v: &f64| v.is_finite();
    let (Some(first), Some(last)) = (values.iter().position(read), values.iter().rposition(read))
    else {
        return;
    };
    for value in &mut values[first..=last] {
        if !value.is_finite() {
            *value = 0.0;
        }
    }
}

/// No number of a service is below zero, and no share is above one.
fn possible(unit: Option<Unit>) -> impl Fn(f64) -> f64 {
    let most = if unit == Some(Unit::Ratio) {
        1.0
    } else {
        f64::INFINITY
    };
    move |value| value.clamp(0.0, most)
}

pub(super) fn keep_possible(forecast: &mut Forecast, unit: Option<Unit>) {
    let possible = possible(unit);
    for value in forecast.quantiles.iter_mut().flatten() {
        *value = possible(*value);
    }
}

/// The steps of `series` that `run` was in. `None` when it was in none: it
/// began after the last whole step.
fn steps(run: &RunTime, series: &RegularSeries) -> Option<FaultWindow> {
    if run.started_ns >= series.end_ns() || run.ended_ns < series.start_ns {
        return None;
    }
    Some(FaultWindow {
        start: series.index_of(run.started_ns).unwrap_or(0),
        end: series
            .index_of(run.ended_ns)
            .map_or(series.len(), |step| step + 1),
    })
}

pub(super) fn steps_of<'a>(
    runs: impl IntoIterator<Item = &'a RunTime>,
    series: &RegularSeries,
) -> Vec<FaultWindow> {
    runs.into_iter()
        .filter_map(|run| steps(run, series))
        .collect()
}

fn count_read(values: &[f64]) -> usize {
    values.iter().filter(|v| v.is_finite()).count()
}

/// `values` without the readings in the time of `tested`. When fewer than
/// `needed` are left, all of them count.
pub(super) fn usual(values: &[f64], tested: &[FaultWindow], needed: usize) -> Vec<f64> {
    let mut left = values.to_vec();
    for window in tested {
        for value in left.iter_mut().take(window.end).skip(window.start) {
            *value = f64::NAN;
        }
    }
    if count_read(&left) < needed {
        return values.to_vec();
    }
    left
}

/// What the readings in the time of a run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Went {
    Above,
    Below,
    /// In the band, but for the few readings that are always outside it.
    Stayed,
    /// Most of them are a little outside, but they are too few to tell.
    TooShort,
    /// The service answered no request in that time.
    NoReadings,
    /// Fewer than [`NEEDED_BEFORE_A_RUN`] readings before the run.
    TooLittleHistory,
}

impl Went {
    fn left(self) -> bool {
        matches!(self, Self::Above | Self::Below)
    }
}

/// A reading and the band at its step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Farthest {
    index: usize,
    value: f64,
    lower: f64,
    upper: f64,
}

#[derive(Debug, PartialEq)]
struct Judged {
    went: Went,
    readings: usize,
    outside: usize,
    /// The reading farthest from the band, or the highest when none left it.
    farthest: Option<Farthest>,
}

/// How far a reading is above (positive) or below (negative) its band.
fn beyond(sample: &ImpactSample) -> f64 {
    (sample.observed - sample.upper).max(0.0) + (sample.observed - sample.lower).min(0.0)
}

/// Judge the readings `during` a run. The band holds eight of ten readings, so
/// one outside it is nothing yet. They left it when one is farther out than
/// the band is wide, or when more than half are outside on one side. Fewer
/// than [`ENOUGH_TO_JUDGE`] readings land there by chance too often: then it is
/// too short to tell.
fn judge(during: &[ImpactSample]) -> Judged {
    let read: Vec<&ImpactSample> = during.iter().filter(|s| s.observed.is_finite()).collect();
    let above = read.iter().filter(|s| beyond(s) > 0.0).count();
    let below = read.iter().filter(|s| beyond(s) < 0.0).count();
    let farthest = read.iter().copied().max_by(|a, b| {
        let by_distance = beyond(a).abs().total_cmp(&beyond(b).abs());
        by_distance.then(a.observed.total_cmp(&b.observed))
    });
    let from_below = |a: &&ImpactSample, b: &&ImpactSample| beyond(a).total_cmp(&beyond(b));
    let is_most = |count: usize| count * 2 > read.len();
    let (went, told) = match farthest {
        None => (Went::NoReadings, None),
        Some(far) if beyond(far) > far.upper - far.lower => (Went::Above, farthest),
        Some(far) if -beyond(far) > far.upper - far.lower => (Went::Below, farthest),
        Some(_) if read.len() < ENOUGH_TO_JUDGE && is_most(above + below) => {
            (Went::TooShort, farthest)
        }
        Some(_) if is_most(above) => (Went::Above, read.iter().copied().max_by(from_below)),
        Some(_) if is_most(below) => (Went::Below, read.iter().copied().min_by(from_below)),
        Some(_) => (Went::Stayed, farthest),
    };
    Judged {
        went,
        readings: read.len(),
        outside: above + below,
        farthest: told.map(|far| Farthest {
            index: far.index,
            value: far.observed,
            lower: far.lower,
            upper: far.upper,
        }),
    }
}

/// How far from its middle the band of a share reaches at least, in each step:
/// one request, and what chance adds to the usual share of `before` among so
/// many requests (one standard deviation). `one` is the share that one request
/// is of all in each step. It is empty for a number that is no share.
fn room(one: &[f64], before: &[f64]) -> Vec<f64> {
    let usual = stats::mean(before);
    let by_chance = |one: f64| (usual * (1.0 - usual) * one).sqrt();
    one.iter().map(|one| one + by_chance(*one)).collect()
}

/// `sample` with a band that reaches as far as the `room` of its step. The
/// errors of a healthy service are always 0, and the band of that has no
/// width: one failed request was outside.
fn with_room(sample: ImpactSample, room: &[f64]) -> ImpactSample {
    let Some(room) = room.get(sample.index).filter(|room| room.is_finite()) else {
        return sample;
    };
    ImpactSample {
        lower: sample.lower.min(sample.median - room),
        upper: sample.upper.max(sample.median + room),
        ..sample
    }
}

/// The readings before a run that are in the time of none of `runs`, then those
/// in its time and right after it. `None` when too few are before it.
fn until_after(values: &[f64], during: FaultWindow, runs: &[FaultWindow]) -> Option<Vec<f64>> {
    let mut compared = usual(&values[..during.start], runs, NEEDED_BEFORE_A_RUN);
    if count_read(&compared) < NEEDED_BEFORE_A_RUN {
        return None;
    }
    let end = (during.end + STEPS_AFTER).min(values.len());
    compared.extend(&values[during.start..end]);
    Some(compared)
}

/// The runs to compare, by their place in `runs`, which has the newest first:
/// those that seem to have left what was usual, then the newest. A model is
/// too slow to ask about every run, so the band here is a flat one.
fn worth_comparing(values: &[f64], one: &[f64], runs: &[FaultWindow]) -> Vec<usize> {
    let seems_left = |place: usize| {
        let during = runs[place];
        let Some(compared) = until_after(values, during, runs) else {
            return false;
        };
        let before = &compared[..during.start];
        let room = room(one, before);
        let [lower, median, upper] = [0.1, 0.5, 0.9].map(|level| stats::quantile(before, level));
        let samples: Vec<ImpactSample> = compared[during.start..during.end]
            .iter()
            .enumerate()
            .map(|(after, observed)| ImpactSample {
                index: during.start + after,
                observed: *observed,
                median,
                lower,
                upper,
                impact: f64::NAN,
            })
            .map(|sample| with_room(sample, &room))
            .collect();
        judge(&samples).went.left()
    };
    let (mut chosen, calm): (Vec<usize>, Vec<usize>) =
        (0..runs.len().min(RUNS_LOOKED_AT)).partition(|place| seems_left(*place));
    chosen.extend(calm);
    chosen.truncate(RUNS_COMPARED);
    chosen
}

/// The readings from the start of a run on, each with what was expected.
fn laid_over(
    plan: &Plan,
    forecast: Forecast,
    compared: &[f64],
    unit: Option<Unit>,
    one: &[f64],
) -> Result<Vec<ImpactSample>, ForecastError> {
    let possible = possible(unit);
    // `evaluate` widens a band of no width by a step it takes from the readings
    // of the run itself. The band of a share has its room from the requests.
    let room = room(one, &compared[..plan.fault.start]);
    let of_a_share = forecast.band(0.1, 0.9).filter(|_| !one.is_empty());
    let samples = plan.evaluate(forecast, compared, 1)?.samples.into_iter();
    Ok(samples
        .enumerate()
        .map(|(step, s)| match &of_a_share {
            Some((lower, upper)) => ImpactSample {
                lower: lower[step],
                upper: upper[step],
                ..s
            },
            None => s,
        })
        .map(|s| with_room(s, &room))
        .map(|s| ImpactSample {
            median: possible(s.median),
            lower: possible(s.lower),
            upper: possible(s.upper),
            ..s
        })
        .collect())
}

/// What every row of the answer says of its run.
fn named(run: &RunTime, went: Went) -> Value {
    json!({
        "id": run.run_id,
        "name": run.title,
        "start_ms": run.started_ns / MS_NS,
        "end_ms": run.ended_ns / MS_NS,
        "went": went,
        "readings": 0,
        "outside": 0,
        "farthest": null,
        "band": null,
        "provenance": null,
    })
}

/// The share that one request is of all requests in each step of a share, and
/// nothing for another number. A step without a request has no finite one.
async fn share_of_one(
    state: &ApiState,
    def: &MetricDef,
    asked: &metric::Asked,
    window: Window,
) -> Result<Vec<f64>, ApiError> {
    if !matches!(def.measure, Measure::Rate { .. }) {
        return Ok(Vec::new());
    }
    let requests = MetricDef {
        measure: Measure::Count,
        ..def.clone()
    };
    let counted = metric::load(state, &requests, asked, window).await?.series;
    Ok(counted.values.iter().map(|count| 1.0 / count).collect())
}

/// The series that the runs are compared on.
struct Compared<'a> {
    state: &'a ApiState,
    key: String,
    unit: Option<Unit>,
    series: &'a RegularSeries,
    /// See [`share_of_one`].
    one: Vec<f64>,
    /// The runs in the series and the steps of each, the newest first.
    runs: Vec<&'a RunTime>,
    during: Vec<FaultWindow>,
}

impl Compared<'_> {
    /// The row of the run at `place`, and what the number did in its time.
    async fn row(&self, place: usize) -> Result<(Went, Value), ApiError> {
        let (run, during) = (self.runs[place], self.during[place]);
        let Some(compared) = until_after(&self.series.values, during, &self.during) else {
            let went = Went::TooLittleHistory;
            return Ok((went, named(run, went)));
        };
        let failed = |e: ForecastError| internal(e.to_string());
        let plan = impact::plan(&compared, during).map_err(failed)?;
        let held_as = format!("run\u{1f}{}\u{1f}{}", run.run_id, self.key);
        let covariates = Some(&plan.covariates);
        let produced = produce(
            self.state,
            &held_as,
            &plan.context,
            plan.horizon,
            covariates,
        )
        .await
        .map_err(failed)?;
        let provenance = provenance_json(&produced.forecast, produced.fallback_reason);
        let samples =
            laid_over(&plan, produced.forecast, &compared, self.unit, &self.one).map_err(failed)?;
        let judged = judge(&samples[..during.end - during.start]);
        let line = |of: fn(&ImpactSample) -> f64| -> Vec<Value> {
            samples.iter().map(|s| number(of(s))).collect()
        };
        let mut row = named(run, judged.went);
        row["readings"] = json!(judged.readings);
        row["outside"] = json!(judged.outside);
        row["farthest"] = judged.farthest.map_or(Value::Null, |far| {
            json!({
                "ts_ms": self.series.ts_ns(far.index) / MS_NS,
                "value": far.value,
                "lower": far.lower,
                "upper": far.upper,
                "other_runs": self
                    .during
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != place)
                    .filter(|(_, steps)| (steps.start..steps.end).contains(&far.index))
                    .count(),
            })
        });
        row["band"] = json!({
            "ts": samples
                .iter()
                .map(|s| self.series.ts_ns(s.index) / MS_NS)
                .collect::<Vec<_>>(),
            "median": line(|s| s.median),
            "lower": line(|s| s.lower),
            "upper": line(|s| s.upper),
        });
        row["provenance"] = provenance;
        Ok((judged.went, row))
    }
}

/// `GET /api/forecast/runs?metric=&service=&route=&env=&range=` (Viewer): runs
/// in the time and the environments of a number of a service. Those in whose
/// time it left the band are first, then the newest. Each has the `band` that
/// was expected from the readings before it, `went` says what the readings in
/// its time did, and `other_runs` how many more were on at the farthest one.
pub(crate) async fn forecast_runs(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(q): Query<ForecastQuery>,
) -> Result<Json<Value>, ApiError> {
    let asked = asked(q, &principal)?;
    if asked.service.is_none() {
        return Err(bad_request("missing query parameter: service"));
    }
    let def = asked.definition(&state)?;
    let window = asked.window(now_ns());
    let loaded = metric::load(&state, &def, &asked, window).await?;
    let newest_first = loaded.runs.iter().rev();
    let (runs, during): (Vec<&RunTime>, Vec<FaultWindow>) = newest_first
        .filter_map(|run| Some((run, steps(run, &loaded.series)?)))
        .unzip();
    let compared = Compared {
        state: &state,
        key: metric::series_key(&asked),
        unit: def.unit,
        series: &loaded.series,
        one: share_of_one(&state, &def, &asked, window).await?,
        runs,
        during,
    };
    let mut rows = Vec::new();
    for place in worth_comparing(&loaded.series.values, &compared.one, &compared.during) {
        let (went, row) = compared.row(place).await?;
        rows.push((!went.left(), place, row));
    }
    // The model has the last word on which of them left the band.
    rows.sort_by_key(|(stayed, place, _)| (*stayed, *place));
    let more_runs = compared.runs.len() - rows.len();
    Ok(Json(json!({
        "step_ns": window.step_ns,
        "runs": rows.into_iter().map(|(.., row)| row).collect::<Vec<_>>(),
        "more_runs": more_runs,
    })))
}

#[derive(Debug, Deserialize)]
pub(crate) struct ServicesQuery {
    range: Option<String>,
}

/// The requests per second of each service, route and environment in the
/// environments `envs`.
fn services_sql(def: &MetricDef, envs: &[String], window: Window) -> Result<Bound, ApiError> {
    let mut binds = Binds::new();
    let range = Some((window.from_ns, window.to_ns));
    // The definition has the dimension SERVICE itself.
    let by = [ROUTE, ENVIRONMENT];
    let sql =
        tumult_metrics::to_sql(def, &by, range, &mut binds).map_err(|e| internal(e.to_string()))?;
    let preds: Vec<String> = scope::table_predicate(&def.source_table, envs, &mut binds)
        .into_iter()
        .collect();
    let sql = metric::confined(&sql, &def.source_table, &preds);
    Ok(Bound { sql, binds })
}

/// One service of the answer, from its rows.
#[derive(Default)]
struct Found {
    environments: BTreeSet<String>,
    /// The requests per second of each route.
    routes: BTreeMap<String, f64>,
}

fn services_of(rows: &[Value]) -> Vec<Value> {
    let mut found: BTreeMap<&str, Found> = BTreeMap::new();
    for row in rows {
        let (Some(name), Some(route), Some(rate)) = (
            row[SERVICE].as_str().filter(|name| !name.is_empty()),
            row[ROUTE].as_str(),
            row["value"].as_f64(),
        ) else {
            continue;
        };
        let service = found.entry(name).or_default();
        service
            .environments
            .extend(row[ENVIRONMENT].as_str().map(str::to_owned));
        *service.routes.entry(route.to_owned()).or_default() += rate;
    }
    found
        .into_iter()
        .map(|(name, service)| {
            let mut routes: Vec<(String, f64)> = service.routes.into_iter().collect();
            routes.sort_by(|a, b| b.1.total_cmp(&a.1));
            json!({
                "name": name,
                "environments": service.environments,
                "more_routes": routes.len().saturating_sub(ROUTES_SHOWN),
                "routes": routes
                    .into_iter()
                    .take(ROUTES_SHOWN)
                    .map(|(route, _)| route)
                    .collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// `GET /api/metrics/services?range=` (Viewer): the services that answered
/// requests in the range, each with its environments and its routes, the
/// busiest route first. A reader of some environments sees no service of
/// another. `notice` says why there is no list when the definitions of the
/// numbers are missing.
pub(crate) async fn services(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(q): Query<ServicesQuery>,
) -> Result<Json<Value>, ApiError> {
    let range = q.range.unwrap_or_else(|| "24h".into());
    let secs = metric::parse_forecast_range(&range).ok_or_else(|| metric::invalid_range(&range))?;
    let answer = |services: Vec<Value>, notice: Option<&str>| {
        Json(json!({ "range": range, "services": services, "notice": notice }))
    };
    let defs = match tumult_metrics::load_dir(&state.metrics_dir) {
        Err(MetricsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        loaded => loaded.map_err(|e| internal(format!("load metrics: {e}")))?,
    };
    let Some(def) = defs.iter().find(|def| def.name == REQUESTS) else {
        return Ok(answer(Vec::new(), Some(NO_DEFINITION)));
    };
    let window = metric::window_in_steps(step_ns(secs), secs, now_ns());
    let sql = services_sql(def, &principal.env_scopes, window)?;
    let rows = with_reader(&state.db_path, move |reader| bound_rows(reader, &sql)).await?;
    Ok(answer(services_of(&rows), None))
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    let defs = tumult_metrics::load_dir(&shipped).expect("the shipped metrics");
    let def = defs.iter().find(|def| def.name == REQUESTS);
    let def = def.expect("the definition of the requests of a service");
    let window = Window {
        step_ns: step_ns(86_400),
        from_ns: 1_774_900_000_000_000_000,
        to_ns: 1_774_986_400_000_000_000,
    };
    let sql = services_sql(def, &["prod".to_string()], window);
    tumult_test_utils::sql_statements![sql.expect("the SQL of the services")]
}

#[cfg(test)]
mod tests {
    use tumult_forecast::holt_winters::HoltWinters;
    use tumult_forecast::{ForecastProvider, MIN_HISTORY};

    use super::*;

    const GAP: f64 = f64::NAN;

    fn series(values: Vec<f64>) -> RegularSeries {
        RegularSeries {
            start_ns: 100 * SECOND_NS,
            step_ns: 10 * SECOND_NS,
            values,
        }
    }

    fn run(from_s: i64, to_s: i64) -> RunTime {
        RunTime {
            run_id: format!("run-{from_s}"),
            title: None,
            target: None,
            environment: "demo".into(),
            started_ns: from_s * SECOND_NS,
            ended_ns: to_s * SECOND_NS,
        }
    }

    /// The bits of `values`, so that two gaps are equal.
    fn bits(values: &[f64]) -> Vec<u64> {
        values.iter().map(|v| v.to_bits()).collect()
    }

    /// A reading of `observed` where 10 to 20 was expected.
    fn sample(index: usize, observed: f64) -> ImpactSample {
        ImpactSample {
            index,
            observed,
            median: 15.0,
            lower: 10.0,
            upper: 20.0,
            impact: 0.0,
        }
    }

    fn judged(observed: &[f64]) -> Judged {
        let samples: Vec<ImpactSample> = observed
            .iter()
            .enumerate()
            .map(|(index, value)| sample(index, *value))
            .collect();
        judge(&samples)
    }

    #[test]
    fn every_range_has_about_three_hundred_steps_and_a_forecast_of_a_quarter() {
        for range in ["1h", "6h", "24h", "7d", "14d", "30d", "90d"] {
            let secs = metric::parse_forecast_range(range).unwrap();
            let steps = secs / step_s(secs);
            assert_eq!(secs % step_s(secs), 0, "{range}");
            assert!((280..=370).contains(&steps), "{range}: {steps}");
            assert_eq!(horizon(secs), usize::try_from(steps / 4).unwrap());
        }
    }

    #[test]
    fn a_step_without_a_request_is_none_only_between_two_readings() {
        let mut values = [GAP, 2.0, GAP, GAP, 3.0, GAP];
        fill_quiet_steps(&mut values);
        assert_eq!(bits(&values), bits(&[GAP, 2.0, 0.0, 0.0, 3.0, GAP]));

        let mut nothing = [GAP, GAP];
        fill_quiet_steps(&mut nothing);
        assert_eq!(bits(&nothing), bits(&[GAP, GAP]));
    }

    #[test]
    fn the_steps_of_some_runs_are_those_in_the_series() {
        let series = series(vec![1.0; 10]);
        let runs = [run(50, 99), run(125, 139), run(190, 500)];
        let window = |start, end| FaultWindow { start, end };
        assert_eq!(steps_of(&runs, &series), [window(2, 4), window(9, 10)]);
    }

    #[test]
    fn a_run_is_in_every_step_it_touches() {
        let series = series(vec![1.0; 10]);
        let window = |start, end| Some(FaultWindow { start, end });

        assert_eq!(steps(&run(125, 139), &series), window(2, 4));
        assert_eq!(steps(&run(120, 120), &series), window(2, 3));
        // It began before the first step, or ended after the last one.
        assert_eq!(steps(&run(50, 105), &series), window(0, 1));
        assert_eq!(steps(&run(50, 100), &series), window(0, 1));
        assert_eq!(steps(&run(190, 500), &series), window(9, 10));
        // It is not in the series at all.
        assert_eq!(steps(&run(50, 99), &series), None);
        assert_eq!(steps(&run(200, 210), &series), None);
    }

    #[test]
    fn the_time_of_a_run_is_not_usual_unless_too_little_is_left() {
        let values: Vec<f64> = (0..12).map(f64::from).collect();
        let tested = |start, end| [FaultWindow { start, end }];

        let left = usual(&values, &tested(2, 4), MIN_HISTORY);
        assert_eq!(count_read(&left), 10);
        assert!(left[2].is_nan() && left[3].is_nan() && left[4].is_finite());
        // Eight readings are enough, seven are not.
        assert_eq!(count_read(&usual(&values, &tested(0, 4), MIN_HISTORY)), 8);
        assert_eq!(usual(&values, &tested(0, 5), MIN_HISTORY), values);
        // A run after the last reading takes nothing.
        assert_eq!(usual(&values, &tested(20, 30), MIN_HISTORY), values);
    }

    #[test]
    fn a_reading_or_two_outside_the_band_is_nothing_yet() {
        let calm = judged(&[12.0, 21.0, 15.0, 9.0]);
        assert_eq!(
            (calm.went, calm.readings, calm.outside),
            (Went::Stayed, 4, 2)
        );
    }

    #[test]
    fn a_few_readings_a_little_outside_are_too_short_to_tell() {
        // As in the demo: 135 ms where 101 to 134 ms was expected.
        assert_eq!(judged(&[21.0]).went, Went::TooShort);
        assert_eq!(judged(&[9.0, 21.0]).went, Went::TooShort);
        assert_eq!(judged(&[21.0; 5]).went, Went::TooShort);
        assert_eq!(judged(&[21.0; 6]).went, Went::Above);
        assert_eq!(judged(&[15.0]).went, Went::Stayed);
        // One reading far outside is enough.
        assert_eq!(judged(&[31.0]).went, Went::Above);
        assert_eq!(judged(&[-1.0]).went, Went::Below);
    }

    #[test]
    fn more_than_half_outside_or_one_far_out_has_left_the_band() {
        assert_eq!(
            judged(&[21.0, 21.0, 21.0, 21.0, 15.0, 15.0]).went,
            Went::Above
        );
        assert_eq!(judged(&[9.0, 9.0, 9.0, 9.0, 15.0, 15.0]).went, Went::Below);
        assert_eq!(
            judged(&[21.0, 21.0, 21.0, 15.0, 15.0, 15.0]).went,
            Went::Stayed
        );
        // They are outside on both sides: the number moved to neither.
        assert_eq!(
            judged(&[21.0, 21.0, 21.0, 9.0, 9.0, 9.0]).went,
            Went::Stayed
        );
        // It is told by a reading of the side it went to.
        let up = judged(&[21.0, 21.0, 21.0, 21.0, 21.0, 5.0]);
        assert_eq!((up.went, up.farthest.unwrap().value), (Went::Above, 21.0));
        let down = judged(&[9.0, 9.0, 9.0, 9.0, 9.0, 25.0]);
        assert_eq!(
            (down.went, down.farthest.unwrap().value),
            (Went::Below, 9.0)
        );
        // The band is ten wide: 31 is farther out than that, 30 is not.
        assert_eq!(judged(&[15.0, 15.0, 15.0, 31.0]).went, Went::Above);
        assert_eq!(judged(&[15.0, 15.0, 15.0, 30.0]).went, Went::Stayed);
        assert_eq!(judged(&[15.0, 15.0, 15.0, -1.0]).went, Went::Below);
        assert_eq!(judged(&[15.0, 15.0, 15.0, 0.0]).went, Went::Stayed);
    }

    #[test]
    fn the_farthest_reading_is_told_or_the_highest_when_all_stayed() {
        let far = |observed: &[f64]| judged(observed).farthest.unwrap();
        assert_eq!(far(&[25.0, 40.0, 5.0]).index, 1);
        let stayed = far(&[12.0, 18.0, 15.0]);
        assert_eq!((stayed.index, stayed.value), (1, 18.0));
        assert_eq!((stayed.lower, stayed.upper), (10.0, 20.0));
    }

    #[test]
    fn a_run_without_a_reading_says_so() {
        let silent = judged(&[GAP, GAP]);
        assert_eq!(silent.went, Went::NoReadings);
        assert_eq!((silent.readings, silent.farthest), (0, None));
    }

    /// Noise that is the same on each machine: the same seed, the same series.
    struct Noise(u64);

    impl Noise {
        /// Even between 0 and 1, both left out.
        fn even(&mut self) -> f64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            (f64::from(u32::try_from(z >> 32).unwrap()) + 0.5) / 4_294_967_296.0
        }

        fn normal(&mut self) -> f64 {
            let far = (-2.0 * self.even().ln()).sqrt();
            far * (std::f64::consts::TAU * self.even()).cos()
        }
    }

    /// What a steady service did in a run of `length` readings after `before`
    /// of them. `bent` makes the slow side longer, as answer times are.
    fn steady(seed: u64, before: usize, length: usize, bent: bool, slower: f64) -> Judged {
        let mut noise = Noise(seed.wrapping_mul(0xD134_2543_DE82_EF95));
        let mut values: Vec<f64> = (0..before + length + STEPS_AFTER)
            .map(|_| {
                let n = noise.normal();
                116e6 * if bent { (0.1 * n).exp() } else { 1.0 + 0.1 * n }
            })
            .collect();
        let during = FaultWindow {
            start: before,
            end: before + length,
        };
        for value in &mut values[during.start..during.end] {
            *value *= slower;
        }
        let compared = until_after(&values, during, &[]).unwrap();
        let plan = impact::plan(&compared, during).unwrap();
        let forecast = HoltWinters::new().forecast(&plan.request()).unwrap();
        let samples = laid_over(&plan, forecast, &compared, None, &[]).unwrap();
        judge(&samples[..length])
    }

    /// How many of `count` steady services are said to have left their band.
    fn blamed(count: u64, before: usize, length: usize, bent: bool) -> usize {
        let went = (0..count).map(|seed| steady(seed, before, length, bent, 1.0).went);
        went.filter(|went| went.left()).count()
    }

    #[test]
    fn a_harmless_run_is_seldom_blamed_however_short_it_is() {
        // Of 300 runs. By chance one reading in five is outside the band.
        for (length, most) in [(1, 3), (2, 3), (3, 3), (6, 9)] {
            for before in [60, 300] {
                for bent in [false, true] {
                    let blamed = blamed(300, before, length, bent);
                    assert!(
                        blamed <= most,
                        "{blamed} of 300 runs of {length} after {before}, bent: {bent}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_run_that_doubles_the_answer_time_is_seen_however_short_it_is() {
        for length in [1, 2, 3, 6] {
            let seen = (0..100).filter(|seed| {
                let went = steady(*seed, 300, length, true, 2.0).went;
                went == Went::Above
            });
            assert!(seen.count() >= 99, "a run of {length}");
        }
    }

    /// What the errors of a service did in a run of `length` readings after 300
    /// of them. A step has eight of ten of the `requests`, and each of them fails
    /// by chance as often as `share` says. `failed` more fail in the first step.
    fn failing(seed: u64, requests: u32, length: usize, share: f64, failed: u32) -> Judged {
        let mut noise = Noise(seed.wrapping_mul(0xD134_2543_DE82_EF95));
        let during = FaultWindow {
            start: 300,
            end: 300 + length,
        };
        let (mut values, mut one) = (Vec::new(), Vec::new());
        for step in 0..during.end + STEPS_AFTER {
            let mut of = |count: u32, share: f64| {
                let hit = (0..count).filter(|_| noise.even() < share).count();
                u32::try_from(hit).unwrap()
            };
            let asked = of(requests, 0.8).max(1);
            let more = if step == during.start { failed } else { 0 };
            let failed = (of(asked, share) + more).min(asked);
            values.push(f64::from(failed) / f64::from(asked));
            one.push(1.0 / f64::from(asked));
        }
        let compared = until_after(&values, during, &[]).unwrap();
        let plan = impact::plan(&compared, during).unwrap();
        let forecast = HoltWinters::new().forecast(&plan.request()).unwrap();
        let samples = laid_over(&plan, forecast, &compared, Some(Unit::Ratio), &one).unwrap();
        judge(&samples[..length])
    }

    #[test]
    fn one_failed_request_is_no_problem_and_half_of_them_is() {
        for requests in [1, 5, 20, 50, 500] {
            for length in [1, 6] {
                let one = failing(1, requests, length, 0.0, 1);
                assert_eq!((one.went, one.outside), (Went::Stayed, 0), "of {requests}");
            }
        }
        for requests in [8, 20, 50, 500] {
            for length in [1, 6] {
                let half = failing(1, requests, length, 0.0, requests / 2);
                assert_eq!(half.went, Went::Above, "half of {requests}: {half:?}");
            }
        }
    }

    #[test]
    fn a_service_that_fails_now_and_then_is_seldom_blamed_for_it() {
        for (share, requests) in [(0.001, 500), (0.01, 50), (0.05, 20)] {
            // Of 300 runs. A long one has more readings to be odd in.
            for (length, most) in [(1, 3), (6, 3), (30, 9)] {
                let went = (0..300).map(|seed| failing(seed, requests, length, share, 0).went);
                let blamed = went.filter(|went| went.left()).count();
                assert!(
                    blamed <= most,
                    "{blamed} of 300 runs of {length}, {share} of {requests}"
                );
            }
        }
    }

    #[test]
    fn the_band_of_a_share_has_room_for_one_request_and_for_chance() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
        // One of 100 requests, and none ever failed.
        assert_eq!(room(&[0.01], &[0.0, GAP, 0.0]), [0.01]);
        // One in five fails: the standard deviation among 100 is 4 of them.
        let [some] = room(&[0.01], &[0.1, 0.3])[..] else {
            panic!("one step")
        };
        assert!(close(some, 0.05), "{some}");
        assert!(room(&[], &[0.1]).is_empty());

        let narrow = ImpactSample {
            median: 0.5,
            lower: 0.45,
            upper: 0.75,
            ..sample(1, 0.5)
        };
        let wide = with_room(narrow.clone(), &[0.0, 0.2]);
        assert!(close(wide.lower, 0.3) && close(wide.upper, 0.75));
        let wide = with_room(narrow.clone(), &[0.0, 0.3]);
        assert!(close(wide.lower, 0.2) && close(wide.upper, 0.8));
        // A step without a request, and a number that is no share.
        assert_eq!(with_room(narrow.clone(), &[0.0, f64::INFINITY]), narrow);
        assert_eq!(with_room(narrow.clone(), &[]), narrow);
    }

    #[test]
    fn a_run_with_too_few_readings_before_it_has_no_band() {
        let values = vec![5.0; 40];
        let after = |before| {
            let during = FaultWindow {
                start: before,
                end: before + 2,
            };
            until_after(&values, during, &[])
        };
        assert_eq!(after(19), None);
        // The readings before it, the two in it and the five after it.
        assert_eq!(after(20).unwrap().len(), 27);
    }

    #[test]
    fn what_was_expected_in_a_run_is_what_the_number_can_be() {
        let values = vec![0.5; 30];
        let during = FaultWindow { start: 24, end: 26 };
        let compared = until_after(&values, during, &[]).unwrap();
        let plan = impact::plan(&compared, during).unwrap();
        for (forecast_at, shown) in [(-3.0, 0.0), (4.0, 1.0)] {
            let mut forecast = HoltWinters::new().forecast(&plan.request()).unwrap();
            for value in forecast.quantiles.iter_mut().flatten() {
                *value = forecast_at;
            }
            let samples = laid_over(&plan, forecast, &compared, Some(Unit::Ratio), &[]).unwrap();
            assert_eq!(samples.len(), 6);
            for s in samples {
                assert_eq!([s.lower, s.median, s.upper], [shown; 3]);
            }
        }
    }

    #[test]
    fn the_band_of_a_share_takes_no_width_from_the_run_itself() {
        let mut values = vec![0.5; 30];
        values[24] = 0.9;
        let during = FaultWindow { start: 24, end: 26 };
        let compared = until_after(&values, during, &[]).unwrap();
        let plan = impact::plan(&compared, during).unwrap();
        let forecast = HoltWinters::new().forecast(&plan.request()).unwrap();
        let of_a_thousand = [0.001; 30];
        let samples = laid_over(
            &plan,
            forecast,
            &compared,
            Some(Unit::Ratio),
            &of_a_thousand,
        )
        .unwrap();
        for s in samples {
            assert!(s.lower > 0.48 && s.upper < 0.52, "{s:?}");
        }
    }

    #[test]
    fn only_the_newest_runs_are_looked_at() {
        let mut values = vec![5.0; 60];
        values[40..50].fill(900.0);
        let left = FaultWindow { start: 40, end: 50 };
        let calm = FaultWindow { start: 30, end: 31 };
        let chosen = |newer: usize| {
            let mut runs = vec![calm; newer];
            runs.push(left);
            worth_comparing(&values, &[], &runs)
        };
        assert_eq!(chosen(RUNS_LOOKED_AT - 1), [RUNS_LOOKED_AT - 1, 0, 1, 2, 3]);
        assert_eq!(chosen(RUNS_LOOKED_AT), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_runs_that_left_the_band_are_compared_before_the_newest() {
        let mut values: Vec<f64> = (0..200).map(|i| f64::from(100 + i * 7 % 11)).collect();
        values[60] = 900.0;
        values[90] = 5.0;
        let window = |start: usize| FaultWindow {
            start,
            end: start + 1,
        };
        // The newest first, as the runs are.
        let runs = [190, 180, 170, 160, 150, 140, 90, 60, 50].map(window);
        assert_eq!(worth_comparing(&values, &[], &runs), [6, 7, 0, 1, 2]);
        // One that has too little before it is not looked at first.
        assert_eq!(worth_comparing(&values, &[], &[190, 5].map(window)), [0, 1]);
        // The reading that left is in the last step of a longer one.
        let longer = FaultWindow { start: 57, end: 61 };
        assert_eq!(
            worth_comparing(&values, &[], &[window(190), longer]),
            [1, 0]
        );
    }

    #[test]
    fn one_failed_request_does_not_make_a_run_worth_comparing() {
        let mut values = vec![0.0; 200];
        values[60] = 0.1;
        values[90] = 0.5;
        let runs = [190, 180, 90, 59].map(|start| FaultWindow {
            start,
            end: start + 2,
        });
        // Ten requests in the step of the one that failed, and 100 in the others.
        let mut of_all = vec![0.01; 200];
        of_all[60] = 0.1;
        assert_eq!(worth_comparing(&values, &of_all, &runs), [2, 0, 1, 3]);
        assert_eq!(worth_comparing(&values, &[], &runs), [2, 3, 0, 1]);
    }

    #[test]
    fn a_forecast_stays_where_the_number_can_be() {
        let share = possible(Some(Unit::Ratio));
        assert_eq!([share(-0.2), share(0.4), share(1.7)], [0.0, 0.4, 1.0]);
        let rate = possible(Some(Unit::PerSecond));
        assert_eq!([rate(-3.0), rate(1.7)], [0.0, 1.7]);

        let plan = impact::plan(&[0.5; 30], FaultWindow { start: 24, end: 26 }).unwrap();
        let mut forecast = HoltWinters::new().forecast(&plan.request()).unwrap();
        forecast.quantiles[0] = vec![-0.2, 0.4, 1.7];
        keep_possible(&mut forecast, Some(Unit::Ratio));
        assert_eq!(forecast.quantiles[0], [0.0, 0.4, 1.0]);
    }
}
