//! The SLIs the lake proposes, for `tumult slo suggest` and
//! `GET /api/slo/suggest`: the traffic of the entry operations of each
//! service in a window, counted per UTC day, then proposed by
//! [`propose_slis`]. A service and environment whose request histogram
//! `http.server.request.duration` has points with a route is read from
//! them; any other from its entry spans. Nothing is written.
//!
//! The lake counts as it counts the days of an SLO: an entry span is of
//! kind `Server` or `Consumer`, else on a day without those a root span;
//! the operation is the `http.route`, else the span name. So the counts of
//! a proposal are the counts its SLO gets once it is saved. The root of a
//! Tumult run, which names its experiment, is a run and not the traffic of
//! a service: it is never proposed.

use std::collections::{BTreeMap, BTreeSet};

use duckdb::types::Value;
use duckdb::{params_from_iter, Connection};
use tumult_core::slo::{
    propose_slis, EventSource, OperationTraffic, ProposedSli, TrafficDay, HTTP_SERVER_DURATION,
    SERVER_ERROR_STATUS, SPAN_THRESHOLDS_MS,
};

use crate::error::StoreError;
use crate::sql;
use crate::Reader;

/// The service, the environment and the operation of a count.
type OperationKey = (String, Option<String>, String);

impl Reader {
    /// The SLIs the telemetry from `from_ns` up to `to_ns` proposes, of
    /// `service` when given, and in `envs` when any.
    ///
    /// # Errors
    /// Returns an error if the telemetry cannot be read, a count is below 0,
    /// or a proposal is no valid SLO.
    pub fn suggest_slis(
        &self,
        from_ns: i64,
        to_ns: i64,
        service: Option<&str>,
        envs: &[String],
    ) -> Result<Vec<ProposedSli>, StoreError> {
        let window = (from_ns, to_ns);
        let histograms = histogram_traffic(&self.conn, window, service, envs)?;
        let measured: BTreeSet<(&str, Option<&str>)> = histograms
            .iter()
            .map(|t| (t.service.as_str(), t.environment.as_deref()))
            .collect();
        let mut traffic: Vec<OperationTraffic> = span_traffic(&self.conn, window, service, envs)?
            .into_iter()
            .filter(|t| !measured.contains(&(t.service.as_str(), t.environment.as_deref())))
            .collect();
        traffic.extend(histograms);
        propose_slis(&traffic).map_err(|e| StoreError::Internal(format!("proposed SLI: {e}")))
    }
}

/// A count of the lake as a count of events: never below 0.
fn events(what: &str, count: i64) -> Result<u64, StoreError> {
    u64::try_from(count).map_err(|_| StoreError::Internal(format!("{what} {count} is below 0")))
}

/// One row of the span counts, as the lake gives it.
struct SpanCount {
    key: OperationKey,
    day: i64,
    valid: i64,
    available: i64,
    with_http_status: i64,
    within: Vec<i64>,
}

/// The traffic of the entry spans of each operation, a day at a time.
fn span_traffic(
    conn: &Connection,
    window: (i64, i64),
    service: Option<&str>,
    envs: &[String],
) -> Result<Vec<OperationTraffic>, StoreError> {
    let statement = sql::slo_suggest::span_traffic(window, service, envs);
    let mut stmt = conn.prepare(&statement.sql)?;
    let rows = stmt.query_map(params_from_iter(statement.binds.params()), |row| {
        let within = (0..SPAN_THRESHOLDS_MS.len())
            .map(|n| row.get(7 + n))
            .collect::<Result<_, _>>()?;
        Ok(SpanCount {
            key: (row.get(0)?, row.get(1)?, row.get(2)?),
            day: row.get(3)?,
            valid: row.get(4)?,
            available: row.get(5)?,
            with_http_status: row.get(6)?,
            within,
        })
    })?;
    let mut traffic: Vec<OperationTraffic> = Vec::new();
    for row in rows {
        let row = row?;
        let valid = events("valid", row.valid)?;
        let within = SPAN_THRESHOLDS_MS
            .iter()
            .zip(&row.within)
            .map(|(ms, count)| Ok((*ms, events("fast", *count)?)))
            .collect::<Result<_, StoreError>>()?;
        let day = TrafficDay {
            day: row.day,
            events: valid,
            available: events("available", row.available)?,
            timed: valid,
            within,
        };
        add_day(&mut traffic, row.key, row.with_http_status > 0, day);
    }
    Ok(traffic)
}

/// Add `day` to the traffic of `key`, the last one of `traffic` when the
/// rows come in the order of their keys.
fn add_day(
    traffic: &mut Vec<OperationTraffic>,
    (service, environment, operation): OperationKey,
    has_http_status: bool,
    day: TrafficDay,
) {
    let same = |t: &&mut OperationTraffic| {
        t.service == service && t.environment == environment && t.operation == operation
    };
    if let Some(last) = traffic.last_mut().filter(same) {
        last.has_http_status |= has_http_status;
        last.days.push(day);
        return;
    }
    traffic.push(OperationTraffic {
        service,
        environment,
        operation,
        source: EventSource::Spans,
        has_http_status,
        days: vec![day],
    });
}

/// One point of a request histogram. The bounds are in seconds.
struct Point {
    http_status: Option<i64>,
    count: u64,
    bucket_counts: Vec<u64>,
    bounds_s: Vec<f64>,
}

impl Point {
    /// Whether the requests of the point failed: an HTTP status of 500 or
    /// more.
    fn failed(&self) -> bool {
        self.http_status
            .is_some_and(|status| status >= i64::from(SERVER_ERROR_STATUS))
    }

    /// The requests of the buckets whose upper bound is at most `ms`, at
    /// most the count of the point.
    fn within(&self, ms: u32) -> u64 {
        let limit_s = f64::from(ms) / 1_000.0;
        let fast = self
            .bucket_counts
            .iter()
            .zip(&self.bounds_s)
            .filter(|(_, bound)| **bound <= limit_s)
            .fold(0_u64, |sum, (requests, _)| sum.saturating_add(*requests));
        fast.min(self.count)
    }
}

/// The lowest whole number of milliseconds at or above the bound `bound_s`
/// in seconds, so that a threshold of that many milliseconds keeps the
/// bucket; `None` for a bound that is no time above 0 or is too large.
fn bound_ms(bound_s: f64) -> Option<u32> {
    if !(bound_s.is_finite() && bound_s > 0.0) {
        return None;
    }
    let rounded = (bound_s * 1_000.0).round();
    let ms = if bound_s <= rounded / 1_000.0 {
        rounded
    } else {
        rounded + 1.0
    };
    if ms > f64::from(u32::MAX) {
        return None;
    }
    // A whole number from 0 to u32::MAX: the cast keeps it.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((ms as u32).max(1))
}

/// The traffic of the request histogram of each operation, a day at a
/// time.
fn histogram_traffic(
    conn: &Connection,
    window: (i64, i64),
    service: Option<&str>,
    envs: &[String],
) -> Result<Vec<OperationTraffic>, StoreError> {
    let mut points: BTreeMap<OperationKey, BTreeMap<i64, Vec<Point>>> = BTreeMap::new();
    let statement = sql::slo_suggest::histogram_points(HTTP_SERVER_DURATION, window, service, envs);
    let mut stmt = conn.prepare(&statement.sql)?;
    let rows = stmt.query_map(params_from_iter(statement.binds.params()), |row| {
        Ok((
            (row.get(0)?, row.get(1)?, row.get(2)?),
            row.get::<_, i64>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, u64>(5)?,
            row.get::<_, Value>(6)?,
            row.get::<_, Value>(7)?,
        ))
    })?;
    for row in rows {
        let (key, day, http_status, count, buckets, bounds) = row?;
        let point = Point {
            http_status,
            count,
            bucket_counts: bucket_counts(buckets)?,
            bounds_s: bounds_s(bounds)?,
        };
        points
            .entry(key)
            .or_default()
            .entry(day)
            .or_default()
            .push(point);
    }
    Ok(points
        .into_iter()
        .map(
            |((service, environment, operation), days)| OperationTraffic {
                service,
                environment,
                operation,
                source: EventSource::Metric {
                    name: HTTP_SERVER_DURATION.to_string(),
                },
                has_http_status: days.values().flatten().any(|p| p.http_status.is_some()),
                days: days
                    .into_iter()
                    .map(|(day, points)| day_of(day, &points))
                    .collect(),
            },
        )
        .collect())
}

/// The events of the points of one day. A point without buckets says
/// nothing of the time, so its requests are not timed.
fn day_of(day: i64, points: &[Point]) -> TrafficDay {
    let timed: Vec<&Point> = points
        .iter()
        .filter(|p| !p.bucket_counts.is_empty())
        .collect();
    let thresholds: BTreeSet<u32> = timed
        .iter()
        .flat_map(|p| p.bounds_s.iter().filter_map(|b| bound_ms(*b)))
        .collect();
    TrafficDay {
        day,
        events: points.iter().map(|p| p.count).sum(),
        available: points.iter().filter(|p| !p.failed()).map(|p| p.count).sum(),
        timed: timed.iter().map(|p| p.count).sum(),
        within: thresholds
            .into_iter()
            .map(|ms| (ms, timed.iter().map(|p| p.within(ms)).sum()))
            .collect(),
    }
}

/// The items of a list column; none for a NULL.
fn items(what: &str, value: Value) -> Result<Vec<Value>, StoreError> {
    match value {
        Value::List(items) => Ok(items),
        Value::Null => Ok(Vec::new()),
        other => Err(StoreError::Internal(format!(
            "a histogram point holds {what} {other:?}, not a list"
        ))),
    }
}

fn bucket_counts(value: Value) -> Result<Vec<u64>, StoreError> {
    items("bucket counts", value)?
        .into_iter()
        .map(|item| match item {
            Value::BigInt(count) => events("a bucket count", count),
            other => Err(StoreError::Internal(format!("a bucket count is {other:?}"))),
        })
        .collect()
}

fn bounds_s(value: Value) -> Result<Vec<f64>, StoreError> {
    items("bucket bounds", value)?
        .into_iter()
        .map(|item| match item {
            Value::Double(bound) => Ok(bound),
            other => Err(StoreError::Internal(format!("a bucket bound is {other:?}"))),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::bound_ms;

    #[test]
    fn a_bucket_bound_is_the_lowest_whole_millisecond_that_keeps_the_bucket() {
        assert_eq!(bound_ms(0.25), Some(250));
        // 0.075 times 1,000 is a hair above 75 in floating point.
        assert_eq!(bound_ms(0.075), Some(75));
        assert_eq!(bound_ms(0.0012), Some(2));
        assert_eq!(bound_ms(0.0004), Some(1));
        assert_eq!(bound_ms(4_294_967.295), Some(u32::MAX));
    }

    #[test]
    fn a_bound_that_is_no_time_above_0_or_too_large_gives_no_threshold() {
        for bound in [0.0, -0.5, f64::NAN, f64::INFINITY, 4_294_967.296] {
            assert_eq!(bound_ms(bound), None, "{bound}");
        }
    }
}
