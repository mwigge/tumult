//! Places by key: each key, such as a user, has at most a set number of
//! places open at once, and one more waits for a place. The MCP server
//! uses it for the questions to the daemon of each known user and for the
//! calls each caller has open.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// When the map holds this many keys, those with no place open or
/// waiting go.
const SWEEP_AT: usize = 4096;

/// The places of each key, at most `at_most` open at once for one key.
pub(crate) struct PerKey {
    map: Mutex<HashMap<String, Arc<Semaphore>>>,
    at_most: usize,
}

/// An open place of a key. It comes back when it drops.
pub(crate) struct Slot {
    permit: Option<OwnedSemaphorePermit>,
    key: String,
    per_key: Arc<PerKey>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        drop(self.permit.take());
        self.per_key.let_go(&self.key);
    }
}

impl PerKey {
    /// At most `at_most` places open at once for each key.
    pub(crate) fn new(at_most: usize) -> Self {
        Self {
            map: Mutex::default(),
            at_most,
        }
    }

    /// The places of `key`.
    fn places(&self, key: &str) -> Arc<Semaphore> {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if map.len() >= SWEEP_AT {
            map.retain(|_, places| Arc::strong_count(places) > 1);
        }
        Arc::clone(
            map.entry(key.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(self.at_most))),
        )
    }

    /// Remove `key` when no place of it is open or waited for.
    fn let_go(&self, key: &str) {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if map
            .get(key)
            .is_some_and(|places| Arc::strong_count(places) == 1)
        {
            map.remove(key);
        }
    }

    /// Take a place of `key`, waiting until `deadline`; `None` when no
    /// place came in time.
    pub(crate) async fn take(
        self: &Arc<Self>,
        key: &str,
        deadline: tokio::time::Instant,
    ) -> Option<Slot> {
        let places = self.places(key);
        let taken = tokio::time::timeout_at(deadline, places.acquire_owned()).await;
        let Ok(Ok(permit)) = taken else {
            self.let_go(key);
            return None;
        };
        Some(Slot {
            permit: Some(permit),
            key: key.to_string(),
            per_key: Arc::clone(self),
        })
    }

    /// Take a place of `key` when one is free now.
    pub(crate) fn try_take(self: &Arc<Self>, key: &str) -> Option<Slot> {
        let permit = self.places(key).try_acquire_owned().ok()?;
        Some(Slot {
            permit: Some(permit),
            key: key.to_string(),
            per_key: Arc::clone(self),
        })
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
    use super::PerKey;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn a_key_has_its_places_open_and_one_more_waits_for_a_place() {
        let per_key = Arc::new(PerKey::new(8));
        let soon = tokio::time::Instant::now() + Duration::from_millis(50);
        let mut open = Vec::new();
        for _ in 0..8 {
            open.push(per_key.take("a", soon).await.unwrap());
        }

        let ninth = per_key.take("a", soon).await;
        let other = per_key.take("b", soon).await;
        let later = tokio::time::Instant::now() + Duration::from_secs(2);
        let waiting = {
            let per_key = Arc::clone(&per_key);
            tokio::spawn(async move { per_key.take("a", later).await.is_some() })
        };
        // sleep: the ninth is waiting before a place comes back
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(open.pop());

        assert!(ninth.is_none());
        assert!(other.is_some());
        assert!(
            waiting.await.unwrap(),
            "the ninth gets the place that came back"
        );
    }

    #[test]
    fn a_full_map_lets_the_keys_with_nothing_open_or_waiting_go() {
        let per_key = PerKey::new(8);
        let busy = per_key.places("busy");
        drop(per_key.places("idle"));
        assert_eq!(per_key.len(), 2, "under the bound nothing goes");
        for n in 2..super::SWEEP_AT {
            drop(per_key.places(&format!("h{n}")));
        }
        assert_eq!(per_key.len(), super::SWEEP_AT);

        drop(per_key.places("next"));

        assert_eq!(per_key.len(), 2, "the busy key and the next");
        drop(busy);
    }

    #[tokio::test]
    async fn a_key_with_no_place_open_leaves_the_map() {
        let per_key = Arc::new(PerKey::new(8));
        let soon = tokio::time::Instant::now() + Duration::from_millis(50);
        let first = per_key.take("a", soon).await.unwrap();
        let second = per_key.take("a", soon).await.unwrap();
        drop(first);
        assert_eq!(per_key.len(), 1);
        drop(second);
        assert_eq!(per_key.len(), 0);
    }

    #[tokio::test]
    async fn a_waiter_that_gets_no_place_in_time_leaves_no_entry_behind() {
        let per_key = Arc::new(PerKey::new(1));
        let soon = tokio::time::Instant::now() + Duration::from_millis(50);
        let open = per_key.take("a", soon).await.unwrap();

        assert!(per_key.take("a", soon).await.is_none());
        assert_eq!(per_key.len(), 1, "the open place keeps its key");
        drop(open);
        assert_eq!(per_key.len(), 0);

        let none = Arc::new(PerKey::new(0));
        assert!(none.take("b", soon).await.is_none());
        assert_eq!(none.len(), 0, "the last waiter takes its entry away");
    }
}
