//! The Streamable HTTP transport of the MCP server.
//!
//! The SDK serves the MCP endpoint, behind three checks of this module, in
//! this order:
//!
//! 1. The host check. A request must call the server by a name the server
//!    knows, or it gets 403. A web page can point its own name at the address
//!    of the server; the `Host` header still carries that name.
//! 2. The origin check. A request with an `Origin` header must name an
//!    allowed origin, or it gets 403. This keeps a web page in a browser from
//!    calling the server, through DNS rebinding or a cross-site request. A
//!    request without the header does not come from such a page; the token
//!    check decides.
//! 3. The token check, when tokens are configured. A request without a
//!    valid `Authorization: Bearer` token gets 401, with the same answer
//!    for a token that is unknown, expired, revoked or of another kind. A
//!    token for MCP names its user: the daemon says who it is. An old
//!    shared token of the auth config file has its role. The caller goes
//!    on the request, for the handler.
//!    Each request with a token for MCP asks the daemon who it names; no
//!    answer is kept, so a revoked token stops at once. The question takes
//!    one of two lanes into a shared pool:
//!    - A token the daemon accepted in the last 10 minutes (a known token)
//!      is kept with the user it named. That user takes their limits (step
//!      4) before the question, so a request over them asks nothing. The
//!      questions of one user hold at most a quarter of the pool; one more
//!      waits.
//!    - Any other token is bounded by its source (see [`super::sources`]),
//!      and such tokens hold at most half of the pool, so the callers who
//!      are already in keep the other half.
//!
//!    A request waits up to 2 seconds for its places, then gets 503 (or 429
//!    for the bound of its source). The hash of a token that names no one
//!    is kept for 30 seconds, so the same token costs no new question.
//! 4. The limits of the caller: a rate, and a bound on the requests it has
//!    open at once. A request over the rate gets 429 with `Retry-After`. A
//!    request over the bound waits up to 2 seconds for a place, then gets
//!    429 with `Retry-After`.
//!
//! A request that would open a session over the bounds of
//! [`super::sessions`] gets 429, or 503 when the server is full.
//!
//! A request refused with 401, 429 or 503 writes the log line
//! `mcp.http.refused`, with no token, at most once a second.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{
        header::{AUTHORIZATION, ORIGIN, RETRY_AFTER, WWW_AUTHENTICATE},
        HeaderMap, HeaderValue, StatusCode,
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get_service,
    Json, Router,
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};

use tokio_stream::StreamExt;

use super::hashes::Hashes;
use super::hosts::{AllowedHosts, ALLOWED_HOSTS_ENV};
use super::identity::{DaemonUsers, Named};
use super::lanes::{PerKey, Slot};
use super::sessions::{of_caller, Full, Sessions, IDLE_SESSION};
use super::sources::{Held, Sources};
use crate::handler::{
    bearer_token, AtOnce, Caller, Held as Open, McpAuth, RateLimiter, TumultHandler,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The setting that names more origins a browser page may call from.
const ALLOWED_ORIGINS_ENV: &str = "TUMULT_MCP_ALLOWED_ORIGINS";

/// The path of the Streamable HTTP endpoint.
const MCP_PATH: &str = "/mcp";
/// The longest request body the server reads.
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// The code of a refusal in front of the endpoint, where there is no request
/// id to answer yet.
const REFUSED: i32 = -32015;

/// The origins named in the setting: a comma-separated list of full origins,
/// such as `https://mcp.example.org`. A trailing `/` is dropped, because a
/// browser sends an origin without one.
fn named_origins(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|origin| origin.trim().trim_end_matches('/'))
        .filter(|origin| !origin.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Serve MCP over Streamable HTTP on `listener` until it fails.
/// Every request passes the `gate` first.
pub(super) async fn serve_http(
    listener: tokio::net::TcpListener,
    handler: Arc<TumultHandler>,
    gate: Gate,
) -> std::io::Result<()> {
    let app = router(handler, gate).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).await
}

/// The Streamable HTTP route, the one MCP transport over HTTP. The older
/// HTTP with SSE transport is not served: its paths get the plain 404 of any
/// unknown path.
fn router(handler: Arc<TumultHandler>, gate: Gate) -> Router {
    let mcp = mcp_service(handler);
    let endpoint = get_service(mcp.clone())
        .post_service(mcp.clone())
        .delete_service(mcp)
        .route_layer(middleware::from_fn_with_state(gate, checked));
    Router::new().route(MCP_PATH, endpoint)
}

/// The endpoint of the SDK. Every session and every request without one is
/// served by the one `handler`.
pub(super) fn mcp_service(
    handler: Arc<TumultHandler>,
) -> StreamableHttpService<Arc<TumultHandler>, Sessions> {
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = Some(IDLE_SESSION);
    // No event without data at the start of a stream: the clients of the
    // revisions before 2025-11-25 read every event as a message.
    sessions.session_config.sse_retry = None;
    let config = StreamableHttpServerConfig::default()
        .with_sse_retry(None)
        .with_max_request_body_bytes(MAX_BODY_BYTES)
        // The gate in front checks the host, for both revisions.
        .disable_allowed_hosts();
    let sessions = Arc::new(Sessions::new(sessions));
    StreamableHttpService::new(move || Ok(handler.clone()), sessions, config)
}

/// The one answer to a token that names no one: unknown, expired,
/// revoked, or of another kind. It says nothing of which.
const NAMES_NO_ONE: &str = "This token is not valid here. It may have ended, or it may be a \
     token for the API: beside a Tumult daemon this server takes only a token for MCP. How to make \
     one: https://tumult.rs/guides/mcp-guide.html";

/// The answer to a request with no token.
const NO_TOKEN: &str = "This server needs a token to know who you are. Make a token for MCP and \
     send it as the header Authorization: Bearer <token>. In the demo: make mcp-token. How to make \
     one elsewhere: https://tumult.rs/guides/mcp-guide.html";

/// How long a caller waits when the daemon could not check its token.
const DAEMON_RETRY_SECS: u64 = 5;

/// How long a caller waits before it asks for one more session again.
const SESSION_RETRY_SECS: u64 = 60;

/// The setting that bounds the questions to the daemon at once.
const LOOKUPS_AT_ONCE_ENV: &str = "TUMULT_MCP_LOOKUPS_AT_ONCE";

/// The questions to the daemon at once when the setting is not given.
const LOOKUPS_AT_ONCE: usize = 32;

/// How long a request waits for a place in the pool of questions.
const LOOKUP_WAIT: Duration = Duration::from_secs(2);

/// How long a request waits for a place among the requests its caller
/// has open.
const CALL_WAIT: Duration = Duration::from_secs(2);

/// The places a question to the daemon holds until it ends.
struct Places {
    _user: Option<Slot>,
    _source: Option<OwnedSemaphorePermit>,
    _new: Option<OwnedSemaphorePermit>,
    _pool: OwnedSemaphorePermit,
}

/// A place of `places`, waited for until `deadline`.
async fn wait_for(
    places: &Arc<Semaphore>,
    deadline: tokio::time::Instant,
) -> Option<OwnedSemaphorePermit> {
    tokio::time::timeout_at(deadline, Arc::clone(places).acquire_owned())
        .await
        .ok()?
        .ok()
}

/// One kind of log line, written at most once a second; the next line
/// counts the lines left out, so a flood of requests writes no flood of
/// lines.
#[derive(Default)]
struct OnceASecond {
    state: Mutex<(Option<Instant>, u64)>,
}

impl OnceASecond {
    /// Whether a line at `now` is written: the count of lines left out
    /// before it, or `None` when it is left out.
    fn pass_at(&self, now: Instant) -> Option<u64> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (last, suppressed) = &mut *state;
        if last.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(1)) {
            *suppressed += 1;
            return None;
        }
        let left_out = *suppressed;
        *last = Some(now);
        *suppressed = 0;
        Some(left_out)
    }
}

/// The log line of a refused request, at most once a second.
#[derive(Default)]
struct Refusals {
    lines: OnceASecond,
}

impl Refusals {
    fn note(&self, status: StatusCode) {
        self.note_at(status, Instant::now());
    }

    /// Note a refusal at `now`. Gives the count of lines left out before
    /// it when it writes the line, `None` when it leaves it out.
    fn note_at(&self, status: StatusCode, now: Instant) -> Option<u64> {
        let left_out = self.lines.pass_at(now)?;
        tracing::warn!(
            name: "mcp.http.refused",
            { http.response.status_code = status.as_u16(), suppressed = left_out },
            "request refused at the gate"
        );
        Some(left_out)
    }
}

/// A Host header as a log line shows it: no control or blank character,
/// and at most 64 characters.
fn shown_host(host: &str) -> String {
    host.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(64)
        .collect()
}

/// The questions to the daemon at once, from the setting.
fn lookups_at_once() -> usize {
    lookups_from(std::env::var(LOOKUPS_AT_ONCE_ENV).ok().as_deref())
}

/// The questions to the daemon at once for the setting `value`: a number
/// over 0, or [`LOOKUPS_AT_ONCE`].
fn lookups_from(value: Option<&str>) -> usize {
    super::settings::bound_from(value, LOOKUPS_AT_ONCE)
}

/// Who may call: the old shared tokens and the daemon that checks the
/// tokens for MCP. A server with neither is open.
pub(super) struct Callers {
    pub(super) shared: McpAuth,
    pub(super) daemon: Option<DaemonUsers>,
}

impl Callers {
    /// Whether a request must carry a token.
    pub(super) fn required(&self) -> bool {
        self.shared.is_configured() || self.daemon.is_some()
    }
}

/// What a request must show before it reaches the endpoint.
#[derive(Clone)]
pub(super) struct Gate {
    allowed_hosts: AllowedHosts,
    allowed_origins: Arc<[String]>,
    callers: Arc<Callers>,
    rate: Arc<RateLimiter>,
    at_once: Arc<AtOnce>,
    /// The pool of questions to the daemon.
    lookups: Arc<Semaphore>,
    /// The part of the pool that tokens not known yet may hold.
    new_lookups: Arc<Semaphore>,
    sources: Arc<Sources>,
    /// The places of the questions of each known user: a quarter of the
    /// pool.
    per_user: Arc<PerKey>,
    known: Arc<Hashes>,
    no_one: Arc<Hashes>,
    full_lines: Arc<OnceASecond>,
    refusals: Arc<Refusals>,
    unreachable_lines: Arc<OnceASecond>,
    host_lines: Arc<OnceASecond>,
}

async fn checked(State(gate): State<Gate>, request: Request, next: Next) -> Response {
    if let Err(refusal) = gate.check(&request) {
        return refusal;
    }
    match gate.admitted(request, next).await {
        Ok(response) => response,
        Err(refusal) => {
            gate.refusals.note(refusal.status());
            refusal
        }
    }
}

/// The bucket and the slots of a caller. A user has their own, so do the
/// callers that share one token.
fn limit_key(caller: &Caller) -> String {
    match caller {
        Caller::User(user) => format!("user {}", user.id),
        Caller::Shared(role) | Caller::Terminal(role) => format!("shared {}", role.as_str()),
        Caller::Open => "open".to_string(),
    }
}

impl Gate {
    /// The answer to a request that passed the host and origin checks: the
    /// caller, its limits, then the endpoint; or the refusal.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    async fn admitted(&self, mut request: Request, next: Next) -> Result<Response, Response> {
        // The peer address of the connection, never a header a caller sets.
        let source = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |info| info.0.ip());
        // A GET holds a stream open while the client listens: only the
        // requests that carry a message count.
        let message = request.method() == axum::http::Method::POST;
        let (caller, taken) = self.caller(request.headers(), source, message).await?;
        let key = limit_key(&caller);
        let held = match taken {
            Some(held) => held,
            None => self.limits(&key, message).await?,
        };
        // The place comes back when both the tool and the answer have ended.
        // The tool runs on when its caller hangs up: the SDK keeps the
        // extensions of a request with its handler, and drops them with it.
        // A stream ends after the headers do.
        let held = Arc::new(held);
        request.extensions_mut().insert(Arc::clone(&held));
        request.extensions_mut().insert(caller);
        let response = of_caller(key, next.run(request))
            .await
            .map_err(no_session)?;
        if response.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return Err(too_large());
        }
        let (parts, body) = response.into_parts();
        let body = body.into_data_stream().map(move |chunk| {
            let _open = &held;
            chunk
        });
        Ok(Response::from_parts(
            parts,
            axum::body::Body::from_stream(body),
        ))
    }

    /// The gate of a server that binds `host`. A browser page may call from
    /// `origins` and from those the operator names in the setting. A
    /// request must carry a token when `callers` asks for one.
    ///
    /// # Errors
    ///
    /// Returns an error for a setting that is not valid.
    pub(super) fn new(
        host: &str,
        mut origins: Vec<String>,
        callers: Callers,
    ) -> std::io::Result<Self> {
        let setting = |name| std::env::var_os(name).unwrap_or_default();
        origins.extend(named_origins(
            &setting(ALLOWED_ORIGINS_ENV).to_string_lossy(),
        ));
        let named = setting(ALLOWED_HOSTS_ENV);
        let pool = lookups_at_once();
        let sources = Sources::from_env();
        if sources.failed_bound_is_off() {
            tracing::warn!(
                name: "mcp.http.bad_token_bound_off",
                "the bound of tokens that name no one per address is off; the proxy in front \
                 bounds them"
            );
        }
        Ok(Self {
            allowed_hosts: AllowedHosts::new(host, &origins, &named.to_string_lossy())?,
            allowed_origins: origins.into(),
            callers: Arc::new(callers),
            rate: Arc::new(RateLimiter::from_env()),
            at_once: Arc::new(AtOnce::from_env()),
            lookups: Arc::new(Semaphore::new(pool)),
            new_lookups: Arc::new(Semaphore::new((pool / 2).max(1))),
            sources: Arc::new(sources),
            per_user: Arc::new(PerKey::new((pool / 4).max(1))),
            known: Arc::new(Hashes::known()),
            no_one: Arc::new(Hashes::no_one()),
            full_lines: Arc::default(),
            refusals: Arc::default(),
            unreachable_lines: Arc::default(),
            host_lines: Arc::default(),
        })
    }

    /// The limits of the caller with the key `key`: a place in its rate,
    /// and, for a request with a `message`, one of the requests it may have
    /// open, waited for up to [`CALL_WAIT`].
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    async fn limits(&self, key: &str, message: bool) -> Result<Option<Open>, Response> {
        if !self.rate.check(key) {
            return Err(too_many(self.rate.retry_after_secs()));
        }
        if !message {
            return Ok(None);
        }
        let deadline = tokio::time::Instant::now() + CALL_WAIT;
        let held = self.at_once.take(key, deadline).await;
        held.map(Some).ok_or_else(|| too_many(1))
    }

    /// Who sends `headers`, or the refusal of a request that does not show
    /// it. With the caller come its limits when they were taken before the
    /// daemon was asked. No token goes to the log or into the refusal.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    async fn caller(
        &self,
        headers: &HeaderMap,
        source: IpAddr,
        message: bool,
    ) -> Result<(Caller, Option<Option<Open>>), Response> {
        if !self.callers.required() {
            return Ok((Caller::Open, None));
        }
        if headers.get(AUTHORIZATION).is_none() {
            return Err(challenge());
        }
        let token = bearer_token(headers).map_err(unauthorized)?;
        if let (Some(daemon), true) = (&self.callers.daemon, token.starts_with("kro_")) {
            let hash = tumult_auth::sha256_hex(&token);
            if self.no_one.knows(&hash) {
                return Err(unauthorized(NAMES_NO_ONE));
            }
            // A known token takes the limits of its user first: a request
            // over them asks the daemon nothing.
            let (early, places) = if let Some(user_id) = self.known.user_of(&hash) {
                let limits = self.limits(&format!("user {user_id}"), message).await?;
                let deadline = tokio::time::Instant::now() + LOOKUP_WAIT;
                let places = self.known_lane(&user_id, deadline).await?;
                (Some((user_id, limits)), places)
            } else {
                let deadline = tokio::time::Instant::now() + LOOKUP_WAIT;
                (None, self.new_lane(source, deadline).await?)
            };
            let named = daemon.named(&token).await;
            drop(places);
            return match named {
                Ok(Named::User(user)) => {
                    self.known.keep(hash, &user.id);
                    // The daemon named another user than it did before: the
                    // places of the one before go back, and the request takes
                    // the limits of this one, as a token not known yet does.
                    let limits = early
                        .filter(|(before, _)| *before == user.id)
                        .map(|(_, limits)| limits);
                    Ok((Caller::User(user), limits))
                }
                Ok(Named::NoOne) => {
                    self.known.forget(&hash);
                    // A token that was known counts against no address: a
                    // revoke does not hold back others behind the same one.
                    if early.is_none() {
                        self.sources.failed_at(source, Instant::now());
                    }
                    self.no_one.keep(hash, "");
                    Err(unauthorized(NAMES_NO_ONE))
                }
                Err(reason) => {
                    if let Some(left_out) = self.unreachable_lines.pass_at(Instant::now()) {
                        tracing::warn!(
                            name: "mcp.http.daemon_unreachable",
                            {
                                server.address = daemon.shown().as_str(),
                                error.message = reason.as_str(),
                                suppressed = left_out
                            },
                            "the daemon could not say who a token names"
                        );
                    }
                    Err(daemon_unavailable())
                }
            };
        }
        match self
            .callers
            .shared
            .authenticate(Some(&format!("Bearer {token}")))
        {
            Ok(Some(role)) => Ok((Caller::Shared(role), None)),
            _ => Err(unauthorized(NAMES_NO_ONE)),
        }
    }

    /// The places of a question about a token the daemon accepted before
    /// for the user `user_id`: one of the user, then one of the pool, each
    /// waited for until `deadline`. Skips every bound of the source.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    async fn known_lane(
        &self,
        user_id: &str,
        deadline: tokio::time::Instant,
    ) -> Result<Places, Response> {
        let user = self
            .per_user
            .take(user_id, deadline)
            .await
            .ok_or_else(daemon_unavailable)?;
        let pool = wait_for(&self.lookups, deadline)
            .await
            .ok_or_else(daemon_unavailable)?;
        Ok(Places {
            _user: Some(user),
            _source: None,
            _new: None,
            _pool: pool,
        })
    }

    /// The places of a question about a token not known yet: one of its
    /// source, one of the part of the pool such tokens may hold, then one
    /// of the pool, each waited for until `deadline`.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    async fn new_lane(
        &self,
        address: IpAddr,
        deadline: tokio::time::Instant,
    ) -> Result<Places, Response> {
        let places = match self.sources.ask_at(address, Instant::now()) {
            Ok(places) => places,
            Err(Held::Wait(secs)) => return Err(too_many(secs)),
            Err(Held::Full) => {
                if let Some(left_out) = self.full_lines.pass_at(Instant::now()) {
                    tracing::warn!(
                        name: "mcp.http.sources_full",
                        { suppressed = left_out },
                        "every kept address has a question open; a new address waits"
                    );
                }
                return Err(daemon_unavailable());
            }
        };
        let source = tokio::time::timeout_at(deadline, places.acquire_owned())
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| too_many(1))?;
        if let Some(secs) = self.sources.waits_at(address, Instant::now()) {
            return Err(too_many(secs));
        }
        let new = wait_for(&self.new_lookups, deadline)
            .await
            .ok_or_else(daemon_unavailable)?;
        let pool = wait_for(&self.lookups, deadline)
            .await
            .ok_or_else(daemon_unavailable)?;
        Ok(Places {
            _user: None,
            _source: Some(source),
            _new: Some(new),
            _pool: pool,
        })
    }

    /// The refusal of a request, if it gets one.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    fn check(&self, request: &Request) -> Result<(), Response> {
        let headers = request.headers();
        if let Some(host) = self.allowed_hosts.refused(request.uri(), headers) {
            if let Some(left_out) = self.host_lines.pass_at(Instant::now()) {
                tracing::warn!(
                    name: "mcp.http.host_refused",
                    { http.request.header.host = shown_host(&host).as_str(), suppressed = left_out },
                    "request refused: the server does not go by this host name"
                );
            }
            return Err(forbidden(&format!(
                "Host {host:?} is not allowed: the operator names it in {ALLOWED_HOSTS_ENV}"
            )));
        }
        if let Some(origin) = self.refused_origin(headers) {
            tracing::warn!(
                name: "mcp.http.origin_refused",
                { http.request.header.origin = origin.as_str() },
                "request refused: its origin is not allowed"
            );
            return Err(forbidden(&format!("Origin {origin:?} is not allowed")));
        }
        Ok(())
    }

    /// The origin to refuse, or `None` when the request may go on. A request
    /// without an `Origin` header goes on.
    fn refused_origin(&self, headers: &HeaderMap) -> Option<String> {
        let origin = String::from_utf8_lossy(headers.get(ORIGIN)?.as_bytes()).into_owned();
        if self
            .allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&origin))
        {
            return None;
        }
        Some(origin)
    }
}

/// A 403 that says why.
fn forbidden(message: &str) -> Response {
    let body = serde_json::json!({ "code": REFUSED, "message": message, "data": null });
    (StatusCode::FORBIDDEN, Json(body)).into_response()
}

/// A 413 that says how much the server reads, and the way out: the tools
/// that take a file take its path in the workspace too.
fn too_large() -> Response {
    let message = format!(
        "The request is larger than {} MiB ({MAX_BODY_BYTES} bytes). Put a large file in the \
         workspace of the server, and give the tool its path",
        MAX_BODY_BYTES / (1024 * 1024)
    );
    let body = serde_json::json!({ "code": REFUSED, "message": message, "data": null });
    (StatusCode::PAYLOAD_TOO_LARGE, Json(body)).into_response()
}

/// A 429 that says when to try again.
fn too_many(retry_after_secs: u64) -> Response {
    let body = serde_json::json!({
        "code": REFUSED,
        "message": "Too many requests from this caller; try again later",
        "data": null,
    });
    let mut response = (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(retry_after_secs));
    response
}

/// The refusal of one more session: a 429 for a caller who has too many
/// open, a 503 for a server that has.
fn no_session(full: Full) -> Response {
    let status = match full {
        Full::Caller(_) => StatusCode::TOO_MANY_REQUESTS,
        Full::Server(_) => StatusCode::SERVICE_UNAVAILABLE,
    };
    let body = serde_json::json!({
        "code": REFUSED,
        "message": full.to_string(),
        "data": null,
    });
    let mut response = (status, Json(body)).into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(SESSION_RETRY_SECS));
    response
}

/// A 503 for a token the daemon could not check: try again later.
fn daemon_unavailable() -> Response {
    let body = serde_json::json!({
        "code": REFUSED,
        "message": "The token could not be checked now; try again later",
        "data": null,
    });
    let mut response = (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(DAEMON_RETRY_SECS));
    response
}

/// A 401 for a request with no credential: the challenge, with no error
/// code, as RFC 6750 asks. The server serves no metadata of an
/// authorization server, so the challenge names none.
fn challenge() -> Response {
    let body = serde_json::json!({ "error_description": NO_TOKEN });
    let mut response = (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    response.headers_mut().insert(
        WWW_AUTHENTICATE,
        HeaderValue::from_static(r#"Bearer realm="tumult-mcp""#),
    );
    response
}

/// A 401 with the challenge RFC 6750 asks for.
fn unauthorized(description: &'static str) -> Response {
    let body = serde_json::json!({
        "error": "invalid_token",
        "error_description": description,
    });
    let mut response = (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    let challenge = format!(r#"Bearer error="invalid_token", error_description="{description}""#);
    match HeaderValue::try_from(challenge) {
        Ok(value) => {
            response.headers_mut().insert(WWW_AUTHENTICATE, value);
        }
        Err(error) => tracing::error!(
            name: "mcp.http.challenge_invalid",
            { error.message = %error, "error.type" = "http" },
            "the 401 goes out without its challenge"
        ),
    }
    response
}

#[cfg(test)]
mod gate_tests {
    use super::{lookups_from, shown_host, Refusals, StatusCode};
    use std::time::{Duration, Instant};

    #[test]
    fn the_bound_of_lookups_is_read_from_the_setting() {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("TUMULT_MCP_LOOKUPS_AT_ONCE", "3");
        assert_eq!(super::lookups_at_once(), 3);
        env.remove("TUMULT_MCP_LOOKUPS_AT_ONCE");
        assert_eq!(super::lookups_at_once(), 32);
    }

    #[test]
    fn the_refusal_line_comes_again_after_one_second() {
        let refusals = Refusals::default();
        let at = Instant::now();

        let first = refusals.note_at(StatusCode::UNAUTHORIZED, at);
        let within = refusals.note_at(StatusCode::UNAUTHORIZED, at + Duration::from_millis(999));
        let after = refusals.note_at(StatusCode::UNAUTHORIZED, at + Duration::from_secs(1));

        assert_eq!((first, within, after), (Some(0), None, Some(1)));
    }

    #[test]
    fn the_bound_of_lookups_is_the_setting_or_thirty_two() {
        assert_eq!(lookups_from(None), 32);
        assert_eq!(lookups_from(Some(" 3 ")), 3);
        assert_eq!(lookups_from(Some("1")), 1);
        assert_eq!(lookups_from(Some("0")), 32);
        assert_eq!(lookups_from(Some("many")), 32);
    }

    #[tokio::test]
    async fn tokens_not_known_hold_at_most_half_of_the_pool() {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("TUMULT_MCP_LOOKUPS_AT_ONCE", "4");
        let callers = super::Callers {
            shared: crate::handler::McpAuth::default(),
            daemon: None,
        };
        let gate = super::Gate::new("127.0.0.1", Vec::new(), callers).unwrap();
        let soon = || tokio::time::Instant::now() + Duration::from_millis(100);
        let address = |n| std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, n));

        let first = gate.new_lane(address(1), soon()).await;
        let second = gate.new_lane(address(2), soon()).await;
        let third = gate.new_lane(address(3), soon()).await;
        let known = gate.known_lane("a", soon()).await;
        let other_known = gate.known_lane("b", soon()).await;

        assert!(first.is_ok() && second.is_ok());
        assert_eq!(
            third.err().map(|refused| refused.status()),
            Some(StatusCode::SERVICE_UNAVAILABLE)
        );
        assert!(
            known.is_ok() && other_known.is_ok(),
            "the other half is kept"
        );
    }

    #[test]
    fn a_host_is_shown_with_no_control_or_blank_character_and_cut() {
        assert_eq!(shown_host("a b\tc\u{7}d"), "abcd");
        assert_eq!(shown_host(&"h".repeat(65)), "h".repeat(64));
    }
}
