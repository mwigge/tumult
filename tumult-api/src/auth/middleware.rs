//! Credential resolution, the auth middleware and the response/cookie
//! helpers shared by the auth endpoints.

use crate::error::ApiError;
pub(crate) use crate::error::{bad_request, forbidden, not_found, unavailable};
use crate::handlers::entities::purge_refused_for_role;
use std::sync::{Arc, Mutex, Once};

use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use tumult_auth::Role;
use tumult_ingest::Batch;
use tumult_lake::{Reader, Store, UserRow, Writer};

use crate::sql_util::{internal, now_ns};
use crate::ApiState;

use super::route_table::required_role;
use super::{AlertSender, Principal, SESSION_COOKIE};

// ---------------------------------------------------------------------------
// Middleware

/// What a caller with no session and no token that counts reads. It does
/// not say which of the two is wrong.
pub(crate) const NOT_SIGNED_IN: &str = "you are not signed in, or your token is not valid. Sign \
     in again, or send another token";

/// What a person with the role `role` reads where `needed` is the least.
fn role_refusal(role: Role, needed: Role) -> String {
    format!(
        "your role is {role}, and this needs the role {needed}. Ask an admin of Tumult to do it, or \
         to change your role"
    )
}

/// 401 JSON response.
pub(crate) fn unauthorized(msg: &str) -> ApiError {
    (StatusCode::UNAUTHORIZED, Json(json!({"error": msg})))
        .into_response()
        .into()
}

/// 429 JSON response (login throttling; generic body like the 401s).
pub(crate) fn too_many_requests(msg: &str) -> ApiError {
    (StatusCode::TOO_MANY_REQUESTS, Json(json!({"error": msg})))
        .into_response()
        .into()
}

/// The `kro_session` cookie value, parsed by hand from the `Cookie` header.
pub(crate) fn session_cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some(v) = part.trim().strip_prefix("kro_session=") {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// The `Authorization: Bearer …` token.
fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::to_string)
}

/// The Set-Cookie value for the session cookie; `; Secure` only behind TLS
/// (`ApiState::secure_cookies`).
pub(crate) fn session_set_cookie(value: &str, max_age_s: i64, secure: bool) -> String {
    let mut v =
        format!("{SESSION_COOKIE}={value}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age_s}");
    if secure {
        v.push_str("; Secure");
    }
    v
}

/// Store-side outcome of one middleware pass.
enum Resolve {
    /// Zero users: auth is open.
    Open,
    /// Valid credential: the id of the token when it is a token for MCP,
    /// the principal, and the token hash to touch, when a bearer token
    /// authenticated.
    Authenticated(Option<String>, Principal, Option<String>),
    /// A valid token for alerts.
    Alerts(AlertSender),
    /// No/invalid credential, disabled user, or unparseable stored role.
    Rejected,
}

/// The route where the MCP server asks who a token for MCP names. Only a
/// token for MCP opens it: a token for the API, or a session, names no one
/// there.
const MCP_PRINCIPAL_PATH: &str = "/api/mcp/principal";

/// The routes a token for MCP opens besides [`MCP_PRINCIPAL_PATH`] and the
/// reads of [`crate::mcp_reads::READS`], as a token for the API does: the
/// MCP server looks at a run and asks for it as the user of the token. A
/// token for MCP opens no other route: none that approves, rejects or stops
/// a run, or breaks the glass.
const ALSO_FOR_MCP: &[(&str, &str)] = &[
    ("POST", "/api/drafts"),
    ("POST", "/api/runs"),
    ("POST", "/api/runs/dry-run"),
    ("POST", "/api/runs/validate"),
];

/// The route that takes alerts. Only a token for alerts opens it, and such a
/// token opens no other route.
const ALERTS_PATH: &str = "/api/alerts/alertmanager";

/// The kinds of token a request to `method` and `path` may carry.
fn token_kinds_for(method: &str, path: &str) -> &'static [&'static str] {
    if (method, path) == ("GET", MCP_PRINCIPAL_PATH) {
        return &[tumult_lake::TOKEN_FOR_MCP];
    }
    if (method, path) == ("POST", ALERTS_PATH) {
        return &[tumult_lake::TOKEN_FOR_ALERTS];
    }
    if ALSO_FOR_MCP.contains(&(method, path)) || crate::mcp_reads::opens(method, path) {
        return &[tumult_lake::TOKEN_FOR_API, tumult_lake::TOKEN_FOR_MCP];
    }
    &[tumult_lake::TOKEN_FOR_API]
}

/// The header in which the MCP server names the client of the agent.
const AGENT_CLIENT_HEADER: &str = "tumult-agent-client";

/// The name of the client of an agent, from `headers`, as text that is
/// safe to keep; see [`tumult_auth::client_name`].
fn agent_client(headers: &HeaderMap) -> String {
    let said = headers
        .get(AGENT_CLIENT_HEADER)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    tumult_auth::client_name(said.as_deref())
}

/// Resolve the request's credentials against the store. Runs inside
/// `spawn_blocking` (DuckDB is synchronous). A bearer token counts only
/// when its kind is one of `kinds`; a session counts only where a token
/// for the API does.
fn resolve(
    reader: &Reader,
    bearer: Option<&str>,
    cookie: Option<&str>,
    now: i64,
    kinds: &[&str],
) -> Result<Resolve, String> {
    if !reader.real_users_exist().map_err(|e| e.to_string())? {
        return Ok(Resolve::Open);
    }
    let cookie = cookie.filter(|_| kinds.contains(&tumult_lake::TOKEN_FOR_API));
    let mut for_mcp = None;
    let mut alerts_of = None;
    let resolved: Option<(UserRow, Option<String>)> =
        if let Some(token) = bearer.filter(|t| t.starts_with("kro_")) {
            let hash = tumult_auth::sha256_hex(token);
            reader
                .token_with_user(&hash, now)
                .map_err(|e| e.to_string())?
                .filter(|(token, _)| kinds.contains(&token.kind.as_str()))
                .map(|(token, user)| {
                    for_mcp = (token.kind == tumult_lake::TOKEN_FOR_MCP).then_some(token.id);
                    alerts_of = token.environment;
                    (user, Some(hash))
                })
        } else if let Some(session_id) = cookie {
            let hash = tumult_auth::sha256_hex(session_id);
            reader
                .session_with_user(&hash, now)
                .map_err(|e| e.to_string())?
                .map(|(_, user)| (user, None))
        } else {
            None
        };
    let Some((user, token_hash)) = resolved else {
        return Ok(Resolve::Rejected);
    };
    // Fail closed on a disabled account or an unreadable stored role.
    if user.disabled {
        return Ok(Resolve::Rejected);
    }
    let Some(role) = Role::parse(&user.role) else {
        return Ok(Resolve::Rejected);
    };
    let env_scopes = reader
        .user_env_scopes(&user.id)
        .map_err(|e| e.to_string())?;
    if kinds.contains(&tumult_lake::TOKEN_FOR_ALERTS) {
        return Ok(alert_sender(alerts_of, token_hash, &env_scopes));
    }
    Ok(Resolve::Authenticated(
        for_mcp,
        Principal {
            user_id: user.id,
            username: user.username,
            role,
            env_scopes,
            must_change: user.must_change,
            synthetic: false,
            through_agent: None,
            for_a_client: false,
            by_token: token_hash.is_some(),
        },
        token_hash,
    ))
}

/// The sender behind a token for the alerts of `environment`, whose user may
/// act in `env_scopes` (every environment when empty). A token whose
/// environment its user lost is no longer valid.
fn alert_sender(
    environment: Option<String>,
    token_hash: Option<String>,
    env_scopes: &[String],
) -> Resolve {
    let sender = environment
        .filter(|env| env_scopes.is_empty() || env_scopes.contains(env))
        .zip(token_hash);
    sender.map_or(Resolve::Rejected, |(environment, token_hash)| {
        Resolve::Alerts(AlertSender {
            environment,
            token_hash,
        })
    })
}

/// Routes a `must_change` principal may still reach (besides login/me,
/// which pass through before this check).
const PASSWORD_CHANGE_EXEMPT: &[&str] = &["/api/auth/logout", "/api/auth/change-password"];

/// One prominent warning per process while auth runs open (zero real
/// users): the synthetic admin principal means anyone who can reach the API
/// is admin. The bind guard already refuses non-loopback binds in this
/// state; this makes the state visible in the logs too.
fn warn_open_auth_once() {
    static WARNED: Once = Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "authentication is disabled (zero users): anyone with network access is admin; \
             create a user (`tumultd create-admin`) to enable authentication"
        );
    });
}

/// Authentication + authorization middleware covering every `/api/*` route.
///
/// Exempt from the credential requirement: `POST /api/auth/login` (it does
/// its own lookup) and `GET /api/me` (it reports `authenticated: false`
/// instead of failing).
pub async fn auth_middleware(
    State(state): State<ApiState>,
    mut req: Request,
    next: Next,
) -> Response {
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    let is_login = method == "POST" && path == "/api/auth/login";
    let is_me = method == "GET" && path == "/api/me";

    let bearer = bearer_token(req.headers());
    let cookie = session_cookie(req.headers());
    let now = now_ns();
    let db = state.db_path.as_ref().clone();
    let kinds = token_kinds_for(&method, &path);
    let resolved = tokio::task::spawn_blocking(move || {
        let reader = Store::at(&db).read_only().map_err(|e| e.to_string())?;
        resolve(&reader, bearer.as_deref(), cookie.as_deref(), now, kinds)
    })
    .await;
    let resolved = match resolved {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return internal(e).into_response(),
        Err(e) => return internal(format!("auth task failed: {e}")).into_response(),
    };

    match resolved {
        Resolve::Open => {
            // Zero users: the API behaves exactly as before auth existed.
            warn_open_auth_once();
            let mut principal = Principal::synthetic();
            principal.for_a_client = req.headers().contains_key(AGENT_CLIENT_HEADER);
            req.extensions_mut().insert(principal);
        }
        Resolve::Rejected => {
            if !is_login && !is_me {
                return unauthorized(NOT_SIGNED_IN).into_response();
            }
            // login / me pass through without a principal.
        }
        Resolve::Alerts(sender) => {
            req.extensions_mut().insert(sender);
        }
        Resolve::Authenticated(for_mcp, mut principal, token_hash) => {
            principal.for_a_client = req.headers().contains_key(AGENT_CLIENT_HEADER);
            if let Some(token_id) = for_mcp {
                principal.through_agent = Some(crate::auth::Agent {
                    client: agent_client(req.headers()),
                    token_id,
                });
            }
            if is_login || is_me {
                // Already-authenticated callers may re-login or inspect
                // themselves; no gates apply to these two routes.
                req.extensions_mut().insert(principal);
                return next.run(req).await;
            }
            let by_token = token_hash.is_some();
            // Best-effort token usage stamp (never fails the request).
            if let (Some(hash), Some(ingest)) = (token_hash, state.ingest_handle().cloned()) {
                let _ = ingest
                    .write(Batch::Exec(Box::new(move |writer: &Writer| {
                        let _ = writer.touch_token_last_used(&hash, now);
                        Ok(())
                    })))
                    .await;
            }
            // The change of a one-time password is asked of the person who
            // signs in. An API token the account holds keeps working: the
            // bootstrap token of the first admin, which the probes use.
            if principal.must_change
                && !by_token
                && !PASSWORD_CHANGE_EXEMPT.contains(&path.as_str())
            {
                return forbidden("password_change_required").into_response();
            }
            // A path that no route takes reads nothing: every signed-in
            // caller gets its 404, whatever the role and the scopes.
            if crate::error::is_unrouted(&req) {
                return next.run(req).await;
            }
            // Global resources have no environment ownership; scoped identities
            // must not export all evidence, configure global event sinks, or
            // grant themselves broader scopes through user/token administration.
            // Nor may they replace the org file, whose units and functions
            // belong to every environment, or export its register of
            // information, by either of its routes, or read the incidents of
            // a legal entity, which belong to no one environment either.
            let global_resource = [
                "/report",
                "/api/users",
                "/api/tokens",
                "/api/webhooks",
                "/api/lake",
                "/api/import/journal",
                "/api/import/gameday",
                "/api/org",
                "/api/roi",
                "/api/dora/export/roi",
                "/api/topology/suggest",
                "/api/topology/sources",
                "/api/incidents",
            ]
            .iter()
            .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")));
            // A user with environments makes, lists and revokes their own
            // tokens for MCP: they have the same environments, and the
            // handler checks the rest.
            let own_token = (method == "POST" && path == "/api/tokens")
                || (method == "GET" && path == "/api/tokens/mine")
                || (method == "POST"
                    && matches!(
                        path.split('/').collect::<Vec<_>>()[..],
                        ["", "api", "tokens", _, "revoke"]
                    ));
            if global_resource && !own_token && !principal.env_scopes.is_empty() {
                return forbidden("you may act only in some environments, and this belongs to all of them. Ask an \
                     admin who may act in every environment")
                    .into_response();
            }
            let required = required_role(&method, &path);
            if principal.role < required {
                purge_refused_for_role(&method, req.uri(), &principal);
                return forbidden(role_refusal(principal.role, required)).into_response();
            }
            req.extensions_mut().insert(principal);
        }
    }
    next.run(req).await
}

// ---------------------------------------------------------------------------
// Writer-channel helper (the `Batch::Exec` slot pattern of import.rs /
// manual.rs, generalized to the auth mutations).

/// Run one auth mutation on the daemon's single writer; 503 when the API
/// runs without the ingest handle (non-daemon mode), like the other
/// mutating endpoints.
pub(crate) async fn exec_auth_write(
    state: &ApiState,
    f: impl FnOnce(&Writer) -> Result<(), String> + Send + 'static,
) -> Result<(), ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable("auth writes are not wired (no ingest handle)"));
    };
    let slot = Arc::new(Mutex::new(None));
    let slot2 = Arc::clone(&slot);
    ingest
        .write(Batch::Exec(Box::new(move |writer: &Writer| {
            *slot2.lock().unwrap_or_else(|e| e.into_inner()) = Some(f(writer));
            Ok(())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    let result = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    match result {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => Err(internal(e)),
        None => Err(internal("auth write did not run".into())),
    }
}
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_cookie_shape() {
        let c = session_set_cookie("abc", 43_200, false);
        assert_eq!(
            c,
            "kro_session=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=43200"
        );
        assert!(session_set_cookie("abc", 43_200, true).ends_with("; Secure"));
        assert!(session_set_cookie("", 0, false).contains("Max-Age=0"));
    }

    #[test]
    fn cookie_header_parsing() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            "other=1; kro_session=xyz ; theme=dark".parse().unwrap(),
        );
        assert_eq!(session_cookie(&headers).as_deref(), Some("xyz"));
        let empty = HeaderMap::new();
        assert_eq!(session_cookie(&empty), None);
    }
}
