//! Known counts give a known attainment, budget left and burn rate.

use tumult_core::slo::{
    attainment, budget_left, burn_rate, evaluate, Burn, CountSeries, EventCounts,
};

use super::common::{assert_close, availability, close, counts, DAY, DAY_NS};

struct Case {
    target: f64,
    good: u64,
    valid: u64,
    attainment: f64,
    budget_left: f64,
    burn_rate: f64,
    met: bool,
}

/// A case: the target, the good and the valid events, then the
/// attainment, the budget left, the burn rate and whether the SLO is met.
#[allow(clippy::too_many_arguments)]
const fn case(
    target: f64,
    good: u64,
    valid: u64,
    attainment: f64,
    budget_left: f64,
    burn_rate: f64,
    met: bool,
) -> Case {
    Case {
        target,
        good,
        valid,
        attainment,
        budget_left,
        burn_rate,
        met,
    }
}

const CASES: &[Case] = &[
    // No bad event: nothing of the budget is spent.
    case(0.99, 1_000, 1_000, 1.0, 1.0, 0.0, true),
    // Half of the 10 bad events the target allows.
    case(0.99, 995, 1_000, 0.995, 0.5, 0.5, true),
    // Exactly on the target: the whole budget is spent, and the SLO is met.
    case(0.99, 990, 1_000, 0.99, 0.0, 1.0, true),
    // Twice the budget: nothing is left, never less than nothing.
    case(0.99, 980, 1_000, 0.98, 0.0, 2.0, false),
    case(0.995, 199, 200, 0.995, 0.0, 1.0, true),
    case(0.9, 950, 1_000, 0.95, 0.5, 0.5, true),
    case(0.999, 1, 1, 1.0, 1.0, 0.0, true),
    // Every event bad burns as fast as the target allows: 1 / (1 - 0.99).
    case(0.99, 0, 500, 0.0, 0.0, 100.0, false),
];

#[test]
fn known_counts_give_a_known_attainment_budget_left_and_burn_rate() {
    for case in CASES {
        let what = format!("{} of {} at {}", case.good, case.valid, case.target);
        let slo = availability(case.target, 28, &[]);
        let series = CountSeries::daily([(DAY, counts(case.good, case.valid))]);

        let found = evaluate(&slo, &series, (DAY + 1) * DAY_NS);

        assert_eq!(found.counts, counts(case.good, case.valid), "{what}");
        assert_close(
            found.attainment,
            case.attainment,
            &format!("attainment of {what}"),
        );
        assert_close(
            found.budget_left,
            case.budget_left,
            &format!("budget left of {what}"),
        );
        assert!(
            matches!(found.burn, Burn::Rate(rate) if close(rate, case.burn_rate)),
            "burn rate of {what}: {:?}",
            found.burn
        );
        assert_eq!(found.met, Some(case.met), "{what}");
    }
}

#[test]
fn the_sums_on_their_own_match_the_evaluation() {
    for case in CASES {
        let what = format!("{} of {} at {}", case.good, case.valid, case.target);
        let seen = counts(case.good, case.valid);

        assert_close(
            attainment(seen),
            case.attainment,
            &format!("attainment of {what}"),
        );
        assert_close(
            budget_left(seen, case.target),
            case.budget_left,
            &format!("budget left of {what}"),
        );
        assert_close(
            burn_rate(seen, case.target),
            case.burn_rate,
            &format!("burn rate of {what}"),
        );
    }
}

#[test]
fn no_valid_event_gives_no_attainment_no_budget_and_no_verdict() {
    let slo = availability(0.99, 28, &[("page", "1h", "5m", 14.4)]);
    let quiet = CountSeries::daily([(DAY, counts(0, 0))]);

    for series in [quiet, CountSeries::daily([])] {
        let found = evaluate(&slo, &series, (DAY + 1) * DAY_NS);

        assert_eq!(found.counts, EventCounts::default());
        assert_eq!(found.attainment, None);
        assert_eq!(found.budget_left, None);
        assert_eq!(found.met, None, "no event is no verdict, never a met SLO");
        assert_eq!(found.burn, Burn::NoEvents);
    }
    assert_eq!(attainment(counts(0, 0)), None);
    assert_eq!(budget_left(counts(0, 0), 0.99), None);
    assert_eq!(burn_rate(counts(0, 0), 0.99), None);
}

#[test]
fn good_events_are_never_more_than_valid_ones() {
    assert_eq!(EventCounts::new(3, 2), None);
    let seen = EventCounts::new(2, 3).unwrap();
    assert_eq!((seen.good(), seen.valid(), seen.bad()), (2, 3, 1));
    assert_eq!(EventCounts::new(0, 0), Some(EventCounts::default()));
}

#[test]
fn counts_add_up_and_stop_at_the_largest_number() {
    assert_eq!(counts(2, 3).plus(counts(5, 7)), counts(7, 10));
    let most = counts(u64::MAX - 1, u64::MAX);
    assert_eq!(most.plus(counts(5, 5)), counts(u64::MAX, u64::MAX));
    assert_eq!(counts(0, 5).plus(most), counts(u64::MAX - 1, u64::MAX));
}

#[test]
fn the_largest_counts_still_give_a_share_between_0_and_1() {
    let slo = availability(0.999, 28, &[]);
    let series = CountSeries::daily([(DAY, counts(u64::MAX - 1, u64::MAX))]);

    let found = evaluate(&slo, &series, (DAY + 1) * DAY_NS);

    assert_close(found.attainment, 1.0, "attainment");
    assert_close(found.budget_left, 1.0, "budget left");
    assert_eq!(found.met, Some(true));
}
