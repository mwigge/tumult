//! Where the facts come from, and who asks.

use std::path::PathBuf;
use std::time::Duration;

use reqwest::StatusCode;
use serde_json::Value;
use tokio::time::Instant;
use tumult_api::mcp_reads::{self, LakeState, Unread, MAX_ANSWER_BYTES};
use tumult_otel::logging::{err_sources, sanitize_url};

use super::answer::{from_the_definition, Empty};
use super::clean::{clean, clean_text};
use super::places::{checked_name, escaped};
use crate::error::ToolError;
use crate::handler::default_store_path;
use crate::server::identity::{
    bounded_body, check_daemon_url, client_of_the_daemon, BodyUnread, DAEMON_URL_ENV,
};

/// The setting with the token of the person at the terminal, as for
/// `tumult run`.
const DAEMON_TOKEN_ENV: &str = "TUMULT_DAEMON_TOKEN";

/// The setting with the address of Krönika as a browser reaches it, for the
/// link to the page of a run.
const KRONIKA_URL_ENV: &str = "TUMULT_MCP_KRONIKA_URL";

/// The header that names the client of the agent to the daemon.
const AGENT_CLIENT_HEADER: &str = "tumult-agent-client";

/// Why nothing is asked for without a daemon.
const NO_DAEMON: &str =
    "this server has no daemon, and only a daemon takes a request for a run or \
     keeps a draft. \
     Set TUMULT_DAEMON_URL. On your own machine, over stdio, tumult_run_experiment runs the \
     experiment here";

/// How long one call has for all it reads, and for the place it waits for.
pub(crate) const CALL_TIME: Duration = Duration::from_secs(30);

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
    /// Krönika as a browser reaches it, when it is known.
    pages: Option<String>,
}

impl Source {
    /// Whether a daemon is set.
    pub(crate) fn is_a_daemon(&self) -> bool {
        !matches!(self, Self::Lake)
    }

    /// The source the settings name. `on_a_terminal` is whether the server
    /// speaks over stdio, to the person who started it: only then the token
    /// of `TUMULT_DAEMON_TOKEN` is the token of the caller.
    ///
    /// # Errors
    ///
    /// Returns an error for a `TUMULT_MCP_KRONIKA_URL` that is no address
    /// to show to every caller.
    pub(crate) fn from_env(on_a_terminal: bool) -> std::io::Result<Self> {
        Self::from_settings(|name| std::env::var(name).ok(), on_a_terminal)
    }

    /// [`Self::from_env`], with the value `read` gives for each setting.
    fn from_settings(
        read: impl Fn(&str) -> Option<String>,
        on_a_terminal: bool,
    ) -> std::io::Result<Self> {
        let setting = |name: &str| {
            read(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let pages = setting(KRONIKA_URL_ENV)
            .map(|url| link_base(&url))
            .transpose()?;
        let Some(url) = setting(DAEMON_URL_ENV) else {
            return Ok(Self::Lake);
        };
        let client = check_daemon_url(&url).and_then(|()| client_of_the_daemon(CALL_TIME));
        Ok(match client {
            Ok(client) => Self::Daemon(Daemon {
                // The person at the terminal reaches the daemon at its URL.
                pages: pages.or_else(|| {
                    on_a_terminal
                        .then(|| link_base(&sanitize_url(&url)).ok())
                        .flatten()
                }),
                url: url.trim_end_matches('/').to_string(),
                client,
                terminal_token: setting(DAEMON_TOKEN_ENV).filter(|_| on_a_terminal),
            }),
            Err(error) => Self::NotADaemon(error.to_string()),
        })
    }
}

/// `url`, the start of a link that goes to every caller, with no `/` at its
/// end. The refusal does not repeat it: it may hold a login.
fn link_base(url: &str) -> std::io::Result<String> {
    let refused = |why: &str| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "{KRONIKA_URL_ENV} {why}. Every caller sees it in the link to a run: give the \
                 http or https address of Krönika alone, such as https://kronika.example.org"
            ),
        )
    };
    let parsed = reqwest::Url::parse(url).map_err(|_| refused("is not a URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(refused("is not an http or https address"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(refused("holds a user or a password"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(refused("holds a query or a fragment"));
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

/// Why a fact is not given.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The request names something wrong, or something that is not there.
    Request(String),
    /// The source did not answer.
    Source(String),
    /// The answer is over [`MAX_ANSWER_BYTES`].
    TooLarge,
    /// The time of the call is over.
    Late,
}

impl Refused {
    /// The refusal in words.
    pub(crate) fn told(self) -> String {
        match self {
            Self::Request(reason) | Self::Source(reason) => reason,
            Self::TooLarge => format!(
                "this is too large to read here: over {} MB",
                MAX_ANSWER_BYTES / 1_048_576
            ),
            Self::Late => format!(
                "no answer within {} s: the source of the facts is slow or busy. Ask for less, \
                 or try again later",
                CALL_TIME.as_secs()
            ),
        }
    }
}

impl From<Refused> for ToolError {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Request(reason) => Self::InvalidInput(reason),
            other => Self::Store(other.told()),
        }
    }
}

/// Where the facts of one call come from.
enum Origin<'a> {
    /// The local lake.
    Lake,
    /// The daemon, asked with this token: the one of the caller.
    Daemon(&'a Daemon, Option<String>),
}

/// The facts one caller may read, in one call. Every read of the call ends
/// by one deadline, [`CALL_TIME`] after the call came.
pub(crate) struct Facts<'a> {
    from: Origin<'a>,
    /// The client of the agent, as it names itself.
    client: String,
    deadline: Instant,
    /// Set once the local lake is known to be one this build reads.
    ready: tokio::sync::OnceCell<()>,
}

impl<'a> Facts<'a> {
    /// The facts of the local lake.
    pub(crate) fn of_the_lake(deadline: Instant) -> Self {
        Self::new(Origin::Lake, deadline)
    }

    /// The facts of `daemon`, asked with `token`, the one of the caller.
    pub(crate) fn of_the_daemon(
        daemon: &'a Daemon,
        token: Option<String>,
        deadline: Instant,
    ) -> Self {
        Self::new(Origin::Daemon(daemon, token), deadline)
    }

    fn new(from: Origin<'a>, deadline: Instant) -> Self {
        Self {
            from,
            client: String::new(),
            deadline,
            ready: tokio::sync::OnceCell::new(),
        }
    }

    /// Asked by the client that names itself `client`.
    pub(crate) fn through(mut self, client: String) -> Self {
        self.client = client;
        self
    }

    /// Whether a daemon answers.
    pub(crate) fn of_a_daemon(&self) -> bool {
        matches!(self.from, Origin::Daemon(..))
    }

    /// The address of the page at `path` of Krönika: whole when the server
    /// knows where a browser reaches it, else the path alone.
    pub(super) fn page(&self, path: &str) -> String {
        let pages = match &self.from {
            Origin::Daemon(daemon, _) => daemon.pages.as_deref(),
            Origin::Lake => None,
        };
        format!("{}{path}", pages.unwrap_or_default())
    }

    /// When the reads of the call end.
    pub(crate) fn deadline(&self) -> Instant {
        self.deadline
    }

    /// What it means that the source showed no `thing`, for the call that
    /// asked for `environment`. In the local lake there is none, as
    /// `in_the_lake` says. A daemon shows a user only the environments of
    /// that user, and does not tell what else there is.
    pub(super) fn shows_no(
        &self,
        thing: &str,
        environment: Option<&str>,
        in_the_lake: impl FnOnce() -> Empty,
    ) -> Empty {
        if let Some(environment) = environment {
            let environment = clean_text(environment);
            return Empty::NotKnown(format!(
                "nothing that you may see in the environment {environment} is {thing}"
            ));
        }
        match self.from {
            Origin::Lake => in_the_lake(),
            Origin::Daemon(..) => {
                Empty::NotKnown(format!("you see no environment that holds {thing}"))
            }
        }
    }

    /// The token the daemon is asked with; `None` for the local lake.
    #[cfg(test)]
    pub(crate) fn token(&self) -> Option<&str> {
        match &self.from {
            Origin::Lake => None,
            Origin::Daemon(_, token) => Some(token.as_deref().unwrap_or_default()),
        }
    }

    /// The answer to `GET` of the path `parts` with `query`, with every
    /// text cleaned.
    ///
    /// A read of the local lake cannot be stopped: when the call gives up at
    /// its deadline, the read goes on to its end on a blocking thread, and
    /// holds the lake for that long. The place of the call is free by then,
    /// so for that time more reads than places can run.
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
        let (status, body) = tokio::time::timeout_at(self.deadline, self.ask(&path))
            .await
            .map_err(|_| Refused::Late)??;
        if status.is_success() {
            return Ok(body);
        }
        Err(refusal(status, &body, &self.from))
    }

    /// The answer of the daemon to `POST` of `body` to the path `parts`, with
    /// every text cleaned. A refusal may name parts of the definition, so it
    /// is marked as text from outside.
    ///
    /// # Errors
    ///
    /// Returns [`Refused`] when there is no daemon, or it refuses.
    pub(super) async fn post(&self, parts: &[&str], body: &Value) -> Result<Value, Refused> {
        self.post_as_stored(parts, body).await.map(clean)
    }

    /// [`Self::post`], with every text of the answer as the daemon gave it:
    /// for the text of a draft, whose lines have a meaning.
    pub(super) async fn post_as_stored(
        &self,
        parts: &[&str],
        body: &Value,
    ) -> Result<Value, Refused> {
        let (status, body) = self.posted(parts, body).await?;
        self.taken(status, body)
    }

    /// [`Self::post`], or `None` when the daemon does not have what `body`
    /// names.
    pub(super) async fn post_or_missing(
        &self,
        parts: &[&str],
        body: &Value,
    ) -> Result<Option<Value>, Refused> {
        let (status, body) = self.posted(parts, body).await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        self.taken(status, body).map(clean).map(Some)
    }

    async fn posted(&self, parts: &[&str], body: &Value) -> Result<(StatusCode, Value), Refused> {
        let Origin::Daemon(daemon, token) = &self.from else {
            return Err(Refused::Request(NO_DAEMON.to_string()));
        };
        let path = path_of(parts, &[])?;
        let request = daemon.client.post(daemon.at(&path)).json(body);
        let answer = daemon.answer(token.as_deref(), &self.client, request);
        tokio::time::timeout_at(self.deadline, answer)
            .await
            .map_err(|_| Refused::Late)?
    }

    /// The answer `body` to a `POST` as it came, or its refusal.
    fn taken(&self, status: StatusCode, body: Value) -> Result<Value, Refused> {
        if status.is_success() {
            return Ok(body);
        }
        Err(match refusal(status, &body, &self.from) {
            Refused::Request(said) => Refused::Request(from_the_definition(&said)),
            other => other,
        })
    }

    /// The status and the body the source answers to `path`.
    async fn ask(&self, path: &str) -> Result<(StatusCode, Value), Refused> {
        match &self.from {
            Origin::Lake => {
                let lake = PathBuf::from(default_store_path());
                self.ready
                    .get_or_try_init(|| readable(lake.clone()))
                    .await?;
                mcp_reads::read(lake, path)
                    .await
                    .map_err(|unread| match unread {
                        Unread::TooLarge => Refused::TooLarge,
                        Unread::Failed(reason) => Refused::Source(reason),
                    })
            }
            Origin::Daemon(daemon, token) => {
                let request = daemon.client.get(daemon.at(path));
                daemon.answer(token.as_deref(), &self.client, request).await
            }
        }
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
fn refusal(status: StatusCode, body: &Value, from: &Origin<'_>) -> Refused {
    let said = || {
        body.get("error")
            .and_then(Value::as_str)
            .map_or_else(|| status.to_string(), clean_text)
    };
    let source = |words: &str| Refused::Source(words.to_string());
    match (status.as_u16(), from) {
        (401, _) => source(
            "the daemon did not take the token of the caller. Over stdio, set \
             TUMULT_DAEMON_TOKEN to a token of your own user",
        ),
        (400 | 403 | 404 | 409 | 422, _) => Refused::Request(said()),
        (503 | 429, _) => source("the source of the facts is busy; try again"),
        (_, Origin::Daemon(..)) => {
            source("the daemon could not answer; the log of the daemon says why")
        }
        (_, Origin::Lake) => source("the lake could not be read; the log of the server says why"),
    }
}

/// Whether the local lake at `lake` is one this build reads.
async fn readable(lake: PathBuf) -> Result<(), Refused> {
    if !lake.is_file() {
        return Err(Refused::Source(
            "there is no lake yet: run an experiment first, or set TUMULT_DAEMON_URL to read \
             the facts of a daemon"
                .to_string(),
        ));
    }
    let reason = match mcp_reads::state_of(lake).await {
        LakeState::Ready => return Ok(()),
        LakeState::Older(version) => format!(
            "the lake is of an older Tumult: schema {version}, and this version reads schema {}. \
             Open it once for writing with this version, such as with a run that is stored or a \
             start of tumultd. Nothing was changed",
            tumult_lake::CURRENT_SCHEMA_VERSION
        ),
        LakeState::Newer(version) => format!(
            "the lake is of a newer Tumult: schema {version}, and this version reads schema {}. \
             Read it with that version",
            tumult_lake::CURRENT_SCHEMA_VERSION
        ),
        LakeState::Held => "another process holds the lake and lets no one read it. Set \
             TUMULT_DAEMON_URL when it is a running tumultd, or try again"
            .to_string(),
        LakeState::Broken => {
            "the lake could not be read; the log of the server says why".to_string()
        }
    };
    Err(Refused::Source(reason))
}

impl Daemon {
    /// The address of `path` on the daemon.
    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }

    /// The answer of the daemon to `request`, asked with `token` by the
    /// client that names itself `client`.
    async fn answer(
        &self,
        token: Option<&str>,
        client: &str,
        mut request: reqwest::RequestBuilder,
    ) -> Result<(StatusCode, Value), Refused> {
        let failed = |reason: String| {
            tracing::warn!(
                name: "mcp.facts.daemon_failed",
                { server.address = %sanitize_url(&self.url), error.message = %reason },
                "the daemon gave no facts"
            );
            Refused::Source("the daemon gave no answer; try again later".to_string())
        };
        // Always there: it tells the daemon that an agent asks. A name that
        // no header can hold is left out.
        let client = reqwest::header::HeaderValue::from_bytes(client.as_bytes())
            .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static(""));
        request = request.header(AGENT_CLIENT_HEADER, client);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let answer = request
            .send()
            .await
            .map_err(|e| failed(err_sources(&e.without_url()).to_string()))?;
        let status = answer.status();
        let body = bounded_body(answer, MAX_ANSWER_BYTES)
            .await
            .map_err(|unread| match unread {
                BodyUnread::TooLarge(_) => Refused::TooLarge,
                broken @ BodyUnread::Broken(_) => failed(broken.to_string()),
            })?;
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
        let told =
            |status: u16| refusal(StatusCode::from_u16(status).unwrap(), &body, &Origin::Lake);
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
        env.remove("TUMULT_DAEMON_INSECURE");
        let beside = |url: &'static str, on_a_terminal| {
            let settings = [
                (DAEMON_TOKEN_ENV, "kro_of_the_server"),
                (DAEMON_URL_ENV, url),
            ];
            of_settings(&settings, on_a_terminal).expect("no link is set")
        };
        assert!(matches!(beside("", true), Source::Lake));
        let in_the_clear = beside("http://tumultd:4318", true);
        assert!(matches!(in_the_clear, Source::NotADaemon(_)));
        let kept = |on_a_terminal| match beside(" http://127.0.0.1:4318/ ", on_a_terminal) {
            Source::Daemon(daemon) => (daemon.url, daemon.terminal_token),
            _ => panic!("a daemon on loopback is one"),
        };
        let url = "http://127.0.0.1:4318".to_string();
        assert_eq!(kept(true), (url.clone(), Some("kro_of_the_server".into())));
        assert_eq!(kept(false), (url, None));
    }

    /// The source of a server with `settings` and no other.
    fn of_settings(settings: &[(&str, &str)], on_a_terminal: bool) -> std::io::Result<Source> {
        let read = |name: &str| {
            let found = settings.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| (*value).to_string())
        };
        Source::from_settings(read, on_a_terminal)
    }

    /// Every caller sees the address in the link to a run.
    #[test]
    fn a_link_starts_with_an_address_and_no_login() {
        for (url, base) in [
            (
                "https://kronika.example.org/",
                "https://kronika.example.org",
            ),
            ("http://127.0.0.1:4318", "http://127.0.0.1:4318"),
            (
                "https://example.org/kronika/",
                "https://example.org/kronika",
            ),
        ] {
            assert_eq!(link_base(url).unwrap(), base);
        }
        for url in [
            "https://ops:s3cret@kronika.example.org",
            "https://s3cret@kronika.example.org",
            "https://:s3cret@kronika.example.org",
            "https://kronika.example.org/?token=s3cret",
            "https://kronika.example.org/#s3cret",
            "javascript:s3cret",
            "ftp://s3cret.example.org",
            "s3cret.example.org",
        ] {
            let said = link_base(url).expect_err(url).to_string();
            assert!(said.starts_with(KRONIKA_URL_ENV), "{url}: {said}");
            assert!(!said.contains("s3cret"), "{url}: {said}");
        }
    }

    #[test]
    fn a_page_links_the_daemon_only_for_the_person_at_the_terminal() {
        let daemon = (DAEMON_URL_ENV, "https://ops:s3cret@daemon.example.org:4318");
        let pages = |link, on_a_terminal| match of_settings(
            &[daemon, (KRONIKA_URL_ENV, link)],
            on_a_terminal,
        ) {
            Ok(Source::Daemon(daemon)) => daemon.pages,
            _ => panic!("a daemon over https is one"),
        };
        assert_eq!(pages("", false), None);
        let shown = pages("", true);
        assert_eq!(shown.as_deref(), Some("https://daemon.example.org:4318"));
        for on_a_terminal in [false, true] {
            let shown = pages("https://kronika.example.org/", on_a_terminal);
            assert_eq!(shown.as_deref(), Some("https://kronika.example.org"));
        }
        // Without a daemon the setting is refused too.
        let link = (KRONIKA_URL_ENV, "https://ops:s3cret@kronika.example.org");
        assert!(of_settings(&[daemon, link], false).is_err());
        assert!(of_settings(&[link], false).is_err());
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
            client: client_of_the_daemon(CALL_TIME).unwrap(),
            terminal_token: None,
            pages: None,
        };
        let facts = Facts::of_the_daemon(&daemon, None, Instant::now() + CALL_TIME);

        let refused = facts.get(&["dr"], &[]).await;
        let garbled = facts.get(&["risks"], &[]).await;

        for (answer, said) in [
            (refused, "the daemon could not answer"),
            (garbled, "the daemon gave no answer"),
        ] {
            assert!(
                matches!(&answer, Err(Refused::Source(told)) if told.starts_with(said)),
                "{answer:?}"
            );
        }
    }

    #[test]
    fn what_is_too_large_and_what_is_late_are_told_apart() {
        assert!(Refused::TooLarge.told().contains("over 16 MB"));
        assert!(Refused::Late.told().contains("within 30 s"));
    }

    /// A source that takes the question and never answers.
    #[tokio::test]
    async fn a_read_that_has_no_answer_by_the_deadline_is_late() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let daemon = Daemon {
            url: format!("http://{}", silent.local_addr().unwrap()),
            client: client_of_the_daemon(CALL_TIME).unwrap(),
            terminal_token: None,
            pages: None,
        };
        let deadline = Instant::now() + Duration::from_millis(100);
        let facts = Facts::of_the_daemon(&daemon, None, deadline);

        assert_eq!(facts.deadline(), deadline);
        assert_eq!(facts.get(&["risks"], &[]).await, Err(Refused::Late));
        // The next read of the call has no time of its own.
        assert_eq!(facts.get(&["dr"], &[]).await, Err(Refused::Late));
    }
}
