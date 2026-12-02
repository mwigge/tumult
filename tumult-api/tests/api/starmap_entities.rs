use crate::common::*;
use crate::entities::{delete, deployment, store};
use crate::starmap::node;
use serde_json::Value;
use tumult_lake::SpanRow;

// ---------------------------------------------------------------------------
// GET /api/starmap with entity events on (`KRONIKA_ENTITY_EVENTS`): each
// Kubernetes deployment they reported is a workload with its liveness.

/// One server span of `service`, which runs on the deployment of the same
/// name in namespace `shop`, environment `demo`.
fn service_span(service: &str) -> SpanRow {
    let attr = |k: &str, v: &str| (k.to_string(), v.to_string());
    SpanRow {
        ts_ns: now_ns() - 300 * NS,
        trace_id: format!("trace-{service}"),
        span_id: format!("span-{service}"),
        parent_span_id: None,
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        duration_ns: NS / 100,
        status_code: "Ok".into(),
        status_message: String::new(),
        service_name: service.into(),
        service_version: Some("1.0.0".into()),
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some("shop".into()),
        target_technology: Some("http".into()),
        target_environment: Some("demo".into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![
            attr("k8s.namespace.name", "shop"),
            attr("k8s.deployment.name", service),
        ],
        events: "[]".into(),
    }
}

async fn seed_services(srv: &TestServer, services: &[&str]) {
    let rows: Vec<SpanRow> = services.iter().map(|s| service_span(s)).collect();
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

fn edge<'a>(body: &'a Value, id: &str) -> Option<&'a Value> {
    body["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
}

#[tokio::test]
async fn a_deployment_a_service_runs_on_shows_the_liveness_of_its_entity() {
    let srv = spawn_server_with_entity_events().await;
    seed_services(&srv, &["checkout", "cart", "search"]).await;
    let removed = deployment("shop", "search", "demo", 60, 10);
    store(
        &srv,
        vec![
            // Heard from 100 s ago, every 10 s: three reports missed.
            deployment("shop", "checkout", "demo", 100, 10),
            deployment("shop", "cart", "demo", 5, 10),
            removed.clone(),
            delete(removed, now_ns() - 30 * NS, "deleted"),
        ],
    )
    .await;
    let (status, body) = get(&srv.base, "/api/starmap?range=30d").await;
    assert_eq!(status, 200, "{body}");
    for (name, liveness) in [
        ("checkout", "expired"),
        ("cart", "live"),
        ("search", "gone"),
    ] {
        let id = format!("wl:shop/deployment/{name}");
        let workload = node(&body, &id).unwrap_or_else(|| panic!("no {id}: {body}"));
        assert_eq!(workload["kind"], "workload", "{id}");
        assert_eq!(workload["liveness"], liveness, "{id}");
        assert_eq!(workload["env"], "demo", "{id}");
        assert_eq!(workload["parent"], format!("svc:{name}"), "{id}");
        let runs_on = format!("svc:{name}|runs_on|{id}");
        let runs_on = edge(&body, &runs_on).unwrap_or_else(|| panic!("no {runs_on}: {body}"));
        assert_eq!(runs_on["source"], "telemetry", "{id}");
    }
}

#[tokio::test]
async fn a_deployment_known_only_from_entity_events_is_a_workload_of_its_own() {
    let srv = spawn_server_with_entity_events().await;
    store(&srv, vec![deployment("batch", "reports", "demo", 5, 0)]).await;
    let (status, body) = get(&srv.base, "/api/starmap?range=30d").await;
    assert_eq!(status, 200, "{body}");
    let id = "wl:batch/deployment/reports";
    let workload = node(&body, id).unwrap_or_else(|| panic!("no {id}: {body}"));
    assert_eq!(workload["kind"], "workload");
    assert_eq!(workload["liveness"], "live");
    assert_eq!(
        workload["declared"], false,
        "seen in telemetry, not declared"
    );
    assert_eq!(workload["env"], "demo");
    assert_eq!(workload["parent"], "org:(unassigned)");
    let touching = body["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["from"] == id || e["to"] == id)
        .count();
    assert_eq!(touching, 0, "no span names the deployment: {body}");
}

#[tokio::test]
async fn a_scoped_viewer_sees_only_the_deployments_of_its_environments() {
    let srv = spawn_server_with_entity_events().await;
    store(
        &srv,
        vec![
            deployment("shop", "checkout", "demo", 5, 0),
            deployment("pay", "ledger-eu", "prod", 5, 0),
            deployment("ops", "edge-agent", "", 5, 0),
        ],
    )
    .await;
    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let everything = add_scoped_token(&srv, "everything", "viewer", &[]).await;

    let (status, scoped) = get_auth(&srv.base, "/api/starmap?range=30d", &demo).await;
    assert_eq!(status, 200, "{scoped}");
    assert!(
        node(&scoped, "wl:shop/deployment/checkout").is_some(),
        "{scoped}"
    );
    let raw = scoped.to_string();
    for hidden in ["ledger-eu", "edge-agent"] {
        assert!(!raw.contains(hidden), "{hidden} leaked: {scoped}");
    }

    let (status, open) = get_auth(&srv.base, "/api/starmap?range=30d", &everything).await;
    assert_eq!(status, 200, "{open}");
    let prod = node(&open, "wl:pay/deployment/ledger-eu").expect("prod for every scope");
    assert_eq!(prod["env"], "prod");
    // As for a service that names no environment: it carries none, and
    // only a viewer with no scopes sees it.
    let nowhere = node(&open, "wl:ops/deployment/edge-agent").expect("no environment");
    assert_eq!(nowhere["env"], Value::Null);
    assert_eq!(nowhere["liveness"], "live");
}
