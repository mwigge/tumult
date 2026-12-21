//! The bound of the questions to the daemon per source: the peer address
//! of the connection, never a header a caller sets. A source has at most
//! [`OPEN_AT_MOST`] questions open at once, and after
//! `TUMULT_MCP_BAD_TOKENS_PER_SOURCE` tokens that named no one in
//! [`FAILED_KEPT`] its next token gets 429 without a question. The
//! addresses stay in memory, at most [`SOURCES_AT_MOST`] of them.
//!
//! Behind a reverse proxy every caller has the address of the proxy, so
//! this bound then protects less: the proxy's own rate limit goes in front.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The setting that bounds the tokens that name no one per source.
const FAILED_PER_SOURCE_ENV: &str = "TUMULT_MCP_BAD_TOKENS_PER_SOURCE";

/// The tokens that name no one a source may send in [`FAILED_KEPT`], when
/// the setting is not given.
const FAILED_PER_SOURCE: usize = 20;

/// How long a token that named no one counts against its source.
pub(super) const FAILED_KEPT: Duration = Duration::from_secs(30);

/// The questions one source may have open at once.
pub(super) const OPEN_AT_MOST: usize = 2;

/// The sources kept at most; the one seen longest ago goes first.
const SOURCES_AT_MOST: usize = 4096;

#[derive(Default)]
struct Source {
    open: usize,
    failed: VecDeque<Instant>,
    seen: Option<Instant>,
}

/// The sources that ask, and what each has asked.
pub(super) struct Sources {
    map: Mutex<HashMap<IpAddr, Source>>,
    failed_at_most: usize,
    at_most: usize,
}

/// Why a source may not ask now: wait this many seconds.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Wait(pub(super) u64);

/// A question of a source that is open. The slot comes back when it
/// drops.
pub(super) struct Asking {
    sources: Arc<Sources>,
    source: IpAddr,
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut map = self
            .sources
            .map
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(source) = map.get_mut(&self.source) {
            source.open = source.open.saturating_sub(1);
        }
    }
}

impl Sources {
    /// The sources with the bound of the setting.
    pub(super) fn from_env() -> Self {
        let failed = std::env::var(FAILED_PER_SOURCE_ENV)
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .filter(|bound| *bound > 0)
            .unwrap_or(FAILED_PER_SOURCE);
        Self::new(failed, SOURCES_AT_MOST)
    }

    pub(super) fn new(failed_at_most: usize, at_most: usize) -> Self {
        Self {
            map: Mutex::default(),
            failed_at_most,
            at_most,
        }
    }

    /// Open a question of `source` at `now`, or say how long it waits.
    pub(super) fn ask_at(self: &Arc<Self>, source: IpAddr, now: Instant) -> Result<Asking, Wait> {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if !map.contains_key(&source) && map.len() >= self.at_most {
            let longest_ago = map
                .iter()
                .min_by_key(|(_, kept)| kept.seen)
                .map(|(address, _)| *address);
            if let Some(address) = longest_ago {
                map.remove(&address);
            }
        }
        let kept = map.entry(source).or_default();
        kept.seen = Some(now);
        while kept
            .failed
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= FAILED_KEPT)
        {
            kept.failed.pop_front();
        }
        if kept.failed.len() >= self.failed_at_most {
            let oldest = kept.failed.front().copied().unwrap_or(now);
            let left = FAILED_KEPT.saturating_sub(now.saturating_duration_since(oldest));
            return Err(Wait(left.as_secs().max(1)));
        }
        if kept.open >= OPEN_AT_MOST {
            return Err(Wait(1));
        }
        kept.open += 1;
        Ok(Asking {
            sources: Arc::clone(self),
            source,
        })
    }

    /// Count a token of `source` that named no one, at `now`.
    pub(super) fn failed_at(&self, source: IpAddr, now: Instant) {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = map.get_mut(&source) {
            kept.failed.push_back(now);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::{Sources, Wait, FAILED_KEPT};
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn at(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, n))
    }

    #[test]
    fn a_source_over_its_failed_tokens_waits_until_the_oldest_is_old_enough() {
        let sources = Arc::new(Sources::new(3, 16));
        let t = Instant::now();
        for s in 0..3 {
            let asking = sources.ask_at(at(1), t + Duration::from_secs(s)).unwrap();
            drop(asking);
            sources.failed_at(at(1), t + Duration::from_secs(s));
        }

        let held = sources.ask_at(at(1), t + Duration::from_secs(10)).err();
        let other = sources.ask_at(at(2), t + Duration::from_secs(10)).is_ok();
        let still = sources
            .ask_at(at(1), t + Duration::from_millis(29_999))
            .err();
        let again = sources.ask_at(at(1), t + FAILED_KEPT).is_ok();

        assert_eq!(held, Some(Wait(20)));
        assert!(other);
        assert_eq!(still, Some(Wait(1)));
        assert!(
            again,
            "the first failed token counts for 30 s and no longer"
        );
    }

    #[test]
    fn a_source_has_two_questions_open_at_most() {
        let sources = Arc::new(Sources::new(20, 16));
        let t = Instant::now();
        let first = sources.ask_at(at(1), t).unwrap();
        let _second = sources.ask_at(at(1), t).unwrap();

        assert_eq!(sources.ask_at(at(1), t).err(), Some(Wait(1)));
        drop(first);
        assert!(sources.ask_at(at(1), t).is_ok());
    }

    #[test]
    fn the_source_seen_longest_ago_goes_when_the_map_is_full() {
        let sources = Arc::new(Sources::new(1, 2));
        let t = Instant::now();
        drop(sources.ask_at(at(1), t));
        sources.failed_at(at(1), t);
        drop(sources.ask_at(at(2), t + Duration::from_secs(1)));
        drop(sources.ask_at(at(3), t + Duration::from_secs(2)));

        assert_eq!(sources.len(), 2);
        // at(1) went, with its failed token: it may ask again.
        assert!(sources.ask_at(at(1), t + Duration::from_secs(3)).is_ok());
        assert_eq!(sources.len(), 2);
    }

    #[test]
    fn the_bound_of_failed_tokens_is_the_setting_or_twenty() {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("TUMULT_MCP_BAD_TOKENS_PER_SOURCE", "5");
        assert_eq!(Sources::from_env().failed_at_most, 5);
        env.set("TUMULT_MCP_BAD_TOKENS_PER_SOURCE", "0");
        assert_eq!(Sources::from_env().failed_at_most, 20);
        env.remove("TUMULT_MCP_BAD_TOKENS_PER_SOURCE");
        assert_eq!(Sources::from_env().failed_at_most, 20);
    }
}
