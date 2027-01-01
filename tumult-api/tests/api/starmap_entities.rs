use crate::common::*;
use crate::entities::{delete, deployment, host, state, store};
use crate::starmap::node;
use serde_json::Value;
use std::collections::BTreeSet;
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

/// Who told the details of a node, each once.
fn told_by(node: &Value) -> BTreeSet<&str> {
    let details = node["details"].as_array().unwrap();
    details
        .iter()
        .map(|d| d["source"].as_str().unwrap_or("nobody"))
        .collect()
}

/// The values of the detail `key` of a node.
fn detail<'a>(node: &'a Value, key: &str) -> Vec<&'a str> {
    node["details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["key"] == key)
        .map(|d| {
            d["values"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect()
        })
        .unwrap_or_default()
}

/// A client span of `service` in `env` that calls a database and has no
/// child: where it went is in `attrs`.
fn database_call(service: &str, env: &str, n: u32, attrs: &[(&str, &str)]) -> SpanRow {
    let mut span = service_span(service);
    span.trace_id = format!("trace-db-{service}-{n}");
    span.span_id = format!("span-db-{service}-{n}");
    span.span_name = "SELECT orders".into();
    span.span_kind = "Client".into();
    span.target_environment = Some(env.into());
    span.span_attrs = attrs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    span
}

#[tokio::test]
async fn a_host_a_service_and_a_database_say_what_they_are() {
    let srv = spawn_server_with_entity_events().await;
    let mut server = service_span("checkout");
    server.resource_attrs = vec![
        ("host.id".to_string(), "9f2c".to_string()),
        ("host.name".to_string(), "node-a".to_string()),
        ("k8s.pod.ip".to_string(), "10.1.2.3".to_string()),
    ];
    server.span_attrs = vec![
        (
            "server.address".to_string(),
            "Checkout.Internal".to_string(),
        ),
        ("server.port".to_string(), "8080".to_string()),
    ];
    let mut older = service_span("checkout");
    older.trace_id = "trace-checkout-old".into();
    older.span_id = "span-checkout-old".into();
    older.service_version = Some("0.9.0".into());
    older.resource_attrs = server.resource_attrs.clone();
    let calls = vec![
        database_call(
            "checkout",
            "demo",
            1,
            &[
                ("db.system.name", "postgresql"),
                ("db.namespace", "orders"),
                ("server.address", "DB.internal"),
                ("server.port", "6543"),
                ("network.peer.address", "fd00::9"),
                ("network.peer.port", "6543"),
                ("network.transport", "TCP"),
                ("db.instance.id", "pg-prod-1"),
            ],
        ),
        database_call(
            "checkout",
            "demo",
            2,
            &[
                ("db.system.name", "postgresql"),
                ("db.namespace", "orders"),
                ("server.address", "db-replica.internal"),
                ("server.port", "not-a-port"),
            ],
        ),
    ];
    exec_write(&srv, move |w| {
        w.insert_spans(&[server, older])
            .map_err(|e| e.to_string())?;
        w.insert_spans(&calls).map_err(|e| e.to_string())
    })
    .await;
    let mut described = host("9f2c", Some("node-a"), "demo", 5, 10);
    described.description = serde_json::json!({
        "host.name": "node-a",
        "host.ip": ["10.0.0.4", "fd00::4"],
        "host.mac": ["0a-1b-2c-3d-4e-5f"],
        "host.arch": "amd64",
        "os.type": "linux",
        "os.description": "Ubuntu 24.04.1 LTS",
        "os.version": "24.04",
        "cloud.provider": "aws",
        "cloud.region": "eu-north-1",
    });
    store(&srv, vec![described]).await;

    let (status, body) = get(&srv.base, "/api/starmap?range=30d").await;
    assert_eq!(status, 200, "{body}");

    let on = node(&body, "host:9f2c").unwrap_or_else(|| panic!("no host:9f2c: {body}"));
    assert_eq!(told_by(on), ["entity_events"].into());
    assert_eq!(detail(on, "host_id"), ["9f2c"]);
    assert_eq!(detail(on, "host_name"), ["node-a"]);
    assert_eq!(detail(on, "ip"), ["10.0.0.4", "fd00::4"]);
    assert_eq!(detail(on, "mac"), ["0a-1b-2c-3d-4e-5f"]);
    assert_eq!(detail(on, "arch"), ["amd64"]);
    assert_eq!(detail(on, "os"), ["Ubuntu 24.04.1 LTS"]);
    assert_eq!(detail(on, "os_version"), ["24.04"]);
    assert_eq!(detail(on, "cloud"), ["aws"]);
    assert_eq!(detail(on, "region"), ["eu-north-1"]);
    assert!(detail(on, "zone").is_empty(), "the host names no zone");

    let service = node(&body, "svc:checkout").expect("service");
    assert_eq!(told_by(service), ["own_spans"].into());
    assert_eq!(detail(service, "version"), ["0.9.0", "1.0.0"]);
    assert_eq!(detail(service, "host_name"), ["node-a"]);
    assert_eq!(detail(service, "ip"), ["10.1.2.3"]);
    assert_eq!(detail(service, "endpoint"), ["checkout.internal:8080"]);

    let database = node(&body, "ext:orders").unwrap_or_else(|| panic!("no ext:orders: {body}"));
    assert_eq!(told_by(database), ["caller_spans"].into());
    assert_eq!(database["technology"], "postgresql");
    assert_eq!(
        detail(database, "endpoint"),
        ["db-replica.internal", "db.internal:6543"],
        "an address without a port that is a number stands alone"
    );
    assert_eq!(detail(database, "network_peer"), ["[fd00::9]:6543"]);
    assert_eq!(detail(database, "transport"), ["tcp"]);
    assert_eq!(detail(database, "database"), ["orders"]);
    assert_eq!(detail(database, "db_instance"), ["pg-prod-1"]);
    assert!(detail(database, "protocol").is_empty());

    let system = node(&body, "sys:demo/shop").expect("system");
    assert_eq!(
        system["details"],
        serde_json::json!([]),
        "only what telemetry describes"
    );
}

/// A viewer of one environment sees where the calls of that environment
/// went, and nothing of another's.
#[tokio::test]
async fn a_scoped_viewer_sees_only_the_details_of_its_environments() {
    let srv = spawn_server_with_entity_events().await;
    let call = |service: &str, env: &str, address: &str| {
        database_call(
            service,
            env,
            1,
            &[("db.namespace", "orders"), ("server.address", address)],
        )
    };
    let mut ledger = service_span("ledger");
    ledger.target_environment = Some("prod".into());
    let rows = vec![
        service_span("checkout"),
        ledger,
        call("checkout", "demo", "db.demo.internal"),
        call("ledger", "prod", "db.prod.internal"),
    ];
    exec_write(&srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &["demo"]).await;
    let (status, body) = get_auth(&srv.base, "/api/starmap?range=30d", &viewer).await;
    assert_eq!(status, 200, "{body}");
    let database = node(&body, "ext:orders").unwrap_or_else(|| panic!("no ext:orders: {body}"));
    assert_eq!(detail(database, "endpoint"), ["db.demo.internal"]);
    assert!(!body.to_string().contains("db.prod.internal"), "{body}");
}

/// The state of an entity of `entity_type` in `env`, received now, with
/// `description`.
fn described(
    entity_type: &str,
    id: (&str, &str),
    env: &str,
    description: Value,
) -> tumult_lake::EntityEventRow {
    let mut row = state(entity_type, id, env, now_ns() - 5 * NS);
    row.description = description;
    row.interval_s = Some(0);
    row
}

#[tokio::test]
async fn every_entity_entity_events_report_is_on_the_map() {
    let srv = spawn_server_with_entity_events().await;
    store(
        &srv,
        vec![
            described(
                "k8s.statefulset",
                ("k8s.statefulset.uid", "s-1"),
                "demo",
                serde_json::json!({"k8s.namespace.name": "shop", "k8s.statefulset.name": "orders-db"}),
            ),
            described(
                "k8s.pod",
                ("k8s.pod.uid", "p-1"),
                "demo",
                serde_json::json!({
                    "k8s.namespace.name": "shop",
                    "k8s.pod.name": "orders-db-0",
                    "k8s.cronjob.name": "no-such-cron-job",
                    "k8s.statefulset.name": "orders-db",
                    "k8s.node.name": "node-a",
                    "k8s.pod.phase": "Running",
                }),
            ),
            described(
                "k8s.node",
                ("k8s.node.uid", "n-1"),
                "demo",
                serde_json::json!({"k8s.node.name": "node-a"}),
            ),
            described(
                "container",
                ("container.id", "c-1"),
                "demo",
                serde_json::json!({
                    "k8s.namespace.name": "shop",
                    "k8s.pod.uid": "p-1",
                    "k8s.container.name": "postgres",
                    "container.image.name": "postgres",
                    "container.image.tag": "16",
                }),
            ),
            described(
                "host",
                ("host.name", "bare-metal-7"),
                "demo",
                serde_json::json!({"os.type": "linux"}),
            ),
            described(
                "k8s.pod",
                ("k8s.pod.uid", "p-9"),
                "prod",
                serde_json::json!({"k8s.namespace.name": "pay", "k8s.pod.name": "ledger-eu-0"}),
            ),
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=30d").await;
    assert_eq!(status, 200, "{body}");
    let set = node(&body, "wl:shop/statefulset/orders-db").expect("stateful set");
    assert_eq!(set["kind"], "workload");
    assert_eq!(set["liveness"], "live");
    let pod = node(&body, "obj:k8s.pod%7Ck8s.pod.uid=p-1").expect("pod");
    assert_eq!(pod["label"], "orders-db-0");
    assert_eq!(pod["parent"], "wl:shop/statefulset/orders-db");
    assert_eq!(told_by(pod), ["entity_events"].into());
    assert_eq!(detail(pod, "entity_type"), vec!["k8s.pod"]);
    assert_eq!(detail(pod, "namespace"), vec!["shop"]);
    assert_eq!(detail(pod, "node"), vec!["node-a"]);
    assert_eq!(detail(pod, "phase"), vec!["Running"]);
    let machine = node(&body, "host:k8s.node%7Ck8s.node.uid=n-1").expect("node");
    assert_eq!(machine["kind"], "host");
    assert_eq!(machine["label"], "node-a");
    // A host that is not known by a `host.id` is on the map as well.
    let bare = node(&body, "host:host%7Chost.name=bare-metal-7").expect("bare host");
    assert_eq!(bare["kind"], "host");
    assert_eq!(bare["label"], "host.name=bare-metal-7");
    assert_eq!(detail(bare, "os"), vec!["linux"]);
    let container = node(&body, "obj:container%7Ccontainer.id=c-1").expect("container");
    assert_eq!(container["label"], "postgres");
    assert_eq!(container["parent"], "obj:k8s.pod%7Ck8s.pod.uid=p-1");
    assert_eq!(detail(container, "image"), vec!["postgres:16"]);
    for id in [
        "wl:shop/statefulset/orders-db|runs_on|obj:k8s.pod%7Ck8s.pod.uid=p-1",
        "obj:k8s.pod%7Ck8s.pod.uid=p-1|runs_on|host:k8s.node%7Ck8s.node.uid=n-1",
        "obj:k8s.pod%7Ck8s.pod.uid=p-1|runs_on|obj:container%7Ccontainer.id=c-1",
    ] {
        assert!(edge(&body, id).is_some(), "{id}: {body}");
    }

    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let (status, scoped) = get_auth(&srv.base, "/api/starmap?range=30d", &demo).await;
    assert_eq!(status, 200, "{scoped}");
    assert!(node(&scoped, "obj:k8s.pod%7Ck8s.pod.uid=p-1").is_some());
    assert!(!scoped.to_string().contains("ledger-eu"), "{scoped}");
}
