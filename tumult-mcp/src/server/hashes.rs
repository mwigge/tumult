//! Two memories of token hashes, in memory only and never logged: the
//! tokens that named no one a short time ago, and the tokens the daemon
//! accepted. A hash, never a token: a memory holds nothing a caller could
//! use. Neither is a cache of the answer: a known token is still asked of
//! the daemon each time, so a revoke, an expiry or a lower role holds at
//! once. Being known only chooses the lane of the question.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long the hash of a token that names no one is kept.
pub(super) const NO_ONE_KEPT: Duration = Duration::from_secs(30);

/// How many hashes of tokens that name no one are kept at most.
const NO_ONE_AT_MOST: usize = 1024;

/// How long the hash of an accepted token is kept after its last
/// accepted use.
pub(super) const KNOWN_KEPT: Duration = Duration::from_secs(600);

/// How many hashes of accepted tokens are kept at most.
const KNOWN_AT_MOST: usize = 4096;

/// Hashes, each kept for a time after it was last kept.
pub(super) struct Hashes {
    seen: Mutex<HashMap<String, Instant>>,
    at_most: usize,
    kept: Duration,
}

impl Hashes {
    /// A memory of at most `at_most` hashes, each kept for `kept`.
    pub(super) fn new(at_most: usize, kept: Duration) -> Self {
        Self {
            seen: Mutex::default(),
            at_most,
            kept,
        }
    }

    /// The tokens that named no one in the last [`NO_ONE_KEPT`].
    pub(super) fn no_one() -> Self {
        Self::new(NO_ONE_AT_MOST, NO_ONE_KEPT)
    }

    /// The tokens the daemon accepted in the last [`KNOWN_KEPT`].
    pub(super) fn known() -> Self {
        Self::new(KNOWN_AT_MOST, KNOWN_KEPT)
    }

    /// Whether `hash` was kept within its time.
    pub(super) fn knows(&self, hash: &str) -> bool {
        self.knows_at(hash, Instant::now())
    }

    pub(super) fn knows_at(&self, hash: &str, now: Instant) -> bool {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(hash)
            .is_some_and(|at| now.saturating_duration_since(*at) < self.kept)
    }

    /// Keep `hash` from now. When the memory is full, the expired hashes go
    /// first, then the oldest.
    pub(super) fn keep(&self, hash: String) {
        self.keep_at(hash, Instant::now());
    }

    pub(super) fn keep_at(&self, hash: String, now: Instant) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if !seen.contains_key(&hash) && seen.len() >= self.at_most {
            seen.retain(|_, at| now.saturating_duration_since(*at) < self.kept);
        }
        if !seen.contains_key(&hash) && seen.len() >= self.at_most {
            let oldest = seen
                .iter()
                .min_by_key(|(_, at)| **at)
                .map(|(h, _)| h.clone());
            if let Some(oldest) = oldest {
                seen.remove(&oldest);
            }
        }
        seen.insert(hash, now);
    }

    /// Forget `hash`.
    pub(super) fn forget(&self, hash: &str) {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(hash);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::{Hashes, KNOWN_KEPT, NO_ONE_KEPT};
    use std::time::{Duration, Instant};

    fn no_one(at_most: usize) -> Hashes {
        Hashes::new(at_most, NO_ONE_KEPT)
    }

    #[test]
    fn a_hash_is_kept_for_its_time_and_no_longer() {
        let memory = no_one(4);
        let at = Instant::now();
        memory.keep_at("a".into(), at);

        assert!(memory.knows_at("a", at + Duration::from_millis(29_999)));
        assert!(!memory.knows_at("a", at + NO_ONE_KEPT));
        assert!(!memory.knows_at("b", at));
    }

    #[test]
    fn a_full_memory_lets_the_expired_hashes_go_and_then_the_oldest() {
        let memory = no_one(2);
        let at = Instant::now();
        memory.keep_at("old".into(), at);
        memory.keep_at("mid".into(), at + Duration::from_secs(10));
        // "old" has expired by now; it goes, and "mid" stays.
        let later = at + NO_ONE_KEPT + Duration::from_secs(1);
        memory.keep_at("new".into(), later);
        assert!(!memory.knows_at("old", later));
        assert!(memory.knows_at("mid", later));
        assert!(memory.knows_at("new", later));
        // Nothing has expired: the oldest goes.
        memory.keep_at("newest".into(), later + Duration::from_secs(1));
        let now = later + Duration::from_secs(1);
        assert!(!memory.knows_at("mid", now));
        assert!(memory.knows_at("new", now));
        assert!(memory.knows_at("newest", now));
        assert_eq!(memory.len(), 2);
    }

    #[test]
    fn a_full_memory_lets_every_hash_of_its_full_time_go() {
        let memory = no_one(2);
        let at = Instant::now();
        memory.keep_at("a".into(), at);
        memory.keep_at("b".into(), at);
        memory.keep_at("c".into(), at + NO_ONE_KEPT);
        assert_eq!(memory.len(), 1);
    }

    #[test]
    fn a_memory_under_its_bound_lets_no_hash_go() {
        let memory = no_one(3);
        let at = Instant::now();
        memory.keep_at("a".into(), at);
        memory.keep_at("b".into(), at + NO_ONE_KEPT + Duration::from_secs(1));
        assert_eq!(memory.len(), 2);
    }

    #[test]
    fn a_known_token_is_kept_ten_minutes_after_its_last_accepted_use() {
        let known = Hashes::known();
        let at = Instant::now();
        known.keep_at("a".into(), at);
        known.keep_at("a".into(), at + Duration::from_secs(300));

        assert!(known.knows_at("a", at + Duration::from_secs(899)));
        assert!(!known.knows_at("a", at + Duration::from_secs(300) + KNOWN_KEPT));
    }

    #[test]
    fn the_known_tokens_are_at_most_4096_and_the_oldest_goes_first() {
        let known = Hashes::known();
        let at = Instant::now();
        for n in 0..4096_u64 {
            known.keep_at(format!("h{n}"), at + Duration::from_millis(n));
        }
        // Keeping a hash that is in the memory pushes nothing out.
        known.keep_at("h4095".into(), at + Duration::from_secs(5));
        assert!(known.knows_at("h0", at + Duration::from_secs(5)));

        known.keep_at("h4096".into(), at + Duration::from_secs(5));

        assert_eq!(known.len(), 4096);
        assert!(!known.knows_at("h0", at + Duration::from_secs(5)));
        assert!(known.knows_at("h1", at + Duration::from_secs(5)));
        assert!(known.knows_at("h4096", at + Duration::from_secs(5)));
    }

    #[test]
    fn a_forgotten_hash_is_not_known() {
        let known = Hashes::known();
        known.keep("a".into());
        known.forget("a");
        assert!(!known.knows("a"));
        assert_eq!(known.len(), 0);
    }
}
