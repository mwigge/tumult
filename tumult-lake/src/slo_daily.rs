//! The days of an SLO (`slo_daily`, schema v29): how many events of a UTC
//! day were valid, and how many of those were good.
//!
//! The lake counts a day from the telemetry of the service: its entry
//! spans, or the points of its request-duration histogram. An entry span is
//! a span of kind `Server` or `Consumer`; on a day when the service sent
//! neither, its root spans stand in for them. The operation of a span is
//! its `http.route`, else its name. A day is stored once for each version
//! of an SLO and environment. A later count of the same day takes its place
//! only when it holds more valid events: telemetry that came late enters
//! the SLO, and a day never loses the events it counted when its spans are
//! gone.

use std::collections::BTreeMap;
use std::time::Duration;

use duckdb::types::Value;
use duckdb::{params, params_from_iter, Connection};
use tumult_core::slo::{
    evaluate, window_advice, CountSeries, EventCounts, EventSource, HistogramPoint, SloDefinition,
    TestAdvice, WINDOW_DAYS_MAX,
};

use crate::error::StoreError;
use crate::sql;
use crate::store::with_tx;
use crate::{Reader, SloStatus, StoredSlo, Writer};

/// Nanoseconds in a day.
const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// A day is counted this long after it ends, so the spans that exporters
/// still held at midnight are in.
pub const DAY_SETTLE: Duration = Duration::from_secs(600);

/// The last UTC day, as days since the Unix epoch, that is complete at
/// `now_ns`: it ended at least [`DAY_SETTLE`] ago. A day counted before then
/// would be kept without the spans that came late.
#[must_use]
pub fn last_complete_day(now_ns: i64) -> i64 {
    let settle_ns = i64::try_from(DAY_SETTLE.as_nanos()).unwrap_or(i64::MAX);
    now_ns.saturating_sub(settle_ns).div_euclid(DAY_NS) - 1
}

/// The events of one UTC day of an SLO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SloDay {
    /// Days since the Unix epoch.
    pub day: i64,
    pub counts: EventCounts,
}

/// Whose days: a version of an SLO, in the environment it names, or in
/// every environment when it names none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SloDayKey {
    pub slo_id: String,
    pub version: i64,
    pub environment: Option<String>,
}

impl SloDayKey {
    /// The days of the stored version `stored`.
    #[must_use]
    pub fn of(stored: &StoredSlo) -> Self {
        Self {
            slo_id: stored.definition.id().to_string(),
            version: stored.version,
            environment: stored.definition.environment().map(str::to_string),
        }
    }

    /// The SLO version, as an error names it.
    fn owner(&self) -> String {
        format!("SLO {} version {}", self.slo_id, self.version)
    }
}

fn refused(owner: &str, why: &str) -> StoreError {
    StoreError::Internal(format!("{owner}: {why}"))
}

/// A count of the lake as a count of events: never below 0.
fn whole(owner: &str, what: &str, count: i64) -> Result<u64, StoreError> {
    u64::try_from(count).map_err(|_| refused(owner, &format!("{what} {count} is below 0")))
}

/// A count of events as a count of the lake.
fn kept(owner: &str, count: u64) -> Result<i64, StoreError> {
    i64::try_from(count)
        .map_err(|_| refused(owner, &format!("{count} events are too many to keep")))
}

/// The counts of a day: good events at most as many as valid ones.
fn day_of(owner: &str, day: i64, good: i64, valid: i64) -> Result<SloDay, StoreError> {
    let counts = EventCounts::new(whole(owner, "good", good)?, whole(owner, "valid", valid)?)
        .ok_or_else(|| {
            refused(
                owner,
                &format!("day {day} holds {good} good of {valid} valid"),
            )
        })?;
    Ok(SloDay { day, counts })
}

impl Writer {
    /// Keep each day of `days` for `key`, counted at `computed_at_ns`, and
    /// return how many days it wrote: a day the lake does not hold yet, or
    /// holds with fewer valid events. A day the lake holds with as many
    /// valid events or more keeps its counts.
    ///
    /// # Errors
    /// Returns an error if a count is too large to keep or a statement
    /// fails (the transaction is rolled back).
    pub fn store_slo_days(
        &self,
        key: &SloDayKey,
        days: &[SloDay],
        computed_at_ns: i64,
    ) -> Result<usize, StoreError> {
        let owner = key.owner();
        with_tx(&self.conn, || {
            let mut raise = self.conn.prepare(sql::slo::RAISE_DAY)?;
            let mut insert = self.conn.prepare(sql::slo::INSERT_DAY)?;
            let mut written = 0;
            for day in days {
                let good = kept(&owner, day.counts.good())?;
                let valid = kept(&owner, day.counts.valid())?;
                let row = params![
                    key.slo_id,
                    key.version,
                    day.day,
                    key.environment,
                    good,
                    valid,
                    computed_at_ns,
                ];
                written += raise.execute(row)?;
                written += insert.execute(row)?;
            }
            Ok(written)
        })
    }
}

impl Reader {
    /// The days of `key` from `from_day` to `to_day`, both in, oldest
    /// first. A day the lake does not hold is not in the list.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read, or a day holds more
    /// good than valid events.
    pub fn slo_days(
        &self,
        key: &SloDayKey,
        from_day: i64,
        to_day: i64,
    ) -> Result<Vec<SloDay>, StoreError> {
        let owner = key.owner();
        let mut stmt = self.conn.prepare(sql::slo::DAYS)?;
        let rows = stmt.query_map(
            params![key.slo_id, key.version, key.environment, from_day, to_day],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        rows.map(|row| {
            let (day, good, valid) = row?;
            day_of(&owner, day, good, valid)
        })
        .collect()
    }

    /// Count the events of `slo` on each day from `from_day` to `to_day`,
    /// both in, from the telemetry of its service: one entry for each day,
    /// a day without events as none of none. At most the days of the
    /// longest window ([`WINDOW_DAYS_MAX`]) are counted in one call.
    ///
    /// # Errors
    /// Returns an error if the days are more than the longest window, or
    /// the telemetry cannot be read.
    pub fn count_slo_days(
        &self,
        slo: &SloDefinition,
        from_day: i64,
        to_day: i64,
    ) -> Result<Vec<SloDay>, StoreError> {
        let asked = to_day.saturating_sub(from_day).saturating_add(1);
        if asked > i64::from(WINDOW_DAYS_MAX) {
            return Err(refused(
                &format!("SLO {}", slo.id()),
                &format!(
                    "{asked} days are more than the {WINDOW_DAYS_MAX} days of the longest window"
                ),
            ));
        }
        let mut days: BTreeMap<i64, EventCounts> = (from_day..=to_day)
            .map(|day| (day, EventCounts::default()))
            .collect();
        let window = (
            from_day.saturating_mul(DAY_NS),
            to_day.saturating_add(1).saturating_mul(DAY_NS),
        );
        let found = match slo.sli().source() {
            EventSource::Spans => span_days(&self.conn, slo, window)?,
            EventSource::Metric { name } => histogram_days(&self.conn, slo, name, window)?,
        };
        for (day, counts) in found {
            if let Some(sum) = days.get_mut(&day) {
                *sum = sum.plus(counts);
            }
        }
        Ok(days
            .into_iter()
            .map(|(day, counts)| SloDay { day, counts })
            .collect())
    }

    /// How the newest version of the SLO `slo_id` stands at `now_ns`, for
    /// a run that names it. `None` when the lake keeps no SLO of that id. A
    /// retired SLO is no longer in use, so it has no advice.
    ///
    /// # Errors
    /// Returns an error if the SLO or its days cannot be read.
    pub fn slo_now(&self, slo_id: &str, now_ns: i64) -> Result<Option<SloNow>, StoreError> {
        let Some(stored) = self.slo_versions(slo_id)?.pop() else {
            return Ok(None);
        };
        if stored.status == SloStatus::Retired {
            return Ok(Some(SloNow {
                stored,
                advice: None,
            }));
        }
        let last = last_complete_day(now_ns);
        let first = last - i64::from(stored.definition.window_days()) + 1;
        let days = self.slo_days(&SloDayKey::of(&stored), first, last)?;
        let series = CountSeries::daily(days.iter().map(|day| (day.day, day.counts)));
        let found = evaluate(
            &stored.definition,
            &series,
            last.saturating_add(1).saturating_mul(DAY_NS),
        );
        let advice = window_advice(&found, &stored.definition.policy());
        Ok(Some(SloNow { stored, advice }))
    }

    /// The test advice of each SLO of `slo_ids` at `now_ns`, for the record
    /// of a run that names them: the advice by SLO id, and for each SLO
    /// without one, why. A run is never refused for it.
    #[must_use]
    pub fn advice_at_start<'a>(
        &self,
        slo_ids: impl IntoIterator<Item = &'a str>,
        now_ns: i64,
    ) -> AdviceAtStart {
        let mut found = AdviceAtStart::default();
        for slo_id in slo_ids {
            let why = match self.slo_now(slo_id, now_ns) {
                Ok(Some(SloNow {
                    advice: Some(advice),
                    ..
                })) => {
                    found.advice.insert(slo_id.to_string(), advice);
                    continue;
                }
                Ok(Some(now)) if now.stored.status == SloStatus::Retired => RETIRED.to_string(),
                Ok(Some(_)) => NO_EVENTS.to_string(),
                Ok(None) => NOT_KEPT.to_string(),
                Err(error) => format!("the lake cannot be read: {error}"),
            };
            found.missing.push((slo_id.to_string(), why));
        }
        found
    }
}

/// Why an SLO has no advice: its window holds no event.
const NO_EVENTS: &str = "its window holds no event yet, so its error budget cannot be read";

/// Why an SLO has no advice: it is no longer in use.
const RETIRED: &str = "the SLO is retired, so it gives no test advice";

/// Why an SLO has no advice: the lake does not keep it.
const NOT_KEPT: &str = "the lake keeps no SLO of that id";

/// The test advice of the SLOs a run names, at its start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AdviceAtStart {
    /// The advice of each SLO that has one, by SLO id.
    pub advice: BTreeMap<String, TestAdvice>,
    /// Each SLO without advice, and why, in the order asked.
    pub missing: Vec<(String, String)>,
}

/// How the newest version of an SLO stands now: its test advice, read from
/// the days of its window as the SLO page reads them. The window is the
/// `window_days` days that end with the last complete UTC day.
#[derive(Debug, Clone, PartialEq)]
pub struct SloNow {
    /// The newest version of the SLO.
    pub stored: StoredSlo,
    /// The advice of its window, by the policy of the SLO. `None` when the
    /// window holds no event, so its budget cannot be read, and when the
    /// SLO is retired.
    pub advice: Option<TestAdvice>,
}

/// The good and the valid entry spans of `slo` on each day of `window`,
/// from and to in nanoseconds.
fn span_days(
    conn: &Connection,
    slo: &SloDefinition,
    window: (i64, i64),
) -> Result<Vec<(i64, EventCounts)>, StoreError> {
    let sli = slo.sli();
    let statement = sql::slo::span_days(
        slo.service(),
        slo.environment(),
        sli.operations(),
        window,
        sli.good(),
    );
    let owner = format!("SLO {}", slo.id());
    let mut stmt = conn.prepare(&statement.sql)?;
    let rows = stmt.query_map(params_from_iter(statement.binds.params()), |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    rows.map(|row| {
        let (day, good, valid) = row?;
        let counted = day_of(&owner, day, good, valid)?;
        Ok((counted.day, counted.counts))
    })
    .collect()
}

/// The good and the valid requests of the histogram `metric` of `slo` on
/// each day of `window`, one entry for each point.
fn histogram_days(
    conn: &Connection,
    slo: &SloDefinition,
    metric: &str,
    window: (i64, i64),
) -> Result<Vec<(i64, EventCounts)>, StoreError> {
    let statement = sql::slo::histogram_points(
        metric,
        slo.service(),
        slo.environment(),
        slo.sli().operations(),
        window,
    );
    let owner = format!("SLO {}", slo.id());
    let mut stmt = conn.prepare(&statement.sql)?;
    let rows = stmt.query_map(params_from_iter(statement.binds.params()), |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, u64>(2)?,
            row.get::<_, Value>(3)?,
            row.get::<_, Value>(4)?,
        ))
    })?;
    rows.map(|row| {
        let (day, http_status, count, buckets, bounds) = row?;
        let point = HistogramPoint {
            http_status,
            count,
            bucket_counts: bucket_counts(&owner, buckets)?,
            bounds_s: bounds_s(&owner, bounds)?,
        };
        Ok((day, point.counts(slo.sli().good())))
    })
    .collect()
}

/// The items of a list column; none for a NULL.
fn items(owner: &str, value: Value) -> Result<Vec<Value>, StoreError> {
    match value {
        Value::List(items) => Ok(items),
        Value::Null => Ok(Vec::new()),
        other => Err(refused(
            owner,
            &format!("a histogram point holds {other:?}, not a list"),
        )),
    }
}

fn bucket_counts(owner: &str, value: Value) -> Result<Vec<u64>, StoreError> {
    items(owner, value)?
        .into_iter()
        .map(|item| match item {
            Value::BigInt(count) => whole(owner, "a bucket count", count),
            other => Err(refused(owner, &format!("a bucket count is {other:?}"))),
        })
        .collect()
}

fn bounds_s(owner: &str, value: Value) -> Result<Vec<f64>, StoreError> {
    items(owner, value)?
        .into_iter()
        .map(|item| match item {
            Value::Double(bound) => Ok(bound),
            other => Err(refused(owner, &format!("a bucket bound is {other:?}"))),
        })
        .collect()
}
