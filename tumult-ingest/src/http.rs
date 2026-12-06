//! OTLP/HTTP endpoints (what smedja's exporter talks).
//!
//! `POST /v1/traces|/v1/metrics|/v1/logs` accept `application/x-protobuf`
//! bodies carrying the OTLP export requests, decode them with prost, and
//! funnel the resulting rows into the single-writer channel. Protobuf is
//! the only encoding read: a body of another `Content-Type`, JSON
//! included, is `415`, and a body without one is read as protobuf.
//!
//! A path under `/v1` that no route takes is `404`, and a method that a
//! route does not take is `405`, both in the JSON error shape of the API
//! (`{"error": ...}`): a sender with a wrong path sees an error, never a
//! success.
//!
//! A body may be sent as it is or with `Content-Encoding: gzip` (what the
//! Collector's `otlphttp` exporter does by default). A gzip body may expand
//! to 4 MiB, as a message may on gRPC; one that expands to more is `413`.
//! Any other encoding is `415`, with `Accept-Encoding: gzip` in the answer.
//! The body as it is sent, compressed or not, is at most
//! [`MAX_BODY_BYTES`] (4 MiB too); a larger one is `413` before it is read.
//!
//! When an ingest token is configured (`KRONIKA_INGEST_TOKEN`), every
//! `/v1/*` route requires `Authorization: Bearer <token>`; non-`/v1` routes
//! pass through. The daemon's `/healthz`, `/readyz` and `/metrics` live on
//! tumultd's ops router (behind the API auth middleware), not here.

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use axum::{Json, Router};
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::metrics::v1::{
    ExportMetricsPartialSuccess, ExportMetricsServiceRequest, ExportMetricsServiceResponse,
};
use opentelemetry_proto::tonic::collector::trace::v1::{
    ExportTraceServiceRequest, ExportTraceServiceResponse,
};
use prost::Message;
use std::net::SocketAddr;

use crate::error::{IngestError, WriteFailed};
use crate::writer::{Batch, IngestWriter};

mod encoding;

use encoding::Refusal;

/// The most an OTLP/HTTP body may be, on the wire and expanded: 4 MiB,
/// what tonic takes as one message on the gRPC services. One bound, so a
/// body sent as it is may be as large as a gzip body may expand to.
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Build the HTTP router (OTLP/HTTP), unauthenticated.
pub fn router(ingest: IngestWriter) -> Router {
    router_with_token(ingest, None)
}

/// Build the HTTP router; when `ingest_token` is `Some`, every `/v1/*`
/// route requires `Authorization: Bearer <token>` (constant-time compare).
pub fn router_with_token(ingest: IngestWriter, ingest_token: Option<String>) -> Router {
    let router = Router::new()
        .route("/v1/traces", post(traces))
        .route("/v1/metrics", post(metrics))
        .route("/v1/logs", post(logs))
        .route("/v1", any(no_route))
        .route("/v1/", any(no_route))
        .route("/v1/{*unrouted}", any(no_route))
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES));
    let router = match ingest_token {
        Some(token) => router.layer(middleware::from_fn_with_state(
            std::sync::Arc::new(format!("Bearer {token}")),
            require_bearer,
        )),
        None => router,
    };
    router.with_state(ingest)
}

/// Bearer-token guard for `/v1` and every path below it, routes or not:
/// a sender without the token learns nothing about which paths exist.
/// Every other path passes through. The fail-closed startup guard that
/// refuses a token-less non-loopback bind lives on
/// [`crate::Config::ensure_ingest_auth`].
async fn require_bearer(
    State(expected): State<std::sync::Arc<String>>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    if path == "/v1" || path.starts_with("/v1/") {
        let presented = req
            .headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok());
        let authorized = presented.is_some_and(|v| tumult_auth::constant_time_eq(v, &expected));
        if !authorized {
            let peer = req
                .extensions()
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(peer)| peer.ip());
            crate::log_guard::warn_rejected("http", presented.is_some(), peer);
            return status_response(StatusCode::UNAUTHORIZED, "unauthorized".into());
        }
    }
    next.run(req).await
}

async fn traces(State(ingest): State<IngestWriter>, headers: HeaderMap, body: Bytes) -> Response {
    let request = match encoding::message::<ExportTraceServiceRequest>(&headers, body).await {
        Ok(request) => request,
        Err(refusal) => return refused(refusal),
    };
    let spans = tumult_otlp::trace_request_to_spans(&request);
    match ingest.write(Batch::Spans(spans)).await {
        Ok(()) => protobuf(ExportTraceServiceResponse::default()),
        Err(e) => server_error(e),
    }
}

async fn metrics(State(ingest): State<IngestWriter>, headers: HeaderMap, body: Bytes) -> Response {
    let request = match encoding::message::<ExportMetricsServiceRequest>(&headers, body).await {
        Ok(request) => request,
        Err(refusal) => return refused(refusal),
    };
    let rows = tumult_otlp::metrics_request_to_rows(&request);
    let response = metrics_response(rows.rejected_data_points);
    match ingest.write(Batch::Metrics(rows)).await {
        Ok(()) => protobuf(response),
        Err(e) => server_error(e),
    }
}

async fn logs(State(ingest): State<IngestWriter>, headers: HeaderMap, body: Bytes) -> Response {
    let request = match encoding::message::<ExportLogsServiceRequest>(&headers, body).await {
        Ok(request) => request,
        Err(refusal) => return refused(refusal),
    };
    match ingest.export_logs(&request).await {
        Ok(answer) => protobuf(answer),
        Err(e) => server_error(e),
    }
}

/// The answer to a body that was not read: which status, and words the
/// operator of the sender can act on.
fn refused(refusal: Refusal) -> Response {
    match refusal {
        Refusal::Malformed(message) => status_response(StatusCode::BAD_REQUEST, message),
        Refusal::TooLarge => status_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "the body expands to more than {} bytes",
                encoding::MAX_DECODED_BYTES
            ),
        ),
        Refusal::Unsupported(named) => unsupported_encoding(&named),
        Refusal::NotProtobuf(named) => not_protobuf(&named),
        Refusal::Failed(error) => {
            tracing::error!(
                name: "ingest.http.decode_failed",
                { error.message = error.as_str() },
                "an OTLP/HTTP body could not be expanded"
            );
            status_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the body could not be read".into(),
            )
        }
    }
}

/// `415`, with the encoding the daemon does read in `Accept-Encoding`.
fn unsupported_encoding(named: &str) -> Response {
    let mut response = status_response(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        format!("unsupported content encoding {named:?}: send gzip or no encoding"),
    );
    response.headers_mut().insert(
        header::ACCEPT_ENCODING,
        header::HeaderValue::from_static("gzip"),
    );
    response
}

/// `415` for a body that is not protobuf. The OTLP/HTTP spec has the
/// `Status` of an error answer in the encoding of the request: a request
/// in JSON gets it in JSON, any other gets it in protobuf, the one the
/// daemon speaks. The code is the one [`status_response`] gives a `415`.
fn not_protobuf(named: &str) -> Response {
    let status = StatusCode::UNSUPPORTED_MEDIA_TYPE;
    let message = format!(
        "OTLP/HTTP takes protobuf only: send Content-Type: application/x-protobuf, not {named:?}"
    );
    if !named.eq_ignore_ascii_case("application/json") {
        return status_response(status, message);
    }
    let code = tonic::Code::Unimplemented as i32;
    let body = serde_json::json!({ "code": code, "message": message });
    (status, Json(body)).into_response()
}

/// `404` in the JSON error shape of the API, for a path under `/v1` that
/// no route takes. It names the routes there are.
async fn no_route(method: Method, uri: Uri) -> Response {
    let message = format!(
        "no route for {method} {}; OTLP/HTTP takes POST /v1/traces, /v1/metrics and /v1/logs",
        uri.path()
    );
    json_error(StatusCode::NOT_FOUND, message)
}

/// `405` in the JSON error shape of the API, for a method that an OTLP
/// route does not take. The router adds `Allow: POST`.
async fn method_not_allowed(method: Method, uri: Uri) -> Response {
    let message = format!("{method} is not allowed on {}", uri.path());
    json_error(StatusCode::METHOD_NOT_ALLOWED, message)
}

/// The JSON error shape of the API: `{"error": message}`.
fn json_error(status: StatusCode, message: String) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

fn protobuf(message: impl Message) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/x-protobuf")],
        message.encode_to_vec(),
    )
        .into_response()
}

pub(crate) fn metrics_response(rejected: i64) -> ExportMetricsServiceResponse {
    ExportMetricsServiceResponse {
        partial_success: (rejected > 0).then(|| ExportMetricsPartialSuccess {
            rejected_data_points: rejected,
            error_message: "exponential histograms and summaries are not supported".into(),
        }),
    }
}

// google.rpc.Status wire format used by OTLP error responses.
#[derive(prost::Message)]
struct OtlpStatus {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
}

fn status_response(status: StatusCode, message: String) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/x-protobuf")],
        OtlpStatus {
            code: match status {
                StatusCode::BAD_REQUEST => tonic::Code::InvalidArgument as i32,
                StatusCode::UNAUTHORIZED => tonic::Code::Unauthenticated as i32,
                StatusCode::FORBIDDEN => tonic::Code::PermissionDenied as i32,
                StatusCode::TOO_MANY_REQUESTS | StatusCode::PAYLOAD_TOO_LARGE => {
                    tonic::Code::ResourceExhausted as i32
                }
                StatusCode::UNSUPPORTED_MEDIA_TYPE => tonic::Code::Unimplemented as i32,
                StatusCode::SERVICE_UNAVAILABLE => tonic::Code::Unavailable as i32,
                _ => tonic::Code::Internal as i32,
            },
            message,
        }
        .encode_to_vec(),
    )
        .into_response()
}

fn server_error(e: IngestError) -> axum::response::Response {
    tracing::error!(error = %e, "OTLP write failed");
    status_response(WriteFailed::HTTP, WriteFailed::MESSAGE.into())
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceResponse;
    use opentelemetry_proto::tonic::metrics::v1::{
        metric, ExponentialHistogram, ExponentialHistogramDataPoint, Gauge, Metric,
        NumberDataPoint, ResourceMetrics, ScopeMetrics, Summary, SummaryDataPoint,
    };

    #[tokio::test]
    async fn error_status_codes_and_messages_are_safe() {
        for (status, code) in [
            (StatusCode::BAD_REQUEST, 3),
            (StatusCode::UNAUTHORIZED, 16),
            (StatusCode::INTERNAL_SERVER_ERROR, 13),
            (StatusCode::SERVICE_UNAVAILABLE, 14),
        ] {
            let response = status_response(status, "safe".into());
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            assert_eq!(OtlpStatus::decode(body).unwrap().code, code);
        }
        let response = server_error(IngestError::Channel(
            "database path /private/customer-secret".into(),
        ));
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let message = OtlpStatus::decode(body).unwrap().message;
        assert!(!message.contains("customer-secret"));
    }

    #[tokio::test]
    async fn protobuf_success_and_rejection_counts() {
        let dir = tempfile::tempdir().unwrap();
        let store = tumult_lake::Store::open(&dir.path().join("db")).unwrap();
        let (ingest, task) = IngestWriter::spawn(store.writer().unwrap(), 4);
        let empty = metrics(State(ingest.clone()), HeaderMap::new(), Bytes::new())
            .await
            .into_response();
        assert_eq!(empty.headers()["content-type"], "application/x-protobuf");
        let body = axum::body::to_bytes(empty.into_body(), 4096).await.unwrap();
        assert!(ExportMetricsServiceResponse::decode(body)
            .unwrap()
            .partial_success
            .is_none());
        let request = ExportMetricsServiceRequest {
            resource_metrics: vec![ResourceMetrics {
                scope_metrics: vec![ScopeMetrics {
                    metrics: vec![
                        Metric {
                            name: "supported".into(),
                            data: Some(metric::Data::Gauge(Gauge {
                                data_points: vec![NumberDataPoint {
                                    time_unix_nano: 1,
                                    value: Some(opentelemetry_proto::tonic::metrics::v1::number_data_point::Value::AsDouble(4.2)),
                                    ..Default::default()
                                }],
                            })),
                            ..Default::default()
                        },
                        Metric {
                            data: Some(metric::Data::ExponentialHistogram(ExponentialHistogram {
                                data_points: vec![ExponentialHistogramDataPoint::default()],
                                ..Default::default()
                            })),
                            ..Default::default()
                        },
                        Metric {
                            data: Some(metric::Data::Summary(Summary {
                                data_points: vec![
                                    SummaryDataPoint::default(),
                                    SummaryDataPoint::default(),
                                ],
                            })),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let response = metrics(
            State(ingest.clone()),
            HeaderMap::new(),
            Bytes::from(request.encode_to_vec()),
        )
        .await
        .into_response();
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let partial = ExportMetricsServiceResponse::decode(body)
            .unwrap()
            .partial_success
            .unwrap();
        assert_eq!(partial.rejected_data_points, 3);
        assert!(!partial.error_message.is_empty());
        assert_eq!(
            store
                .read_only()
                .unwrap()
                .query_json_rows("SELECT count(*) AS n FROM metric_gauges")
                .unwrap()[0]["n"],
            1
        );
        drop(ingest);
        task.await.unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn serve_with_token() -> std::net::SocketAddr {
        let ingest = IngestWriter::stopped_for_test();
        let app = router_with_token(ingest, Some("kro_secret".into()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // As the daemon serves it: with the peer address of each call.
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        addr
    }

    #[tokio::test]
    async fn rejected_bearer_is_logged_at_warn_without_its_contents() {
        let addr = serve_with_token().await;
        let (logs, _guard) = crate::test_logs::capture();
        let client = reqwest::Client::new();
        let response = client
            .post(format!("http://{addr}/v1/traces"))
            .header("authorization", "Bearer kro_other")
            .body(Vec::new())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let text = logs.text();
        assert!(
            text.contains("WARN") && text.contains("ingest bearer token rejected"),
            "{text}"
        );
        assert!(text.contains("presented=true"), "{text}");
        assert!(text.contains(" peer=127.0.0.1 "), "{text}");
        assert!(!text.contains("kro_other") && !text.contains("kro_secret"));

        // A flood of them is summarised, not repeated.
        for _ in 0..100 {
            client
                .post(format!("http://{addr}/v1/traces"))
                .body(Vec::new())
                .send()
                .await
                .unwrap();
        }
        let lines = logs.text().matches("ingest bearer token rejected").count();
        assert!((1..=20).contains(&lines), "{lines} warnings");
    }

    /// A batch the store refuses is a 503 with the OTLP status
    /// UNAVAILABLE, nothing of it is stored, and the same body sent again
    /// once the cause is gone is stored once.
    #[tokio::test]
    async fn a_batch_the_store_refuses_is_a_503_and_stored_once_when_sent_again() {
        use crate::test_store;

        let dir = tempfile::tempdir().unwrap();
        let store = tumult_lake::Store::open(&dir.path().join("db")).unwrap();
        let (ingest, _task) = IngestWriter::spawn(store.writer().unwrap(), 4);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(ingest.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let body = test_store::sum_and_gauge().encode_to_vec();
        let send = || {
            reqwest::Client::new()
                .post(format!("http://{addr}/v1/metrics"))
                .header("content-type", "application/x-protobuf")
                .body(body.clone())
                .send()
        };

        test_store::hide_gauges(&ingest).await;
        let response = send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
        let status = OtlpStatus::decode(response.bytes().await.unwrap()).unwrap();
        assert_eq!(status.code, tonic::Code::Unavailable as i32);
        assert_eq!(status.message, "telemetry write failed");

        test_store::restore_gauges(&ingest).await;
        assert_eq!(test_store::stored(&store), (0, 0));
        let response = send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(test_store::stored(&store), (1, 1));
    }

    /// The OTLP routes on a loopback port, writing to a lake in a temp
    /// dir, guarded by `token` as `KRONIKA_INGEST_TOKEN` guards them.
    async fn serve_on_a_lake(
        token: Option<&str>,
    ) -> (String, tempfile::TempDir, tumult_lake::Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = tumult_lake::Store::open(&dir.path().join("db")).unwrap();
        let (ingest, _task) = IngestWriter::spawn(store.writer().unwrap(), 4);
        let app = router_with_token(ingest, token.map(str::to_owned))
            .into_make_service_with_connect_info::<SocketAddr>();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, dir, store)
    }

    /// `method url` with an OTLP metrics body, and a `Content-Type` and a
    /// bearer token when given.
    async fn send(
        method: &str,
        url: &str,
        content_type: Option<&str>,
        token: Option<&str>,
    ) -> reqwest::Response {
        let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
        let mut request = reqwest::Client::new()
            .request(method, url)
            .body(crate::test_store::sum_and_gauge().encode_to_vec());
        if let Some(content_type) = content_type {
            request = request.header("content-type", content_type);
        }
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        request.send().await.unwrap()
    }

    /// The `error` of an answer in the JSON error shape of the API.
    async fn json_error(response: reqwest::Response) -> String {
        assert_eq!(response.headers()["content-type"], "application/json");
        let body: serde_json::Value = response.json().await.unwrap();
        body["error"].as_str().unwrap().to_owned()
    }

    /// The OTLP/HTTP spec has an error answer carry a `Status` in the
    /// encoding of the request: a JSON request gets it as JSON, any other
    /// type as protobuf. Nothing of the body is stored.
    #[tokio::test]
    async fn a_body_that_is_not_protobuf_is_refused_with_415_that_says_protobuf_only() {
        let (base, _dir, store) = serve_on_a_lake(None).await;

        let url = format!("{base}/v1/traces");
        let response = send("POST", &url, Some("application/json"), None).await;
        assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(response.headers()["content-type"], "application/json");
        let status: serde_json::Value = response.json().await.unwrap();
        assert_eq!(status["code"], tonic::Code::Unimplemented as i32);
        let message = status["message"].as_str().unwrap();
        assert!(message.contains("protobuf only"), "{message}");
        assert!(message.contains("application/json"), "{message}");

        for (route, content_type) in [
            ("/v1/metrics", "text/plain"),
            ("/v1/logs", "application/xml"),
        ] {
            let url = format!("{base}{route}");
            let response = send("POST", &url, Some(content_type), None).await;
            assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
            assert_eq!(response.headers()["content-type"], "application/x-protobuf");
            let status = OtlpStatus::decode(response.bytes().await.unwrap()).unwrap();
            assert_eq!(status.code, tonic::Code::Unimplemented as i32);
            assert!(
                status.message.contains("protobuf only"),
                "{}",
                status.message
            );
            assert!(status.message.contains(content_type), "{}", status.message);
        }
        assert_eq!(crate::test_store::stored(&store), (0, 0));
    }

    /// The type is read without regard to case or parameters, and a body
    /// without one is protobuf, as it always was.
    #[tokio::test]
    async fn a_protobuf_body_is_read_with_its_content_type_in_any_case_or_without_one() {
        let (base, _dir, store) = serve_on_a_lake(None).await;
        let url = format!("{base}/v1/metrics");
        for (sent, content_type) in [
            (1, Some("application/x-protobuf")),
            (2, Some("Application/X-Protobuf; proto=opentelemetry")),
            (3, Some("")),
            (4, None),
        ] {
            let response = send("POST", &url, content_type, None).await;
            assert_eq!(response.status(), StatusCode::OK, "{content_type:?}");
            let stored = crate::test_store::stored(&store);
            assert_eq!(stored, (sent, sent), "{content_type:?}");
        }
    }

    /// Paths under `/v1` that no route takes: the prefix, a trailing slash
    /// after it and after a route, a near miss and a path below a route.
    const UNKNOWN: [&str; 5] = ["/v1", "/v1/", "/v1/trace", "/v1/traces/", "/v1/traces/x"];

    #[tokio::test]
    async fn a_path_under_v1_that_no_route_takes_answers_404_in_the_json_shape() {
        let (base, _dir, store) = serve_on_a_lake(None).await;
        for method in ["POST", "GET", "PUT"] {
            for path in UNKNOWN {
                let url = format!("{base}{path}");
                let response = send(method, &url, Some("application/x-protobuf"), None).await;
                assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
                let error = json_error(response).await;
                assert!(error.contains(path), "{method} {path}: {error}");
                assert!(error.contains("/v1/traces"), "{method} {path}: {error}");
            }
        }
        assert_eq!(crate::test_store::stored(&store), (0, 0));
    }

    #[tokio::test]
    async fn an_otlp_route_answers_405_in_the_json_shape_for_a_method_it_does_not_take() {
        let (base, _dir, _store) = serve_on_a_lake(None).await;
        for (method, path) in [
            ("GET", "/v1/traces"),
            ("PUT", "/v1/metrics"),
            ("DELETE", "/v1/logs"),
        ] {
            let response = send(method, &format!("{base}{path}"), None, None).await;
            assert_eq!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}"
            );
            assert_eq!(response.headers()["allow"], "POST", "{method} {path}");
            let error = json_error(response).await;
            assert!(error.contains(method), "{method} {path}: {error}");
            assert!(error.contains(path), "{method} {path}: {error}");
        }
    }

    /// With an ingest token, a sender without it learns nothing about which
    /// paths exist: an unknown path is a 401, as a route is.
    #[tokio::test]
    async fn with_an_ingest_token_an_unknown_path_is_401_without_it_and_404_with_it() {
        let (base, _dir, _store) = serve_on_a_lake(Some("kro_secret")).await;
        for path in UNKNOWN {
            let url = format!("{base}{path}");
            let response = send("POST", &url, None, None).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
            let response = send("POST", &url, None, Some("kro_secret")).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert!(json_error(response).await.contains(path), "{path}");
        }
        let url = format!("{base}/v1/traces");
        let response = send("GET", &url, None, None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = send("GET", &url, None, Some("kro_secret")).await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }
}
