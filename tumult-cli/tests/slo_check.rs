//! What `tumult slo check` says about an SLO and the probe samples of a
//! run.
//!
//! The binary reads a real SLO file and a real journal in the lab. It opens
//! no lake and asks no daemon.
#![cfg(unix)]

mod lab;

use std::path::Path;

use lab::{fatal_error, Lab};
use tumult_core::journal::{read_journal, write_journal};
use tumult_core::types::{ProbeSample, SamplePhase};

const MINUTE_NS: i64 = 60 * 1_000_000_000;

/// An availability SLO of the orders probe, at 90 %, with a page alert.
const SLO_YAML: &str = "\
id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
  operations: [orders]
objective:
  target: 0.9
  window_days: 28
alerting:
  - {name: page, long: 1h, short: 5m, burn_rate: 5}
";

/// A lab with `slo` in `slo.yaml` and a journal in `run.journal.toon` of a
/// run of ten minutes: the orders probe once a minute, failed in the third
/// minute, and the db-ping probe twice.
fn lab_with(slo: &str) -> Lab {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("slo.yaml"), slo).expect("SLO file");
    let recorded = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../examples/recorded/container-pause-recovery.journal.toon");
    let mut journal = read_journal(&recorded).expect("the recorded journal");
    let start = journal.started_at_ns;
    journal.ended_at_ns = start + 9 * MINUTE_NS;
    let sample = |probe: &str, minute: i64, ok: bool| ProbeSample {
        probe: probe.to_string(),
        phase: SamplePhase::During,
        ts_ns: start + minute * MINUTE_NS,
        duration_ms: 20,
        ok,
        reading: None,
    };
    journal.probe_samples = (0..10)
        .map(|minute| sample("orders", minute, minute != 2))
        .chain([sample("db-ping", 0, false), sample("db-ping", 5, true)])
        .collect();
    write_journal(&journal, &lab.path("run.journal.toon")).expect("journal");
    lab
}

fn check(lab: &Lab, extra: &[&str]) -> std::process::Output {
    let mut args = vec!["slo", "check", "slo.yaml", "--journal", "run.journal.toon"];
    args.extend_from_slice(extra);
    lab.tumult(&args)
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_run_that_meets_the_target_prints_how_the_slo_stands_and_exits_0() {
    let lab = lab_with(SLO_YAML);

    let output = check(&lab, &[]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        stdout(&output),
        "SLO orders-availability: availability, target 90 % over 28 days\n\
         Read 10 samples of the probes orders\n\
         Attainment: 90 % (9 good of 10)\n\
         Error budget left: 0 %\n\
         Burn rate: 1\n\
         Test advice: freeze. The error budget is spent: inject no fault in this environment \
         and only verify fixes.\n\
         Alert page: burn rate 1 over the last 1h and 0 over the last 5m, fires at 5: not firing\n\
         Target met by this run: 90 % is at or above 90 %\n"
    );
    assert!(!lab.path("lake.duckdb").exists(), "a check opens no lake");
}

#[test]
fn a_run_that_misses_the_target_exits_1() {
    let lab = lab_with(&SLO_YAML.replace("target: 0.9", "target: 0.99"));

    let output = check(&lab, &[]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).ends_with(
            "Error budget left: 0 %\n\
             Burn rate: 10\n\
             Test advice: freeze. The error budget is spent: inject no fault in this \
             environment and only verify fixes.\n\
             Alert page: burn rate 10 over the last 1h and 0 over the last 5m, fires at 5: not firing\n\
             Target missed by this run: 90 % is below 99 %\n"
        ),
        "{}",
        stdout(&output)
    );
    assert_eq!(
        fatal_error(&output.stderr),
        "SLO orders-availability: the run missed the target"
    );
}

#[test]
fn probes_named_for_the_check_are_read_instead_of_the_operations() {
    let lab = lab_with(SLO_YAML);

    let output = check(&lab, &["--probe", "db-ping"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output)
            .contains("Read 2 samples of the probes db-ping\nAttainment: 50 % (1 good of 2)\n"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_run_without_a_sample_of_the_probes_has_nothing_to_judge_and_exits_4() {
    let lab = lab_with(&SLO_YAML.replace("[orders]", "[GET /orders]"));

    let output = check(&lab, &[]);

    assert_eq!(output.status.code(), Some(4));
    assert_eq!(
        stdout(&output),
        "SLO orders-availability: availability, target 90 % over 28 days\n\
         No sample of the probes GET /orders in the run. Its probes: orders, db-ping. \
         Name the probes to read with --probe.\n"
    );
    assert_eq!(
        fatal_error(&output.stderr),
        "SLO orders-availability: the run has no sample of the probes the SLO reads"
    );
}

#[test]
fn a_run_without_any_probe_sample_has_nothing_to_judge_and_exits_4() {
    let lab = lab_with(&SLO_YAML.replace("  operations: [orders]\n", ""));
    let path = lab.path("run.journal.toon");
    let mut journal = read_journal(&path).expect("the journal of the lab");
    journal.probe_samples.clear();
    write_journal(&journal, &path).expect("journal");

    let output = check(&lab, &[]);

    assert_eq!(output.status.code(), Some(4));
    assert!(
        stdout(&output).ends_with("\nThe run has no probe sample.\n"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn an_slo_file_that_breaks_a_rule_is_refused_with_the_reason() {
    let lab = lab_with(&SLO_YAML.replace("target: 0.9", "target: 1.5"));

    let output = check(&lab, &[]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "slo.yaml is not valid: invalid SLO: objective.target must be above 0 and below 1, got 1.5"
    );
    assert!(output.stdout.is_empty());
}

fn json_of(output: &std::process::Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {}", stdout(output)))
}

#[test]
fn the_json_of_a_check_carries_the_numbers_and_the_test_advice() {
    let lab = lab_with(SLO_YAML);

    let output = check(&lab, &["--json"]);

    assert_eq!(output.status.code(), Some(0));
    let found = json_of(&output);
    assert_eq!(found["slo_id"], "orders-availability");
    assert_eq!(found["probes"], serde_json::json!(["orders"]));
    assert_eq!((&found["good"], &found["valid"]), (&9.into(), &10.into()));
    assert_eq!(found["met"], true);
    let advice = &found["test_advice"];
    assert_eq!(advice["band"], "freeze");
    assert_eq!(
        advice["reason"],
        "The error budget is spent: inject no fault in this environment and only verify fixes."
    );
    assert_eq!(advice["budget_left"], 0.0);
    let burn_rate = advice["burn_rate"].as_f64().expect("a burn rate");
    assert!((burn_rate - 1.0).abs() < 1e-9, "{advice}");
    assert_eq!(found["alerts"][0]["name"], "page");
    assert_eq!(found["alerts"][0]["firing"], false);
}

#[test]
fn the_json_of_a_check_with_nothing_to_judge_has_advice_with_no_band_and_exits_4() {
    let lab = lab_with(&SLO_YAML.replace("[orders]", "[GET /orders]"));

    let output = check(&lab, &["--json"]);

    assert_eq!(output.status.code(), Some(4));
    let found = json_of(&output);
    assert_eq!(found["valid"], 0);
    assert_eq!(found["attainment"], serde_json::Value::Null);
    assert_eq!(found["test_advice"]["band"], serde_json::Value::Null);
    assert_eq!(
        found["test_advice"]["reason"],
        "The window holds no event yet, so its error budget cannot be read."
    );
}
