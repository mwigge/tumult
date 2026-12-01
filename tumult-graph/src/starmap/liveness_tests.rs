//! Deployments that entity events reported: a workload each, joined by
//! namespace and name, with its liveness.

use std::collections::BTreeMap;

use super::*;

fn deployment(namespace: &str, name: &str, env: Option<&str>, liveness: Liveness) -> DeploymentRow {
    DeploymentRow {
        namespace: namespace.to_string(),
        name: name.to_string(),
        environment: env.map(str::to_string),
        liveness,
    }
}

/// A service in `demo` whose spans name the deployment `shop/<name>`.
fn service_on(name: &str) -> ServiceRow {
    ServiceRow {
        service: name.to_string(),
        environment: Some("demo".to_string()),
        k8s_namespace: Some("shop".to_string()),
        k8s_deployment: Some(name.to_string()),
        spans: 1,
        ..ServiceRow::default()
    }
}

fn manifest(name: &str, kind: &str, labels: &[(&str, &str)]) -> WorkloadRow {
    WorkloadRow {
        name: name.to_string(),
        namespace: "shop".to_string(),
        kind: kind.to_string(),
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn map_of(inputs: &StarInputs, scope: Option<&[&str]>) -> StarMap {
    let query = StarQuery {
        scope: scope.map(|s| s.iter().map(|e| (*e).to_string()).collect()),
        ..StarQuery::default()
    };
    assemble(inputs, &query)
}

fn find<'a>(map: &'a StarMap, id: &str) -> Option<&'a StarNode> {
    map.nodes.iter().find(|n| n.id == id)
}

fn runs_on<'a>(map: &'a StarMap, from: &str, to: &str) -> Option<&'a StarEdge> {
    map.edges
        .iter()
        .find(|e| e.from == from && e.rel == StarRel::RunsOn && e.to == to)
}

#[test]
fn liveness_reads_the_tokens_of_the_store_and_writes_them_back() {
    for liveness in [Liveness::Live, Liveness::Expired, Liveness::Gone] {
        let token = serde_json::to_value(liveness).unwrap();
        let token = token.as_str().unwrap();
        assert_eq!(Liveness::parse(token), Some(liveness), "{token}");
    }
    assert_eq!(Liveness::parse("silent"), None);
    assert_eq!(Liveness::parse(""), None);
}

#[test]
fn a_deployment_services_report_is_a_workload_they_run_on() {
    let inputs = StarInputs {
        services: vec![service_on("checkout")],
        deployments: vec![deployment(
            "shop",
            "checkout",
            Some("demo"),
            Liveness::Expired,
        )],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let id = "wl:shop/deployment/checkout";
    let workload = find(&map, id).expect("a workload for the deployment");
    assert_eq!(workload.kind, StarKind::Workload);
    assert_eq!(workload.label, "checkout");
    assert_eq!(workload.liveness, Some(Liveness::Expired));
    assert_eq!(workload.env.as_deref(), Some("demo"));
    assert_eq!(workload.parent.as_deref(), Some("svc:checkout"));
    assert!(!workload.declared);
    let edge = runs_on(&map, "svc:checkout", id).expect("the service runs on it");
    assert_eq!(edge.source, EdgeSource::Telemetry);
}

#[test]
fn a_deployment_nothing_runs_on_hangs_from_the_unassigned_unit() {
    let inputs = StarInputs {
        deployments: vec![deployment("batch", "reports", Some("demo"), Liveness::Live)],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let workload = find(&map, "wl:batch/deployment/reports").expect("a workload of its own");
    assert_eq!(workload.liveness, Some(Liveness::Live));
    assert_eq!(workload.parent.as_deref(), Some("org:(unassigned)"));
    assert!(find(&map, "org:(unassigned)").is_some());
    assert!(map.edges.iter().all(|e| e.to != workload.id));
}

#[test]
fn a_deployment_joins_the_manifest_workload_of_its_namespace_and_name() {
    let inputs = StarInputs {
        workloads: vec![
            manifest(
                "checkout",
                "Deployment",
                &[("resilience.target.system", "shop")],
            ),
            manifest("checkout", "StatefulSet", &[]),
        ],
        deployments: vec![deployment("shop", "checkout", Some("demo"), Liveness::Gone)],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let workloads: Vec<&str> = map
        .nodes
        .iter()
        .filter(|n| n.kind == StarKind::Workload)
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(
        workloads,
        [
            "wl:shop/deployment/checkout",
            "wl:shop/statefulset/checkout"
        ]
    );
    let joined = find(&map, "wl:shop/deployment/checkout").unwrap();
    assert_eq!(joined.liveness, Some(Liveness::Gone));
    assert_eq!(
        joined.parent.as_deref(),
        Some("sys:-/shop"),
        "the manifest placed it"
    );
    assert_eq!(joined.env.as_deref(), Some("demo"));
    let other = find(&map, "wl:shop/statefulset/checkout").unwrap();
    assert_eq!(other.liveness, None, "a stateful set is not a deployment");
}

#[test]
fn rows_of_one_deployment_keep_the_most_alive_state_and_the_smallest_environment() {
    let rows = |states: &[(Option<&str>, Liveness)]| StarInputs {
        deployments: states
            .iter()
            .map(|(env, liveness)| deployment("shop", "cart", *env, *liveness))
            .collect(),
        ..StarInputs::default()
    };
    let liveness_of = |inputs: &StarInputs| {
        let map = map_of(inputs, None);
        let workload = find(&map, "wl:shop/deployment/cart").unwrap();
        (workload.liveness, workload.env.clone())
    };
    let three = rows(&[
        (Some("prod"), Liveness::Gone),
        (Some("demo"), Liveness::Live),
        (None, Liveness::Expired),
    ]);
    assert_eq!(
        liveness_of(&three),
        (Some(Liveness::Live), Some("demo".to_string()))
    );
    let two = rows(&[
        (Some("prod"), Liveness::Expired),
        (Some("prod"), Liveness::Gone),
    ]);
    assert_eq!(
        liveness_of(&two),
        (Some(Liveness::Expired), Some("prod".to_string()))
    );
}

#[test]
fn a_scoped_caller_sees_only_the_deployments_of_its_environments() {
    let inputs = StarInputs {
        // `shop/cart` is a manifest workload in `demo`; the deployment of
        // that name that entity events reported is in `prod`.
        workloads: vec![manifest(
            "cart",
            "Deployment",
            &[("resilience.target.environment", "demo")],
        )],
        deployments: vec![
            deployment("shop", "checkout", Some("demo"), Liveness::Live),
            deployment("shop", "cart", Some("prod"), Liveness::Gone),
            deployment("pay", "ledger", Some("prod"), Liveness::Live),
            deployment("ops", "agent", None, Liveness::Live),
        ],
        ..StarInputs::default()
    };
    let scoped = map_of(&inputs, Some(&["demo"]));
    let workloads: Vec<&str> = scoped
        .nodes
        .iter()
        .filter(|n| n.kind == StarKind::Workload)
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(
        workloads,
        ["wl:shop/deployment/cart", "wl:shop/deployment/checkout"]
    );
    let cart = find(&scoped, "wl:shop/deployment/cart").unwrap();
    assert_eq!(cart.liveness, None, "the state in prod stays hidden");
    let open = map_of(&inputs, None);
    let agent = find(&open, "wl:ops/deployment/agent").expect("every environment");
    assert_eq!(agent.env, None);
    assert!(find(&open, "wl:pay/deployment/ledger").is_some());
}

#[test]
fn a_map_without_deployment_rows_gives_no_workload_a_liveness() {
    let inputs = StarInputs {
        services: vec![service_on("checkout")],
        workloads: vec![manifest("checkout", "Deployment", &[])],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let workload = find(&map, "wl:shop/deployment/checkout").unwrap();
    assert_eq!(workload.liveness, None);
    let json = serde_json::to_value(workload).unwrap();
    assert_eq!(json["liveness"], serde_json::Value::Null, "always present");
}
