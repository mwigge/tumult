//! What `tumult run --dry-run` prints, and that it runs nothing.
//!
//! The binary reads a real experiment file in a lab whose state file would
//! say `down` after the first step of the method.
#![cfg(unix)]

mod lab;

use lab::{experiment, heal, inject, leave_marker, with_block, Lab};

/// What the plan is judged by, and a guard on it.
const JUDGED_BY: &str = r#"kind: dr
target:
  system: lab-target
  technology: file
  environment: lab

nfr[1]{id,kind,metric,operator,threshold}:
  fast,latency,probe.steady.p95_ms,lte,100

load:
  tool: oha
  script: "http://127.0.0.1:9/health"
  vus: 2
  duration_s: 3.0

guards[1]:
  - name: watch
    probe:
      name: watch-read
      activity_type: probe
      provider:
        type: process
        path: cat
        arguments[1]: state
      tolerance:
        type: regex
        pattern: "^ok$"
    min_breaches: 2
"#;

const PLAN: &str = "=== DRY RUN ===

Experiment: Probe tolerance
Description: The fault writes down to a state file and the probes read it
Kind: dr
Target: lab-target (technology: file, environment: lab)
Recovery targets: RTO 30s

Objectives (1):
  - fast (latency, major): probe.steady.p95_ms lte 100

Load: oha http://127.0.0.1:9/health (2 users, 3s, flat)

Hypothesis: The target says ok
  Probe: steady

Guards (1):
  - watch: probe watch-read, halts after 2 breaches

Phase 2 — Method (2 steps):
  1. inject (Action)
  2. heal (Action)

Rollbacks (1 step):
  - leave-marker (Action)

Tool policy: 5 steps run under an entry of the admin:
  activity 'inject' runs under an allow_steps entry of the tool policy
  activity 'heal' runs under an allow_steps entry of the tool policy
  activity 'leave-marker' runs under an allow_steps entry of the tool policy
  activity 'steady' runs under an allow_steps entry of the tool policy
  guard 'watch' runs under an allow_steps entry of the tool policy

=== END DRY RUN ===
";

/// Dry-run `definition` in `lab`; whether it passed and what it printed.
fn dry_run(lab: &Lab, definition: &str) -> (bool, String) {
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");
    let output = lab.tumult(&["run", "experiment.toon", "--dry-run"]);
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn a_dry_run_prints_the_plan_and_what_it_is_judged_by() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let method = [inject(), heal()].concat();
    let definition = with_block(&experiment(&method, &leave_marker()), JUDGED_BY);

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(passed, "{stdout}");
    assert_eq!(stdout, PLAN);
}

/// One guard that halts on its first breach, and a load of one user.
const ONE_OF_EACH: &str = r#"guards[1]:
  - name: watch
    probe:
      name: watch-read
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "cat state"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "^ok$"
    min_breaches: 1

load:
  tool: oha
  script: "http://127.0.0.1:9/health"
  vus: 1
  duration_s: 3.0
"#;

#[test]
fn a_dry_run_counts_one_of_a_thing_in_the_singular() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let definition = with_block(&experiment(&inject(), &leave_marker()), ONE_OF_EACH);

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(passed, "{stdout}");
    for line in [
        "\nLoad: oha http://127.0.0.1:9/health (1 user, 3s, flat)\n",
        "\n  - watch: probe watch-read, halts after 1 breach\n",
        "\nPhase 2 — Method (1 step):\n",
        "\nRollbacks (1 step):\n",
    ] {
        assert!(stdout.contains(line), "no {line:?} in:\n{stdout}");
    }
}

/// The `Load:` line of the dry run of a load with `profile` as its shape.
fn load_line(profile: &str) -> String {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let load = format!(
        "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/health\"\n  vus: 2\n  \
         duration_s: 6.0\n{profile}"
    );
    let definition = with_block(&experiment(&inject(), &leave_marker()), &load);

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(passed, "{stdout}");
    let line = stdout.lines().find(|line| line.starts_with("Load:"));
    line.unwrap_or_default().to_string()
}

#[test]
fn a_dry_run_names_the_shape_of_the_load() {
    let shapes = [
        ("", "flat"),
        (
            "  profile:\n    type: ramp\n    start_vus: 1\n    ramp_up_s: 2.0\n",
            "ramp",
        ),
        (
            "  profile:\n    type: spike\n    peak_vus: 4\n    after_s: 2.0\n    hold_s: 2.0\n",
            "spike",
        ),
        (
            "  profile:\n    type: soak\n    sample_interval_s: 2.0\n",
            "soak",
        ),
    ];
    for (profile, shape) in shapes {
        assert_eq!(
            load_line(profile),
            format!("Load: oha http://127.0.0.1:9/health (2 users, 6s, {shape})")
        );
    }
}

/// A load given on the command line takes the place of the file's before
/// the file is validated. A file whose own load can never run (its tool
/// has no adapter) still runs with the load given.
#[test]
fn a_load_given_on_the_command_line_replaces_the_load_of_the_file_before_validation() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let jmeter = "load:\n  tool: jmeter\n  script: plan.jmx\n  vus: 1\n  duration_s: 3.0\n";
    let definition = with_block(&experiment(&inject(), &leave_marker()), jmeter);
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");

    let output = lab.tumult(&[
        "run",
        "experiment.toon",
        "--dry-run",
        "--load",
        "oha",
        "--load-script",
        "http://127.0.0.1:9/health",
        "--load-vus",
        "2",
        "--load-duration",
        "3s",
    ]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}{stderr}");
    let line = "\nLoad: oha http://127.0.0.1:9/health (2 users, 3s, flat)\n";
    assert!(stdout.contains(line), "no {line:?} in:\n{stdout}");
}

/// `--load none` takes the load of the file away: the experiment that is
/// validated and run has none. Without `--load` the load of the file stays.
#[test]
fn load_none_on_the_command_line_takes_the_load_of_the_file_away() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let load = "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/health\"\n  vus: 2\n  \
                duration_s: 3.0\n";
    let definition = with_block(&experiment(&inject(), &leave_marker()), load);
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");
    let load_lines = |args: &[&str]| {
        let output = lab.tumult(args);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{stdout}");
        stdout
            .lines()
            .filter(|line| line.starts_with("Load:"))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };

    let kept = load_lines(&["run", "experiment.toon", "--dry-run"]);
    let none = load_lines(&["run", "experiment.toon", "--dry-run", "--load", "none"]);

    assert_eq!(
        kept,
        ["Load: oha http://127.0.0.1:9/health (2 users, 3s, flat)"]
    );
    assert_eq!(none, Vec::<String>::new());
}

/// A control that runs a program, and one of a native plugin.
const CONTROLS: &str = r#"controls[2]:
  - name: audit
    provider:
      type: process
      path: "true"
  - name: remote
    provider:
      type: native
      plugin: tumult-kubernetes
      function: delete_pod
"#;

#[test]
fn a_dry_run_shows_the_controls_and_what_each_one_calls() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let definition = with_block(&experiment(&inject(), &leave_marker()), CONTROLS);

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(passed, "{stdout}");
    let controls = "\n\nControls (2), called at each event of the run:\n  \
                    - audit: process true\n  - remote: native tumult-kubernetes::delete_pod\n\nPhase 2 ";
    assert!(stdout.contains(controls), "no {controls:?} in:\n{stdout}");
}

#[test]
fn a_dry_run_shows_the_plan_with_the_values_of_the_configuration_filled_in() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let configuration = "configuration:\n  zone:\n    type: inline\n    value: north\n";
    let definition = with_block(&experiment(&inject(), &leave_marker()), configuration).replacen(
        "title: Probe tolerance",
        "title: Probe tolerance in ${config.zone}",
        1,
    );

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(passed, "{stdout}");
    let title = "\nExperiment: Probe tolerance in north\n";
    assert!(stdout.contains(title), "no {title:?} in:\n{stdout}");
}

#[test]
fn a_dry_run_runs_no_step_and_leaves_no_journal_and_no_store() {
    let lab = Lab::with_state("ok");
    // A run of this method leaves the target down.
    let definition = experiment(&inject(), &leave_marker());

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(passed, "{stdout}");
    let state = std::fs::read_to_string(lab.path("state")).expect("state file");
    assert_eq!(state, "ok\n", "the fault ran");
    assert!(!lab.rolled_back(), "the rollback ran");
    let mut left: Vec<String> = std::fs::read_dir(lab.path(""))
        .expect("lab directory")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    left.sort();
    // `.tumult` holds the tool policy of the admin of the lab.
    assert_eq!(left, [".tumult", "experiment.toon", "state"]);
}

#[test]
fn a_dry_run_of_a_file_that_is_not_valid_fails_as_a_run_does() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let definition = with_block(
        &experiment(&inject(), &leave_marker()),
        "nfr[1]{id,kind,metric,operator,threshold}:\n  fast,latency,latency.p42,lte,100\n",
    );

    let (passed, stdout) = dry_run(&lab, &definition);

    assert!(!passed, "{stdout}");
    assert_eq!(stdout, "");
}
