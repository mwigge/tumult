//! Test advice: the budget left and the burn rate of an SLO put a test in
//! one of four bands, each with a plain reason. Every edge of the default
//! policy is checked on its exact value.

use tumult_core::slo::{
    advice_json, evaluate, test_advice, window_advice, CountSeries, TestAdvice, TestBand,
    TestPolicy, NO_ADVICE,
};

use super::common::{availability, counts, DAY, DAY_NS};

fn band(budget_left: f64, burn_rate: f64) -> TestBand {
    test_advice(budget_left, burn_rate, &TestPolicy::default()).band
}

#[test]
fn the_default_policy_starts_each_band_at_its_documented_edge() {
    let cases = [
        // room: 50 % or more left, and a burn rate of 1 or less.
        (1.0, 0.0, TestBand::Room),
        (0.5, 1.0, TestBand::Room),
        (0.5, 0.0, TestBand::Room),
        // care: under 50 % left, or a burn rate over 1.
        (0.499_999, 0.0, TestBand::Care),
        (0.2, 0.0, TestBand::Care),
        (1.0, 1.000_001, TestBand::Care),
        (0.5, 14.399_999, TestBand::Care),
        // protect: under 20 % left.
        (0.199_999, 0.0, TestBand::Protect),
        (0.000_001, 1.0, TestBand::Protect),
        // freeze: the budget spent, or a burn rate of 14.4 or more.
        (0.0, 0.0, TestBand::Freeze),
        (1.0, 14.4, TestBand::Freeze),
        (0.9, 100.0, TestBand::Freeze),
    ];
    for (budget_left, burn_rate, expected) in cases {
        assert_eq!(
            band(budget_left, burn_rate),
            expected,
            "budget left {budget_left}, burn rate {burn_rate}"
        );
    }
}

#[test]
fn float_noise_at_an_edge_does_not_move_the_band() {
    // 10 bad of 200 at a target of 90 % reads as 0.4999999999999999 left.
    assert_eq!(band(0.5 - 1e-12, 1.0 + 1e-12), TestBand::Room);
    assert_eq!(band(0.2 - 1e-12, 0.0), TestBand::Care);
    assert_eq!(band(1.0, 14.4 - 1e-12), TestBand::Freeze);
    assert_eq!(band(1e-12, 0.0), TestBand::Freeze);
    // The room for error itself still keeps the band.
    assert_eq!(band(0.5 - 1e-9, 1.0 + 1e-9), TestBand::Room);
    assert_eq!(band(0.2 - 1e-9, 0.0), TestBand::Care);
    // A real step past an edge still moves the band.
    assert_eq!(band(0.5 - 1e-6, 0.0), TestBand::Care);
    assert_eq!(band(1.0, 1.0 + 1e-6), TestBand::Care);
    assert_eq!(band(0.2 - 1e-6, 0.0), TestBand::Protect);
    assert_eq!(band(1e-6, 0.0), TestBand::Protect);
    assert_eq!(band(1.0, 14.4 - 1e-6), TestBand::Care);
}

#[test]
fn freeze_wins_over_protect_and_protect_wins_over_care() {
    // Little left and a fast burn: freeze, not protect.
    assert_eq!(band(0.1, 20.0), TestBand::Freeze);
    // Little left and a burn over 1: protect, not care.
    assert_eq!(band(0.1, 5.0), TestBand::Protect);
    // A spent budget with no burn now is still frozen.
    assert_eq!(band(0.0, 0.5), TestBand::Freeze);
}

#[test]
fn the_advice_keeps_the_numbers_it_was_read_from() {
    let advice = test_advice(0.35, 0.8, &TestPolicy::default());

    assert_eq!(advice.band, TestBand::Care);
    assert!((advice.budget_left - 0.35).abs() < f64::EPSILON);
    assert!((advice.burn_rate - 0.8).abs() < f64::EPSILON);
}

#[test]
fn a_budget_nearly_spent_says_only_safe_tests_fit() {
    let advice = test_advice(0.1, 0.5, &TestPolicy::default());

    assert_eq!(advice.band, TestBand::Protect);
    assert_eq!(
        advice.reason,
        "10 % of the error budget is left, under 20 %: run only safe tests and fix \
         reliability first."
    );
}

#[test]
fn each_band_gives_its_reason_with_the_numbers_that_chose_it() {
    let policy = TestPolicy::default();
    let reason =
        |budget_left: f64, burn_rate: f64| test_advice(budget_left, burn_rate, &policy).reason;

    assert_eq!(
        reason(0.62, 0.4),
        "62 % of the error budget is left and the burn rate is 0.4: chaos and load tests \
         on this SLI are affordable."
    );
    assert_eq!(
        reason(0.35, 0.4),
        "35 % of the error budget is left, under 50 %: test with care, with a small blast \
         radius and off peak."
    );
    assert_eq!(
        reason(0.8, 2.5),
        "The burn rate is 2.5, over 1: test with care, with a small blast radius and off \
         peak."
    );
    assert_eq!(
        reason(0.0, 0.0),
        "The error budget is spent: inject no fault in this environment and only verify \
         fixes."
    );
    assert_eq!(
        reason(0.9, 20.0),
        "The burn rate is 20, at least 14.4: inject no fault in this environment and only \
         verify fixes."
    );
}

#[test]
fn a_policy_moves_the_edges_of_the_bands() {
    let policy = TestPolicy {
        room_budget_left: 0.8,
        protect_budget_left: 0.4,
        care_burn_rate: 0.5,
        freeze_burn_rate: 6.0,
        freeze_holds: true,
    };
    let band = |budget_left: f64, burn_rate: f64| test_advice(budget_left, burn_rate, &policy).band;

    assert_eq!(band(0.8, 0.5), TestBand::Room);
    assert_eq!(band(0.79, 0.5), TestBand::Care);
    assert_eq!(band(0.9, 0.51), TestBand::Care);
    assert_eq!(band(0.4, 0.0), TestBand::Care);
    assert_eq!(band(0.39, 0.0), TestBand::Protect);
    assert_eq!(band(0.9, 6.0), TestBand::Freeze);
    assert_eq!(
        test_advice(0.39, 0.0, &policy).reason,
        "39 % of the error budget is left, under 40 %: run only safe tests and fix \
         reliability first."
    );
}

#[test]
fn the_advice_of_a_window_reads_its_budget_left_and_burn_rate() {
    let slo = availability(0.99, 28, &[]);
    // 8 bad of 1,000: 20 % of the budget is left, at a burn rate of 0.8.
    let series = CountSeries::daily([(DAY, counts(992, 1_000))]);
    let found = evaluate(&slo, &series, (DAY + 1) * DAY_NS);

    let advice: TestAdvice = window_advice(&found, &slo.policy()).expect("events to read");

    assert_eq!(advice.band, TestBand::Care);
    assert!((advice.budget_left - 0.2).abs() < 1e-9, "{advice:?}");
    assert!((advice.burn_rate - 0.8).abs() < 1e-9, "{advice:?}");
}

#[test]
fn a_window_with_no_event_gives_no_advice() {
    let slo = availability(0.99, 28, &[]);
    let found = evaluate(&slo, &CountSeries::daily([]), (DAY + 1) * DAY_NS);

    assert_eq!(window_advice(&found, &slo.policy()), None);
}

#[test]
fn the_band_is_written_as_a_lower_case_word() {
    let words: Vec<String> = [
        TestBand::Room,
        TestBand::Care,
        TestBand::Protect,
        TestBand::Freeze,
    ]
    .iter()
    .map(|band| {
        let json = serde_json::to_string(band).expect("a band writes as JSON");
        assert_eq!(json, format!("\"{}\"", band.as_str()));
        band.as_str().to_string()
    })
    .collect();

    assert_eq!(words, ["room", "care", "protect", "freeze"]);
}

#[test]
fn the_json_of_advice_has_its_band_reason_and_numbers() {
    let advice = test_advice(0.1, 0.5, &TestPolicy::default());

    let json = advice_json(Some(&advice));

    assert_eq!(
        json,
        serde_json::json!({
            "band": "protect",
            "reason": advice.reason,
            "budget_left": 0.1,
            "burn_rate": 0.5,
        })
    );
}

#[test]
fn the_json_of_no_advice_has_no_band_and_says_why() {
    let json = advice_json(None);

    assert_eq!(
        json,
        serde_json::json!({
            "band": null,
            "reason": NO_ADVICE,
            "budget_left": null,
            "burn_rate": null,
        })
    );
    assert_eq!(
        NO_ADVICE,
        "The window holds no event yet, so its error budget cannot be read."
    );
}
