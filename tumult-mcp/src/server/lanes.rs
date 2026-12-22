//! The bound per token of the questions to the daemon about a token the
//! daemon accepted before. One token has at most [`PER_TOKEN_AT_ONCE`]
//! questions open; one more waits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The questions one known token may have open at once.
pub(super) const PER_TOKEN_AT_ONCE: usize = 8;

/// When the map holds this many tokens, those with no question open or
/// waiting go.
const SWEEP_AT: usize = 4096;

/// The places for the open questions of each known token, by its hash.
#[derive(Default)]
pub(super) struct PerToken {
    map: Mutex<HashMap<String, Arc<Semaphore>>>,
}

/// An open question of a known token. Its place comes back when it drops.
pub(super) struct TokenSlot {
    permit: Option<OwnedSemaphorePermit>,
    hash: String,
    per_token: Arc<PerToken>,
}

impl Drop for TokenSlot {
    fn drop(&mut self) {
        drop(self.permit.take());
        let mut map = self
            .per_token
            .map
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if map
            .get(&self.hash)
            .is_some_and(|places| Arc::strong_count(places) == 1)
        {
            map.remove(&self.hash);
        }
    }
}

impl PerToken {
    /// The places of the token with the hash `hash`.
    fn places(&self, hash: &str) -> Arc<Semaphore> {
        let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if map.len() >= SWEEP_AT {
            map.retain(|_, places| Arc::strong_count(places) > 1);
        }
        Arc::clone(
            map.entry(hash.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(PER_TOKEN_AT_ONCE))),
        )
    }

    /// Take a place for a question of the token with the hash `hash`,
    /// waiting until `deadline`; `None` when no place came in time.
    pub(super) async fn take(
        self: &Arc<Self>,
        hash: &str,
        deadline: tokio::time::Instant,
    ) -> Option<TokenSlot> {
        let places = self.places(hash);
        let permit = tokio::time::timeout_at(deadline, places.acquire_owned())
            .await
            .ok()?
            .ok()?;
        Some(TokenSlot {
            permit: Some(permit),
            hash: hash.to_string(),
            per_token: Arc::clone(self),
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
    use super::{PerToken, PER_TOKEN_AT_ONCE};
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn a_token_has_eight_questions_open_and_a_ninth_waits_for_a_place() {
        let per_token = Arc::new(PerToken::default());
        let soon = tokio::time::Instant::now() + Duration::from_millis(50);
        let mut open = Vec::new();
        for _ in 0..PER_TOKEN_AT_ONCE {
            open.push(per_token.take("a", soon).await.unwrap());
        }

        let ninth = per_token.take("a", soon).await;
        let other = per_token.take("b", soon).await;
        let later = tokio::time::Instant::now() + Duration::from_secs(2);
        let waiting = {
            let per_token = Arc::clone(&per_token);
            tokio::spawn(async move { per_token.take("a", later).await.is_some() })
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
    fn a_full_map_lets_the_tokens_with_nothing_open_or_waiting_go() {
        let per_token = PerToken::default();
        let busy = per_token.places("busy");
        drop(per_token.places("idle"));
        assert_eq!(per_token.len(), 2, "under the bound nothing goes");
        for n in 2..super::SWEEP_AT {
            drop(per_token.places(&format!("h{n}")));
        }
        assert_eq!(per_token.len(), super::SWEEP_AT);

        drop(per_token.places("next"));

        assert_eq!(per_token.len(), 2, "the busy token and the next");
        drop(busy);
    }

    #[tokio::test]
    async fn a_token_with_no_question_open_leaves_the_map() {
        let per_token = Arc::new(PerToken::default());
        let soon = tokio::time::Instant::now() + Duration::from_millis(50);
        let first = per_token.take("a", soon).await.unwrap();
        let second = per_token.take("a", soon).await.unwrap();
        drop(first);
        assert_eq!(per_token.len(), 1);
        drop(second);
        assert_eq!(per_token.len(), 0);
    }
}
