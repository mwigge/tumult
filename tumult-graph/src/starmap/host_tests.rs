//! Hosts that entity events reported: a node each, named by `host.name`,
//! with its liveness, run on by the services whose spans name its
//! `host.id`.

use super::*;

fn host(id: &str, name: Option<&str>, env: Option<&str>, liveness: Liveness) -> HostRow {
    HostRow {
        id: id.to_string(),
        name: name.map(str::to_string),
        environment: env.map(str::to_string),
        liveness,
        details: Details::default(),
    }
}

fn service(name: &str, env: &str) -> ServiceRow {
    ServiceRow {
        service: name.to_string(),
        environment: Some(env.to_string()),
        spans: 1,
        ..ServiceRow::default()
    }
}

/// `service` sent spans whose resource names the host `host_id`.
fn on_host(service: &str, host_id: &str) -> ServiceHostRow {
    ServiceHostRow {
        service: service.to_string(),
        host_id: host_id.to_string(),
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

fn touching<'a>(map: &'a StarMap, id: &str) -> Vec<&'a StarEdge> {
    map.edges
        .iter()
        .filter(|e| e.from == id || e.to == id)
        .collect()
}

#[test]
fn a_host_is_a_kind_of_its_own_on_the_ring_of_workloads() {
    assert_eq!(StarKind::Host.as_str(), "host");
    assert_eq!(StarKind::parse("host"), Some(StarKind::Host));
    assert_eq!(StarKind::Host.ring(), StarKind::Workload.ring());
    assert_eq!(
        StarKind::Host.graph_kind(),
        None,
        "the ChaosGraph holds no host"
    );
}

#[test]
fn a_host_entity_events_report_is_a_node_named_by_its_host_name() {
    let inputs = StarInputs {
        hosts: vec![host(
            "9f2c",
            Some("node-a"),
            Some("demo"),
            Liveness::Expired,
        )],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "host:9f2c").expect("a node for the host");
    assert_eq!(node.kind, StarKind::Host);
    assert_eq!(node.label, "node-a");
    assert_eq!(node.liveness, Some(Liveness::Expired));
    assert_eq!(node.env.as_deref(), Some("demo"));
    assert!(!node.declared, "seen in telemetry, not declared");
    assert_eq!(node.parent.as_deref(), Some("org:(unassigned)"));
    assert!(find(&map, "org:(unassigned)").is_some());
    assert!(touching(&map, "host:9f2c").is_empty(), "nothing names it");
}

#[test]
fn a_host_that_reports_no_name_is_named_by_its_id() {
    let inputs = StarInputs {
        hosts: vec![host("9f2c", None, Some("demo"), Liveness::Gone)],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "host:9f2c").expect("a node for the host");
    assert_eq!(node.label, "9f2c");
    assert_eq!(node.liveness, Some(Liveness::Gone));
}

#[test]
fn a_service_whose_spans_name_the_host_id_runs_on_the_host() {
    let inputs = StarInputs {
        services: vec![service("checkout", "demo"), service("cart", "demo")],
        hosts: vec![host("9f2c", Some("node-a"), Some("demo"), Liveness::Live)],
        service_hosts: vec![on_host("checkout", "9f2c"), on_host("cart", "9f2c")],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "host:9f2c").expect("a node for the host");
    assert_eq!(
        node.parent.as_deref(),
        Some("svc:cart"),
        "the first service"
    );
    for service in ["svc:cart", "svc:checkout"] {
        let edge = map
            .edges
            .iter()
            .find(|e| e.from == service && e.rel == StarRel::RunsOn && e.to == "host:9f2c")
            .unwrap_or_else(|| panic!("{service} runs on the host"));
        assert_eq!(edge.source, EdgeSource::Telemetry);
    }
    assert_eq!(touching(&map, "host:9f2c").len(), 2);
}

#[test]
fn a_host_id_no_entity_event_reported_gives_no_host_and_no_edge() {
    let inputs = StarInputs {
        services: vec![service("checkout", "demo")],
        service_hosts: vec![on_host("checkout", "9f2c")],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    assert!(map.nodes.iter().all(|n| n.kind != StarKind::Host));
    assert!(map.edges.iter().all(|e| e.rel != StarRel::RunsOn));
}

#[test]
fn a_link_from_a_service_with_no_spans_in_the_range_draws_nothing() {
    let inputs = StarInputs {
        hosts: vec![host("9f2c", None, Some("demo"), Liveness::Live)],
        service_hosts: vec![on_host("checkout", "9f2c")],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    assert!(find(&map, "svc:checkout").is_none());
    let node = find(&map, "host:9f2c").expect("the host");
    assert_eq!(node.parent.as_deref(), Some("org:(unassigned)"));
    assert!(touching(&map, "host:9f2c").is_empty());
}

#[test]
fn rows_of_one_host_keep_the_most_alive_state_the_smallest_environment_and_a_name() {
    let rows = vec![
        host("9f2c", None, Some("staging"), Liveness::Gone),
        host("9f2c", Some("node-b"), Some("prod"), Liveness::Live),
        host("9f2c", Some("node-a"), None, Liveness::Expired),
    ];
    let mut reversed = rows.clone();
    reversed.reverse();
    let mut maps = Vec::new();
    for hosts in [rows, reversed] {
        let inputs = StarInputs {
            hosts,
            ..StarInputs::default()
        };
        let map = map_of(&inputs, None);
        let node = find(&map, "host:9f2c").expect("one node for the host");
        assert_eq!(node.label, "node-a", "the smallest name reported");
        assert_eq!(node.liveness, Some(Liveness::Live));
        assert_eq!(node.env.as_deref(), Some("prod"));
        maps.push(serde_json::to_string(&map).unwrap());
    }
    assert_eq!(maps[0], maps[1], "row order changes nothing");
}

#[test]
fn a_scoped_caller_sees_only_the_hosts_of_its_environments() {
    let inputs = StarInputs {
        services: vec![service("checkout", "demo"), service("ledger", "prod")],
        hosts: vec![
            host("a1", Some("node-a"), Some("demo"), Liveness::Live),
            // One host in two environments: the name it has in prod stays
            // hidden from a caller who may see only demo.
            host("b2", Some("node-b"), Some("prod"), Liveness::Gone),
            host("b2", None, Some("demo"), Liveness::Expired),
            host("c3", Some("node-c"), Some("prod"), Liveness::Live),
            host("d4", Some("node-d"), None, Liveness::Live),
        ],
        service_hosts: vec![
            on_host("ledger", "a1"),
            on_host("checkout", "b2"),
            on_host("ledger", "c3"),
        ],
        ..StarInputs::default()
    };
    let scoped = map_of(&inputs, Some(&["demo"]));
    let hosts: Vec<&str> = scoped
        .nodes
        .iter()
        .filter(|n| n.kind == StarKind::Host)
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(hosts, ["host:a1", "host:b2"]);
    let a1 = find(&scoped, "host:a1").unwrap();
    assert!(
        touching(&scoped, "host:a1").is_empty(),
        "the prod service stays hidden"
    );
    assert_eq!(a1.parent.as_deref(), Some("org:(unassigned)"));
    let b2 = find(&scoped, "host:b2").unwrap();
    assert_eq!(b2.label, "b2", "the prod name stays hidden");
    assert_eq!(b2.liveness, Some(Liveness::Expired));
    assert_eq!(b2.parent.as_deref(), Some("svc:checkout"));
    let raw = serde_json::to_string(&scoped).unwrap();
    for hidden in ["node-b", "node-c", "node-d", "ledger"] {
        assert!(!raw.contains(hidden), "{hidden} leaked: {raw}");
    }

    let open = map_of(&inputs, None);
    let d4 = find(&open, "host:d4").expect("every environment");
    assert_eq!(d4.env, None);
    assert!(find(&open, "host:c3").is_some());
}

#[test]
fn the_kinds_filter_keeps_hosts_and_drops_them() {
    let inputs = StarInputs {
        services: vec![service("checkout", "demo")],
        hosts: vec![host("9f2c", None, Some("demo"), Liveness::Live)],
        service_hosts: vec![on_host("checkout", "9f2c")],
        ..StarInputs::default()
    };
    let only = |kinds: Vec<StarKind>| {
        let query = StarQuery {
            kinds: Some(kinds),
            ..StarQuery::default()
        };
        assemble(&inputs, &query)
    };
    let hosts = only(vec![StarKind::Host]);
    let ids: Vec<&str> = hosts.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["host:9f2c"]);
    let services = only(vec![StarKind::Service]);
    assert!(find(&services, "host:9f2c").is_none());
}

fn details(pairs: &[(DetailKey, &[&str])]) -> Details {
    pairs
        .iter()
        .map(|(key, values)| (*key, values.iter().map(|v| (*v).to_string()).collect()))
        .collect()
}

fn detail(node: &StarNode, key: DetailKey) -> Option<&Detail> {
    node.details.iter().find(|d| d.key == key)
}

fn values(node: &StarNode, key: DetailKey) -> Vec<&str> {
    detail(node, key)
        .map(|d| d.values.iter().map(String::as_str).collect())
        .unwrap_or_default()
}

/// Who told each detail of a node, none twice.
fn sources(node: &StarNode) -> BTreeSet<DetailSource> {
    node.details.iter().map(|d| d.source).collect()
}

#[test]
fn one_key_told_by_two_sources_is_two_details() {
    let mut node = StarNode::new("svc:checkout", StarKind::Service, "checkout");
    let (own, told) = (["10.1.2.3".to_string()], ["10.0.0.4".to_string()]);
    node.add_detail(DetailKey::Ip, DetailSource::EntityEvents, &told);
    node.add_detail(DetailKey::Ip, DetailSource::OwnSpans, &own);
    let said: Vec<(DetailSource, &[String])> = node
        .details
        .iter()
        .map(|d| (d.source, d.values.as_slice()))
        .collect();
    assert_eq!(
        said,
        [
            (DetailSource::OwnSpans, own.as_slice()),
            (DetailSource::EntityEvents, told.as_slice()),
        ]
    );
}

#[test]
fn a_host_carries_what_its_entity_says_it_is() {
    let mut row = host("h-1", Some("node-a"), Some("prod"), Liveness::Live);
    row.details = details(&[
        (DetailKey::Ip, &["10.0.0.4", "fd00::4"]),
        (DetailKey::Os, &["Ubuntu 24.04"]),
        (DetailKey::Arch, &["amd64"]),
    ]);
    let inputs = StarInputs {
        hosts: vec![row],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "host:h-1").unwrap();
    let keys: Vec<DetailKey> = node.details.iter().map(|d| d.key).collect();
    assert_eq!(
        keys,
        [
            DetailKey::HostId,
            DetailKey::HostName,
            DetailKey::Ip,
            DetailKey::Arch,
            DetailKey::Os
        ]
    );
    assert_eq!(sources(node), [DetailSource::EntityEvents].into());
    assert_eq!(values(node, DetailKey::HostId), ["h-1"]);
    assert_eq!(values(node, DetailKey::HostName), ["node-a"]);
    assert_eq!(values(node, DetailKey::Ip), ["10.0.0.4", "fd00::4"]);
    let json = serde_json::to_value(node).unwrap();
    assert_eq!(
        json["details"][2],
        serde_json::json!({
            "key": "ip",
            "source": "entity_events",
            "values": ["10.0.0.4", "fd00::4"],
            "more": false
        })
    );
}

#[test]
fn the_details_of_a_host_outside_the_scope_stay_out() {
    let mut seen = host("h-1", Some("node-a"), Some("prod"), Liveness::Live);
    seen.details = details(&[(DetailKey::Ip, &["10.0.0.4"])]);
    let mut hidden = host("h-1", Some("node-a"), Some("staging"), Liveness::Live);
    hidden.details = details(&[(DetailKey::Ip, &["192.168.1.9"])]);
    let inputs = StarInputs {
        hosts: vec![hidden, seen],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, Some(&["prod"]));
    let node = find(&map, "host:h-1").unwrap();
    assert_eq!(values(node, DetailKey::Ip), ["10.0.0.4"]);
}

#[test]
fn a_service_carries_its_versions_and_where_it_runs() {
    let mut old = service("checkout", "prod");
    old.version = Some("1.4.0".to_string());
    old.details = details(&[(DetailKey::HostName, &["node-a"])]);
    let mut new = service("checkout", "prod");
    new.version = Some("1.5.0".to_string());
    new.entity_id = Some("cif-1".to_string());
    new.details = details(&[
        (DetailKey::HostName, &["node-b"]),
        (DetailKey::Endpoint, &["checkout.internal:8080"]),
    ]);
    let inputs = StarInputs {
        services: vec![new, old],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "svc:checkout").unwrap();
    assert_eq!(sources(node), [DetailSource::OwnSpans].into());
    assert_eq!(values(node, DetailKey::Version), ["1.4.0", "1.5.0"]);
    assert_eq!(values(node, DetailKey::HostName), ["node-a", "node-b"]);
    assert_eq!(
        values(node, DetailKey::Endpoint),
        ["checkout.internal:8080"]
    );
}

#[test]
fn an_external_peer_carries_where_its_callers_reached_it() {
    let peer = |client: &str, endpoint: &str| PeerRow {
        client: client.to_string(),
        peer: "orders".to_string(),
        technology: Some("postgresql".to_string()),
        environment: Some("prod".to_string()),
        calls: 3,
        details: details(&[
            (DetailKey::Endpoint, &[endpoint]),
            (DetailKey::Database, &["orders"]),
            (DetailKey::DbInstance, &["pg-prod-1"]),
        ]),
        ..PeerRow::default()
    };
    let inputs = StarInputs {
        services: vec![service("checkout", "prod"), service("billing", "prod")],
        peers: vec![
            peer("checkout", "db.internal:5432"),
            peer("billing", "10.0.0.9:5432"),
            // No service of this name is on the map: its row adds nothing.
            peer("ghost", "elsewhere:1"),
        ],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "ext:orders").unwrap();
    assert_eq!(
        values(node, DetailKey::Endpoint),
        ["10.0.0.9:5432", "db.internal:5432"]
    );
    assert_eq!(sources(node), [DetailSource::CallerSpans].into());
    assert_eq!(values(node, DetailKey::Database), ["orders"]);
    assert_eq!(values(node, DetailKey::DbInstance), ["pg-prod-1"]);
}

#[test]
fn a_detail_lists_its_smallest_values_and_says_when_there_are_more() {
    let many: Vec<String> = (0..=DETAIL_VALUES)
        .map(|n| format!("10.0.0.{n:02}"))
        .collect();
    let mut forwards = StarNode::new("host:h", StarKind::Host, "h");
    forwards.add_detail(DetailKey::Ip, DetailSource::OwnSpans, &many);
    let mut backwards = StarNode::new("host:h", StarKind::Host, "h");
    backwards.add_detail(DetailKey::Ip, DetailSource::OwnSpans, many.iter().rev());
    backwards.add_detail(DetailKey::Ip, DetailSource::OwnSpans, &many);
    assert_eq!(forwards.details, backwards.details);
    let ip = detail(&forwards, DetailKey::Ip).unwrap();
    assert_eq!(ip.values.len(), DETAIL_VALUES);
    assert_eq!(ip.values, many[..DETAIL_VALUES]);
    assert!(ip.more);
    let mut few = StarNode::new("host:h", StarKind::Host, "h");
    few.add_detail(
        DetailKey::Ip,
        DetailSource::OwnSpans,
        &many[..DETAIL_VALUES],
    );
    assert!(!detail(&few, DetailKey::Ip).unwrap().more);
}

fn object(entity_type: &str, key: &str, name: &str) -> ObjectRow {
    ObjectRow {
        entity_type: entity_type.to_string(),
        key: key.to_string(),
        name: Some(name.to_string()),
        namespace: Some("shop".to_string()),
        environment: Some("prod".to_string()),
        liveness: Liveness::Live,
        owners: Vec::new(),
        pod_uid: None,
        node: None,
        details: Details::default(),
    }
}

/// A stateful set, a pod of it on a node, and a container of the pod.
fn cluster_objects() -> Vec<ObjectRow> {
    let set = object(
        "k8s.statefulset",
        "k8s.statefulset|k8s.statefulset.uid=s-1",
        "orders-db",
    );
    let mut pod = object("k8s.pod", "k8s.pod|k8s.pod.uid=p-1", "orders-db-0");
    pod.owners = vec![("StatefulSet".to_string(), "orders-db".to_string())];
    pod.pod_uid = Some("p-1".to_string());
    pod.node = Some("node-a".to_string());
    let mut node = object("k8s.node", "k8s.node|k8s.node.uid=n-1", "node-a");
    node.namespace = None;
    node.node = Some("node-a".to_string());
    let mut container = object("container", "container|container.id=c-1", "postgres");
    container.pod_uid = Some("p-1".to_string());
    container.details = details(&[(DetailKey::Image, &["postgres:16"])]);
    // The container first: no row waits for the one it hangs from.
    vec![container, pod, node, set]
}

const SET_ID: &str = "wl:shop/statefulset/orders-db";
const POD_ID: &str = "obj:k8s.pod%7Ck8s.pod.uid=p-1";
const NODE_ID: &str = "host:k8s.node%7Ck8s.node.uid=n-1";
const CONTAINER_ID: &str = "obj:container%7Ccontainer.id=c-1";

#[test]
fn every_entity_type_entity_events_report_is_a_node() {
    let inputs = StarInputs {
        objects: cluster_objects(),
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let kinds: Vec<(&str, StarKind)> = [SET_ID, POD_ID, NODE_ID, CONTAINER_ID]
        .iter()
        .map(|id| (*id, find(&map, id).unwrap_or_else(|| panic!("{id}")).kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (SET_ID, StarKind::Workload),
            (POD_ID, StarKind::Workload),
            (NODE_ID, StarKind::Host),
            (CONTAINER_ID, StarKind::Workload),
        ]
    );
    let pod = find(&map, POD_ID).expect("pod");
    assert_eq!(pod.label, "orders-db-0");
    assert_eq!(pod.liveness, Some(Liveness::Live));
    assert_eq!(values(pod, DetailKey::EntityType), vec!["k8s.pod"]);
    assert_eq!(values(pod, DetailKey::Namespace), vec!["shop"]);
    assert_eq!(values(pod, DetailKey::Node), vec!["node-a"]);
    assert_eq!(sources(pod), [DetailSource::EntityEvents].into());
    let container = find(&map, CONTAINER_ID).expect("container");
    assert_eq!(values(container, DetailKey::Image), vec!["postgres:16"]);
}

#[test]
fn a_pod_hangs_from_its_workload_runs_on_its_node_and_holds_its_containers() {
    let inputs = StarInputs {
        objects: cluster_objects(),
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let parent = |id: &str| find(&map, id).and_then(|node| node.parent.clone());
    assert_eq!(parent(POD_ID).as_deref(), Some(SET_ID));
    assert_eq!(parent(CONTAINER_ID).as_deref(), Some(POD_ID));
    assert_eq!(parent(SET_ID).as_deref(), Some("org:(unassigned)"));
    let mut runs_on: Vec<(&str, &str)> = map
        .edges
        .iter()
        .filter(|edge| edge.rel == StarRel::RunsOn)
        .map(|edge| (edge.from.as_str(), edge.to.as_str()))
        .collect();
    runs_on.sort_unstable();
    assert_eq!(
        runs_on,
        vec![(POD_ID, NODE_ID), (POD_ID, CONTAINER_ID), (SET_ID, POD_ID),]
    );
}

#[test]
fn a_pod_of_a_deployment_hangs_from_the_deployment() {
    let mut pod = object("k8s.pod", "k8s.pod|k8s.pod.uid=p-2", "checkout-7d9");
    // No entity event reported the cron job: the pod hangs from the next.
    pod.owners = vec![
        ("cronjob".to_string(), "nightly".to_string()),
        ("Deployment".to_string(), "checkout".to_string()),
    ];
    let inputs = StarInputs {
        deployments: vec![DeploymentRow {
            namespace: "shop".to_string(),
            name: "checkout".to_string(),
            environment: Some("prod".to_string()),
            liveness: Liveness::Live,
        }],
        objects: vec![pod],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let pod = find(&map, "obj:k8s.pod%7Ck8s.pod.uid=p-2").expect("pod");
    assert_eq!(pod.parent.as_deref(), Some("wl:shop/deployment/checkout"));
}

#[test]
fn an_entity_of_a_type_nobody_knows_is_a_node_named_by_what_identifies_it() {
    let mut odd = object("vendor.gateway", "vendor.gateway|gateway.id=g-1", "x");
    odd.name = None;
    odd.namespace = None;
    odd.liveness = Liveness::Gone;
    let inputs = StarInputs {
        objects: vec![odd],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "obj:vendor.gateway%7Cgateway.id=g-1").expect("node");
    assert_eq!(node.label, "gateway.id=g-1");
    assert_eq!(node.kind, StarKind::Workload);
    assert_eq!(node.liveness, Some(Liveness::Gone));
    assert_eq!(values(node, DetailKey::EntityType), vec!["vendor.gateway"]);
}

#[test]
fn a_scoped_caller_sees_only_the_entities_of_its_environments() {
    let mut hidden = object("k8s.pod", "k8s.pod|k8s.pod.uid=p-9", "secret-0");
    hidden.environment = Some("staging".to_string());
    let mut nameless = object("k8s.pod", "k8s.pod|k8s.pod.uid=p-8", "nowhere-0");
    nameless.environment = None;
    let inputs = StarInputs {
        objects: [cluster_objects(), vec![hidden, nameless]].concat(),
        ..StarInputs::default()
    };
    let map = map_of(&inputs, Some(&["prod"]));
    assert!(find(&map, POD_ID).is_some());
    assert!(find(&map, "obj:k8s.pod%7Ck8s.pod.uid=p-9").is_none());
    assert!(find(&map, "obj:k8s.pod%7Ck8s.pod.uid=p-8").is_none());
}

#[test]
fn a_host_known_by_other_attributes_than_its_host_id_is_a_host_too() {
    let mut odd = object("host", "host|host.name=bare-metal-7", "x");
    odd.name = None;
    odd.namespace = None;
    let inputs = StarInputs {
        objects: vec![odd],
        ..StarInputs::default()
    };
    let map = map_of(&inputs, None);
    let node = find(&map, "host:host%7Chost.name=bare-metal-7").expect("host");
    assert_eq!(node.kind, StarKind::Host);
    assert_eq!(node.label, "host.name=bare-metal-7");
}
