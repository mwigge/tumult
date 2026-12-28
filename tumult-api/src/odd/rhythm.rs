//! Whether an hour of a series is like the same hour of the weeks before.
//!
//! The method is one a person can follow with a pen:
//!
//! 1. **Usual** is the median of the same hour of the same weekday in the
//!    four weeks before. At least three of the four must be there.
//! 2. **How far off** an hour is, is how many times it is above or below the
//!    usual, less one: twice as much and half as much are both 1.
//! 3. **Spread** is how far off a typical hour of the seven days before was:
//!    the median over those hours.
//! 4. An hour is odd when it is more than six spreads off and the hour
//!    next to it is too, on the same side, or when it is more than nine
//!    spreads off by itself.
//!
//! An hour in which a run of Tumult tested the service is judged like every
//! other one, and is never part of what is usual. The two limits come from
//! the measurement in `tests.rs`: one lower and the false alarms more than
//! double, one higher and a quarter of the faults that double a time is lost.

use std::collections::{BTreeMap, BTreeSet};

/// The hours of a day and of a week.
pub(super) const DAY: i64 = 24;
pub(super) const WEEK: i64 = 7 * DAY;

/// The weeks before an hour that say what is usual, and how many of them
/// must be there.
pub(super) const WEEKS: i64 = 4;
pub(super) const WEEKS_NEEDED: usize = 3;

/// The hours a series must have before one can be judged.
pub(super) const HOURS_NEEDED: i64 = 3 * WEEK;

/// Of the hours of the week before, how many must have a usual value to say
/// how large the spread is: half of them.
const HOURS_FOR_A_SPREAD: usize = 84;

/// Of the weeks before one of those hours, how many must be there.
const WEEKS_FOR_A_SPREAD: usize = 2;

/// The spreads that an hour is off to be odd with the hour next to it, and
/// by itself.
pub(super) const LIMIT_IN_A_ROW: f64 = 6.0;
pub(super) const LIMIT_ALONE: f64 = 9.0;

/// The smallest spread: a series that is nearly the same every week would
/// be odd at once.
const LEAST_SPREAD: f64 = 0.03;

/// The values of one series by hour, counted from 1970.
#[derive(Debug, Clone, Default)]
pub(super) struct Hours {
    pub(super) values: BTreeMap<i64, f64>,
    /// The hours in which a run of Tumult tested the service.
    pub(super) tested: BTreeSet<i64>,
}

/// Which way a series is odd when it leaves the usual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Watch {
    /// More is odd, less is not: an answer that comes sooner harms nobody.
    Above,
    /// More and less are both odd, as with traffic.
    Both,
}

/// Hours in a row that are not like the usual.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Odd {
    /// The first and the last of them.
    pub(super) from: i64,
    pub(super) to: i64,
    /// More than usual, not less.
    pub(super) above: bool,
    /// The hour that is farthest off: its value, the usual one and the
    /// spread, as a share of the usual.
    pub(super) value: f64,
    pub(super) usual: f64,
    pub(super) spread: f64,
}

/// What a look at the hours of a series found.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Look {
    /// No hour could be judged: how many hours there are, and how many are
    /// missing at least.
    TooLittle { have: i64, missing: i64 },
    /// How many hours were judged, how many not, and the odd ones.
    Looked {
        judged: usize,
        not_judged: usize,
        odd: Vec<Odd>,
    },
}

/// One judged hour.
#[derive(Debug, Clone, Copy)]
struct Judged {
    hour: i64,
    value: f64,
    usual: f64,
    spread: f64,
    /// How many spreads it is off.
    off: f64,
}

/// Look at the hours `from..=to` of `hours`.
pub(super) fn look(hours: &Hours, watch: Watch, from: i64, to: i64) -> Look {
    let offs = offs(hours, from - WEEK, to);
    let there: Vec<(i64, f64)> = hours
        .values
        .range(from..=to)
        .map(|(hour, value)| (*hour, *value))
        .collect();
    let judged: Vec<Judged> = there
        .iter()
        .filter_map(|(hour, value)| judge(hours, &offs, *hour, *value))
        .collect();
    if judged.is_empty() {
        let have = i64::try_from(hours.values.len()).unwrap_or(i64::MAX);
        return Look::TooLittle {
            have,
            missing: (HOURS_NEEDED - have).max(1),
        };
    }
    Look::Looked {
        not_judged: there.len() - judged.len(),
        odd: in_a_row(&judged, watch).filter_map(odd_of).collect(),
        judged: judged.len(),
    }
}

/// The value that is usual at `hour`, from at least `needed` of the weeks
/// before. A usual value of 0 or less has no share, so it is none.
fn usual(hours: &Hours, hour: i64, needed: usize) -> Option<f64> {
    let mut before: Vec<f64> = (1..=WEEKS)
        .map(|week| hour - week * WEEK)
        .filter(|hour| !hours.tested.contains(hour))
        .filter_map(|hour| hours.values.get(&hour).copied())
        .collect();
    if before.len() < needed {
        return None;
    }
    median(&mut before).filter(|usual| *usual > 0.0)
}

/// How far `value` is off the `usual` one: 1 for twice as much, and for
/// half as much. A value of 0 is off without end.
fn how_far(value: f64, usual: f64) -> f64 {
    if value <= 0.0 {
        return f64::INFINITY;
    }
    (value / usual).max(usual / value) - 1.0
}

/// How far off each hour of `from..=to` is that no run tested.
fn offs(hours: &Hours, from: i64, to: i64) -> BTreeMap<i64, f64> {
    let there = hours.values.range(from..=to);
    there
        .filter(|(hour, _)| !hours.tested.contains(hour))
        .filter_map(|(hour, value)| {
            let usual = usual(hours, *hour, WEEKS_FOR_A_SPREAD)?;
            Some((*hour, how_far(*value, usual)))
        })
        .collect()
}

/// `None` when too little is known to judge the hour.
fn judge(hours: &Hours, offs: &BTreeMap<i64, f64>, hour: i64, value: f64) -> Option<Judged> {
    let usual = usual(hours, hour, WEEKS_NEEDED)?;
    let mut before: Vec<f64> = offs.range(hour - WEEK..hour).map(|(_, off)| *off).collect();
    if before.len() < HOURS_FOR_A_SPREAD {
        return None;
    }
    let spread = median(&mut before)?.max(LEAST_SPREAD);
    Some(Judged {
        hour,
        value,
        usual,
        spread,
        off: how_far(value, usual) / spread,
    })
}

/// The judged hours past the lower limit, in groups of hours in a row on the
/// same side.
fn in_a_row(judged: &[Judged], watch: Watch) -> impl Iterator<Item = &[Judged]> {
    let is_past = move |one: &Judged| {
        one.off > LIMIT_IN_A_ROW && (watch == Watch::Both || one.value > one.usual)
    };
    judged
        .chunk_by(move |a, b| {
            is_past(a)
                && is_past(b)
                && b.hour == a.hour + 1
                && (a.value > a.usual) == (b.value > b.usual)
        })
        .filter(move |group| is_past(&group[0]))
}

/// The odd hours of `group`: hours in a row, or one that is far off.
fn odd_of(group: &[Judged]) -> Option<Odd> {
    let farthest = group.iter().max_by(|a, b| a.off.total_cmp(&b.off))?;
    if group.len() < 2 && farthest.off <= LIMIT_ALONE {
        return None;
    }
    Some(Odd {
        from: group[0].hour,
        to: group[group.len() - 1].hour,
        above: farthest.value > farthest.usual,
        value: farthest.value,
        usual: farthest.usual,
        spread: farthest.spread,
    })
}

/// The middle of `values`, or `None` when there are none.
fn median(values: &mut [f64]) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    let upper = *values.get(middle)?;
    if values.len() % 2 == 1 {
        return Some(upper);
    }
    Some(f64::midpoint(values[middle - 1], upper))
}
