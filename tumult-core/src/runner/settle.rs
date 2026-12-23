//! When a run may say that it is done.
//!
//! Every end of a run comes here: the normal end, a stop, a timeout, a halt
//! of a guard, the recovery of a service that crashed, and a retry that a
//! person asks for.
//!
//! 1. End what the run claimed, and look for what is left of it.
//! 2. Run the rollback, when one is due.
//! 3. Look again. A process that was there before the rollback and is gone
//!    now may have made its fault after the rollback. So the rollback runs
//!    once more, and then comes a last look.
//! 4. The run is done only when the last look found nothing, and nothing was
//!    left before the last rollback either.

use std::sync::Arc;

use super::activity::run_rollbacks;
use super::telemetry::epoch_nanos_now;
use super::{ActivityExecutor, NotEnded};
use crate::controls::ControlRegistry;
use crate::execution::{should_rollback, RollbackStrategy};
use crate::types::{ActivityResult, ActivityStatus, ActivityType, Experiment, SpanId, TraceId};

/// The name of the entry among the rollbacks of a journal that says that
/// something of the run may be left. Its error says what.
pub const LEFT_BEHIND: &str = "processes left behind";

/// What the end of a run came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    /// The results of the last rollback, empty when none was due.
    pub rollbacks: Vec<ActivityResult>,
    /// Why the run may not say that it is done.
    pub left: Option<NotEnded>,
}

/// Bring a run to its end. `look` ends what the run claimed and says what is
/// left, within a bounded time. `roll_back` undoes the fault, and may run
/// twice; `None` when no rollback is due.
pub fn settle(
    mut look: impl FnMut() -> Result<(), NotEnded>,
    roll_back: Option<impl FnMut() -> Vec<ActivityResult>>,
) -> Settled {
    let before = look();
    let Some(mut roll_back) = roll_back else {
        return Settled {
            rollbacks: Vec::new(),
            left: before.err(),
        };
    };
    let mut rollbacks = roll_back();
    let mut last = look();
    if before.is_err() && last.is_ok() {
        tracing::warn!(
            name: "run.rollback.again",
            "a process of the run ended after its rollback began; the rollback runs once more"
        );
        rollbacks = roll_back();
        last = look();
    }
    Settled {
        rollbacks,
        left: last.err(),
    }
}

/// [`settle`] for a run whose runner is still here: with the rollbacks of
/// `experiment` when they are `due` and `strategy` runs them. What is left
/// is an entry [`LEFT_BEHIND`] of the results, which failed.
pub(crate) fn settle_run(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<ControlRegistry>,
    strategy: &RollbackStrategy,
    due: Due,
) -> Vec<ActivityResult> {
    let runs = match due {
        Due::Never => false,
        Due::ByStrategy { needed } => should_rollback(strategy, needed),
    };
    let roll_back = (runs && !experiment.rollbacks.is_empty()).then_some(|| {
        run_rollbacks(
            experiment,
            executor,
            controls,
            &RollbackStrategy::Always,
            true,
        )
    });
    let settled = settle(|| executor.end_own(), roll_back);
    let mut results = settled.rollbacks;
    results.extend(settled.left.map(left_behind));
    results
}

/// Whether a run rolls back at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Due {
    /// It injected nothing, whatever its strategy says.
    Never,
    /// Its strategy says so. `needed` is whether its end calls for one.
    ByStrategy { needed: bool },
}

/// Undo the fault of `experiment` and settle its run, for a stop that came
/// after the runner returned.
pub fn roll_back_and_settle(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<ControlRegistry>,
) -> Vec<ActivityResult> {
    settle_run(
        experiment,
        executor,
        controls,
        &RollbackStrategy::Always,
        Due::ByStrategy { needed: true },
    )
}

/// Whether one of `results`, the rollbacks of a journal, is a step that ran.
#[must_use]
pub fn rolled_back(results: &[ActivityResult]) -> bool {
    results.iter().any(|result| result.name != LEFT_BEHIND)
}

/// What the rollbacks of a journal say is left of its run.
#[must_use]
pub fn left_of(results: &[ActivityResult]) -> Option<&str> {
    results
        .iter()
        .find(|result| result.name == LEFT_BEHIND)
        .map(|result| result.error.as_deref().unwrap_or(LEFT_BEHIND))
}

fn left_behind(left: NotEnded) -> ActivityResult {
    let (NotEnded::StillRuns(reason) | NotEnded::Unknown(reason)) = left;
    ActivityResult {
        name: LEFT_BEHIND.into(),
        activity_type: ActivityType::Action,
        status: ActivityStatus::Failed,
        started_at_ns: epoch_nanos_now(),
        duration_ms: 0,
        output: None,
        error: Some(reason),
        trace_id: TraceId::empty(),
        span_id: SpanId::empty(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn runs() -> Result<(), NotEnded> {
        Err(NotEnded::StillRuns("it runs".into()))
    }

    fn unknown() -> Result<(), NotEnded> {
        Err(NotEnded::Unknown("nobody knows".into()))
    }

    /// Settle a run whose looks answer `looks` in turn: what happened, in
    /// order, and what is left.
    fn settled(looks: &[Result<(), NotEnded>], due: bool) -> (String, Option<NotEnded>) {
        let happened = RefCell::new(String::new());
        let mut answers = looks.iter().cloned();
        let settled = settle(
            || {
                happened.borrow_mut().push('l');
                answers.next().expect("no more looks")
            },
            due.then_some(|| {
                happened.borrow_mut().push('r');
                Vec::new()
            }),
        );
        assert_eq!(answers.next(), None, "a look was not taken");
        (happened.into_inner(), settled.left)
    }

    #[test]
    fn a_run_is_done_only_when_the_last_look_and_the_one_before_its_rollback_are_clean() {
        let still = Some(NotEnded::StillRuns("it runs".into()));
        for (looks, due, happened, left) in [
            (vec![Ok(())], false, "l", None),
            (vec![runs()], false, "l", still.clone()),
            (vec![Ok(()), Ok(())], true, "lrl", None),
            // The fault came after the rollback: it is undone again.
            (vec![runs(), Ok(()), Ok(())], true, "lrlrl", None),
            (vec![unknown(), Ok(()), Ok(())], true, "lrlrl", None),
            (vec![runs(), runs()], true, "lrl", still.clone()),
            (
                vec![runs(), unknown()],
                true,
                "lrl",
                Some(NotEnded::Unknown("nobody knows".into())),
            ),
            // A step of a rollback left something itself.
            (vec![Ok(()), runs()], true, "lrl", still.clone()),
            (vec![runs(), Ok(()), runs()], true, "lrlrl", still),
        ] {
            assert_eq!(
                settled(&looks, due),
                (happened.to_string(), left),
                "{looks:?} {due}"
            );
        }
    }

    #[test]
    fn what_is_left_is_a_failed_entry_that_is_no_rollback_step() {
        let entry = left_behind(NotEnded::Unknown("nobody knows".into()));
        let step = ActivityResult {
            name: "undo".into(),
            ..entry.clone()
        };

        assert_eq!(entry.status, ActivityStatus::Failed);
        assert_eq!(
            left_of(&[step.clone(), entry.clone()]),
            Some("nobody knows")
        );
        assert_eq!(left_of(std::slice::from_ref(&step)), None);
        assert!(rolled_back(&[entry.clone(), step]));
        assert!(!rolled_back(&[entry]));
    }
}
