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
//! 3. The token check, when tokens are configured. A request without an
//!    `Authorization: Bearer` header gets 401. Whose token it is, and its
//!    role, the handler says for each request.

use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{Request, State},
    http::{
        header::{ORIGIN, WWW_AUTHENTICATE},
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

use super::hosts::{AllowedHosts, ALLOWED_HOSTS_ENV};
use super::sessions::Sessions;
use crate::handler::{bearer_token, TumultHandler};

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

/// What a request must show before it reaches the endpoint.
#[derive(Clone)]
pub(super) struct Gate {
    allowed_hosts: AllowedHosts,
    allowed_origins: Arc<[String]>,
    tokens: bool,
}

async fn checked(State(gate): State<Gate>, request: Request, next: Next) -> Response {
    if let Err(refusal) = gate.check(&request) {
        return refusal;
    }
    next.run(request).await
}

impl Gate {
    /// The gate of a server that binds `host`. A browser page may call from
    /// `origins` and from those the operator names in the setting. With
    /// `tokens` set, every request must carry a bearer token.
    ///
    /// # Errors
    ///
    /// Returns an error for a setting that is not valid.
    pub(super) fn new(host: &str, mut origins: Vec<String>, tokens: bool) -> std::io::Result<Self> {
        let setting = |name| std::env::var_os(name).unwrap_or_default();
        origins.extend(named_origins(
            &setting(ALLOWED_ORIGINS_ENV).to_string_lossy(),
        ));
        let named = setting(ALLOWED_HOSTS_ENV);
        Ok(Self {
            allowed_hosts: AllowedHosts::new(host, &origins, &named.to_string_lossy())?,
            allowed_origins: origins.into(),
            tokens,
        })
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
        if self.tokens {
            bearer_token(headers).map_err(unauthorized)?;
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
