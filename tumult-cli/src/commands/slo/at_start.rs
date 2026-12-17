//! The test advice of the SLOs a run names, read when the run starts, so
//! its journal says why the test ran then. A run is never held for it: in
//! freeze it warns, and an SLO without advice gets a notice that says why.
//!
//! The advice comes from the daemon of `TUMULT_DAEMON_URL` when one is
//! named: it holds the lake the SLOs are kept in, and gives the advice on
//! `GET /api/slos/{id}`, as for a run over MCP. The labs of the demo stack
//! run this way, with the token of `TUMULT_DAEMON_TOKEN`. Without a
//! daemon, the advice comes from the lake at `TUMULT_LAKE_PATH`.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tumult_core::slo::{named_slos, TestAdvice, TestBand};
use tumult_core::types::Experiment;
use tumult_lake::{AdviceAtStart, AnalyticsStore, Reader, Store};
use tumult_otel::logging::sanitize_url;

/// Env var naming the daemon base URL.
const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";
/// Env var with the daemon API token (`kro_...`).
const DAEMON_TOKEN_ENV: &str = "TUMULT_DAEMON_TOKEN";
/// How long the daemon has to give the advice of one SLO. The run waits
/// for it before its first step.
const DAEMON_TIMEOUT: Duration = Duration::from_secs(10);
/// Why an SLO has no advice: the daemon does not keep it, or it is
/// outside the scopes of the token.
const NOT_KEPT: &str = "the daemon keeps no SLO of that id, or the SLO is outside the scopes of \
                        the token in TUMULT_DAEMON_TOKEN";

/// The test advice of each SLO the objectives of `experiment` name, read
/// when the run starts: from the daemon of `TUMULT_DAEMON_URL`, or else
/// from the lake at `TUMULT_LAKE_PATH`. Says on stderr which SLO has none
/// and why, and warns of an SLO in freeze. It never stops the run.
pub(crate) async fn advice_at_start(experiment: &Experiment) -> BTreeMap<String, TestAdvice> {
    let named = named_slos(&experiment.nfr);
    if named.is_empty() {
        return BTreeMap::new();
    }
    let found = match daemon_url() {
        Some(base) => from_daemon(&base, daemon_token().as_deref(), &named).await,
        None => read(&named),
    };
    for (slo, why) in &found.missing {
        crate::errln!("notice: the journal keeps no test advice for the SLO {slo}: {why}");
    }
    for (slo, advice) in &found.advice {
        if advice.band == TestBand::Freeze {
            crate::errln!(
                "warning: the SLO {slo} is in freeze: {} The run starts: a run you start is \
                 never held.",
                advice.reason
            );
        }
    }
    found.advice
}

/// The daemon named by `TUMULT_DAEMON_URL`, when it names one.
fn daemon_url() -> Option<String> {
    std::env::var(DAEMON_URL_ENV)
        .ok()
        .filter(|url| !url.trim().is_empty())
}

/// The token of `TUMULT_DAEMON_TOKEN`, when it holds one.
fn daemon_token() -> Option<String> {
    std::env::var(DAEMON_TOKEN_ENV)
        .ok()
        .filter(|token| !token.is_empty())
}

/// The advice of the SLOs `named` from the daemon at `base`, asked with
/// `token`, or for each SLO why the daemon does not give it.
async fn from_daemon(base: &str, token: Option<&str>, named: &[&str]) -> AdviceAtStart {
    let client = match super::super::daemon_client::client(DAEMON_TIMEOUT) {
        Ok(client) => client,
        Err(error) => return none_of(named, &format!("no HTTP client: {error:#}")),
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
}

/// The advice the daemon at `base` gives the SLO `slo` now, or why it
/// gives none. A reason never holds a URL with its credentials.
async fn advice_of(
    client: &reqwest::Client,
    base: &str,
    token: Option<&str>,
    slo: &str,
) -> Result<TestAdvice, String> {
    let url = format!(
        "{}/api/slos/{}",
        base.trim_end_matches('/'),
        super::super::gate::encode_segment(slo)
    );
    let mut request = client.get(url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let answer = request.send().await.map_err(|error| {
        format!(
            "the daemon at {} did not answer: {}",
            sanitize_url(base),
            super::super::daemon_client::transport_error(error)
        )
    })?;
    let status = answer.status();
    if !status.is_success() {
        return Err(refused(status));
    }
    let page: serde_json::Value = answer.json().await.map_err(|error| {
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
            "the daemon answered HTTP {status}: set {DAEMON_TOKEN_ENV} to a token the daemon knows"
        ),
        reqwest::StatusCode::FORBIDDEN => format!(
            "the daemon answered HTTP {status}: the token in {DAEMON_TOKEN_ENV} may not read this \
             SLO"
        ),
        _ => format!("the daemon answered HTTP {status}"),
    }
}

/// The advice in the `test_advice` of the page of an SLO, or the reason
/// the page gives for none.
fn advice_in(given: &serde_json::Value) -> Result<TestAdvice, String> {
    if given["band"].is_null() {
        let reason = given["reason"].as_str().unwrap_or("it gives no reason");
        return Err(format!("the daemon gives no test advice: {reason}"));
    }
    serde_json::from_value(given.clone())
        .map_err(|error| format!("the daemon gave test advice that cannot be read: {error}"))
}

/// The advice of the SLOs `named` from the lake, or for each of them why
/// the lake cannot give it.
fn read(named: &[&str]) -> AdviceAtStart {
    match the_lake() {
        Ok(reader) => reader.advice_at_start(named.iter().copied(), now_ns()),
        Err(why) => none_of(named, &why),
    }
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

/// A read-only connection to the lake the run reports to, or why there is
/// none. A run never makes the lake to read it.
fn the_lake() -> Result<Reader, String> {
    let path = AnalyticsStore::default_path().map_err(|e| e.to_string())?;
    if !path.exists() {
        return Err(format!("there is no lake at {}", path.display()));
    }
    Store::at(&path)
        .read_only()
        .map_err(|e| format!("the lake cannot be opened: {e}"))
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;

    use super::refused;

    #[test]
    fn a_token_the_daemon_does_not_know_names_the_variable_of_the_token() {
        assert_eq!(
            refused(StatusCode::UNAUTHORIZED),
            "the daemon answered HTTP 401 Unauthorized: set TUMULT_DAEMON_TOKEN to a token the \
             daemon knows"
        );
    }

    #[test]
    fn a_token_the_daemon_forbids_names_the_variable_of_the_token() {
        assert_eq!(
            refused(StatusCode::FORBIDDEN),
            "the daemon answered HTTP 403 Forbidden: the token in TUMULT_DAEMON_TOKEN may not \
             read this SLO"
        );
    }

    #[test]
    fn an_slo_the_daemon_does_not_give_is_missing_or_outside_the_scopes_of_the_token() {
        assert_eq!(
            refused(StatusCode::NOT_FOUND),
            "the daemon keeps no SLO of that id, or the SLO is outside the scopes of the token \
             in TUMULT_DAEMON_TOKEN"
        );
    }

    #[test]
    fn another_refusal_gives_the_status_of_the_daemon() {
        assert_eq!(
            refused(StatusCode::SERVICE_UNAVAILABLE),
            "the daemon answered HTTP 503 Service Unavailable"
        );
    }
}
