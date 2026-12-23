//! What a dry run says of a plan, in the words that the CLI prints and the
//! MCP server gives back.

use tumult_core::engine::parse_experiment;
use tumult_exec::plan_text::{dry_run, tool_verdict_lines};

/// An experiment with every part that a dry run shows.
const EVERY_PART: &str = r#"title: failover drill
description: Stop the primary
kind: dr
target:
  system: checkout
  technology: postgresql
  environment: staging
rto_target_s: 900.0
rpo_target_s: 60.0
nfr[1]{id,kind,metric,operator,threshold}:
  p95,latency,load.latency_p95_ms,lte,200
load:
  tool: oha
  script: "http://127.0.0.1:9/"
  vus: 10
  duration_s: 30.0
  max_rps: 20
estimate:
  expected_outcome: recovered
  expected_recovery_s: 20.0
baseline:
  duration_s: 60.0
  interval_s: 5.0
  method: percentile
steady_state_hypothesis:
  title: It answers
  probes[1]:
    - name: health
      activity_type: probe
      provider:
        type: process
        path: "true"
guards[1]:
  - name: budget
    probe:
      name: errors
      activity_type: probe
      provider:
        type: process
        path: "true"
    min_breaches: 2
controls[3]:
  - name: log
    provider:
      type: process
      path: logger
  - name: note
    provider:
      type: script
      plugin: acme
      function: note
  - name: rest
    provider:
      type: native
      plugin: tumult-hold
      function: noop
method[2]:
  - name: stop-primary
    activity_type: action
    background: true
    provider:
      type: process
      path: "true"
  - name: look
    activity_type: probe
    provider:
      type: process
      path: "true"
rollbacks[1]:
  - name: start-primary
    activity_type: action
    provider:
      type: process
      path: "true"
rollbacks_only_after_method: true
regulatory:
  frameworks[2]: DORA, NIS2
  requirements[0]:
"#;

const SAID: &str = "=== DRY RUN ===

Experiment: failover drill
Description: Stop the primary
Kind: dr
Target: checkout (technology: postgresql, environment: staging)
Recovery targets: RTO 900s, RPO 60s

Objectives (1):
  - p95 (latency, major): load.latency_p95_ms lte 200

Load: oha http://127.0.0.1:9/ (10 users, at most 20 requests a second, 30s, flat)

Phase 0 \u{2014} Estimate:
  Expected outcome: Recovered
  Expected recovery: 20s

Baseline (declared, a run does not use it):
  Duration: 60s
  Interval: 5s
  Method: Percentile

Hypothesis: It answers
  Probe: health

Guards (1):
  - budget: probe errors, halts after 2 breaches

Controls (3), called at each event of the run:
  - log: process logger
  - note: script acme::note
  - rest: native tumult-hold::noop

Phase 2 \u{2014} Method (2 steps):
  1. stop-primary (Action) [background]
  2. look (Probe)

Rollbacks (1 step):
  - start-primary (Action)
  Run only once the method started

Regulatory: DORA, NIS2
Tool policy: 1 step runs under an entry of the admin:
  activity 'look' runs under an entry

=== END DRY RUN ===
";

#[test]
fn a_dry_run_says_every_part_of_the_plan_in_the_order_of_the_run() {
    let experiment = parse_experiment(EVERY_PART).expect("a definition");
    let admin = ["activity 'look' runs under an entry".to_string()];
    assert_eq!(dry_run(&experiment, &admin), SAID);
}

#[test]
fn a_dry_run_of_a_plain_plan_has_no_empty_part() {
    let toon = "title: plain\nmethod[1]:\n  - name: rest\n    activity_type: action\n    \
                provider:\n      type: native\n      plugin: tumult-hold\n      function: noop\n";
    let experiment = parse_experiment(toon).expect("a definition");
    assert_eq!(
        dry_run(&experiment, &[]),
        "=== DRY RUN ===\n\nExperiment: plain\nKind: chaos\n\nPhase 2 \u{2014} Method (1 step):\n  \
         1. rest (Action)\n\nTool policy: every step is a tool Tumult provides\n\n=== END DRY RUN \
         ===\n"
    );
}

#[test]
fn a_target_with_a_name_alone_has_no_details() {
    let toon = "title: plain\ntarget:\n  system: checkout\nmethod[1]:\n  - name: rest\n    \
                activity_type: action\n    provider:\n      type: native\n      plugin: \
                tumult-hold\n      function: noop\n";
    let experiment = parse_experiment(toon).expect("a definition");
    assert!(dry_run(&experiment, &[]).contains("\nTarget: checkout\n"));
}

#[test]
fn a_load_says_its_shape() {
    use tumult_core::types::LoadProfile;
    for (profile, shape) in [
        (
            LoadProfile::Ramp {
                start_vus: 1,
                ramp_up_s: 5.0,
            },
            "ramp",
        ),
        (
            LoadProfile::Spike {
                peak_vus: 20,
                after_s: 5.0,
                hold_s: 5.0,
                sample_interval_s: None,
            },
            "spike",
        ),
        (
            LoadProfile::Soak {
                sample_interval_s: 5.0,
            },
            "soak",
        ),
    ] {
        let mut experiment = parse_experiment(EVERY_PART).expect("a definition");
        experiment.load.as_mut().expect("a load").profile = Some(profile);
        let said = dry_run(&experiment, &[]);
        assert!(said.contains(&format!("30s, {shape})")), "{said}");
    }
}

#[test]
fn the_steps_of_the_admin_are_counted() {
    let two = ["a".to_string(), "b".to_string()];
    assert_eq!(
        tool_verdict_lines(&two),
        [
            "Tool policy: 2 steps run under an entry of the admin:",
            "  a",
            "  b"
        ]
    );
}
