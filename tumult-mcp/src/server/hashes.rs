//! Two memories of token hashes, in memory only and never logged: the
//! tokens that named no one a short time ago, and the tokens the daemon
//! accepted, each with the user it named. A hash, never a token: a memory
//! holds nothing a caller could use. Neither is a cache of the answer: a
//! known token is still asked of the daemon each time, so a revoke, an
//! expiry or a lower role holds at once. Being known only chooses the lane
//! of the question and the limits it takes first.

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

/// How many hashes of accepted tokens of one user are kept at most.
pub(super) const KNOWN_PER_USER: usize = 20;

/// When a hash was last kept, and the user it named.
struct Seen {
    at: Instant,
    user: String,
}

/// Hashes, each kept for a time after it was last kept.
pub(super) struct Hashes {
    seen: Mutex<HashMap<String, Seen>>,
    at_most: usize,
    per_user: usize,
    kept: Duration,
}

impl Hashes {
    /// A memory of at most `at_most` hashes, `per_user` of one user, each
    /// kept for `kept`.
    pub(super) fn new(at_most: usize, per_user: usize, kept: Duration) -> Self {
        Self {
            seen: Mutex::default(),
            at_most,
            per_user,
            kept,
        }
    }

    /// The tokens that named no one in the last [`NO_ONE_KEPT`].
    pub(super) fn no_one() -> Self {
        Self::new(NO_ONE_AT_MOST, NO_ONE_AT_MOST, NO_ONE_KEPT)
    }

    /// The tokens the daemon accepted in the last [`KNOWN_KEPT`].
    pub(super) fn known() -> Self {
        Self::new(KNOWN_AT_MOST, KNOWN_PER_USER, KNOWN_KEPT)
    }

    /// Whether `hash` was kept within its time.
    pub(super) fn knows(&self, hash: &str) -> bool {
        self.user_of_at(hash, Instant::now()).is_some()
    }

    #[cfg(test)]
    pub(super) fn knows_at(&self, hash: &str, now: Instant) -> bool {
        self.user_of_at(hash, now).is_some()
    }

    /// The user `hash` named when it was last kept, if within its time.
    pub(super) fn user_of(&self, hash: &str) -> Option<String> {
        self.user_of_at(hash, Instant::now())
    }

    pub(super) fn user_of_at(&self, hash: &str, now: Instant) -> Option<String> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(hash)
            .filter(|seen| now.saturating_duration_since(seen.at) < self.kept)
            .map(|seen| seen.user.clone())
    }

    /// Keep `hash` of `user` from now. When the user has their bound of
    /// hashes, their oldest goes. When the memory is full, the expired
    /// hashes go first, then the oldest. One pass over the memory finds
    /// them all.
    pub(super) fn keep(&self, hash: String, user: &str) {
        self.keep_at(hash, user, Instant::now());
    }

    pub(super) fn keep_at(&self, hash: String, user: &str, now: Instant) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = seen.get_mut(&hash).filter(|entry| entry.user == user) {
            entry.at = now;
            return;
        }
        seen.remove(&hash);
        let full = seen.len() >= self.at_most;
        let mut of_user = 0;
        let mut users_oldest: Option<(Instant, String)> = None;
        let mut oldest: Option<(Instant, String)> = None;
        seen.retain(|kept, entry| {
            if full && now.saturating_duration_since(entry.at) >= self.kept {
                return false;
            }
            let older = |than: &Option<(Instant, String)>| {
                than.as_ref().is_none_or(|(at, _)| entry.at < *at)
            };
            if entry.user == user {
                of_user += 1;
                if older(&users_oldest) {
                    users_oldest = Some((entry.at, kept.clone()));
                }
            }
            if older(&oldest) {
                oldest = Some((entry.at, kept.clone()));
            }
            true
        });
        let goes = if of_user >= self.per_user {
            users_oldest
        } else if seen.len() >= self.at_most {
            oldest
        } else {
            None
        };
        if let Some((_, gone)) = goes {
            seen.remove(&gone);
        }
        seen.insert(
            hash,
            Seen {
                at: now,
                user: user.to_string(),
            },
        );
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
    use super::{Hashes, KNOWN_KEPT, KNOWN_PER_USER, NO_ONE_KEPT};
    use std::time::{Duration, Instant};

    fn no_one(at_most: usize) -> Hashes {
        Hashes::new(at_most, at_most, NO_ONE_KEPT)
    }

    #[test]
    fn a_hash_is_kept_for_its_time_and_no_longer() {
        let memory = no_one(4);
        let at = Instant::now();
        memory.keep_at("a".into(), "", at);

        assert!(memory.knows_at("a", at + Duration::from_millis(29_999)));
        assert!(!memory.knows_at("a", at + NO_ONE_KEPT));
        assert!(!memory.knows_at("b", at));
    }

    #[test]
    fn a_full_memory_lets_the_expired_hashes_go_and_then_the_oldest() {
        let memory = no_one(2);
        let at = Instant::now();
        memory.keep_at("old".into(), "", at);
        memory.keep_at("mid".into(), "", at + Duration::from_secs(10));
        // "old" has expired by now; it goes, and "mid" stays.
        let later = at + NO_ONE_KEPT + Duration::from_secs(1);
        memory.keep_at("new".into(), "", later);
        assert!(!memory.knows_at("old", later));
        assert!(memory.knows_at("mid", later));
        assert!(memory.knows_at("new", later));
        // Nothing has expired: the oldest goes.
        memory.keep_at("newest".into(), "", later + Duration::from_secs(1));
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
        memory.keep_at("a".into(), "", at);
        memory.keep_at("b".into(), "", at);
        memory.keep_at("c".into(), "", at + NO_ONE_KEPT);
        assert_eq!(memory.len(), 1);
    }

    #[test]
    fn a_memory_under_its_bound_lets_no_hash_go() {
        let memory = no_one(3);
        let at = Instant::now();
        memory.keep_at("a".into(), "", at);
        memory.keep_at("b".into(), "", at + NO_ONE_KEPT + Duration::from_secs(1));
        assert_eq!(memory.len(), 2);
    }

    #[test]
    fn a_known_token_is_kept_ten_minutes_after_its_last_accepted_use() {
        let known = Hashes::known();
        let at = Instant::now();
        known.keep_at("a".into(), "", at);
        known.keep_at("a".into(), "", at + Duration::from_secs(300));

        assert!(known.knows_at("a", at + Duration::from_secs(899)));
        assert!(!known.knows_at("a", at + Duration::from_secs(300) + KNOWN_KEPT));
    }

    #[test]
    fn the_known_tokens_are_at_most_4096_and_the_oldest_goes_first() {
        let known = Hashes::known();
        let at = Instant::now();
        for n in 0..4096_u64 {
            known.keep_at(
                format!("h{n}"),
                &format!("u{n}"),
                at + Duration::from_millis(n),
            );
        }
        // Keeping a hash that is in the memory pushes nothing out.
        known.keep_at("h4095".into(), "u4095", at + Duration::from_secs(5));
        assert!(known.knows_at("h0", at + Duration::from_secs(5)));

        known.keep_at("h4096".into(), "u4096", at + Duration::from_secs(5));

        assert_eq!(known.len(), 4096);
        assert!(!known.knows_at("h0", at + Duration::from_secs(5)));
        assert!(known.knows_at("h1", at + Duration::from_secs(5)));
        assert!(known.knows_at("h4096", at + Duration::from_secs(5)));
    }

    #[test]
    fn a_forgotten_hash_is_not_known() {
        let known = Hashes::known();
        known.keep("a".into(), "u-olga");
        known.forget("a");
        assert!(!known.knows("a"));
        assert_eq!(known.len(), 0);
    }

    #[test]
    fn a_user_has_at_most_twenty_known_tokens_and_their_oldest_goes_first() {
        let known = Hashes::known();
        let at = Instant::now();
        known.keep_at("honest".into(), "u-vera", at);
        for n in 0..4200_u64 {
            known.keep_at(format!("r{n}"), "u-olga", at + Duration::from_millis(n + 1));
        }
        let now = at + Duration::from_secs(5);

        assert_eq!(known.len(), KNOWN_PER_USER + 1);
        assert_eq!(known.user_of_at("honest", now).as_deref(), Some("u-vera"));
        assert!(!known.knows_at("r4179", now));
        assert!(known.knows_at("r4180", now));
        assert!(known.knows_at("r4199", now));
    }

    #[test]
    fn a_hash_that_names_another_user_now_counts_for_that_user() {
        let known = Hashes::new(8, 2, KNOWN_KEPT);
        let at = Instant::now();
        known.keep_at("a".into(), "u-olga", at);
        known.keep_at("b".into(), "u-olga", at);
        known.keep_at("a".into(), "u-vera", at);
        known.keep_at("c".into(), "u-olga", at);

        assert_eq!(known.user_of_at("a", at).as_deref(), Some("u-vera"));
        assert!(known.knows_at("b", at) && known.knows_at("c", at));
    }
}
