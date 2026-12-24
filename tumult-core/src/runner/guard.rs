//! The auto-halt guard monitor: a background thread that evaluates every
//! guard while the method runs and cancels the method the moment a guard
//! breaches its safe condition `min_breaches` times in a row.
//!
//! A guard with `back_within_s` watches a method that takes its target down
//! by design. Until that time a failed look is the planned outage. A target
//! that is not back by then halts the run, however many looks that took.

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::controls::panic_message;
use crate::types::{Guard, HaltRecord, Tolerance};

use super::activity::probe_outcome_ok;
use super::telemetry::epoch_nanos_now;
use super::{ActivityExecutor, ActivityOutcome};

/// Handle to the background thread that evaluates the experiment's auto-halt
/// guards while the method runs.
pub(super) struct GuardMonitor {
    /// Dropped to signal that the method ended.
    stop_tx: mpsc::Sender<()>,
    handle: std::thread::JoinHandle<Watched>,
}

/// What the guards saw while the method ran.
#[derive(Debug, Default)]
pub(super) struct Watched {
    /// The breach that halted the run.
    pub(super) halt: Option<HaltRecord>,
    /// The first guard that expects an outage and saw none.
    pub(super) not_seen_by: Option<String>,
}

/// Spawn the auto-halt guard monitor thread, if the experiment declares any
/// guards. The monitor evaluates every guard on `sampling.interval`; the
/// moment a guard's safe-condition tolerance is breached `min_breaches` times
/// in a row it records the breach, cancels `method_token` (stopping the
/// method), and exits.
pub(super) fn spawn_guard_monitor(
    experiment: &crate::types::Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    sampling: &super::SamplingConfig,
    method_token: &CancellationToken,
    method_started: Instant,
) -> Option<GuardMonitor> {
    if experiment.guards.is_empty() {
        return None;
    }

    let watches: Vec<Watch> = experiment.guards.iter().map(Watch::new).collect();
    let executor = Arc::clone(executor);
    let interval = sampling.interval;
    let token = method_token.clone();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let handle = std::thread::spawn(move || {
        run_guard_monitor(
            watches,
            executor.as_ref(),
            interval,
            &token,
            method_started,
            &stop_rx,
        )
    });

    Some(GuardMonitor { stop_tx, handle })
}

/// One guard and what its looks said so far.
struct Watch {
    guard: Guard,
    /// The failed looks in a row, those of the planned outage left out once
    /// it is over.
    in_a_row: u32,
    /// What the last failed look read.
    read: Option<String>,
    /// Whether a look failed.
    seen: bool,
    /// Whether the time of the planned outage passed with the target healthy.
    settled: bool,
}

impl Watch {
    fn new(guard: &Guard) -> Self {
        Self {
            guard: guard.clone(),
            in_a_row: 0,
            read: None,
            seen: false,
            settled: false,
        }
    }

    /// When the planned outage has to be over, from the start of the method.
    fn limit(&self) -> Option<Duration> {
        let back_within_s = self.guard.back_within_s?;
        Duration::try_from_secs_f64(back_within_s).ok()
    }

    /// Whether the target is in its planned outage: down, and not yet too
    /// long.
    fn is_down(&self) -> bool {
        self.limit().is_some() && self.in_a_row > 0 && !self.settled
    }

    /// Whether the target was not seen healthy again in time, `elapsed` after
    /// the start of the method.
    fn is_late(&self, elapsed: Duration) -> bool {
        self.is_down() && self.limit().is_some_and(|limit| elapsed > limit)
    }

    /// Take in a look that ended `elapsed` after the start of the method.
    /// Whether it halts the run.
    ///
    /// A healthy look counts when it ends in time: one that ends later does
    /// not show that the target was back.
    fn look(&mut self, outcome: ActivityOutcome, elapsed: Duration) -> bool {
        let safe = probe_outcome_ok(
            &self.guard.probe,
            outcome.success,
            outcome.output.as_deref(),
        );
        let in_time = self.limit().is_some_and(|limit| elapsed <= limit);
        let is_late = self.is_late(elapsed);
        let first = !self.seen;
        if safe {
            self.settled |= !in_time && !is_late;
            if !is_late {
                self.in_a_row = 0;
            }
            return is_late;
        }
        self.seen = true;
        self.in_a_row += 1;
        self.read = outcome.output;
        if in_time {
            return false;
        }
        // An outage that starts after its time is a longer one than planned.
        let is_late = is_late || (first && self.limit().is_some());
        is_late || self.in_a_row >= self.guard.min_breaches
    }

    fn halt(&self, method_started: Instant) -> HaltRecord {
        // Method durations never exceed u64::MAX milliseconds.
        #[allow(clippy::cast_possible_truncation)]
        let time_to_halt_ms = method_started.elapsed().as_millis() as u64;
        let safe = describe_safe_condition(self.guard.probe.tolerance.as_ref());
        let safe_condition = match self.guard.back_within_s {
            Some(seconds) => format!("back within {seconds} s, with {safe}"),
            None => safe,
        };
        HaltRecord {
            guard_name: self.guard.name.clone(),
            observed: self.read.clone(),
            safe_condition,
            breach_count: self.in_a_row,
            breached_at_ns: epoch_nanos_now(),
            time_to_halt_ms,
            // Filled in by the runner after rollbacks complete.
            rollback_ms: 0,
        }
    }
}

/// Guard evaluation loop. It halts on the first guard that breaches its safe
/// condition, and ends with the method (the runner drops `stop_tx`). A target
/// that is still in its planned outage then is watched until that is over.
fn run_guard_monitor(
    mut watches: Vec<Watch>,
    executor: &dyn ActivityExecutor,
    interval: Duration,
    method_token: &CancellationToken,
    method_started: Instant,
    stop_rx: &mpsc::Receiver<()>,
) -> Watched {
    let mut method_runs = true;
    loop {
        for watch in &mut watches {
            if !method_runs && !watch.is_down() {
                continue;
            }
            let outcome = run_guard_probe(&watch.guard, executor);
            if watch.look(outcome, method_started.elapsed()) {
                return halted(watch, method_token, method_started);
            }
        }
        if !method_runs && !watches.iter().any(Watch::is_down) {
            return ended(&watches);
        }

        // A look comes each interval, and the end of an outage at its time.
        let elapsed = method_started.elapsed();
        let left = watches
            .iter()
            .filter(|watch| watch.is_down())
            .filter_map(|watch| watch.limit()?.checked_sub(elapsed))
            .min();
        let wait = left.map_or(interval, |left| interval.min(left + JUST_AFTER));
        if method_runs {
            // The receive timeout doubles as the inter-sample pause: it
            // returns early (`Disconnected`) the instant the runner drops the
            // stop sender when the method completes, so no guard latency is
            // added.
            method_runs = matches!(
                stop_rx.recv_timeout(wait),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
        } else {
            // sleep: the pause between two looks at a target that is down
            std::thread::sleep(wait);
        }
        // A run that was cancelled judges nothing.
        if method_token.is_cancelled() {
            return Watched::default();
        }
        if !method_runs && !watches.iter().any(Watch::is_down) {
            return ended(&watches);
        }
        let elapsed = method_started.elapsed();
        if let Some(watch) = watches.iter().find(|watch| watch.is_late(elapsed)) {
            return halted(watch, method_token, method_started);
        }
    }
}

/// Past the limit and no more: the limit itself is still in time.
const JUST_AFTER: Duration = Duration::from_millis(1);

/// Pull the plug: cancel the method so remaining activities are skipped.
fn halted(watch: &Watch, method_token: &CancellationToken, method_started: Instant) -> Watched {
    let halt = Some(watch.halt(method_started));
    method_token.cancel();
    Watched {
        halt,
        not_seen_by: None,
    }
}

/// The method ended and no guard halted it.
fn ended(watches: &[Watch]) -> Watched {
    let not_seen = |watch: &&Watch| watch.limit().is_some() && !watch.seen;
    Watched {
        halt: None,
        not_seen_by: watches.iter().find(not_seen).map(|w| w.guard.name.clone()),
    }
}

/// Run the probe of `guard`. A probe that panics did not run: it reads as a
/// failed probe, so the guard counts a breach instead of dying quietly and
/// leaving the method unguarded.
fn run_guard_probe(guard: &Guard, executor: &dyn ActivityExecutor) -> ActivityOutcome {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        executor.execute(&guard.probe)
    }));
    outcome.unwrap_or_else(|panic| {
        let message = panic_message(&*panic);
        tracing::error!(
            guard = %guard.name,
            panic = %message,
            "guard probe panicked"
        );
        ActivityOutcome {
            success: false,
            output: None,
            error: Some(format!("guard probe panicked: {message}")),
            duration_ms: 0,
        }
    })
}

/// Stop the guard monitor and return what it saw. A panicked monitor thread
/// is logged and treated as "no halt".
pub(super) fn finish_guard_monitor(monitor: GuardMonitor) -> Watched {
    let GuardMonitor { stop_tx, handle } = monitor;
    // Dropping the sender disconnects the monitor's receiver, waking it from
    // its inter-sample wait so it exits promptly when no guard breached.
    drop(stop_tx);
    match handle.join() {
        Ok(watched) => watched,
        Err(_panic) => {
            tracing::warn!("auto-halt guard monitor thread panicked; treating as no halt");
            Watched::default()
        }
    }
}

/// Human-readable description of a guard's *safe* condition, for the journal
/// and CLI output (e.g. `range [0, 0.05]`).
fn describe_safe_condition(tolerance: Option<&Tolerance>) -> String {
    match tolerance {
        Some(Tolerance::Range { from, to }) => format!("range [{from}, {to}]"),
        Some(Tolerance::Exact { value }) => format!("exact {value}"),
        Some(Tolerance::Regex { pattern }) => format!("regex /{pattern}/"),
        Some(Tolerance::Number) => "a number".to_string(),
        // Guards are validated to carry a tolerance; this is a defensive
        // fallback only.
        None => "probe success".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Activity;

    /// What a guard that gives its target 10 s and takes two breaches says of
    /// `looks`: each the second it ended at and whether it was healthy. The
    /// first one that halts the run.
    fn halts_at(looks: &[(u64, bool)]) -> Option<u64> {
        let probe = Activity {
            tolerance: Some(Tolerance::Regex {
                pattern: "ok".into(),
            }),
            ..Default::default()
        };
        let mut watch = Watch::new(&Guard {
            name: "back".into(),
            probe,
            min_breaches: 2,
            back_within_s: Some(10.0),
        });
        looks.iter().copied().find_map(|(second, healthy)| {
            let outcome = ActivityOutcome {
                success: true,
                output: Some(if healthy { "ok" } else { "down" }.into()),
                error: None,
                duration_ms: 1,
            };
            let halts = watch.look(outcome, Duration::from_secs(second));
            // A late target halts at its next look at the latest.
            assert!(!watch.is_late(Duration::from_secs(second)) || halts);
            halts.then_some(second)
        })
    }

    #[test]
    fn a_guard_waits_for_a_planned_outage_until_its_time() {
        const UP: bool = true;
        const DOWN: bool = false;
        for (looks, halts) in [
            // Back in time, also at the last moment.
            (&[(1, DOWN), (9, DOWN), (10, UP), (15, UP)][..], None),
            // A healthy look that ends later does not show that it was.
            (&[(1, DOWN), (11, UP)], Some(11)),
            (&[(1, DOWN), (11, DOWN)], Some(11)),
            // Down once more in that time: it has to be over too.
            (&[(1, DOWN), (3, UP), (9, DOWN), (11, UP)], Some(11)),
            // An outage that starts after its time.
            (&[(1, UP), (9, UP), (12, DOWN)], Some(12)),
            // After it, two failed looks in a row halt the run, not one.
            (&[(1, DOWN), (5, UP), (11, UP), (12, DOWN), (13, UP)], None),
            (
                &[(1, DOWN), (5, UP), (11, UP), (12, DOWN), (13, DOWN)],
                Some(13),
            ),
        ] {
            assert_eq!(halts_at(looks), halts, "{looks:?}");
        }
    }
}
