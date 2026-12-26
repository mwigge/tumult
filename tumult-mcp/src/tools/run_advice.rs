//! The test advice of the SLOs a run names, read when the run starts, so
//! its journal says why the test ran then: `advice_at_start` in each entry
//! of `slo_impacts`. A run over MCP is never held for it. An SLO without
//! advice is logged with the reason, and the run runs.
//!
//! The advice comes from where the journal of the run goes. The daemon of
//! `TUMULT_DAEMON_URL` holds its lake, so it gives the advice on
//! `GET /api/slos/{id}`. Without a daemon, the lake at the store path gives
//! it, read only, as for `tumult run`.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tumult_core::slo::{named_slos, TestAdvice};
use tumult_core::types::Experiment;
use tumult_lake::{AdviceAtStart, Store};
use tumult_otel::logging::{err_sources, sanitize_url};

use super::run_store::{daemon_token, RunStore};

/// How long the daemon has to give the advice of the SLOs of a run. The
/// run waits for it before its first step.
const DAEMON_TIMEOUT: Duration = Duration::from_secs(10);

/// Why an SLO has no advice: the daemon does not keep it, or it is
/// outside the scopes of the token.
const NOT_KEPT: &str = "the daemon keeps no SLO of that id, or the SLO is outside the scopes of \
                        the token in TUMULT_DAEMON_TOKEN";

/// The test advice of each SLO the objectives of `experiment` name, by SLO
/// id. It comes from the daemon when the journal goes there (`store`), and
/// else from the lake at `store_path`. Each SLO without advice is logged
/// with the reason; the run starts all the same.
pub(super) fn advice_at_start(
    store: &RunStore,
    store_path: &Path,
    experiment: &Experiment,
) -> BTreeMap<String, TestAdvice> {
    let named = named_slos(&experiment.nfr);
    if named.is_empty() {
        return BTreeMap::new();
    }
    let found = match store {
        RunStore::Daemon(base) => from_daemon(base, daemon_token().as_deref(), &named),
        RunStore::Lake(_) | RunStore::Skipped => from_lake(store_path, &named),
    };
    for (slo, why) in &found.missing {
        tracing::info!(
            name: "mcp.run.slo_advice.not_read",
            target: tumult_otel::logging::SERVICE_ONLY,
            { slo.id = %slo, reason = %why },
            "the run keeps no band at its start for an SLO it names"
        );
    }
    found.advice
}

/// The advice of the SLOs `named` from the lake at `path`, read only, or
/// for each SLO why the lake cannot give it. A run never makes the lake to
/// read it.
fn from_lake(path: &Path, named: &[&str]) -> AdviceAtStart {
    if !path.exists() {
        return none_of(named, &format!("there is no lake at {}", path.display()));
    }
    match Store::at(path).read_only() {
        Ok(reader) => reader.advice_at_start(named.iter().copied(), now_ns()),
        Err(error) => none_of(named, &format!("the lake cannot be read: {error}")),
    }
}

/// The advice of the SLOs `named` from the daemon at `base`, asked with
/// `token`, or for each SLO why the daemon does not give it. The caller
/// may be on a thread of a runtime, where no runtime can block: the
/// requests get a thread and a runtime of their own.
fn from_daemon(base: &str, token: Option<&str>, named: &[&str]) -> AdviceAtStart {
    std::thread::scope(|scope| scope.spawn(|| ask_daemon(base, token, named)).join())
        .unwrap_or_else(|_| none_of(named, "the request to the daemon panicked"))
}

fn ask_daemon(base: &str, token: Option<&str>, named: &[&str]) -> AdviceAtStart {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return none_of(named, &format!("no runtime for the request: {error}")),
    };
    runtime.block_on(async {
        let client = match reqwest::Client::builder().timeout(DAEMON_TIMEOUT).build() {
            Ok(client) => client,
            Err(error) => {
                let why = format!("no HTTP client: {}", err_sources(&error.without_url()));
                return none_of(named, &why);
            }
        };
        let mut found = AdviceAtStart::default();
        for slo in named {
            match advice_of(&client, base, token, slo).await {
                Ok(advice) => {
                    found.advice.insert((*slo).to_string(), advice);
                }
                Err(why) => found.missing.push(((*slo).to_string(), why)),
            }
        }
        found
    })
}

/// The advice the daemon at `base` gives the SLO `slo` now, or why it
/// gives none. A reason never holds the URL, which may carry credentials.
async fn advice_of(
    client: &reqwest::Client,
    base: &str,
    token: Option<&str>,
    slo: &str,
) -> Result<TestAdvice, String> {
    let url = format!("{}/api/slos/{slo}", base.trim_end_matches('/'));
    let mut request = client.get(url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|error| {
        format!(
            "the daemon at {} did not answer: {}",
            sanitize_url(base),
            err_sources(&error.without_url())
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(refused(status));
    }
    let page: serde_json::Value = response.json().await.map_err(|error| {
        format!(
            "the daemon gave an answer that is not JSON: {}",
            error.without_url()
        )
    })?;
    advice_in(&page["slo"]["test_advice"])
}

/// Why the daemon gives no advice when it answers `status`, which is not a
/// success. A refused token names the variable that holds it.
fn refused(status: reqwest::StatusCode) -> String {
    match status {
        reqwest::StatusCode::NOT_FOUND => NOT_KEPT.to_string(),
        reqwest::StatusCode::UNAUTHORIZED => format!(
            "the daemon answered HTTP {status}: set TUMULT_DAEMON_TOKEN to a token the daemon \
             knows"
        ),
        reqwest::StatusCode::FORBIDDEN => format!(
            "the daemon answered HTTP {status}: the token in TUMULT_DAEMON_TOKEN may not read \
             this SLO"
        ),
        _ => format!("the daemon answered HTTP {status}"),
    }
}

/// The advice in the `test_advice` of the page of an SLO, or the reason the
/// page gives for none.
fn advice_in(given: &serde_json::Value) -> Result<TestAdvice, String> {
    if given["band"].is_null() {
        let reason = given["reason"].as_str().unwrap_or("it gives no reason");
        return Err(format!("the daemon gives no test advice: {reason}"));
    }
    serde_json::from_value(given.clone())
        .map_err(|error| format!("the daemon gave test advice that cannot be read: {error}"))
}

/// No advice for any SLO of `named`, each for the reason `why`.
fn none_of(named: &[&str], why: &str) -> AdviceAtStart {
    AdviceAtStart {
        advice: BTreeMap::new(),
        missing: named
            .iter()
            .map(|slo| ((*slo).to_string(), why.to_string()))
            .collect(),
    }
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests;
