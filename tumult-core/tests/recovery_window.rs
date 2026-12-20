//! The recovery window of a run is set by its experiment.
//!
//! The target is a file in a lab directory. The method removes it, and a
//! process it leaves behind puts it back a number of seconds after a read
//! of the probe saw it away, so the outage outlives the method and the
//! time it takes comes from the clock. The steady state is a probe that
//! checks the file is there. The numbers are short: a two second outage
//! stands for the forty second one of the live proof, with the window
//! above or below it.
#![cfg(unix)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{run_experiment, run_gameday, ActivityExecutor, ActivityOutcome};
use tumult_core::runner::{RunConfig, RunnerError};
use tumult_core::types::*;

/// How long the target stays down after a read saw it away, in seconds.
const OUTAGE_S: f64 = 2.0;

/// How late past its window a watch may start its last read: the pause
/// before a read may run long on a busy machine.
const LATE_S: f64 = 0.5;

/// How early before the end of its window a watch may start its last
/// read: the run and the journal read two clocks, which may differ by a
/// little.
const EARLY_S: f64 = 0.05;

/// The longest pause between two reads of a watch that reads every tenth
/// of a second. A watch without the block pauses a second.
const PAUSE_S: f64 = 0.5;

/// The probe of the lab: the target is there. A read that finds it away
/// adds `down` to the file `reads`.
const PROBE: &str = "test -f up || { echo down >> reads; exit 1; }";

/// Waits until a read of the probe saw the target away, for ten seconds
/// at most.
const UNTIL_SEEN: &str =
    "n=0; until grep -qs down reads || test $n -ge 200; do sleep 0.05; n=$((n + 1)); done";

/// Runs the process of a step in the directory of the lab, as a process
/// step does.
struct InLab(PathBuf);

impl ActivityExecutor for InLab {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let Provider::Process {
            path, arguments, ..
        } = &activity.provider
        else {
            panic!("the steps of this lab are processes");
        };
        let started = Instant::now();
        let mut command = Command::new(path);
        command
            .args(arguments)
            .current_dir(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = tumult_core::spawn::alone(|| command.spawn())
            .expect("the process starts")
            .wait_with_output()
            .expect("the process ends");
        ActivityOutcome {
            success: output.status.success(),
            output: Some(String::from_utf8_lossy(&output.stdout).trim().to_string()),
            error: (!output.status.success()).then(|| format!("{}", output.status)),
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }
}

/// A step that runs `command` in `sh`.
fn step(name: &str, activity_type: ActivityType, command: &str) -> Activity {
    Activity {
        name: name.into(),
        activity_type,
        provider: Provider::Process {
            path: "sh".into(),
            arguments: vec!["-c".into(), command.into()],
            env: HashMap::new(),
            timeout_s: Some(10.0),
        },
        ..Default::default()
    }
}

/// A DR experiment whose target is down for [`OUTAGE_S`] after a read saw
/// it away, with an RTO of `rto_target_s` and the recovery block
/// `recovery`.
fn outage(rto_target_s: f64, recovery: RecoveryConfig) -> Experiment {
    let restore = format!("rm -f up; ({UNTIL_SEEN}; sleep {OUTAGE_S}; touch up) >/dev/null 2>&1 &");
    dr_experiment(rto_target_s, &restore, recovery)
}

/// A DR experiment whose method runs `command` in the lab, with an RTO of
/// `rto_target_s` and the recovery block `recovery`.
fn dr_experiment(rto_target_s: f64, command: &str, recovery: RecoveryConfig) -> Experiment {
    Experiment {
        title: "the target comes back after an outage".into(),
        kind: TestKind::Dr,
        rto_target_s: Some(rto_target_s),
        recovery: Some(recovery),
        steady_state_hypothesis: Some(Hypothesis {
            title: "the target is there".into(),
            probes: vec![step("up", ActivityType::Probe, PROBE)],
        }),
        method: vec![step("remove the target", ActivityType::Action, command)],
        ..Experiment::default()
    }
}

/// A window of `window_s` seconds, read every tenth of a second.
fn window(window_s: f64) -> RecoveryConfig {
    RecoveryConfig {
        window_s,
        interval_s: 0.1,
    }
}

/// A window of `window_s` seconds, read once a second, as a run reads by
/// default.
fn window_read_each_second(window_s: f64) -> RecoveryConfig {
    RecoveryConfig {
        window_s,
        interval_s: 1.0,
    }
}

/// A lab whose target is there.
fn lab() -> tempfile::TempDir {
    let lab = tempfile::TempDir::new().expect("lab directory");
    std::fs::write(lab.path().join("up"), "").expect("the target");
    lab
}

fn run(lab: &Path, experiment: &Experiment) -> Result<Journal, RunnerError> {
    let executor: Arc<dyn ActivityExecutor> = Arc::new(InLab(lab.to_path_buf()));
    run_experiment(
        experiment,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    )
}

fn rto(journal: &Journal) -> &NfrVerdict {
    journal
        .objectives
        .as_ref()
        .expect("a recovery target")
        .verdicts
        .iter()
        .find(|verdict| verdict.nfr_id == "rto")
        .expect("a verdict on the rto")
}

fn seconds(ns: i64) -> f64 {
    Duration::from_nanos(u64::try_from(ns).expect("a later time")).as_secs_f64()
}

/// The reads of the watch after the method of `journal`, in time order.
fn watch_reads(journal: &Journal) -> Vec<&ProbeSample> {
    journal
        .probe_samples
        .iter()
        .filter(|sample| sample.phase == SamplePhase::Post)
        .collect()
}

/// Seconds from the start of the watch of `journal` to the start of its
/// last read.
fn last_read_s(journal: &Journal) -> f64 {
    let post = journal.post_result.as_ref().expect("the run watched");
    let last = *watch_reads(journal).last().expect("a read");
    seconds(last.ts_ns - post.started_at_ns)
}

/// The watch of `journal` read the target more than once, and every
/// pause between two reads is shorter than [`PAUSE_S`].
fn assert_read_every_tenth_of_a_second(journal: &Journal) {
    let reads = watch_reads(journal);
    assert!(reads.len() >= 2, "{reads:?}");
    for pair in reads.windows(2) {
        let took_s = Duration::from_millis(pair[0].duration_ms).as_secs_f64();
        let pause_s = seconds(pair[1].ts_ns - pair[0].ts_ns) - took_s;
        assert!(pause_s < PAUSE_S, "a pause of {pause_s}s: {reads:?}");
    }
}

#[test]
fn an_outage_shorter_than_the_window_meets_an_rto_the_window_can_watch() {
    let lab = lab();
    let experiment = outage(3.0, window(3.0));

    let journal = run(lab.path(), &experiment).expect("the run");

    assert_eq!(journal.status, ExperimentStatus::Completed);
    let post = journal.post_result.as_ref().expect("the run watched");
    assert!(post.full_recovery, "{post:?}");
    let verdict = rto(&journal);
    assert_eq!(verdict.state, NfrState::Met, "{verdict:?}");
    assert_eq!(verdict.recovered, Some(true));
    // The target is back two seconds after the read that saw it away, and
    // a read sees it back within the RTO.
    let measured = verdict.observed.expect("a recovery time");
    assert!((1.8..3.0).contains(&measured), "{measured}");
    // The watch stops at the first read that saw the target back, before
    // the end of the window, and reads the target every tenth of a second.
    let reads: Vec<bool> = watch_reads(&journal).iter().map(|read| read.ok).collect();
    assert_eq!(reads.iter().filter(|ok| **ok).count(), 1, "{reads:?}");
    assert_eq!(reads.last(), Some(&true), "{reads:?}");
    assert_read_every_tenth_of_a_second(&journal);
}

#[test]
fn the_same_outage_breaches_the_rto_when_the_window_ends_first() {
    let lab = lab();
    let experiment = outage(3.0, window(1.0));

    let journal = run(lab.path(), &experiment).expect("the run");

    assert_eq!(journal.status, ExperimentStatus::Deviated);
    let post = journal.post_result.as_ref().expect("the run watched");
    assert!(!post.full_recovery, "{post:?}");
    // The watch starts no read after its window, and reads the target
    // every tenth of a second.
    let last_read = last_read_s(&journal);
    assert!(last_read <= 1.0 + LATE_S, "{last_read}: {post:?}");
    assert_read_every_tenth_of_a_second(&journal);
    let verdict = rto(&journal);
    assert_eq!(verdict.state, NfrState::Breached, "{verdict:?}");
    assert_eq!(verdict.recovered, Some(false));
    // The time watched runs from the outage seen to the end of the watch
    // at most.
    let watched = verdict.observed.expect("the time watched");
    let outage = post.outage_started_at_ns.expect("the outage seen");
    assert!(
        watched <= seconds(post.ended_at_ns - outage),
        "{watched}: {post:?}"
    );
}

#[test]
fn a_target_back_half_a_second_before_the_window_ends_counts_as_recovered() {
    let lab = lab();
    // The target is back 2.5 seconds after the method. The window is 3
    // seconds, read once a second.
    let experiment = dr_experiment(
        5.0,
        "rm -f up; (sleep 2.5; touch up) >/dev/null 2>&1 &",
        window_read_each_second(3.0),
    );

    let journal = run(lab.path(), &experiment).expect("the run");

    let post = journal.post_result.as_ref().expect("the run watched");
    assert!(post.full_recovery, "{post:?}");
    assert_eq!(journal.status, ExperimentStatus::Completed);
    let verdict = rto(&journal);
    assert_eq!(verdict.recovered, Some(true), "{verdict:?}");
    assert_eq!(verdict.state, NfrState::Met, "{verdict:?}");
    // The read that saw the target back is the last read, at the end of
    // the window.
    let reads: Vec<bool> = watch_reads(&journal).iter().map(|read| read.ok).collect();
    assert_eq!(reads.last(), Some(&true), "{reads:?}");
    let last_read = last_read_s(&journal);
    assert!(
        (3.0 - EARLY_S..3.0 + LATE_S).contains(&last_read),
        "{last_read}: {post:?}"
    );
}

#[test]
fn a_target_that_never_comes_back_is_watched_for_the_whole_window() {
    let lab = lab();
    // The window is 2.5 seconds, read once a second: the reads come at 0,
    // 1 and 2 seconds, and the last one half a second later.
    let experiment = dr_experiment(5.0, "rm -f up", window_read_each_second(2.5));

    let journal = run(lab.path(), &experiment).expect("the run");

    assert_eq!(journal.status, ExperimentStatus::Deviated);
    let post = journal.post_result.as_ref().expect("the run watched");
    assert!(!post.full_recovery, "{post:?}");
    // The last read starts when the window ends, not a whole second
    // later, and the watch ends with that read.
    let last_read = last_read_s(&journal);
    assert!(
        (2.5 - EARLY_S..2.5 + LATE_S).contains(&last_read),
        "{last_read}: {post:?}"
    );
    assert!(
        (2.5 - EARLY_S..2.5 + LATE_S).contains(&post.duration_s),
        "{post:?}"
    );
    // The time watched runs from the outage seen to that last read.
    let verdict = rto(&journal);
    assert_eq!(verdict.recovered, Some(false), "{verdict:?}");
    let watched = verdict.observed.expect("the time watched");
    assert!(watched >= 2.5 - EARLY_S, "{watched}: {post:?}");
}

#[test]
fn a_game_day_watches_each_run_for_the_window_of_its_experiment() {
    let lab = lab();
    let experiment = outage(3.0, window(1.0));
    let gameday = GameDay {
        title: "Lab game day".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        experiments: vec![GameDayExperiment {
            path: "outage.toon".into(),
            compliance_maps: vec![],
        }],
        scoring: ScoringConfig::default(),
        load: None,
        plan: None,
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(InLab(lab.path().to_path_buf()));

    let journal = run_gameday(
        &gameday,
        &[experiment],
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    )
    .expect("the game day runs");

    let run = &journal.experiment_journals[0];
    let post = run.post_result.as_ref().expect("the run watched");
    assert!(!post.full_recovery, "{post:?}");
    let last_read = last_read_s(run);
    assert!(last_read <= 1.0 + LATE_S, "{last_read}: {post:?}");
    assert_eq!(rto(run).state, NfrState::Breached);
}

#[test]
fn a_run_refuses_a_window_it_cannot_watch_before_anything_runs() {
    let lab = lab();
    let experiment = outage(3.0, window(3601.0));

    let refused = run(lab.path(), &experiment);

    assert!(
        matches!(&refused, Err(RunnerError::InvalidRecovery(reason)) if reason.contains("3600")),
        "{refused:?}"
    );
    assert!(lab.path().join("up").exists(), "the method ran");
}
