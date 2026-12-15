//! `tumult run --slo <FILE>`: an objective of the experiment names an SLO
//! by its id, and the run reads the SLO from its file. A run that names an
//! SLO it was not given stops before its first step and says which. The
//! journal of a run that was given it says what the run cost the SLO.
//!
//! The binary runs real `sh` steps on the state file of a lab.
#![cfg(unix)]

mod lab;

use std::time::{SystemTime, UNIX_EPOCH};

use lab::{
    experiment, fatal_error, heal, hold_until_seen, inject, leave_marker, seen_by_the_probe,
    with_block, Lab,
};
use tumult_core::slo::{EventCounts, SloDefinition, TestBand};
use tumult_lake::{last_complete_day, SloDay, SloDayKey, SloStatus, Store};

/// The SLO the objective names: the probe `steady` answers for 99 % of its
/// samples, with a page alert.
const SLO: &str = "id: lab-availability
name: The lab answers
service: lab-target
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
alerting:
  - name: page
    long: 1h
    short: 5m
    burn_rate: 14.4
";

/// An objective on the error rate of the probe `steady` that names the
/// SLO `slo`.
fn naming(slo: &str) -> String {
    format!(
        "nfr[1]:
  - id: steady-up
    kind: error_rate
    metric: probe.steady.error_rate
    operator: lte
    threshold: 0.01
    slo: {slo}
"
    )
}

/// A run that takes the target down until the probe saw it, then heals
/// it, with an objective that names `slo`.
fn outage_naming(slo: &str) -> String {
    let method = [inject(), hold_until_seen(), heal()].concat();
    with_block(
        &seen_by_the_probe(&experiment(&method, &leave_marker())),
        &naming(slo),
    )
}

#[test]
fn a_run_that_names_an_slo_it_was_not_given_stops_before_its_first_step() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("checkout-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(1));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("objective steady-up names the SLO checkout-availability"),
        "{error}"
    );
    assert!(error.contains("--slo"), "{error}");
    let state = std::fs::read_to_string(lab.path("state")).expect("state");
    assert_eq!(state, "ok\n", "the fault ran");
    for left in ["rolled-back", "journal.toon"] {
        assert!(!lab.path(left).exists(), "{left} is there: a step ran");
    }
}

#[test]
fn an_slo_file_that_is_not_valid_stops_the_run_and_names_the_file() {
    let lab = Lab::with_state("ok");
    let broken = SLO.replace("target: 0.99", "target: 1.5");
    std::fs::write(lab.path("lab.slo.yaml"), broken).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(1));
    let error = fatal_error(&output.stderr);
    assert!(error.contains("lab.slo.yaml is not valid"), "{error}");
    assert!(!lab.path("journal.toon").exists(), "a journal was written");
}

#[test]
fn the_journal_of_a_run_given_the_slo_says_what_the_outage_cost_it() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);

    assert_eq!(journal.slo_impacts.len(), 1, "{:?}", journal.slo_impacts);
    let impact = &journal.slo_impacts[0];
    assert_eq!(impact.slo_id, "lab-availability");
    assert_eq!(impact.objectives, ["steady-up"]);
    assert_eq!(impact.probes, ["steady"]);
    assert!(impact.bad_events > 0, "{impact:?}");
    assert!(
        impact.budget_burned.is_some_and(|share| share > 0.0),
        "{impact:?}"
    );
    assert!(
        impact.downtime_seen_s.is_some_and(|s| s > 0.0),
        "{impact:?}"
    );
    assert_eq!(impact.recovered, Some(true), "{impact:?}");
    let rts = impact.rts.as_ref().expect("an outage has a reading");
    assert_eq!(rts.detected_by.as_deref(), Some("page"), "{rts:?}");
    // The lab names no criticality, so the downtime limb may not hold. An
    // outage of seconds passes no limit, so the criterion is not met all
    // the same.
    assert_eq!(rts.critical_service, None, "{rts:?}");
    assert_eq!(rts.limbs[1].applies, None, "{rts:?}");
    assert_eq!(rts.criterion_met, Some(false), "{rts:?}");
}

#[test]
fn a_check_of_the_journal_reads_the_probes_the_run_read_for_an_slo_that_names_routes() {
    let lab = Lab::with_state("ok");
    // An SLO from Krönika names routes, and no probe of the run has one as
    // its name.
    let routes = SLO.replace(
        "  source: spans\n",
        "  source: spans\n  operations: [GET /orders]\n",
    );
    std::fs::write(lab.path("lab.slo.yaml"), routes).expect("SLO file");
    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);
    let impact = &journal.slo_impacts[0];
    assert_eq!(impact.probes, ["steady"], "{impact:?}");

    let check = lab.tumult(&["slo", "check", "lab.slo.yaml", "--journal", "journal.toon"]);

    let printed = String::from_utf8_lossy(&check.stdout);
    let valid = impact.valid_events;
    let read = format!(
        "Read {valid} samples of the probes steady\nAttainment: {}",
        percent_of(valid - impact.bad_events, valid)
    );
    assert!(printed.contains(&read), "{read}\n{printed}");
    assert_eq!(check.status.code(), Some(1), "the outage missed the target");
}

/// `good` of `valid` as `tumult slo check` prints it, with the counts.
fn percent_of(good: u64, valid: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // a few samples
    let share = good as f64 / valid as f64 * 100.0;
    let text = format!("{share:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} % ({good} good of {valid})")
}

#[test]
fn the_summary_of_a_run_given_the_slo_says_what_the_run_cost_it() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    let journal = lab.journal(&output);
    let impact = &journal.slo_impacts[0];
    let burned = impact.budget_burned.expect("the run spent some budget");
    let line = format!(
        "SLO lab-availability: {} of {} events bad, budget burned {:.2} %\n",
        impact.bad_events,
        impact.valid_events,
        burned * 100.0
    );
    assert!(printed.contains(&line), "{line}\n{printed}");
    // The objective names the SLO of the file: no notice says otherwise.
    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(!notices.contains("no objective names the SLO"), "{notices}");
}

#[test]
fn a_run_given_an_slo_that_no_objective_names_says_so() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&experiment(&heal(), &leave_marker()))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{notices}");
    assert!(
        notices.contains(
            "notice: no objective names the SLO lab-availability of --slo, so the journal \
             says nothing about it\n"
        ),
        "{notices}"
    );
    assert!(lab.journal(&output).slo_impacts.is_empty());
}

/// Keep the SLO `slo` in the lake of the lab, as Krönika saves it, with
/// `bad` of 1,000 events bad on the last complete day of its window.
fn keep_in_the_lake(lab: &Lab, slo: &str, bad: u64) {
    let store = Store::open(&lab.path("lake.duckdb")).expect("the lake");
    let writer = store.writer().expect("the writer of the lake");
    let slo = SloDefinition::from_yaml(slo).expect("a valid SLO");
    let version = writer
        .save_slo(&slo, SloStatus::Active, "ada", 1)
        .expect("the SLO is saved");
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("a clock after 1970")
            .as_nanos(),
    )
    .expect("a time in range");
    let key = SloDayKey {
        slo_id: slo.id().to_string(),
        version,
        environment: None,
    };
    let day = SloDay {
        day: last_complete_day(now),
        counts: EventCounts::new(1_000 - bad, 1_000).expect("good at most valid"),
    };
    writer
        .store_slo_days(&key, &[day], now)
        .expect("the days are kept");
}

#[test]
fn a_run_keeps_the_band_its_slo_had_at_its_start_and_warns_in_freeze() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");
    // 100 bad of 1,000 at a target of 99 %: the budget is spent.
    keep_in_the_lake(&lab, SLO, 100);

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(
        notices.contains(
            "warning: the SLO lab-availability is in freeze: The error budget is spent: \
             inject no fault in this environment and only verify fixes. The run starts: \
             a run you start is never held.\n"
        ),
        "{notices}"
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results.len(), 3, "the run was held");
    let advice = journal.slo_impacts[0]
        .advice_at_start
        .as_ref()
        .expect("the band at the start");
    assert_eq!(advice.band, TestBand::Freeze);
    assert!(advice.budget_left.abs() < f64::EPSILON, "{advice:?}");
}

#[test]
fn a_run_of_an_slo_with_room_keeps_its_band_and_warns_of_nothing() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");
    keep_in_the_lake(&lab, SLO, 0);

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(!notices.contains("warning:"), "{notices}");
    assert!(!notices.contains("test advice"), "{notices}");
    let journal = lab.journal(&output);
    let band = journal.slo_impacts[0]
        .advice_at_start
        .as_ref()
        .map(|advice| advice.band);
    assert_eq!(band, Some(TestBand::Room));
}

#[test]
fn a_run_without_a_lake_keeps_no_band_and_says_why() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(
        notices.contains(
            "notice: the journal keeps no test advice for the SLO lab-availability: \
             there is no lake at "
        ),
        "{notices}"
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results.len(), 3, "the run did not run");
    assert_eq!(journal.slo_impacts[0].advice_at_start, None);
}
