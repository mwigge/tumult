//! How an SLO stands, from counts of its good and valid events.
//!
//! The data:
//!
//! | Shape | What it holds |
//! |---|---|
//! | [`EventCounts`] | The good and the valid events of an SLI. Good events are never more than valid ones |
//! | [`Slice`] | The counts from one start for one step: a day of the lake, or one event of a run |
//! | [`CountSeries`] | The slices of an SLO and their step: a day, or no length for single events |
//! | [`SloEvaluation`] | What the counts of the window say against the SLO |
//!
//! The sums, over the valid events of a window:
//!
//! - attainment: good / valid.
//! - error budget: (1 - target) x valid, the bad events the target allows.
//! - budget left: 1 - bad / error budget, from 1 (none spent) down to 0
//!   (all spent). A budget spent more than once is 0, never less.
//! - burn rate: (bad / valid) / (1 - target). At 1 the budget lasts exactly
//!   one window.
//! - burn rate of the last day: the burn rate of the last whole day of
//!   daily counts, or of the day up to the end for single events. The test
//!   advice reads it, as the recent rate.
//! - an alert fires when the burn rate of its long window and that of its
//!   short window are both at least its burn rate.
//!
//! A window with no valid event has no attainment, no budget and no
//! verdict: it is never a met SLO.

// Event counts are far below 2^53 in practice; above it a share is still
// a share, only less precise.
#![allow(clippy::cast_precision_loss)]

use std::time::Duration;

use super::{BurnRateAlert, SloDefinition};

/// Nanoseconds in a day.
const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// A day, the window of the recent burn rate.
const DAY: Duration = Duration::from_secs(86_400);

/// The good and the valid events of an SLI over some time. Good events are
/// never more than valid ones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventCounts {
    good: u64,
    valid: u64,
}

impl EventCounts {
    /// `good` of `valid` events; `None` when `good` is more than `valid`.
    #[must_use]
    pub fn new(good: u64, valid: u64) -> Option<Self> {
        (good <= valid).then_some(Self { good, valid })
    }

    /// `good` of `valid` events, with `good` cut down to `valid`.
    pub(super) fn at_most(good: u64, valid: u64) -> Self {
        Self {
            good: good.min(valid),
            valid,
        }
    }

    #[must_use]
    pub fn good(self) -> u64 {
        self.good
    }

    #[must_use]
    pub fn valid(self) -> u64 {
        self.valid
    }

    /// The valid events that were not good.
    #[must_use]
    pub fn bad(self) -> u64 {
        self.valid - self.good
    }

    /// Both counts added, each at most `u64::MAX`.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            good: self.good.saturating_add(other.good),
            valid: self.valid.saturating_add(other.valid),
        }
    }
}

/// The counts from `start_ns` for one step of a [`CountSeries`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    /// In nanoseconds since the Unix epoch.
    pub start_ns: i64,
    pub counts: EventCounts,
}

/// Counts of an SLO over time. Each slice holds the events from its start
/// for one step: a whole UTC day, or no length for single events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountSeries {
    step_ns: i64,
    slices: Vec<Slice>,
}

/// The counts of a window and how much of it they cover.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Window {
    pub counts: EventCounts,
    /// The days with counts, or, for single events, the time from the
    /// first event to the end.
    pub covered: Duration,
}

impl CountSeries {
    /// The counts of whole UTC days, each named by its number of days since
    /// the Unix epoch, as the lake keeps them.
    #[must_use]
    pub fn daily(days: impl IntoIterator<Item = (i64, EventCounts)>) -> Self {
        let slices = days
            .into_iter()
            .map(|(day, counts)| Slice {
                start_ns: day.saturating_mul(DAY_NS),
                counts,
            })
            .collect();
        Self {
            step_ns: DAY_NS,
            slices,
        }
    }

    /// Single events, each at its time: the samples of a run.
    #[must_use]
    pub fn events(events: impl IntoIterator<Item = Slice>) -> Self {
        Self {
            step_ns: 0,
            slices: events.into_iter().collect(),
        }
    }

    /// The slices, in the order they were given.
    pub(super) fn slices(&self) -> &[Slice] {
        &self.slices
    }

    /// The length of each slice: a day, or none for single events.
    #[must_use]
    pub fn step(&self) -> Duration {
        Duration::from_nanos(self.step_ns.unsigned_abs())
    }

    /// The counts of the window of `length` that ends at `end_ns`: the
    /// slices that lie wholly inside it, both ends in. `None` when the
    /// window is shorter than one step: whole days cannot tell an hour.
    #[must_use]
    pub fn window(&self, end_ns: i64, length: Duration) -> Option<Window> {
        let length_ns = i64::try_from(length.as_nanos()).unwrap_or(i64::MAX);
        if length_ns < self.step_ns {
            return None;
        }
        let from_ns = end_ns.saturating_sub(length_ns);
        let inside = self.slices.iter().filter(|slice| {
            slice.start_ns >= from_ns && slice.start_ns.saturating_add(self.step_ns) <= end_ns
        });
        let mut window = Window::default();
        let mut slices: u32 = 0;
        let mut first_ns = end_ns;
        for slice in inside {
            window.counts = window.counts.plus(slice.counts);
            slices = slices.saturating_add(1);
            first_ns = first_ns.min(slice.start_ns);
        }
        window.covered = if self.step_ns > 0 {
            self.step() * slices
        } else {
            Duration::from_nanos(end_ns.abs_diff(first_ns))
        };
        Some(window)
    }
}

/// How fast a window spent the error budget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Burn {
    /// How many times as fast as the target allows.
    Rate(f64),
    /// The window holds no valid event, so it spent nothing.
    NoEvents,
    /// The window is shorter than one step of the counts, so they cannot
    /// tell its events: whole days cannot tell an hour.
    TooShort,
}

/// A burn-rate alert of the SLO, read on the counts.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertReading {
    pub name: String,
    /// The burn rate at which the alert fires.
    pub burn_rate: f64,
    pub long_window: Duration,
    pub short_window: Duration,
    /// The burn of the long window.
    pub long: Burn,
    /// The burn of the short window.
    pub short: Burn,
    /// Whether the alert fires: both windows burn at its rate or faster.
    /// `Some(false)` when either window burns slower or holds no event,
    /// also when the other cannot be read. `None` when a window cannot be
    /// read and no window settles it: on daily counts, a long window that
    /// burns at the rate with a short window under a day.
    pub firing: Option<bool>,
}

/// What the counts of the SLO window say against the SLO.
#[derive(Debug, Clone, PartialEq)]
pub struct SloEvaluation {
    /// The events of the window: the last `window_days` days up to the end.
    pub counts: EventCounts,
    /// How much of the window the counts cover. Less than the window when
    /// the data is shorter than it.
    pub covered: Duration,
    /// Share of the valid events that were good, from 0 to 1.
    pub attainment: Option<f64>,
    /// Share of the error budget not spent, from 0 to 1.
    pub budget_left: Option<f64>,
    /// Whether the attainment reaches the target.
    pub met: Option<bool>,
    /// The burn rate of the whole window.
    pub burn: Burn,
    /// The burn rate of the last day: the last whole UTC day before the
    /// end for daily counts, or the day up to the end for single events.
    pub last_day_burn: Burn,
    /// Each alert of the SLO, in the order of its file.
    pub alerts: Vec<AlertReading>,
}

/// Share of the valid events of `counts` that were good; `None` without a
/// valid event.
#[must_use]
pub fn attainment(counts: EventCounts) -> Option<f64> {
    (counts.valid > 0).then(|| counts.good as f64 / counts.valid as f64)
}

/// Share of the error budget of `target` that `counts` leave, from 0 (all
/// spent, or more) to 1 (none spent); `None` without a valid event.
#[must_use]
pub fn budget_left(counts: EventCounts, target: f64) -> Option<f64> {
    let allowed = (1.0 - target) * counts.valid as f64;
    (counts.valid > 0).then(|| (1.0 - counts.bad() as f64 / allowed).clamp(0.0, 1.0))
}

/// How many times as fast as `target` allows `counts` spend the error
/// budget; `None` without a valid event.
#[must_use]
pub fn burn_rate(counts: EventCounts, target: f64) -> Option<f64> {
    (counts.valid > 0).then(|| counts.bad() as f64 / counts.valid as f64 / (1.0 - target))
}

/// The burn of a window that could be read, or [`Burn::TooShort`].
fn burn(window: Option<Window>, target: f64) -> Burn {
    let Some(window) = window else {
        return Burn::TooShort;
    };
    burn_rate(window.counts, target).map_or(Burn::NoEvents, Burn::Rate)
}

/// The burn of the last day of `series` before `end_ns`. Daily counts read
/// their last whole day, so an end inside a day reads the day before it.
fn last_day_burn(series: &CountSeries, end_ns: i64, target: f64) -> Burn {
    let end_ns = if series.step_ns > 0 {
        end_ns - end_ns.rem_euclid(series.step_ns)
    } else {
        end_ns
    };
    burn(series.window(end_ns, DAY), target)
}

/// Whether an alert with the rate `limit` fires on these two windows: both
/// burn at its rate or faster. One window that is known to burn slower, or
/// to hold no event, settles it; a window that cannot be read leaves it
/// open.
fn firing(long: Burn, short: Burn, limit: f64) -> Option<bool> {
    let fast = |burn: Burn| match burn {
        Burn::Rate(rate) => Some(rate >= limit),
        Burn::NoEvents => Some(false),
        Burn::TooShort => None,
    };
    match (fast(long), fast(short)) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

fn read_alert(
    alert: &BurnRateAlert,
    series: &CountSeries,
    end_ns: i64,
    target: f64,
) -> AlertReading {
    let long = burn(series.window(end_ns, alert.long()), target);
    let short = burn(series.window(end_ns, alert.short()), target);
    AlertReading {
        name: alert.name().to_string(),
        burn_rate: alert.burn_rate(),
        long_window: alert.long(),
        short_window: alert.short(),
        long,
        short,
        firing: firing(long, short, alert.burn_rate()),
    }
}

/// How `slo` stands on `series` at `end_ns`: its window is the
/// `window_days` days before the end, and each alert reads its own two
/// windows before it.
#[must_use]
pub fn evaluate(slo: &SloDefinition, series: &CountSeries, end_ns: i64) -> SloEvaluation {
    let target = slo.target();
    let length = Duration::from_secs(u64::from(slo.window_days()) * 86_400);
    // The window of an SLO is at least a day, as long as any step.
    let window = series.window(end_ns, length);
    let counts = window.unwrap_or_default().counts;
    let attained = attainment(counts);
    SloEvaluation {
        counts,
        covered: window.unwrap_or_default().covered,
        attainment: attained,
        budget_left: budget_left(counts, target),
        met: attained.map(|share| share >= target),
        burn: burn(window, target),
        last_day_burn: last_day_burn(series, end_ns, target),
        alerts: slo
            .alerting()
            .iter()
            .map(|alert| read_alert(alert, series, end_ns, target))
            .collect(),
    }
}
