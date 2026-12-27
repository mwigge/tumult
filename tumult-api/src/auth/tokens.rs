//! `/api/tokens*`: an admin lists, makes and revokes any token; any other
//! user makes, lists and revokes their own tokens for MCP. And
//! `GET /api/mcp/principal`, where the MCP server asks who a token for MCP
//! names.

use crate::error::ApiError;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::TokenRow;

use crate::sql_util::{now_ns, with_reader};
use crate::ApiState;

use super::middleware::{bad_request, exec_auth_write, unauthorized, NOT_SIGNED_IN};
use super::users::user_or_404;
use super::Principal;
use crate::error::forbidden;
use tumult_auth::Role;

/// `GET /api/tokens` — every token (newest first, including revoked) with
/// the owner's username; never the token hash. Admin-only via the route
/// table, like the rest of `/api/tokens*`.
pub async fn list_tokens(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    let tokens = with_reader(&state.db_path, |reader| {
        let usernames: std::collections::HashMap<String, String> = reader
            .list_users()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|u| (u.id, u.username))
            .collect();
        let mut out = Vec::new();
        for t in reader.list_tokens().map_err(|e| e.to_string())? {
            out.push(json!({
                "id": t.id,
                "user_id": t.user_id,
                "username": usernames.get(&t.user_id),
                "name": t.name,
                "created_at_ns": t.created_at_ns,
                "last_used_at_ns": t.last_used_at_ns,
                "revoked": t.revoked,
                "expires_at_ns": t.expires_at_ns,
                "kind": t.kind,
                "environment": t.environment,
            }));
        }
        Ok(out)
    })
    .await?;
    Ok(Json(json!({"tokens": tokens})))
}

#[derive(Debug, Deserialize)]
pub struct CreateTokenRequest {
    name: String,
    user_id: Option<String>,
    /// Optional absolute expiry (ns since epoch); omitted = never expires.
    expires_at_ns: Option<i64>,
    /// `api` (the default), `mcp` or `alerts`: a token for MCP names its user
    /// to the MCP server, and a token for alerts only sends alerts.
    kind: Option<String>,
    /// The one environment of a token for alerts, and of no other token.
    environment: Option<String>,
}

/// The kind a request asks for, or the refusal of a kind that is not one.
fn token_kind(asked: Option<&str>) -> Result<&'static str, ApiError> {
    match asked.map(str::trim) {
        None => Ok(tumult_lake::TOKEN_FOR_API),
        Some(kind) if kind == tumult_lake::TOKEN_FOR_API => Ok(tumult_lake::TOKEN_FOR_API),
        Some(kind) if kind == tumult_lake::TOKEN_FOR_MCP => Ok(tumult_lake::TOKEN_FOR_MCP),
        Some(kind) if kind == tumult_lake::TOKEN_FOR_ALERTS => Ok(tumult_lake::TOKEN_FOR_ALERTS),
        Some(_) => Err(bad_request("kind must be 'api', 'mcp' or 'alerts'")),
    }
}

/// The environment of a token of `kind`: a token for alerts names one, and
/// no other token does.
fn token_environment(kind: &str, asked: Option<String>) -> Result<Option<String>, ApiError> {
    let asked = asked.map(|env| env.trim().to_string());
    if kind != tumult_lake::TOKEN_FOR_ALERTS {
        return match asked {
            None => Ok(None),
            Some(_) => Err(bad_request(
                "only a token of the kind alerts names an environment",
            )),
        };
    }
    let fits = |env: &String| (1..=NAME_AT_MOST).contains(&env.chars().count()) && !hides(env);
    let environment = asked.filter(fits).ok_or_else(|| {
        bad_request(format!(
            "a token for alerts names the one environment its alerts are of, with 1 to \
             {NAME_AT_MOST} characters"
        ))
    })?;
    Ok(Some(environment))
}

/// Whether `text` has a control or format character, which nobody sees.
fn hides(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || tumult_auth::is_format_char(c))
}

/// The longest name of a token, in characters.
const NAME_AT_MOST: usize = 128;

/// The live tokens for MCP one user holds at most.
const MCP_TOKENS_AT_MOST: i64 = 20;

/// The longest life of a token for MCP, in days.
const MCP_TOKEN_MAX_DAYS: i64 = 90;

/// The life of a token for MCP when the request gives no expiry, in days.
const MCP_TOKEN_DEFAULT_DAYS: i64 = 30;

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// The tokens for MCP made for one user in a minute at most.
const MCP_MADE_PER_MINUTE: usize = 10;

const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);

/// The tokens for MCP made in the last minute, by the user each is for.
/// In memory only: a restart forgets them.
#[derive(Default)]
pub(crate) struct McpCreations {
    made: std::sync::Mutex<
        std::collections::HashMap<String, std::collections::VecDeque<std::time::Instant>>,
    >,
}

impl McpCreations {
    /// Take a place for one more token for MCP of `user_id` at `now`, or
    /// the whole seconds until a place comes back.
    pub(crate) fn take_at(&self, user_id: &str, now: std::time::Instant) -> Result<(), u64> {
        let mut made = self
            .made
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        made.retain(|_, times| {
            while times
                .front()
                .is_some_and(|at| now.saturating_duration_since(*at) >= MINUTE)
            {
                times.pop_front();
            }
            !times.is_empty()
        });
        let times = made.entry(user_id.to_string()).or_default();
        if times.len() < MCP_MADE_PER_MINUTE {
            times.push_back(now);
            return Ok(());
        }
        let oldest = times.front().copied().unwrap_or(now);
        let left = MINUTE.saturating_sub(now.saturating_duration_since(oldest));
        Err((left.as_secs() + u64::from(left.subsec_nanos() > 0)).max(1))
    }
}

/// The answer when a user had their tokens for MCP of the last minute
/// made: 429, with the seconds to wait in `Retry-After`.
fn made_too_often(retry_after_secs: u64) -> ApiError {
    let message = format!(
        "at most {MCP_MADE_PER_MINUTE} tokens for MCP are made for one user in a minute; \
         try again in {retry_after_secs} seconds"
    );
    let mut response = axum::response::IntoResponse::into_response((
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({"error": message})),
    ));
    response.headers_mut().insert(
        axum::http::header::RETRY_AFTER,
        axum::http::HeaderValue::from(retry_after_secs),
    );
    response.into()
}

/// `POST /api/tokens {name, user_id?, expires_at_ns?, kind?, environment?}`: mint a
/// `kro_` token (default owner: the caller, default kind: `api`). An admin
/// makes any token for any user. Any other user makes only a token for MCP
/// of their own. A token for the API expires never unless asked; a token
/// for MCP expires in 30 days, or at most 90 days ahead. A token for alerts
/// names its one environment and expires never unless asked. The plaintext
/// token appears only in this response; the store keeps its sha256.
pub async fn create_token(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<CreateTokenRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let name = req.name.trim().to_string();
    let length = name.chars().count();
    if length == 0 || length > NAME_AT_MOST || hides(&name) {
        return Err(bad_request(format!(
            "a token name has 1 to {NAME_AT_MOST} characters and no control or format character"
        )));
    }
    let kind = token_kind(req.kind.as_deref())?;
    let now = now_ns();
    if req.expires_at_ns.is_some_and(|t| t <= now) {
        return Err(bad_request("expires_at_ns must be in the future"));
    }
    let user_id = req
        .user_id
        .clone()
        .unwrap_or_else(|| principal.user_id.clone());
    let for_mcp = kind == tumult_lake::TOKEN_FOR_MCP;
    let is_admin = principal.role >= Role::Admin && principal.env_scopes.is_empty();
    if !is_admin && (!for_mcp || user_id != principal.user_id || principal.synthetic) {
        return Err(forbidden(
            "only an admin makes a token for the API, for alerts or for another user; \
             make a token for MCP of your own with kind mcp",
        ));
    }
    let environment = token_environment(kind, req.environment)?;
    let expires_at_ns = if for_mcp {
        Some(mcp_expiry(req.expires_at_ns, now)?)
    } else {
        req.expires_at_ns
    };
    user_or_404(&state, &user_id).await?;
    if for_mcp {
        state
            .mcp_creations
            .take_at(&user_id, std::time::Instant::now())
            .map_err(made_too_often)?;
    }
    let token = tumult_auth::new_token();
    let row = TokenRow {
        id: uuid::Uuid::new_v4().to_string(),
        user_id,
        name,
        token_hash: tumult_auth::sha256_hex(&token),
        created_at_ns: now,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns,
        kind: kind.to_string(),
        environment,
    };
    let id = row.id.clone();
    let expires_at_ns = row.expires_at_ns;
    let environment = row.environment.clone();
    let made = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&made);
    exec_auth_write(&state, move |w| {
        let inserted = if for_mcp {
            w.create_token_within(&row, MCP_TOKENS_AT_MOST, now)
        } else {
            w.create_token(&row).map(|()| true)
        };
        seen.store(
            inserted.map_err(|e| e.to_string())?,
            std::sync::atomic::Ordering::SeqCst,
        );
        Ok(())
    })
    .await?;
    if !made.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(crate::error::conflict(format!(
            "a user holds at most {MCP_TOKENS_AT_MOST} live tokens for MCP; revoke one first"
        )));
    }
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id,
            "token": token,
            "expires_at_ns": expires_at_ns,
            "kind": kind,
            "environment": environment,
        })),
    ))
}

/// The expiry of a token for MCP: `asked`, when it is at most 90 days
/// ahead of `now`, else 30 days ahead when none is asked.
fn mcp_expiry(asked: Option<i64>, now: i64) -> Result<i64, ApiError> {
    let latest = now.saturating_add(MCP_TOKEN_MAX_DAYS * DAY_NS);
    match asked {
        None => Ok(now.saturating_add(MCP_TOKEN_DEFAULT_DAYS * DAY_NS)),
        Some(at) if at <= latest => Ok(at),
        Some(_) => Err(bad_request(format!(
            "a token for MCP expires at most {MCP_TOKEN_MAX_DAYS} days ahead"
        ))),
    }
}

/// `GET /api/mcp/principal`: who the token for MCP of the request names:
/// the user, with the role and the environments of that user and no more.
/// Only a token for MCP opens this route (see the auth middleware). A
/// daemon with no users names no one, so an open daemon makes no caller of
/// MCP an admin.
pub async fn mcp_principal(
    principal: Option<Extension<Principal>>,
) -> Result<Json<Value>, ApiError> {
    let Some(Extension(principal)) = principal.filter(|p| !p.synthetic) else {
        return Err(unauthorized(NOT_SIGNED_IN));
    };
    Ok(Json(json!({
        "user_id": principal.user_id,
        "username": principal.username,
        "role": principal.role.as_str(),
        "environments": principal.env_scopes,
    })))
}

/// `GET /api/tokens/mine`: the tokens of the caller, newest first, revoked
/// ones too; never a secret or a hash. Any signed-in user, by a session or
/// a token for the API.
pub async fn my_tokens(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let user_id = principal.user_id.clone();
    let tokens = with_reader(&state.db_path, move |reader| {
        let tokens = reader.tokens_of_user(&user_id).map_err(|e| e.to_string())?;
        Ok(tokens
            .into_iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "user_id": t.user_id,
                    "name": t.name,
                    "created_at_ns": t.created_at_ns,
                    "last_used_at_ns": t.last_used_at_ns,
                    "revoked": t.revoked,
                    "expires_at_ns": t.expires_at_ns,
                    "kind": t.kind,
                    "environment": t.environment,
                })
            })
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(json!({"tokens": tokens})))
}

/// `POST /api/tokens/{id}/revoke` — revoke a token by its record id. 404
/// when the lake has no token with that id, or, for a caller who is not an
/// admin, no token for MCP of the caller.
pub async fn revoke_token(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    // An admin revokes any token. Any other user revokes only a token for
    // MCP of their own; any other id gets the 404 of an unknown one.
    let own = (principal.role < Role::Admin || !principal.env_scopes.is_empty())
        .then(|| principal.user_id.clone());
    let found = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&found);
    exec_auth_write(&state, move |w| {
        let revoked = match &own {
            None => w.revoke_token(&id),
            Some(user_id) => w.revoke_own_token(&id, user_id, tumult_lake::TOKEN_FOR_MCP),
        }
        .map_err(|e| e.to_string())?;
        seen.store(revoked, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .await?;
    if !found.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(crate::error::not_found("unknown token"));
    }
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod creations_tests {
    use super::{McpCreations, MCP_MADE_PER_MINUTE, MINUTE};
    use std::time::{Duration, Instant};

    #[test]
    fn ten_tokens_for_mcp_of_one_user_in_a_minute_and_then_a_wait() {
        let creations = McpCreations::default();
        let at = Instant::now();
        for n in 0..MCP_MADE_PER_MINUTE {
            let when = at + Duration::from_secs(u64::try_from(n).unwrap());
            assert_eq!(creations.take_at("u-olga", when), Ok(()));
        }
        let now = at + Duration::from_millis(20_500);

        assert_eq!(creations.take_at("u-olga", now), Err(40));
        assert_eq!(creations.take_at("u-vera", now), Ok(()), "another user");
        assert_eq!(
            creations.take_at("u-olga", at + MINUTE - Duration::from_millis(1)),
            Err(1)
        );
        assert_eq!(creations.take_at("u-olga", at + MINUTE), Ok(()));
        assert_eq!(
            creations.take_at("u-olga", at + MINUTE),
            Err(1),
            "the first second's place came back, the next comes back in a second"
        );
    }
}
