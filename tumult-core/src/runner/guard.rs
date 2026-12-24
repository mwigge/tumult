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
    pub(super) not_seen: Option<NotSeen>,
}

/// A guard that saw nothing of the outage it was told to expect.
#[derive(Debug)]
pub(super) struct NotSeen {
    pub(super) guard: String,
    /// When the outage had to be over, from the start of the method.
    pub(super) until: Duration,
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
    /// The failed looks in a row, those of the planned outage too until it is
    /// over.
    in_a_row: u32,
    /// What the last failed look read.
    read: Option<String>,
    /// Where the planned outage is. `None` for a guard that expects none.
    outage: Option<Outage>,
}

/// The planned outage of a guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outage {
    /// No look failed yet.
    Awaited,
    /// The target is down, and has to be back by the limit.
    Down,
    /// A look found it healthy again. From then on the guard is as any other.
    Over,
    /// The limit passed and no look had failed. The guard is as any other, and
    /// what fails later is not the planned outage.
    NotSeen,
}

impl Watch {
    fn new(guard: &Guard) -> Self {
        Self {
            guard: guard.clone(),
            in_a_row: 0,
            read: None,
            outage: guard.back_within_s.map(|_| Outage::Awaited),
        }
    }

    /// When the planned outage has to be over, from the start of the method.
    fn limit(&self) -> Option<Duration> {
        Duration::try_from_secs_f64(self.guard.back_within_s?).ok()
    }

    /// Whether the target is in its planned outage.
    fn is_down(&self) -> bool {
        self.outage == Some(Outage::Down)
    }

    /// Whether no look saw the planned outage.
    fn missed_it(&self) -> bool {
        matches!(self.outage, Some(Outage::Awaited | Outage::NotSeen))
    }

    /// Take in a look that lasted from `from` to `to` after the start of the
    /// method. Whether it halts the run.
    ///
    /// The last look at a target that is down starts at the limit, so a healthy
    /// one may end `slack` later. One that ends after that does not show that
    /// the target was back.
    fn look(
        &mut self,
        outcome: ActivityOutcome,
        (from, to): (Duration, Duration),
        slack: Duration,
    ) -> bool {
        let safe = probe_outcome_ok(
            &self.guard.probe,
            outcome.success,
            outcome.output.as_deref(),
        );
        let limit = self.limit().unwrap_or_default();
        if safe {
            let too_late = self.is_down() && to > limit + slack;
            if too_late {
                return true;
            }
            self.in_a_row = 0;
            match self.outage {
                Some(Outage::Down) => self.outage = Some(Outage::Over),
                Some(Outage::Awaited) if to >= limit => self.outage = Some(Outage::NotSeen),
                _ => {}
            }
            return false;
        }
        self.in_a_row += 1;
        self.read = outcome.output;
        match self.outage {
            Some(Outage::Awaited | Outage::Down) if from < limit => {
                self.outage = Some(Outage::Down);
                false
            }
            Some(Outage::Down) => true,
            Some(Outage::Awaited) => {
                self.outage = Some(Outage::NotSeen);
                self.in_a_row >= self.guard.min_breaches
            }
            _ => self.in_a_row >= self.guard.min_breaches,
        }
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
    let slack = interval + interval / 2;
    let mut method_runs = true;
    loop {
        for watch in &mut watches {
            if !method_runs && !watch.is_down() {
                continue;
            }
            let from = method_started.elapsed();
            let outcome = run_guard_probe(&watch.guard, executor);
            if watch.look(outcome, (from, method_started.elapsed()), slack) {
                return halted(watch, method_token, method_started);
            }
        }
        if !method_runs && !watches.iter().any(Watch::is_down) {
            return ended(&watches);
        }

        // A look comes each interval, and one more at the end of an outage.
        let elapsed = method_started.elapsed();
        let left = watches
            .iter()
            .filter(|watch| watch.is_down())
            .filter_map(|watch| Some(watch.limit()?.saturating_sub(elapsed)))
            .min();
        let wait = left.map_or(interval, |left| interval.min(left));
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
    }
}

/// Pull the plug: cancel the method so remaining activities are skipped.
fn halted(watch: &Watch, method_token: &CancellationToken, method_started: Instant) -> Watched {
    let halt = Some(watch.halt(method_started));
    method_token.cancel();
    Watched {
        halt,
        not_seen: None,
    }
}

/// The method ended and no guard halted it.
fn ended(watches: &[Watch]) -> Watched {
    let not_seen = |watch: &&Watch| watch.missed_it();
    let told = |watch: &Watch| NotSeen {
        guard: watch.guard.name.clone(),
        until: watch.limit().unwrap_or_default(),
    };
    Watched {
        halt: None,
        not_seen: watches.iter().find(not_seen).map(told),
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
    /// `looks`: each the tenths of a second it lasted from and to, and whether
    /// it was healthy. The first one that halts the run, and whether an outage was
    /// missed.
    fn judge(looks: &[(u64, u64, bool)]) -> (Option<u64>, bool) {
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
        let slack = Duration::from_millis(1_500);
        let halts = looks.iter().copied().find_map(|(from, to, healthy)| {
            let outcome = ActivityOutcome {
                success: true,
                output: Some(if healthy { "ok" } else { "down" }.into()),
                error: None,
                duration_ms: 1,
            };
            let at = |tenth: u64| Duration::from_millis(tenth * 100);
            watch.look(outcome, (at(from), at(to)), slack).then_some(to)
        });
        (halts, watch.missed_it())
    }

    #[test]
    fn a_guard_waits_for_a_planned_outage_until_its_time() {
        const UP: bool = true;
        const DOWN: bool = false;
        for (looks, halts) in [
            (&[(9, 10, DOWN), (99, 100, UP), (150, 151, UP)][..], None),
            // One that began before the limit is not the last one, and the look
            // at the limit takes its time, and not more.
            (&[(9, 10, DOWN), (99, 101, DOWN), (101, 115, UP)], None),
            (&[(9, 10, DOWN), (100, 115, UP)], None),
            (&[(9, 10, DOWN), (100, 116, UP)], Some(116)),
            (&[(9, 10, DOWN), (99, 119, DOWN), (119, 120, UP)], Some(120)),
            (&[(9, 10, DOWN), (100, 101, DOWN)], Some(101)),
            // Back once, and then as any other guard: two in a row halt.
            (
                &[(9, 10, DOWN), (30, 31, UP), (98, 99, DOWN), (109, 110, UP)],
                None,
            ),
            (
                &[
                    (9, 10, DOWN),
                    (30, 31, UP),
                    (110, 111, DOWN),
                    (121, 122, UP),
                ],
                None,
            ),
            (
                &[(9, 10, DOWN), (30, 31, UP), (41, 42, DOWN), (52, 53, DOWN)],
                Some(53),
            ),
            (
                &[
                    (9, 10, DOWN),
                    (30, 31, UP),
                    (120, 121, DOWN),
                    (131, 132, DOWN),
                ],
                Some(132),
            ),
        ] {
            assert_eq!(judge(looks), (halts, false), "{looks:?}");
        }
        // An outage after its time is not the planned one.
        for (looks, halts) in [
            (&[(9, 10, UP), (90, 91, UP)][..], None),
            (&[(90, 91, UP), (120, 121, DOWN), (131, 132, UP)], None),
            (&[(90, 91, UP), (110, 111, UP), (120, 121, DOWN)], None),
            (
                &[(90, 91, UP), (120, 121, DOWN), (131, 132, DOWN)],
                Some(132),
            ),
        ] {
            assert_eq!(judge(looks), (halts, true), "{looks:?}");
        }
    }
}
