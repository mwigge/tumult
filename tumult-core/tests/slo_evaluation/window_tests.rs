//! Which events a window holds, how much of it the data covers, and when a
//! burn-rate alert fires.

use std::time::Duration;

use tumult_core::slo::{evaluate, Burn, CountSeries, Slice};

use super::common::{assert_close, availability, counts, DAY, DAY_NS, MINUTE_NS};

/// The end of the day `day`: the start of the next one.
fn end_of(day: i64) -> i64 {
    (day + 1) * DAY_NS
}

/// One event a minute for `minutes` minutes from `start_ns`; the last
/// `bad` of them are bad.
fn minutes(start_ns: i64, minutes: i64, bad: i64) -> CountSeries {
    CountSeries::events((0..minutes).map(|minute| Slice {
        start_ns: start_ns + minute * MINUTE_NS,
        counts: counts(u64::from(minute < minutes - bad), 1),
    }))
}

fn rate(burn: &Burn) -> f64 {
    match burn {
        Burn::Rate(rate) => *rate,
        other => panic!("no burn rate: {other:?}"),
    }
}

#[test]
fn a_window_longer_than_the_data_reads_the_data_there_is() {
    let slo = availability(0.99, 28, &[]);
    let series = CountSeries::daily([(DAY - 1, counts(990, 1_000)), (DAY, counts(1_000, 1_000))]);

    let found = evaluate(&slo, &series, end_of(DAY));

    assert_eq!(found.counts, counts(1_990, 2_000));
    assert_eq!(
        found.covered,
        Duration::from_secs(2 * 86_400),
        "2 of 28 days"
    );
    assert_close(found.attainment, 0.995, "attainment");
    assert_close(found.budget_left, 0.5, "budget left");
}

#[test]
fn daily_counts_cover_only_the_days_they_hold() {
    let slo = availability(0.99, 28, &[]);
    // Four days between them that the lake does not hold.
    let series = CountSeries::daily([(DAY - 5, counts(10, 10)), (DAY, counts(10, 10))]);

    let found = evaluate(&slo, &series, end_of(DAY));

    assert_eq!(found.covered, Duration::from_secs(2 * 86_400));
}

#[test]
fn the_window_holds_its_last_days_and_no_day_after_its_end() {
    let slo = availability(0.99, 7, &[]);
    let days = (DAY - 29..=DAY + 1).map(|day| {
        // Each day before the window is all bad, and so is the day after
        // its end: none of them may count.
        let inside = (DAY - 6..=DAY).contains(&day);
        (day, counts(if inside { 100 } else { 0 }, 100))
    });

    let found = evaluate(&slo, &CountSeries::daily(days), end_of(DAY));

    assert_eq!(found.counts, counts(700, 700));
    assert_eq!(found.covered, Duration::from_secs(7 * 86_400));
    assert_eq!(found.met, Some(true));
}

#[test]
fn a_window_of_events_ends_at_the_last_event_and_reaches_back_its_length() {
    let slo = availability(0.99, 1, &[]);
    let start = DAY * DAY_NS;
    // One event a minute for two days: the first day all bad.
    let series = CountSeries::events((0..2 * 1_440).map(|minute| Slice {
        start_ns: start + minute * MINUTE_NS,
        counts: counts(u64::from(minute >= 1_440), 1),
    }));
    let end = start + (2 * 1_440 - 1) * MINUTE_NS;

    let found = evaluate(&slo, &series, end);

    // From one day before the last event to it, both ends in.
    assert_eq!(found.counts, counts(1_440, 1_441));
    assert_eq!(found.covered, Duration::from_secs(86_400));
}

#[test]
fn a_run_shorter_than_the_window_covers_the_time_from_its_first_event() {
    let slo = availability(0.99, 28, &[]);
    let start = DAY * DAY_NS;

    let found = evaluate(&slo, &minutes(start, 10, 0), start + 9 * MINUTE_NS);

    assert_eq!(found.counts, counts(10, 10));
    assert_eq!(found.covered, Duration::from_secs(9 * 60));
}

#[test]
fn an_alert_fires_when_both_of_its_windows_burn_at_its_rate() {
    let slo = availability(0.99, 28, &[("page", "1h", "5m", 14.4)]);
    let start = DAY * DAY_NS;
    let end = start + 59 * MINUTE_NS;

    // The last 10 minutes bad: 10 of 60 in the hour, all 6 in the last
    // five minutes (both ends in).
    let firing = evaluate(&slo, &minutes(start, 60, 10), end);
    let page = &firing.alerts[0];
    assert_eq!(page.name, "page");
    assert_eq!(
        (page.long_window, page.short_window),
        (Duration::from_secs(3_600), Duration::from_secs(300))
    );
    assert_close(Some(page.burn_rate), 14.4, "the rate of the alert");
    assert_close(Some(rate(&page.long)), 10.0 / 60.0 / 0.01, "long");
    assert_close(Some(rate(&page.short)), 100.0, "short");
    assert_eq!(page.firing, Some(true));

    // The last 6 minutes bad: the short window burns at 100, the hour at
    // 10 only, below 14.4. The long window holds the alert back.
    let blip = evaluate(&slo, &minutes(start, 60, 6), end);
    assert_close(Some(rate(&blip.alerts[0].long)), 10.0, "long");
    assert_eq!(blip.alerts[0].firing, Some(false));

    // The first 20 minutes bad and the last 30 good: the hour burns at
    // 33, the last five minutes at 0. The fault is over.
    let over = CountSeries::events((0..60).map(|minute| Slice {
        start_ns: start + minute * MINUTE_NS,
        counts: counts(u64::from(minute >= 20), 1),
    }));
    let healed = evaluate(&slo, &over, end);
    assert_close(Some(rate(&healed.alerts[0].short)), 0.0, "short");
    assert_eq!(healed.alerts[0].firing, Some(false));
}

#[test]
fn an_alert_does_not_fire_on_a_window_with_no_events() {
    let slo = availability(0.99, 28, &[("page", "1h", "5m", 14.4)]);
    let start = DAY * DAY_NS;

    // All bad, but nothing in the last 5 minutes before the end.
    let found = evaluate(&slo, &minutes(start, 30, 30), start + 40 * MINUTE_NS);

    assert_close(Some(rate(&found.alerts[0].long)), 100.0, "long");
    assert_eq!(found.alerts[0].short, Burn::NoEvents);
    assert_eq!(found.alerts[0].firing, Some(false));
}

#[test]
fn daily_counts_read_whole_days_and_cannot_judge_a_shorter_window() {
    let slo = availability(
        0.99,
        28,
        &[("ticket", "3d", "6h", 1.0), ("slow", "3d", "1d", 1.0)],
    );
    let series = CountSeries::daily([
        (DAY - 3, counts(0, 1_000)),
        (DAY - 2, counts(990, 1_000)),
        (DAY - 1, counts(980, 1_000)),
        (DAY, counts(970, 1_000)),
    ]);

    let found = evaluate(&slo, &series, end_of(DAY));

    let ticket = &found.alerts[0];
    // The last three days: 60 bad of 3000, at 0.01 allowed.
    assert_close(Some(rate(&ticket.long)), 2.0, "long");
    assert_eq!(ticket.short, Burn::TooShort, "6 h is less than a day");
    assert_eq!(
        ticket.firing, None,
        "an alert that cannot be read is no verdict"
    );

    let slow = &found.alerts[1];
    assert_close(Some(rate(&slow.short)), 3.0, "the last day: 30 bad of 1000");
    assert_eq!(slow.firing, Some(true));
}

#[test]
fn an_alert_whose_long_window_burns_below_its_rate_is_quiet_on_daily_counts() {
    // The ticket of the guide: 3 days and 6 hours at 1. The page: 1 hour
    // and 5 minutes, which whole days cannot tell.
    let slo = availability(
        0.99,
        28,
        &[("ticket", "3d", "6h", 1.0), ("page", "1h", "5m", 14.4)],
    );
    let quiet = CountSeries::daily([
        (DAY - 2, counts(995, 1_000)),
        (DAY - 1, counts(999, 1_000)),
        (DAY, counts(996, 1_000)),
    ]);

    let found = evaluate(&slo, &quiet, end_of(DAY));

    let ticket = &found.alerts[0];
    // 10 bad of 3000 at 0.01 allowed: a third of the rate.
    assert_close(Some(rate(&ticket.long)), 1.0 / 3.0, "long");
    assert_eq!(ticket.short, Burn::TooShort);
    assert_eq!(
        ticket.firing,
        Some(false),
        "both windows must burn at the rate, and the long one does not"
    );
    let page = &found.alerts[1];
    assert_eq!((page.long, page.short), (Burn::TooShort, Burn::TooShort));
    assert_eq!(page.firing, None, "whole days cannot tell an hour");

    let empty = evaluate(&slo, &CountSeries::daily([]), end_of(DAY));
    assert_eq!(empty.alerts[0].long, Burn::NoEvents);
    assert_eq!(
        empty.alerts[0].firing,
        Some(false),
        "a window with no event spends nothing"
    );
}

#[test]
fn the_step_of_a_series_is_a_day_or_nothing() {
    assert_eq!(CountSeries::daily([]).step(), Duration::from_secs(86_400));
    assert_eq!(CountSeries::events([]).step(), Duration::ZERO);
}
