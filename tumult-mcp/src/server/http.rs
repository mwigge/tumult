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
//! 4. The limits of the caller: a rate, and a bound on the requests it has
//!    open at once. A caller over either gets 429 with `Retry-After`.

use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{Request, State},
    http::{
        header::{ORIGIN, RETRY_AFTER, WWW_AUTHENTICATE},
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

use super::hosts::{AllowedHosts, ALLOWED_HOSTS_ENV};
use super::identity::{DaemonUsers, Named};
use super::sessions::Sessions;
use crate::handler::{bearer_token, AtOnce, Caller, McpAuth, RateLimiter, TumultHandler};

/// The setting that names more origins a browser page may call from.
const ALLOWED_ORIGINS_ENV: &str = "TUMULT_MCP_ALLOWED_ORIGINS";

/// The path of the Streamable HTTP endpoint.
const MCP_PATH: &str = "/mcp";
/// The longest request body the server reads.
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// How long a session without a request stays open: 24 hours. A client that
/// waits for an answer or holds a stream keeps its session for longer.
const IDLE_SESSION: Duration = Duration::from_secs(86_400);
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

/// Serve MCP over Streamable HTTP on `host:port` until the listener fails.
/// Every request passes the `gate` first.
pub(super) async fn serve_http(
    host: &str,
    port: u16,
    handler: Arc<TumultHandler>,
    gate: Gate,
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind((host, port)).await?;
    axum::serve(listener, router(handler, gate)).await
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
fn mcp_service(handler: Arc<TumultHandler>) -> StreamableHttpService<Arc<TumultHandler>, Sessions> {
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
const NAMES_NO_ONE: &str = "The access token is not valid";

/// How long a caller waits when the daemon could not check its token.
const DAEMON_RETRY_SECS: u64 = 5;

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
}

async fn checked(State(gate): State<Gate>, mut request: Request, next: Next) -> Response {
    if let Err(refusal) = gate.check(&request) {
        return refusal;
    }
    let caller = match gate.caller(request.headers()).await {
        Ok(caller) => caller,
        Err(refusal) => return refusal,
    };
    let key = limit_key(&caller);
    if !gate.rate.check(&key) {
        return too_many(gate.rate.retry_after_secs());
    }
    // A GET holds a stream open while the client listens: only the
    // requests that carry a message count.
    let held = if request.method() == axum::http::Method::POST {
        let Some(held) = gate.at_once.take(&key) else {
            return too_many(1);
        };
        Some(held)
    } else {
        None
    };
    request.extensions_mut().insert(caller);
    let response = next.run(request).await;
    // The slot comes back when the answer ends: a stream ends after the
    // headers do.
    let (parts, body) = response.into_parts();
    let body = body.into_data_stream().map(move |chunk| {
        let _open = &held;
        chunk
    });
    Response::from_parts(parts, axum::body::Body::from_stream(body))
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
        Ok(Self {
            allowed_hosts: AllowedHosts::new(host, &origins, &named.to_string_lossy())?,
            allowed_origins: origins.into(),
            callers: Arc::new(callers),
            rate: Arc::new(RateLimiter::from_env()),
            at_once: Arc::new(AtOnce::from_env()),
        })
    }

    /// Who sends `headers`, or the refusal of a request that does not show
    /// it. No token goes to the log or into the refusal.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    async fn caller(&self, headers: &HeaderMap) -> Result<Caller, Response> {
        if !self.callers.required() {
            return Ok(Caller::Open);
        }
        let token = bearer_token(headers).map_err(unauthorized)?;
        if let (Some(daemon), true) = (&self.callers.daemon, token.starts_with("kro_")) {
            return match daemon.named(&token).await {
                Ok(Named::User(user)) => Ok(Caller::User(user)),
                Ok(Named::NoOne) => Err(unauthorized(NAMES_NO_ONE)),
                Err(reason) => {
                    tracing::warn!(
                        name: "mcp.http.daemon_unreachable",
                        { server.address = daemon.shown().as_str(), error.message = reason.as_str() },
                        "the daemon could not say who a token names"
                    );
                    Err(daemon_unavailable())
                }
            };
        }
        match self
            .callers
            .shared
            .authenticate(Some(&format!("Bearer {token}")))
        {
            Ok(Some(role)) => Ok(Caller::Shared(role)),
            _ => Err(unauthorized(NAMES_NO_ONE)),
        }
    }

    /// The refusal of a request, if it gets one.
    // A refusal is the whole answer, and it is built at most once a request.
    #[allow(clippy::result_large_err)]
    fn check(&self, request: &Request) -> Result<(), Response> {
        let headers = request.headers();
        if let Some(host) = self.allowed_hosts.refused(request.uri(), headers) {
            tracing::warn!(
                name: "mcp.http.host_refused",
                { http.request.header.host = host.as_str() },
                "request refused: the server does not go by this host name"
            );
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
