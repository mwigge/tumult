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
use tumult_forecast::impact::{self, FaultWindow, ImpactSample};
use tumult_forecast::resample::RegularSeries;
use tumult_forecast::{Forecast, MIN_HISTORY};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{scope, RunTime};
use tumult_metrics::{MetricDef, MetricsError, Unit};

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

/// The most runs that are compared, the newest first. Each one asks a model.
const RUNS_COMPARED: usize = 5;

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

/// `values` without the readings in the time of `tested`. When too few are
/// left to forecast from, all of them count.
pub(super) fn usual(values: &[f64], tested: &[FaultWindow]) -> Vec<f64> {
    let mut left = values.to_vec();
    for window in tested {
        let end = window.end.min(left.len());
        if window.start < end {
            left[window.start..end].fill(f64::NAN);
        }
    }
    if count_read(&left) < MIN_HISTORY {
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
    /// The service answered no request in that time.
    NoReadings,
    /// Fewer than [`MIN_HISTORY`] readings before the run.
    TooLittleHistory,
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
    if sample.observed > sample.upper {
        return sample.observed - sample.upper;
    }
    (sample.observed - sample.lower).min(0.0)
}

/// Judge the readings `during` a run. The band holds eight of ten readings, so
/// one outside it is nothing yet. They left it when more than half are
/// outside, or when one is farther out than the band is wide.
fn judge(during: &[ImpactSample]) -> Judged {
    let read: Vec<&ImpactSample> = during.iter().filter(|s| s.observed.is_finite()).collect();
    let outside = read.iter().filter(|s| beyond(s) != 0.0).count();
    let farthest = read.iter().copied().max_by(|a, b| {
        let by_distance = beyond(a).abs().total_cmp(&beyond(b).abs());
        by_distance.then(a.observed.total_cmp(&b.observed))
    });
    let went = match farthest {
        None => Went::NoReadings,
        Some(far) => {
            let is_far = beyond(far).abs() > far.upper - far.lower;
            match beyond(far) {
                _ if !is_far && outside * 2 <= read.len() => Went::Stayed,
                distance if distance > 0.0 => Went::Above,
                _ => Went::Below,
            }
        }
    };
    Judged {
        went,
        readings: read.len(),
        outside,
        farthest: farthest.map(|far| Farthest {
            index: far.index,
            value: far.observed,
            lower: far.lower,
            upper: far.upper,
        }),
    }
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

/// The series that the runs are compared on.
struct Compared<'a> {
    state: &'a ApiState,
    key: String,
    unit: Option<Unit>,
    series: &'a RegularSeries,
    runs: &'a [RunTime],
}

impl Compared<'_> {
    /// The row of `run`, which was in the steps `during`.
    async fn row(&self, run: &RunTime, during: FaultWindow) -> Result<Value, ApiError> {
        let others = self.runs.iter().filter(|other| *other != run);
        let values = &self.series.values;
        let mut compared = usual(&values[..during.start], &steps_of(others, self.series));
        if count_read(&compared) < MIN_HISTORY {
            return Ok(named(run, Went::TooLittleHistory));
        }
        let end = (during.end + STEPS_AFTER).min(values.len());
        compared.extend(&values[during.start..end]);
        let failed = |e: tumult_forecast::ForecastError| internal(e.to_string());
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
        let impact = plan
            .evaluate(produced.forecast, &compared, 1)
            .map_err(failed)?;
        let possible = possible(self.unit);
        let samples: Vec<ImpactSample> = impact
            .samples
            .into_iter()
            .map(|s| ImpactSample {
                median: possible(s.median),
                lower: possible(s.lower),
                upper: possible(s.upper),
                ..s
            })
            .collect();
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
        Ok(row)
    }
}

/// `GET /api/forecast/runs?metric=&service=&route=&env=&range=` (Viewer): the
/// newest runs in the time and the environments of a number of a service, the
/// newest first. Each has the `band` that was expected from the readings
/// before it, and `went` says what the readings in its time did.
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
    let compared = Compared {
        state: &state,
        key: metric::series_key(&asked),
        unit: def.unit,
        series: &loaded.series,
        runs: &loaded.runs,
    };
    let in_steps: Vec<(&RunTime, FaultWindow)> = loaded
        .runs
        .iter()
        .rev()
        .filter_map(|run| Some((run, steps(run, &loaded.series)?)))
        .collect();
    let mut rows = Vec::new();
    for (run, during) in in_steps.iter().take(RUNS_COMPARED) {
        rows.push(compared.row(run, *during).await?);
    }
    Ok(Json(json!({
        "step_ns": window.step_ns,
        "runs": rows,
        "more_runs": in_steps.len().saturating_sub(RUNS_COMPARED),
    })))
}

#[derive(Debug, Deserialize)]
pub(crate) struct ServicesQuery {
    range: Option<String>,
}

/// The requests per second of each service, route and environment in the
/// environments `envs`.
fn services_sql(def: &MetricDef, envs: &[String], window: Window) -> Result<Bound, ApiError> {
    let whole = MetricDef {
        dimensions: Vec::new(),
        ..def.clone()
    };
    let mut binds = Binds::new();
    let range = Some((window.from_ns, window.to_ns));
    let by = [SERVICE, ROUTE, ENVIRONMENT];
    let sql = tumult_metrics::to_sql(&whole, &by, range, &mut binds)
        .map_err(|e| internal(e.to_string()))?;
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
    fn a_run_is_in_every_step_it_touches() {
        let series = series(vec![1.0; 10]);
        let window = |start, end| Some(FaultWindow { start, end });

        assert_eq!(steps(&run(125, 139), &series), window(2, 4));
        assert_eq!(steps(&run(120, 120), &series), window(2, 3));
        // It began before the first step, or ended after the last one.
        assert_eq!(steps(&run(50, 105), &series), window(0, 1));
        assert_eq!(steps(&run(190, 500), &series), window(9, 10));
        // It is not in the series at all.
        assert_eq!(steps(&run(50, 99), &series), None);
        assert_eq!(steps(&run(200, 210), &series), None);
    }

    #[test]
    fn the_time_of_a_run_is_not_usual_unless_too_little_is_left() {
        let values: Vec<f64> = (0..12).map(f64::from).collect();
        let tested = |start, end| [FaultWindow { start, end }];

        let left = usual(&values, &tested(2, 4));
        assert_eq!(count_read(&left), 10);
        assert!(left[2].is_nan() && left[3].is_nan() && left[4].is_finite());
        // Eight readings are enough, seven are not.
        assert_eq!(count_read(&usual(&values, &tested(0, 4))), 8);
        assert_eq!(usual(&values, &tested(0, 5)), values);
        // A run after the last reading takes nothing.
        assert_eq!(usual(&values, &tested(20, 30)), values);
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
    fn more_than_half_outside_or_one_far_out_has_left_the_band() {
        assert_eq!(judged(&[21.0, 21.0, 15.0]).went, Went::Above);
        assert_eq!(judged(&[9.0, 9.0, 15.0]).went, Went::Below);
        // The band is ten wide: 31 is farther out than that, 30 is not.
        assert_eq!(judged(&[15.0, 15.0, 15.0, 31.0]).went, Went::Above);
        assert_eq!(judged(&[15.0, 15.0, 15.0, 30.0]).went, Went::Stayed);
        assert_eq!(judged(&[15.0, 15.0, 15.0, -1.0]).went, Went::Below);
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

    #[test]
    fn a_forecast_stays_where_the_number_can_be() {
        let share = possible(Some(Unit::Ratio));
        assert_eq!([share(-0.2), share(0.4), share(1.7)], [0.0, 0.4, 1.0]);
        let rate = possible(Some(Unit::PerSecond));
        assert_eq!([rate(-3.0), rate(1.7)], [0.0, 1.7]);
    }
}
