//! What a run did to the SLOs its objectives name: the error budget it
//! burned, the outage it saw and how that outage reads against the RTS
//! 2024/1772 preset.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tumult_core::journal::{encode_journal, read_journal};
use tumult_core::slo::{
    check_named, evaluate, metrics_naming, note_advice_at_start, probes_to_read, run_events,
    run_impacts, test_advice, SloDefinition, SloImpact, TestBand, TestPolicy, TIME_TO_ACT_S,
};
use tumult_core::types::{
    Journal, NfrCriticality, NfrKind, NfrObjective, NfrOperator, NfrState, NfrVerdict,
    ObjectiveOutcome, ProbeSample, SamplePhase,
};

use super::common::{assert_close, availability, parsed, MINUTE_NS};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/slo")
        .join(name)
}

/// The journal of a run whose orders database stopped for almost two
/// hours, and the SLO of its orders.
fn two_hour_outage() -> (Journal, SloDefinition) {
    let journal =
        read_journal(&fixture("orders-down-two-hours.journal.toon")).expect("the fixture journal");
    let text =
        std::fs::read_to_string(fixture("orders-availability.slo.yaml")).expect("the fixture SLO");
    (journal, parsed(&text))
}

/// An objective `id` on `metric` that names the SLO `slo`.
fn objective(id: &str, metric: &str, slo: &str) -> NfrObjective {
    NfrObjective {
        id: id.to_string(),
        kind: NfrKind::ErrorRate,
        metric: metric.to_string(),
        operator: NfrOperator::Lte,
        threshold: 0.001,
        window_s: None,
        criticality: NfrCriticality::Major,
        description: None,
        slo: Some(slo.to_string()),
    }
}

/// A run of the fixture with only these samples of the probe `orders`,
/// one a minute from its start, each passing when `true`, and that ends
/// a minute after the last one.
fn run_of(passed: &[bool]) -> Journal {
    let (mut journal, _) = two_hour_outage();
    journal.probe_samples = passed
        .iter()
        .zip(0_i64..)
        .map(|(ok, minute)| ProbeSample {
            probe: "orders".to_string(),
            phase: SamplePhase::During,
            ts_ns: journal.started_at_ns + minute * MINUTE_NS,
            duration_ms: 10,
            ok: *ok,
            reading: None,
        })
        .collect();
    let minutes = i64::try_from(passed.len()).expect("a short run");
    journal.ended_at_ns = journal.started_at_ns + minutes * MINUTE_NS;
    journal
}

/// `count` samples that each pass when `ok`.
fn samples(ok: bool, count: usize) -> Vec<bool> {
    vec![ok; count]
}

/// The one impact of `journal` on `slo`, read by an objective on the
/// error rate of the probe `orders`.
fn impact_on(journal: &Journal, slo: &SloDefinition) -> SloImpact {
    let objectives = [objective("orders-up", "probe.orders.error_rate", slo.id())];
    let mut impacts = run_impacts(journal, &objectives, std::slice::from_ref(slo));
    assert_eq!(impacts.len(), 1, "{impacts:?}");
    impacts.remove(0)
}

#[test]
fn a_run_naming_an_slo_it_was_not_given_is_refused_with_the_name() {
    let known = availability(0.99, 28, &[]);
    let objectives = [
        objective(
            "orders-up",
            "probe.orders.error_rate",
            "orders-availability",
        ),
        objective("checkout-up", "during.error_rate", "checkout-availability"),
    ];

    let refused = check_named(&objectives, std::slice::from_ref(&known)).unwrap_err();

    assert_eq!(refused.slo, "checkout-availability");
    assert_eq!(refused.objective, "checkout-up");
    assert!(
        refused.to_string().contains("SLO checkout-availability"),
        "{refused}"
    );
    assert!(check_named(&objectives[..1], &[known]).is_ok());
}

#[test]
fn the_budget_a_run_burned_is_its_burn_rate_over_the_share_of_the_window_it_covers() {
    // 60 samples, the last 6 bad: a burn rate of 10 at 99 %, for an hour
    // of a 28-day window.
    let mut passed = samples(true, 54);
    passed.extend(samples(false, 6));
    let journal = run_of(&passed);
    let slo = availability(0.99, 28, &[]);

    let impact = impact_on(&journal, &slo);

    assert_eq!((impact.bad_events, impact.valid_events), (6, 60));
    assert_close(impact.burn_rate, 10.0, "burn rate");
    assert_close(
        impact.budget_burned,
        10.0 * 60.0 / (28.0 * 1_440.0),
        "budget burned",
    );
    assert_eq!(impact.objectives, ["orders-up"]);
    assert_eq!(impact.probes, ["orders"]);
    assert_eq!((impact.target, impact.window_days), (0.99, 28));
}

#[test]
fn an_outage_runs_from_the_first_bad_event_to_the_first_good_one_after_the_last() {
    let mut passed = samples(true, 10);
    passed.extend(samples(false, 10));
    passed.extend(samples(true, 10));
    let journal = run_of(&passed);

    let impact = impact_on(&journal, &availability(0.99, 28, &[]));

    assert_close(impact.downtime_seen_s, 600.0, "downtime seen");
    assert_eq!(impact.recovered, Some(true));
    let rts = impact.rts.expect("an outage has a reading");
    assert_close(Some(rts.time_to_recover_s), 600.0, "time to recover");
}

#[test]
fn an_outage_the_run_never_saw_end_lasts_to_the_end_of_the_run() {
    let mut passed = samples(true, 10);
    passed.extend(samples(false, 5));
    let journal = run_of(&passed);

    let impact = impact_on(&journal, &availability(0.99, 28, &[]));

    // Bad from minute 10, and the run ends at minute 15.
    assert_close(impact.downtime_seen_s, 300.0, "downtime seen");
    assert_eq!(impact.recovered, Some(false));
}

#[test]
fn bad_events_within_what_the_target_allows_are_no_outage() {
    // Two bad samples 20 minutes apart: 2 of 21 events, under the 10 % a
    // target of 90 % allows.
    let mut passed = samples(true, 30);
    passed[5] = false;
    passed[25] = false;
    let journal = run_of(&passed);

    let impact = impact_on(&journal, &availability(0.9, 28, &[]));

    assert_eq!(impact.bad_events, 2);
    assert_eq!(impact.downtime_seen_s, Some(0.0));
    assert_eq!(impact.recovered, None);
    assert_eq!(impact.rts, None);
}

#[test]
fn a_run_without_a_sample_of_the_slo_has_no_budget_and_no_downtime() {
    let mut journal = run_of(&samples(false, 5));
    for sample in &mut journal.probe_samples {
        sample.probe = "payments".to_string();
    }

    let impact = impact_on(&journal, &availability(0.99, 28, &[]));

    assert_eq!((impact.bad_events, impact.valid_events), (0, 0));
    assert_eq!(impact.burn_rate, None);
    assert_eq!(impact.budget_burned, None);
    assert_eq!(impact.downtime_seen_s, None);
    assert_eq!(impact.rts, None);
}

#[test]
fn a_run_whose_samples_cover_no_time_cannot_tell_the_budget_it_burned() {
    // One bad sample at the very end of the run: a burn rate, but no time
    // to spread it over.
    let mut journal = run_of(&[false]);
    journal.ended_at_ns = journal.started_at_ns;

    let impact = impact_on(&journal, &availability(0.99, 28, &[]));

    assert_close(impact.burn_rate, 100.0, "burn rate");
    assert_eq!(impact.budget_burned, None);
}

#[test]
fn the_first_alert_to_fire_on_a_full_outage_detects_it() {
    // At 99.9 % a full outage burns at 1000. The page alert fires after
    // 14.4 x 1 h / 1000 = 51.84 s; the ticket alert after 1 x 3 d / 1000.
    let slo = availability(
        0.999,
        28,
        &[("ticket", "3d", "6h", 1.0), ("page", "1h", "5m", 14.4)],
    );
    let mut passed = samples(true, 10);
    passed.extend(samples(false, 10));
    passed.extend(samples(true, 10));

    let rts = impact_on(&run_of(&passed), &slo).rts.expect("an outage");

    assert_close(rts.time_to_detect_s, 51.84, "time to detect");
    assert_eq!(rts.detected_by.as_deref(), Some("page"));
    assert_close(
        rts.projected_downtime_s,
        51.84 + TIME_TO_ACT_S + 600.0,
        "projected downtime",
    );
}

#[test]
fn an_outage_that_burns_slower_than_every_alert_is_not_detected() {
    // 2 of 20 events bad: an error share of 10 %, a burn rate of 10 at
    // 99 %, under the 14.4 of the page alert.
    let slo = availability(0.99, 28, &[("page", "1h", "5m", 14.4)]);
    let mut passed = samples(true, 40);
    passed[10] = false;
    passed[29] = false;

    let impact = impact_on(&run_of(&passed), &slo);

    assert_close(impact.downtime_seen_s, 1_200.0, "downtime seen");
    let rts = impact.rts.expect("an outage");
    assert_eq!(rts.time_to_detect_s, None);
    assert_eq!(rts.projected_downtime_s, None);
}

#[test]
fn the_samples_read_are_those_of_the_probes_the_objectives_name() {
    let mut journal = run_of(&samples(true, 4));
    let mut other = journal.probe_samples.clone();
    for sample in &mut other {
        sample.probe = "payments".to_string();
        sample.ok = false;
    }
    journal.probe_samples.extend(other);
    let slo = availability(0.99, 28, &[]);
    let objectives = [
        objective("orders-fast", "probe.orders.p95_ms", slo.id()),
        objective("orders-up", "probe.orders.error_rate", slo.id()),
    ];

    let impacts = run_impacts(&journal, &objectives, std::slice::from_ref(&slo));

    assert_eq!(impacts.len(), 1, "one SLO named twice is read once");
    assert_eq!(impacts[0].objectives, ["orders-fast", "orders-up"]);
    assert_eq!(impacts[0].probes, ["orders"]);
    assert_eq!((impacts[0].bad_events, impacts[0].valid_events), (0, 4));
}

#[test]
fn the_samples_of_every_probe_the_objectives_name_are_read() {
    let mut journal = run_of(&samples(true, 4));
    let mut other = journal.probe_samples.clone();
    for sample in &mut other {
        sample.probe = "payments".to_string();
        sample.ok = false;
    }
    journal.probe_samples.extend(other);
    let slo = availability(0.99, 28, &[]);
    let objectives = [
        objective("orders-up", "probe.orders.error_rate", slo.id()),
        objective("payments-up", "probe.payments.error_rate", slo.id()),
    ];

    let impacts = run_impacts(&journal, &objectives, std::slice::from_ref(&slo));

    assert_eq!(impacts[0].probes, ["orders", "payments"]);
    assert_eq!((impacts[0].bad_events, impacts[0].valid_events), (4, 8));
}

#[test]
fn an_objective_that_names_no_slo_reads_no_slo() {
    let journal = run_of(&samples(false, 4));
    let slo = availability(0.99, 28, &[]);
    let objectives = [NfrObjective {
        slo: None,
        ..objective("orders-up", "probe.orders.error_rate", slo.id())
    }];

    assert_eq!(run_impacts(&journal, &objectives, &[slo]), []);
}

/// The verdict of `objective` as a run writes it.
fn verdict_of(objective: &NfrObjective) -> NfrVerdict {
    NfrVerdict {
        nfr_id: objective.id.clone(),
        kind: objective.kind,
        metric: objective.metric.clone(),
        operator: objective.operator,
        threshold: objective.threshold,
        observed: Some(0.0),
        state: NfrState::Met,
        margin: Some(objective.threshold),
        criticality: objective.criticality,
        recovered: None,
        reason: None,
    }
}

#[test]
fn a_journal_names_the_metrics_of_the_objectives_that_named_the_slo() {
    let mut journal = run_of(&samples(true, 4));
    let slo = availability(0.99, 28, &[]);
    let objectives = [
        objective("orders-up", "probe.orders.error_rate", slo.id()),
        objective("checkout-up", "probe.checkout.error_rate", "checkout"),
        NfrObjective {
            slo: None,
            ..objective("db-fast", "probe.db.p95_ms", slo.id())
        },
        objective("orders-fast", "probe.orders.p95_ms", slo.id()),
    ];
    journal.objectives = Some(ObjectiveOutcome {
        verdicts: objectives.iter().map(verdict_of).collect(),
        ..ObjectiveOutcome::default()
    });
    assert!(
        metrics_naming(&journal, slo.id()).is_empty(),
        "a journal without slo_impacts names no SLO"
    );

    journal.slo_impacts = run_impacts(&journal, &objectives, std::slice::from_ref(&slo));

    assert_eq!(
        metrics_naming(&journal, slo.id()),
        ["probe.orders.error_rate", "probe.orders.p95_ms"]
    );
    assert!(metrics_naming(&journal, "checkout").is_empty());
}

#[test]
fn a_check_of_the_journal_reads_the_probes_and_events_the_run_read() {
    let mut journal = run_of(&[true, false, true, true]);
    let mut other = journal.probe_samples.clone();
    for sample in &mut other {
        sample.probe = "payments".to_string();
        sample.ok = false;
    }
    journal.probe_samples.extend(other);
    // An SLO from Krönika names routes; no probe is called like one.
    let slo = parsed(
        "id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
  operations: [GET /orders]
objective:
  target: 0.99
  window_days: 28
",
    );
    let objectives = [objective("orders-up", "probe.orders.error_rate", slo.id())];
    journal.objectives = Some(ObjectiveOutcome {
        verdicts: objectives.iter().map(verdict_of).collect(),
        ..ObjectiveOutcome::default()
    });
    journal.slo_impacts = run_impacts(&journal, &objectives, std::slice::from_ref(&slo));

    let probes = probes_to_read(&[], metrics_naming(&journal, slo.id()));
    let events = run_events(&journal, slo.sli(), &probes);
    let found = evaluate(&slo, &events.series, events.end_ns);

    let impact = &journal.slo_impacts[0];
    assert_eq!(impact.probes, ["orders"]);
    assert_eq!(events.probes, impact.probes);
    assert_eq!(
        (found.counts.bad(), found.counts.valid()),
        (impact.bad_events, impact.valid_events)
    );
    assert_eq!((impact.bad_events, impact.valid_events), (1, 4));
}

#[test]
fn a_critical_service_down_almost_two_hours_meets_the_downtime_limb() {
    let (journal, slo) = two_hour_outage();

    let impact = impact_on(&journal, &slo);

    // The orders probe failed from minute 5 and answered again at 115.
    assert_eq!((impact.bad_events, impact.valid_events), (11, 14));
    assert_close(impact.downtime_seen_s, 6_600.0, "downtime seen");
    assert_eq!(impact.recovered, Some(true));
    let rts = impact.rts.as_ref().expect("an outage");
    assert_eq!(rts.critical_service, Some(true));
    assert_close(rts.time_to_detect_s, 51.84, "time to detect");
    assert_eq!(rts.detected_by.as_deref(), Some("page"));
    assert_close(rts.projected_downtime_s, 7_551.84, "projected downtime");
    let downtime = &rts.limbs[1];
    assert_eq!(downtime.met, Some(true));
    // 7,200 - 51.84 - 6,600: less than the 15 minutes the team takes.
    assert_close(downtime.time_left_to_act_s, 548.16, "time left to act");
    assert_eq!(rts.limbs[0].met, Some(false));
    assert_eq!(rts.criterion_met, Some(true));
}

#[test]
fn a_journal_keeps_what_its_run_did_to_an_slo() {
    let (mut journal, slo) = two_hour_outage();
    journal.slo_impacts = vec![impact_on(&journal, &slo)];

    let text = encode_journal(&journal).expect("the journal encodes");
    let read: Journal = toon_format::decode_default(&text).expect("the journal decodes");

    assert_eq!(read.slo_impacts, journal.slo_impacts);
}

#[test]
fn an_impact_has_no_advice_at_start_until_the_caller_notes_one() {
    let (journal, slo) = two_hour_outage();

    let impact = impact_on(&journal, &slo);

    assert_eq!(impact.advice_at_start, None);
}

#[test]
fn the_advice_at_the_start_is_noted_on_the_impact_of_its_slo_and_kept_in_the_journal() {
    let (mut journal, slo) = two_hour_outage();
    let other = availability(0.99, 28, &[]);
    let other = parsed(
        &other
            .to_yaml()
            .expect("the SLO writes")
            .replace("orders-availability", "checkout-availability"),
    );
    journal.slo_impacts = vec![impact_on(&journal, &slo), impact_on(&journal, &other)];
    let frozen = test_advice(0.0, 3.0, &TestPolicy::default());
    let advice = BTreeMap::from([(slo.id().to_string(), frozen.clone())]);

    note_advice_at_start(&mut journal.slo_impacts, &advice);

    assert_eq!(journal.slo_impacts[0].advice_at_start, Some(frozen));
    assert_eq!(journal.slo_impacts[1].advice_at_start, None);
    let text = encode_journal(&journal).expect("the journal encodes");
    let read: Journal = toon_format::decode_default(&text).expect("the journal decodes");
    assert_eq!(read.slo_impacts, journal.slo_impacts);
    assert_eq!(
        read.slo_impacts[0]
            .advice_at_start
            .as_ref()
            .map(|advice| advice.band),
        Some(TestBand::Freeze)
    );
}

#[test]
fn an_impact_kept_before_the_advice_reads_with_no_advice() {
    let kept = r#"{"slo_id":"orders-availability","objectives":["orders-up"],
        "target":0.99,"window_days":28,"valid_events":4,"bad_events":1,
        "burn_rate":25.0,"budget_burned":0.001}"#;

    let impact: SloImpact = serde_json::from_str(kept).expect("an impact of before reads");

    assert_eq!(impact.advice_at_start, None);
    let written = serde_json::to_string(&impact).expect("the impact writes");
    assert!(!written.contains("advice_at_start"), "{written}");
}
