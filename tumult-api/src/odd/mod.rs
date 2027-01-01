//! `GET /api/odd-behaviour?environment=` (Viewer): which services behave in
//! an odd way, and which are on their way to a limit, from the hourly series
//! that the connectors read of the services Tumult knows.
//!
//! * `odd`: hours of the last seven days that are not like the same hours of
//!   the weeks before, the newest first, at most [`ODD_SHOWN`] of
//!   `odd_total`. Each has the `value`, the `usual` one and the `spread` it
//!   was judged by ([`rhythm`]). `runs` are the runs of Tumult in the same
//!   time and environment. That is a time and never a cause.
//! * `ahead`: the next seven days of each series with enough history, always
//!   with the range ([`ahead`]). `limit` is the threshold of an SLO on the
//!   service, and `reach` says whether the series is past it, is expected to
//!   reach it, or can. A series without one has neither.
//! * `too_little`: each series with less than three weeks of hours, with how
//!   many `hours_missing`. Nothing else is said of it.
//! * `compared`: how many series and hours were judged, and how many series
//!   are `silent`: their newest hour is more than [`SILENT_AFTER`] hours old,
//!   so nothing is known of them now.
//!
//! A row with `made_up` is of the numbers of a demo ([`made_up`]), and no run
//! is beside it.
//!
//! The numbers are worked out for each request and nothing is stored. The
//! names come from the connected tools: they are text of others.

mod ahead;
#[cfg(test)]
mod answer_tests;
pub(crate) mod expected;
pub(crate) mod made_up;
mod rhythm;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_core::slo::{GoodEvents, SloDefinition};
use tumult_lake::{Reader, RunTime, SeriesHour, SloStatus};

use self::ahead::{Ahead, Reach};
use self::made_up::MADE_UP_SOURCE;
use self::rhythm::{Hours, Look, Odd, Watch, DAY, WEEK};
use crate::auth::Principal;
use crate::error::ApiError;
use crate::handlers::risks::envs_for;
use crate::sql_util::{now_ns, read_then_build};
use crate::ApiState;

/// The most odd times one answer holds.
const ODD_SHOWN: usize = 50;

/// The most runs beside one odd time.
const RUNS_SHOWN: usize = 3;

const HOUR_NS: i64 = 3_600_000_000_000;
const DAY_NS: i64 = DAY * HOUR_NS;

/// The hours that are read, six weeks of them: the week that is looked at,
/// the week before it that gives the spread, and the four weeks before that.
const HOURS_READ: i64 = 6 * WEEK;

/// The hours after which a series with no new one is silent. A connector reads
/// the hours once an hour.
const SILENT_AFTER: i64 = 3;

/// The series of the slowest answers. A shorter time is not odd, and the
/// threshold of an SLO is a limit for it.
const SLOWEST_ANSWERS: &str = "p99_ns";

/// The share of answers under the threshold from which on an SLO speaks of
/// the slowest one of a hundred.
const TARGET_OF_A_P99: f64 = 0.99;

/// What the lake gives for one answer.
struct Read {
    hours: Vec<SeriesHour>,
    runs: Vec<RunTime>,
    slos: Vec<SloDefinition>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BehaviourQuery {
    environment: Option<String>,
}

/// One series: what it is of, and its hours.
struct Series {
    environment: String,
    service: String,
    source: String,
    name: String,
    hours: Hours,
}

impl Series {
    /// What every row of the answer says of its series.
    fn named(&self) -> Value {
        json!({
            "environment": self.environment,
            "service": self.service,
            "source": self.source,
            "series": self.name,
            "made_up": self.is_made_up(),
        })
    }

    /// Whether its hours are those of a demo.
    fn is_made_up(&self) -> bool {
        self.source == MADE_UP_SOURCE
    }

    fn watch(&self) -> Watch {
        if self.name == SLOWEST_ANSWERS {
            return Watch::Above;
        }
        Watch::Both
    }

    /// Whether `run` tested the service.
    fn is_tested_by(&self, run: &RunTime) -> bool {
        run.environment == self.environment && run.target.as_ref() == Some(&self.service)
    }

    /// The lowest threshold of the SLOs that say how fast the slowest one of
    /// a hundred answers must be, with the id of its SLO.
    fn limit<'a>(&self, slos: &'a [SloDefinition]) -> Option<(f64, &'a str)> {
        if self.name != SLOWEST_ANSWERS {
            return None;
        }
        let of_the_service = slos.iter().filter(|slo| {
            slo.service() == self.service
                && slo
                    .environment()
                    .is_none_or(|name| name == self.environment)
                && slo.sli().operations().is_empty()
                && slo.target() >= TARGET_OF_A_P99
        });
        of_the_service
            .filter_map(|slo| match slo.sli().good() {
                GoodEvents::FastEnough { threshold_ms } => {
                    Some((f64::from(threshold_ms.get()) * 1e6, slo.id()))
                }
                GoodEvents::Available { .. } => None,
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

/// The series of `rows`, each with the hours in which one of `runs` tested
/// its service.
fn series_of(rows: Vec<SeriesHour>, runs: &[RunTime]) -> Vec<Series> {
    let mut found: BTreeMap<(String, String, String, String), Hours> = BTreeMap::new();
    for row in rows {
        let key = (row.environment, row.service, row.source, row.series);
        let hours = found.entry(key).or_default();
        hours.values.insert(row.hour_ns / HOUR_NS, row.mean);
    }
    found
        .into_iter()
        .map(|((environment, service, source, name), hours)| {
            let mut series = Series {
                environment,
                service,
                source,
                name,
                hours,
            };
            let ours: Vec<&RunTime> = runs.iter().filter(|run| series.is_tested_by(run)).collect();
            let is_tested = |hour: &&i64| {
                let mut ours = ours.iter();
                ours.any(|run| (run.started_ns / HOUR_NS..=run.ended_ns / HOUR_NS).contains(*hour))
            };
            let there = series.hours.values.keys();
            series.hours.tested = there.filter(is_tested).copied().collect();
            series
        })
        .collect()
}

/// The runs in the time of `odd`, those of the service first, and how many
/// more there are. A made-up time has none: a real run has nothing to do with
/// it.
fn runs_beside(series: &Series, odd: &Odd, runs: &[RunTime]) -> (Vec<Value>, usize) {
    if series.is_made_up() {
        return (Vec::new(), 0);
    }
    let (from, to) = (odd.from * HOUR_NS, (odd.to + 1) * HOUR_NS);
    let mut there: Vec<&RunTime> = runs
        .iter()
        .filter(|run| run.environment == series.environment)
        .filter(|run| run.started_ns < to && run.ended_ns > from)
        .collect();
    there.sort_by_key(|run| (!series.is_tested_by(run), run.started_ns));
    let more = there.len().saturating_sub(RUNS_SHOWN);
    there.truncate(RUNS_SHOWN);
    let shown = there.into_iter().map(|run| {
        json!({
            "id": run.run_id,
            "name": run.title,
            "target": run.target,
            "started_ns": run.started_ns,
            "ended_ns": run.ended_ns,
        })
    });
    (shown.collect(), more)
}

/// `named` with the fields of `more`.
fn with(mut named: Value, more: Value) -> Value {
    if let (Value::Object(named), Value::Object(more)) = (&mut named, more) {
        named.extend(more);
    }
    named
}

fn odd_row(series: &Series, odd: &Odd, runs: &[RunTime]) -> Value {
    let (beside, more) = runs_beside(series, odd, runs);
    let row = json!({
        "from_ns": odd.from * HOUR_NS,
        "to_ns": (odd.to + 1) * HOUR_NS,
        "direction": if odd.above { "above" } else { "below" },
        "value": odd.value,
        "usual": odd.usual,
        "spread": odd.spread,
        "runs": beside,
        "more_runs": more,
    });
    with(series.named(), row)
}

/// The rank of `reach`, the most urgent first, its name, and its day.
fn reached(reach: Reach) -> (u8, &'static str, Option<i64>) {
    match reach {
        Reach::Past => (0, "past", None),
        Reach::Expected { day } => (1, "expected", Some(day)),
        Reach::Possible { day } => (2, "possible", Some(day)),
        Reach::No => (3, "no", None),
    }
}

/// The row of the days ahead, with the rank it is sorted by.
fn ahead_row(series: &Series, ahead: &Ahead, slos: &[SloDefinition]) -> (u8, Value) {
    let limit = series.limit(slos);
    let reach = limit.map(|(limit, _)| reached(ahead.reach(limit)));
    let days: Vec<Value> = ahead
        .days
        .iter()
        .map(|day| {
            json!({
                "day_ns": day.day * DAY_NS,
                "low": day.low,
                "expected": day.middle,
                "high": day.high,
            })
        })
        .collect();
    let row = json!({
        "last": ahead.last,
        "days": days,
        "model": ahead.model,
        "limit": limit.map(|(value, slo)| json!({ "value": value, "slo": slo })),
        "reach": reach.map(|(_, state, day)| {
            json!({ "state": state, "day_ns": day.map(|day| day * DAY_NS) })
        }),
    });
    let rank = reach.map_or(4, |(rank, ..)| rank);
    (rank, with(series.named(), row))
}

/// The answer for `rows`, `runs` and `slos` at `now_ns`.
fn answer(rows: Vec<SeriesHour>, runs: &[RunTime], slos: &[SloDefinition], now_ns: i64) -> Value {
    let (hour, today) = (now_ns / HOUR_NS, now_ns / DAY_NS);
    let mut odd: Vec<(i64, Value)> = Vec::new();
    let mut ahead: Vec<(u8, Value)> = Vec::new();
    let mut too_little = Vec::new();
    let (mut judged_series, mut judged_hours, mut not_judged_hours) = (0, 0, 0);
    let mut silent = 0;
    for series in &series_of(rows, runs) {
        let newest = series.hours.values.last_key_value().map(|(at, _)| *at);
        silent += i32::from(newest.is_some_and(|at| at < hour - SILENT_AFTER));
        if newest.is_none_or(|at| at < hour - WEEK) {
            continue;
        }
        match rhythm::look(&series.hours, series.watch(), hour - WEEK, hour) {
            Look::TooLittle { have, missing } => {
                let row = json!({ "hours": have, "hours_missing": missing });
                too_little.push(with(series.named(), row));
                continue;
            }
            Look::Looked {
                judged,
                not_judged,
                odd: found,
            } => {
                judged_series += 1;
                judged_hours += judged;
                not_judged_hours += not_judged;
                odd.extend(found.iter().map(|one| (one.to, odd_row(series, one, runs))));
            }
        }
        match ahead::ahead(&series.hours, today) {
            Ok(Some(days)) => ahead.push(ahead_row(series, &days, slos)),
            Ok(None) => {}
            Err(error) => tracing::warn!(
                name: "api.odd.no_forecast",
                { error.message = %error },
                "a series has no forecast"
            ),
        }
    }
    odd.sort_by_key(|(to, _)| std::cmp::Reverse(*to));
    ahead.sort_by_key(|(rank, _)| *rank);
    let odd_total = odd.len();
    json!({
        "as_of_ns": now_ns,
        "compared": {
            "series": judged_series,
            "hours": judged_hours,
            "hours_not_judged": not_judged_hours,
            "silent": silent,
        },
        "odd_total": odd_total,
        "odd": odd.into_iter().take(ODD_SHOWN).map(|(_, row)| row).collect::<Vec<Value>>(),
        "ahead": ahead.into_iter().map(|(_, row)| row).collect::<Vec<Value>>(),
        "too_little": too_little,
    })
}

/// The answer for the environments `envs`, of every service or of `service`
/// alone.
async fn behaviour_of(
    state: &ApiState,
    envs: Vec<String>,
    service: Option<String>,
    now: i64,
) -> Result<Value, ApiError> {
    let read = move |reader: &Reader| {
        let until = now / HOUR_NS * HOUR_NS;
        let since = until - HOURS_READ * HOUR_NS;
        let hours = reader.series_hours(&envs, since, until);
        let runs = reader.run_times(&envs, since, now);
        let slos = reader.current_slos().map_err(|e| e.to_string())?;
        let active = slos
            .into_iter()
            .filter(|slo| slo.status == SloStatus::Active)
            .map(|slo| slo.definition)
            .collect();
        Ok(Read {
            hours: hours.map_err(|e| e.to_string())?,
            runs: runs.map_err(|e| e.to_string())?,
            slos: active,
        })
    };
    let build = move |mut read: Read| {
        if let Some(service) = service {
            read.hours.retain(|hour| hour.service == service);
        }
        Ok(answer(read.hours, &read.runs, &read.slos, now))
    };
    read_then_build(&state.db_path, read, build).await
}

/// `GET /api/odd-behaviour`: see the module docs.
pub(crate) async fn behaviour(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<BehaviourQuery>,
) -> Result<Json<Value>, ApiError> {
    let envs = envs_for(&principal, query.environment)?;
    Ok(Json(behaviour_of(&state, envs, None, now_ns()).await?))
}
