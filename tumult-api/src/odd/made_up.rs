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
                    low: mean,
                    mean,
                    high: mean,
                    points: 1,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 19,999 days and 14 hours after 1970, and the day after it.
    const TOP_OF_A_DAY: i64 = 19_999 * DAY + 14;
    const TODAY: i64 = 20_000;

    fn assert_near(value: f64, wanted: f64) {
        assert!((value - wanted).abs() < 0.001, "{value}, not {wanted}");
    }

    #[test]
    fn a_day_is_busy_in_the_afternoon_and_quiet_twelve_hours_from_it() {
        for (of_day, busy) in [(14, 1.0), (2, 0.7), (8, 0.85), (20, 0.85), (17, 0.956_066)] {
            assert_near(busy_at(of_day), busy);
        }
    }

    #[test]
    fn a_wobble_stays_in_its_bounds_and_uses_all_of_them() {
        let all: Vec<f64> = (480_000..480_202).map(|hour| wobble(hour, 0.04)).collect();
        let (least, most) = all
            .iter()
            .fold((2.0_f64, 0.0_f64), |(a, b), one| (a.min(*one), b.max(*one)));
        assert_near(least, 0.96);
        assert_near(most, 1.04);
        assert_near(wobble(101, 0.04), 0.96);
        assert_near(wobble(102, 0.04), 0.9984);
        assert_near(wobble(103, 0.04), 1.0056);
    }

    #[test]
    fn each_service_has_its_own_story_around_its_own_time() {
        let at = |story: Story, hour: i64| story.slowest_ms(hour, TODAY);
        let of = |hour: i64, most: f64| wobble(hour, most);
        let (slow, day_before) = (TOP_OF_A_DAY, TOP_OF_A_DAY - DAY);
        assert_near(at(Story::AsUsual, slow), 45.0 * of(slow, 0.04));
        assert_near(at(Story::SlowYesterday, slow), 336.0 * of(slow, 0.04));
        let usual = 120.0 * of(day_before, 0.04);
        assert_near(at(Story::SlowYesterday, day_before), usual);
        assert_near(at(Story::ReachesItsLimit, slow), 470.0 * of(slow, 0.01));
        // At two in the morning each has 0.7 of that.
        let night = TOP_OF_A_DAY - 12;
        assert_near(at(Story::AsUsual, night), 31.5 * of(night, 0.04));
        assert_near(at(Story::SlowYesterday, night), 84.0 * of(night, 0.04));
        assert_near(at(Story::ReachesItsLimit, night), 329.0 * of(night, 0.01));
        let before = 462.0 * of(day_before, 0.01);
        assert_near(at(Story::ReachesItsLimit, day_before), before);
    }
}
