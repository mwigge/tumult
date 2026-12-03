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
