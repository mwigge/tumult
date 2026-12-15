//! The `policy` block of an SLO file: the thresholds of its test advice.

use tumult_core::slo::{SloDefinition, TestPolicy};

use super::common::{edited, invalid, parsed, refused, FULL, LATENCY};

/// `LATENCY` with the policy block `block` added at its end.
fn with_policy(block: &str) -> String {
    format!("{LATENCY}policy:\n{block}")
}

#[test]
fn a_file_without_a_policy_takes_the_default_thresholds() {
    let slo = parsed(FULL);

    assert_eq!(slo.policy(), TestPolicy::default());
    let policy = TestPolicy::default();
    assert!((policy.room_budget_left - 0.5).abs() < f64::EPSILON);
    assert!((policy.protect_budget_left - 0.2).abs() < f64::EPSILON);
    assert!((policy.care_burn_rate - 1.0).abs() < f64::EPSILON);
    assert!((policy.freeze_burn_rate - 14.4).abs() < f64::EPSILON);
    assert!(!policy.freeze_holds);
}

#[test]
fn a_file_without_a_policy_writes_no_policy_so_a_stored_slo_keeps_its_text() {
    let slo = parsed(FULL);

    let yaml = slo.to_yaml().unwrap();
    let json = serde_json::to_string(&slo).unwrap();

    assert!(!yaml.contains("policy"), "{yaml}");
    assert!(!json.contains("policy"), "{json}");
}

#[test]
fn a_policy_block_sets_the_thresholds_it_names_and_keeps_the_others() {
    let slo = parsed(&with_policy(
        "  protect_budget_left: 0.3\n  freeze_holds: true\n",
    ));

    let policy = slo.policy();

    assert!((policy.protect_budget_left - 0.3).abs() < f64::EPSILON);
    assert!(policy.freeze_holds);
    assert!((policy.room_budget_left - 0.5).abs() < f64::EPSILON);
    assert!((policy.care_burn_rate - 1.0).abs() < f64::EPSILON);
    assert!((policy.freeze_burn_rate - 14.4).abs() < f64::EPSILON);
}

#[test]
fn an_unknown_key_of_the_policy_is_refused_and_named() {
    let error = refused(&with_policy("  freeze_hold: true\n")).to_string();

    assert!(error.contains("freeze_hold"), "{error}");
}

#[test]
fn a_budget_threshold_is_a_share_above_0_and_at_most_1() {
    for (block, field) in [
        ("  room_budget_left: 0\n", "policy.room_budget_left"),
        ("  room_budget_left: 1.5\n", "policy.room_budget_left"),
        ("  protect_budget_left: 0\n", "policy.protect_budget_left"),
        (
            "  protect_budget_left: -0.1\n",
            "policy.protect_budget_left",
        ),
    ] {
        let message = invalid(&with_policy(block));

        assert!(message.starts_with(field), "{block}: {message}");
        assert!(message.contains("above 0 and at most 1"), "{message}");
    }
    let slo = parsed(&with_policy("  room_budget_left: 1\n"));
    assert!((slo.policy().room_budget_left - 1.0).abs() < f64::EPSILON);
}

#[test]
fn the_protect_threshold_must_be_below_the_room_threshold() {
    let message = invalid(&with_policy(
        "  room_budget_left: 0.3\n  protect_budget_left: 0.3\n",
    ));

    assert_eq!(
        message,
        "policy.protect_budget_left (0.3) must be below policy.room_budget_left (0.3)"
    );
    parsed(&with_policy(
        "  room_budget_left: 0.3\n  protect_budget_left: 0.29\n",
    ));
}

#[test]
fn a_burn_rate_threshold_is_above_0() {
    for (block, field) in [
        ("  care_burn_rate: 0\n", "policy.care_burn_rate"),
        ("  freeze_burn_rate: -2\n", "policy.freeze_burn_rate"),
    ] {
        let message = invalid(&with_policy(block));

        assert!(message.starts_with(field), "{block}: {message}");
        assert!(message.contains("above 0"), "{message}");
    }
}

#[test]
fn the_care_burn_rate_must_be_below_the_freeze_burn_rate() {
    let message = invalid(&with_policy("  care_burn_rate: 6\n  freeze_burn_rate: 6\n"));

    assert_eq!(
        message,
        "policy.care_burn_rate (6) must be below policy.freeze_burn_rate (6)"
    );
    parsed(&with_policy(
        "  care_burn_rate: 5.9\n  freeze_burn_rate: 6\n",
    ));
}

#[test]
fn a_policy_round_trips_through_yaml_json_and_openslo() {
    let yaml = with_policy(
        "  room_budget_left: 0.7\n  protect_budget_left: 0.25\n  care_burn_rate: 2\n  \
         freeze_burn_rate: 10\n  freeze_holds: true\n",
    );
    let slo = parsed(&yaml);

    let written = slo.to_yaml().unwrap();
    let json = serde_json::to_string(&slo).unwrap();
    let openslo = slo.to_openslo().unwrap();

    assert_eq!(parsed(&written), slo, "{written}");
    assert!(written.contains("freeze_holds: true"), "{written}");
    assert_eq!(serde_json::from_str::<SloDefinition>(&json).unwrap(), slo);
    assert!(openslo.contains("tumult.rs/policy"), "{openslo}");
    assert_eq!(
        SloDefinition::from_openslo(&openslo).unwrap(),
        slo,
        "{openslo}"
    );
}

#[test]
fn a_policy_in_json_is_checked_too() {
    let slo = parsed(&with_policy("  protect_budget_left: 0.3\n"));
    let json = serde_json::to_string(&slo).unwrap();

    let broken = edited(
        &json,
        "\"protect_budget_left\":0.3",
        "\"protect_budget_left\":0.9",
    );
    let error = serde_json::from_str::<SloDefinition>(&broken).unwrap_err();

    assert!(
        error.to_string().contains("policy.protect_budget_left"),
        "{error}"
    );
}

#[test]
fn an_openslo_policy_that_is_not_a_policy_is_refused() {
    let text = parsed(&with_policy("  freeze_holds: true\n"))
        .to_openslo()
        .unwrap();
    let start = text
        .find("tumult.rs/policy:")
        .expect("the policy annotation");
    let line_end = start + text[start..].find('\n').expect("a line end");
    let broken = format!(
        "{}tumult.rs/policy: 'not json'{}",
        &text[..start],
        &text[line_end..]
    );

    let error = SloDefinition::from_openslo(&broken)
        .unwrap_err()
        .to_string();

    assert!(error.contains("tumult.rs/policy"), "{error}");
}
