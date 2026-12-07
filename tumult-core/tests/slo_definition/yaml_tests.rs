//! What the SLO file reads and what it refuses.

use std::num::NonZeroU32;
use std::time::Duration;

use tumult_core::slo::{EventSource, GoodEvents, SliKind, SloDefinition, SloError};
use tumult_core::types::NfrCriticality;

use super::common::{edited, invalid, parsed, refused, FULL, LATENCY};

#[test]
fn a_full_file_reads_into_every_part() {
    let slo = parsed(FULL);

    assert_eq!(slo.id(), "orders-availability");
    assert_eq!(slo.name(), "Orders answer");
    assert_eq!(slo.service(), "demo-app");
    assert_eq!(slo.environment(), Some("demo"));
    assert_eq!(slo.function(), Some("cif-0042"));
    assert_eq!(slo.journey(), Some("place an order"));
    assert_eq!(slo.sli().kind(), SliKind::Availability);
    assert_eq!(slo.sli().source(), &EventSource::Spans);
    assert_eq!(slo.sli().operations(), ["GET /orders", "POST /orders"]);
    assert_eq!(
        slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: Some(500)
        }
    );
    assert!((slo.target() - 0.995).abs() < 1e-12);
    assert_eq!(slo.window_days(), 28);
    assert_eq!(slo.criticality(), NfrCriticality::Blocking);
    let alerts = slo.alerting();
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].name(), "page");
    assert_eq!(alerts[0].long(), Duration::from_secs(3600));
    assert_eq!(alerts[0].short(), Duration::from_secs(300));
    assert!((alerts[0].burn_rate() - 14.4).abs() < 1e-12);
    assert_eq!(alerts[1].name(), "ticket");
    assert_eq!(alerts[1].long(), Duration::from_secs(3 * 86_400));
    assert_eq!(alerts[1].short(), Duration::from_secs(6 * 3600));
}

#[test]
fn a_minimal_latency_file_takes_the_defaults() {
    let slo = parsed(LATENCY);

    assert_eq!(slo.sli().kind(), SliKind::Latency);
    assert_eq!(
        slo.sli().source(),
        &EventSource::Metric {
            name: "http.server.request.duration".into()
        }
    );
    assert_eq!(
        slo.sli().good(),
        &GoodEvents::FastEnough {
            threshold_ms: NonZeroU32::new(300).unwrap()
        }
    );
    assert!(slo.sli().operations().is_empty());
    assert_eq!(slo.environment(), None);
    assert_eq!(slo.function(), None);
    assert_eq!(slo.journey(), None);
    assert_eq!(slo.criticality(), NfrCriticality::Major);
    assert!(slo.alerting().is_empty());
}

#[test]
fn an_availability_file_may_leave_out_the_good_block() {
    let yaml = edited(FULL, "  good:\n    http_status_below: 500\n", "");

    let slo = parsed(&yaml);

    assert_eq!(
        slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: None
        }
    );
    let text = slo.to_yaml().unwrap();
    assert!(!text.contains("good"), "an empty rule is left out:\n{text}");
}

#[test]
fn an_unknown_key_is_refused_and_named() {
    for yaml in [
        format!("{FULL}owner: team-a\n"),
        edited(FULL, "  target: 0.995", "  targett: 0.995"),
        edited(FULL, "    http_status_below: 500", "    status_not: error"),
        edited(
            FULL,
            "    burn_rate: 1\n",
            "    burn_rate: 1\n    severity: low\n",
        ),
    ] {
        let SloError::Yaml(message) = refused(&yaml) else {
            panic!("an unknown key must be a read error:\n{yaml}");
        };
        assert!(message.contains("unknown field"), "{message}");
    }
}

#[test]
fn a_key_written_twice_is_refused() {
    let SloError::Yaml(message) = refused(&format!("{FULL}id: again\n")) else {
        panic!("a key written twice must be a read error");
    };

    assert!(message.contains("duplicate"), "{message}");
}

#[test]
fn text_that_is_not_an_slo_is_a_read_error() {
    for yaml in ["", "id: [", "- a\n- b\n", &edited(FULL, "28", "four weeks")] {
        let error = refused(yaml);

        assert!(matches!(error, SloError::Yaml(_)), "{error}");
        assert!(error.to_string().starts_with("cannot read the SLO file: "));
    }
}

#[test]
fn a_broken_rule_is_reported_as_an_invalid_slo() {
    let error = refused(&edited(FULL, "0.995", "1"));

    assert!(error
        .to_string()
        .starts_with("invalid SLO: objective.target"));
}

#[test]
fn a_target_must_be_above_0_and_below_1() {
    for target in ["0", "1", "1.5", "-0.1", ".nan", ".inf", "-.inf"] {
        let message = invalid(&edited(FULL, "0.995", target));

        assert!(
            message.starts_with("objective.target"),
            "{target}: {message}"
        );
    }
    // The latency file has no alert, whose burn rate a low target could not reach.
    for target in ["0.000001", "0.5", "0.999999"] {
        let slo = parsed(&edited(LATENCY, "0.99", target));

        assert!((slo.target() - target.parse::<f64>().unwrap()).abs() < 1e-15);
    }
}

#[test]
fn a_window_is_1_to_90_days() {
    for days in ["0", "91", "365"] {
        let message = invalid(&edited(
            FULL,
            "window_days: 28",
            &format!("window_days: {days}"),
        ));

        assert!(
            message.starts_with("objective.window_days"),
            "{days}: {message}"
        );
    }
    let one_day = edited(FULL, "window_days: 28", "window_days: 1");
    let one_day = edited(&one_day, "long: 3d", "long: 1d");
    assert_eq!(parsed(&one_day).window_days(), 1);
    assert_eq!(
        parsed(&edited(FULL, "window_days: 28", "window_days: 90")).window_days(),
        90
    );
}

#[test]
fn an_id_is_lower_case_groups_of_at_most_63_characters() {
    let longest = format!("a{}", "b".repeat(62));
    for id in ["orders", "a", "a1-b2-c3", longest.as_str()] {
        assert_eq!(parsed(&edited(FULL, "orders-availability", id)).id(), id);
    }
    let too_long = format!("a{}", "b".repeat(63));
    for id in [
        "Orders",
        "1orders",
        "orders--a",
        "orders-",
        "or_ders",
        "\"\"",
        &too_long,
    ] {
        let message = invalid(&edited(FULL, "orders-availability", id));

        assert!(message.starts_with("id "), "{id}: {message}");
    }
}

#[test]
fn a_text_field_must_not_be_blank_or_padded() {
    for (old, new, field) in [
        ("name: Orders answer", "name: \"\"", "name"),
        ("name: Orders answer", "name: \" Orders\"", "name"),
        ("service: demo-app", "service: \"  \"", "service"),
        ("environment: demo", "environment: \"\"", "environment"),
        ("journey: place an order", "journey: \"place \"", "journey"),
    ] {
        let message = invalid(&edited(FULL, old, new));

        assert!(message.starts_with(field), "{new}: {message}");
    }
}

#[test]
fn a_function_must_be_a_canonical_entity_id() {
    let message = invalid(&edited(FULL, "cif-0042", "CF-0042"));

    assert!(message.starts_with("function"), "{message}");
    assert!(message.contains("CF-0042"), "{message}");
}

#[test]
fn an_operation_must_be_named_once_and_not_be_blank() {
    let blank = invalid(&edited(FULL, "POST /orders", "\"\""));
    assert!(blank.starts_with("sli.operations"), "{blank}");

    let twice = invalid(&edited(FULL, "POST /orders", "GET /orders"));
    assert!(twice.starts_with("sli.operations"), "{twice}");
    assert!(twice.contains("GET /orders"), "{twice}");
}

#[test]
fn a_latency_sli_needs_a_threshold_of_at_least_1_ms() {
    let missing = invalid(&edited(LATENCY, "    threshold_ms: 300\n", "    {}\n"));
    assert!(missing.starts_with("sli.good.threshold_ms"), "{missing}");

    let zero = invalid(&edited(LATENCY, "threshold_ms: 300", "threshold_ms: 0"));
    assert!(zero.starts_with("sli.good.threshold_ms"), "{zero}");

    let one = parsed(&edited(LATENCY, "threshold_ms: 300", "threshold_ms: 1"));
    assert_eq!(
        one.sli().good(),
        &GoodEvents::FastEnough {
            threshold_ms: NonZeroU32::MIN
        }
    );
}

#[test]
fn each_kind_refuses_the_rule_of_the_other() {
    let threshold = invalid(&edited(FULL, "http_status_below: 500", "threshold_ms: 300"));
    assert!(
        threshold.starts_with("sli.good.threshold_ms"),
        "{threshold}"
    );

    let status = invalid(&edited(
        LATENCY,
        "threshold_ms: 300",
        "threshold_ms: 300\n    http_status_below: 500",
    ));
    assert!(status.starts_with("sli.good.http_status_below"), "{status}");
}

#[test]
fn an_availability_sli_over_a_metric_needs_a_status_bound() {
    let yaml = edited(
        FULL,
        "source: spans",
        "source: metric\n  metric: http.server.request.duration",
    );

    let message = invalid(&edited(&yaml, "  good:\n    http_status_below: 500\n", ""));

    assert!(
        message.starts_with("sli.good.http_status_below"),
        "{message}"
    );
    assert_eq!(
        parsed(&yaml).sli().good(),
        &GoodEvents::Available {
            http_status_below: Some(500)
        }
    );
}

#[test]
fn a_metric_is_named_only_for_a_metric_source() {
    let on_spans = invalid(&edited(
        FULL,
        "source: spans",
        "source: spans\n  metric: x.y",
    ));
    assert!(on_spans.starts_with("sli.metric"), "{on_spans}");

    let unnamed = invalid(&edited(
        LATENCY,
        "  metric: http.server.request.duration\n",
        "",
    ));
    assert!(unnamed.starts_with("sli.metric"), "{unnamed}");

    let blank = invalid(&edited(
        LATENCY,
        "metric: http.server.request.duration",
        "metric: \"\"",
    ));
    assert!(blank.starts_with("sli.metric"), "{blank}");
}

#[test]
fn a_status_bound_is_101_to_599() {
    for status in ["100", "600"] {
        let message = invalid(&edited(FULL, "below: 500", &format!("below: {status}")));

        assert!(
            message.starts_with("sli.good.http_status_below"),
            "{status}: {message}"
        );
    }
    for status in [101, 599] {
        let slo = parsed(&edited(FULL, "below: 500", &format!("below: {status}")));

        assert_eq!(
            slo.sli().good(),
            &GoodEvents::Available {
                http_status_below: Some(status)
            }
        );
    }
}

#[test]
fn an_alert_window_is_whole_minutes_hours_or_days() {
    for (text, seconds) in [("90m", 5400), ("2h", 7200), ("2d", 172_800)] {
        let slo = parsed(&edited(FULL, "long: 1h", &format!("long: {text}")));

        assert_eq!(slo.alerting()[0].long(), Duration::from_secs(seconds));
    }
    for text in [
        "0m",
        "1x",
        "h",
        "5",
        "+5m",
        "1.5h",
        "-1h",
        "1 h",
        "",
        "999999999999999d",
        "99999999999999999999d",
    ] {
        let message = invalid(&edited(FULL, "short: 5m", &format!("short: \"{text}\"")));

        assert!(
            message.starts_with("alerting 'page': short"),
            "{text}: {message}"
        );
    }
}

#[test]
fn an_alert_short_window_is_shorter_than_its_long_window() {
    let equal = invalid(&edited(FULL, "short: 5m", "short: 60m"));
    assert!(equal.contains("short"), "{equal}");

    let longer = invalid(&edited(FULL, "short: 5m", "short: 2h"));
    assert!(longer.starts_with("alerting 'page'"), "{longer}");

    assert_eq!(
        parsed(&edited(FULL, "short: 5m", "short: 59m")).alerting()[0].short(),
        Duration::from_secs(59 * 60)
    );
}

#[test]
fn an_alert_long_window_fits_in_the_slo_window() {
    let message = invalid(&edited(FULL, "long: 3d", "long: 29d"));
    assert!(message.starts_with("alerting 'ticket': long"), "{message}");

    let whole = parsed(&edited(FULL, "long: 3d", "long: 28d"));
    assert_eq!(whole.alerting()[1].long(), Duration::from_secs(28 * 86_400));
}

#[test]
fn an_alert_has_a_name_given_once() {
    let blank = invalid(&edited(FULL, "name: page", "name: \"\""));
    assert!(blank.starts_with("alerting[0].name"), "{blank}");

    let twice = invalid(&edited(FULL, "name: ticket", "name: page"));
    assert!(twice.contains("'page'"), "{twice}");
}

#[test]
fn a_burn_rate_is_above_0_and_reachable() {
    for rate in ["0", "-1", ".nan", ".inf"] {
        let message = invalid(&edited(
            FULL,
            "burn_rate: 14.4",
            &format!("burn_rate: {rate}"),
        ));

        assert!(
            message.starts_with("alerting 'page': burn_rate"),
            "{rate}: {message}"
        );
    }
    // At 0.99 every event bad burns the budget 100 times as fast as allowed.
    let ninety_nine = edited(FULL, "0.995", "0.99");
    let highest = parsed(&edited(&ninety_nine, "burn_rate: 14.4", "burn_rate: 100"));
    assert!((highest.alerting()[0].burn_rate() - 100.0).abs() < 1e-12);

    let message = invalid(&edited(
        &ninety_nine,
        "burn_rate: 14.4",
        "burn_rate: 100.001",
    ));
    assert!(
        message.starts_with("alerting 'page': burn_rate"),
        "{message}"
    );
    assert!(message.contains("100"), "{message}");
}

#[test]
fn a_definition_round_trips_through_its_yaml() {
    for yaml in [FULL, LATENCY] {
        let slo = parsed(yaml);

        let text = slo.to_yaml().unwrap();

        assert_eq!(parsed(&text), slo, "{text}");
    }
    let text = parsed(FULL).to_yaml().unwrap();
    assert!(text.contains("long: 1h"), "{text}");
    assert!(text.contains("short: 6h"), "{text}");
    assert!(text.contains("criticality: blocking"), "{text}");
}

#[test]
fn a_definition_round_trips_through_json_and_json_is_checked_too() {
    let slo = parsed(FULL);

    let json = serde_json::to_string(&slo).unwrap();

    assert_eq!(serde_json::from_str::<SloDefinition>(&json).unwrap(), slo);
    let broken = json.replace("\"window_days\":28", "\"window_days\":0");
    assert_ne!(broken, json);
    let error = serde_json::from_str::<SloDefinition>(&broken).unwrap_err();
    assert!(
        error.to_string().contains("objective.window_days"),
        "{error}"
    );
}
