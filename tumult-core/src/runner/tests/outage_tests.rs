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

/// How often a run is tried until it ends as it should. macOS lets a thread
/// sleep some hundred milliseconds longer than asked on a busy machine, and
/// the limits of these runs are shorter. A wrong rule fails each try.
const TRIES: usize = if cfg!(target_os = "macos") { 5 } else { 1 };

/// The journal of `run`, tried until it ends with `status`, [`TRIES`] times
/// at most.
fn ends_with(status: ExperimentStatus, run: impl Fn() -> Journal) -> Journal {
    let mut journal = run();
    let mut tries = 1;
    while journal.status != status && tries < TRIES {
        journal = run();
        tries += 1;
    }
    journal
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
        let journal = ends_with(ExperimentStatus::Completed, || {
            run(target(Some((0, 120)), look_ms), 450, 1)
        });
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
    let journal = ends_with(ExperimentStatus::Completed, || {
        run(target(Some((0, 150)), 1), 60, 1)
    });
    assert_eq!(journal.status, ExperimentStatus::Completed);
}

/// A target that is down in each of these spans of milliseconds after the
/// fault.
struct Spans {
    down: Vec<(u64, u64)>,
    hit: Mutex<Option<Instant>>,
}

impl ActivityExecutor for Spans {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let mut hit = self.hit.lock().unwrap();
        if activity.activity_type == ActivityType::Action {
            hit.get_or_insert_with(Instant::now);
        }
        let since = hit.map(|hit| hit.elapsed());
        let is_down = |(from, to): &(u64, u64)| {
            since.is_some_and(|since| (ms(*from)..ms(*to)).contains(&since))
        };
        let down = activity.name == "look" && self.down.iter().any(is_down);
        ActivityOutcome {
            success: true,
            output: Some(if down { "down" } else { "ok" }.into()),
            error: None,
            duration_ms: 1,
        }
    }
}

/// The loop, with a limit of 300 ms, a look each 50 ms and two breaches.
fn looked_at(down: &[(u64, u64)]) -> Journal {
    let executor: Arc<dyn ActivityExecutor> = Arc::new(Spans {
        down: down.to_vec(),
        hit: Mutex::new(None),
    });
    let sampling = SamplingConfig {
        interval: ms(50),
        ..fast_sampling()
    };
    let exp = guarded(600, 2);
    let controls = Arc::new(ControlRegistry::new());
    run_experiment_with_sampling(&exp, &executor, &controls, &default_config(), &sampling).unwrap()
}

#[test]
fn the_guard_looks_once_more_at_the_limit_and_then_counts_as_any_other() {
    use ExperimentStatus::{Completed, Failed, Halted};
    for (what, down, status) in [
        ("back early", &[(0, 120)][..], Completed),
        // The last look before the limit still failed, and the one at it not.
        ("back just in time", &[(0, 285)], Completed),
        ("back after the limit", &[(0, 360)], Halted),
        ("back long after", &[(0, 500)], Halted),
        ("never back", &[(0, 9_000)], Halted),
        // One look that missed is not two.
        (
            "one miss before the limit",
            &[(0, 100), (240, 285)],
            Completed,
        ),
        (
            "one miss after the limit",
            &[(0, 100), (330, 375)],
            Completed,
        ),
        (
            "down again after it was back",
            &[(0, 100), (330, 9_000)],
            Halted,
        ),
        (
            "down again before the limit",
            &[(0, 60), (130, 9_000)],
            Halted,
        ),
        // The planned outage never came, and a look that missed later is none.
        ("one miss long after", &[(420, 465)], Failed),
        ("down only after the limit", &[(400, 9_000)], Halted),
    ] {
        for _ in 0..3 {
            let journal = ends_with(status.clone(), || looked_at(down));
            assert_eq!(journal.status, status, "{what}: {:?}", journal.halt);
        }
    }
}

/// The look at the limit may take one and a half times the pause between two
/// looks. One that takes longer does not show that the target was back.
#[test]
fn the_look_at_the_limit_has_a_limit_of_its_own() {
    for (look_ms, status) in [
        (240, ExperimentStatus::Completed),
        (420, ExperimentStatus::Halted),
    ] {
        let mut exp = guarded(2_000, 1);
        exp.guards[0].back_within_s = Some(1.2);
        let sampling = SamplingConfig {
            interval: ms(200),
            ..fast_sampling()
        };
        let controls = Arc::new(ControlRegistry::new());
        let config = default_config();
        let journal = ends_with(status.clone(), || {
            let executor: Arc<dyn ActivityExecutor> = Arc::new(target(Some((0, 1_150)), look_ms));
            run_experiment_with_sampling(&exp, &executor, &controls, &config, &sampling).unwrap()
        });
        assert_eq!(journal.status, status, "{look_ms} ms: {:?}", journal.halt);
    }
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
    // One that failed late is no planned outage: a sample that failed late says
    // nothing of it.
    for (down, status) in [
        ((0, 100), ExperimentStatus::Completed),
        ((320, 50), ExperimentStatus::Failed),
    ] {
        let seen = MissedByTheGuard(target(Some(down), 1));
        let executor: Arc<dyn ActivityExecutor> = Arc::new(seen);
        let journal = run_on(&exp, &executor);
        assert_eq!(journal.status, status, "{down:?}");
    }
}
