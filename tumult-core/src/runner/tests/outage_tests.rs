//! A guard with `back_within_s`: the method takes the target down by design,
//! the time is the limit, and an outage that no look saw is no evidence.

use super::*;
use crate::controls::ControlRegistry;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A target that each action takes down for `down`, after `after`, and whose
/// look takes `look`.
struct Target {
    down: Option<(Duration, Duration)>,
    look: Duration,
    hit: Mutex<Option<Instant>>,
}

impl ActivityExecutor for Target {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let up = if activity.activity_type == ActivityType::Action {
            let mut hit = self.hit.lock().unwrap();
            hit.get_or_insert_with(Instant::now);
            true
        } else {
            let hit = *self.hit.lock().unwrap();
            let is_down = hit
                .zip(self.down)
                .is_some_and(|(at, (after, down))| (after..after + down).contains(&at.elapsed()));
            // sleep: the time that one look takes
            std::thread::sleep(self.look);
            !is_down
        };
        ActivityOutcome {
            success: true,
            output: Some(if up { "ok" } else { "down" }.into()),
            error: None,
            duration_ms: 1,
        }
    }
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn run(target: Target, method_ms: u32, min_breaches: u32) -> Journal {
    let executor: Arc<dyn ActivityExecutor> = Arc::new(target);
    run_on(&guarded(method_ms, min_breaches), &executor)
}

/// A method of `method_ms` whose guard gives the target 300 ms.
fn guarded(method_ms: u32, min_breaches: u32) -> Experiment {
    let mut probe = test_probe("look");
    probe.tolerance = Some(Tolerance::Regex {
        pattern: "ok".into(),
    });
    let mut fault = test_action("take-down");
    fault.pause_after_s = Some(f64::from(method_ms) / 1_000.0);
    let mut exp = minimal_experiment();
    exp.method = vec![fault];
    exp.rollbacks = vec![test_action("undo")];
    exp.guards = vec![Guard {
        name: "back".into(),
        probe,
        min_breaches,
        back_within_s: Some(0.3),
    }];
    exp
}

fn run_on(exp: &Experiment, executor: &Arc<dyn ActivityExecutor>) -> Journal {
    let sampling = SamplingConfig {
        interval: ms(20),
        ..fast_sampling()
    };
    let controls = Arc::new(ControlRegistry::new());
    run_experiment_with_sampling(exp, executor, &controls, &default_config(), &sampling).unwrap()
}

fn target(down: Option<(u64, u64)>, look_ms: u64) -> Target {
    Target {
        down: down.map(|(after, down)| (ms(after), ms(down))),
        look: ms(look_ms),
        hit: Mutex::new(None),
    }
}

#[test]
fn a_target_that_is_back_in_time_passes_however_many_looks_failed() {
    for look_ms in [1, 60] {
        let journal = run(target(Some((0, 120)), look_ms), 450, 1);
        assert_eq!(
            journal.status,
            ExperimentStatus::Completed,
            "{look_ms} ms: {:?}",
            journal.halt
        );
    }
}

#[test]
fn a_target_that_is_not_back_in_time_halts_the_run_at_the_limit() {
    for look_ms in [1, 60] {
        let journal = run(target(Some((0, 5_000)), look_ms), 2_000, 100);
        assert_eq!(journal.status, ExperimentStatus::Halted, "{look_ms} ms");
        let halt = journal.halt.unwrap();
        assert!((300..700).contains(&halt.time_to_halt_ms), "{halt:?}");
        assert_eq!(halt.safe_condition, "back within 0.3 s, with regex /ok/");
        assert_eq!(halt.observed.as_deref(), Some("down"));
        assert_eq!(journal.rollback_results.len(), 1);
    }
}

/// The method can end before the outage does: the limit still counts.
#[test]
fn a_short_method_does_not_hide_a_target_that_is_not_back() {
    let journal = run(target(Some((0, 5_000)), 1), 60, 1);
    assert_eq!(journal.status, ExperimentStatus::Halted);
    let journal = run(target(Some((0, 150)), 1), 60, 1);
    assert_eq!(journal.status, ExperimentStatus::Completed);
}

/// A healthy look that ends after the limit does not show that the target was
/// back in time.
#[test]
fn a_look_that_ends_too_late_is_no_proof() {
    let journal = run(target(Some((0, 100)), 200), 900, 1);
    assert_eq!(journal.status, ExperimentStatus::Halted, "{journal:?}");
}

/// After the outage the guard is one as any other, and an outage that only
/// starts after its time is longer than planned.
#[test]
fn a_target_that_goes_down_after_the_limit_halts_the_run() {
    let late = run(target(Some((400, 5_000)), 1), 1_500, 100);
    assert_eq!(late.status, ExperimentStatus::Halted);
    assert!(late.halt.unwrap().time_to_halt_ms >= 400);
}

#[test]
fn an_outage_that_no_look_saw_fails_the_run_and_its_first_step() {
    let journal = run(target(None, 1), 400, 1);
    assert_eq!(journal.status, ExperimentStatus::Failed);
    let fault = &journal.method_results[0];
    assert_eq!(fault.status, ActivityStatus::Failed);
    let said = fault.error.as_deref().unwrap();
    assert!(said.starts_with("the outage was not seen"), "{said}");
    assert!(said.contains("'back'"), "{said}");
    assert_eq!(journal.rollback_results.len(), 1, "it may have acted");
}

/// The samples of the steady state are looks too: the guard can miss an outage
/// that they see.
#[test]
fn an_outage_that_only_a_sample_saw_was_seen() {
    struct MissedByTheGuard(Target);
    impl ActivityExecutor for MissedByTheGuard {
        fn execute(&self, activity: &Activity) -> ActivityOutcome {
            let mut outcome = self.0.execute(activity);
            if activity.name == "look" {
                outcome.output = Some("ok".into());
            }
            outcome
        }
    }
    let mut exp = guarded(400, 1);
    let mut state = exp.guards[0].probe.clone();
    state.name = "state".into();
    exp.steady_state_hypothesis = Some(Hypothesis {
        title: "up".into(),
        probes: vec![state],
    });
    let seen = MissedByTheGuard(target(Some((0, 100)), 1));
    let executor: Arc<dyn ActivityExecutor> = Arc::new(seen);
    let journal = run_on(&exp, &executor);
    assert_eq!(journal.status, ExperimentStatus::Completed);
}
