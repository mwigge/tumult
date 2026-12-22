//! The bound per source of the questions to the daemon about tokens the
//! server does not know yet. A source is the peer address of the
//! connection, never a header a caller sets: an IPv6 address counts by its
//! /64, and an IPv4 address mapped into IPv6 as the IPv4 address.
//!
//! A source has at most `TUMULT_MCP_LOOKUPS_PER_SOURCE` (default 2) such
//! questions open; one more waits. After `TUMULT_MCP_BAD_TOKENS_PER_SOURCE`
//! (default 20, `0` for no bound) tokens that named no one in
//! [`FAILED_KEPT`], its next new token gets 429 without a question.
//!
//! At most 4096 sources are kept, in memory only. A source with a question
//! open or waiting is never dropped. When room is needed, the sources with
//! none and no failed token in the window go first, then the idle one seen
//! longest ago.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::Semaphore;

/// The setting that bounds the tokens that name no one per source.
const FAILED_PER_SOURCE_ENV: &str = "TUMULT_MCP_BAD_TOKENS_PER_SOURCE";

/// The tokens that name no one a source may send in [`FAILED_KEPT`], when
/// the setting is not given.
const FAILED_PER_SOURCE: usize = 20;

/// How long a token that named no one counts against its source.
pub(super) const FAILED_KEPT: Duration = Duration::from_secs(30);

/// The setting that bounds the open questions of one source.
const OPEN_PER_SOURCE_ENV: &str = "TUMULT_MCP_LOOKUPS_PER_SOURCE";

/// The questions one source may have open at once, when the setting is not
/// given.
const OPEN_PER_SOURCE: usize = 2;

/// The sources kept at most.
const SOURCES_AT_MOST: usize = 4096;

struct Source {
    /// The places for open questions. A clone held elsewhere is a question
    /// open or waiting.
    open: Arc<Semaphore>,
    failed: VecDeque<Instant>,
    seen: Instant,
}

impl Source {
    /// Whether a question of this source is open or waiting.
    fn busy(&self) -> bool {
        Arc::strong_count(&self.open) > 1
    }

    /// Let the failed tokens older than [`FAILED_KEPT`] go.
    fn forget_old(&mut self, now: Instant) {
        while self
            .failed
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= FAILED_KEPT)
        {
            self.failed.pop_front();
        }
    }
}

/// The sources that ask, and what each has asked.
pub(super) struct Sources {
    map: Mutex<HashMap<IpAddr, Source>>,
    /// `0` for no bound.
    failed_at_most: usize,
    open_at_most: usize,
    at_most: usize,
}

/// Why a source may not ask now.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Held {
    /// Over its failed tokens: wait this many seconds.
    Wait(u64),
    /// Every kept source has a question open: no room for a new one.
    Full,
}

/// The source of the peer address `address`.
pub(super) fn source_of(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
        v4 @ IpAddr::V4(_) => v4,
    }
}

/// The bound of failed tokens for the setting `value`: a number, `0` for
/// no bound, or [`FAILED_PER_SOURCE`].
fn failed_from(value: Option<&str>) -> usize {
    value
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(FAILED_PER_SOURCE)
}

/// The bound of open questions for the setting `value`: a number over 0,
/// or [`OPEN_PER_SOURCE`].
fn open_from(value: Option<&str>) -> usize {
    value
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|bound| *bound > 0)
        .unwrap_or(OPEN_PER_SOURCE)
}

impl Sources {
    /// The sources with the bounds of the settings.
    pub(super) fn from_env() -> Self {
        let setting = |name| std::env::var(name).ok();
        Self::new(
            failed_from(setting(FAILED_PER_SOURCE_ENV).as_deref()),
            open_from(setting(OPEN_PER_SOURCE_ENV).as_deref()),
            SOURCES_AT_MOST,
        )
    }

    pub(super) fn new(failed_at_most: usize, open_at_most: usize, at_most: usize) -> Self {
        Self {
            map: Mutex::default(),
            failed_at_most,
            open_at_most,
            at_most,
        }
    }

    /// Whether the bound of failed tokens is off.
    pub(super) fn failed_bound_is_off(&self) -> bool {
        self.failed_at_most == 0
    }

    /// The places for the open questions of the source of `address` at
    /// `now`, or why it may not ask. A question takes one of the places,
    /// and waits for one.
    pub(super) fn ask_at(&self, address: IpAddr, now: Instant) -> Result<Arc<Semaphore>, Held> {
        let source = source_of(address);
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if !map.contains_key(&source) && map.len() >= self.at_most {
            make_room(&mut map, self.at_most, now);
            if map.len() >= self.at_most {
                return Err(Held::Full);
            }
        }
        let open_at_most = self.open_at_most;
        let kept = map.entry(source).or_insert_with(|| Source {
            open: Arc::new(Semaphore::new(open_at_most)),
            failed: VecDeque::new(),
            seen: now,
        });
        kept.seen = now;
        if let Some(secs) = self.wait_of(kept, now) {
            return Err(Held::Wait(secs));
        }
        Ok(Arc::clone(&kept.open))
    }

    /// The seconds the source of `address` waits at `now` for its failed
    /// tokens, or `None` when it may ask. A question that waited for its
    /// place asks this again: the failed tokens may have come meanwhile.
    pub(super) fn waits_at(&self, address: IpAddr, now: Instant) -> Option<u64> {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = map.get_mut(&source_of(address))?;
        self.wait_of(kept, now)
    }

    fn wait_of(&self, kept: &mut Source, now: Instant) -> Option<u64> {
        kept.forget_old(now);
        if self.failed_at_most == 0 || kept.failed.len() < self.failed_at_most {
            return None;
        }
        let oldest = kept.failed.front().copied().unwrap_or(now);
        let left = FAILED_KEPT.saturating_sub(now.saturating_duration_since(oldest));
        Some(left.as_secs().max(1))
    }

    /// Count a token of the source of `address` that named no one, at
    /// `now`.
    pub(super) fn failed_at(&self, address: IpAddr, now: Instant) {
        if self.failed_bound_is_off() {
            return;
        }
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = map.get_mut(&source_of(address)) {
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

/// Make room under `at_most`: the sources with no question open and no
/// failed token in the window go; if that is not enough, the idle source
/// seen longest ago goes.
fn make_room(map: &mut HashMap<IpAddr, Source>, at_most: usize, now: Instant) {
    map.retain(|_, source| {
        source.forget_old(now);
        source.busy() || !source.failed.is_empty()
    });
    if map.len() < at_most {
        return;
    }
    let longest_ago = map
        .iter()
        .filter(|(_, source)| !source.busy())
        .min_by_key(|(_, source)| source.seen)
        .map(|(address, _)| *address);
    if let Some(address) = longest_ago {
        map.remove(&address);
    }
}

#[cfg(test)]
mod tests {
    use super::{failed_from, open_from, source_of, Held, Sources, FAILED_KEPT};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::time::{Duration, Instant};

    fn at(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, n))
    }

    #[test]
    fn a_source_over_its_failed_tokens_waits_until_the_oldest_is_old_enough() {
        let sources = Sources::new(3, 2, 16);
        let t = Instant::now();
        for s in 0..3 {
            sources.ask_at(at(1), t + Duration::from_secs(s)).unwrap();
            sources.failed_at(at(1), t + Duration::from_secs(s));
        }

        let held = sources.ask_at(at(1), t + Duration::from_secs(10)).err();
        let other = sources.ask_at(at(2), t + Duration::from_secs(10)).is_ok();
        let still = sources
            .ask_at(at(1), t + Duration::from_millis(29_999))
            .err();
        let again = sources.ask_at(at(1), t + FAILED_KEPT).is_ok();

        assert_eq!(held, Some(Held::Wait(20)));
        assert!(other);
        assert_eq!(still, Some(Held::Wait(1)));
        assert!(
            again,
            "the first failed token counts for 30 s and no longer"
        );
    }

    #[test]
    fn a_question_that_waited_sees_the_failed_tokens_that_came_meanwhile() {
        let sources = Sources::new(2, 2, 16);
        let t = Instant::now();
        sources.ask_at(at(1), t).unwrap();
        assert_eq!(sources.waits_at(at(1), t), None);
        sources.failed_at(at(1), t);
        sources.failed_at(at(1), t);

        assert_eq!(
            sources.waits_at(at(1), t + Duration::from_secs(1)),
            Some(29)
        );
        assert_eq!(sources.waits_at(at(2), t), None, "a source not kept");
    }

    #[test]
    fn with_no_bound_of_failed_tokens_a_source_always_asks() {
        let sources = Sources::new(0, 2, 16);
        let t = Instant::now();
        for _ in 0..100 {
            sources.ask_at(at(1), t).unwrap();
            sources.failed_at(at(1), t);
        }
        assert!(sources.failed_bound_is_off());
        assert!(sources.ask_at(at(1), t).is_ok());
    }

    #[test]
    fn a_source_has_its_bound_of_questions_open_and_one_more_waits() {
        let sources = Sources::new(20, 2, 16);
        let places = sources.ask_at(at(1), Instant::now()).unwrap();
        let first = places.clone().try_acquire_owned().unwrap();
        let _second = places.clone().try_acquire_owned().unwrap();

        assert!(places.clone().try_acquire_owned().is_err());
        drop(first);
        assert!(places.try_acquire_owned().is_ok());
    }

    #[test]
    fn a_source_with_a_question_open_or_waiting_is_never_dropped() {
        let sources = Sources::new(20, 2, 2);
        let t = Instant::now();
        let open = sources
            .ask_at(at(1), t)
            .unwrap()
            .try_acquire_owned()
            .unwrap();
        let waiting = sources.ask_at(at(2), t).unwrap();

        let full = sources.ask_at(at(3), t + Duration::from_secs(1)).err();
        let kept = sources.ask_at(at(2), t + Duration::from_secs(1)).is_ok();
        drop(open);
        let room = sources.ask_at(at(3), t + Duration::from_secs(2)).is_ok();

        assert_eq!(full, Some(Held::Full));
        assert!(kept, "a kept source asks when the map is full");
        assert!(room, "the source with nothing open goes");
        assert_eq!(sources.len(), 2);
        drop(waiting);
    }

    #[test]
    fn an_idle_source_goes_before_one_with_failed_tokens() {
        let sources = Sources::new(1, 2, 2);
        let t = Instant::now();
        sources.ask_at(at(1), t).unwrap();
        sources.failed_at(at(1), t);
        sources.ask_at(at(2), t + Duration::from_secs(1)).unwrap();

        sources.ask_at(at(3), t + Duration::from_secs(2)).unwrap();

        assert_eq!(
            sources.ask_at(at(1), t + Duration::from_secs(3)).err(),
            Some(Held::Wait(27)),
            "the source with a failed token in the window is kept"
        );
    }

    #[test]
    fn the_idle_source_seen_longest_ago_goes_when_every_source_has_failed_tokens() {
        let sources = Sources::new(1, 2, 2);
        let t = Instant::now();
        for (n, s) in [(1, 0), (2, 1)] {
            sources.ask_at(at(n), t + Duration::from_secs(s)).unwrap();
            sources.failed_at(at(n), t + Duration::from_secs(s));
        }

        sources.ask_at(at(3), t + Duration::from_secs(2)).unwrap();

        assert_eq!(
            sources.ask_at(at(2), t + Duration::from_secs(3)).err(),
            Some(Held::Wait(28)),
            "the source seen last is kept"
        );
        assert!(
            sources.ask_at(at(1), t + Duration::from_secs(3)).is_ok(),
            "the source seen longest ago went, with its failed token"
        );
    }

    #[test]
    fn an_ipv6_address_counts_by_its_64_and_a_mapped_address_as_ipv4() {
        let one: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let same: IpAddr = "2001:db8:1:2:bbbb::9".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 0, 2, 7).to_ipv6_mapped());

        assert_eq!(source_of(one), source_of(same));
        assert_ne!(source_of(one), source_of(other));
        assert_eq!(
            source_of(one),
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0, 0, 0, 0))
        );
        assert_eq!(source_of(mapped), at(7));
        assert_eq!(source_of(at(7)), at(7));

        let sources = Sources::new(1, 2, 16);
        let t = Instant::now();
        sources.ask_at(one, t).unwrap();
        sources.failed_at(one, t);
        assert!(sources.ask_at(same, t).is_err(), "the same /64");
        assert!(sources.ask_at(other, t).is_ok(), "another /64");
        sources.ask_at(mapped, t).unwrap();
        sources.failed_at(mapped, t);
        assert!(sources.ask_at(at(7), t).is_err(), "the mapped address");
    }

    #[test]
    fn the_bounds_are_the_settings_or_their_defaults() {
        assert_eq!(failed_from(Some(" 5 ")), 5);
        assert_eq!(failed_from(Some("0")), 0);
        assert_eq!(failed_from(Some("many")), 20);
        assert_eq!(failed_from(None), 20);
        assert_eq!(open_from(Some("3")), 3);
        assert_eq!(open_from(Some("0")), 2);
        assert_eq!(open_from(None), 2);

        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("TUMULT_MCP_BAD_TOKENS_PER_SOURCE", "0");
        env.set("TUMULT_MCP_LOOKUPS_PER_SOURCE", "4");
        let sources = Sources::from_env();
        assert_eq!((sources.failed_at_most, sources.open_at_most), (0, 4));
        env.remove("TUMULT_MCP_BAD_TOKENS_PER_SOURCE");
        env.remove("TUMULT_MCP_LOOKUPS_PER_SOURCE");
        let sources = Sources::from_env();
        assert_eq!((sources.failed_at_most, sources.open_at_most), (20, 2));
    }
}
