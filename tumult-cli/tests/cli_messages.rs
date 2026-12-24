//! What the `tumult` binary says when a command cannot do what it was
//! asked, and what its help says. Each test runs the real binary in a temp
//! dir with a private home and store. The steps of the experiments run `sh`
//! with `true`, `cat` or `touch` in that dir.
#![cfg(unix)]

mod lab;

use std::process::{Output, Stdio};

use lab::{experiment, fatal_error, leave_marker, step, with_block, Lab};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Everything the command printed, for the message of a failed assert.
fn printed(output: &Output) -> String {
    format!(
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr)
    )
}

/// A definition whose method only runs `true`, with a target that declares
/// no version.
fn quiet_run() -> String {
    with_block(
        &experiment(&step("nothing", "action", "true"), &leave_marker()),
        "target:\n  system: review-echo\n",
    )
}

#[test]
fn init_with_a_native_plugin_says_the_file_is_the_plain_starter() {
    let lab = Lab::with_state("ok");
    let output = lab.tumult(&["init", "--plugin", "tumult-ssh"]);
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = text(&output.stdout);
    assert!(!stdout.contains("The first step reads"), "{stdout}");
    assert!(
        stdout.contains("tumult-ssh is a native plugin, so the file is the plain starter"),
        "{stdout}"
    );
}

#[test]
fn perf_with_never_and_another_verdict_is_a_usage_error() {
    let lab = Lab::with_state("ok");
    let output = lab.tumult(&["perf", "checkout", "--fail-on", "regressed,never"]);
    assert_eq!(output.status.code(), Some(2), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("--fail-on never cannot be combined"),
        "{error}"
    );
}

#[test]
fn the_first_run_into_a_new_store_does_not_say_that_nobody_is_asked() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("experiment.toon"), quiet_run()).unwrap();
    let output = lab.tumult(&["run", "experiment.toon", "--journal-path", "journal.toon"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(lab.path("lake.duckdb").exists(), "{}", printed(&output));
    assert!(
        !text(&output.stderr).contains("nobody is asked"),
        "{}",
        printed(&output)
    );
}

#[test]
fn a_run_that_reports_to_nobody_still_says_so() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("experiment.toon"), quiet_run()).unwrap();
    let output = lab.tumult(&[
        "run",
        "experiment.toon",
        "--journal-path",
        "journal.toon",
        "--no-ingest",
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(
        text(&output.stderr).contains("notice: the version of review-echo"),
        "{}",
        printed(&output)
    );
}

#[test]
fn the_load_flags_without_a_load_tool_are_a_usage_error() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("experiment.toon"), quiet_run()).unwrap();
    let output = lab.tumult(&[
        "run",
        "experiment.toon",
        "--journal-path",
        "journal.toon",
        "--no-ingest",
        "--load-vus",
        "50",
        "--load-duration",
        "banana",
    ]);
    assert_eq!(output.status.code(), Some(2), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error
            .contains("--load-script, --load-vus and --load-duration need --load k6 or --load oha"),
        "{error}"
    );
    assert!(!lab.path("journal.toon").exists(), "the run did not start");
}

#[test]
fn a_journal_path_whose_folder_cannot_be_made_names_the_folder_and_runs_nothing() {
    let lab = Lab::with_state("ok");
    let definition = experiment(&step("touch", "action", "touch ran"), &leave_marker());
    std::fs::write(lab.path("experiment.toon"), definition).unwrap();
    // A file where the first folder of the path would go.
    std::fs::write(lab.path("newdir"), "a file").unwrap();
    let output = lab.tumult(&[
        "run",
        "experiment.toon",
        "--journal-path",
        "newdir/sub/journal.toon",
        "--no-ingest",
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("failed to make the folder newdir/sub of the journal"),
        "{error}"
    );
    assert!(!error.contains(".tmp"), "{error}");
    assert!(!lab.path("ran").exists(), "no step ran");
}

/// An empty store at the lab's store path.
fn with_a_store(lab: &Lab) {
    tumult_lake::Store::open(&lab.path("lake.duckdb")).expect("a new store");
}

#[test]
fn a_backup_into_a_folder_that_is_there_names_the_folder() {
    let lab = Lab::with_state("ok");
    with_a_store(&lab);
    std::fs::create_dir(lab.path("bk")).unwrap();
    let output = lab.tumult(&["store", "backup", "--output", "bk"]);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("bk already exists: a backup goes into a new folder"),
        "{error}"
    );
    assert!(!error.contains("os error"), "{error}");
}

#[test]
fn a_restore_of_a_missing_backup_names_it() {
    let lab = Lab::with_state("ok");
    let output = lab.tumult(&[
        "store",
        "restore",
        "--input",
        "nope",
        "--output",
        "restored.duckdb",
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(error.contains("no backup at nope"), "{error}");
    assert!(!error.contains("os error"), "{error}");
}

#[test]
fn a_second_export_into_one_folder_calls_it_an_export() {
    let lab = Lab::with_state("ok");
    with_a_store(&lab);
    let first = lab.tumult(&["store", "export", "--output", "out"]);
    assert!(first.status.success(), "{}", printed(&first));
    let second = lab.tumult(&["store", "export", "--output", "out"]);
    assert_eq!(second.status.code(), Some(1), "{}", printed(&second));
    let error = fatal_error(&second.stderr);
    assert!(error.contains("out already holds an export"), "{error}");
}

#[test]
fn a_parameter_of_a_template_with_none_says_it_takes_none() {
    let lab = Lab::with_state("ok");
    let output = lab.tumult(&["new", "--from", "starter", "--set", "nope=1"]);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("'nope' is not a parameter of template 'starter', which takes none"),
        "{error}"
    );
    assert!(!error.contains("(valid: )"), "{error}");
}

#[test]
fn validate_on_a_gameday_journal_points_to_gameday_analyze() {
    let lab = Lab::with_state("ok");
    std::fs::write(
        lab.path("q2.gameday.journal.toon"),
        "gameday_id: abc\ntitle: Q2\n",
    )
    .unwrap();
    let output = lab.tumult(&["validate", "q2.gameday.journal.toon"]);
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains(
            "q2.gameday.journal.toon looks like a GameDay journal, which `tumult validate` \
             and `tumult run` do not read: read it with `tumult gameday analyze q2.gameday.toon`"
        ),
        "{error}"
    );
}

#[test]
fn an_unknown_filter_value_is_refused_with_the_known_ones() {
    let lab = Lab::with_state("ok");
    let cases: [(&[&str], &str); 4] = [
        (
            &["manual", "list", "--status", "bogus"],
            "draft, submitted, verified, rejected",
        ),
        (
            &["manual", "plans", "list", "--status", "bogus"],
            "planned, fulfilled, cancelled",
        ),
        (
            &["autopilot", "status", "--verdict", "bogus"],
            "enact, downgrade, propose, veto",
        ),
        (
            &["chaosgraph", "query", "--kind", "bogus"],
            "experiment, fault, service, journal, deviation",
        ),
    ];
    for (args, known) in cases {
        let output = lab.tumult(args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            printed(&output)
        );
        let stderr = text(&output.stderr);
        assert!(
            stderr.contains("invalid value 'bogus'"),
            "{args:?}: {stderr}"
        );
        assert!(stderr.contains(known), "{args:?}: {stderr}");
    }
}

#[test]
fn attach_and_sign_off_name_every_way_to_call_them() {
    let lab = Lab::with_state("ok");
    let attach = lab.tumult(&["manual", "attach", "01ABC"]);
    assert_eq!(attach.status.code(), Some(2), "{}", printed(&attach));
    assert!(
        text(&attach.stderr).contains("--link"),
        "{}",
        printed(&attach)
    );
    let sign_off = lab.tumult(&["manual", "sign-off", "01ABC"]);
    assert_eq!(sign_off.status.code(), Some(2), "{}", printed(&sign_off));
    let stderr = text(&sign_off.stderr);
    assert!(stderr.contains("--approve"), "{stderr}");
    assert!(stderr.contains("--reject"), "{stderr}");
}

#[test]
fn the_tui_without_a_terminal_says_so_and_does_not_panic() {
    let lab = Lab::with_state("ok");
    with_a_store(&lab);
    let output = lab
        .command(&["tui"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run tumult");
    assert_eq!(output.status.code(), Some(2), "{}", printed(&output));
    let stderr = text(&output.stderr);
    assert!(!stderr.contains("process.panic"), "{stderr}");
    let error = fatal_error(&output.stderr);
    assert!(error.contains("tumult tui needs a terminal"), "{error}");
}

#[test]
fn new_without_a_terminal_points_to_a_template_and_writes_nothing() {
    let lab = Lab::with_state("ok");
    let output = lab
        .command(&["new", "--out", "picked.toon"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run tumult");
    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("asks you questions, and here is no terminal"),
        "{error}"
    );
    assert!(error.contains("tumult new --from <template>"), "{error}");
    assert!(!lab.path("picked.toon").exists());
}

#[test]
fn validate_warns_in_words_when_the_window_is_shorter_than_the_rto() {
    let lab = Lab::with_state("ok");
    let definition = with_block(
        &experiment(&step("nothing", "action", "true"), &leave_marker()),
        "recovery:\n  window_s: 10\n",
    );
    std::fs::write(lab.path("experiment.toon"), definition).unwrap();
    let output = lab.tumult(&["validate", "experiment.toon"]);
    assert!(output.status.success(), "{}", printed(&output));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(
            "the recovery window of 10 s is shorter than rto_target_s of 30 s: a run that \
             recovers after the window breaches its RTO"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("\"event.name\":\"recovery.window.shorter_than_rto\""),
        "{stderr}"
    );
}

#[test]
fn an_rto_objective_of_a_run_with_no_outage_says_why_it_is_inconclusive() {
    let lab = Lab::with_state("ok");
    let definition = with_block(
        &experiment(&step("nothing", "action", "true"), &leave_marker()),
        "nfr[1]:\n  - id: back-fast\n    kind: rto\n    metric: recovery.mttr_s\n    \
         operator: lte\n    threshold: 5\n",
    );
    let output = lab.run_command(&definition).output().expect("run tumult");
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains(
            "inconclusive: back-fast: recovery.mttr_s must be at most 5, no outage observed"
        ),
        "{stdout}"
    );
}

/// The `<ID>` line of the short help of `args`.
fn id_line(lab: &Lab, args: &[&str]) -> String {
    let mut with_help = args.to_vec();
    with_help.push("-h");
    let output = lab.tumult(&with_help);
    assert!(output.status.success(), "{}", printed(&output));
    text(&output.stdout)
        .lines()
        .find(|line| line.trim_start().starts_with("<ID>"))
        .unwrap_or_else(|| panic!("{args:?}: no <ID> line: {}", printed(&output)))
        .to_string()
}

#[test]
fn the_help_describes_every_argument_and_the_deprecated_migrate() {
    let lab = Lab::with_state("ok");
    for args in [
        &["manual", "show"][..],
        &["manual", "submit"],
        &["manual", "sign-off"],
        &["manual", "attach"],
        &["manual", "verify"],
        &["manual", "plans", "show"],
        &["manual", "plans", "cancel"],
    ] {
        let line = id_line(&lab, args);
        assert!(line.trim() != "<ID>", "{args:?}: {line}");
    }
    let restore = text(&lab.tumult(&["store", "restore", "-h"]).stdout);
    for flag in ["--input <INPUT>", "--output <OUTPUT>"] {
        let line = restore
            .lines()
            .find(|line| line.contains(flag))
            .unwrap_or_else(|| panic!("no {flag}: {restore}"));
        assert!(line.trim() != flag, "{restore}");
    }
    let migrate = text(&lab.tumult(&["store", "migrate", "-h"]).stdout);
    assert!(migrate.contains("deprecated"), "{migrate}");
}

#[test]
fn mcp_serve_takes_its_workspace_from_the_flag_and_stops_when_it_is_no_folder() {
    let lab = Lab::with_state("ok");

    let output = lab.tumult(&["mcp", "serve", "--workspace", "no-such-folder"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    let error = fatal_error(&output.stderr);
    assert!(error.contains("MCP workspace"), "{error}");
    assert!(error.contains("no-such-folder"), "{error}");
}

/// A folder with a journal of a run usually holds its experiment too. That
/// file is no broken journal, so nothing is said of it.
#[test]
fn an_experiment_beside_its_journal_is_not_told_as_a_broken_journal() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("experiment.toon"), quiet_run()).unwrap();
    let ran = lab.tumult(&["run", "experiment.toon"]);
    assert!(ran.status.success(), "{}", printed(&ran));
    std::fs::write(lab.path("broken.toon"), "not valid {{{").unwrap();

    for command in [
        &["trend", "."][..],
        &["compliance", "--framework", "dora", "."][..],
    ] {
        let output = lab.tumult(command);
        assert!(output.status.success(), "{}", printed(&output));
        let said = text(&output.stderr);
        assert!(said.contains("broken.toon"), "{command:?}: {said}");
        assert!(!said.contains("experiment.toon"), "{command:?}: {said}");
    }
}
