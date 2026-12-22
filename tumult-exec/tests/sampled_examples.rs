//! Shipped experiments that change this host, run by the real runner and
//! the real process provider.
//!
//! The runner samples the probes of the steady state while the method runs,
//! at any moment. These tests pick the moments that hurt: a sample between
//! two steps, and a target that ends a moment after the kill is sent. Each
//! run must end as the expectations file of its set says.
//!
//! Each experiment works only in the folder of its run, and its target is
//! the stand-in worker of tumult-rehearsal, so it runs as it ships. A test
//! never ends a process that it did not start, and writes only in a folder
//! of its own. The worker starts with `setsid`, so these tests run on
//! Linux only.
#![cfg(target_os = "linux")]

mod policy;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tumult_core::controls::{ControlRegistry, ProviderControl};
use tumult_core::engine::{parse_experiment, validate_experiment};
use tumult_core::runner::{
    run_experiment_with_sampling, ActivityExecutor, ActivityOutcome, RunConfig, SamplingConfig,
};
use tumult_core::slo::SloDefinition;
use tumult_core::types::{Activity, Experiment, HypothesisResult, Journal, NfrState};
use tumult_exec::ProviderExecutor;

const PROCESS_KILL: &str = "examples/process-kill.toon";
const BATCH_POOL: &str = "demo/kronika/experiments/batch-worker-pool.toon";
/// The SLO example of the Tour, and the file of the SLO it names.
const JOBS_SLO: &str = "demo/kronika/experiments/api-worker-jobs-slo.toon";
const JOBS_SLO_FILE: &str = "demo/kronika/slos/jobs-availability.json";

/// The command line the target of the process kill example had when it
/// killed by pattern: a process of the host that the run must not touch.
const OLD_TARGET: [&str; 2] = ["sleep", "300"];
/// The step of the process kill example that ends the target.
const KILL_STEP: &str = "kill-process";
/// How long the late target holds the kill before it acts on it.
const LATE_EXIT: Duration = Duration::from_millis(300);
/// The area of the target of the process kill example, as the worker sees
/// it at the end of its folder.
const TARGET_AREA: &str = "/rehearsal/target";
/// How long the method waits for the sampler to take one more sample.
const SAMPLE_WAIT: Duration = Duration::from_secs(30);

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits in the workspace root")
        .to_path_buf()
}

/// A shipped experiment, with each `(from, to)` of `renames` applied to its
/// text. Every mention of `from` must be renamed, or the test would touch
/// what the shipped file touches.
fn shipped(file: &str, renames: &[(&str, &str)]) -> Experiment {
    let mut text = std::fs::read_to_string(workspace_root().join(file)).expect("read the file");
    for (from, to) in renames {
        let mentions = text.matches(from).count();
        assert!(mentions > 0, "{file} no longer names {from}");
        text = text.replace(from, to);
        assert_eq!(text.matches(to).count(), mentions, "{file}: rename {from}");
    }
    let experiment = parse_experiment(&text).expect("parse the file");
    validate_experiment(&experiment).expect("validate the file");
    experiment
}

/// The facts the proof gate compares, as the expectations file next to
/// `file` names them.
fn expected(file: &str) -> serde_json::Value {
    let path = workspace_root().join(file);
    let set = path.with_file_name("expectations.json");
    let body: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(set).expect("read the expectations"))
            .expect("parse the expectations");
    let name = path.file_name().and_then(|n| n.to_str()).expect("a name");
    let expect = &body["experiments"][name]["expect"];
    serde_json::json!({
        "status": expect["status"],
        "hypothesis_before": expect["hypothesis_before"],
        "hypothesis_after": expect["hypothesis_after"],
        "rollbacks": expect["rollbacks"],
    })
}

/// The same facts, read from a journal.
fn facts(journal: &Journal) -> serde_json::Value {
    let met = |phase: &Option<HypothesisResult>| phase.as_ref().map(|h| h.met);
    serde_json::json!({
        "status": journal.status,
        "hypothesis_before": met(&journal.steady_state_before),
        "hypothesis_after": met(&journal.steady_state_after),
        "rollbacks": journal.rollback_results.len(),
    })
}

/// The steps of the method, each with its status and output.
fn steps(journal: &Journal) -> Vec<String> {
    journal
        .method_results
        .iter()
        .map(|step| {
            let output = step.output.as_deref().unwrap_or("");
            let error = step.error.as_deref().unwrap_or("");
            format!("{} {:?} {output}{error}", step.name, step.status)
        })
        .collect()
}

fn assert_ends_as_expected(file: &str, journal: &Journal) {
    assert_eq!(
        facts(journal),
        expected(file),
        "{file}, steps: {:?}",
        steps(journal)
    );
}

/// What the method does around its steps.
enum Schedule {
    /// Wait until the sampler has taken one more sample of the steady state.
    SampleBetweenSteps,
    /// Run each step as it comes.
    AsItComes,
    /// Stop the target just before the kill and let it go on a moment
    /// later: a target that acts on the kill late.
    TargetEndsLate,
}

/// The process kill tests share the area of their target: one at a time.
static ONE_TARGET: Mutex<()> = Mutex::new(());

/// The temp folder of the runs of the process kill test that holds
/// [`ONE_TARGET`]: the private copies of the plugins go there, so the test
/// finds the processes of its own runs by their full path.
static TARGET_TEMP: Mutex<Option<PathBuf>> = Mutex::new(None);

/// A temp folder of one test for the private copies of its runs, set as
/// `TMPDIR` while the test holds it. Every test of this file takes one, so
/// no run of one test makes its copy in the folder of another.
struct OwnRuns {
    _env: tumult_test_utils::EnvGuard,
    temp: tempfile::TempDir,
}

fn own_runs() -> OwnRuns {
    // The lock first: the folder of this test is made where no other test
    // of this file moved the temp folder.
    let mut env = tumult_test_utils::EnvGuard::lock();
    let temp = tempfile::tempdir().expect("a temp folder");
    env.set("TMPDIR", temp.path());
    OwnRuns { _env: env, temp }
}

/// The target area for one test, with a temp folder of its own.
struct OneTarget {
    _runs: OwnRuns,
    _one: MutexGuard<'static, ()>,
}

fn one_target() -> OneTarget {
    let one = ONE_TARGET.lock().unwrap_or_else(PoisonError::into_inner);
    let runs = own_runs();
    *TARGET_TEMP.lock().unwrap_or_else(PoisonError::into_inner) =
        Some(runs.temp.path().to_path_buf());
    OneTarget {
        _runs: runs,
        _one: one,
    }
}

/// The temp folder of the test that holds the target.
fn target_temp() -> PathBuf {
    TARGET_TEMP
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .expect("a test that holds the target")
}

/// The beat of the stand-in worker of the target area of a run of this
/// test binary: the process that the kill ends. None when no such process
/// runs.
fn target_beat() -> Option<libc::pid_t> {
    let own = target_temp();
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let Ok(line) = std::fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let words: Vec<&[u8]> = line.split(|b| *b == 0).collect();
        let is_worker = words
            .get(1)
            .is_some_and(|w| w.ends_with(b"/rehearsal-worker.sh"));
        let prefix = own.as_os_str().as_encoded_bytes();
        let in_target = words.get(2).is_some_and(|w| {
            w.starts_with(prefix)
                && w.get(prefix.len()) == Some(&b'/')
                && w.ends_with(TARGET_AREA.as_bytes())
        });
        if is_worker && in_target && words.get(5) == Some(&&b"beat"[..]) {
            found.push(pid);
        }
    }
    assert!(found.len() <= 1, "more than one target runs: {found:?}");
    found.pop()
}

/// Send `signal` to `pid`, a process this test started through its run.
fn signal(pid: libc::pid_t, signal: libc::c_int) -> bool {
    // SAFETY: kill takes any pid and signal and reports a bad one.
    unsafe { libc::kill(pid, signal) == 0 }
}

#[derive(Default)]
struct Samples {
    started: u64,
    finished: u64,
}

/// Runs every step with the real provider and holds the method to a
/// schedule.
struct Scheduled {
    provider: ProviderExecutor,
    schedule: Schedule,
    steady_state: Vec<String>,
    samples: Mutex<Samples>,
    sampled: Condvar,
    /// True when the schedule could not be kept.
    missed: Mutex<bool>,
}

impl Scheduled {
    fn new(experiment: &Experiment, schedule: Schedule) -> Self {
        let steady_state = experiment
            .steady_state_hypothesis
            .iter()
            .flat_map(|hypothesis| hypothesis.probes.iter())
            .map(|probe| probe.name.clone())
            .collect();
        Self {
            provider: policy::experiment_executor(experiment),
            schedule,
            steady_state,
            samples: Mutex::new(Samples::default()),
            sampled: Condvar::new(),
            missed: Mutex::new(false),
        }
    }

    fn samples(&self) -> MutexGuard<'_, Samples> {
        self.samples.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn miss(&self) {
        *self.missed.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }

    fn missed(&self) -> bool {
        *self.missed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for a sample that starts after this call and ends.
    fn wait_for_a_new_sample(&self) {
        let samples = self.samples();
        let wanted = samples.started + 1;
        let (samples, wait) = self
            .sampled
            .wait_timeout_while(samples, SAMPLE_WAIT, |s| s.finished < wanted)
            .unwrap_or_else(PoisonError::into_inner);
        drop(samples);
        if wait.timed_out() {
            self.miss();
        }
    }

    fn after_step(&self) {
        match &self.schedule {
            Schedule::SampleBetweenSteps => self.wait_for_a_new_sample(),
            Schedule::AsItComes | Schedule::TargetEndsLate => {}
        }
    }

    /// Stop the target, and let it go on after [`LATE_EXIT`]: the kill
    /// that comes in between waits until then.
    fn hold_the_target(&self) {
        let Some(beat) = target_beat() else {
            self.miss();
            return;
        };
        if !signal(beat, libc::SIGSTOP) {
            self.miss();
            return;
        }
        std::thread::spawn(move || {
            // sleep: the late end is the fault under test.
            std::thread::sleep(LATE_EXIT);
            signal(beat, libc::SIGCONT);
        });
    }

    fn before_step(&self, step: &Activity) {
        if matches!(self.schedule, Schedule::TargetEndsLate) && step.name == KILL_STEP {
            self.hold_the_target();
        }
    }
}

impl ActivityExecutor for Scheduled {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let counted = self.steady_state.contains(&activity.name);
        if counted {
            self.samples().started += 1;
        }
        let outcome = self.provider.execute(activity);
        if counted {
            self.samples().finished += 1;
            self.sampled.notify_all();
        }
        outcome
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        self.before_step(activity);
        let outcome = self.provider.execute_until(activity, stop);
        self.after_step();
        outcome
    }

    fn execute_control(
        &self,
        activity: &Activity,
        identity: &tumult_core::controls::ControlIdentity,
    ) -> ActivityOutcome {
        self.provider.execute_control(activity, identity)
    }
}

/// Run `experiment` as `tumult run` does: its controls share the executor
/// of the run.
fn run(experiment: &Experiment, scheduled: &Arc<Scheduled>) -> Journal {
    let executor: Arc<dyn ActivityExecutor> = scheduled.clone();
    let mut controls = ControlRegistry::new();
    for control in &experiment.controls {
        controls.register(Box::new(ProviderControl::new(
            control.clone(),
            executor.clone(),
        )));
    }
    let sampling = SamplingConfig {
        interval: Duration::from_millis(100),
        recovery_interval: Duration::from_millis(100),
        ..SamplingConfig::default()
    };
    run_experiment_with_sampling(
        experiment,
        &executor,
        &Arc::new(controls),
        &RunConfig::without_policy_file(),
        &sampling,
    )
    .expect("the run starts")
}

/// A process of the host that is not the target: ended when it drops.
struct Bystander(std::process::Child);

impl Drop for Bystander {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_process_kill_example_completes_when_a_sample_runs_between_its_steps() {
    let _one = one_target();
    let experiment = shipped(PROCESS_KILL, &[]);
    let scheduled = Arc::new(Scheduled::new(&experiment, Schedule::SampleBetweenSteps));

    let journal = run(&experiment, &scheduled);

    assert!(
        !scheduled.missed(),
        "the sampler took no sample between steps"
    );
    assert_ends_as_expected(PROCESS_KILL, &journal);
}

#[test]
fn the_process_kill_example_ends_no_process_it_did_not_start() {
    let _one = one_target();
    let [program, argument] = OLD_TARGET;
    let mut bystander = Bystander(
        Command::new(program)
            .arg(argument)
            .spawn()
            .expect("start a bystander"),
    );
    let experiment = shipped(PROCESS_KILL, &[]);
    let scheduled = Arc::new(Scheduled::new(&experiment, Schedule::AsItComes));

    let journal = run(&experiment, &scheduled);

    assert!(
        journal.method_results.iter().any(|s| s.name == KILL_STEP),
        "the example has no step {KILL_STEP}"
    );
    assert_ends_as_expected(PROCESS_KILL, &journal);
    assert!(
        bystander.0.try_wait().expect("ask the bystander").is_none(),
        "the run ended a process of the host"
    );
}

#[test]
fn the_process_kill_example_completes_when_the_target_ends_after_the_kill() {
    let _one = one_target();
    let experiment = shipped(PROCESS_KILL, &[]);
    let scheduled = Arc::new(Scheduled::new(&experiment, Schedule::TargetEndsLate));

    let journal = run(&experiment, &scheduled);

    assert!(!scheduled.missed(), "the target was not held");
    let kill = journal
        .method_results
        .iter()
        .find(|step| step.name == KILL_STEP)
        .expect("the example has its kill step");
    assert!(
        kill.duration_ms >= u64::try_from(LATE_EXIT.as_millis()).expect("a short time"),
        "the kill returned before the target ended: {} ms",
        kill.duration_ms
    );
    assert_ends_as_expected(PROCESS_KILL, &journal);
    assert_eq!(target_beat(), None, "the run leaves no target behind");
}

#[test]
fn the_batch_pool_experiment_completes_when_a_sample_runs_between_its_steps() {
    let _runs = own_runs();
    let experiment = shipped(BATCH_POOL, &[]);
    let scheduled = Arc::new(Scheduled::new(&experiment, Schedule::SampleBetweenSteps));

    let journal = run(&experiment, &scheduled);

    assert!(
        !scheduled.missed(),
        "the sampler took no sample between steps"
    );
    assert_ends_as_expected(BATCH_POOL, &journal);
}

/// The SLO the SLO example names, from its file in the demo.
fn jobs_slo() -> SloDefinition {
    let text = std::fs::read_to_string(workspace_root().join(JOBS_SLO_FILE)).expect("read the SLO");
    SloDefinition::from_yaml(&text).expect("the SLO file is valid")
}

/// The verdict a journal gives each objective, by id.
fn verdicts(journal: &Journal) -> Vec<(String, NfrState)> {
    journal
        .objectives
        .iter()
        .flat_map(|outcome| outcome.verdicts.iter())
        .map(|verdict| (verdict.nfr_id.clone(), verdict.state))
        .collect()
}

/// Run the SLO example with its SLO at `sampling`, as tumult-mcp runs it:
/// the provider runs every step, in the folder of the run.
fn run_the_jobs_slo_example(sampling: &SamplingConfig) -> Journal {
    let experiment = shipped(JOBS_SLO, &[]);
    let executor: Arc<dyn ActivityExecutor> = Arc::new(policy::experiment_executor(&experiment));
    let mut controls = ControlRegistry::new();
    for control in &experiment.controls {
        controls.register(Box::new(ProviderControl::new(
            control.clone(),
            executor.clone(),
        )));
    }
    let config = RunConfig {
        slos: vec![jobs_slo()],
        ..RunConfig::without_policy_file()
    };
    run_experiment_with_sampling(
        &experiment,
        &executor,
        &Arc::new(controls),
        &config,
        sampling,
    )
    .expect("the run starts")
}

#[test]
fn the_jobs_slo_example_ends_the_same_and_costs_its_slo_at_each_cadence() {
    let _runs = own_runs();
    let fast = SamplingConfig {
        interval: Duration::from_millis(100),
        recovery_interval: Duration::from_millis(100),
        ..SamplingConfig::default()
    };
    for sampling in [SamplingConfig::default(), fast] {
        let journal = run_the_jobs_slo_example(&sampling);

        assert_ends_as_expected(JOBS_SLO, &journal);
        assert_eq!(
            verdicts(&journal),
            [("jobs-accepted".to_string(), NfrState::Breached)],
            "{sampling:?}, steps: {:?}",
            steps(&journal)
        );
        let impact = &journal.slo_impacts[0];
        assert_eq!(impact.slo_id, "api-worker-jobs-availability");
        assert_eq!(impact.probes, ["jobs"]);
        assert!(impact.bad_events >= 1, "{sampling:?}: {impact:?}");
        assert!(impact.valid_events > impact.bad_events, "{impact:?}");
        assert!(
            impact.budget_burned.is_some_and(|burned| burned > 0.0),
            "{impact:?}"
        );
    }
}
