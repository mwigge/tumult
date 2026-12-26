//! What `tumult gameday run` scores.
//!
//! The game days here are real: the binary runs each experiment with `sh`
//! steps on a target that goes down and heals itself after a number of
//! reads. The score is read from what the binary prints and from the
//! journal it writes.
#![cfg(unix)]

mod lab;

#[cfg(target_os = "linux")]
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lab::{count, fatal_error, indented, step, step_within, wait_for, with_block, Lab};
use serde_json::Value;
use tumult_core::types::{ExperimentStatus, GameDayJournal};
#[cfg(target_os = "linux")]
use tumult_core::types::{GameDay, Journal};

/// The target `$1` says `ok` until a fault writes `down` to its state file.
/// Once it is down it heals itself on read number `$2`. Each read adds a
/// line to `$1.log`. A read looks at the state file once: a fault written
/// while a read that saw `ok` is still running counts from the next read.
const TARGET: &str = r#"state="$1.state"
test -f "$state" || echo ok > "$state"
seen=$(cat "$state")
echo "$seen"
echo read >> "$1.log"
test "$seen" = down || exit 0
echo read >> "$1.reads"
test "$(wc -l < "$1.reads")" -lt "$2" || echo ok > "$state"
"#;

/// An experiment on the target `name`: `method` is its method, and the
/// steady state is a target that says `ok`. The target heals on read
/// number `reads` after it went down.
fn experiment(name: &str, method: &str, reads: u32) -> String {
    let probe = format!(
        "{}    tolerance:\n      type: regex\n      pattern: \"^ok$\"\n",
        step("steady", "probe", &format!("sh target.sh {name} {reads}"))
    );
    format!(
        "title: {name}
description: The target {name} heals on read {reads} after it went down

steady_state_hypothesis:
  title: The target says ok
  probes[1]:
{steady}
method[{steps}]:
{method}",
        steady = indented(&probe),
        steps = count(method),
    )
}

/// Write the game day `lab.gameday.toon` of these experiments, with
/// `extra` as further top-level blocks, and the target script.
fn write_gameday(lab: &Lab, experiments: &[(&str, String)], extra: &str) {
    std::fs::write(lab.path("target.sh"), TARGET).expect("target script");
    for (name, definition) in experiments {
        std::fs::write(lab.path(&format!("{name}.toon")), definition).expect("experiment");
    }
    let paths: Vec<String> = experiments
        .iter()
        .map(|(name, _)| format!("  - path: {name}.toon"))
        .collect();
    let gameday = format!(
        "title: Lab game day
description: Real targets, one of them slow to come back

experiments[{count}]:
{paths}

{extra}",
        count = experiments.len(),
        paths = paths.join("\n"),
    );
    std::fs::write(lab.path("lab.gameday.toon"), gameday).expect("game day");
}

/// What `tumult gameday <action> lab.gameday.toon` prints.
fn gameday(lab: &Lab, action: &str, envs: &[(&str, &str)]) -> String {
    let output = lab
        .command(&["gameday", action, "lab.gameday.toon"])
        .envs(envs.iter().copied())
        .output()
        .expect("run tumult");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// The journal the game day wrote next to its file.
fn journal(lab: &Lab) -> GameDayJournal {
    let toon = std::fs::read_to_string(lab.path("lab.gameday.journal.toon")).expect("journal");
    toon_format::decode_default(&toon).expect("the journal is read")
}

/// A method that takes the target `name` down. The run reads its target
/// once before the method and once when the method starts. The fault
/// waits until both reads are done, so every read of a target that is
/// down is a read of the recovery that follows the method.
fn down(name: &str) -> String {
    let settle = format!("until test $(wc -l < {name}.log) -ge 2; do sleep 0.05; done");
    [
        step_within("settle", "action", &settle, 30.0),
        step("fault", "action", &format!("echo down > {name}.state")),
    ]
    .concat()
}

/// A game day passes when two thirds of the runs that measured a recovery
/// come back in two seconds. A run that measured none is left out.
const SCORING: &str =
    "scoring:\n  pass_threshold: 0.75\n  mttr_target_s: 2.0\n  recovery_required: false\n";

/// The same scoring, but each run must show a recovery: a run that
/// measured none counts as a recovery that failed.
const REQUIRED: &str =
    "scoring:\n  pass_threshold: 0.75\n  mttr_target_s: 2.0\n  recovery_required: true\n";

#[test]
fn the_recovery_score_is_the_share_of_runs_that_came_back_within_the_target() {
    let lab = Lab::with_state("ok");
    write_gameday(
        &lab,
        &[
            // The fault changes nothing: no read sees an outage, so the
            // run measures no recovery and is not in the share.
            (
                "stays-up",
                experiment("stays-up", &step("fault", "action", "true"), 1),
            ),
            // Down on the first read, back on the second, one pause of a
            // second later: within the two seconds of the target.
            ("back-fast", experiment("back-fast", &down("back-fast"), 1)),
            (
                "back-fast-too",
                experiment("back-fast-too", &down("back-fast-too"), 1),
            ),
            // Down on three reads, back on the fourth, three seconds later.
            ("back-slow", experiment("back-slow", &down("back-slow"), 3)),
        ],
        SCORING,
    );

    let printed = gameday(&lab, "run", &[]);

    let journal = journal(&lab);
    let recoveries: Vec<Option<f64>> = journal
        .experiment_journals
        .iter()
        .map(tumult_core::types::Journal::recovery_time_s)
        .collect();
    assert_eq!(recoveries[0], None, "stays-up: {recoveries:?}");
    for fast in [1, 2] {
        assert!(
            recoveries[fast].is_some_and(|s| (0.5..2.0).contains(&s)),
            "back-fast: {recoveries:?}"
        );
    }
    assert!(
        recoveries[3].is_some_and(|s| (2.5..10.0).contains(&s)),
        "back-slow: {recoveries:?}"
    );
    // Two of the three runs that saw an outage came back within the two
    // seconds of the target.
    let score = &journal.resilience_score;
    assert!(
        score
            .recovery_compliance
            .is_some_and(|share| (share - 2.0 / 3.0).abs() < 1e-9),
        "{score:?}"
    );
    // 0.30 pass rate + 0.25 * 2/3 recovery + 0.25 load + 0.20 compliance.
    assert!(
        (score.overall - (0.75 + 0.25 * 2.0 / 3.0)).abs() < 1e-9,
        "{score:?}"
    );
    assert_eq!(journal.compliance_status, None);
    for line in [
        "Status:  4/4 PASS (score 0.92 is at or above 0.90)\n",
        "\nGameDay score: 0.92\n",
        "  Pass rate:        1.00\n",
        "  Recovery:         0.67\n",
        "  Load impact:      1.00\n",
        "  Compliance:       1.00\n",
    ] {
        assert!(printed.contains(line), "no {line:?} in:\n{printed}");
    }

    let analysed = gameday(&lab, "analyze", &[]);
    assert!(
        analysed.contains(
            "\nGameDay score: 0.92\n  \
             Pass rate:    1.00  Recovery: 0.67  Load: 1.00  Compliance: 1.00\n  \
             Status: score 0.92 is at or above 0.90\n"
        ),
        "{analysed}"
    );
    assert!(
        analysed.starts_with("GameDay: Lab game day\nStatus:  score 0.92 is at or above 0.90 ("),
        "{analysed}"
    );
}

#[test]
fn a_game_day_journal_stored_with_a_verdict_word_reads_and_shows_its_score_instead() {
    let lab = Lab::with_state("ok");
    let stored = workspace_file("gamedays/q2-postgres-resilience.gameday.journal.toon");
    assert!(stored.contains("\ncompliance_status: COMPLIANT\n"));
    std::fs::write(lab.path("lab.gameday.journal.toon"), stored).expect("journal");

    let analysed = gameday(&lab, "analyze", &[]);

    assert!(
        analysed.contains("\nStatus:  score 1.00 is at or above 0.90 ("),
        "{analysed}"
    );
    assert!(
        analysed.ends_with("\n  Status: score 1.00 is at or above 0.90\n"),
        "{analysed}"
    );
    assert!(!analysed.contains("COMPLIANT"), "{analysed}");
}

#[test]
fn a_game_day_below_the_score_bar_ends_with_exit_code_1_after_it_wrote_its_journal() {
    let lab = Lab::with_state("ok");
    // Stays-up sees no outage, so only back-slow measured a recovery, and
    // it does not come back within the target: a recovery score of 0, and
    // 0.75 in all.
    write_gameday(
        &lab,
        &[
            (
                "stays-up",
                experiment("stays-up", &step("fault", "action", "true"), 1),
            ),
            ("back-slow", experiment("back-slow", &down("back-slow"), 3)),
        ],
        SCORING,
    );

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert_eq!(
        fatal_error(&output.stderr),
        "game day score 0.75 is below 0.90"
    );
    assert!(
        printed.contains("Status:  2/2 PASS (score 0.75 is below 0.90)\n"),
        "{printed}"
    );
    // The runs of a day below its bar are stored all the same, and so is
    // the day.
    assert!(
        printed.ends_with(
            "\nJournal: lab.gameday.journal.toon\n\
             Ingested into persistent analytics store\n\
             Ingested into persistent analytics store\n\
             GameDay stored in persistent analytics store\n"
        ),
        "{printed}"
    );
    assert!(!printed.contains("COMPLIANT"), "{printed}");
    assert_eq!(journal(&lab).compliance_status, None);
}

/// A failover of the target `name`: down for about three seconds after the
/// method, with an RTO of ten seconds. It is the short form of a failover
/// that is back in 40 s against an RTO of 60 s, on a game day whose own
/// target is 30 s.
fn failover(name: &str) -> String {
    with_block(&experiment(name, &down(name), 3), "rto_target_s: 10.0\n")
}

/// An experiment whose fault changes nothing: no read sees an outage.
fn stays_up() -> String {
    experiment("stays-up", &step("fault", "action", "true"), 1)
}

/// An experiment with no steady state to watch, whose fault fails.
fn blind() -> String {
    let method = step("fault", "action", "exit 1");
    format!(
        "title: blind\ndescription: Nothing to watch, and the fault fails\n\nmethod[{steps}]:\n{method}",
        steps = count(&method),
    )
}

#[test]
fn a_step_is_judged_against_its_own_rto_and_a_step_whose_fault_had_no_effect_is_left_out() {
    let lab = Lab::with_state("ok");
    write_gameday(
        &lab,
        &[("failover", failover("failover")), ("stays-up", stays_up())],
        SCORING,
    );

    let printed = gameday(&lab, "run", &[]);

    // Back in about three seconds: within the RTO of ten of the step,
    // though not within the two of the game day.
    let back = journal(&lab).experiment_journals[0].recovery_time_s();
    assert!(
        back.is_some_and(|s| (2.5..10.0).contains(&s)),
        "failover: {back:?}"
    );
    for line in [
        "Status:  2/2 PASS (score 1.00 is at or above 0.90)\n",
        "\nGameDay score: 1.00\n",
        "  Recovery:         1.00\n",
    ] {
        assert!(printed.contains(line), "no {line:?} in:\n{printed}");
    }
}

#[test]
fn a_game_day_that_requires_recovery_fails_a_step_that_measured_none() {
    let lab = Lab::with_state("ok");
    write_gameday(
        &lab,
        &[("failover", failover("failover")), ("stays-up", stays_up())],
        REQUIRED,
    );

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    // Stays-up saw no outage: a recovery that is required and was not
    // measured. 0.30 + 0.25 * 0.5 + 0.25 + 0.20 is below 0.90.
    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert_eq!(
        fatal_error(&output.stderr),
        "game day score 0.88 is below 0.90"
    );
    for line in [
        "Status:  2/2 PASS (score 0.88 is below 0.90)\n",
        "  Recovery:         0.50\n",
    ] {
        assert!(printed.contains(line), "no {line:?} in:\n{printed}");
    }
    let score = journal(&lab).resilience_score;
    assert!((score.overall - 0.875).abs() < 1e-9, "{score:?}");
}

#[test]
fn a_game_day_where_no_step_measured_a_recovery_says_not_measured() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab, &[("stays-up", stays_up())], SCORING);

    let printed = gameday(&lab, "run", &[]);

    for line in [
        "Status:  1/1 PASS (score 1.00 is at or above 0.90)\n",
        "\nGameDay score: 1.00\n",
        "  Recovery:         not measured\n",
    ] {
        assert!(printed.contains(line), "no {line:?} in:\n{printed}");
    }
    let analysed = gameday(&lab, "analyze", &[]);
    assert!(
        analysed.contains(
            "  Pass rate:    1.00  Recovery: not measured  Load: 1.00  Compliance: 1.00\n"
        ),
        "{analysed}"
    );

    // The other three components share the weight of the recovery:
    // (0.30 * 0.5 + 0.25 + 0.20) / 0.75 is 0.80.
    let lab = Lab::with_state("ok");
    write_gameday(
        &lab,
        &[("stays-up", stays_up()), ("blind", blind())],
        SCORING,
    );

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert_eq!(
        fatal_error(&output.stderr),
        "game day score 0.80 is below 0.90"
    );
    for line in [
        "Status:  1/2 PASS (score 0.80 is below 0.90)\n",
        "\nGameDay score: 0.80\n",
        "  Recovery:         not measured\n",
    ] {
        assert!(printed.contains(line), "no {line:?} in:\n{printed}");
    }
}

/// A game day of one experiment whose step adds a line to the file `ran`
/// in the lab, so a test can count the runs of the step.
fn write_marking_gameday(lab: &Lab) {
    let mark = step("mark", "action", "echo run >> ran");
    write_gameday(lab, &[("marks", experiment("marks", &mark, 1))], SCORING);
}

/// The lines the step of the marking game day left: one per run.
fn marks(lab: &Lab) -> String {
    std::fs::read_to_string(lab.path("ran")).unwrap_or_default()
}

#[test]
fn a_second_game_day_run_keeps_the_journal_of_the_first_and_runs_nothing() {
    let lab = Lab::with_state("ok");
    write_marking_gameday(&lab);
    gameday(&lab, "run", &[]);
    let first = std::fs::read(lab.path("lab.gameday.journal.toon")).expect("journal");

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert_eq!(
        fatal_error(&output.stderr),
        "'lab.gameday.journal.toon' holds the result of an earlier run, and Tumult does not write \
         over it.\nTo replace it, add --force to the same command"
    );
    assert_eq!(
        std::fs::read(lab.path("lab.gameday.journal.toon")).expect("journal"),
        first
    );
    // The step ran in the first game day only: the second stopped before
    // its first experiment.
    assert_eq!(marks(&lab), "run\n");
}

#[test]
fn a_game_day_run_with_force_replaces_the_journal_of_the_first() {
    let lab = Lab::with_state("ok");
    write_marking_gameday(&lab);
    gameday(&lab, "run", &[]);
    let first = journal(&lab);

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon", "--force"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{printed}");
    assert_eq!(marks(&lab), "run\nrun\n");
    let second = journal(&lab);
    assert_ne!(second.gameday_id, first.gameday_id);
    assert!(
        printed.ends_with(
            "\nJournal: lab.gameday.journal.toon\nIngested into persistent analytics store\n\
             GameDay stored in persistent analytics store\n"
        ),
        "{printed}"
    );
}

#[test]
fn a_game_day_whose_journal_cannot_be_written_runs_nothing() {
    let lab = Lab::with_state("ok");
    write_marking_gameday(&lab);
    // A directory holds the place of the journal.
    std::fs::create_dir(lab.path("lab.gameday.journal.toon")).expect("directory");

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(
        fatal_error(&output.stderr).contains("must be a regular file"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(marks(&lab), "");
}

/// A load block of two users for `duration_s`, with `profile` as its shape.
fn load_block(duration_s: f64, profile: &str) -> String {
    format!(
        "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/health\"\n  vus: 2\n  \
         duration_s: {duration_s:.1}\n{profile}"
    )
}

/// `tumult gameday run lab.gameday.toon` with the stand-in in the place of
/// `oha`.
fn gameday_run(lab: &Lab) -> Command {
    let mut command = lab.command(&["gameday", "run", "lab.gameday.toon"]);
    command.env("TUMULT_OHA_BINARY", lab.oha_stand_in());
    command
}

#[test]
fn a_game_day_waits_for_its_load_and_no_longer() {
    let lab = Lab::with_state("ok");
    // The one run takes two seconds. The load is planned for three: a
    // second of two users, a second of four, a second of two again. Each
    // second is a window of its own, and a load that is stopped starts no
    // further window.
    let fault = step("fault", "action", "sleep 2");
    let spike = "  profile:\n    type: spike\n    peak_vus: 4\n    after_s: 1.0\n    hold_s: 1.0\n";
    write_gameday(
        &lab,
        &[("stays-up", experiment("stays-up", &fault, 1))],
        &load_block(3.0, spike),
    );

    let output = gameday_run(&lab).output().expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{printed}");
    let journal = journal(&lab);
    // The game day lasts as long as its load: it waited for all of it.
    assert!(
        journal.duration_s >= 3.0,
        "the game day took {}s for a load of 3s",
        journal.duration_s
    );
    let load = journal.load_result.expect("the load left its result");
    // The run and the load went on beside each other, not one after the
    // other. The times of the journal say so however slow the machine is.
    let run = &journal.experiment_journals[0];
    assert!(
        load.started_at_ns < run.ended_at_ns && run.started_at_ns < load.ended_at_ns,
        "the load ran from {} to {}, the run from {} to {}",
        load.started_at_ns,
        load.ended_at_ns,
        run.started_at_ns,
        run.ended_at_ns
    );
    assert_eq!(load.execution.planned_windows, Some(3));
    assert_eq!(load.execution.completed_windows, Some(3));
    assert!(!load.execution.aborted, "{:?}", load.execution);
    assert_eq!(load.total_requests, 120);
    assert!(
        printed.contains(
            "\n\nLoad (oha): 120 requests, 13.3 requests/s, p50 20.0 ms, p95 80.0 ms, \
             p99 100.0 ms, error rate 0.00 %, thresholds met\n\nJournal: "
        ),
        "{printed}"
    );
}

/// How the line about a load ends when the load was cut.
const CUT: &str = ", thresholds not met, cut before its planned end\n\nJournal: ";

/// Start the game day with the events of the runner on stderr.
fn start(lab: &Lab) -> Child {
    gameday_run(lab)
        .env("RUST_LOG", "tumult_core=info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start tumult")
}

fn send_sigint(child: &Child) {
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("send SIGINT");
    assert!(sent.success(), "SIGINT was not sent");
}

/// Wait until the game day of `child` has left the file `name` in the lab.
/// If it never does, stop the binary and fail with what it printed and the
/// files of the lab.
fn wait_or_report(lab: &Lab, mut child: Child, name: &str) -> Child {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !lab.path(name).exists() {
        if Instant::now() < deadline {
            // sleep: interval of the bounded poll for a file of another process.
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        child.kill().expect("stop tumult");
        let output = child.wait_with_output().expect("wait for tumult");
        let mut files: Vec<String> = std::fs::read_dir(lab.path("."))
            .expect("lab directory")
            .map(|entry| {
                entry
                    .expect("lab entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        files.sort();
        panic!(
            "{name} never came\nfiles: {files:?}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    child
}

/// Whether the process whose id is in `file` still runs.
fn is_running(lab: &Lab, file: &str) -> bool {
    let pid = std::fs::read_to_string(lab.path(file)).expect("process id");
    Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .expect("probe the process")
        .success()
}

/// How each run of the game day ended. The game day ended long before the
/// minute of its load: the load says that it was cut and what it had
/// measured by then, and its process is gone.
fn ended_with_its_load_cut(lab: &Lab, started: Instant) -> Vec<ExperimentStatus> {
    let took = started.elapsed();
    assert!(took < Duration::from_secs(30), "the game day took {took:?}");
    let journal = journal(lab);
    let load = journal.load_result.expect("the load left its result");
    assert!(load.execution.aborted, "{:?}", load.execution);
    assert_eq!(load.total_requests, 40);
    assert!(!is_running(lab, "load.pid"), "the load runs on");
    journal
        .experiment_journals
        .into_iter()
        .map(|run| run.status)
        .collect()
}

#[test]
fn a_game_day_that_gets_sigint_stops_its_step_and_cuts_its_load() {
    let lab = Lab::with_state("ok");
    // The step and the load would both run for a minute.
    let fault = step_within(
        "fault",
        "action",
        "sleep 60 & echo $! > sleep.pid; touch started; wait",
        90.0,
    );
    write_gameday(
        &lab,
        &[("long", experiment("long", &fault, 1))],
        &load_block(60.0, ""),
    );
    let started = Instant::now();
    let child = start(&lab);
    let child = wait_or_report(&lab, child, "started");
    wait_for(&lab.path("load.pid"));

    send_sigint(&child);

    let output = child.wait_with_output().expect("wait for tumult");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert_eq!(
        fatal_error(&output.stderr),
        "game day score 0.00 is below 0.90"
    );
    let ended = ended_with_its_load_cut(&lab, started);
    assert_eq!(ended, [ExperimentStatus::Interrupted]);
    assert!(!is_running(&lab, "sleep.pid"), "the step runs on");
    assert!(
        printed.contains("Status:  0/1 PASS (score 0.00 is below 0.90)\n"),
        "{printed}"
    );
    // The interrupted run proves nothing, so the game day has no pass rate.
    assert!(
        printed.contains("GameDay score: 0.00\n  Pass rate:        none\n"),
        "{printed}"
    );
    assert!(printed.contains(CUT), "{printed}");
}

/// Read the events on `stderr` until the one whose message is `message`.
fn await_event(stderr: &mut impl BufRead, message: &str) {
    for line in stderr.lines() {
        let line = line.expect("a line of stderr");
        let event: Value = serde_json::from_str(&line).unwrap_or_default();
        if event["message"] == message {
            return;
        }
    }
    panic!("tumult ended without the event {message:?}");
}

#[test]
fn a_game_day_that_gets_sigint_while_it_waits_for_its_load_cuts_the_load() {
    let lab = Lab::with_state("ok");
    // The one run is over at once. The load is planned for a minute.
    write_gameday(
        &lab,
        &[(
            "stays-up",
            experiment("stays-up", &step("fault", "action", "true"), 1),
        )],
        &load_block(60.0, ""),
    );
    let started = Instant::now();
    let mut child = start(&lab);
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
    await_event(&mut stderr, "gameday waits for its load to end");
    wait_for(&lab.path("load.pid"));

    send_sigint(&child);

    let mut rest = String::new();
    stderr
        .read_to_string(&mut rest)
        .expect("the rest of stderr");
    let output = child.wait_with_output().expect("wait for tumult");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{printed}{rest}");
    let ended = ended_with_its_load_cut(&lab, started);
    assert_eq!(ended, [ExperimentStatus::Completed]);
    assert!(
        printed.contains("Status:  1/1 PASS (score 1.00 is at or above 0.90)\n"),
        "{printed}"
    );
    assert!(printed.contains(CUT), "{printed}");
}

// ── The demo GameDay ──────────────────────────────────────────

/// The `GameDay` that `make demo-check` runs in the demo, the directory of
/// its experiments, and the expectations that name its score.
#[cfg(target_os = "linux")]
const DEMO_GAMEDAY: &str = "demo/kronika/gamedays/platform-resilience.gameday.toon";
#[cfg(target_os = "linux")]
const DEMO_STEPS: &str = "demo/kronika/experiments";
#[cfg(target_os = "linux")]
const DEMO_EXPECTATIONS: &str = "demo/kronika/gamedays/expectations.json";
fn workspace_file(path: &str) -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// Copy the demo `GameDay` and its experiments into the lab as
/// `lab.gameday.toon`, as they ship. Their steps work only in the folder
/// of each run, which Tumult removes with the run, so the copy needs no
/// change.
#[cfg(target_os = "linux")]
fn copy_demo_gameday(lab: &Lab) {
    let text = workspace_file(DEMO_GAMEDAY);
    let gameday: GameDay = toon_format::decode_default(&text).expect("the GameDay is read");
    for step in &gameday.experiments {
        let name = step.path.display().to_string();
        let experiment = workspace_file(&format!("{DEMO_STEPS}/{name}"));
        assert!(
            !experiment.contains("/tmp/"),
            "{name} names a folder of the host"
        );
        std::fs::write(lab.path(&name), experiment).expect("experiment");
    }
    std::fs::write(lab.path("lab.gameday.toon"), text).expect("game day");
}

/// What the demo check compares of a run of the `GameDay`: the facts of each
/// run as its entry names them.
#[cfg(target_os = "linux")]
fn run_facts(run: &Journal) -> Value {
    let met = |phase: &Option<tumult_core::types::HypothesisResult>| phase.as_ref().map(|h| h.met);
    let objectives: BTreeMap<String, Value> = run
        .objectives
        .iter()
        .flat_map(|outcome| &outcome.verdicts)
        .map(|verdict| (verdict.nfr_id.clone(), serde_json::json!(verdict.state)))
        .collect();
    serde_json::json!({
        "status": run.status,
        "hypothesis_before": met(&run.steady_state_before),
        "hypothesis_after": met(&run.steady_state_after),
        "rollbacks": run.rollback_results.len(),
        "objectives": objectives,
    })
}

/// Two of its experiments start the stand-in worker of tumult-rehearsal,
/// which needs `setsid`: a program macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn the_demo_gameday_scores_what_its_expectations_say() {
    let lab = Lab::with_state("ok");
    copy_demo_gameday(&lab);
    let expectations: Value =
        serde_json::from_str(&workspace_file(DEMO_EXPECTATIONS)).expect("the expectations");

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    let gameday = journal(&lab);
    let runs: Vec<(String, Value)> = gameday
        .experiment_journals
        .iter()
        .map(|run| (run.experiment_title.clone(), run_facts(run)))
        .collect();
    let score = &gameday.resilience_score;
    assert_eq!(
        serde_json::json!({
            "overall": (score.overall * 100.0).round() / 100.0,
            "recovery_compliance": score.recovery_compliance.map(|share| (share * 100.0).round() / 100.0),
        }),
        expectations["gamedays"]["platform-resilience.gameday.toon"]["expect"]["score"],
        "{printed}\n{runs:#?}"
    );
    let definition: GameDay =
        toon_format::decode_default(&workspace_file(DEMO_GAMEDAY)).expect("the GameDay");
    assert_eq!(runs.len(), definition.experiments.len(), "{printed}");
    for ((title, facts), step) in runs.iter().zip(&definition.experiments) {
        let name = step.path.display().to_string();
        assert_eq!(
            facts, &expectations["experiments"][&name]["expect"],
            "{name} ({title}):\n{printed}"
        );
    }
}

/// The SLO an objective of the lab names: the steady probe answers for
/// 99 % of its samples.
const LAB_SLO: &str = "id: lab-availability
name: The lab answers
service: lab-target
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
";

/// An experiment on the target `name` whose fault changes nothing, with an
/// objective on its steady probe that names the SLO `lab-availability`.
fn naming_the_lab_slo(name: &str) -> String {
    with_block(
        &experiment(name, &step("fault", "action", "true"), 1),
        "nfr[1]:\n  - id: steady-up\n    kind: error_rate\n    metric: probe.steady.error_rate\n    \
         operator: lte\n    threshold: 0.01\n    slo: lab-availability\n",
    )
}

/// A game day whose first experiment leaves the file `first-ran`, and whose
/// second names the SLO `lab-availability`.
fn write_slo_gameday(lab: &Lab) {
    std::fs::write(lab.path("lab.slo.yaml"), LAB_SLO).expect("SLO file");
    write_gameday(
        lab,
        &[
            (
                "first",
                experiment("first", &step("fault", "action", "touch first-ran"), 1),
            ),
            ("slo-run", naming_the_lab_slo("slo-run")),
        ],
        "",
    );
}

#[test]
fn a_game_day_whose_experiment_names_an_slo_it_was_not_given_runs_nothing() {
    let lab = Lab::with_state("ok");
    write_slo_gameday(&lab);

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon", "--no-ingest"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    let error = fatal_error(&output.stderr);
    assert!(
        error.starts_with(
            "invalid experiment: slo-run.toon: objective steady-up names the SLO \
             lab-availability, and the run has no SLO of that id: give its file with --slo"
        ),
        "{error}"
    );
    assert!(!lab.path("first-ran").exists(), "the first experiment ran");
    assert!(!lab.path("lab.gameday.journal.toon").exists());
}

#[test]
fn a_game_day_given_the_slo_file_runs_the_experiment_that_names_it() {
    let lab = Lab::with_state("ok");
    write_slo_gameday(&lab);

    let output = lab
        .command(&[
            "gameday",
            "run",
            "lab.gameday.toon",
            "--no-ingest",
            "--slo",
            "lab.slo.yaml",
        ])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{printed}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let runs = journal(&lab).experiment_journals;
    assert_eq!(runs.len(), 2, "{printed}");
    assert!(runs[0].slo_impacts.is_empty(), "{:?}", runs[0].slo_impacts);
    let slos: Vec<&str> = runs[1]
        .slo_impacts
        .iter()
        .map(|impact| impact.slo_id.as_str())
        .collect();
    assert_eq!(slos, ["lab-availability"]);
}

/// Keep `LAB_SLO` in the lake of the lab, active, as Krönika saves it,
/// with `bad` of 1,000 events bad on the last complete day of its window.
fn keep_the_lab_slo(lab: &Lab, bad: u64) {
    use tumult_core::slo::{EventCounts, SloDefinition};
    use tumult_lake::{last_complete_day, SloDay, SloDayKey, SloStatus, Store};

    let store = Store::open(&lab.path("lake.duckdb")).expect("the lake");
    let writer = store.writer().expect("the writer of the lake");
    let slo = SloDefinition::from_yaml(LAB_SLO).expect("a valid SLO");
    let now = chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range");
    let version = writer
        .save_slo(&slo, SloStatus::Active, "ada", now)
        .expect("the SLO is saved");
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
fn a_game_day_keeps_the_band_each_named_slo_had_at_its_start_and_warns_in_freeze() {
    let lab = Lab::with_state("ok");
    write_slo_gameday(&lab);
    // 100 bad of 1,000 at a target of 99 %: the budget is spent.
    keep_the_lab_slo(&lab, 100);

    let output = lab
        .command(&[
            "gameday",
            "run",
            "lab.gameday.toon",
            "--no-ingest",
            "--slo",
            "lab.slo.yaml",
        ])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{notices}");
    assert!(
        notices.contains(
            "warning: the SLO lab-availability is in freeze: The error budget is spent: \
             inject no fault in this environment and only verify fixes. The run starts: \
             a run you start is never held.\n"
        ),
        "{notices}"
    );
    let runs = journal(&lab).experiment_journals;
    assert_eq!(runs.len(), 2, "the game day was held: {notices}");
    let advice = runs[1].slo_impacts[0]
        .advice_at_start
        .as_ref()
        .unwrap_or_else(|| panic!("no band at the start: {notices}"));
    assert_eq!(advice.band, tumult_core::slo::TestBand::Freeze);
    assert!(advice.budget_left.abs() < f64::EPSILON, "{advice:?}");
}

#[test]
fn a_game_day_without_a_lake_keeps_no_band_and_says_why() {
    let lab = Lab::with_state("ok");
    write_slo_gameday(&lab);

    let output = lab
        .command(&[
            "gameday",
            "run",
            "lab.gameday.toon",
            "--no-ingest",
            "--slo",
            "lab.slo.yaml",
        ])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{notices}");
    assert!(
        notices.contains(
            "notice: the journal keeps no test advice for the SLO lab-availability: \
             there is no lake at "
        ),
        "{notices}"
    );
    let runs = journal(&lab).experiment_journals;
    assert_eq!(runs[1].slo_impacts[0].advice_at_start, None);
}

#[test]
fn a_game_day_that_stops_early_fails_and_names_each_experiment_it_skipped() {
    let lab = Lab::with_state("ok");
    // The second experiment declares a load whose program is there and can
    // not start: its run ends before its first step, and the game day stops.
    let broken = lab.path("broken-oha");
    tumult_test_utils::write_executable(&broken, "#!/no/such/interpreter\n");
    write_gameday(
        &lab,
        &[
            (
                "stays-up",
                experiment("stays-up", &step("fault", "action", "true"), 1),
            ),
            (
                "no-load",
                with_block(
                    &experiment("no-load", &step("fault", "action", "true"), 1),
                    &load_block(1.0, ""),
                ),
            ),
            (
                "after",
                experiment("after", &step("fault", "action", "touch after-ran"), 1),
            ),
        ],
        "",
    );

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon", "--no-ingest"])
        .env("TUMULT_OHA_BINARY", &broken)
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    let stop = journal(&lab).stopped.expect("the journal says it stopped");
    assert_eq!(stop.position, 2);
    // The journal keeps the words a caller may read; the full text is in
    // the log.
    assert_eq!(
        stop.reason,
        "load startup failed; the log of the service says why"
    );
    let status = format!(
        "Status:  failed, stopped at experiment 2 (no-load.toon): {}\n",
        stop.reason
    );
    assert!(printed.contains(&status), "{printed}");
    assert!(
        printed.contains("  #1 [PASS] stays-up (")
            && printed.contains("  #2 [SKIP] no-load.toon\n  #3 [SKIP] after.toon\n"),
        "{printed}"
    );
    assert_eq!(
        fatal_error(&output.stderr),
        format!(
            "game day failed, stopped at experiment 2 (no-load.toon): {}",
            stop.reason
        )
    );
    assert!(
        !lab.path("after-ran").exists(),
        "an experiment ran after the stop"
    );
}

/// A run of the day that left a process fails the day, whatever its score.
#[cfg(target_os = "linux")]
#[test]
fn a_game_day_whose_run_left_a_process_names_it_and_exits_with_an_error() {
    let lab = Lab::with_state("ok");
    let leaves = "setsid sleep 60 > /dev/null 2>&1 & echo $! > sleep.pid; sleep 0.2";
    let first = experiment("one", &step("leaves", "action", leaves), 1);
    let second = experiment("two", &step("calm", "action", "exit 0"), 1);
    write_gameday(&lab, &[("one", first), ("two", second)], "");

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon", "--no-ingest"])
        .output()
        .expect("run tumult");

    let pid = std::fs::read_to_string(lab.path("sleep.pid")).expect("sleep.pid");
    let pid = pid.trim();
    let ended = Command::new("kill").arg(pid).status().expect("end it");
    assert!(ended.success(), "the process was gone");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("one: a fault may still be active")
            && stderr.contains(&format!("{pid} (sleep)")),
        "{stderr}"
    );
    assert!(
        journal(&lab).passed(),
        "the score of the day is not touched"
    );
}
