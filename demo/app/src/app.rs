//! HTTP API: router, handlers, and JSON error mapping.
//!
//! Every request runs in a server span (an `OTel` span of kind `server`)
//! named by its method and route, such as `GET /orders/{id}`, with the
//! `http.request.method`, `http.route` and `http.response.status_code`
//! attributes of the `OpenTelemetry` HTTP conventions. Tumult proposes SLIs
//! from these spans. DB calls made through the [`OrderStore`] trait emit
//! child spans (see `db.rs`), and `/checkout/{id}` adds `db query`,
//! `inventory check`, and `payment` children — the richest trace in the
//! demo.
//!
//! Failures never panic: when the database is unreachable `/health` returns
//! 503 and the data endpoints return 5xx JSON errors, and the server span is
//! marked with an error status so the dashboards light up.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{MatchedPath, Path, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use rand::RngExt;
use serde_json::{json, Value};
use tracing::Instrument;

use crate::db::{random_order, record_span_error, Order, OrderStore, StoreError};

/// Budget for the `/health` DB ping; keeps probes fast while faults are active.
const HEALTH_PING_TIMEOUT: Duration = Duration::from_millis(900);

/// Budget for a data-endpoint DB operation. Bounds how long a handler can hang
/// when the database is paused/partitioned, so faults surface as 5xx (not
/// stuck requests).
const DB_OP_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn OrderStore>,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/orders", get(list_orders).post(create_order))
        .route("/orders/{id}", get(get_order))
        .route("/checkout/{id}", get(checkout))
        .route_layer(middleware::from_fn(server_span))
        .with_state(state)
}

/// Run a request in a server span named by its method and route, and
/// record the status code of the answer. A 5xx answer marks the span as an
/// error; a 4xx answer is the fault of the client and leaves it unset.
async fn server_span(request: Request, next: Next) -> Response {
    let method = request.method().as_str().to_owned();
    let route = request.extensions().get::<MatchedPath>().map_or_else(
        || request.uri().path().to_owned(),
        |path| path.as_str().to_owned(),
    );
    let name = format!("{method} {route}");
    let span = tracing::info_span!(
        "http request",
        otel.name = name.as_str(),
        otel.kind = "server",
        http.request.method = method.as_str(),
        http.route = route.as_str(),
        http.response.status_code = tracing::field::Empty,
        otel.status_code = tracing::field::Empty,
        otel.status_message = tracing::field::Empty,
    );
    let response = next.run(request).instrument(span.clone()).await;
    let status = response.status();
    span.record("http.response.status_code", i64::from(status.as_u16()));
    if status.is_server_error() {
        span.record("otel.status_code", "ERROR");
    }
    response
}

pub enum ApiError {
    NotFound(String),
    Unavailable(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::NotFound(m) => (StatusCode::NOT_FOUND, m),
            Self::Unavailable(m) => (StatusCode::SERVICE_UNAVAILABLE, m),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

/// Run a store operation under [`DB_OP_TIMEOUT`], mapping both errors and
/// timeouts to a 503 and marking the current handler span as errored.
async fn db_op<F, T>(fut: F) -> Result<T, ApiError>
where
    F: Future<Output = Result<T, StoreError>>,
{
    match tokio::time::timeout(DB_OP_TIMEOUT, fut).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => {
            record_span_error(&e.0);
            tracing::error!(error = %e.0, "database operation failed");
            Err(ApiError::Unavailable(e.0))
        }
        Err(_) => {
            let msg = "database operation timed out";
            record_span_error(msg);
            tracing::error!("{msg}");
            Err(ApiError::Unavailable(msg.to_owned()))
        }
    }
}

/// `GET /health` — 200 `{"status":"ok"}` when the DB is reachable, else 503.
/// This is the endpoint Tumult probes and the compose healthcheck hit.
async fn health(State(state): State<AppState>) -> Response {
    match tokio::time::timeout(HEALTH_PING_TIMEOUT, state.store.ping()).await {
        Ok(Ok(())) => (StatusCode::OK, Json(json!({ "status": "ok" }))).into_response(),
        Ok(Err(e)) => health_down(&e.0),
        Err(_) => health_down("database ping timed out"),
    }
}

fn health_down(message: &str) -> Response {
    record_span_error(message);
    tracing::warn!(error = %message, "health check: database unreachable");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "status": "unavailable" })),
    )
        .into_response()
}

/// `GET /orders`
async fn list_orders(State(state): State<AppState>) -> Result<Json<Vec<Order>>, ApiError> {
    let orders = db_op(state.store.list_orders()).await?;
    Ok(Json(orders))
}

/// `GET /orders/{id}`
async fn get_order(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Order>, ApiError> {
    match db_op(state.store.get_order(id)).await? {
        Some(order) => Ok(Json(order)),
        None => Err(ApiError::NotFound(format!("order {id} not found"))),
    }
}

/// `POST /orders` — inserts a randomly generated order.
async fn create_order(
    State(state): State<AppState>,
) -> Result<(StatusCode, Json<Order>), ApiError> {
    let (name, amount_cents) = random_order();
    let order = db_op(state.store.insert_order(&name, amount_cents)).await?;
    tracing::info!(order.id = order.id, name = %order.name, "order created");
    Ok((StatusCode::CREATED, Json(order)))
}

/// `GET /checkout/{id}` — the demo's showcase multi-step trace.
///
/// Server span `GET /checkout/{id}` with three child spans:
///   1. `db query`        — load the order (emits nested `db.get_order`)
///   2. `inventory check`  — simulated downstream inventory reservation
///   3. `payment`          — simulated payment authorization
///
/// A DB fault turns step 1 into a 503 with an error span status; the healthy
/// path returns 200 with a confirmation body.
async fn checkout(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    // Step 1 — load the order under an explicit "db query" span.
    let order = {
        let span = tracing::info_span!("db query", order.id = id);
        let lookup = db_op(state.store.get_order(id));
        let result = { tracing::Instrument::instrument(lookup, span).await? };
        result.ok_or_else(|| ApiError::NotFound(format!("order {id} not found")))?
    };

    // Step 2 — inventory reservation (simulated downstream work).
    let reserved = inventory_check(order.amount_cents).await;

    // Step 3 — payment authorization (simulated downstream work).
    let authorized = payment(&order.name, order.amount_cents).await;

    tracing::info!(
        order.id = order.id,
        reserved,
        authorized,
        "checkout complete"
    );
    Ok(Json(json!({
        "order_id": order.id,
        "name": order.name,
        "amount_cents": order.amount_cents,
        "inventory_reserved": reserved,
        "payment_authorized": authorized,
        "status": "confirmed",
    })))
}

/// Simulated inventory reservation. Emits an `inventory check` child span with
/// a little latency so the checkout trace has visible depth.
#[tracing::instrument(name = "inventory check")]
async fn inventory_check(amount_cents: i64) -> bool {
    tokio::time::sleep(jitter_ms(15, 45)).await;
    // Pretend very large orders are occasionally backordered.
    let reserved = amount_cents < 90_000;
    tracing::info!(reserved, "inventory checked");
    reserved
}

/// Simulated payment authorization. Emits a `payment` child span.
#[tracing::instrument(name = "payment", skip(name))]
async fn payment(name: &str, amount_cents: i64) -> bool {
    tokio::time::sleep(jitter_ms(25, 60)).await;
    tracing::info!(item = %name, amount_cents, "payment authorized");
    true
}

/// Uniformly random `base..base+span` millisecond delay.
fn jitter_ms(base: u64, span: u64) -> Duration {
    let extra = rand::rng().random_range(0..span);
    Duration::from_millis(base + extra)
}

#[cfg(test)]
mod tests {
    use std::sync::Once;

    use super::*;
    use async_trait::async_trait;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// In-memory stub standing in for Postgres.
    struct StubStore {
        orders: Vec<Order>,
        fail: bool,
    }

    impl StubStore {
        fn healthy() -> Self {
            Self {
                orders: vec![
                    Order {
                        id: 1,
                        name: "amber widget".into(),
                        amount_cents: 1299,
                        created_at: "2026-07-04 12:00:00+00".into(),
                    },
                    Order {
                        id: 2,
                        name: "cobalt rotor".into(),
                        amount_cents: 4550,
                        created_at: "2026-07-04 12:01:00+00".into(),
                    },
                ],
                fail: false,
            }
        }

        fn broken() -> Self {
            Self {
                orders: Vec::new(),
                fail: true,
            }
        }

        fn check(&self) -> Result<(), StoreError> {
            if self.fail {
                Err(StoreError("connection refused".into()))
            } else {
                Ok(())
            }
        }
    }

    #[async_trait]
    impl OrderStore for StubStore {
        async fn ping(&self) -> Result<(), StoreError> {
            self.check()
        }

        async fn list_orders(&self) -> Result<Vec<Order>, StoreError> {
            self.check()?;
            Ok(self.orders.clone())
        }

        async fn get_order(&self, id: i32) -> Result<Option<Order>, StoreError> {
            self.check()?;
            Ok(self.orders.iter().find(|o| o.id == id).cloned())
        }

        async fn insert_order(&self, name: &str, amount_cents: i64) -> Result<Order, StoreError> {
            self.check()?;
            Ok(Order {
                id: 42,
                name: name.to_owned(),
                amount_cents,
                created_at: "2026-07-04 12:02:00+00".into(),
            })
        }
    }

    fn test_router(store: StubStore) -> Router {
        every_thread_has_a_subscriber();
        router(AppState {
            store: Arc::new(store),
        })
    }

    /// Give every thread a subscriber, as `telemetry.rs` does in the app,
    /// before any test serves a request.
    ///
    /// Tracing keeps, for each callsite, whether any subscriber wants it.
    /// When a test subscriber is the only one, tracing asks the subscriber
    /// of the thread that reaches a callsite first. A test thread with no
    /// subscriber then marks the callsite as never wanted, and a span test
    /// that runs at the same time loses its spans. With a global subscriber
    /// no thread is without one, so no callsite is marked as never wanted.
    fn every_thread_has_a_subscriber() {
        static GLOBAL: Once = Once::new();
        GLOBAL.call_once(|| {
            tracing::subscriber::set_global_default(tracing_subscriber::registry())
                .expect("the tests set no other global subscriber");
        });
    }

    async fn send(router: Router, method: &str, uri: &str) -> (StatusCode, Value) {
        let response = router
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap();
        (status, value)
    }

    #[tokio::test]
    async fn health_is_200_ok_when_db_reachable() {
        let (status, body) = send(test_router(StubStore::healthy()), "GET", "/health").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({ "status": "ok" }));
    }

    #[tokio::test]
    async fn health_is_503_when_db_down() {
        let (status, body) = send(test_router(StubStore::broken()), "GET", "/health").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body, json!({ "status": "unavailable" }));
    }

    #[tokio::test]
    async fn list_orders_returns_json_array() {
        let (status, body) = send(test_router(StubStore::healthy()), "GET", "/orders").await;
        assert_eq!(status, StatusCode::OK);
        let orders = body.as_array().expect("array body");
        assert_eq!(orders.len(), 2);
        assert_eq!(orders[0]["name"], "amber widget");
        assert_eq!(orders[0]["amount_cents"], 1299);
    }

    #[tokio::test]
    async fn create_order_returns_201_with_order() {
        let (status, body) = send(test_router(StubStore::healthy()), "POST", "/orders").await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["id"], 42);
        assert!(body["name"].as_str().is_some_and(|n| !n.is_empty()));
        assert!(body["amount_cents"].as_i64().is_some_and(|a| a >= 199));
    }

    #[tokio::test]
    async fn checkout_confirms_existing_order() {
        let (status, body) = send(test_router(StubStore::healthy()), "GET", "/checkout/2").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["order_id"], 2);
        assert_eq!(body["status"], "confirmed");
        assert_eq!(body["payment_authorized"], true);
    }

    #[tokio::test]
    async fn checkout_missing_order_is_404() {
        let (status, body) = send(test_router(StubStore::healthy()), "GET", "/checkout/999").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"], "order 999 not found");
    }

    #[tokio::test]
    async fn db_failure_maps_to_503_json_error() {
        let (status, body) = send(test_router(StubStore::broken()), "GET", "/orders").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"], "connection refused");
    }

    #[tokio::test]
    async fn checkout_db_failure_maps_to_503() {
        let (status, _body) = send(test_router(StubStore::broken()), "GET", "/checkout/1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    mod spans {
        //! The spans each request exports, through the same OpenTelemetry
        //! bridge as `telemetry.rs`. Tumult proposes SLIs from the server
        //! spans: their route, their status code and their status.

        use std::sync::{Arc, Mutex};

        use opentelemetry::trace::{SpanKind, Status, TracerProvider as _};
        use opentelemetry::{Key, Value as OtelValue};
        use opentelemetry_sdk::error::OTelSdkResult;
        use opentelemetry_sdk::trace::{SdkTracerProvider, SpanData, SpanExporter};
        use tracing_subscriber::layer::SubscriberExt;

        use super::*;

        /// An exporter that keeps every span it is given.
        #[derive(Debug, Clone, Default)]
        struct Kept(Arc<Mutex<Vec<SpanData>>>);

        impl SpanExporter for Kept {
            async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
                self.0.lock().unwrap().extend(batch);
                Ok(())
            }
        }

        /// The spans the router exports for one request to `uri`.
        async fn spans_of(store: StubStore, method: &str, uri: &str) -> Vec<SpanData> {
            record(send(test_router(store), method, uri)).await
        }

        /// The spans exported while `work` runs on this thread.
        async fn record(work: impl Future) -> Vec<SpanData> {
            let kept = Kept::default();
            let provider = SdkTracerProvider::builder()
                .with_simple_exporter(kept.clone())
                .build();
            let subscriber = tracing_subscriber::registry()
                .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
            let guard = tracing::subscriber::set_default(subscriber);
            work.await;
            drop(guard);
            provider.force_flush().unwrap();
            let spans = kept.0.lock().unwrap().clone();
            spans
        }

        /// Serve one request on a new thread with no subscriber, as the
        /// tests outside this module do.
        fn serve_on_a_thread_without_a_subscriber(uri: &'static str) {
            std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap()
                    .block_on(send(test_router(StubStore::healthy()), "GET", uri))
            })
            .join()
            .unwrap();
        }

        fn server_span(spans: &[SpanData]) -> &SpanData {
            let servers: Vec<&SpanData> = spans
                .iter()
                .filter(|s| s.span_kind == SpanKind::Server)
                .collect();
            assert_eq!(servers.len(), 1, "{spans:#?}");
            servers[0]
        }

        fn attribute<'a>(span: &'a SpanData, key: &str) -> Option<&'a OtelValue> {
            span.attributes
                .iter()
                .find(|kv| kv.key == Key::from(key.to_owned()))
                .map(|kv| &kv.value)
        }

        #[tokio::test]
        async fn a_request_is_a_server_span_named_by_its_method_and_route() {
            let spans = spans_of(StubStore::healthy(), "GET", "/orders/2").await;

            let server = server_span(&spans);
            assert_eq!(server.name, "GET /orders/{id}");
            assert_eq!(
                attribute(server, "http.route"),
                Some(&OtelValue::from("/orders/{id}"))
            );
            assert_eq!(
                attribute(server, "http.request.method"),
                Some(&OtelValue::from("GET"))
            );
            assert_eq!(
                attribute(server, "http.response.status_code"),
                Some(&OtelValue::I64(200))
            );
            assert_eq!(server.status, Status::Unset);
        }

        #[tokio::test]
        async fn a_server_error_marks_the_server_span_as_an_error() {
            let spans = spans_of(StubStore::broken(), "GET", "/orders").await;

            let server = server_span(&spans);
            assert_eq!(server.name, "GET /orders");
            assert_eq!(
                attribute(server, "http.response.status_code"),
                Some(&OtelValue::I64(503))
            );
            assert!(matches!(server.status, Status::Error { .. }), "{server:#?}");
        }

        #[tokio::test]
        async fn a_client_error_leaves_the_status_of_the_server_span_unset() {
            let spans = spans_of(StubStore::healthy(), "GET", "/orders/999").await;

            let server = server_span(&spans);
            assert_eq!(
                attribute(server, "http.response.status_code"),
                Some(&OtelValue::I64(404))
            );
            assert_eq!(server.status, Status::Unset);
        }

        #[tokio::test]
        async fn the_steps_of_a_checkout_are_children_of_its_server_span() {
            let spans = spans_of(StubStore::healthy(), "GET", "/checkout/2").await;

            let server = server_span(&spans);
            assert_eq!(server.name, "GET /checkout/{id}");
            let mut children: Vec<&str> = spans
                .iter()
                .filter(|s| s.parent_span_id == server.span_context.span_id())
                .map(|s| s.name.as_ref())
                .collect();
            children.sort_unstable();
            assert_eq!(children, ["db query", "inventory check", "payment"]);
            assert!(spans
                .iter()
                .all(|s| s.span_context.trace_id() == server.span_context.trace_id()));
        }

        #[tokio::test]
        async fn a_route_first_served_without_a_subscriber_still_makes_a_server_span() {
            // The other thread reaches the callsites of the route first,
            // while this test holds the only test subscriber.
            let spans = record(async {
                serve_on_a_thread_without_a_subscriber("/orders/1");
                send(test_router(StubStore::healthy()), "GET", "/orders/1").await;
            })
            .await;

            let server = server_span(&spans);
            assert_eq!(server.name, "GET /orders/{id}");
            assert_eq!(
                attribute(server, "http.response.status_code"),
                Some(&OtelValue::I64(200))
            );
        }

        #[tokio::test]
        async fn a_post_names_its_method() {
            let spans = spans_of(StubStore::healthy(), "POST", "/orders").await;

            let server = server_span(&spans);
            assert_eq!(server.name, "POST /orders");
            assert_eq!(
                attribute(server, "http.response.status_code"),
                Some(&OtelValue::I64(201))
            );
        }
    }
}
