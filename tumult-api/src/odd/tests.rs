//! The look for odd hours and the days ahead, on made-up months whose rhythm
//! and faults are known. The table of what is found and of the false alarms
//! is printed with `--nocapture`.

use super::ahead::{ahead, Reach};
use super::rhythm::{look, median, Hours, Look, Odd, Watch, DAY, WEEK};

/// 30 days, as a month has.
const MONTH: i64 = 30 * DAY;

/// A source of numbers that gives the same ones each time.
struct Dice(u64);

impl Dice {
    /// From 0 to 1.
    fn even(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let bits = u32::try_from((z ^ (z >> 31)) >> 32).unwrap();
        f64::from(bits) / f64::from(u32::MAX)
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.even()
    }

    /// Around 0, mostly from -1 to 1.
    fn normal(&mut self) -> f64 {
        let far = (-2.0 * self.even().max(1e-12).ln()).sqrt();
        far * (std::f64::consts::TAU * self.even()).cos()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Traffic,
    Time,
}

impl Kind {
    fn watch(self) -> Watch {
        match self {
            Self::Traffic => Watch::Both,
            Self::Time => Watch::Above,
        }
    }
}

/// A fault that is put into a month: the series is `times` as high for
/// `hours`.
type Fault = (Kind, &'static str, f64, i64);

const FAULTS: [Fault; 6] = [
    (
        Kind::Time,
        "answers take 1.5 times as long for 4 hours",
        1.5,
        4,
    ),
    (Kind::Time, "answers take twice as long for 3 hours", 2.0, 3),
    (
        Kind::Time,
        "answers take 3 times as long for 1 hour",
        3.0,
        1,
    ),
    (
        Kind::Traffic,
        "half of the traffic is gone for 3 hours",
        0.5,
        3,
    ),
    (
        Kind::Traffic,
        "70 % of the traffic is gone for 1 hour",
        0.3,
        1,
    ),
    (Kind::Traffic, "twice the traffic for 2 hours", 2.0, 2),
];

fn as_f64(n: i64) -> f64 {
    f64::from(i32::try_from(n).unwrap())
}

/// A month with a rhythm of days and weeks, a small growth, and noise that
/// lasts from one hour to the next. `rough` is the share of hours with three
/// times the noise.
fn month(dice: &mut Dice, kind: Kind, rough: f64) -> Hours {
    let (day_swing, weekend, noise) = match kind {
        Kind::Traffic => (dice.between(0.2, 0.7), dice.between(0.4, 1.0), 0.08),
        Kind::Time => (dice.between(0.1, 0.35), dice.between(0.8, 1.05), 0.15),
    };
    let (level, growth) = (dice.between(5.0, 500.0), dice.between(-0.01, 0.03));
    let mut drift = 0.0;
    let mut hours = Hours::default();
    for hour in 0..MONTH {
        let wave = (std::f64::consts::TAU * as_f64(hour % DAY - 8) / 24.0).sin();
        let week = if hour / DAY % 7 >= 5 { weekend } else { 1.0 };
        let loud = if dice.even() < rough { 3.0 } else { 1.0 };
        drift = 0.5 * drift + 0.75_f64.sqrt() * loud * dice.normal();
        let value = level
            * (1.0 + day_swing * wave)
            * week
            * (1.0 + growth * as_f64(hour) / as_f64(WEEK))
            * (noise * drift).exp();
        hours.values.insert(hour, value);
    }
    hours
}

fn odd_in(hours: &Hours, watch: Watch) -> Vec<Odd> {
    match look(hours, watch, 3 * WEEK, MONTH - 1) {
        Look::Looked { odd, .. } => odd,
        Look::TooLittle { have, missing } => panic!("{have} hours, {missing} missing"),
    }
}

/// What the look made of the months of 150 services, two series each.
#[derive(Debug, Default)]
struct Score {
    /// Of each fault, how many were found and how many there were.
    found: [(u32, u32); FAULTS.len()],
    false_alarms: u32,
    hours: u32,
}

fn score(rough: f64) -> Score {
    let mut dice = Dice(20_261_228);
    let mut score = Score::default();
    for _ in 0..150 {
        for kind in [Kind::Traffic, Kind::Time] {
            let mut hours = month(&mut dice, kind, rough);
            let mut fault = None;
            if dice.even() < 0.6 {
                let ours: Vec<usize> = (0..FAULTS.len()).filter(|i| FAULTS[*i].0 == kind).collect();
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let which = ours[(dice.even() * 2.999) as usize];
                #[allow(clippy::cast_possible_truncation)]
                let at = dice.between(as_f64(3 * WEEK + 6), as_f64(MONTH - 6)) as i64;
                let (_, _, times, lasts) = FAULTS[which];
                for hour in at..at + lasts {
                    *hours.values.get_mut(&hour).unwrap() *= times;
                }
                fault = Some((which, at, at + lasts - 1));
            }
            let touches = |odd: &Odd| fault.is_some_and(|(_, a, b)| odd.from <= b && odd.to >= a);
            let odd = odd_in(&hours, kind.watch());
            if let Some((which, ..)) = fault {
                score.found[which].1 += 1;
                score.found[which].0 += u32::from(odd.iter().any(touches));
            }
            let wrong = odd.iter().filter(|odd| !touches(odd)).count();
            score.false_alarms += u32::try_from(wrong).unwrap();
            score.hours += u32::try_from(MONTH - 3 * WEEK).unwrap();
        }
    }
    score
}

#[test]
fn in_a_known_month_most_faults_are_found_and_false_alarms_are_rare() {
    for (rough, name, most_false) in [(0.0, "calm", 4), (0.01, "rough", 22)] {
        let score = score(rough);
        println!("{name} months, {} hours of 300 series:", score.hours);
        for ((found, there), (_, fault, ..)) in score.found.iter().zip(FAULTS) {
            println!("  {fault}: {found} of {there}");
        }
        println!("  false alarms: {}", score.false_alarms);

        assert!(score.false_alarms <= most_false, "{name}: {score:?}");
        // Each fault that doubles or halves a series, or more: a time that
        // doubles in eight of ten, each other one in nine of ten.
        for (fault, least) in [(1, 8), (2, 9), (3, 9), (4, 9), (5, 9)] {
            let (found, there) = score.found[fault];
            assert!(found * 10 >= there * least, "{name}: {score:?}");
        }
    }
}

/// A series that is the same each week: 100, and 200 at noon.
fn steady(hours: i64) -> Hours {
    let value = |hour: i64| if hour % DAY == 12 { 200.0 } else { 100.0 };
    Hours {
        values: (0..hours).map(|hour| (hour, value(hour))).collect(),
        ..Hours::default()
    }
}

fn odd_after(change: impl Fn(&mut Hours), watch: Watch) -> Vec<Odd> {
    let mut hours = steady(4 * WEEK);
    change(&mut hours);
    let Look::Looked { odd, .. } = look(&hours, watch, 3 * WEEK, 4 * WEEK - 1) else {
        panic!("nothing was judged");
    };
    odd
}

const AT: i64 = 3 * WEEK + 50;

fn set(hours: &mut Hours, hour: i64, value: f64) {
    hours.values.insert(hour, value);
}

#[test]
fn an_hour_is_compared_with_the_same_hour_of_the_weeks_before() {
    assert!(
        odd_after(|_| (), Watch::Both).is_empty(),
        "noon is no fault"
    );
    let noon = 3 * WEEK + 2 * DAY + 12;
    let odd = odd_after(|hours| set(hours, noon, 100.0), Watch::Both);
    assert_eq!(odd.len(), 1, "a noon like any hour is odd: {odd:?}");
    assert_eq!((odd[0].from, odd[0].to, odd[0].above), (noon, noon, false));
    assert_eq!((odd[0].value, odd[0].usual), (100.0, 200.0));
}

#[test]
fn one_hour_needs_to_be_farther_off_than_two_in_a_row() {
    // The spread of a steady series is 3 %: 18 % off is the limit for two
    // hours in a row, and 27 % for one.
    let one = |value| odd_after(|hours| set(hours, AT, value), Watch::Both).len();
    assert_eq!((one(126.0), one(128.0)), (0, 1));
    let two = |value| {
        let change = |hours: &mut Hours| {
            set(hours, AT, value);
            set(hours, AT + 1, value);
        };
        odd_after(change, Watch::Both)
    };
    assert!(two(117.0).is_empty());
    let odd = two(119.0);
    assert_eq!((odd[0].from, odd[0].to), (AT, AT + 1));
    assert_eq!(odd.len(), 1);
    assert!(odd[0].above);
}

/// Hours at 100 for two weeks and at 125 after them: `AT` is usually at 100,
/// and the spread of the week before it is a quarter.
fn uneven() -> Hours {
    let value = |hour: i64| if hour < 2 * WEEK { 100.0 } else { 125.0 };
    Hours {
        values: (0..4 * WEEK).map(|hour| (hour, value(hour))).collect(),
        ..Hours::default()
    }
}

fn odd_at(hours: &Hours, to: i64) -> Vec<Odd> {
    match look(hours, Watch::Both, AT, to) {
        Look::Looked { odd, .. } => odd,
        Look::TooLittle { have, .. } => panic!("{have} hours"),
    }
}

#[test]
fn an_hour_at_the_very_limit_is_not_odd() {
    let with = |values: &[f64]| {
        let mut hours = uneven();
        for (hour, value) in (AT..).zip(values) {
            set(&mut hours, hour, *value);
        }
        odd_at(&hours, AT + 1).len()
    };
    // Six spreads are 150 %, and nine are 225 %.
    assert_eq!((with(&[250.0, 250.0]), with(&[251.0, 251.0])), (0, 1));
    assert_eq!((with(&[325.0]), with(&[326.0])), (0, 1));
}

#[test]
fn the_usual_value_is_the_middle_of_the_weeks_before() {
    let at = 4 * WEEK + 50;
    let mut hours = steady(5 * WEEK);
    for (week, value) in [(1, 900.0), (2, 110.0), (3, 100.0), (4, 130.0)] {
        set(&mut hours, at - week * WEEK, value);
    }
    set(&mut hours, at, 700.0);
    let Look::Looked { odd, .. } = look(&hours, Watch::Both, at, at) else {
        panic!("not judged");
    };
    assert_eq!(odd[0].usual, 120.0, "between 110 and 130");
}

#[test]
fn a_median_is_the_middle_value_or_between_the_two_middle_ones() {
    assert_eq!(median(&mut [9.0, 1.0, 3.0, 2.0, 20.0]), Some(3.0));
    assert_eq!(median(&mut [9.0, 1.0, 3.0]), Some(3.0));
    assert_eq!(median(&mut [9.0, 1.0, 3.0, 2.0]), Some(2.5));
    assert_eq!(median(&mut []), None);
}

#[test]
fn half_a_week_of_hours_says_how_large_the_spread_is_and_less_does_not() {
    let judged_with = |kept: i64| {
        let mut hours = steady(4 * WEEK);
        let week_before = AT - WEEK..AT;
        hours
            .values
            .retain(|hour, _| !week_before.contains(hour) || *hour < AT - WEEK + kept);
        matches!(look(&hours, Watch::Both, AT, AT), Look::Looked { .. })
    };
    assert!(judged_with(84));
    assert!(!judged_with(83));
}

#[test]
fn a_series_that_is_usually_at_0_is_not_judged() {
    let hours = Hours {
        values: (0..4 * WEEK).map(|hour| (hour, 0.0)).collect(),
        ..Hours::default()
    };
    let look = look(&hours, Watch::Both, AT, AT);
    assert!(matches!(look, Look::TooLittle { .. }), "{look:?}");
}

#[test]
fn hours_that_are_apart_or_on_both_sides_are_not_in_a_row() {
    let apart = |hours: &mut Hours| {
        set(hours, AT, 125.0);
        set(hours, AT + 2, 125.0);
    };
    assert!(odd_after(apart, Watch::Both).is_empty());
    let both_sides = |hours: &mut Hours| {
        set(hours, AT, 125.0);
        set(hours, AT + 1, 80.0);
    };
    assert!(odd_after(both_sides, Watch::Both).is_empty());
}

#[test]
fn a_shorter_time_is_not_odd_and_traffic_that_ends_is() {
    let gone = |hours: &mut Hours| set(hours, AT, 0.0);
    assert!(odd_after(gone, Watch::Above).is_empty());
    let odd = odd_after(gone, Watch::Both);
    assert_eq!(odd.len(), 1);
    assert!(!odd[0].above);
}

#[test]
fn an_hour_of_a_run_is_judged_and_is_never_part_of_the_usual() {
    let week_ago = |weeks: i64| AT - weeks * WEEK;
    let faults = |hours: &mut Hours| {
        for week in 1..=3 {
            set(hours, week_ago(week), 900.0);
        }
    };
    let look_at = |tested: &[i64]| {
        let mut hours = steady(5 * WEEK);
        faults(&mut hours);
        hours.values = hours.values.split_off(&0);
        hours.tested.extend(tested);
        look(&hours, Watch::Both, AT, AT)
    };
    // Three weeks of tests at this hour made 900 the usual value.
    let Look::Looked { odd, .. } = look_at(&[]) else {
        panic!("not judged");
    };
    assert_eq!(odd[0].usual, 900.0);
    // Without those hours nothing says what is usual.
    let tests = [week_ago(1), week_ago(2), week_ago(3)];
    assert!(matches!(look_at(&tests), Look::TooLittle { .. }));
    // The hour itself is judged, whether a run was there or not.
    let mut hours = steady(4 * WEEK);
    set(&mut hours, AT, 500.0);
    hours.tested.insert(AT);
    let Look::Looked { odd, .. } = look(&hours, Watch::Both, AT, AT) else {
        panic!("not judged");
    };
    assert_eq!(odd.len(), 1);
}

#[test]
fn with_less_than_three_weeks_it_says_how_many_hours_are_missing() {
    let look_of = |hours: i64| look(&steady(hours), Watch::Both, hours - WEEK, hours - 1);
    assert_eq!(
        look_of(10 * DAY),
        Look::TooLittle {
            have: 240,
            missing: 264
        }
    );
    assert_eq!(
        look_of(3 * WEEK),
        Look::TooLittle {
            have: 504,
            missing: 1
        }
    );
    let Look::Looked {
        judged, not_judged, ..
    } = look_of(3 * WEEK + 1)
    else {
        panic!("the first hour after three weeks is judged");
    };
    assert_eq!((judged, not_judged), (1, 167));
}

#[test]
fn a_series_with_large_gaps_is_not_judged() {
    let mut hours = steady(4 * WEEK);
    // Only a third of each day is there.
    hours.values.retain(|hour, _| hour % DAY < 8);
    assert!(matches!(
        look(&hours, Watch::Both, 3 * WEEK, 4 * WEEK - 1),
        Look::TooLittle { .. }
    ));
}

/// The days ahead of 28 days whose worst hour is `worst` of the day.
fn days_ahead(worst: impl Fn(i64) -> f64) -> super::ahead::Ahead {
    let hours = Hours {
        values: (0..28 * DAY)
            .map(|hour| {
                let share = if hour % DAY == 12 { 1.0 } else { 0.5 };
                (hour, worst(hour / DAY) * share)
            })
            .collect(),
        ..Hours::default()
    };
    ahead(&hours, 28).unwrap().expect("a forecast")
}

#[test]
fn a_series_that_grows_reaches_its_limit_within_a_day_of_when_it_will() {
    let growing = days_ahead(|day| 100.0 + 10.0 * as_f64(day));
    // Day 27 is at 370, and day 30 the first past 395.
    assert_eq!(growing.last, 370.0);
    let Reach::Expected { day } = growing.reach(395.0) else {
        panic!("{growing:?}");
    };
    assert!((29..=31).contains(&day), "day {day}");
    assert_eq!(growing.reach(900.0), Reach::No);
    assert_eq!(growing.reach(300.0), Reach::Past);
    // At the very limit is not past it.
    assert_ne!(growing.reach(growing.last), Reach::Past);
    let first = growing.days[0].middle;
    assert_eq!(growing.reach(first), Reach::Expected { day: 29 });
    assert_eq!(growing.days.len(), 7);
    assert_eq!(growing.days[0].day, 28);
    for day in &growing.days {
        assert!(day.low < day.middle && day.middle < day.high, "{day:?}");
    }
}

#[test]
fn a_jump_in_the_last_days_does_not_say_that_a_limit_will_be_reached() {
    for since in [25, 26, 27] {
        let jumped = days_ahead(|day| {
            let usual = 100.0 + as_f64(day * 5 % 7);
            if day < since {
                usual
            } else {
                usual + 200.0
            }
        });
        let reach = jumped.reach(1.1 * jumped.last);
        assert!(
            !matches!(reach, Reach::Expected { .. }),
            "since day {since}: {reach:?}, {jumped:?}"
        );
    }
}

#[test]
fn a_limit_that_only_the_range_reaches_is_possible_and_not_expected() {
    let uneven = days_ahead(|day| if day % 2 == 0 { 100.0 } else { 110.0 });
    let top = uneven.days.iter().map(|day| day.high).fold(0.0, f64::max);
    let middle = uneven.days.iter().map(|day| day.middle).fold(0.0, f64::max);
    assert!(top > middle);
    let between = f64::midpoint(top, middle.max(uneven.last));
    assert!(matches!(uneven.reach(between), Reach::Possible { .. }));
}

#[test]
fn a_forecast_needs_21_whole_days_and_yesterday() {
    let days = |from: i64, to: i64| Hours {
        values: (from * DAY..to * DAY).map(|hour| (hour, 5.0)).collect(),
        ..Hours::default()
    };
    assert!(ahead(&days(7, 28), 28).unwrap().is_some());
    assert_eq!(ahead(&days(8, 28), 28).unwrap(), None);
    assert_eq!(ahead(&days(0, 27), 28).unwrap(), None);
    // A day with 19 hours is not whole, and one with 20 is.
    let mut hours = days(0, 28);
    hours.values.retain(|hour, _| *hour < 27 * DAY + 20);
    assert!(ahead(&hours, 28).unwrap().is_some());
    hours.values.remove(&(27 * DAY));
    assert_eq!(ahead(&hours, 28).unwrap(), None);
}

#[test]
fn a_forecast_reads_the_28_days_before_today_and_none_before_them() {
    let days = |from: i64| Hours {
        values: (from * DAY..60 * DAY)
            .map(|hour| (hour, if hour < 32 * DAY { 9_000.0 } else { 5.0 }))
            .collect(),
        ..Hours::default()
    };
    assert_eq!(ahead(&days(0), 60).unwrap(), ahead(&days(32), 60).unwrap());
}

#[test]
fn the_hour_of_a_test_is_not_the_worst_hour_of_a_day() {
    let mut hours = steady(28 * DAY);
    let tested = 27 * DAY + 3;
    set(&mut hours, tested, 9_000.0);
    hours.tested.insert(tested);
    assert_eq!(ahead(&hours, 28).unwrap().unwrap().last, 200.0);
}

/// Of 300 made-up series: how often a limit of 1.5 times the worst hour so
/// far is said to be reached while nothing grows, and how often a series that
/// will double in two weeks is seen to reach it.
#[test]
fn a_steady_series_is_rarely_said_to_reach_a_limit_and_a_growing_one_is() {
    let mut dice = Dice(7);
    let (mut wrong, mut maybe, mut seen) = (0, 0, 0);
    for _ in 0..300 {
        let steady = month(&mut dice, Kind::Time, 0.01);
        let worst_so_far = |hours: &Hours| {
            let days = hours.values.range(2 * DAY..MONTH);
            days.map(|(_, value)| *value).fold(0.0, f64::max)
        };
        let ahead_of = |hours: &Hours| ahead(hours, 30).unwrap().expect("a forecast");
        match ahead_of(&steady).reach(1.5 * worst_so_far(&steady)) {
            Reach::Expected { .. } => wrong += 1,
            Reach::Possible { .. } => maybe += 1,
            Reach::Past | Reach::No => {}
        }
        let mut growing = steady;
        for (hour, value) in &mut growing.values {
            // Twice as high after 14 days, from day 16 on.
            *value *= 1.0 + as_f64((hour - 16 * DAY).max(0)) / as_f64(14 * DAY);
        }
        let limit = 1.1 * worst_so_far(&growing);
        seen += u32::from(matches!(
            ahead_of(&growing).reach(limit),
            Reach::Expected { .. }
        ));
    }
    println!("steady: expected {wrong}, possible {maybe} of 300; growing: expected {seen} of 300");
    assert!(wrong <= 1, "{wrong} of 300 steady series");
    assert!(seen >= 200, "{seen} of 300 growing series");
}
