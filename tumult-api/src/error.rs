//! JSON error-response helpers shared by the HTTP handlers: one idiom
//! crate-wide — `(StatusCode, Json({"error": msg}))` wrapped in a small [`ApiError`].
//! (`sql_util::internal` covers the 500 case, where the client gets a
//! fixed generic body and the detail is logged server-side.)
//!
//! The answers that no handler gives have the same shape: [`no_route`]
//! for a path that no route takes, [`method_not_allowed`] for a method
//! that a path does not take, and [`json_refusals`] for a body, a query
//! or a path that an extractor refuses.

use axum::body::Body;
use axum::extract::{MatchedPath, Request};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use serde_json::json;
use tumult_lake::{Refusal, StoreError, StoreErrorKind};

/// The prefixes that the daemon keeps for its routes behind the API's
/// auth: the API, the live report and the ops paths. `/v1` has its own,
/// on the ingest router.
const RESERVED: [&str; 5] = ["/api", "/report", "/healthz", "/readyz", "/metrics"];

/// The catch-all segment of the routes that `with_unrouted` adds.
const UNROUTED: &str = "{*unrouted}";

/// The most of a plain-text refusal that is read to wrap it. The
/// refusals of axum name a field and a place in far fewer bytes.
const REFUSAL_BYTES: usize = 16 * 1024;

/// `router` with routes that answer [`no_route`] for every method: on
/// `/api` itself, and on `<prefix>/` and every path below it that no
/// other route takes, for each reserved prefix. Without them, the daemon
/// answers such a path with the web page.
pub(crate) fn with_unrouted<S>(router: Router<S>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let router = router.route("/api", any(no_route));
    RESERVED.iter().fold(router, |router, prefix| {
        router
            .route(&format!("{prefix}/"), any(no_route))
            .route(&format!("{prefix}/{UNROUTED}"), any(no_route))
    })
}

/// Whether the router took `req` to a route of `with_unrouted`. Such a
/// route reads nothing, so no role or scope applies to it.
pub(crate) fn is_unrouted(req: &Request) -> bool {
    req.extensions()
        .get::<MatchedPath>()
        .is_some_and(|matched| is_unrouted_template(matched.as_str()))
}

/// Whether `template` is the path of a route of `with_unrouted`.
fn is_unrouted_template(template: &str) -> bool {
    if template == "/api" {
        return true;
    }
    RESERVED.iter().any(|prefix| {
        template
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| rest.is_empty() || rest == UNROUTED)
    })
}

/// 404 in the JSON error shape: no route takes this path.
pub async fn no_route(method: Method, uri: Uri) -> Response {
    not_found(format!("no route for {method} {}", uri.path())).into_response()
}

/// 405 in the JSON error shape: the path does not take this method. The
/// router adds `Allow` with the methods it takes.
pub async fn method_not_allowed(method: Method, uri: Uri) -> Response {
    let msg = format!("{method} is not allowed on {}", uri.path());
    error(StatusCode::METHOD_NOT_ALLOWED, msg).into_response()
}

/// Answers every refusal in the JSON error shape, in one place. The
/// extractors of axum (`Json`, `Query`, `Path`, `Bytes`) refuse a body, a
/// query or a path that they cannot read with a client error in plain
/// text, and the text names the field. This keeps the status and the
/// words, and puts the words in `error`. Any other answer passes as it is.
pub async fn json_refusals(req: Request, next: Next) -> Response {
    let response = next.run(req).await;
    if !is_plain_client_error(&response) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let reason = refusal_text(parts.status, body).await;
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    let body = Body::from(json!({ "error": reason }).to_string());
    Response::from_parts(parts, body)
}

/// Whether `response` is a client error with a plain-text body.
fn is_plain_client_error(response: &Response) -> bool {
    response.status().is_client_error()
        && response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/plain"))
}

/// The words of a plain-text refusal. A refusal without words, or with
/// more than [`REFUSAL_BYTES`], says the name of its status.
async fn refusal_text(status: StatusCode, body: Body) -> String {
    let named = status.canonical_reason().unwrap_or("refused").to_owned();
    let bytes = match axum::body::to_bytes(body, REFUSAL_BYTES).await {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::warn!(
                error.message = %e,
                "a plain-text refusal could not be read; it is answered with its status"
            );
            return named;
        }
    };
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if text.is_empty() {
        return named;
    }
    text
}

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

/// The 404 of a run that is not there. A run that the caller may not see
/// reads the same. The tour of the labs looks for the first three words.
pub(crate) fn unknown_run(id: &str) -> String {
    format!("unknown run id {id:?}. Check it, or look for the run on the page Runs")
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
/// change that conflicts with stored data, 403 for a self-approval of a run
/// or of an SLO draft and 404 for a missing row. Anything else is a 500,
/// with the detail in the log only.
///
/// A refused run transition is a 409 and not a 422: the request itself is
/// valid, but the run has moved on since the client read it.
pub(crate) fn store_error(error: StoreError) -> ApiError {
    if matches!(
        error,
        StoreError::Refused {
            reason: Refusal::SelfApproval { .. } | Refusal::SloSavedBy { .. }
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
                outside_production: false,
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
                tools: None,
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
            body["error"]
                .as_str()
                .unwrap()
                .contains("another person has to approve it"),
            "{body}"
        );

        writer
            .insert_approval_decision(&ApprovalDecision {
                run_id: "run-1".into(),
                approver: "bo".into(),
                decision: decision::APPROVED.into(),
                note: None,
                decided_at_ns: 2,
                outside_production: false,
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

    /// Routes that answer as a handler or an extractor may, behind
    /// [`json_refusals`], on a loopback port. Returns the base URL.
    async fn behind_json_refusals() -> String {
        use axum::routing::get;
        // 16 KiB of words are read, one byte more is not.
        let at_the_limit = "y".repeat(16 * 1024);
        let long = "x".repeat(16 * 1024 + 1);
        let app = Router::new()
            .route(
                "/refused",
                get(|| async {
                    let id = [("x-request-id", "request-7")];
                    (StatusCode::UNPROCESSABLE_ENTITY, id, "missing field `kind`")
                }),
            )
            .route("/empty", get(|| async { (StatusCode::BAD_REQUEST, "  ") }))
            .route(
                "/at-the-limit",
                get(|| async move { (StatusCode::BAD_REQUEST, at_the_limit) }),
            )
            .route(
                "/long",
                get(|| async move { (StatusCode::BAD_REQUEST, long) }),
            )
            .route("/ok", get(|| async { "plain success" }))
            .route(
                "/failed",
                get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "plain failure") }),
            )
            .route("/json", get(|| async { not_found("already JSON") }))
            .route(
                "/html",
                get(|| async { (StatusCode::NOT_FOUND, axum::response::Html("<p>gone</p>")) }),
            )
            .layer(axum::middleware::from_fn(json_refusals));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    /// The status, the `Content-Type`, the `x-request-id` and the body of
    /// `GET base path`.
    async fn fetch(base: &str, path: &str) -> (u16, String, String, String) {
        let resp = reqwest::get(format!("{base}{path}")).await.unwrap();
        let header = |name: &str| {
            resp.headers()
                .get(name)
                .map(|v| v.to_str().unwrap().to_owned())
                .unwrap_or_default()
        };
        let (status, kind, id) = (
            resp.status().as_u16(),
            header("content-type"),
            header("x-request-id"),
        );
        (status, kind, id, resp.text().await.unwrap())
    }

    #[tokio::test]
    async fn a_plain_text_client_error_is_answered_in_the_json_shape_with_its_status() {
        let base = behind_json_refusals().await;
        let (status, kind, id, body) = fetch(&base, "/refused").await;
        assert_eq!(status, 422);
        assert_eq!(kind, "application/json");
        assert_eq!(id, "request-7", "the other headers are kept");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body, json!({"error": "missing field `kind`"}));
        let (_, _, _, body) = fetch(&base, "/at-the-limit").await;
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"].as_str().map(str::len), Some(16 * 1024));
        for path in ["/empty", "/long"] {
            let (status, kind, _, body) = fetch(&base, path).await;
            assert_eq!(status, 400, "{path}");
            assert_eq!(kind, "application/json", "{path}");
            let body: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body, json!({"error": "Bad Request"}), "{path}");
        }
    }

    #[tokio::test]
    async fn an_answer_that_is_not_a_plain_text_client_error_passes_unchanged() {
        let base = behind_json_refusals().await;
        for (path, status, kind, body) in [
            ("/ok", 200, "text/plain; charset=utf-8", "plain success"),
            ("/failed", 500, "text/plain; charset=utf-8", "plain failure"),
            (
                "/json",
                404,
                "application/json",
                r#"{"error":"already JSON"}"#,
            ),
            ("/html", 404, "text/html; charset=utf-8", "<p>gone</p>"),
        ] {
            let answer = fetch(&base, path).await;
            assert_eq!(
                (answer.0, answer.1.as_str(), answer.3.as_str()),
                (status, kind, body),
                "{path}"
            );
        }
    }

    #[test]
    fn only_the_paths_that_with_unrouted_adds_are_unrouted() {
        for template in [
            "/api",
            "/api/",
            "/api/{*unrouted}",
            "/report/",
            "/report/{*unrouted}",
            "/healthz/",
            "/readyz/{*unrouted}",
            "/metrics/",
        ] {
            assert!(is_unrouted_template(template), "{template}");
        }
        for template in [
            "/api/overview",
            "/api/{id}",
            "/api/x/",
            "/apix/",
            "/report",
            "/healthz",
            "/metrics/{*rest}",
            "/v1/",
            "/v1/{*unrouted}",
            "/",
            "",
        ] {
            assert!(!is_unrouted_template(template), "{template}");
        }
    }
}
