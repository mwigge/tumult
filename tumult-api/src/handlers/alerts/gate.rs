//! How much the receiver of alerts takes at once, and whether the last
//! message could be kept.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::{Semaphore, SemaphorePermit};

/// The messages that may wait for the store at once.
const MESSAGES_AT_ONCE: usize = 8;

/// The most alerts taken in a minute.
const ALERTS_PER_MINUTE: usize = 10_000;

const MINUTE: Duration = Duration::from_secs(60);

/// The minute that is counted, and the alerts it took.
struct Window {
    since: Instant,
    alerts: usize,
}

/// The gate of the receiver. In memory only: a restart forgets it.
pub(crate) struct Gate {
    messages: Semaphore,
    window: Mutex<Option<Window>>,
    failing: AtomicBool,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            messages: Semaphore::new(MESSAGES_AT_ONCE),
            window: Mutex::new(None),
            failing: AtomicBool::new(false),
        }
    }
}

impl Gate {
    /// Take a message of `alerts` alerts at `now`. `None` when too many are
    /// under way, or too many alerts came in the last minute.
    pub(super) fn enter(&self, alerts: usize, now: Instant) -> Option<SemaphorePermit<'_>> {
        let permit = self.messages.try_acquire().ok()?;
        self.count(alerts, now).then_some(permit)
    }

    /// Count `alerts` in the minute of `now`, when there is room for them.
    fn count(&self, alerts: usize, now: Instant) -> bool {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = window
            .as_ref()
            .filter(|w| now.saturating_duration_since(w.since) < MINUTE);
        let (since, before) = taken.map_or((now, 0), |w| (w.since, w.alerts));
        if before + alerts > ALERTS_PER_MINUTE {
            return false;
        }
        *window = Some(Window {
            since,
            alerts: before + alerts,
        });
        true
    }

    /// Note whether the last message could be kept.
    pub(super) fn note(&self, kept: bool) {
        self.failing.store(!kept, Ordering::Relaxed);
    }

    /// Whether the last message could not be kept.
    pub(super) fn is_failing(&self) -> bool {
        self.failing.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_takes_so_many_alerts_and_the_next_one_as_many_again() {
        let gate = Gate::default();
        let start = Instant::now();
        assert!(gate.enter(ALERTS_PER_MINUTE - 1, start).is_some());
        let late = start + MINUTE - Duration::from_millis(1);
        assert!(gate.enter(2, late).is_none());
        assert!(
            gate.enter(1, late).is_some(),
            "a refused message is not counted"
        );
        assert!(gate.enter(1, late).is_none());
        assert!(gate.enter(ALERTS_PER_MINUTE, start + MINUTE).is_some());
        assert!(gate.enter(1, start + MINUTE).is_none());
    }

    #[test]
    fn only_so_many_messages_wait_at_once() {
        let gate = Gate::default();
        let now = Instant::now();
        let mut held: Vec<_> = (0..MESSAGES_AT_ONCE)
            .map(|_| gate.enter(1, now).expect("room"))
            .collect();
        assert!(gate.enter(1, now).is_none());
        held.pop();
        assert!(gate.enter(1, now).is_some());
    }
}
