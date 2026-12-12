//! The changes of a service that a person or a CI job records (DORA gap
//! G19), so that a later rule can say when a critical or important
//! function needs a test after a change.
//!
//! * `POST /api/changes` (Operator) records one change. Every text is
//!   trimmed and bounded, a field the route does not know is refused, and
//!   the environment must be inside the scopes of the caller: a scoped
//!   caller must name one. The time the change went live is by default the
//!   time of the request, and is held to the clock rules of the sightings
//!   rollup. The row rides the single writer; it names who recorded it and
//!   when, and is never changed.
//! * `GET /api/changes?service=&environment=&from=&to=&limit=` (Viewer)
//!   lists the recorded changes in the scopes of the caller, newest first:
//!   one service, one environment, a window in unix nanoseconds with both
//!   ends included, and at most `limit` changes (default 100, at most
//!   1000). `truncated` says that more changes match.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_core::types::check_version_text;
use tumult_lake::{ChangeFilter, ChangeSource, ServiceChange, CLOCK_SKEW, EARLIEST_SIGHT_NS};

use crate::auth::Principal;
use crate::error::{bad_request, unavailable, ApiError};
use crate::handlers::entities::page::row_limit;
use crate::handlers::risks::envs_for;
use crate::manual::check_environment;
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// The longest service, environment, reference or name of who records a
/// change, in bytes.
const MAX_TEXT_LEN: usize = 256;

/// The body of `POST /api/changes`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordChange {
    service: String,
    environment: Option<String>,
    version: String,
    previous_version: Option<String>,
    changed_at_ns: Option<i64>,
    source: ChangeSource,
    reference: Option<String>,
    substantive: Option<bool>,
    /// Who records the change, while auth is open. With auth on, the user
    /// of the token does.
    by: Option<String>,
}

/// The query of `GET /api/changes`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChangesQuery {
    service: Option<String>,
    environment: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
    limit: Option<u32>,
}

/// `value` trimmed, `None` when blank, or a 400 when it is longer than
/// [`MAX_TEXT_LEN`] bytes or holds a control character.
fn bounded(field: &str, value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(value) = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if value.len() > MAX_TEXT_LEN || value.chars().any(char::is_control) {
        return Err(bad_request(format!(
            "{field} must be at most {MAX_TEXT_LEN} bytes without control characters"
        )));
    }
    Ok(Some(value))
}

/// [`bounded`], and a 400 when `value` is blank.
fn required(field: &str, value: String) -> Result<String, ApiError> {
    bounded(field, Some(value))?.ok_or_else(|| bad_request(format!("{field} must not be empty")))
}

/// `value` trimmed, `None` when blank, or a 400 when it breaks the bounds
/// every version is held to.
fn version(field: &str, value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(value) = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    check_version_text(&value)
        .map_err(|e| bad_request(format!("{field} is not a version: {e}")))?;
    Ok(Some(value))
}

/// When the change went live: `value`, or `now_ns` when there is none. A
/// time before 2000 or further ahead of the clock than two honest clocks
/// differ is refused, as the sightings rollup leaves such a span out.
fn changed_at(value: Option<i64>, now_ns: i64) -> Result<i64, ApiError> {
    let at = value.unwrap_or(now_ns);
    let skew = i64::try_from(CLOCK_SKEW.as_nanos()).unwrap_or(i64::MAX);
    if at < EARLIEST_SIGHT_NS || at > now_ns.saturating_add(skew) {
        return Err(bad_request(format!(
            "changed_at_ns must lie between 2000-01-01 and {} minutes ahead of the clock of the \
             daemon",
            CLOCK_SKEW.as_secs() / 60
        )));
    }
    Ok(at)
}

/// Who records the change: the user of the token, or, while auth is open,
/// the `by` of the body, which must then name someone.
fn recorder(principal: &Principal, by: Option<String>) -> Result<String, ApiError> {
    if let Some(user) = principal.actor() {
        return Ok(user);
    }
    bounded("by", by)?.ok_or_else(|| bad_request("'by' must not be empty"))
}

/// The change `request` records, as `principal` at `now_ns`, under `id`.
fn change_of(
    request: RecordChange,
    principal: &Principal,
    now_ns: i64,
    id: String,
) -> Result<ServiceChange, ApiError> {
    let environment = bounded("environment", request.environment)?;
    check_environment(principal, environment.as_deref())?;
    Ok(ServiceChange {
        id,
        service: required("service", request.service)?,
        environment,
        version: version("version", Some(request.version))?
            .ok_or_else(|| bad_request("version must not be empty"))?,
        previous_version: version("previous_version", request.previous_version)?,
        changed_at_ns: changed_at(request.changed_at_ns, now_ns)?,
        source: request.source,
        reference: bounded("reference", request.reference)?,
        substantive: request.substantive,
        recorded_by: recorder(principal, request.by)?,
        recorded_at_ns: now_ns,
    })
}

/// `POST /api/changes`: see the module docs.
pub(crate) async fn record(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<RecordChange>,
) -> Result<(StatusCode, Json<ServiceChange>), ApiError> {
    let id = uuid::Uuid::new_v4().to_string();
    let change = change_of(request, &principal, now_ns(), id)?;
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "service changes are not wired (no ingest handle)",
        ));
    };
    let row = change.clone();
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer
                .record_service_change(&row)
                .map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `GET /api/changes`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ChangesQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let Query(q) = query.map_err(|e| bad_request(format!("invalid query: {e}")))?;
    let envs = envs_for(&principal, bounded("environment", q.environment)?)?;
    if q.from.zip(q.to).is_some_and(|(from, to)| from > to) {
        return Err(bad_request("from must not be later than to"));
    }
    let filter = ChangeFilter {
        service: bounded("service", q.service)?,
        envs,
        from_ns: q.from,
        to_ns: q.to,
    };
    let limit = row_limit(q.limit);
    let mut changes = with_reader(&state.db_path, move |reader| {
        reader
            .service_changes(&filter, limit + 1)
            .map_err(|e| e.to_string())
    })
    .await?;
    let page = usize::try_from(limit).map_err(|e| internal(e.to_string()))?;
    let truncated = changes.len() > page;
    changes.truncate(page);
    Ok(Json(json!({
        "count": changes.len(),
        "changes": changes,
        "truncated": truncated,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: i64 = 1_000_000_000;

    #[test]
    fn a_change_goes_live_between_2000_and_five_minutes_ahead_of_the_clock() {
        let now = 1_795_000_000 * NS;
        let latest = now + 300 * NS;
        assert_eq!(changed_at(None, now).ok(), Some(now));
        assert_eq!(changed_at(Some(latest), now).ok(), Some(latest));
        assert!(changed_at(Some(latest + 1), now).is_err());
        assert_eq!(
            changed_at(Some(EARLIEST_SIGHT_NS), now).ok(),
            Some(EARLIEST_SIGHT_NS)
        );
        assert!(changed_at(Some(EARLIEST_SIGHT_NS - 1), now).is_err());
        assert_eq!(
            changed_at(Some(i64::MAX), i64::MAX).ok(),
            Some(i64::MAX),
            "a clock at the end of time still takes its own time"
        );
    }

    #[test]
    fn a_text_is_trimmed_and_held_to_256_bytes_without_control_characters() {
        let edge = "é".repeat(128);
        assert_eq!(
            bounded("f", Some(format!(" {edge} "))).ok(),
            Some(Some(edge))
        );
        assert!(bounded("f", Some(format!("{}x", "é".repeat(128)))).is_err());
        assert!(bounded("f", Some("a\u{7f}b".into())).is_err());
        assert_eq!(bounded("f", Some(" \t ".into())).ok(), Some(None));
        assert_eq!(bounded("f", None).ok(), Some(None));
        assert!(required("f", "  ".into()).is_err());
        assert_eq!(required("f", " a ".into()).ok(), Some("a".into()));
    }

    #[test]
    fn with_auth_on_the_user_records_the_change_and_its_by_is_not_read() {
        let user = Principal {
            synthetic: false,
            username: "deployer".into(),
            ..Principal::synthetic()
        };
        assert_eq!(recorder(&user, None).ok(), Some("deployer".into()));
        assert_eq!(
            recorder(&user, Some("x".repeat(300))).ok(),
            Some("deployer".into())
        );
        let open = Principal::synthetic();
        assert_eq!(
            recorder(&open, Some(" bot ".into())).ok(),
            Some("bot".into())
        );
        assert!(recorder(&open, None).is_err());
    }
}
