//! Per-client request rate limiting for the MCP server.
//!
//! A simple token bucket per client key: the session of a request, and the
//! token of one that has no session, as every request of revision
//! 2026-07-28. Clients that share a token share its bucket then. Requests
//! with neither (stdio, or no valid token) share one global bucket, so
//! unauthenticated request spam is still bounded.
//!
//! Configured via environment:
//! - `TUMULT_MCP_RATE_LIMIT_RPS` — sustained requests per second per
//!   client (default 20). `0` disables limiting entirely.
//! - `TUMULT_MCP_RATE_LIMIT_BURST` — bucket capacity (default 60).
//! - `TUMULT_MCP_CALLS_AT_ONCE`: requests one caller may have open at
//!   once over HTTP (default 8). One more waits up to 2 seconds for a
//!   place. `0` takes no bound.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use crate::server::lanes::{PerKey, Slot};

/// Environment variable: sustained requests per second per client.
const RPS_ENV: &str = "TUMULT_MCP_RATE_LIMIT_RPS";
/// Environment variable: burst capacity per client.
const BURST_ENV: &str = "TUMULT_MCP_RATE_LIMIT_BURST";

const DEFAULT_RPS: f64 = 20.0;
const DEFAULT_BURST: u32 = 60;

/// Resolves the setting `key` from its raw value: absent means `default`,
/// and an unparseable value keeps `default` and says so, rather than
/// silently changing the security posture.
fn setting<T>(key: &'static str, raw: Option<&str>, default: T) -> T
where
    T: std::str::FromStr + Copy + Into<f64>,
{
    let Some(raw) = raw else {
        return default;
    };
    if let Ok(value) = raw.parse() {
        return value;
    }
    let fallback: f64 = default.into();
    tracing::warn!(
        name: "mcp.rate_limit.invalid",
        { config.key = key, default = fallback },
        "invalid rate limit setting; using the default"
    );
    default
}

/// Bound on tracked client buckets; beyond it the map resets rather than
/// growing without limit under session churn.
const MAX_BUCKETS: usize = 4096;

struct Bucket {
    tokens: f64,
    last_refill: Instant,
}

/// Token-bucket rate limiter. Cheap and synchronous: buckets are touched
/// for microseconds per request, so a plain `Mutex` suffices.
pub(crate) struct RateLimiter {
    rps: f64,
    burst: f64,
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    /// A limiter with explicit parameters; `rps <= 0` disables limiting.
    #[cfg(test)]
    pub(crate) fn new(rps: f64, burst: u32) -> Self {
        Self {
            rps,
            burst: f64::from(burst),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Build from the environment; unparseable values fall back to the
    /// defaults (with a warning) rather than changing the security posture.
    pub(crate) fn from_env() -> Self {
        let rps = setting(RPS_ENV, std::env::var(RPS_ENV).ok().as_deref(), DEFAULT_RPS);
        let burst = setting(
            BURST_ENV,
            std::env::var(BURST_ENV).ok().as_deref(),
            DEFAULT_BURST,
        );
        // A zero/negative burst with limiting enabled would refuse every
        // request — clamp to one so a misconfiguration degrades to "slow",
        // not "down".
        let burst = if rps > 0.0 { burst.max(1) } else { burst };
        Self {
            rps,
            burst: f64::from(burst),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// The seconds a refused caller waits for its next request: the time
    /// one request takes to come back to the bucket, at least one second.
    pub(crate) fn retry_after_secs(&self) -> u64 {
        if !self.is_enabled() {
            return 1;
        }
        // At most a day: a tiny setting does not make the hint absurd.
        let seconds = (1.0 / self.rps).ceil().clamp(1.0, 86_400.0);
        // The clamp keeps it in the range of u64.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let seconds = seconds as u64;
        seconds
    }

    /// Whether limiting is active (`TUMULT_MCP_RATE_LIMIT_RPS=0` disables).
    pub(crate) fn is_enabled(&self) -> bool {
        self.rps > 0.0
    }

    /// Whether one request from `client` is allowed right now.
    pub(crate) fn check(&self, client: &str) -> bool {
        if !self.is_enabled() {
            return true;
        }
        let now = Instant::now();
        let Ok(mut buckets) = self.buckets.lock() else {
            // A poisoned lock must not take the server down; fail open here
            // (the concurrency semaphore still bounds actual work).
            return true;
        };
        if buckets.len() >= MAX_BUCKETS {
            buckets.clear();
        }
        let bucket = buckets.entry(client.to_string()).or_insert_with(|| Bucket {
            tokens: self.burst,
            last_refill: now,
        });
        let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * self.rps).min(self.burst);
        bucket.last_refill = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// The requests one caller may have open at once over HTTP, when the
/// setting `TUMULT_MCP_CALLS_AT_ONCE` names no other number.
const DEFAULT_AT_ONCE: u32 = 8;
/// Environment variable: the requests one caller may have open at once.
const AT_ONCE_ENV: &str = "TUMULT_MCP_CALLS_AT_ONCE";

/// A bound on the requests each caller has open at once, so one caller
/// can not hold every slot of the server. One more request waits for a
/// place.
pub(crate) struct AtOnce {
    places: Option<std::sync::Arc<PerKey>>,
}

/// One open request of a caller. Its place comes back when it is dropped.
pub(crate) struct Held {
    _slot: Option<Slot>,
}

impl AtOnce {
    /// A bound of `per_caller` requests; `0` takes no bound.
    pub(crate) fn new(per_caller: usize) -> Self {
        let places = (per_caller > 0).then(|| std::sync::Arc::new(PerKey::new(per_caller)));
        Self { places }
    }

    /// Build from the environment, as [`RateLimiter::from_env`].
    pub(crate) fn from_env() -> Self {
        let raw = std::env::var(AT_ONCE_ENV).ok();
        let per_caller: u32 = setting(AT_ONCE_ENV, raw.as_deref(), DEFAULT_AT_ONCE);
        Self::new(usize::try_from(per_caller).unwrap_or(usize::MAX))
    }

    /// A place for one more request of `caller`, waited for until
    /// `deadline`; `None` when no place came in time.
    pub(crate) async fn take(&self, caller: &str, deadline: tokio::time::Instant) -> Option<Held> {
        let Some(places) = &self.places else {
            return Some(Held { _slot: None });
        };
        let slot = places.take(caller, deadline).await?;
        Some(Held { _slot: Some(slot) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_caller_has_its_bound_of_requests_open_and_one_more_waits_for_a_place() {
        let at_once = AtOnce::new(2);
        let soon = tokio::time::Instant::now() + std::time::Duration::from_millis(50);
        let first = at_once.take("user u-olga", soon).await.expect("one");
        let _second = at_once.take("user u-olga", soon).await.expect("two");

        assert!(
            at_once.take("user u-olga", soon).await.is_none(),
            "a third gets no place in time"
        );
        assert!(
            at_once.take("user u-vera", soon).await.is_some(),
            "another caller has its own"
        );
        let later = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        let (third, ()) = tokio::join!(at_once.take("user u-olga", later), async {
            // sleep: the third is waiting before a place comes back
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            drop(first);
        });
        assert!(third.is_some(), "the third gets the place that came back");
    }

    #[tokio::test]
    async fn a_bound_of_zero_takes_no_bound() {
        let at_once = AtOnce::new(0);
        let soon = tokio::time::Instant::now();
        let mut held = Vec::new();
        for _ in 0..100 {
            held.push(at_once.take("open", soon).await);
        }
        assert!(held.iter().all(Option::is_some));
    }

    #[test]
    fn the_retry_hint_is_the_time_one_request_takes_to_come_back() {
        assert_eq!(RateLimiter::new(0.01, 1).retry_after_secs(), 100);
        assert_eq!(RateLimiter::new(20.0, 1).retry_after_secs(), 1);
        assert_eq!(RateLimiter::new(0.25, 1).retry_after_secs(), 4);
        assert_eq!(RateLimiter::new(0.0, 1).retry_after_secs(), 1);
        assert_eq!(RateLimiter::new(1e-9, 1).retry_after_secs(), 86_400);
    }

    #[test]
    fn disabled_limiter_allows_everything() {
        let limiter = RateLimiter::new(0.0, 0);
        assert!(!limiter.is_enabled());
        for _ in 0..1000 {
            assert!(limiter.check("client"));
        }
    }

    #[test]
    fn burst_is_honored_then_requests_are_refused() {
        let limiter = RateLimiter::new(0.001, 2);
        assert!(limiter.check("client"), "first of burst");
        assert!(limiter.check("client"), "second of burst");
        assert!(
            !limiter.check("client"),
            "burst exhausted — request must be refused"
        );
    }

    #[test]
    fn buckets_are_per_client() {
        let limiter = RateLimiter::new(0.001, 1);
        assert!(limiter.check("a"));
        assert!(!limiter.check("a"), "a's bucket is exhausted");
        assert!(limiter.check("b"), "b has its own bucket");
    }

    #[test]
    fn tokens_refill_over_time() {
        let limiter = RateLimiter::new(1.0, 1);
        assert!(limiter.check("client"));
        assert!(!limiter.check("client"));

        // Two seconds pass for this client's bucket: at one token per second
        // that is more than the one token a request costs.
        {
            let mut buckets = limiter.buckets.lock().unwrap();
            let bucket = buckets.get_mut("client").unwrap();
            bucket.last_refill = bucket
                .last_refill
                .checked_sub(std::time::Duration::from_secs(2))
                .unwrap();
        }

        assert!(limiter.check("client"), "bucket refills at the rps rate");
        assert!(
            !limiter.check("client"),
            "the refill is capped at the burst of one"
        );
    }

    #[test]
    fn an_unparseable_setting_falls_back_to_the_default_with_a_named_warning() {
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::INFO, || {
            assert!(
                (setting(RPS_ENV, Some("fast"), DEFAULT_RPS) - DEFAULT_RPS).abs() < f64::EPSILON
            );
            assert_eq!(setting(BURST_ENV, Some("-3"), DEFAULT_BURST), DEFAULT_BURST);
        });

        let invalid = logs.named("mcp.rate_limit.invalid");
        assert_eq!(invalid.len(), 2, "{}", logs.raw);
        assert_eq!(invalid[0]["level"], "WARN");
        assert_eq!(invalid[0]["config.key"], RPS_ENV);
        assert_eq!(invalid[0]["default"], 20.0);
        assert_eq!(invalid[1]["config.key"], BURST_ENV);
        assert_eq!(invalid[1]["default"], 60.0);
    }

    #[test]
    fn a_valid_or_absent_setting_is_silent() {
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::INFO, || {
            assert!((setting(RPS_ENV, Some("2.5"), DEFAULT_RPS) - 2.5).abs() < f64::EPSILON);
            assert_eq!(setting(BURST_ENV, Some("7"), DEFAULT_BURST), 7);
            assert_eq!(setting(BURST_ENV, None, DEFAULT_BURST), DEFAULT_BURST);
        });
        assert!(logs.events.is_empty(), "{}", logs.raw);
    }
}
