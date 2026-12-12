//! The RTS 2024/1772 preset: each limb of the duration and service
//! downtime criterion of Art. 9(3), read on the times of an outage.

use tumult_core::compliance::LawRef;
use tumult_core::slo::{
    read_rts, supports_critical_functions, IncidentTime, Outage, RTS_2024_1772, TIME_TO_ACT_S,
};

/// An outage the page alert detects after `detect_s`, that the run saw
/// back after `recover_s`, of a service that `critical` says supports
/// critical or important functions.
fn outage(critical: Option<bool>, detect_s: f64, recover_s: f64) -> Outage {
    Outage {
        critical_service: critical,
        detected: Some((detect_s, "page".to_string())),
        time_to_act_s: TIME_TO_ACT_S,
        time_to_recover_s: recover_s,
    }
}

#[test]
fn every_limb_cites_its_paragraph_of_rts_2024_1772() {
    for limb in RTS_2024_1772 {
        let law = LawRef::parse(limb.id).unwrap_or_else(|e| panic!("{}: {e}", limb.id));
        assert_eq!(law.act().key, "rts1772", "{}", limb.id);
        assert_eq!(
            (law.article(), law.paragraph()),
            (9, Some(3)),
            "{}",
            limb.id
        );
    }
    let cited: Vec<(&str, IncidentTime, f64, bool)> = RTS_2024_1772
        .iter()
        .map(|limb| {
            (
                limb.paragraph,
                limb.measures,
                limb.over_s,
                limb.critical_services_only,
            )
        })
        .collect();
    assert_eq!(
        cited,
        [
            ("Art. 9(3)(a)", IncidentTime::Duration, 86_400.0, false),
            ("Art. 9(3)(b)", IncidentTime::Downtime, 7_200.0, true),
        ]
    );
}

#[test]
fn the_duration_limb_is_met_by_an_outage_longer_than_24_hours_of_any_service() {
    // 60 s to detect, 15 min to act and 85,441 s to recover: 86,401 s.
    let longer = read_rts(&outage(Some(false), 60.0, 85_441.0));
    let duration = &longer.limbs[0];
    assert_eq!(duration.limb, "rts1772.art9.3.a");
    assert_eq!(duration.applies, Some(true));
    assert_eq!(duration.met, Some(true));
    assert_eq!(longer.projected_downtime_s, Some(86_401.0));
    assert_eq!(longer.criterion_met, Some(true));

    // Exactly 24 hours is not longer than 24 hours.
    let exactly = read_rts(&outage(Some(false), 60.0, 85_440.0));
    assert_eq!(exactly.limbs[0].met, Some(false));
    assert_eq!(exactly.criterion_met, Some(false));
}

#[test]
fn the_downtime_limb_is_met_by_a_critical_service_down_longer_than_2_hours() {
    // 60 s to detect, 15 min to act and 6,241 s to recover: 7,201 s.
    let longer = read_rts(&outage(Some(true), 60.0, 6_241.0));
    let downtime = &longer.limbs[1];
    assert_eq!(downtime.limb, "rts1772.art9.3.b");
    assert_eq!(downtime.applies, Some(true));
    assert_eq!(downtime.met, Some(true));
    // The team had 899 s to act, one less than it took.
    assert_eq!(downtime.time_left_to_act_s, Some(899.0));
    assert_eq!(longer.limbs[0].met, Some(false));
    assert_eq!(longer.criterion_met, Some(true));

    let exactly = read_rts(&outage(Some(true), 60.0, 6_240.0));
    assert_eq!(exactly.limbs[1].met, Some(false));
    assert_eq!(exactly.limbs[1].time_left_to_act_s, Some(TIME_TO_ACT_S));
    assert_eq!(exactly.criterion_met, Some(false));
}

#[test]
fn the_downtime_limb_does_not_hold_for_a_service_that_supports_no_critical_function() {
    let reading = read_rts(&outage(Some(false), 60.0, 10_000.0));
    assert_eq!(reading.limbs[1].applies, Some(false));
    assert_eq!(reading.limbs[1].met, Some(false));
    assert_eq!(reading.criterion_met, Some(false));
}

#[test]
fn a_run_that_names_no_criticality_cannot_tell_the_downtime_limb() {
    let reading = read_rts(&outage(None, 60.0, 10_000.0));
    assert_eq!(reading.critical_service, None);
    assert_eq!(reading.limbs[1].applies, None);
    assert_eq!(reading.limbs[1].met, None);
    assert_eq!(reading.limbs[0].met, Some(false));
    assert_eq!(reading.criterion_met, None);
}

#[test]
fn an_outage_no_alert_detects_has_no_projection_and_no_time_left() {
    let reading = read_rts(&Outage {
        detected: None,
        ..outage(Some(true), 0.0, 10_000.0)
    });
    assert_eq!(reading.time_to_detect_s, None);
    assert_eq!(reading.detected_by, None);
    assert_eq!(reading.projected_downtime_s, None);
    for limb in &reading.limbs {
        assert_eq!(limb.met, None, "{}", limb.limb);
        assert_eq!(limb.time_left_to_act_s, None, "{}", limb.limb);
    }
    assert_eq!(reading.criterion_met, None);
}

#[test]
fn a_critical_or_important_target_supports_critical_functions() {
    let read = |tier: Option<&str>| supports_critical_functions(tier);
    assert_eq!(read(Some("critical")), Some(true));
    assert_eq!(read(Some("Important")), Some(true));
    assert_eq!(read(Some("standard")), Some(false));
    assert_eq!(read(None), None);
}
