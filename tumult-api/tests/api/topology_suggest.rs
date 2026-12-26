use crate::common::*;
use serde_json::Value;
use tumult_lake::SpanRow;

// ---------------------------------------------------------------------------
// GET /api/topology/suggest: the declared topology with the calls it does
// not declare, as a TOML file to review. Nothing is stored.

const SUGGEST: &str = "/api/topology/suggest";

/// A server span of `service`, `age_s` seconds ago, under the span of
/// `parent`, in the trace `trace`.
fn span(trace: &str, service: &str, parent: Option<&str>, age_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - age_s * NS,
        trace_id: format!("trace-{trace}"),
        span_id: format!("span-{trace}-{service}"),
        parent_span_id: parent.map(|p| format!("span-{trace}-{p}")),
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        duration_ns: NS / 100,
        status_code: "Ok".into(),
        service_name: service.into(),
        target_environment: Some("demo".into()),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// `client` calls `server` once, `age_s` seconds ago, in the trace `trace`.
fn call(trace: &str, client: &str, server: &str, age_s: i64) -> Vec<SpanRow> {
    vec![
        span(trace, client, None, age_s),
        span(trace, server, Some(client), age_s - 1),
    ]
}

async fn insert_spans(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// Declare `a` depending on `b` and `c`, as `tumult topology import` stores
/// a topology.
async fn declare_a_on_b_and_c(srv: &TestServer) {
    exec_write(srv, |w| {
        let seed = "INSERT INTO graph_nodes (id, kind, label, attrs) VALUES \
             ('svc:a', 'service', 'a', '{\"declared\": true}'), \
             ('svc:b', 'service', 'b', '{\"declared\": true}'), \
             ('svc:c', 'service', 'c', '{\"declared\": true}'); \
             INSERT INTO graph_edges (src, rel, dst, run_id, ts) VALUES \
             ('svc:a', 'depends_on', 'svc:b', '__topology__', 0), \
             ('svc:a', 'depends_on', 'svc:c', '__topology__', 0);";
        for statement in seed.split(';').filter(|s| !s.trim().is_empty()) {
            w.execute(statement, ()).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

/// GET the suggestion with `headers`: status, content type and body.
async fn suggest_with(base: &str, path: &str, headers: &[(&str, &str)]) -> (u16, String, String) {
    let (status, found, body) = get_with(base, path, headers).await;
    let kind = found
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    (status, kind, body)
}

/// The suggestion of an open server, which must answer it.
async fn suggestion(base: &str, path: &str) -> String {
    let (status, kind, body) = suggest_with(base, path, &[]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(kind, "application/toml", "{body}");
    body
}

fn service<'a>(
    doc: &'a tumult_graph::TopologyDoc,
    name: &str,
) -> &'a tumult_graph::TopologyService {
    doc.services
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no service {name} in {doc:?}"))
}

#[tokio::test]
async fn an_undeclared_call_is_suggested_and_nothing_is_stored() {
    let srv = spawn_server().await;
    insert_spans(&srv, call("one", "a", "b", 300)).await;

    let text = suggestion(&srv.base, SUGGEST).await;

    let doc = tumult_graph::parse_topology(&text).expect("the suggestion parses");
    assert_eq!(service(&doc, "a").depends_on, ["b"], "{text}");
    assert!(
        text.contains("\"b\", # observed: 1 call in 7d, 0 errors\n"),
        "{text}"
    );
    let (status, map) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{map}");
    let edges: Vec<&str> = map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["id"].as_str())
        .collect();
    assert!(edges.contains(&"svc:a|calls|svc:b"), "{edges:?}");
    assert!(
        !edges.iter().any(|e| e.contains("depends_on")),
        "a suggestion is never a declared edge: {edges:?}"
    );
}

#[tokio::test]
async fn a_declared_call_adds_no_line_and_a_declared_edge_with_no_calls_stays() {
    let srv = spawn_server().await;
    declare_a_on_b_and_c(&srv).await;
    insert_spans(&srv, call("one", "a", "b", 300)).await;

    let text = suggestion(&srv.base, SUGGEST).await;

    assert!(text.contains("\ndepends_on = [\"b\", \"c\"]\n"), "{text}");
    assert!(!text.contains("# observed"), "{text}");
    let doc = tumult_graph::parse_topology(&text).expect("parses");
    assert_eq!(doc.services.len(), 3, "{text}");
}

#[tokio::test]
async fn an_ext_peer_is_never_a_service_of_the_suggestion() {
    let srv = spawn_server().await;
    let mut rows = call("one", "a", "b", 300);
    rows.push(SpanRow {
        span_id: "span-one-db".into(),
        parent_span_id: Some("span-one-a".into()),
        span_name: "SELECT".into(),
        span_kind: "Client".into(),
        span_attrs: vec![("peer.service".into(), "payments-db".into())],
        ..span("one", "a", None, 299)
    });
    insert_spans(&srv, rows).await;
    let (_, map) = get(&srv.base, "/api/starmap").await;
    assert!(
        map["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["id"] == "ext:payments-db"),
        "the peer is on the map: {map}"
    );

    let text = suggestion(&srv.base, SUGGEST).await;

    let doc = tumult_graph::parse_topology(&text).expect("parses");
    let names: Vec<&str> = doc.services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["a", "b"], "{text}");
    assert!(!text.contains("payments-db"), "{text}");
}

#[tokio::test]
async fn the_range_sets_the_window_and_an_unknown_one_is_refused() {
    let srv = spawn_server().await;
    insert_spans(&srv, call("old", "a", "b", 3 * 86_400)).await;

    let week = suggestion(&srv.base, SUGGEST).await;
    let day = suggestion(&srv.base, &format!("{SUGGEST}?range=24h")).await;
    let (status, body) = get(&srv.base, &format!("{SUGGEST}?range=1y")).await;

    assert!(
        week.contains("# observed: 1 call in 7d, 0 errors"),
        "{week}"
    );
    assert!(!day.contains("# observed"), "{day}");
    assert!(day.contains("the calls of the last 24h"), "{day}");
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["error"],
        Value::from("invalid range \"1y\"; expected 15m|1h|6h|24h|7d|14d|30d")
    );
}

#[tokio::test]
async fn an_operator_is_answered_and_a_viewer_or_a_scoped_operator_is_refused() {
    let srv = spawn_server().await;
    insert_spans(&srv, call("one", "a", "b", 300)).await;
    let viewer = add_user(&srv, "vicky", "vicky-password-1", "viewer", false).await;
    let (viewer, _) = add_token(&srv, &viewer, "vicky").await;
    let operator = add_user(&srv, "olga", "olga-password-1", "operator", false).await;
    let (operator, _) = add_token(&srv, &operator, "olga").await;
    let scoped = add_scoped_token(&srv, "sam", "operator", &["demo"]).await;
    let bearer = |token: &str| format!("Bearer {token}");

    let (status, kind, body) =
        suggest_with(&srv.base, SUGGEST, &[("Authorization", &bearer(&operator))]).await;
    assert_eq!((status, kind.as_str()), (200, "application/toml"), "{body}");
    assert_eq!(body, suggestion_text_of(&srv).await);

    let (status, _, body) =
        suggest_with(&srv.base, SUGGEST, &[("Authorization", &bearer(&viewer))]).await;
    assert_eq!(status, 403, "{body}");

    let (status, _, body) =
        suggest_with(&srv.base, SUGGEST, &[("Authorization", &bearer(&scoped))]).await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("may act only in some environments"), "{body}");
}

/// What the lake behind `srv` suggests for the last seven days, read the
/// way the CLI reads a stopped lake.
async fn suggestion_text_of(srv: &TestServer) -> String {
    let db = srv.db_path.clone();
    tokio::task::spawn_blocking(move || {
        let to_ns = now_ns();
        tumult_lake::Store::at(&db)
            .read_only()
            .unwrap()
            .suggest_topology("7d", to_ns - 7 * 86_400 * NS, to_ns, &[])
            .unwrap()
    })
    .await
    .unwrap()
}
