//! The statements of users, sessions, API tokens and environment scopes
//! (`auth.rs`).

pub(crate) const INSERT_USER: &str = "INSERT INTO users VALUES (?,?,?,?,?,?,?)";

pub(crate) const SET_PASSWORD: &str =
    "UPDATE users SET password_hash = ?, must_change = false WHERE id = ?";

pub(crate) const RESET_PASSWORD: &str =
    "UPDATE users SET password_hash = ?, must_change = true WHERE id = ?";

pub(crate) const SET_ROLE: &str = "UPDATE users SET role = ? WHERE id = ?";

pub(crate) const SET_DISABLED: &str = "UPDATE users SET disabled = ? WHERE id = ?";

pub(crate) const INSERT_SESSION: &str = "INSERT INTO sessions VALUES (?,?,?,?)";

pub(crate) const DELETE_SESSION: &str = "DELETE FROM sessions WHERE id_hash = ?";

pub(crate) const DELETE_USER_SESSIONS: &str = "DELETE FROM sessions WHERE user_id = ?";

pub(crate) const INSERT_TOKEN: &str = "INSERT INTO tokens (id, user_id, name, token_hash, \
     created_at_ns, last_used_at_ns, revoked, expires_at_ns, kind, environment) \
     VALUES (?,?,?,?,?,?,?,?,?,?)";

pub(crate) const REVOKE_TOKEN: &str = "UPDATE tokens SET revoked = true WHERE id = ?";

/// Revoke the token `?` of the user `?` when it is of the kind `?`.
pub(crate) const REVOKE_OWN_TOKEN: &str =
    "UPDATE tokens SET revoked = true WHERE id = ? AND user_id = ? AND kind = ?";

/// How many tokens of the kind `?` the user `?` holds that are not revoked
/// and not expired at the time `?`.
pub(crate) const COUNT_LIVE_TOKENS: &str = "SELECT count(*) AS c FROM tokens \
     WHERE kind = ? AND user_id = ? AND revoked = false \
       AND (expires_at_ns IS NULL OR expires_at_ns > ?)";

pub(crate) const REVOKE_USER_TOKENS: &str = "UPDATE tokens SET revoked = true WHERE user_id = ?";

pub(crate) const TOUCH_TOKEN: &str = "UPDATE tokens SET last_used_at_ns = ? WHERE token_hash = ?";

pub(crate) const DELETE_ENV_SCOPES: &str = "DELETE FROM user_env_scopes WHERE user_id = ?";

pub(crate) const INSERT_ENV_SCOPE: &str = "INSERT INTO user_env_scopes VALUES (?,?)";

pub(crate) const COUNT_USERS: &str = "SELECT count(*) AS c FROM users";

pub(crate) const COUNT_REAL_USERS: &str = "SELECT count(*) AS c FROM users WHERE id != 'legacy'";

pub(crate) const USERS: &str = "SELECT * FROM users ORDER BY username";

pub(crate) const TOKENS: &str = "SELECT * FROM tokens ORDER BY created_at_ns DESC, id DESC";

/// The tokens of the user `?`, newest first.
pub(crate) const TOKENS_OF_USER: &str =
    "SELECT * FROM tokens WHERE user_id = ? ORDER BY created_at_ns DESC, id DESC";

/// The user with the name `?`.
pub(crate) const USER_BY_USERNAME: &str = "SELECT * FROM users WHERE username = ?";

/// The user `?`.
pub(crate) const USER_BY_ID: &str = "SELECT * FROM users WHERE id = ?";

/// The session with the hash `?` that is open at the time `?`, with its
/// user.
pub(crate) const SESSION_WITH_USER: &str =
    "SELECT s.id_hash, s.user_id, s.created_at_ns, s.expires_at_ns, \
            u.id AS u_id, u.username AS u_username, \
            u.password_hash AS u_password_hash, u.role AS u_role, \
            u.must_change AS u_must_change, u.disabled AS u_disabled, \
            u.created_at_ns AS u_created_at_ns \
     FROM sessions s JOIN users u ON u.id = s.user_id \
     WHERE s.id_hash = ? AND s.expires_at_ns > ?";

/// The token with the hash `?` that is valid at the time `?`, with its
/// user.
pub(crate) const TOKEN_WITH_USER: &str =
    "SELECT t.id, t.user_id, t.name, t.token_hash, t.created_at_ns, \
            t.last_used_at_ns, t.revoked, t.expires_at_ns, t.kind, t.environment, \
            u.id AS u_id, u.username AS u_username, \
            u.password_hash AS u_password_hash, u.role AS u_role, \
            u.must_change AS u_must_change, u.disabled AS u_disabled, \
            u.created_at_ns AS u_created_at_ns \
     FROM tokens t JOIN users u ON u.id = t.user_id \
     WHERE t.token_hash = ? AND t.revoked = false \
       AND (t.expires_at_ns IS NULL OR t.expires_at_ns > ?)";

/// How many tokens of the kind `$1` open their route at the time `$2`, for
/// the environments `$3` (a JSON list, or NULL for every one).
pub(crate) const COUNT_LIVE_TOKENS_FOR: &str = "SELECT count(*) AS c \
     FROM tokens t JOIN users u ON u.id = t.user_id \
     WHERE t.kind = $1 AND t.revoked = false AND u.disabled = false \
       AND (t.expires_at_ns IS NULL OR t.expires_at_ns > $2) \
       AND ($3 IS NULL OR list_contains(\
            from_json(CAST($3 AS VARCHAR), '[\"VARCHAR\"]'), t.environment))";

/// The environments of the user `?`.
pub(crate) const ENV_SCOPES: &str =
    "SELECT environment FROM user_env_scopes WHERE user_id = ? ORDER BY environment";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        INSERT_USER,
        SET_PASSWORD,
        RESET_PASSWORD,
        SET_ROLE,
        SET_DISABLED,
        INSERT_SESSION,
        DELETE_SESSION,
        DELETE_USER_SESSIONS,
        INSERT_TOKEN,
        REVOKE_TOKEN,
        REVOKE_OWN_TOKEN,
        COUNT_LIVE_TOKENS,
        REVOKE_USER_TOKENS,
        TOUCH_TOKEN,
        DELETE_ENV_SCOPES,
        INSERT_ENV_SCOPE,
        COUNT_USERS,
        COUNT_REAL_USERS,
        USERS,
        TOKENS,
        TOKENS_OF_USER,
        USER_BY_USERNAME,
        USER_BY_ID,
        SESSION_WITH_USER,
        TOKEN_WITH_USER,
        COUNT_LIVE_TOKENS_FOR,
        ENV_SCOPES
    ]
}
