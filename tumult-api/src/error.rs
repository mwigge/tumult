//! JSON error-response helpers shared by the HTTP handlers: one idiom
//! crate-wide — `(StatusCode, Json({"error": msg}))` wrapped in a small [`ApiError`].
//! (`sql_util::internal` covers the 500 case, where the client gets a
//! fixed generic body and the detail is logged server-side.)

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use tumult_lake::{Refusal, StoreError, StoreErrorKind};

/// A small error value that preserves the original HTTP response verbatim.
#[derive(Debug)]
pub struct ApiError(Box<Response>);

impl From<Response> for ApiError {
    fn from(response: Response) -> Self {
        Self(Box::new(response))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        *self.0
    }
}

fn error(status: StatusCode, msg: impl Into<String>) -> ApiError {
    let msg: String = msg.into();
    (status, Json(json!({"error": msg}))).into_response().into()
}

/// 400 JSON error response. Client errors are always safe to detail: the
/// message describes the request, never store internals.
pub(crate) fn bad_request(msg: impl Into<String>) -> ApiError {
    error(StatusCode::BAD_REQUEST, msg)
}

/// 400 with a `reason` a client can act on without reading the message.
pub(crate) fn bad_request_because(reason: &str, msg: impl Into<String>) -> ApiError {
    let msg: String = msg.into();
    let body = json!({"error": msg, "reason": reason});
    (StatusCode::BAD_REQUEST, Json(body)).into_response().into()
}

/// 403 JSON error response (the requested environment/role is outside the
/// principal's scopes).
pub(crate) fn forbidden(msg: impl Into<String>) -> ApiError {
    error(StatusCode::FORBIDDEN, msg)
}

/// 404 JSON error response.
pub(crate) fn not_found(msg: impl Into<String>) -> ApiError {
    error(StatusCode::NOT_FOUND, msg)
}

/// 409 JSON error response (the request conflicts with current state).
pub(crate) fn conflict(msg: impl Into<String>) -> ApiError {
    error(StatusCode::CONFLICT, msg)
}

/// 422 JSON error response (a field the request names is not one the
/// route knows).
pub(crate) fn unprocessable(msg: impl Into<String>) -> ApiError {
    error(StatusCode::UNPROCESSABLE_ENTITY, msg)
}

/// 503 JSON error response (the endpoint is not wired to the daemon's
/// writer/queue).
pub(crate) fn unavailable(msg: impl Into<String>) -> ApiError {
    error(StatusCode::SERVICE_UNAVAILABLE, msg)
}

/// The answer for an error of the lake: 409 for a refused change or a
/// change that conflicts with stored data, 403 for a self-approval and 404
/// for a missing row. Anything else is a 500, with the detail in the log
/// only.
///
/// A refused run transition is a 409 and not a 422: the request itself is
/// valid, but the run has moved on since the client read it.
pub(crate) fn store_error(error: StoreError) -> ApiError {
    if matches!(
        error,
        StoreError::Refused {
            reason: Refusal::SelfApproval { .. }
        }
    ) {
        return forbidden(error.to_string());
    }
    match error.kind() {
        StoreErrorKind::Refused => conflict(error.to_string()),
        StoreErrorKind::NotFound => not_found(error.to_string()),
        StoreErrorKind::Constraint | StoreErrorKind::Conflict => {
            // The message of the store names tables and values.
            tracing::warn!(error = %error, "a write conflicts with stored data");
            conflict("the change conflicts with stored data")
        }
        _ => crate::sql_util::internal(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_lake::approvals::{decision, ApprovalDecision, ApprovalRequest};
    use tumult_lake::{NewRun, StoreError, Writer};

    /// The status and the body that `error` answers with.
    async fn answer(error: StoreError) -> (StatusCode, serde_json::Value) {
        let response = store_error(error).into_response();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    fn decide(writer: &Writer, approver: &str, run_id: &str) -> StoreError {
        writer
            .insert_approval_decision(&ApprovalDecision {
                run_id: run_id.into(),
                approver: approver.into(),
                decision: decision::APPROVED.into(),
                note: None,
                decided_at_ns: 2,
            })
            .unwrap_err()
    }

    /// Each error is made for real on a lake in a temp dir.
    #[tokio::test]
    async fn a_store_error_answers_with_the_status_of_its_kind() {
        let dir = tempfile::tempdir().unwrap();
        let store = tumult_lake::Store::open(&dir.path().join("lake.duckdb")).unwrap();
        let writer = store.writer().unwrap();
        writer
            .insert_approval_request(&ApprovalRequest {
                run_id: "run-1".into(),
                tier: "T1".into(),
                pin_hash: "pin".into(),
                env: "dev".into(),
                target: None,
                quorum_required: 1,
                requested_by: "ada".into(),
                requested_at_ns: 1,
                expires_at_ns: 9,
            })
            .unwrap();
        writer
            .insert_run(&NewRun {
                id: "run-2".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .unwrap();
        writer.claim_run("run-2").unwrap();

        let (status, body) = answer(
            writer
                .execute("INSERT INTO schema_meta VALUES ('version', 1)", [])
                .unwrap_err(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            json!({"error": "the change conflicts with stored data"})
        );

        let (status, body) = answer(writer.claim_run("run-2").unwrap_err()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body["error"].as_str().unwrap().contains("run-2"), "{body}");

        let (status, body) = answer(decide(&writer, "ada", "run-1")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(
            body["error"].as_str().unwrap().contains("self-approval"),
            "{body}"
        );

        writer
            .insert_approval_decision(&ApprovalDecision {
                run_id: "run-1".into(),
                approver: "bo".into(),
                decision: decision::APPROVED.into(),
                note: None,
                decided_at_ns: 2,
            })
            .unwrap();
        let (status, body) = answer(decide(&writer, "bo", "run-1")).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(
            body["error"].as_str().unwrap().contains("already decided"),
            "{body}"
        );

        let (status, body) = answer(decide(&writer, "bo", "run-9")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("no approval request"),
            "{body}"
        );

        let (status, body) = answer(
            writer
                .execute("SELECT count(*) FROM no_such_table", [])
                .unwrap_err(),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, json!({"error": "internal error"}));
    }

    #[tokio::test]
    async fn api_error_is_small_and_preserves_the_complete_response() {
        assert_eq!(
            std::mem::size_of::<ApiError>(),
            std::mem::size_of::<usize>()
        );
        let mut original = (
            StatusCode::CONFLICT,
            [("x-request-id", "request-42")],
            "unchanged body",
        )
            .into_response();
        original.extensions_mut().insert(42_u64);
        let response = ApiError::from(original).into_response();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(response.headers()["x-request-id"], "request-42");
        assert_eq!(response.extensions().get::<u64>(), Some(&42));
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"unchanged body");
    }
}
