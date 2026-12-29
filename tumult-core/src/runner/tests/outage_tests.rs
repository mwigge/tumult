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
    run_slower(1, target, method_ms, min_breaches)
}

/// [`run`], with every time of it `by` times as long.
fn run_slower(by: u32, target: Target, method_ms: u32, min_breaches: u32) -> Journal {
    let executor: Arc<dyn ActivityExecutor> = Arc::new(Target {
        down: target.down.map(|(after, down)| (after * by, down * by)),
        look: target.look * by,
        ..target
    });
    let exp = slower(by, guarded(method_ms, min_breaches));
    run_each(ms(20) * by, &exp, &executor)
}

/// `exp`, with the pause of its fault and the limit of its guard `by` times as
/// long.
fn slower(by: u32, mut exp: Experiment) -> Experiment {
    let by = f64::from(by);
    let pause = &mut exp.method[0].pause_after_s;
    *pause = pause.map(|pause| pause * by);
    let limit = &mut exp.guards[0].back_within_s;
    *limit = limit.map(|limit| limit * by);
    exp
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

/// Run `exp` with a look each `interval`.
fn run_each(interval: Duration, exp: &Experiment, executor: &Arc<dyn ActivityExecutor>) -> Journal {
    let sampling = SamplingConfig {
        interval,
        ..fast_sampling()
    };
    let controls = Arc::new(ControlRegistry::new());
    run_experiment_with_sampling(exp, executor, &controls, &default_config(), &sampling).unwrap()
}

/// How many times as long a run takes in each try, until it ends as it
/// should. A rule holds for a share of the limit, and so at every length: a
/// wrong one fails each try. How much later than asked a busy machine wakes a
/// thread does not grow with the run. macOS was some 0.3 s late: more than the
/// slack of the first try, and a small part of the longest one.
const TIMES_AS_LONG: [u32; 3] = [1, 4, 16];

/// The journal of `run`, tried at each length of [`TIMES_AS_LONG`] until it is
/// `wanted`, and the length of that try.
fn tried(wanted: impl Fn(u32, &Journal) -> bool, run: impl Fn(u32) -> Journal) -> (u32, Journal) {
    let [mut by, longer @ ..] = TIMES_AS_LONG;
    let mut journal = run(by);
    for next in longer {
        if wanted(by, &journal) {
            break;
        }
        (by, journal) = (next, run(next));
    }
    (by, journal)
}

/// The journal of `run`, [`tried`] until it ends with `status`.
fn ends_with(status: &ExperimentStatus, run: impl Fn(u32) -> Journal) -> Journal {
    tried(|_, journal| journal.status == *status, run).1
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
        let journal = ends_with(&ExperimentStatus::Completed, |by| {
            run_slower(by, target(Some((0, 120)), look_ms), 450, 1)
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
    let at_the_limit = |by, halt: &HaltRecord| {
        let by = u64::from(by);
        (300 * by..700 * by).contains(&halt.time_to_halt_ms)
    };
    for look_ms in [1, 60] {
        let halts = |by, journal: &Journal| {
            let halt = journal.halt.as_ref();
            halt.is_some_and(|halt| at_the_limit(by, halt))
        };
        let (by, journal) = tried(halts, |by| {
            run_slower(by, target(Some((0, 5_000)), look_ms), 2_000, 100)
        });
        assert_eq!(journal.status, ExperimentStatus::Halted, "{look_ms} ms");
        let halt = journal.halt.unwrap();
        assert!(at_the_limit(by, &halt), "{by} times as long: {halt:?}");
        let limit = 0.3 * f64::from(by);
        let safe = format!("back within {limit} s, with regex /ok/");
        assert_eq!(halt.safe_condition, safe);
        assert_eq!(halt.observed.as_deref(), Some("down"));
        assert_eq!(journal.rollback_results.len(), 1);
    }
}

/// The method can end before the outage does: the limit still counts.
#[test]
fn a_short_method_does_not_hide_a_target_that_is_not_back() {
    let journal = ends_with(&ExperimentStatus::Halted, |by| {
        run_slower(by, target(Some((0, 5_000)), 1), 60, 1)
    });
    assert_eq!(journal.status, ExperimentStatus::Halted);
    let journal = ends_with(&ExperimentStatus::Completed, |by| {
        run_slower(by, target(Some((0, 150)), 1), 60, 1)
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

/// The loop, with a limit of 300 ms, a look each 50 ms and two breaches, and
/// every time of it `by` times as long.
fn looked_at(by: u32, down: &[(u64, u64)]) -> Journal {
    let longer = |(from, to): &(u64, u64)| (from * u64::from(by), to * u64::from(by));
    let executor: Arc<dyn ActivityExecutor> = Arc::new(Spans {
        down: down.iter().map(longer).collect(),
        hit: Mutex::new(None),
    });
    run_each(ms(50) * by, &slower(by, guarded(600, 2)), &executor)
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
            let journal = ends_with(&status, |by| looked_at(by, down));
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
        let journal = ends_with(&status, |by| {
            let down = (0, 1_150 * u64::from(by));
            let look_ms = look_ms * u64::from(by);
            let executor: Arc<dyn ActivityExecutor> = Arc::new(target(Some(down), look_ms));
            run_each(ms(200) * by, &slower(by, exp.clone()), &executor)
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
        let journal = ends_with(&status, |by| {
            let down = (down.0 * u64::from(by), down.1 * u64::from(by));
            let seen = MissedByTheGuard(target(Some(down), 1));
            let executor: Arc<dyn ActivityExecutor> = Arc::new(seen);
            run_each(ms(20) * by, &slower(by, exp.clone()), &executor)
        });
        assert_eq!(journal.status, status, "{down:?}");
    }
}

/// The journal keeps what the guard measured: the page of the run says how long
/// the target took of the time it had. The times are those of the method.
#[test]
fn the_journal_keeps_when_the_target_was_back_and_how_long_it_had() {
    let measured = |by: u32, journal: &Journal| {
        let by = f64::from(by);
        journal.planned_outages.first().is_some_and(|seen| {
            seen.back_after_s
                .is_some_and(|back| (0.12 * by..=0.3 * by).contains(&back))
        })
    };
    let (by, journal) = tried(measured, |by| {
        run_slower(by, target(Some((0, 120)), 1), 450, 1)
    });
    assert!(measured(by, &journal), "{:?}", journal.planned_outages);
    let [seen] = &journal.planned_outages[..] else {
        panic!("one guard: {:?}", journal.planned_outages);
    };
    assert_eq!(seen.guard, "back");
    assert!((seen.allowed_s - 0.3 * f64::from(by)).abs() < 1e-9);
    assert!(Some(seen.down_after_s) < seen.back_after_s, "{seen:?}");
}

/// A target that was not back has no time it was back after, and a run without
/// a planned outage has nothing to tell.
#[test]
fn the_journal_of_a_target_that_was_not_back_says_so() {
    let journal = ends_with(&ExperimentStatus::Halted, |by| {
        run_slower(by, target(Some((0, 5_000)), 1), 2_000, 1)
    });
    let backs: Vec<_> = journal
        .planned_outages
        .iter()
        .map(|o| o.back_after_s)
        .collect();
    assert_eq!(backs, [None]);
    let mut exp = guarded(60, 1);
    exp.guards[0].back_within_s = None;
    let executor: Arc<dyn ActivityExecutor> = Arc::new(target(None, 1));
    let journal = run_each(ms(20), &exp, &executor);
    assert_eq!(journal.status, ExperimentStatus::Completed);
    assert_eq!(journal.planned_outages, vec![]);
}
