//! `sample`: a few requests one after another, and their times.
//!
//! It answers "how fast and how well does this URL answer now", the way a
//! person would ask it a few times. It is not a load tool: at most 20
//! requests, at least 50 ms apart, so one step sends at most 20 requests
//! in at most 20 x (1 s + `timeout_s`). A load is a `load:` block.

use std::sync::Arc;
use std::time::Instant;

use tumult_core::tool_policy::HttpRules;

use crate::arguments::Call;
use crate::guard::Resolve;
use crate::request::{self, Failure};

/// What one request of a sample gave: its time, and its status when it
/// had an answer.
struct Seen {
    ms: f64,
    status: Option<u16>,
}

/// Send the requests of `call` to `url` one after another, `call.gap`
/// apart. A request that fails or has a status `expect_status` does not
/// take is counted, and the sample goes on; its time counts to the
/// failure. A refusal of the host rules ends the sample at once.
pub(crate) async fn sample(
    call: &Arc<Call>,
    url: &url::Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<String, String> {
    let mut seen = Vec::with_capacity(call.count);
    for index in 0..call.count {
        if index > 0 {
            tokio::time::sleep(call.gap).await;
        }
        let started = Instant::now();
        let status = match request::perform(call, url, rules, resolver).await {
            Ok(answer) => Some(answer.status),
            Err(Failure::Refused(rule)) => return Err(rule.to_string()),
            Err(Failure::Failed(_)) => None,
        };
        seen.push(Seen {
            ms: started.elapsed().as_secs_f64() * 1000.0,
            status,
        });
    }
    Ok(output(call, url, &seen).to_string())
}

/// The output of a sample: the host and port, the count, how many had an
/// expected status, the times in milliseconds and the last status.
fn output(call: &Call, url: &url::Url, seen: &[Seen]) -> serde_json::Value {
    let mut times: Vec<f64> = seen.iter().map(|one| one.ms).collect();
    times.sort_by(f64::total_cmp);
    let expected = seen
        .iter()
        .filter(|one| one.status.is_some_and(|status| call.expects(status)))
        .count();
    serde_json::json!({
        "host": url.host_str().unwrap_or_default(),
        "port": url.port_or_known_default(),
        "count": seen.len(),
        "expected": expected,
        "min_ms": rounded(times.first().copied().unwrap_or_default()),
        "p50_ms": rounded(nearest_rank(&times, 0.5)),
        "p95_ms": rounded(nearest_rank(&times, 0.95)),
        "max_ms": rounded(times.last().copied().unwrap_or_default()),
        "last_status": seen.last().and_then(|one| one.status),
    })
}

/// The nearest-rank percentile `share` of `sorted` times: the time at
/// rank ceil(n x share), counted from 1. For 8 times, p95 is the highest
/// and p50 the fourth.
pub(crate) fn nearest_rank(sorted: &[f64], share: f64) -> f64 {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let rank = (sorted.len() as f64 * share).ceil() as usize;
    sorted
        .get(rank.saturating_sub(1))
        .copied()
        .unwrap_or_default()
}

/// `ms` to two decimals, as the output shows it.
fn rounded(ms: f64) -> f64 {
    (ms * 100.0).round() / 100.0
}
