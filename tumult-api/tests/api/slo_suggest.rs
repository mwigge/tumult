use crate::common::*;
use serde_json::Value;
use tumult_lake::SpanRow;

// ---------------------------------------------------------------------------
// GET /api/slo/suggest: the SLIs the entry spans of a window propose, each
// as an SLO to review. Nothing is stored.

const SUGGEST: &str = "/api/slo/suggest";

/// A server span of `route` of `service` in `env`, `age_s` seconds ago,
/// that answered 200 in 20 ms.
fn span(id: &str, service: &str, env: &str, route: &str, age_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - age_s * NS,
        trace_id: format!("trace-{id}"),
        span_id: id.into(),
        span_name: format!("GET {route}"),
        span_kind: "Server".into(),
        duration_ns: NS / 50,
        status_code: "Unset".into(),
        service_name: service.into(),
        target_environment: Some(env.into()),
        span_attrs: vec![
            ("http.route".into(), route.into()),
            ("http.response.status_code".into(), "200".into()),
        ],
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// `count` spans of `route` of `service` in `env`, `age_s` seconds ago.
fn spans(count: usize, service: &str, env: &str, route: &str, age_s: i64) -> Vec<SpanRow> {
    (0..count)
        .map(|n| {
            span(
                &format!("{service}-{env}-{route}-{n}"),
                service,
                env,
                route,
                age_s,
            )
        })
        .collect()
}

async fn insert_spans(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// The `(service, environment, operation, kind)` of each proposal of an
/// answer.
fn proposals(body: &Value) -> Vec<(String, String, String, String)> {
    body["slis"]
        .as_array()
        .unwrap_or_else(|| panic!("no slis in {body}"))
        .iter()
        .map(|sli| {
            let text = |key: &str| sli[key].as_str().unwrap_or_default().to_string();
            (
                text("service"),
                text("environment"),
                text("operation"),
                text("kind"),
            )
        })
        .collect()
}

fn proposal(
    service: &str,
    env: &str,
    operation: &str,
    kind: &str,
) -> (String, String, String, String) {
    (service.into(), env.into(), operation.into(), kind.into())
}

/// What the lake behind `srv` proposes for the last seven days, read as
/// the daemon reads it, as JSON.
async fn proposed_by_the_lake(srv: &TestServer) -> Value {
    let db = srv.db_path.clone();
    tokio::task::spawn_blocking(move || {
        let to_ns = now_ns();
        let slis = tumult_lake::Store::at(&db)
            .read_only()
            .unwrap()
            .suggest_slis(to_ns - 7 * 86_400 * NS, to_ns, None, &[])
            .unwrap();
        serde_json::to_value(slis).unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn the_slis_of_the_entry_spans_of_the_week_are_proposed() {
    let srv = spawn_server().await;
    let mut rows = spans(20, "demo-app", "demo", "/orders", 300);
    rows.extend(spans(100, "demo-app", "demo", "/health", 300));
    rows.extend(spans(30, "demo-app", "demo", "/old", 8 * 86_400));
    insert_spans(&srv, rows).await;

    let (status, body) = get(&srv.base, SUGGEST).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["range"], "7d");
    assert_eq!(
        proposals(&body),
        [
            proposal("demo-app", "demo", "/orders", "availability"),
            proposal("demo-app", "demo", "/orders", "latency"),
        ]
    );
    let availability = &body["slis"][0];
    assert_eq!(availability["valid_events"], 20);
    assert_eq!(availability["good_events"], 20);
    assert_eq!(availability["target"], 0.999);
    assert_eq!(
        availability["notes"],
        serde_json::json!(["few_days", "few_events"])
    );
    assert_eq!(
        availability["slo"]["id"],
        "demo-app-demo-orders-availability"
    );
    assert_eq!(
        availability["slo"]["sli"]["operations"],
        serde_json::json!(["/orders"])
    );
    assert_eq!(body["slis"][1]["threshold_ms"], 100);
    assert_eq!(body["slis"], proposed_by_the_lake(&srv).await);
}

#[tokio::test]
async fn the_service_and_the_range_choose_the_spans_and_an_unknown_range_is_refused() {
    let srv = spawn_server().await;
    let mut rows = spans(10, "demo-app", "demo", "/orders", 2 * 86_400);
    rows.extend(spans(10, "billing", "demo", "/pay", 300));
    insert_spans(&srv, rows).await;

    let (_, all) = get(&srv.base, &format!("{SUGGEST}?service=")).await;
    let (_, billing) = get(&srv.base, &format!("{SUGGEST}?service=billing")).await;
    let (_, day) = get(&srv.base, &format!("{SUGGEST}?range=24h")).await;
    let (status, refused) = get(&srv.base, &format!("{SUGGEST}?range=1y")).await;

    let services = |body: &Value| -> Vec<String> {
        let mut names: Vec<String> = proposals(body).into_iter().map(|p| p.0).collect();
        names.dedup();
        names
    };
    assert_eq!(services(&all), ["billing", "demo-app"], "{all}");
    assert_eq!(services(&billing), ["billing"], "{billing}");
    assert_eq!(services(&day), ["billing"], "{day}");
    assert_eq!(day["range"], "24h");
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        refused["error"],
        Value::from("invalid range \"1y\"; expected 15m|1h|6h|24h|7d|14d|30d")
    );
}

#[tokio::test]
async fn a_viewer_is_answered_and_a_scoped_viewer_gets_only_its_environments() {
    let srv = spawn_server().await;
    let mut rows = spans(10, "demo-app", "demo", "/orders", 300);
    rows.extend(spans(10, "demo-app", "prod", "/orders", 300));
    insert_spans(&srv, rows).await;
    let viewer = add_user(&srv, "vicky", "vicky-password-1", "viewer", false).await;
    let (viewer, _) = add_token(&srv, &viewer, "vicky").await;
    let scoped = add_scoped_token(&srv, "sam", "viewer", &["prod"]).await;

    let (status, everything) = get_auth(&srv.base, SUGGEST, &viewer).await;
    let (scoped_status, prod) = get_auth(&srv.base, SUGGEST, &scoped).await;

    assert_eq!(status, 200, "{everything}");
    let environments: Vec<String> = proposals(&everything).into_iter().map(|p| p.1).collect();
    assert_eq!(
        environments,
        ["demo", "demo", "prod", "prod"],
        "{everything}"
    );
    assert_eq!(scoped_status, 200, "{prod}");
    assert_eq!(
        proposals(&prod),
        [
            proposal("demo-app", "prod", "/orders", "availability"),
            proposal("demo-app", "prod", "/orders", "latency"),
        ]
    );
}
