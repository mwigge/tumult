//! Who a token for MCP names, as the daemon that made it says.
//!
//! The daemon is the one gate (D1): it keeps each token as a hash, with its
//! owner, its kind, its expiry and whether it is revoked. The server asks
//! `GET /api/mcp/principal` with the token of its caller, and the daemon
//! answers with the user, or 401. No token is kept here, and none goes to a
//! log or an answer.

use std::time::Duration;

use tumult_otel::logging::{err_sources, sanitize_url};

use crate::handler::{Role, User};

/// The setting that names the daemon, as for `tumult run`.
pub(crate) const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";

/// Where the daemon says who a token for MCP names.
const PRINCIPAL_PATH: &str = "/api/mcp/principal";

/// How long the daemon has to answer. A caller waits for it.
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// The setting with which the operator allows a daemon over plain HTTP that
/// is not on loopback, as on the network of a container stack.
const DAEMON_INSECURE_ENV: &str = "TUMULT_DAEMON_INSECURE";

/// The largest answer of the daemon this server reads, in bytes.
const MAX_ANSWER_BYTES: usize = 64 * 1024;

/// The daemon that checks the tokens for MCP.
pub(crate) struct DaemonUsers {
    url: String,
    client: reqwest::Client,
}

/// What the daemon says of a token.
#[derive(Debug)]
pub(crate) enum Named {
    /// The token is a token for MCP of this user, valid now.
    User(User),
    /// The token names no one: unknown, expired, revoked, of another kind,
    /// or of a user who is disabled.
    NoOne,
}

/// The answer of the daemon for a token that names a user.
#[derive(serde::Deserialize)]
struct Principal {
    user_id: String,
    username: String,
    role: String,
    environments: Vec<String>,
}

impl DaemonUsers {
    /// The daemon of `TUMULT_DAEMON_URL`, or `None` when it is not set.
    ///
    /// # Errors
    ///
    /// Returns an error when the URL is not one to send tokens to, or no
    /// HTTP client can be made. A daemon not over HTTPS must be on loopback,
    /// unless the operator sets `TUMULT_DAEMON_INSECURE=1`.
    pub(crate) fn from_env() -> std::io::Result<Option<Self>> {
        let Some(url) = std::env::var(DAEMON_URL_ENV)
            .ok()
            .filter(|url| !url.trim().is_empty())
        else {
            return Ok(None);
        };
        check_daemon_url(url.trim())?;
        Ok(Some(Self {
            url: url.trim().trim_end_matches('/').to_string(),
            client: client_of_the_daemon(ANSWER_TIME)?,
        }))
    }

    /// Who `token` names.
    ///
    /// # Errors
    ///
    /// Returns why the daemon could not say: it did not answer, or its
    /// answer is not one this server reads. The reason holds no URL and no
    /// token.
    pub(crate) async fn named(&self, token: &str) -> Result<Named, String> {
        let answer = self
            .client
            .get(format!("{}{PRINCIPAL_PATH}", self.url))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("no answer: {}", err_sources(&e.without_url())))?;
        let status = answer.status();
        if matches!(status.as_u16(), 401 | 403) {
            return Ok(Named::NoOne);
        }
        if !status.is_success() {
            return Err(format!("the daemon answered {status}"));
        }
        let body = bounded_body(answer, MAX_ANSWER_BYTES)
            .await
            .map_err(|unread| unread.to_string())?;
        let principal: Principal = serde_json::from_slice(&body)
            .map_err(|e| format!("the answer of the daemon is not read: {e}"))?;
        let Some(role) = Role::parse(&principal.role) else {
            return Ok(Named::NoOne);
        };
        Ok(Named::User(User {
            id: principal.user_id,
            name: principal.username,
            role,
            environments: principal.environments,
        }))
    }

    /// The daemon, for a log line: no credential of its URL.
    pub(crate) fn shown(&self) -> String {
        sanitize_url(&self.url)
    }
}

/// A client for requests that carry a token to the daemon, each answered
/// within `answer_time`. The token goes to the daemon and no other: no
/// proxy of the environment and no redirect.
pub(crate) fn client_of_the_daemon(answer_time: Duration) -> std::io::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(answer_time)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|e| std::io::Error::other(format!("no HTTP client: {}", err_sources(&e))))
}

/// Refuse a daemon URL that would send tokens in the clear off this host.
pub(crate) fn check_daemon_url(url: &str) -> std::io::Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{DAEMON_URL_ENV} is not a URL: {e}"),
        )
    })?;
    if parsed.scheme() == "https" {
        return Ok(());
    }
    let on_loopback = parsed.host_str().is_some_and(tumult_auth::host_is_loopback);
    let allowed = std::env::var(DAEMON_INSECURE_ENV).is_ok_and(|v| v.trim() == "1");
    if parsed.scheme() == "http" && (on_loopback || allowed) {
        return Ok(());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!(
            "{DAEMON_URL_ENV} must use https unless the daemon is on loopback; set \
             {DAEMON_INSECURE_ENV}=1 to allow plain HTTP on a private network"
        ),
    ))
}

/// Why the body of an answer of the daemon was not read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BodyUnread {
    /// It is over this many bytes.
    #[error("the answer of the daemon is over {0} bytes")]
    TooLarge(usize),
    /// The daemon stopped in the middle.
    #[error("no answer: {0}")]
    Broken(String),
}

/// The body of `answer`, refused when it is over `most` bytes.
pub(crate) async fn bounded_body(
    mut answer: reqwest::Response,
    most: usize,
) -> Result<Vec<u8>, BodyUnread> {
    let mut body = Vec::new();
    while let Some(chunk) = answer
        .chunk()
        .await
        .map_err(|e| BodyUnread::Broken(err_sources(&e.without_url()).to_string()))?
    {
        if body.len() + chunk.len() > most {
            return Err(BodyUnread::TooLarge(most));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::DaemonUsers;
    use tumult_test_utils::EnvGuard;

    fn daemon_at(env: &mut EnvGuard, url: &str) -> std::io::Result<Option<DaemonUsers>> {
        env.set("TUMULT_DAEMON_URL", url);
        DaemonUsers::from_env()
    }

    #[test]
    fn a_daemon_not_over_https_is_refused_unless_it_is_on_loopback_or_the_operator_allows_it() {
        let mut env = EnvGuard::lock();
        env.remove("TUMULT_DAEMON_INSECURE");

        let far = daemon_at(&mut env, "http://tumultd:8080").err();
        let near = daemon_at(&mut env, "http://127.0.0.1:8080").map(|d| d.is_some());
        let named = daemon_at(&mut env, "http://localhost:8080").map(|d| d.is_some());
        let secure = daemon_at(&mut env, "https://tumultd:8443").map(|d| d.is_some());
        env.set("TUMULT_DAEMON_INSECURE", "1");
        let allowed = daemon_at(&mut env, "http://tumultd:8080").map(|d| d.is_some());

        let far = far.expect("a far daemon over plain HTTP is refused");
        assert!(far.to_string().contains("TUMULT_DAEMON_INSECURE"), "{far}");
        assert!(near.unwrap() && named.unwrap() && secure.unwrap() && allowed.unwrap());
    }
}
