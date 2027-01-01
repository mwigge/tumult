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
use crate::types::{Guard, HaltRecord, Look, PlannedOutage, Tolerance};

use super::activity::probe_outcome_ok;
use super::looks::look_of;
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
    /// The planned outages that were seen, one for each guard that saw one.
    pub(super) outages: Vec<PlannedOutage>,
    /// Where each guard that took a look looked from.
    pub(super) looks: Vec<Look>,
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

    let mut watches: Vec<Watch> = experiment.guards.iter().map(Watch::new).collect();
    let executor = Arc::clone(executor);
    let interval = sampling.interval;
    let token = method_token.clone();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let handle = std::thread::spawn(move || {
        let seen = run_guard_monitor(
            &mut watches,
            executor.as_ref(),
            interval,
            &token,
            method_started,
            &stop_rx,
        );
        let looked = watches.iter().filter(|watch| watch.looked);
        Watched {
            looks: looked
                .map(|watch| look_of(&watch.guard.probe, executor.as_ref()))
                .collect(),
            ..seen
        }
    });

    Some(GuardMonitor { stop_tx, handle })
}

/// One guard and what its looks said so far.
struct Watch {
    guard: Guard,
    /// Whether its probe ran.
    looked: bool,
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
    /// No look failed in its time. Past the limit it did not come: the guard is
    /// then as any other, and what fails is not the planned outage.
    Awaited,
    /// The target is down since the look that began then, and has to be back by
    /// the limit.
    Down { since: Duration },
    /// A look found it healthy again. From then on the guard is as any other.
    Over { since: Duration, back: Duration },
}

impl Watch {
    fn new(guard: &Guard) -> Self {
        Self {
            guard: guard.clone(),
            looked: false,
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
        matches!(self.outage, Some(Outage::Down { .. }))
    }

    /// Whether no look saw the planned outage.
    fn missed_it(&self) -> bool {
        self.outage == Some(Outage::Awaited)
    }

    /// What the guard saw of the planned outage. `None` when it saw none.
    fn planned_outage(&self) -> Option<PlannedOutage> {
        let (since, back) = match self.outage? {
            Outage::Awaited => return None,
            Outage::Down { since } => (since, None),
            Outage::Over { since, back } => (since, Some(back)),
        };
        Some(PlannedOutage {
            guard: self.guard.name.clone(),
            allowed_s: self.guard.back_within_s?,
            down_after_s: since.as_secs_f64(),
            back_after_s: back.map(|back| back.as_secs_f64()),
        })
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
            if let Some(Outage::Down { since }) = self.outage {
                // A look at the limit that ends in its slack is in time.
                let back = to.min(from.max(limit));
                self.outage = Some(Outage::Over { since, back });
            }
            return false;
        }
        self.in_a_row += 1;
        self.read = outcome.output;
        match self.outage {
            Some(Outage::Awaited) if from < limit => {
                self.outage = Some(Outage::Down { since: from });
                false
            }
            Some(Outage::Down { .. }) => from >= limit,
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
    watches: &mut [Watch],
    executor: &dyn ActivityExecutor,
    interval: Duration,
    method_token: &CancellationToken,
    method_started: Instant,
    stop_rx: &mpsc::Receiver<()>,
) -> Watched {
    let slack = interval + interval / 2;
    let mut method_runs = true;
    loop {
        for at in 0..watches.len() {
            let watch = &mut watches[at];
            if !method_runs && !watch.is_down() {
                continue;
            }
            watch.looked = true;
            let from = method_started.elapsed();
            let outcome = run_guard_probe(&watch.guard, executor);
            if watch.look(outcome, (from, method_started.elapsed()), slack) {
                let seen = outages(watches);
                return halted(&watches[at], seen, method_token, method_started);
            }
        }
        if !method_runs && !watches.iter().any(Watch::is_down) {
            return ended(watches);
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
            return ended(watches);
        }
    }
}

/// Pull the plug: cancel the method so remaining activities are skipped.
fn halted(
    watch: &Watch,
    outages: Vec<PlannedOutage>,
    method_token: &CancellationToken,
    method_started: Instant,
) -> Watched {
    let halt = Some(watch.halt(method_started));
    method_token.cancel();
    Watched {
        halt,
        not_seen: None,
        outages,
        looks: vec![],
    }
}

/// The planned outages that `watches` saw.
fn outages(watches: &[Watch]) -> Vec<PlannedOutage> {
    watches.iter().filter_map(Watch::planned_outage).collect()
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
        outages: outages(watches),
        looks: vec![],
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
        let (halts, watch) = watched(looks);
        (halts, watch.missed_it())
    }

    /// The first of `looks` that halts the run, and the guard after it.
    fn watched(looks: &[(u64, u64, bool)]) -> (Option<u64>, Watch) {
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
        (halts, watch)
    }

    /// The seconds in which the guard saw its target go down and come back.
    fn outage(looks: &[(u64, u64, bool)]) -> Option<(f64, Option<f64>)> {
        let seen = watched(looks).1.planned_outage()?;
        assert_eq!((seen.guard.as_str(), seen.allowed_s), ("back", 10.0));
        Some((seen.down_after_s, seen.back_after_s))
    }

    /// The numbers never say later than allowed of a target that the guard took
    /// as back in time.
    #[test]
    fn a_guard_tells_when_its_target_went_down_and_when_it_was_back() {
        const UP: bool = true;
        const DOWN: bool = false;
        for (looks, seen) in [
            (&[(9, 10, UP), (20, 21, UP)][..], None),
            (&[(9, 10, DOWN), (20, 21, DOWN)], Some((0.9, None))),
            (
                &[(9, 10, UP), (20, 31, DOWN), (41, 42, DOWN), (52, 54, UP)],
                Some((2.0, Some(5.4))),
            ),
            // The look at the limit takes its time.
            (&[(9, 10, DOWN), (100, 115, UP)], Some((0.9, Some(10.0)))),
            (&[(9, 10, DOWN), (100, 116, UP)], Some((0.9, None))),
            // What fails once it was back is not the planned outage.
            (
                &[(9, 10, DOWN), (30, 31, UP), (41, 42, DOWN), (52, 53, DOWN)],
                Some((0.9, Some(3.1))),
            ),
        ] {
            assert_eq!(outage(looks), seen, "{looks:?}");
        }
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
            // It comes after a healthy look, in its time.
            (
                &[(9, 10, UP), (30, 31, DOWN), (41, 42, DOWN), (60, 61, UP)],
                None,
            ),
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
            // One that began at the limit is after its time too.
            (&[(90, 91, UP), (100, 101, DOWN), (111, 112, UP)], None),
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
