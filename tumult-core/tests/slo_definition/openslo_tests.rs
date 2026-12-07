//! The `OpenSLO` v1 form of an SLO: what Tumult writes, and what it reads back.

use serde_yaml::Value;
use tumult_core::slo::{GoodEvents, SliKind, SloDefinition, SloError};
use tumult_core::types::NfrCriticality;

use super::common::{edited, parsed, FULL, LATENCY};

/// A latency SLO as a person writes it in `OpenSLO`, with no Tumult annotations.
const HAND: &str = "\
apiVersion: openslo/v1
kind: SLO
metadata:
  name: checkout-latency
spec:
  service: checkout
  indicator:
    metadata:
      name: checkout-latency-sli
    spec:
      ratioMetric:
        counter: true
        good:
          metricSource:
            type: Tumult
            spec:
              kind: latency
              source: spans
              operations: [POST /checkout]
              good:
                threshold_ms: 250
        total:
          metricSource:
            type: Tumult
            spec:
              source: spans
              operations: [POST /checkout]
  timeWindow:
    - duration: 4w
      isRolling: true
  budgetingMethod: Occurrences
  objectives:
    - targetPercent: 99.5
";

fn imported(text: &str) -> SloDefinition {
    SloDefinition::from_openslo(text).unwrap_or_else(|e| panic!("{e}:\n{text}"))
}

fn refusal(text: &str) -> SloError {
    match SloDefinition::from_openslo(text) {
        Ok(slo) => panic!("imported '{}':\n{text}", slo.id()),
        Err(e) => e,
    }
}

/// The message of an import refused as a part Tumult does not support.
fn unsupported(text: &str) -> String {
    match refusal(text) {
        SloError::Unsupported(message) => message,
        other => panic!("expected an unsupported part, got: {other}"),
    }
}

fn at<'a>(value: &'a Value, path: &[&str]) -> &'a Value {
    path.iter()
        .fold(value, |v, key| match key.parse::<usize>() {
            Ok(index) => &v[index],
            Err(_) => &v[*key],
        })
}

#[test]
fn an_slo_exports_as_an_openslo_v1_ratio_slo() {
    let text = parsed(FULL).to_openslo().unwrap();
    let doc: Value = serde_yaml::from_str(&text).unwrap();

    assert_eq!(at(&doc, &["apiVersion"]), "openslo/v1");
    assert_eq!(at(&doc, &["kind"]), "SLO");
    assert_eq!(at(&doc, &["metadata", "name"]), "orders-availability");
    assert_eq!(at(&doc, &["metadata", "displayName"]), "Orders answer");
    assert_eq!(at(&doc, &["spec", "service"]), "demo-app");
    assert_eq!(at(&doc, &["spec", "budgetingMethod"]), "Occurrences");
    assert_eq!(at(&doc, &["spec", "timeWindow", "0", "duration"]), "28d");
    assert_eq!(
        at(&doc, &["spec", "timeWindow", "0", "isRolling"]).as_bool(),
        Some(true)
    );
    assert_eq!(at(&doc, &["spec", "objectives", "0", "target"]), 0.995);
    let ratio = at(&doc, &["spec", "indicator", "spec", "ratioMetric"]);
    assert_eq!(at(ratio, &["counter"]).as_bool(), Some(true));
    assert_eq!(at(ratio, &["good", "metricSource", "type"]), "Tumult");
    assert_eq!(at(ratio, &["total", "metricSource", "type"]), "Tumult");
    let good = at(ratio, &["good", "metricSource", "spec"]);
    assert_eq!(at(good, &["kind"]), "availability");
    assert_eq!(at(good, &["good", "http_status_below"]), 500);
    let total = at(ratio, &["total", "metricSource", "spec"]);
    assert_eq!(at(total, &["source"]), "spans");
    assert_eq!(at(total, &["operations", "1"]), "POST /orders");
    assert!(at(total, &["good"]).is_null(), "{text}");
    let notes = at(&doc, &["metadata", "annotations"]);
    assert_eq!(at(notes, &["tumult.rs/environment"]), "demo");
    assert_eq!(at(notes, &["tumult.rs/function"]), "cif-0042");
    assert_eq!(at(notes, &["tumult.rs/journey"]), "place an order");
    assert_eq!(at(notes, &["tumult.rs/criticality"]), "blocking");
    let alerting = at(notes, &["tumult.rs/alerting"]).as_str().unwrap();
    assert!(alerting.contains("\"name\":\"ticket\""), "{alerting}");
}

#[test]
fn an_exported_slo_imports_to_the_same_definition() {
    for yaml in [FULL, LATENCY] {
        let slo = parsed(yaml);

        let text = slo.to_openslo().unwrap();

        assert_eq!(imported(&text), slo, "{text}");
    }
}

#[test]
fn an_slo_with_no_optional_part_exports_no_annotation_but_its_criticality() {
    let text = parsed(LATENCY).to_openslo().unwrap();
    let doc: Value = serde_yaml::from_str(&text).unwrap();

    let notes = at(&doc, &["metadata", "annotations"]).as_mapping().unwrap();
    assert_eq!(notes.len(), 1, "{text}");
    assert_eq!(notes["tumult.rs/criticality"], "major");
}

#[test]
fn a_hand_written_openslo_file_imports_with_the_defaults() {
    let slo = imported(HAND);

    assert_eq!(slo.id(), "checkout-latency");
    assert_eq!(slo.name(), "checkout-latency");
    assert_eq!(slo.service(), "checkout");
    assert_eq!(slo.sli().kind(), SliKind::Latency);
    assert_eq!(slo.sli().operations(), ["POST /checkout"]);
    assert!(
        matches!(slo.sli().good(), GoodEvents::FastEnough { threshold_ms } if threshold_ms.get() == 250)
    );
    assert_eq!(slo.window_days(), 28);
    assert!((slo.target() - 0.995).abs() < 1e-12);
    assert_eq!(slo.criticality(), NfrCriticality::Major);
    assert!(slo.alerting().is_empty());
    assert_eq!(slo.environment(), None);
}

#[test]
fn a_target_is_read_as_a_share_or_as_a_percent() {
    let share = imported(&edited(HAND, "targetPercent: 99.5", "target: 0.98"));
    assert!((share.target() - 0.98).abs() < 1e-12);

    let percent = imported(&edited(HAND, "99.5", "90"));
    assert!((percent.target() - 0.9).abs() < 1e-12);
}

#[test]
fn a_window_is_read_in_whole_days_or_weeks() {
    assert_eq!(imported(&edited(HAND, "4w", "30d")).window_days(), 30);
    assert_eq!(imported(&edited(HAND, "4w", "1w")).window_days(), 7);
    for duration in ["1M", "24h", "1Q", "w", "1.5w", "+2w", "99999999999w"] {
        let message = unsupported(&edited(HAND, "4w", duration));

        assert!(message.starts_with("timeWindow"), "{duration}: {message}");
        assert!(message.contains("days"), "{duration}: {message}");
    }
}

#[test]
fn an_import_checks_the_rules_of_an_slo() {
    let error = refusal(&edited(HAND, "99.5", "100"));
    assert!(
        matches!(&error, SloError::Invalid(m) if m.starts_with("objective.target")),
        "{error}"
    );

    let error = refusal(&edited(HAND, "4w", "13w"));
    assert!(
        matches!(&error, SloError::Invalid(m) if m.starts_with("objective.window_days")),
        "{error}"
    );

    let error = refusal(&edited(
        HAND,
        "name: checkout-latency\n",
        "name: Checkout\n",
    ));
    assert!(
        matches!(&error, SloError::Invalid(m) if m.starts_with("id ")),
        "{error}"
    );
}

#[test]
fn another_version_or_kind_is_refused_by_name() {
    let version = unsupported(&edited(HAND, "openslo/v1", "openslo/v1alpha"));
    assert!(version.contains("openslo/v1alpha"), "{version}");

    let kind = unsupported("apiVersion: openslo/v1\nkind: SLI\nmetadata:\n  name: a\nspec: {}\n");
    assert!(kind.contains("SLI"), "{kind}");
}

#[test]
fn only_occurrences_budgeting_is_supported() {
    let message = unsupported(&edited(HAND, "Occurrences", "Timeslices"));

    assert!(message.contains("Timeslices"), "{message}");
    assert!(message.contains("Occurrences"), "{message}");
}

#[test]
fn only_one_rolling_window_is_supported() {
    let fixed = unsupported(&edited(HAND, "isRolling: true", "isRolling: false"));
    assert!(fixed.contains("rolling"), "{fixed}");

    let two = unsupported(&edited(
        HAND,
        "      isRolling: true\n",
        "      isRolling: true\n    - duration: 1w\n      isRolling: true\n",
    ));
    assert!(two.contains("one"), "{two}");

    let none = unsupported(&edited(
        HAND,
        "    - duration: 4w\n      isRolling: true\n",
        "    []\n",
    ));
    assert!(none.contains("one"), "{none}");

    let calendar = refusal(&edited(
        HAND,
        "      isRolling: true",
        "      calendar: {startTime: 2026-01-01 00:00:00, timeZone: UTC}",
    ));
    assert!(matches!(calendar, SloError::Yaml(_)), "{calendar}");
    assert!(calendar.to_string().contains("calendar"), "{calendar}");
    assert!(calendar.to_string().contains("rolling"), "{calendar}");
}

#[test]
fn exactly_one_objective_with_one_target_is_supported() {
    let two = unsupported(&edited(
        HAND,
        "    - targetPercent: 99.5\n",
        "    - target: 0.9\n    - target: 0.99\n",
    ));
    assert!(two.starts_with("objectives"), "{two}");

    let both = unsupported(&edited(
        HAND,
        "targetPercent: 99.5",
        "targetPercent: 99.5\n      target: 0.995",
    ));
    assert!(both.starts_with("objectives"), "{both}");

    let neither = unsupported(&edited(HAND, "    - targetPercent: 99.5\n", "    - {}\n"));
    assert!(neither.starts_with("objectives"), "{neither}");
}

#[test]
fn a_metric_source_of_another_type_is_refused_by_name() {
    let message = unsupported(&HAND.replacen("type: Tumult", "type: Prometheus", 1));
    assert!(message.contains("Prometheus"), "{message}");
    assert!(message.contains("Tumult"), "{message}");

    let total = unsupported(&format!(
        "{}type: Datadog{}",
        &HAND[..HAND.rfind("type: Tumult").unwrap()],
        &HAND[HAND.rfind("type: Tumult").unwrap() + "type: Tumult".len()..],
    ));
    assert!(total.contains("Datadog"), "{total}");
}

#[test]
fn good_and_total_must_read_the_same_events() {
    let text = format!(
        "{}operations: [GET /cart]{}",
        &HAND[..HAND.rfind("operations: [POST /checkout]").unwrap()],
        &HAND[HAND.rfind("operations: [POST /checkout]").unwrap()
            + "operations: [POST /checkout]".len()..],
    );

    let message = unsupported(&text);

    assert!(message.contains("same events"), "{message}");
}

#[test]
fn a_ratio_of_gauges_is_refused() {
    let message = unsupported(&edited(HAND, "counter: true", "counter: false"));

    assert!(message.contains("counter"), "{message}");
}

#[test]
fn an_annotation_tumult_does_not_know_is_refused_by_name() {
    for key in ["example.com/owner", "tumult.rs/owner"] {
        let text = edited(
            HAND,
            "  name: checkout-latency\n",
            &format!("  name: checkout-latency\n  annotations:\n    {key}: x\n"),
        );

        let message = unsupported(&text);

        assert!(message.contains(key), "{message}");
    }
}

#[test]
fn a_bad_annotation_value_is_refused() {
    for (key, value) in [
        ("tumult.rs/criticality", "urgent"),
        ("tumult.rs/alerting", "page at 1h"),
        ("tumult.rs/alerting", "[{\"name\": \"page\"}]"),
    ] {
        let text = edited(
            HAND,
            "  name: checkout-latency\n",
            &format!("  name: checkout-latency\n  annotations:\n    {key}: '{value}'\n"),
        );

        let error = refusal(&text);

        assert!(
            matches!(&error, SloError::Invalid(m) if m.contains(key)),
            "{error}"
        );
    }
}

#[test]
fn a_part_outside_the_subset_names_the_subset() {
    for text in [
        edited(
            HAND,
            "  name: checkout-latency\n",
            "  name: checkout-latency\n  labels: {team: a}\n",
        ),
        edited(HAND, "ratioMetric:", "thresholdMetric:"),
        edited(
            HAND,
            "  service: checkout\n",
            "  service: checkout\n  description: d\n",
        ),
        format!("{HAND}---\n{HAND}"),
        "kind: SLO\n".to_string(),
    ] {
        let error = refusal(&text);

        assert!(matches!(error, SloError::Yaml(_)), "{error}");
        assert!(
            error
                .to_string()
                .contains("Tumult reads one openslo/v1 SLO"),
            "{error}"
        );
    }
}
