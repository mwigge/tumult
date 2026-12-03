use crate::common::*;
use crate::entities::{delete, deployment, host, store};
use crate::starmap::node;
use serde_json::Value;
use tumult_lake::SpanRow;

// ---------------------------------------------------------------------------
// GET /api/starmap with entity events on (`KRONIKA_ENTITY_EVENTS`): each
// Kubernetes deployment they reported is a workload with its liveness, and
// each host a node of its own.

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

/// One server span of `service` in `env`, whose resource names the host
/// `host_id`, as `resourcedetection` writes it.
pub(crate) async fn seed_on_host(srv: &TestServer, service: &str, env: &str, host_id: &str) {
    let mut span = service_span(service);
    span.target_environment = Some(env.into());
    span.resource_attrs = vec![("host.id".to_string(), host_id.to_string())];
    exec_write(srv, move |w| {
        w.insert_spans(&[span]).map_err(|e| e.to_string())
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

// Each host they reported is a node of its own, with its liveness. A
// service runs on it when the resource of its spans names its `host.id`.

/// The edges that start or end at `id`.
fn touching<'a>(body: &'a Value, id: &str) -> Vec<&'a Value> {
    body["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["from"] == id || e["to"] == id)
        .collect()
}

#[tokio::test]
async fn a_host_shows_with_its_liveness_and_the_services_whose_spans_name_it_run_on_it() {
    let srv = spawn_server_with_entity_events().await;
    seed_on_host(&srv, "checkout", "demo", "9f2c").await;
    seed_services(&srv, &["cart"]).await;
    let removed = host("5e6f", Some("node-c"), "demo", 60, 10);
    store(
        &srv,
        vec![
            // Heard from 100 s ago, every 10 s: three reports missed.
            host("9f2c", Some("node-a"), "demo", 100, 10),
            host("7a1b", None, "demo", 5, 10),
            removed.clone(),
            delete(removed, now_ns() - 30 * NS, "deleted"),
        ],
    )
    .await;
    let (status, body) = get(&srv.base, "/api/starmap?range=30d").await;
    assert_eq!(status, 200, "{body}");

    let named = node(&body, "host:9f2c").unwrap_or_else(|| panic!("no host:9f2c: {body}"));
    assert_eq!(named["kind"], "host");
    assert_eq!(named["label"], "node-a");
    assert_eq!(named["liveness"], "expired");
    assert_eq!(named["env"], "demo");
    assert_eq!(named["declared"], false, "seen in telemetry, not declared");
    assert_eq!(named["parent"], "svc:checkout");
    let runs_on = "svc:checkout|runs_on|host:9f2c";
    let runs_on = edge(&body, runs_on).unwrap_or_else(|| panic!("no {runs_on}: {body}"));
    assert_eq!(runs_on["source"], "telemetry");
    assert_eq!(touching(&body, "host:9f2c").len(), 1, "cart names no host");

    for (id, label, liveness) in [
        ("host:7a1b", "7a1b", "live"),
        ("host:5e6f", "node-c", "gone"),
    ] {
        let other = node(&body, id).unwrap_or_else(|| panic!("no {id}: {body}"));
        assert_eq!(other["label"], label, "{id}");
        assert_eq!(other["liveness"], liveness, "{id}");
        assert_eq!(other["parent"], "org:(unassigned)", "{id}");
        assert!(touching(&body, id).is_empty(), "no span names {id}: {body}");
    }

    let (status, hosts) = get(&srv.base, "/api/starmap?range=30d&kinds=host").await;
    assert_eq!(status, 200, "{hosts}");
    let kinds: Vec<&Value> = hosts["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| &n["kind"])
        .collect();
    assert_eq!(kinds, ["host", "host", "host"], "{hosts}");
}

#[tokio::test]
async fn a_scoped_viewer_sees_only_the_hosts_of_its_environments() {
    let srv = spawn_server_with_entity_events().await;
    seed_on_host(&srv, "ledger", "prod", "a1").await;
    store(
        &srv,
        vec![
            host("a1", Some("node-a"), "demo", 5, 0),
            host("b2", Some("node-eu"), "prod", 5, 0),
            host("c3", Some("node-edge"), "", 5, 0),
        ],
    )
    .await;
    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let everything = add_scoped_token(&srv, "everything", "viewer", &[]).await;

    let (status, scoped) = get_auth(&srv.base, "/api/starmap?range=30d", &demo).await;
    assert_eq!(status, 200, "{scoped}");
    let a1 = node(&scoped, "host:a1").unwrap_or_else(|| panic!("no host:a1: {scoped}"));
    assert_eq!(
        a1["parent"], "org:(unassigned)",
        "the prod service is hidden"
    );
    assert!(touching(&scoped, "host:a1").is_empty(), "{scoped}");
    let raw = scoped.to_string();
    for hidden in ["node-eu", "node-edge", "ledger"] {
        assert!(!raw.contains(hidden), "{hidden} leaked: {scoped}");
    }

    let (status, open) = get_auth(&srv.base, "/api/starmap?range=30d", &everything).await;
    assert_eq!(status, 200, "{open}");
    assert_eq!(
        node(&open, "host:b2").expect("prod for every scope")["env"],
        "prod"
    );
    assert!(
        edge(&open, "svc:ledger|runs_on|host:a1").is_some(),
        "{open}"
    );
    let nowhere = node(&open, "host:c3").expect("no environment");
    assert_eq!(nowhere["env"], Value::Null);
}
