//! The guarded client: every request to another tool goes through it.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::header::{HeaderMap, HeaderName, ACCEPT, CONTENT_TYPE, RETRY_AFTER};
use reqwest::{Method, RequestBuilder, StatusCode};
use rustls::CertificateError;
use serde_json::Value;
use tumult_core::tool_policy::{address_kind, AddressKind};
use tumult_http::{client_at_judged, read_at_most, NoClient, Resolve};
use url::Url;

use crate::key::Key;
use crate::problem::{Certificate, Problem};

/// The longest wait that a server can ask for.
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(3600);

/// The bounds of a request to another tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The time of one try, from the lookup of the name to the end of the
    /// answer.
    pub time: Duration,
    /// The most bytes of one answer. A larger one is refused, not cut.
    pub size: usize,
    /// How often a request is tried in all.
    pub tries: u32,
    /// The pause after the first try, when the server names none. It
    /// doubles after each try.
    pub pause: Duration,
    /// The longest pause. When the server asks for a longer one, the request
    /// ends and its problem says how long to wait.
    pub longest_pause: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(15),
            size: 8 * 1024 * 1024,
            tries: 3,
            pause: Duration::from_secs(1),
            longest_pause: Duration::from_secs(10),
        }
    }
}

/// The key of a client: the header that carries it, and its file.
pub(crate) struct KeyOf {
    pub(crate) header: HeaderName,
    /// What stands before the key in the header, by the key.
    pub(crate) before: fn(&str) -> &'static str,
    pub(crate) file: PathBuf,
}

/// The client of one address of a connector.
pub(crate) struct Client {
    base: Url,
    private_address: bool,
    /// `None` for an address that asks for no key.
    key: Option<KeyOf>,
    /// The kind of answer that a request asks for.
    accept: &'static str,
    limits: Limits,
    resolver: Arc<dyn Resolve>,
}

impl Client {
    pub(crate) fn new(
        base: Url,
        private_address: bool,
        key: Option<KeyOf>,
        limits: Limits,
        resolver: Arc<dyn Resolve>,
    ) -> Self {
        Self {
            base,
            private_address,
            key,
            accept: "application/json",
            limits,
            resolver,
        }
    }

    /// The same client for a tool whose requests name the version of its API
    /// in the kind of answer they ask for.
    pub(crate) fn that_accepts(self, accept: &'static str) -> Self {
        Self { accept, ..self }
    }

    /// The JSON at `path` below the address of the connector.
    pub(crate) async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, Problem> {
        self.answer(&Method::GET, path, |request| request.query(query))
            .await
    }

    /// The JSON answer to the question `body`, sent to `path`.
    pub(crate) async fn ask(&self, path: &str, body: &Value) -> Result<Value, Problem> {
        self.answer(&Method::POST, path, |request| request.json(body))
            .await
    }

    /// The JSON answer to the question in `fields`, sent to `path` as a form.
    pub(crate) async fn ask_with_a_form(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<Value, Problem> {
        self.answer(&Method::POST, path, |request| request.form(fields))
            .await
    }

    /// The JSON answer to `body`, given to `path` to keep. It is sent once:
    /// when the answer is lost, nobody knows whether it was kept.
    pub(crate) async fn give(&self, path: &str, body: &Value) -> Result<Value, Problem> {
        self.in_time(&Method::POST, path, &|request: RequestBuilder| {
            request.json(body)
        })
        .await
    }

    /// Ask `path` once to do what `query` says.
    pub(crate) async fn tell(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, Problem> {
        self.in_time(&Method::POST, path, &|request: RequestBuilder| {
            request.query(query)
        })
        .await
    }

    /// The answer to a question, which may be asked again.
    async fn answer(
        &self,
        method: &Method,
        path: &str,
        fill: impl Fn(RequestBuilder) -> RequestBuilder + Send + Sync,
    ) -> Result<Value, Problem> {
        let mut pause = self.limits.pause;
        for _ in 1..self.limits.tries {
            let problem = match self.in_time(method, path, &fill).await {
                Ok(answer) => return Ok(answer),
                Err(problem) => problem,
            };
            let Some(wait) = self.wait_after(&problem, pause) else {
                return Err(problem);
            };
            tokio::time::sleep(wait).await;
            pause *= 2;
        }
        self.in_time(method, path, &fill).await
    }

    /// How long to wait before the next try: as long as the server asks for,
    /// else `pause`. `None` when another try is of no use, or is too far
    /// away.
    fn wait_after(&self, problem: &Problem, pause: Duration) -> Option<Duration> {
        if !problem.may_pass() {
            return None;
        }
        let wait = problem.retry_after().unwrap_or(pause);
        (wait <= self.limits.longest_pause).then_some(wait)
    }

    /// One try, within the time of the limits.
    async fn in_time(
        &self,
        method: &Method,
        path: &str,
        fill: &(impl Fn(RequestBuilder) -> RequestBuilder + Send + Sync),
    ) -> Result<Value, Problem> {
        tokio::time::timeout(self.limits.time, self.once(method, path, fill))
            .await
            .unwrap_or(Err(Problem::TooSlow(self.limits.time)))
    }

    /// One try. The key is read here, so a new key needs no restart.
    async fn once(
        &self,
        method: &Method,
        path: &str,
        fill: &(impl Fn(RequestBuilder) -> RequestBuilder + Send + Sync),
    ) -> Result<Value, Problem> {
        let key = match &self.key {
            Some(key) => Some((key, Key::read(&key.file)?)),
            None => None,
        };
        let mut url = self.base.clone();
        url.set_path(&format!("{}{path}", self.base.path().trim_end_matches('/')));
        let judge = |address| self.judge(address);
        let builder = reqwest::Client::builder();
        let client = client_at_judged(&url, builder, self.resolver.as_ref(), judge)
            .await
            .map_err(no_client)?;
        let mut request = client
            .request(method.clone(), url)
            .header(ACCEPT, self.accept);
        if let Some((of, key)) = &key {
            request = request.header(of.header.clone(), key.header(of.before)?);
        }
        let mut response = fill(request)
            .send()
            .await
            .map_err(|error| not_sent(&error))?;
        judge_status(response.status(), response.headers())?;
        if !is_json(response.headers()) {
            return Err(Problem::NotData);
        }
        let body = read_at_most(&mut response, self.limits.size + 1)
            .await
            .map_err(|_| Problem::CutOff)?;
        if body.len() > self.limits.size {
            return Err(Problem::TooLarge(self.limits.size));
        }
        let answer = serde_json::from_slice(&body).map_err(|_| Problem::BrokenData)?;
        Ok(match key {
            Some((_, key)) => key.hidden_in(answer),
            None => answer,
        })
    }

    /// Whether the client may connect to `address`: a public one over https,
    /// or a private one when the operator says so.
    fn judge(&self, address: IpAddr) -> Result<(), Problem> {
        let kind = address_kind(address);
        let allowed = match kind {
            AddressKind::Public => self.base.scheme() == "https",
            AddressKind::Private => self.private_address,
            AddressKind::NoHost | AddressKind::Metadata => false,
        };
        if allowed {
            return Ok(());
        }
        Err(Problem::Address(kind))
    }
}

fn no_client(why: NoClient<Problem>) -> Problem {
    match why {
        NoClient::Refused(problem) => problem,
        NoClient::NameNotFound | NoClient::NoAddress => Problem::NameNotFound,
        NoClient::UrlNotValid | NoClient::NotMade => Problem::NotMade,
    }
}

/// Why `error` gave no answer.
fn not_sent(error: &reqwest::Error) -> Problem {
    if let Some(why) = refused_certificate(error) {
        return Problem::Certificate(why);
    }
    if error.is_connect() {
        return Problem::NotReached;
    }
    Problem::CutOff
}

/// What TLS had against the server, when TLS stopped the request.
fn refused_certificate(error: &(dyn std::error::Error + 'static)) -> Option<Certificate> {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if let Some(found) = as_rustls_error(current) {
            return Some(certificate_problem(found));
        }
        cause = current.source();
    }
    None
}

/// `error` as a rustls error, also when an I/O error carries it: the
/// `source` of an I/O error skips the error it carries.
fn as_rustls_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a rustls::Error> {
    if let Some(found) = error.downcast_ref::<rustls::Error>() {
        return Some(found);
    }
    as_rustls_error(error.downcast_ref::<std::io::Error>()?.get_ref()?)
}

fn certificate_problem(error: &rustls::Error) -> Certificate {
    let rustls::Error::InvalidCertificate(reason) = error else {
        return Certificate::Other;
    };
    match reason {
        CertificateError::UnknownIssuer => Certificate::UnknownIssuer,
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            Certificate::OtherName
        }
        CertificateError::Expired
        | CertificateError::ExpiredContext { .. }
        | CertificateError::NotValidYet
        | CertificateError::NotValidYetContext { .. } => Certificate::Ended,
        _ => Certificate::Other,
    }
}

fn judge_status(status: StatusCode, headers: &HeaderMap) -> Result<(), Problem> {
    let code = status.as_u16();
    Err(match code {
        200..=299 => return Ok(()),
        300..=399 => Problem::Redirected,
        401 => Problem::SignInRefused,
        403 => Problem::NotAllowed,
        404 | 410 => Problem::NotThere,
        429 => Problem::TooMany(retry_after(headers, Utc::now())),
        502..=504 => Problem::NotNow {
            status: code,
            retry_after: retry_after(headers, Utc::now()),
        },
        500..=599 => Problem::ServerFailed(code),
        _ => Problem::NotTaken(code),
    })
}

/// The wait that `Retry-After` asks for at `now`, in seconds or as a date,
/// at most [`LONGEST_RETRY_AFTER`].
fn retry_after(headers: &HeaderMap, now: DateTime<Utc>) -> Option<Duration> {
    let asked = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    let wait = if let Ok(seconds) = asked.parse() {
        Duration::from_secs(seconds)
    } else {
        let until = DateTime::parse_from_rfc2822(asked).ok()?;
        // A date that is over asks for no wait.
        (until.to_utc() - now).to_std().unwrap_or_default()
    };
    Some(wait.min(LONGEST_RETRY_AFTER))
}

/// Whether the answer says that it is JSON.
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|kind| kind.trim().to_ascii_lowercase())
        .is_some_and(|kind| {
            kind == "application/json"
                || (kind.starts_with("application/") && kind.ends_with("+json"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(value: &str) -> Option<Duration> {
        let mut headers = HeaderMap::new();
        headers.insert(RETRY_AFTER, value.parse().unwrap());
        let now = DateTime::parse_from_rfc3339("2026-12-27T10:00:00Z").unwrap();
        retry_after(&headers, now.to_utc())
    }

    #[test]
    fn a_wait_is_read_as_seconds_or_as_a_date_and_is_at_most_an_hour() {
        let seconds = |count| Some(Duration::from_secs(count));
        assert_eq!(asked("7"), seconds(7));
        assert_eq!(asked("Sun, 27 Dec 2026 10:00:30 GMT"), seconds(30));
        assert_eq!(asked("Sun, 27 Dec 2026 09:00:00 GMT"), seconds(0));
        assert_eq!(asked("18446744073709551615"), seconds(3600));
        assert_eq!(asked("soon"), None);
    }

    #[test]
    fn only_an_answer_that_says_it_is_json_is_data() {
        let says = |kind: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_TYPE, kind.parse().unwrap());
            is_json(&headers)
        };
        assert!(says("application/json"));
        assert!(says("Application/JSON; charset=utf-8"));
        assert!(says("application/problem+json"));
        assert!(!says("text/html"));
        assert!(!says("application/xml"));
        assert!(!says("text/x+json"));
        assert!(!is_json(&HeaderMap::new()));
    }

    #[test]
    fn a_client_waits_for_seconds_and_not_for_minutes() {
        assert_eq!(
            Limits::default(),
            Limits {
                time: Duration::from_secs(15),
                size: 8_388_608,
                tries: 3,
                pause: Duration::from_secs(1),
                longest_pause: Duration::from_secs(10),
            }
        );
    }

    #[test]
    fn a_certificate_has_a_word_for_each_reason_a_person_can_act_on() {
        let told = |reason| certificate_problem(&rustls::Error::InvalidCertificate(reason));
        assert_eq!(told(CertificateError::Expired), Certificate::Ended);
        assert_eq!(told(CertificateError::NotValidYet), Certificate::Ended);
        assert_eq!(
            told(CertificateError::NotValidForName),
            Certificate::OtherName
        );
        assert_eq!(told(CertificateError::Revoked), Certificate::Other);
        assert_eq!(
            certificate_problem(&rustls::Error::HandshakeNotComplete),
            Certificate::Other
        );
    }
}
