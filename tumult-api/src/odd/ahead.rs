//! The next seven days of a series, and whether they reach a limit.
//!
//! The forecast is the one of `tumult-forecast`, as it is, on the busiest or
//! slowest hour of each day: a limit is reached by the worst hour, not by
//! the mean of a day. It is made only from 21 whole days or more, and it
//! always comes with its range.

use tumult_forecast::holt_winters::Seasonality;
use tumult_forecast::{Forecast, ForecastError, ForecastProvider, ForecastRequest, HoltWinters};

use super::rhythm::{Hours, DAY};

/// The days before today that a forecast is made from, and how many of them
/// must be whole.
const DAYS_BEFORE: i64 = 28;
pub(super) const DAYS_NEEDED: usize = 21;

/// The days ahead.
pub(super) const DAYS_AHEAD: usize = 7;

/// A weekend is not like the other days.
const DAYS_OF_A_WEEK: usize = 7;

/// The hours that a whole day has at least.
const HOURS_OF_A_DAY: usize = 20;

/// One day ahead: the value that is expected, and the range that holds 8 of
/// 10.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DayAhead {
    /// The day, counted from 1970.
    pub(super) day: i64,
    pub(super) low: f64,
    pub(super) middle: f64,
    pub(super) high: f64,
}

/// What the days ahead say of a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// The last whole day was past it.
    Past,
    /// The expected value reaches it on this day.
    Expected { day: i64 },
    /// Only the upper end of the range reaches it, first on this day.
    Possible { day: i64 },
    /// The whole range stays under it.
    No,
}

/// The days ahead of a series.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ahead {
    /// The worst hour of the last whole day.
    pub(super) last: f64,
    pub(super) days: Vec<DayAhead>,
    pub(super) model: String,
}

/// The worst hour of each of the days before `today`, `NaN` for a day that
/// is not whole. An hour in which a run tested the service does not count.
fn worst_hours(hours: &Hours, today: i64) -> Vec<f64> {
    (today - DAYS_BEFORE..today)
        .map(|day| {
            let of_the_day: Vec<f64> = hours
                .values
                .range(day * DAY..(day + 1) * DAY)
                .filter(|(hour, _)| !hours.tested.contains(hour))
                .map(|(_, value)| *value)
                .collect();
            if of_the_day.len() < HOURS_OF_A_DAY {
                return f64::NAN;
            }
            of_the_day.into_iter().fold(f64::MIN, f64::max)
        })
        .collect()
}

/// The seven days from `today` on, or `None` when fewer than 21 of the 28
/// days before are whole or yesterday is not one of them.
///
/// # Errors
/// Returns the error of the forecast.
pub(super) fn ahead(hours: &Hours, today: i64) -> Result<Option<Ahead>, ForecastError> {
    let mut worst = worst_hours(hours, today);
    // The days before the series began are no gap in it.
    let began = worst.iter().position(|value| value.is_finite());
    worst.drain(..began.unwrap_or(0));
    let whole = worst.iter().filter(|value| value.is_finite()).count();
    let last = worst.last().copied().filter(|value| value.is_finite());
    let (Some(last), true) = (last, whole >= DAYS_NEEDED) else {
        return Ok(None);
    };
    let model = HoltWinters::new().with_seasonality(Seasonality::Period(DAYS_OF_A_WEEK));
    let forecast = model.forecast(&ForecastRequest::new(&worst, DAYS_AHEAD))?;
    Ok(Some(Ahead {
        last,
        days: days_of(&forecast, today),
        model: forecast.provenance.model,
    }))
}

/// The days of `forecast`, none of them below 0: no series here can be.
fn days_of(forecast: &Forecast, today: i64) -> Vec<DayAhead> {
    let rows = forecast.quantiles.iter().zip(today..);
    rows.map(|(row, day)| DayAhead {
        day,
        low: row[0].max(0.0),
        middle: row[1].max(0.0),
        high: row[2].max(0.0),
    })
    .collect()
}

impl Ahead {
    /// Whether and when the series reaches `limit`.
    pub(super) fn reach(&self, limit: f64) -> Reach {
        if self.last > limit {
            return Reach::Past;
        }
        let first = |at_least: fn(&DayAhead) -> f64| {
            let mut days = self.days.iter();
            days.find(|day| at_least(day) > limit).map(|day| day.day)
        };
        if let Some(day) = first(|day| day.middle) {
            return Reach::Expected { day };
        }
        first(|day| day.high).map_or(Reach::No, |day| Reach::Possible { day })
    }
}
