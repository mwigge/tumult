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
const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";

/// Where the daemon says who a token for MCP names.
const PRINCIPAL_PATH: &str = "/api/mcp/principal";

/// How long the daemon has to answer. A caller waits for it.
const ANSWER_TIME: Duration = Duration::from_secs(5);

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
    /// Returns an error when no HTTP client can be made.
    pub(crate) fn from_env() -> std::io::Result<Option<Self>> {
        let Some(url) = std::env::var(DAEMON_URL_ENV)
            .ok()
            .filter(|url| !url.trim().is_empty())
        else {
            return Ok(None);
        };
        let client = reqwest::Client::builder()
            .timeout(ANSWER_TIME)
            .build()
            .map_err(|e| std::io::Error::other(format!("no HTTP client: {}", err_sources(&e))))?;
        Ok(Some(Self {
            url: url.trim().trim_end_matches('/').to_string(),
            client,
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
        let principal: Principal = answer.json().await.map_err(|e| {
            format!(
                "the answer of the daemon is not read: {}",
                err_sources(&e.without_url())
            )
        })?;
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
