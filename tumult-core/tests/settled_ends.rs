//! Every way a run ends asks what the run left. The journal says it beside
//! the verdict, and the verdict stays.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use tumult_core::controls::{ControlHandler, ControlRegistry, LifecycleEvent};
use tumult_core::runner::{
    left_of, roll_back_and_settle, rolled_back, run_experiment, ActivityExecutor, ActivityOutcome,
    LoadExecutor, LoadHandle, NotEnded, RunConfig,
};
use tumult_core::types::{
    Activity, ActivityType, Control, Experiment, ExperimentStatus, Guard, Hypothesis, LoadConfig,
    LoadResult, LoadTool, Tolerance,
};

/// How a run comes to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// Its steady state does not hold.
    Abort,
    /// A stop comes while its steady state is read, before its method.
    StopFirst,
    /// A stop comes while its method runs.
    Stop,
    Halt,
    /// Its step fails.
    Fail,
    Normal,
}

/// An executor whose run always left something, from look number `from` on.
struct Leaves {
    end: End,
    from: usize,
    /// A stop comes in this look, and nothing is ever left.
    stop_in_look: Option<usize>,
    stop: CancellationToken,
    looks: AtomicUsize,
    /// The step of the method runs.
    under_way: AtomicBool,
    seen: Mutex<Vec<String>>,
}

impl Leaves {
    fn new(end: End, from: usize) -> Arc<Self> {
        Self::with(end, from, None)
    }

    fn stopped_in_look(end: End, look: usize) -> Arc<Self> {
        Self::with(end, 0, Some(look))
    }

    fn with(end: End, from: usize, stop_in_look: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            end,
            from,
            stop_in_look,
            stop: CancellationToken::new(),
            looks: AtomicUsize::new(0),
            under_way: AtomicBool::new(false),
            seen: Mutex::new(Vec::new()),
        })
    }

    fn config(&self) -> RunConfig {
        RunConfig {
            cancellation_token: Some(self.stop.clone()),
            ..RunConfig::without_policy_file()
        }
    }
}

impl ActivityExecutor for Leaves {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.seen.lock().unwrap().push(activity.name.clone());
        let mut output = "ok";
        let mut success = true;
        match activity.name.as_str() {
            "steady" if self.end == End::Abort => output = "down",
            "steady" if self.end == End::StopFirst => self.stop.cancel(),
            "guard-probe" if self.end == End::Halt && self.under_way.load(Ordering::SeqCst) => {
                output = "UNSAFE";
            }
            "fault" => {
                self.under_way.store(true, Ordering::SeqCst);
                success = self.end != End::Fail;
                if self.end == End::Stop {
                    self.stop.cancel();
                }
            }
            _ => {}
        }
        ActivityOutcome {
            success,
            output: Some(output.into()),
            error: None,
            duration_ms: 1,
        }
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        let outcome = self.execute(activity);
        let begun = Instant::now();
        while self.end == End::Halt
            && activity.name == "fault"
            && !stop.is_cancelled()
            && begun.elapsed() < Duration::from_secs(20)
        {
            // sleep: the step waits for the halt of its guard.
            std::thread::sleep(Duration::from_millis(10));
        }
        outcome
    }

    fn end_own(&self) -> Result<(), NotEnded> {
        if let Some(look) = self.stop_in_look {
            if self.looks.fetch_add(1, Ordering::SeqCst) == look {
                self.stop.cancel();
            }
            return Ok(());
        }
        if self.looks.fetch_add(1, Ordering::SeqCst) < self.from {
            return Ok(());
        }
        Err(NotEnded::StillRuns("it still runs".into()))
    }
}

fn step(name: &str, activity_type: ActivityType) -> Activity {
    Activity {
        name: name.into(),
        activity_type,
        ..Activity::default()
    }
}

fn probe(name: &str) -> Activity {
    Activity {
        tolerance: Some(Tolerance::Regex {
            pattern: "^ok$".into(),
        }),
        ..step(name, ActivityType::Probe)
    }
}

fn experiment() -> Experiment {
    Experiment {
        title: "leaves a process".into(),
        steady_state_hypothesis: Some(Hypothesis {
            title: "it is up".into(),
            probes: vec![probe("steady")],
        }),
        method: vec![step("fault", ActivityType::Action)],
        rollbacks: vec![step("undo", ActivityType::Action)],
        guards: vec![Guard {
            name: "safety".into(),
            probe: probe("guard-probe"),
            min_breaches: 1,
            back_within_s: None,
        }],
        ..Experiment::default()
    }
}

#[test]
fn a_run_that_left_something_says_so_however_it_ends_and_keeps_its_verdict() {
    for (end, status, undone) in [
        (End::Abort, ExperimentStatus::Aborted, true),
        (End::StopFirst, ExperimentStatus::Interrupted, false),
        (End::Stop, ExperimentStatus::Interrupted, true),
        (End::Halt, ExperimentStatus::Halted, true),
        (End::Fail, ExperimentStatus::Failed, true),
        (End::Normal, ExperimentStatus::Completed, false),
    ] {
        let leaves = Leaves::new(end, 0);
        let executor: Arc<dyn ActivityExecutor> = leaves.clone();

        let journal = run_experiment(
            &experiment(),
            &executor,
            &Arc::new(ControlRegistry::new()),
            &leaves.config(),
        )
        .unwrap_or_else(|error| panic!("{end:?}: {error}"));

        let results = &journal.rollback_results;
        assert_eq!(journal.status, status, "{end:?}");
        assert_eq!(left_of(results), Some("it still runs"), "{end:?}");
        assert_eq!(journal.rollback_failures, 1, "{end:?}");
        assert_eq!(rolled_back(results), undone, "{end:?}");
        let seen = leaves.seen.lock().unwrap();
        assert_eq!(seen.contains(&"undo".to_string()), undone, "{end:?}");
    }
}

/// A load that never starts.
struct NoLoad;

impl LoadExecutor for NoLoad {
    fn start(&self, _config: &LoadConfig) -> Result<LoadHandle, String> {
        Err("no load".into())
    }

    fn stop(&self, _handle: LoadHandle) -> Result<LoadResult, String> {
        unreachable!("it never started")
    }
}

/// The experiment with a load that [`NoLoad`] does not start.
fn with_a_load() -> Experiment {
    Experiment {
        load: Some(LoadConfig {
            tool: LoadTool::Oha,
            script: "http://127.0.0.1:9/".into(),
            vus: Some(1),
            duration_s: Some(1.0),
            thresholds: std::collections::HashMap::new(),
            profile: None,
            max_rps: None,
        }),
        ..experiment()
    }
}

/// A run whose load does not start has no journal. What its probes left is
/// ended all the same.
#[test]
fn a_run_whose_load_does_not_start_is_settled_too() {
    let leaves = Leaves::new(End::Normal, 0);
    let executor: Arc<dyn ActivityExecutor> = leaves.clone();
    let experiment = with_a_load();

    let ended = run_experiment(
        &experiment,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig {
            load_executor: Some(Arc::new(NoLoad)),
            ..leaves.config()
        },
    );

    let error = ended.expect_err("the load does not start");
    let full = error.to_string();
    assert!(
        full.contains("no load") && full.contains("it still runs"),
        "{full}"
    );
    let caller = error.for_caller(None);
    assert!(caller.contains("it still runs"), "{caller}");
    assert!(!caller.contains("no load"), "{caller}");
    assert_eq!(error.with_values(&experiment), full);
    assert!(leaves.seen.lock().unwrap().contains(&"steady".to_string()));
    assert_eq!(leaves.looks.load(Ordering::SeqCst), 1);
}

/// The controls of a run hear its end after its rollbacks, and may run a
/// step then. What that step left counts, once.
#[test]
fn what_a_control_left_at_the_end_of_the_run_counts() {
    for (controls, left) in [
        (Vec::new(), None),
        (
            vec![Control {
                name: "tell".into(),
                provider: step("tell", ActivityType::Action).provider,
            }],
            Some("it still runs"),
        ),
    ] {
        let leaves = Leaves::new(End::Normal, 1);
        let executor: Arc<dyn ActivityExecutor> = leaves.clone();
        let experiment = Experiment {
            controls,
            ..experiment()
        };

        let journal = run_experiment(
            &experiment,
            &executor,
            &Arc::new(ControlRegistry::new()),
            &leaves.config(),
        )
        .expect("a journal");

        assert_eq!(left_of(&journal.rollback_results), left);
        assert_eq!(journal.rollback_failures, u32::from(left.is_some()));
    }
}

/// A stop after the run returned rolls it back, and then looks again.
#[test]
fn a_late_stop_undoes_the_fault_and_says_what_is_left() {
    let leaves = Leaves::new(End::Normal, 1);
    let executor: Arc<dyn ActivityExecutor> = leaves.clone();

    let results = roll_back_and_settle(&experiment(), &executor, &Arc::new(ControlRegistry::new()));

    assert_eq!(*leaves.seen.lock().unwrap(), ["undo"]);
    assert!(rolled_back(&results));
    assert_eq!(left_of(&results), Some("it still runs"));
}

/// A control that runs a step at the end of the run: the run then looks once
/// more, after the control heard its end.
fn a_control() -> Control {
    Control {
        name: "tell".into(),
        provider: step("tell", ActivityType::Action).provider,
    }
}

/// A stop that is accepted while the run still looks at what it left gets the
/// rollback it asks for, once, and none that already ran runs again.
#[test]
fn a_stop_in_a_look_undoes_the_fault_once() {
    let none = || Vec::new();
    let told = || vec![a_control()];
    for (end, controls, look, after_the_method_only, status) in [
        (End::Normal, none(), 0, false, ExperimentStatus::Interrupted),
        (End::Normal, none(), 0, true, ExperimentStatus::Interrupted),
        (End::Normal, told(), 1, false, ExperimentStatus::Interrupted),
        // These rolled back already.
        (End::Fail, none(), 0, false, ExperimentStatus::Interrupted),
        (End::Fail, told(), 2, false, ExperimentStatus::Interrupted),
        (End::Halt, told(), 2, false, ExperimentStatus::Halted),
    ] {
        let what = format!("{end:?} {look} {after_the_method_only}");
        let leaves = Leaves::stopped_in_look(end, look);
        let executor: Arc<dyn ActivityExecutor> = leaves.clone();
        let experiment = Experiment {
            rollbacks_only_after_method: after_the_method_only,
            controls,
            ..experiment()
        };

        let journal = run_experiment(
            &experiment,
            &executor,
            &Arc::new(ControlRegistry::new()),
            &leaves.config(),
        )
        .expect("a journal");

        assert_eq!(journal.status, status, "{what}");
        assert!(rolled_back(&journal.rollback_results), "{what}");
        let seen = leaves.seen.lock().unwrap();
        let undone = seen.iter().filter(|step| *step == "undo").count();
        assert_eq!(undone, 1, "{what}");
    }
}

/// Without a rollback, or before its method, a run has nothing to undo.
#[test]
fn a_stop_in_a_look_with_nothing_to_undo_changes_nothing_more() {
    let leaves = Leaves::stopped_in_look(End::Normal, 0);
    let executor: Arc<dyn ActivityExecutor> = leaves.clone();
    let without_a_rollback = Experiment {
        rollbacks: Vec::new(),
        ..experiment()
    };
    let controls = Arc::new(ControlRegistry::new());

    let journal = run_experiment(&without_a_rollback, &executor, &controls, &leaves.config())
        .expect("a journal");

    assert_eq!(journal.status, ExperimentStatus::Interrupted);
    assert_eq!(leaves.looks.load(Ordering::SeqCst), 1);

    let leaves = Leaves::stopped_in_look(End::Normal, 1);
    let executor: Arc<dyn ActivityExecutor> = leaves.clone();
    let told = Experiment {
        controls: vec![a_control()],
        ..with_a_load()
    };
    let config = RunConfig {
        load_executor: Some(Arc::new(NoLoad)),
        ..leaves.config()
    };

    let ended = run_experiment(&told, &executor, &controls, &config);

    assert!(ended.is_err(), "the load does not start");
    assert_eq!(leaves.looks.load(Ordering::SeqCst), 2);
    assert!(!leaves.seen.lock().unwrap().contains(&"undo".to_string()));
}

/// An executor that starts no program holds no claim.
#[test]
fn an_executor_without_programs_holds_no_claim() {
    struct Plain;
    impl ActivityExecutor for Plain {
        fn execute(&self, activity: &Activity) -> ActivityOutcome {
            unreachable!("no step runs: {}", activity.name)
        }
    }
    let traces = tumult_core::runner::RunTraces {
        folder: "/nowhere".into(),
        home: None,
        since: None,
        open_claims: None,
        pids: None,
    };
    assert_eq!(Plain.count_claims(&traces), 0);
}

/// Stops the run when its end is told.
struct StopsAtTheEnd(CancellationToken);

impl ControlHandler for StopsAtTheEnd {
    fn name(&self) -> &'static str {
        "stops-at-the-end"
    }

    fn on_event(&self, event: &LifecycleEvent) {
        if matches!(event, LifecycleEvent::AfterExperiment) {
            self.0.cancel();
        }
    }
}

/// The controls hear the end of the run, and a stop comes then. The runner
/// itself undoes the fault, also when its look found something before.
#[test]
fn a_stop_while_the_end_is_told_undoes_the_fault() {
    for (controls, left) in [
        (Vec::new(), false),
        (Vec::new(), true),
        (vec![a_control()], false),
        (vec![a_control()], true),
    ] {
        let what = format!("{} controls, left: {left}", controls.len());
        let leaves = Leaves::new(End::Normal, if left { 0 } else { 99 });
        let executor: Arc<dyn ActivityExecutor> = leaves.clone();
        let mut registry = ControlRegistry::new();
        registry.register(Box::new(StopsAtTheEnd(leaves.stop.clone())));
        let experiment = Experiment {
            controls,
            ..experiment()
        };

        let journal = run_experiment(
            &experiment,
            &executor,
            &Arc::new(registry),
            &leaves.config(),
        )
        .expect("a journal");

        assert_eq!(journal.status, ExperimentStatus::Interrupted, "{what}");
        assert!(rolled_back(&journal.rollback_results), "{what}");
        assert_eq!(left_of(&journal.rollback_results).is_some(), left, "{what}");
        let seen = leaves.seen.lock().unwrap();
        assert_eq!(seen.iter().filter(|step| *step == "undo").count(), 1);
    }
}
