//! The Streamable HTTP transport of the MCP server.
//!
//! The SDK's own HTTP server can check the `Origin` header, but then it
//! refuses every request that has none, and most MCP clients outside a
//! browser send none. So this module serves the SDK's MCP handler behind two
//! checks of its own, in this order:
//!
//! 1. The origin check. A request with an `Origin` header must name an
//!    allowed origin, or it gets 403. This keeps a web page in a browser from
//!    calling the server, through DNS rebinding or a cross-site request. A
//!    request without the header does not come from such a page; the token
//!    check decides.
//! 2. The token capture, when tokens are configured. A request without an
//!    `Authorization: Bearer` header gets 401. The token goes on to the
//!    session, where the tool handler checks it and its role.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::Body,
    extract::State,
    http::{
        header::{AUTHORIZATION, ORIGIN, WWW_AUTHENTICATE},
        HeaderMap, HeaderValue, Method, Request, StatusCode, Uri,
    },
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use rust_mcp_sdk::{
    auth::{AuthInfo, AuthenticationError},
    error::SdkResult,
    event_store::InMemoryEventStore,
    id_generator::{FastIdGenerator, UuidGenerator},
    mcp_http::{error_response, GenericBody, GenericBodyExt, Middleware, MiddlewareNext},
    mcp_server::{
        error::{TransportServerError, TransportServerResult},
        McpAppState, McpHttpHandler, McpServerHandler,
    },
    schema::{schema_utils::SdkError, InitializeResult},
    session_store::InMemorySessionStore,
    task_store::InMemoryTaskStore,
    TransportOptions,
};

/// The setting that names more origins a browser page may call from.
pub(super) const ALLOWED_ORIGINS_ENV: &str = "TUMULT_MCP_ALLOWED_ORIGINS";

/// The path of the Streamable HTTP endpoint.
const MCP_PATH: &str = "/mcp";
/// The two paths of the older HTTP with SSE transport, which the SDK serves
/// too.
const SSE_PATH: &str = "/sse";
const MESSAGES_PATH: &str = "/messages";
/// How often a session pings its client: the default of the SDK's server.
const PING_INTERVAL: Duration = Duration::from_secs(12);
/// How long a message of the older SSE transport waits for the stream of a
/// session that has just opened, and how often it tries again meanwhile.
const STREAM_START_WAIT: Duration = Duration::from_secs(2);
const STREAM_START_STEP: Duration = Duration::from_millis(5);
/// The 401 texts, the same as the SDK's own token middleware gives.
const MISSING_TOKEN: &str = "Missing access token in Authorization header";
const NOT_BEARER: &str = "Invalid Authorization header format, expected 'Bearer TOKEN'";

/// The origins named in the setting: a comma-separated list of full origins,
/// such as `https://mcp.example.org`. A trailing `/` is dropped, because a
/// browser sends an origin without one.
pub(super) fn named_origins(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|origin| origin.trim().trim_end_matches('/'))
        .filter(|origin| !origin.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Serve MCP over Streamable HTTP on `host:port` until the listener fails.
///
/// `allowed_origins` are the origins a browser page may call from. With
/// `tokens` set, every request must carry a bearer token.
pub(super) async fn serve_http(
    host: &str,
    port: u16,
    details: InitializeResult,
    handler: Arc<dyn McpServerHandler>,
    allowed_origins: Vec<String>,
    tokens: bool,
) -> SdkResult<()> {
    let listener = tokio::net::TcpListener::bind((host, port)).await?;
    let mcp = Mcp {
        handler: Arc::new(McpHttpHandler::new(
            None,
            middlewares(allowed_origins, tokens),
            None,
        )),
        state: app_state(details, handler),
    };
    axum::serve(listener, router(mcp)).await?;
    Ok(())
}

/// The checks in front of the SDK's handler: the origin first, then the
/// token when tokens are configured.
fn middlewares(allowed_origins: Vec<String>, tokens: bool) -> Vec<Arc<dyn Middleware>> {
    let mut chain: Vec<Arc<dyn Middleware>> = vec![Arc::new(OriginGuard {
        allowed: allowed_origins,
    })];
    if tokens {
        chain.push(Arc::new(TokenCapture));
    }
    chain
}

/// The session state of the SDK's handler, set as the SDK's server sets it.
fn app_state(details: InitializeResult, handler: Arc<dyn McpServerHandler>) -> Arc<McpAppState> {
    Arc::new(McpAppState {
        session_store: Arc::new(InMemorySessionStore::new()),
        id_generator: Arc::new(UuidGenerator),
        stream_id_gen: Arc::new(FastIdGenerator::new(Some("s_"))),
        server_details: Arc::new(details),
        handler,
        ping_interval: PING_INTERVAL,
        transport_options: Arc::new(TransportOptions::default()),
        enable_json_response: false,
        event_store: Some(Arc::new(InMemoryEventStore::default())),
        task_store: Some(Arc::new(InMemoryTaskStore::new(None))),
        client_task_store: Some(Arc::new(InMemoryTaskStore::new(None))),
        message_observer: None,
    })
}

/// The SDK's MCP handler and its state, which every route shares.
#[derive(Clone)]
struct Mcp {
    handler: Arc<McpHttpHandler>,
    state: Arc<McpAppState>,
}

/// The same routes as the SDK's server: Streamable HTTP and the older SSE
/// transport.
fn router(mcp: Mcp) -> Router {
    Router::new()
        .route(
            MCP_PATH,
            get(streamable_http)
                .post(streamable_http)
                .delete(streamable_http),
        )
        .route(SSE_PATH, get(sse_connection))
        .route(MESSAGES_PATH, post(sse_message))
        .with_state(mcp)
}

async fn streamable_http(
    State(mcp): State<Mcp>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let request = McpHttpHandler::create_request(method, uri, headers, Some(&body));
    into_response(mcp.handler.handle_streamable_http(request, mcp.state).await)
}

async fn sse_connection(State(mcp): State<Mcp>, uri: Uri, headers: HeaderMap) -> Response {
    let request = McpHttpHandler::create_request(Method::GET, uri, headers, None);
    into_response(
        mcp.handler
            .handle_sse_connection(request, mcp.state, Some(MESSAGES_PATH))
            .await,
    )
}

/// A message of the older SSE transport. The SDK names the message endpoint
/// of a new session before the stream of that session runs, so a client that
/// posts at once can come too early. Such a message waits for the stream.
async fn sse_message(
    State(mcp): State<Mcp>,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let deliver = || {
        let request =
            McpHttpHandler::create_request(Method::POST, uri.clone(), headers.clone(), Some(&body));
        mcp.handler
            .handle_sse_message(request, Arc::clone(&mcp.state))
    };
    into_response(once_the_stream_runs(deliver, STREAM_START_WAIT).await)
}

/// Run `deliver` again while the stream of the session has not started, for
/// `wait` at most, and then once more. A stream error means the message did
/// not reach the session, so a second try cannot deliver it twice.
async fn once_the_stream_runs<F, Fut>(
    mut deliver: F,
    wait: Duration,
) -> TransportServerResult<Response<GenericBody>>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = TransportServerResult<Response<GenericBody>>>,
{
    let waited = tokio::time::timeout(wait, async {
        loop {
            let result = deliver().await;
            if !stream_not_started(&result) {
                return result;
            }
            tokio::time::sleep(STREAM_START_STEP).await;
        }
    })
    .await;
    match waited {
        Ok(result) => result,
        Err(_elapsed) => deliver().await,
    }
}

/// Whether a message failed because the stream of its session is not there:
/// not started yet, or already closed.
fn stream_not_started(result: &TransportServerResult<Response<GenericBody>>) -> bool {
    matches!(result, Err(TransportServerError::StreamIoError(_)))
}

/// The SDK's reply as an axum reply. An error becomes a 500, as in the SDK's
/// server.
fn into_response(result: TransportServerResult<Response<GenericBody>>) -> Response {
    match result {
        Ok(response) => response.map(Body::new),
        Err(error) => error.into_response(),
    }
}

/// Refuses a request whose `Origin` header names an origin not on the list.
struct OriginGuard {
    allowed: Vec<String>,
}

impl OriginGuard {
    /// The origin to refuse, or `None` when the request may go on. A request
    /// without an `Origin` header goes on.
    fn refused(&self, headers: &HeaderMap) -> Option<String> {
        let origin = String::from_utf8_lossy(headers.get(ORIGIN)?.as_bytes()).into_owned();
        if self
            .allowed
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&origin))
        {
            return None;
        }
        Some(origin)
    }
}

#[async_trait::async_trait]
impl Middleware for OriginGuard {
    async fn handle<'req>(
        &self,
        request: Request<&'req str>,
        state: Arc<McpAppState>,
        next: MiddlewareNext<'req>,
    ) -> TransportServerResult<Response<GenericBody>> {
        let Some(origin) = self.refused(request.headers()) else {
            return next(request, state).await;
        };
        tracing::warn!(
            name: "mcp.http.origin_refused",
            { http.request.header.origin = origin.as_str() },
            "request refused: its origin is not allowed"
        );
        error_response(
            StatusCode::FORBIDDEN,
            SdkError::bad_request().with_message(&format!("Origin {origin:?} is not allowed")),
        )
    }
}

/// Puts the bearer token of a request on its session, where the tool handler
/// checks it. A request without one gets 401.
struct TokenCapture;

#[async_trait::async_trait]
impl Middleware for TokenCapture {
    async fn handle<'req>(
        &self,
        mut request: Request<&'req str>,
        state: Arc<McpAppState>,
        next: MiddlewareNext<'req>,
    ) -> TransportServerResult<Response<GenericBody>> {
        match bearer_token(request.headers()) {
            Ok(token) => {
                request.extensions_mut().insert(captured(token));
                next(request, state).await
            }
            Err(description) => Ok(unauthorized(description)),
        }
    }
}

/// The token of an `Authorization: Bearer <token>` header, or the reason
/// there is none.
fn bearer_token(headers: &HeaderMap) -> Result<String, &'static str> {
    let value = headers.get(AUTHORIZATION).ok_or(MISSING_TOKEN)?;
    let value = String::from_utf8_lossy(value.as_bytes());
    match value.trim().split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => {
            Ok(token.trim().to_owned())
        }
        _ => Err(NOT_BEARER),
    }
}

/// The token as the session keeps it. It is checked later, by the tool
/// handler, so it has no expiry here.
fn captured(token: String) -> AuthInfo {
    AuthInfo {
        token_unique_id: token,
        client_id: None,
        user_id: None,
        scopes: None,
        expires_at: None,
        audience: None,
        extra: None,
    }
}

/// A 401 with the same body and challenge as the SDK's token middleware.
fn unauthorized(description: &'static str) -> Response<GenericBody> {
    let body = AuthenticationError::InvalidToken { description }.as_json_value();
    let mut headers = HeaderMap::new();
    let challenge = format!(r#"Bearer error="invalid_token", error_description="{description}""#);
    match HeaderValue::try_from(challenge) {
        Ok(value) => {
            headers.insert(WWW_AUTHENTICATE, value);
        }
        Err(error) => tracing::error!(
            name: "mcp.http.challenge_invalid",
            { error.message = %error, "error.type" = "http" },
            "the 401 goes out without its challenge"
        ),
    }
    GenericBody::from_value(&body).into_json_response(StatusCode::UNAUTHORIZED, Some(headers))
}

#[cfg(test)]
mod tests;
