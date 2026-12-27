//! One request: resolve the host once, judge every address, connect only
//! to a judged address, and follow redirects only when asked, each hop
//! judged the same way.

use std::collections::BTreeMap;
use std::time::Instant;

use reqwest::header::{HeaderMap, AUTHORIZATION, COOKIE, LOCATION, PROXY_AUTHORIZATION};
use reqwest::{Method, StatusCode};
use tumult_core::tool_policy::{HttpRule, HttpRules, SERVICE_ONLY};
use tumult_core::types::shown_text;
use url::Url;

use crate::arguments::{Body, Call, BODY_READ_CAP, CONNECT_TIMEOUT, MAX_REDIRECTS};
use crate::guard::{client_at_judged, read_at_most, NoClient, Resolve};

/// Why a request did not give an answer.
#[derive(Debug)]
pub(crate) enum Failure {
    /// The host rules refuse it. Waiting does not change that.
    Refused(HttpRule),
    /// It failed, for a reason with fixed words.
    Failed(String),
}

impl From<HttpRule> for Failure {
    fn from(rule: HttpRule) -> Self {
        Self::Refused(rule)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(rule) => rule.fmt(f),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

/// What came back from the last hop.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) status: u16,
    pub(crate) time_ms: u64,
    /// At most [`BODY_READ_CAP`] bytes of the body.
    pub(crate) body: Vec<u8>,
    /// The response headers the step names, the values of one name joined.
    pub(crate) headers: BTreeMap<String, String>,
}

/// Make the request of `call` to `url`, which the rules judged already,
/// within the timeout of the call.
pub(crate) async fn perform(
    call: &Call,
    url: &Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<Answer, Failure> {
    let started = Instant::now();
    let hops = follow(call, url.clone(), rules, resolver, started);
    match tokio::time::timeout(call.timeout, hops).await {
        Ok(answer) => answer,
        Err(_) => Err(Failure::Failed(format!(
            "the request did not end within {} s",
            call.timeout.as_secs_f64()
        ))),
    }
}

/// The request and each redirect it follows.
async fn follow(
    call: &Call,
    mut url: Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
    started: Instant,
) -> Result<Answer, Failure> {
    let mut method = call.method.clone();
    let mut headers = call.headers.clone();
    let mut body = call.body.clone();
    for _ in 0..=MAX_REDIRECTS {
        let response = send(
            call,
            &url,
            &method,
            &headers,
            body.as_ref(),
            rules,
            resolver,
        )
        .await?;
        let status = response.status();
        if !(call.follow_redirects && status.is_redirection()) {
            return read(call, &url, response, started).await;
        }
        let next = response
            .headers()
            .get(LOCATION)
            .and_then(|location| location.to_str().ok())
            .and_then(|location| url.join(location).ok())
            .ok_or_else(|| Failure::Failed("a redirect has no valid location".into()))?;
        rules.judge_redirect(&url, &next, call.carries)?;
        leave_credentials(&mut headers, &url, &next);
        if status == StatusCode::SEE_OTHER
            || (matches!(status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND)
                && method == Method::POST)
        {
            method = Method::GET;
            body = None;
        }
        url = next;
    }
    Err(Failure::Failed(format!(
        "the request was redirected more than {MAX_REDIRECTS} times"
    )))
}

/// Take the credentials out of `headers` when a redirect from `from` to
/// `to` changes the scheme, the host or the port: they were given for the
/// first server only. They stay out for every later hop.
fn leave_credentials(headers: &mut HeaderMap, from: &Url, to: &Url) {
    if from.origin() == to.origin() {
        return;
    }
    for name in [AUTHORIZATION, COOKIE, PROXY_AUTHORIZATION] {
        headers.remove(name);
    }
}

/// Send one request to `url`, to an address the rules judged.
async fn send(
    call: &Call,
    url: &Url,
    method: &Method,
    headers: &HeaderMap,
    body: Option<&Body>,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<reqwest::Response, Failure> {
    let client = client_for(url, rules, resolver, call).await?;
    let mut request = client
        .request(method.clone(), url.clone())
        .headers(headers.clone());
    request = match body {
        Some(Body::Text(text)) => request.body(text.clone()),
        Some(Body::Json(json)) => request.body(json.to_string()),
        None => request,
    };
    request.send().await.map_err(|error| failed(&error))
}

/// A client for `url` that connects only to an address the rules judged.
async fn client_for(
    url: &Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
    call: &Call,
) -> Result<reqwest::Client, Failure> {
    let builder = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT.min(call.timeout))
        .timeout(call.timeout);
    let judge = |address| rules.judge_address(url, address);
    client_at_judged(url, builder, resolver, judge)
        .await
        .map_err(|why| match why {
            NoClient::Refused(rule) => Failure::Refused(rule),
            NoClient::UrlNotValid => Failure::Refused(HttpRule::UrlNotValid),
            NoClient::NameNotFound => {
                Failure::Failed("the host of the request could not be resolved".into())
            }
            NoClient::NoAddress => {
                Failure::Failed("the host of the request resolves to no address".into())
            }
            NoClient::NotMade => Failure::Failed("the HTTP client could not be made".into()),
        })
}

/// Read the answer: at most [`BODY_READ_CAP`] bytes of the body, and the
/// response headers the step names.
async fn read(
    call: &Call,
    url: &Url,
    mut response: reqwest::Response,
    started: Instant,
) -> Result<Answer, Failure> {
    let status = response.status().as_u16();
    let mut headers = BTreeMap::new();
    for name in &call.response_headers {
        let values: Vec<&str> = response
            .headers()
            .get_all(name)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect();
        if !values.is_empty() {
            headers.insert(name.as_str().to_string(), values.join(", "));
        }
    }
    // The output shows at most BODY_SHOWN_CAP bytes and says when it cut
    // the body, so a body cut here, at the larger BODY_READ_CAP, shows as
    // cut too.
    let body = read_at_most(&mut response, BODY_READ_CAP)
        .await
        .map_err(|error| failed(&error))?;
    let host = url.host_str().unwrap_or_default().to_string();
    let port = url.port_or_known_default().unwrap_or_default();
    // The host may come from a configuration value: the log of the
    // service keeps it.
    tracing::debug!(
        name: "http.request.done",
        target: SERVICE_ONLY,
        { server.address = %host, server.port = port, http.response.status_code = status },
        "an HTTP step got its answer"
    );
    Ok(Answer {
        host,
        port,
        status,
        time_ms: crate::millis(started.elapsed()),
        body,
        headers,
    })
}

/// The failure of `error`, in fixed words: the error of the client names
/// the URL, so it is not shown.
fn failed(error: &reqwest::Error) -> Failure {
    tracing::debug!(
        name: "http.request.failed",
        target: SERVICE_ONLY,
        { error.message = %shown_text(&error.to_string()) },
        "an HTTP step failed"
    );
    let reason = if error.is_timeout() {
        "the request timed out"
    } else if error.is_connect() {
        "the request could not connect"
    } else if error.is_body() || error.is_decode() {
        "the response body could not be read"
    } else {
        "the request failed"
    };
    Failure::Failed(reason.into())
}

#[cfg(test)]
mod tests {
    use super::{leave_credentials, HeaderMap, Url};

    #[test]
    fn credentials_stay_behind_when_the_scheme_the_host_or_the_port_changes() {
        let credentials = ["authorization", "cookie", "proxy-authorization"];
        let left = |to: &str| {
            let mut headers = HeaderMap::new();
            for name in credentials.into_iter().chain(["x-lab"]) {
                headers.append(name, "one".parse().unwrap());
                headers.append(name, "two".parse().unwrap());
            }
            let from = Url::parse("https://shop.test/a").unwrap();
            leave_credentials(&mut headers, &from, &Url::parse(to).unwrap());
            assert_eq!(headers.get_all("x-lab").iter().count(), 2, "{to}");
            credentials.map(|name| headers.get_all(name).iter().count())
        };

        for same in ["https://shop.test/b", "https://SHOP.test:443/b?c=1"] {
            assert_eq!(left(same), [2, 2, 2], "{same}");
        }
        for other in [
            "http://shop.test/a",
            "http://shop.test:443/a",
            "https://shop.test:8443/a",
            "https://www.shop.test/a",
            "https://other.test/a",
        ] {
            assert_eq!(left(other), [0, 0, 0], "{other}");
        }
    }
}
