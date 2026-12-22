//! Where the facts come from, and who asks.

use std::time::Duration;

use reqwest::StatusCode;
use serde_json::Value;
use tumult_otel::logging::{err_sources, sanitize_url};

use super::clean::{clean, clean_text};
use super::places::{checked_name, escaped};
use crate::error::ToolError;
use crate::handler::{default_store_path, Role};
use crate::server::identity::{
    bounded_body, check_daemon_url, client_of_the_daemon, DAEMON_URL_ENV,
};

/// The setting with the token of the person at the terminal, as for
/// `tumult run`.
const DAEMON_TOKEN_ENV: &str = "TUMULT_DAEMON_TOKEN";

/// How long the daemon has for one read.
const ANSWER_TIME: Duration = Duration::from_secs(30);

/// Where the facts of a server come from. It is set once, at the start.
pub(crate) enum Source {
    /// The local lake.
    Lake,
    /// The daemon of `TUMULT_DAEMON_URL`.
    Daemon(Daemon),
    /// `TUMULT_DAEMON_URL` is not one to send a token to. The reason.
    NotADaemon(String),
}

/// The daemon that answers the reads. It holds a token, so it has no
/// `Debug`.
pub(crate) struct Daemon {
    url: String,
    client: reqwest::Client,
    /// The token of the person at the terminal; never sent for a caller
    /// over HTTP.
    pub(crate) terminal_token: Option<String>,
}

impl Source {
    /// The source the settings name. `on_a_terminal` is whether the server
    /// speaks over stdio, to the person who started it: only then the token
    /// of `TUMULT_DAEMON_TOKEN` is the token of the caller.
    pub(crate) fn from_env(on_a_terminal: bool) -> Self {
        let setting = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let Some(url) = setting(DAEMON_URL_ENV) else {
            return Self::Lake;
        };
        let client = check_daemon_url(&url).and_then(|()| client_of_the_daemon(ANSWER_TIME));
        match client {
            Ok(client) => Self::Daemon(Daemon {
                url: url.trim_end_matches('/').to_string(),
                client,
                terminal_token: setting(DAEMON_TOKEN_ENV).filter(|_| on_a_terminal),
            }),
            Err(error) => Self::NotADaemon(error.to_string()),
        }
    }
}

/// Why a fact is not given.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The request names something wrong, or something that is not there.
    Request(String),
    /// The source did not answer.
    Source(String),
}

impl From<Refused> for ToolError {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Request(reason) => Self::InvalidInput(reason),
            Refused::Source(reason) => Self::Store(reason),
        }
    }
}

/// The facts one caller may read.
pub(crate) enum Facts<'a> {
    /// Of the local lake, for a caller with this role.
    Lake(Role),
    /// Of the daemon, asked with the token of the caller.
    Daemon(&'a Daemon, Option<String>),
}

impl Facts<'_> {
    /// The answer to `GET` of the path `parts` with `query`, with every
    /// text cleaned.
    ///
    /// # Errors
    ///
    /// Returns [`Refused`] when a part is no name, or there is no answer.
    pub(super) async fn get(
        &self,
        parts: &[&str],
        query: &[(&str, Option<&str>)],
    ) -> Result<Value, Refused> {
        self.get_as_stored(parts, query).await.map(clean)
    }

    /// [`Self::get`], with every text as it is stored: for a digest, never
    /// for an answer.
    pub(super) async fn get_as_stored(
        &self,
        parts: &[&str],
        query: &[(&str, Option<&str>)],
    ) -> Result<Value, Refused> {
        let path = path_of(parts, query)?;
        let (status, body) = match self {
            Self::Lake(role) => of_the_lake(*role, &path).await?,
            Self::Daemon(daemon, token) => daemon.answer(token.as_deref(), &path).await?,
        };
        if status.is_success() {
            return Ok(body);
        }
        Err(refusal(status, &body))
    }
}

/// The path and query of a request for `parts` and `query`, each value
/// escaped.
fn path_of(parts: &[&str], query: &[(&str, Option<&str>)]) -> Result<String, Refused> {
    let mut path = "/api".to_string();
    for part in parts {
        path.push('/');
        path.push_str(&escaped(checked_name(part).map_err(Refused::Request)?));
    }
    let query: Vec<String> = query
        .iter()
        .filter_map(|(name, value)| Some(format!("{name}={}", escaped((*value)?))))
        .collect();
    if !query.is_empty() {
        path.push('?');
        path.push_str(&query.join("&"));
    }
    Ok(path)
}

/// What the refusal `status` with `body` says to the caller. A fault of the
/// source is told in words of this server: the body may name what the
/// caller should not see.
fn refusal(status: StatusCode, body: &Value) -> Refused {
    let said = || {
        body.get("error")
            .and_then(Value::as_str)
            .map_or_else(|| status.to_string(), clean_text)
    };
    match status.as_u16() {
        401 => Refused::Source(
            "the daemon did not take the token of the caller. Over stdio, set \
             TUMULT_DAEMON_TOKEN to a token of your own user"
                .to_string(),
        ),
        400 | 403 | 404 | 409 | 422 => Refused::Request(said()),
        503 | 429 => Refused::Source("the source of the facts is busy; try again".to_string()),
        _ => Refused::Source(
            "the lake could not be read. The log of the server says why. When a running \
             tumultd holds the lake, set TUMULT_DAEMON_URL"
                .to_string(),
        ),
    }
}

/// The answer of the local lake to `path`, for a caller with `role`.
async fn of_the_lake(role: Role, path: &str) -> Result<(StatusCode, Value), Refused> {
    let lake = std::path::PathBuf::from(default_store_path());
    if !lake.is_file() {
        return Err(Refused::Source(
            "there is no lake yet: run an experiment first, or set TUMULT_DAEMON_URL to read \
             the facts of a daemon"
                .to_string(),
        ));
    }
    tumult_api::mcp_reads::read(lake, role, path)
        .await
        .map_err(Refused::Source)
}

impl Daemon {
    /// The answer of the daemon to `path`, asked with `token`.
    async fn answer(
        &self,
        token: Option<&str>,
        path: &str,
    ) -> Result<(StatusCode, Value), Refused> {
        let failed = |reason: String| {
            tracing::warn!(
                name: "mcp.facts.daemon_failed",
                { server.address = %sanitize_url(&self.url), error.message = %reason },
                "the daemon gave no facts"
            );
            Refused::Source("the daemon gave no answer; try again later".to_string())
        };
        let mut request = self.client.get(format!("{}{path}", self.url));
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let answer = request
            .send()
            .await
            .map_err(|e| failed(err_sources(&e.without_url()).to_string()))?;
        let status = answer.status();
        let body = bounded_body(answer, tumult_api::mcp_reads::MAX_ANSWER_BYTES)
            .await
            .map_err(failed)?;
        // A refusal of something in front of the daemon may be no JSON.
        let body = match serde_json::from_slice(&body) {
            Ok(body) => body,
            Err(_) if !status.is_success() => Value::Null,
            Err(e) => return Err(failed(format!("the answer is no JSON: {e}"))),
        };
        Ok((status, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tumult_test_utils::EnvGuard;

    #[test]
    fn a_value_of_a_caller_stays_one_part_of_the_path_or_the_query() {
        let path = path_of(
            &["slos", "a/../users?x=1", "runs"],
            &[("limit", Some("1&env=prod")), ("env", None)],
        );
        assert_eq!(
            path,
            Ok("/api/slos/a%2F..%2Fusers%3Fx%3D1/runs?limit=1%26env%3Dprod".to_string())
        );
        assert_eq!(
            path_of(&["dr"], &[("env", None)]),
            Ok("/api/dr".to_string())
        );
        assert!(path_of(&["experiments", ".."], &[]).is_err());
    }

    #[test]
    fn a_fault_of_the_source_is_told_without_its_words() {
        let body = json!({ "error": "at /srv/lake.duckdb\u{202E}" });
        let told = |status: u16| refusal(StatusCode::from_u16(status).unwrap(), &body);
        for status in [401, 500, 503, 302] {
            assert!(
                matches!(told(status), Refused::Source(said) if !said.contains("/srv")),
                "{status}"
            );
        }
        for status in [400, 403, 404, 409, 422] {
            assert_eq!(
                told(status),
                Refused::Request("at /srv/lake.duckdb".into()),
                "{status}"
            );
        }
        assert!(matches!(told(401), Refused::Source(said) if said.contains("token")));
        assert!(matches!(told(429), Refused::Source(said) if said.contains("busy")));
    }

    #[test]
    fn the_token_of_the_server_is_kept_only_for_the_person_at_the_terminal() {
        let mut env = EnvGuard::lock();
        env.remove("TUMULT_DAEMON_INSECURE")
            .set(DAEMON_TOKEN_ENV, "kro_of_the_server");

        env.remove(DAEMON_URL_ENV);
        assert!(matches!(Source::from_env(true), Source::Lake));
        env.set(DAEMON_URL_ENV, "http://tumultd:4318");
        assert!(matches!(Source::from_env(true), Source::NotADaemon(_)));
        env.set(DAEMON_URL_ENV, " http://127.0.0.1:4318/ ");
        let kept = |on_a_terminal| match Source::from_env(on_a_terminal) {
            Source::Daemon(daemon) => (daemon.url, daemon.terminal_token),
            _ => panic!("a daemon on loopback is one"),
        };
        let url = "http://127.0.0.1:4318".to_string();
        assert_eq!(kept(true), (url.clone(), Some("kro_of_the_server".into())));
        assert_eq!(kept(false), (url, None));
    }

    #[tokio::test]
    async fn what_stands_in_front_of_the_daemon_may_refuse_without_json() {
        let page = |status: u16| {
            let status = axum::http::StatusCode::from_u16(status).unwrap();
            axum::routing::get(move || async move { (status, "<h1>no JSON</h1>") })
        };
        let app = axum::Router::new()
            .route("/api/dr", page(502))
            .route("/api/risks", page(200));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let daemon = Daemon {
            url,
            client: client_of_the_daemon(ANSWER_TIME).unwrap(),
            terminal_token: None,
        };
        let facts = Facts::Daemon(&daemon, None);

        let refused = facts.get(&["dr"], &[]).await;
        let garbled = facts.get(&["risks"], &[]).await;

        for (answer, said) in [
            (refused, "the lake could not be read"),
            (garbled, "the daemon gave no answer"),
        ] {
            assert!(
                matches!(&answer, Err(Refused::Source(told)) if told.starts_with(said)),
                "{answer:?}"
            );
        }
    }
}
