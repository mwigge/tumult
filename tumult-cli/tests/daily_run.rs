//! What a person sees on a daily run of `tumult run` and `tumult gameday`.
//!
//! Each test runs the binary against the lab: a state file that real `sh`
//! steps read and write. A test on a terminal runs the binary under
//! `script` (util-linux), which gives it a terminal and records what the
//! terminal shows. A test off a terminal reads the pipes.
#![cfg(target_os = "linux")]

mod lab;

use std::process::{Command, Stdio};

use lab::{experiment, fatal_error, heal, inject, with_block, Lab};
use tumult_core::journal::read_journal;

/// A recovery window of one second, read twice a second, so a run that
/// does not come back ends soon.
const SHORT_WINDOW: &str = "recovery:\n  window_s: 1.0\n  interval_s: 0.5\n";

/// An experiment whose fault keeps the target down. It watches for
/// recovery for one second, deviates, and its rollback heals the target.
/// Its recovery target fits the window, so it logs no warning.
fn deviating() -> String {
    let definition = experiment(&inject(), &heal()).replacen("rto_target_s: 30.0", "", 1);
    with_block(&definition, SHORT_WINDOW)
}

/// An experiment that completes: the method heals a target that is up.
/// Its recovery target of 30 s is longer than its window of one second.
fn completing_with_a_long_rto() -> String {
    with_block(&experiment(&heal(), &heal()), SHORT_WINDOW)
}

/// `word` quoted for `sh`.
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// What a terminal shows when `tumult args` runs in the lab, and the exit
/// code.
fn on_a_terminal(lab: &Lab, args: &[&str]) -> (Option<i32>, String) {
    lab.allow_the_steps_of(args);
    let line: Vec<String> = std::iter::once(env!("CARGO_BIN_EXE_tumult"))
        .chain(args.iter().copied())
        .map(quoted)
        .collect();
    let output = Command::new("script")
        .args(["-q", "-e", "-c", &line.join(" "), "/dev/null"])
        .current_dir(lab.path(""))
        .env("HOME", lab.path(""))
        .env("TUMULT_LAKE_PATH", lab.path("lake.duckdb"))
        .env("SHELL", "/bin/sh")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("TUMULT_ENVIRONMENT")
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .env_remove("NO_COLOR")
        .stdin(Stdio::null())
        .output()
        .expect("run tumult under script");
    let shown = String::from_utf8_lossy(&output.stdout).replace('\r', "");
    (output.status.code(), shown)
}

/// The lines of `shown` that start with `error:`.
fn error_lines(shown: &str) -> Vec<&str> {
    shown
        .lines()
        .filter(|line| line.starts_with("error:"))
        .collect()
}

/// Asserts that the terminal shows no log line of a fatal error.
fn assert_no_fatal_log(shown: &str) {
    assert!(!shown.contains("unrecoverable"), "{shown}");
    assert!(!shown.contains("process.fatal"), "{shown}");
}

/// Write the game day `lab.gameday.toon` of the one experiment
/// `definition`.
fn write_gameday(lab: &Lab, definition: &str) {
    std::fs::write(lab.path("one.toon"), definition).expect("experiment");
    let gameday = "title: Lab game day
description: One experiment on the lab

experiments[1]:
  - path: one.toon
";
    std::fs::write(lab.path("lab.gameday.toon"), gameday).expect("game day");
}

#[test]
fn a_deviated_run_on_a_terminal_ends_with_its_summary_and_no_error_line() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("mine.toon"), deviating()).expect("experiment");

    let (code, shown) = on_a_terminal(&lab, &["run", "mine.toon", "--no-ingest"]);

    assert_eq!(code, Some(1), "{shown}");
    assert!(shown.contains("Status: Deviated\n"), "{shown}");
    assert_no_fatal_log(&shown);
    assert!(error_lines(&shown).is_empty(), "{shown}");
    assert!(shown.contains("Journal SHA-256: "), "{shown}");
}

#[test]
fn a_deviated_run_off_a_terminal_still_ends_with_the_fatal_event_for_log_readers() {
    let lab = Lab::with_state("ok");

    let output = lab.run_command(&deviating()).output().expect("run tumult");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "experiment finished with status: Deviated"
    );
}

#[test]
fn a_mistake_on_a_terminal_is_one_plain_error_line() {
    let lab = Lab::with_state("ok");

    let (code, shown) = on_a_terminal(&lab, &["validate", "missing.toon"]);

    assert_eq!(code, Some(1), "{shown}");
    assert_no_fatal_log(&shown);
    let errors = error_lines(&shown);
    assert_eq!(errors.len(), 1, "{shown}");
    assert!(errors[0].contains("missing.toon"), "{shown}");
}

#[test]
fn a_usage_error_on_a_terminal_is_a_plain_error_line_with_exit_code_2() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("mine.toon"), deviating()).expect("experiment");

    let (code, shown) = on_a_terminal(&lab, &["run", "mine.toon", "--load-vus", "50"]);

    assert_eq!(code, Some(2), "{shown}");
    assert_no_fatal_log(&shown);
    assert_eq!(
        error_lines(&shown),
        ["error: --load-script, --load-vus and --load-duration need --load k6 or --load oha"],
        "{shown}"
    );
}

#[test]
fn a_message_of_many_lines_on_a_terminal_shows_as_lines() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab, &deviating());

    let (code, shown) = on_a_terminal(&lab, &["validate", "lab.gameday.toon"]);

    assert_eq!(code, Some(1), "{shown}");
    assert!(!shown.contains("\\n"), "{shown}");
    assert!(
        shown
            .lines()
            .any(|line| line.starts_with("hint: lab.gameday.toon looks like a GameDay file")),
        "{shown}"
    );
}

#[test]
fn a_gameday_below_its_bar_on_a_terminal_ends_with_its_summary_and_no_error_line() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab, &deviating());

    let (code, shown) = on_a_terminal(&lab, &["gameday", "run", "lab.gameday.toon"]);

    assert_eq!(code, Some(1), "{shown}");
    assert!(shown.contains("is below 0.90"), "{shown}");
    assert_no_fatal_log(&shown);
    assert!(error_lines(&shown).is_empty(), "{shown}");
}

#[test]
fn a_second_run_into_the_same_journal_is_refused_with_both_ways_on() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("mine.toon"), experiment(&heal(), &heal())).expect("experiment");
    let first = lab.tumult(&["run", "mine.toon", "--no-ingest"]);
    assert_eq!(first.status.code(), Some(0));
    let journal = std::fs::read(lab.path("journal.toon")).expect("journal");

    let second = lab.tumult(&["run", "mine.toon", "--no-ingest"]);

    assert_eq!(second.status.code(), Some(1));
    assert_eq!(
        fatal_error(&second.stderr),
        "'journal.toon' holds the result of an earlier run, and Tumult does not write over it.\n\
         To replace it: tumult run mine.toon --force\n\
         To keep it: tumult run mine.toon --journal-path runs/<name>.journal.toon"
    );
    assert_eq!(
        std::fs::read(lab.path("journal.toon")).expect("journal"),
        journal,
        "the refused run must leave the journal as it was"
    );
}

#[test]
fn a_journal_path_in_folders_that_are_not_there_makes_them() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("mine.toon"), experiment(&heal(), &heal())).expect("experiment");

    let output = lab.tumult(&[
        "run",
        "mine.toon",
        "--no-ingest",
        "--journal-path",
        "runs/2026/a.journal.toon",
    ]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let journal = read_journal(&lab.path("runs/2026/a.journal.toon")).expect("journal");
    assert_eq!(journal.experiment_title, "Probe tolerance");
}

#[test]
fn a_run_says_when_it_watches_for_recovery_and_that_the_state_did_not_come_back() {
    let lab = Lab::with_state("ok");

    let output = lab.run_command(&deviating()).output().expect("run tumult");

    let stderr = String::from_utf8_lossy(&output.stderr);
    let watching: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("Watching"))
        .collect();
    assert_eq!(
        watching,
        ["Watching for recovery for at most 1 s"],
        "{stderr}"
    );
    let journal = lab.journal(&output);
    let watched = journal.post_result.expect("a watch").duration_s;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = format!(
        "Recovery: the steady state did not come back in the {watched:.1} s the run watched\n"
    );
    assert!(stdout.contains(&line), "{stdout}");
}

#[test]
fn a_run_that_comes_back_has_no_line_about_a_missing_recovery() {
    let lab = Lab::with_state("ok");

    let output = lab
        .run_command(&completing_with_a_long_rto())
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("Recovery:"), "{stdout}");
}

/// An experiment that only acts: it has no steady state to watch.
const NO_STEADY_STATE: &str = r#"title: Only acts
description: A run with nothing to watch

method[1]:
  - name: act
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "true"
      timeout_s: 5.0
"#;

#[test]
fn a_run_without_a_steady_state_does_not_say_that_it_watches_for_recovery() {
    let lab = Lab::with_state("ok");

    let output = lab
        .run_command(NO_STEADY_STATE)
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("Watching"), "{stderr}");
}

#[test]
fn a_control_character_in_an_error_cannot_steer_the_terminal() {
    let lab = Lab::with_state("ok");

    let (code, shown) = on_a_terminal(&lab, &["validate", "\u{1b}[2Jgone.toon"]);

    assert_eq!(code, Some(1), "{shown}");
    assert!(!shown.contains('\u{1b}'), "{shown:?}");
    let errors = error_lines(&shown);
    assert_eq!(errors.len(), 1, "{shown}");
    assert!(errors[0].contains("\\u{1b}[2Jgone.toon"), "{shown}");
}

/// How many `recovery.window.shorter_than_rto` events `stderr` holds.
fn window_warnings(stderr: &[u8]) -> usize {
    String::from_utf8_lossy(stderr)
        .matches("\"event.name\":\"recovery.window.shorter_than_rto\"")
        .count()
}

#[test]
fn a_run_warns_once_about_a_window_shorter_than_its_rto() {
    let lab = Lab::with_state("ok");

    let output = lab
        .run_command(&completing_with_a_long_rto())
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(window_warnings(&output.stderr), 1);
}

#[test]
fn a_gameday_run_warns_once_per_experiment_about_a_window_shorter_than_its_rto() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab, &completing_with_a_long_rto());

    let output = lab.tumult(&["gameday", "run", "lab.gameday.toon"]);

    assert_eq!(window_warnings(&output.stderr), 1);
}

#[test]
fn a_value_that_a_var_fills_is_checked_once_filled_before_the_first_step() {
    let lab = Lab::with_state("ok");
    let target = "target:\n  system: lab\n  version: \"${ver}\"\n";
    let method = lab::step("touch", "action", "touch ran");
    let definition = with_block(&experiment(&method, &heal()), target);
    std::fs::write(lab.path("mine.toon"), definition).expect("experiment");
    let too_long = format!("ver={}", "9".repeat(129));

    let output = lab.tumult(&["run", "mine.toon", "--no-ingest", "--var", &too_long]);

    assert_eq!(output.status.code(), Some(1));
    let error = fatal_error(&output.stderr);
    assert!(error.contains("a version is at most 128 bytes"), "{error}");
    assert!(!lab.path("ran").exists(), "no step ran");
}

#[test]
fn gameday_analyze_takes_the_journal_file_as_well_as_the_gameday_file() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab, &completing_with_a_long_rto());
    let ran = lab.tumult(&["gameday", "run", "lab.gameday.toon"]);
    assert!(lab.path("lab.gameday.journal.toon").exists(), "{ran:?}");

    let by_gameday = lab.tumult(&["gameday", "analyze", "lab.gameday.toon"]);
    let by_journal = lab.tumult(&["gameday", "analyze", "lab.gameday.journal.toon"]);

    assert_eq!(
        by_journal.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&by_journal.stderr)
    );
    assert_eq!(by_journal.stdout, by_gameday.stdout);
    assert!(String::from_utf8_lossy(&by_journal.stdout).starts_with("GameDay: Lab game day\n"));
}
