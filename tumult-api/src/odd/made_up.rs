//! Made-up hours for a demo. The page Performance needs three weeks of hours,
//! and a connector reads one day back, so a new demo would show nothing there.
//!
//! They are of three services that are nowhere else, under a source of their
//! own: one was slow yesterday, one gets slower each day until it reaches the
//! limit of its SLO, and one is as usual. Everything counts back from the day
//! of `now_ns`, so the page tells the same on each day of a demo. Only a
//! daemon that is a demo keeps them, and it writes all of them again each time.

use tumult_lake::OutsideHour;

use super::rhythm::DAY;
use super::{HOURS_READ, HOUR_NS, SLOWEST_ANSWERS};

/// The source of the made-up hours. It has spaces, and the name of a connector
/// has none, so no tool can have the same one.
pub const MADE_UP_SOURCE: &str = "numbers made up for this demo";

/// The hours of yesterday, in UTC, in which the first service was slow.
const SLOW_HOURS: std::ops::Range<i64> = 14..17;

/// How the slowest answers of one made-up service go.
#[derive(Clone, Copy)]
enum Story {
    /// Slow for three hours of yesterday.
    SlowYesterday,
    /// A little slower each day. The demo has an SLO with a limit of 500 ms.
    ReachesItsLimit,
    /// Like the weeks before.
    AsUsual,
}

const SERVICES: [(&str, Story); 3] = [
    ("made-up-shop", Story::SlowYesterday),
    ("made-up-search", Story::ReachesItsLimit),
    ("made-up-mail", Story::AsUsual),
];

/// Six weeks of hours up to the last whole one before `now_ns`.
#[must_use]
pub fn made_up_hours(now_ns: i64) -> Vec<OutsideHour> {
    let this_hour = now_ns / HOUR_NS;
    let today = this_hour / DAY;
    SERVICES
        .into_iter()
        .flat_map(|(service, story)| {
            (this_hour - HOURS_READ..this_hour).map(move |hour| {
                let mean = story.slowest_ms(hour, today) * 1e6;
                OutsideHour {
                    service: service.to_string(),
                    series: SLOWEST_ANSWERS.to_string(),
                    hour_ns: hour * HOUR_NS,
                    low: mean * 0.8,
                    mean,
                    high: mean * 1.25,
                    points: 12,
                }
            })
        })
        .collect()
}

impl Story {
    /// The slowest answers in `hour`, in milliseconds, on the day `today`.
    fn slowest_ms(self, hour: i64, today: i64) -> f64 {
        let (day, of_day) = (hour / DAY, hour % DAY);
        let busy = busy_at(of_day);
        match self {
            Self::SlowYesterday => {
                let is_slow = day == today - 1 && SLOW_HOURS.contains(&of_day);
                let times = if is_slow { 2.8 } else { 1.0 };
                120.0 * busy * times * wobble(hour, 0.04)
            }
            Self::ReachesItsLimit => {
                let yesterday = 470.0 - 8.0 * small(today - 1 - day);
                yesterday * busy * wobble(hour, 0.01)
            }
            Self::AsUsual => 45.0 * busy * wobble(hour, 0.04),
        }
    }
}

/// How busy the hour `of_day` is: 1 in the afternoon, and less at night.
fn busy_at(of_day: i64) -> f64 {
    let from_the_top = (small(of_day - 14) * std::f64::consts::TAU / 24.0).cos();
    0.85 + 0.15 * from_the_top
}

/// A factor near 1, at most `most` away from it, that looks like chance and is
/// always the same for the same hour.
fn wobble(hour: i64, most: f64) -> f64 {
    let step = (hour * hour * 31 + hour * 17) % 101;
    1.0 + most * (small(step) / 50.0 - 1.0)
}

/// `count` as a number to reckon with. The counts here are small.
fn small(count: i64) -> f64 {
    i32::try_from(count).map_or(0.0, f64::from)
}
