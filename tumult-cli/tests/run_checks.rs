//! `tumult run` and `tumult run --dry-run` make every check that
//! `tumult validate` makes, before the first step, with the same words and
//! the same exit code. All three also check the script of a script step and
//! its argument names, which a run once checked only when the step started.
//!
//! The binary reads real files in a lab: the experiment, and the script
//! plugin `lab-target` in the `plugins` directory the operator names. The
//! steps only touch files in the lab.
#![cfg(unix)]

mod lab;

use lab::{experiment, fatal_error, leave_marker, step, with_block, Lab};

/// The manifest of the script plugin `lab-target`. The scripts of
/// `take-down` and `read` are in the plugin folder. The script of `vanish`
/// is not there, and the script of `escape` is outside the plugin folder.
const MANIFEST: &str = "name: lab-target
version: 0.1.0
description: a plugin of the lab
author: lab

actions[3]:
  - name: take-down
    script: actions/take-down.sh
    description: change the target
  - name: vanish
    script: actions/vanish.sh
    description: a script that is not there
  - name: escape
    script: ../escape.sh
    description: a script outside the plugin folder

probes[1]:
  - name: read
    script: probes/read.sh
    description: read the target
";

/// A lab with the script plugin `lab-target`. Its scripts leave a file in
/// the lab when they run.
fn lab_with_plugin() -> Lab {
    let lab = Lab::with_state("ok");
    let dir = lab.path("plugins").join("lab-target");
    for (name, content) in [
        ("plugin.toon", MANIFEST),
        ("actions/take-down.sh", "touch took-down\n"),
        ("probes/read.sh", "cat state\n"),
        ("../escape.sh", "touch escaped\n"),
    ] {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("plugin folder");
        std::fs::write(file, content).expect("plugin file");
    }
    lab
}

/// The plugin folder of `lab-target`, as discovery names it.
fn plugin_folder(lab: &Lab) -> String {
    let folder = std::fs::canonicalize(lab.path("plugins").join("lab-target"));
    folder.expect("plugin folder").display().to_string()
}

/// The first step of each method here. It leaves a file, so a test can
/// tell whether the run started.
fn first_step() -> String {
    step("first", "action", "touch first-step-ran")
}

/// A step that calls `function` of `lab-target` with `arguments`, one
/// `name: value` a line.
fn script_step(function: &str, arguments: &[&str]) -> String {
    let mut step = format!(
        "  - name: fault
    activity_type: action
    provider:
      type: script
      plugin: lab-target
      function: {function}
"
    );
    if !arguments.is_empty() {
        step.push_str("      arguments:\n");
    }
    for argument in arguments {
        step.push_str("        ");
        step.push_str(argument);
        step.push('\n');
    }
    step
}

/// An experiment whose method is the first step, then `fault`.
fn with_fault(fault: &str) -> String {
    experiment(&[first_step(), fault.to_string()].concat(), &leave_marker())
}

/// How one command of `tumult` ended.
struct Ended {
    code: Option<i32>,
    stdout: String,
    error: String,
}

fn ended(lab: &Lab, args: &[&str]) -> Ended {
    let output = lab
        .command(args)
        // The operator names the plugin folder of the lab: a run never
        // takes a plugin from the folder it is started in.
        .env("TUMULT_PLUGIN_PATH", lab.path("plugins"))
        .output()
        .expect("run tumult");
    Ended {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        error: fatal_error(&output.stderr),
    }
}

/// Validate, dry-run and run `definition` in `lab`. All three must exit 1
/// with the same error and print nothing, and no step may have run: no
/// file of the first step, no rollback and no journal. The error they
/// share.
fn refused_alike(lab: &Lab, definition: &str) -> String {
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");
    let validate = ended(lab, &["validate", "experiment.toon"]);
    let dry_run = ended(lab, &["run", "experiment.toon", "--dry-run"]);
    let run = ended(lab, &["run", "experiment.toon", "--no-ingest"]);

    assert_eq!(
        validate.code,
        Some(1),
        "validate passed: {}",
        validate.stdout
    );
    assert_eq!(validate.stdout, "", "validate");
    for (command, other) in [("run --dry-run", &dry_run), ("run", &run)] {
        assert_eq!(other.code, Some(1), "{command}: {}", other.stdout);
        assert_eq!(other.stdout, "", "{command}");
        assert_eq!(other.error, validate.error, "{command}");
    }
    for left in ["first-step-ran", "rolled-back", "journal.toon"] {
        assert!(!lab.path(left).exists(), "{left} is there: a step ran");
    }
    validate.error
}

/// The error of a file whose step `fault` cannot run, for `reason`.
fn cannot_run(reason: &str) -> String {
    format!("1 step names something this binary cannot run:\n  activity 'fault' uses {reason}")
}

#[test]
fn a_native_plugin_that_is_not_built_in_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let fault = "  - name: fault
    activity_type: action
    provider:
      type: native
      plugin: tumult-nope
      function: execute
";

    let error = refused_alike(&lab, &with_fault(fault));

    let expected = cannot_run("unknown native plugin 'tumult-nope' (available: ");
    assert!(error.starts_with(&expected), "{error}");
}

#[test]
fn a_placeholder_that_nothing_fills_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let fault = script_step("take-down", &["host: \"${REDIS_HOST}\""]);

    let error = refused_alike(&lab, &with_fault(&fault));

    assert_eq!(
        error,
        "nothing fills ${REDIS_HOST}: give a ${name} with --var name=value, and declare a \
         ${config.name} or ${secrets.group.key} under configuration or secrets"
    );
}

/// A regulatory block of DORA with the requirement `id` and the plan
/// scenario `scenario`.
fn regulatory(id: &str, scenario: &str) -> String {
    format!(
        "regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: {id}
      description: Backup and restore tested
      evidence: The restore of this run
  scenarios[1]: {scenario}
"
    )
}

#[test]
fn a_scenario_that_is_not_in_the_set_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let definition = with_block(
        &with_fault(&step("fault", "action", "true")),
        &regulatory("dora.art12.1", "power_outag"),
    );

    let error = refused_alike(&lab, &definition);

    assert_eq!(
        error,
        "regulatory scenario: 'power_outag' is not a scenario id of RTS 2024/1774 Arts. 25, 26 \
         and 39; did you mean 'power_outage'?"
    );
}

#[test]
fn a_dora_requirement_the_registry_does_not_know_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let definition = with_block(
        &with_fault(&step("fault", "action", "true")),
        &regulatory("dora.art12.9", "power_outage"),
    );

    let error = refused_alike(&lab, &definition);

    assert_eq!(
        error,
        "regulatory requirement: 'dora.art12.9' is not a requirement id of the DORA registry; \
         did you mean 'dora.art12'?"
    );
}

#[test]
fn a_script_that_is_not_in_its_plugin_folder_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();

    let error = refused_alike(&lab, &with_fault(&script_step("vanish", &[])));

    assert_eq!(
        error,
        cannot_run(&format!(
            "lab-target::vanish: script not found: {}/actions/vanish.sh",
            plugin_folder(&lab)
        ))
    );
}

#[test]
fn a_script_outside_its_plugin_folder_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();

    let error = refused_alike(&lab, &with_fault(&script_step("escape", &[])));

    assert_eq!(
        error,
        cannot_run(&format!(
            "lab-target::escape: script is outside its plugin folder: {}/../escape.sh",
            plugin_folder(&lab)
        ))
    );
    assert!(!lab.path("plugins/escaped").exists(), "the script ran");
}

#[test]
fn an_argument_name_that_is_not_a_variable_name_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let fault = script_step("take-down", &["bad-name: x"]);

    let error = refused_alike(&lab, &with_fault(&fault));

    assert_eq!(
        error,
        cannot_run(
            "lab-target::take-down: invalid argument name 'bad-name': it is exported as a \
             TUMULT_* env var, so it must match [A-Za-z_][A-Za-z0-9_]* after uppercasing"
        )
    );
}

/// The error names the two arguments in either order.
fn assert_names_both(error: &str, first: &str, second: &str, variable: &str) {
    let prefix = cannot_run("lab-target::take-down: conflicting argument names ");
    let names = error
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{error}"));
    let one_way = format!("'{first}' and '{second}': both become {variable}");
    let other_way = format!("'{second}' and '{first}': both become {variable}");
    assert!(
        names.starts_with(&one_way) || names.starts_with(&other_way),
        "{error}"
    );
}

#[test]
fn two_argument_names_that_differ_only_in_case_stop_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let fault = script_step("take-down", &["worker_pid: 1", "WORKER_PID: 2"]);

    let error = refused_alike(&lab, &with_fault(&fault));

    assert_names_both(&error, "worker_pid", "WORKER_PID", "TUMULT_WORKER_PID");
}

#[test]
fn an_argument_that_takes_the_name_of_a_configuration_value_stops_the_run_before_its_first_step() {
    let lab = lab_with_plugin();
    let definition = with_block(
        &with_fault(&script_step("take-down", &["CONFIG_REGION: north"])),
        "configuration:\n  region:\n    type: inline\n    value: south\n",
    );

    let error = refused_alike(&lab, &definition);

    assert_names_both(
        &error,
        "config_region",
        "CONFIG_REGION",
        "TUMULT_CONFIG_REGION",
    );
}

/// A control that reads the target with the probe of `lab-target`.
const READ_CONTROL: &str = "controls[1]:
  - name: audit
    provider:
      type: script
      plugin: lab-target
      function: read
";

#[test]
fn a_script_step_whose_script_is_in_its_plugin_folder_passes_every_check_and_runs() {
    let lab = lab_with_plugin();
    let definition = with_block(
        &with_fault(&script_step("take-down", &["worker_pid: 1"])),
        READ_CONTROL,
    );
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");

    let validate = ended(&lab, &["validate", "experiment.toon"]);
    let dry_run = ended(&lab, &["run", "experiment.toon", "--dry-run"]);
    let run = ended(&lab, &["run", "experiment.toon", "--no-ingest"]);

    assert_eq!(validate.code, Some(0), "{}", validate.error);
    assert!(validate.stdout.ends_with("\nValidation passed.\n"));
    assert_eq!(dry_run.code, Some(0), "{}", dry_run.error);
    assert!(dry_run
        .stdout
        .contains("\n  - audit: script lab-target::read\n"));
    assert!(dry_run.stdout.contains("\n  2. fault (Action)\n"));
    assert_eq!(run.code, Some(0), "{}", run.error);
    assert!(lab.path("first-step-ran").exists());
    assert!(lab.path("took-down").exists());
}

/// Write the game day `lab.gameday.toon` of `first.toon`, then
/// `second.toon`.
fn write_gameday(lab: &Lab, first: &str, second: &str) {
    std::fs::write(lab.path("first.toon"), first).expect("first experiment");
    std::fs::write(lab.path("second.toon"), second).expect("second experiment");
    let gameday = "title: Lab game day
description: Two experiments, the second one cannot run

experiments[2]:
  - path: first.toon
  - path: second.toon
";
    std::fs::write(lab.path("lab.gameday.toon"), gameday).expect("game day");
}

#[test]
fn a_game_day_whose_second_experiment_cannot_run_stops_before_its_first_experiment_starts() {
    let lab = lab_with_plugin();
    let first = experiment(&first_step(), &leave_marker());
    write_gameday(&lab, &first, &with_fault(&script_step("vanish", &[])));

    let gameday = ended(&lab, &["gameday", "run", "lab.gameday.toon"]);

    assert_eq!(gameday.code, Some(1), "{}", gameday.stdout);
    assert_eq!(
        gameday.error,
        format!(
            "invalid experiment: second.toon: {}",
            cannot_run(&format!(
                "lab-target::vanish: script not found: {}/actions/vanish.sh",
                plugin_folder(&lab)
            ))
        )
    );
    for left in ["first-step-ran", "rolled-back", "lab.gameday.journal.toon"] {
        assert!(!lab.path(left).exists(), "{left} is there: a step ran");
    }
}
