use std::collections::BTreeMap;

use super::*;

fn unit(path: &str, kind: &str) -> OrgUnitRow {
    OrgUnitRow {
        path: path.to_string(),
        name: path.rsplit('/').next().unwrap_or_default().to_string(),
        kind: kind.to_string(),
    }
}

fn org() -> Vec<OrgUnitRow> {
    vec![
        unit("", "company"),
        unit("platform", "domain"),
        unit("platform/edge", "unit"),
        unit("platform/edge/edge-team", "team"),
        unit("platform/data", "unit"),
        unit("platform/data/data-team", "team"),
    ]
}

/// Resolved owners, as the caller hands them over: name to org path.
fn owners(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, path)| ((*name).to_string(), (*path).to_string()))
        .collect()
}

fn svc(name: &str) -> ServiceRow {
    ServiceRow {
        service: name.to_string(),
        environment: Some("demo".to_string()),
        spans: 10,
        last_seen_ns: 1_000,
        ..ServiceRow::default()
    }
}

fn svc_ent(name: &str, entity: &str) -> ServiceRow {
    ServiceRow {
        entity_id: Some(entity.to_string()),
        ..svc(name)
    }
}

fn sys(name: &str, statuses: &[(&str, &str)]) -> SystemRow {
    SystemRow {
        system: name.to_string(),
        environment: Some("demo".to_string()),
        disciplines: statuses
            .iter()
            .map(|(k, s)| ((*k).to_string(), (*s).to_string()))
            .collect(),
        ..SystemRow::default()
    }
}

fn exp(name: &str, passed: bool) -> ExperimentRow {
    ExperimentRow {
        name: name.to_string(),
        kind: Some("chaos".to_string()),
        passed,
        last_run_ns: 500,
    }
}

fn workload(name: &str, labels: &[(&str, &str)]) -> WorkloadRow {
    WorkloadRow {
        name: name.to_string(),
        namespace: "demo".to_string(),
        kind: "Deployment".to_string(),
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn run(id: &str, experiment: &str, system: &str, failed: bool) -> RunRow {
    RunRow {
        id: id.to_string(),
        experiment: experiment.to_string(),
        system: Some(system.to_string()),
        environment: Some("demo".to_string()),
        started_ns: 900,
        failed,
        manual: false,
    }
}

fn risk(target: &str, severity: &str, suppressed: bool) -> RiskRow {
    RiskRow {
        target: Some(target.to_string()),
        environment: Some("demo".to_string()),
        subject: None,
        severity: severity.to_string(),
        recommended_kind: Some("dr".to_string()),
        suppression: suppressed.then(|| SuppressionRow {
            actor: "morgan".to_string(),
            reason: "accepted until the migration".to_string(),
            expires_at_ns: Some(9_000),
        }),
    }
}

fn node<'a>(map: &'a StarMap, id: &str) -> &'a StarNode {
    map.nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap_or_else(|| panic!("node {id} missing from {:?}", ids(map)))
}

fn ids(map: &StarMap) -> Vec<&str> {
    map.nodes.iter().map(|n| n.id.as_str()).collect()
}

fn has_node(map: &StarMap, id: &str) -> bool {
    map.nodes.iter().any(|n| n.id == id)
}

fn edge<'a>(map: &'a StarMap, from: &str, rel: StarRel, to: &str) -> Option<&'a StarEdge> {
    map.edges
        .iter()
        .find(|e| e.from == from && e.rel == rel && e.to == to)
}

fn build(inputs: &StarInputs) -> StarMap {
    assemble(inputs, &StarQuery::default())
}

#[test]
fn star_kinds_round_trip_and_map_to_chaosgraph() {
    for kind in StarKind::ALL {
        assert_eq!(StarKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(StarKind::parse("tgt"), None);
    assert_eq!(
        StarKind::Entity.graph_kind(),
        Some(crate::NodeKind::IctEntity)
    );
    assert_eq!(StarKind::Cluster.graph_kind(), None);
}

/// The variants it names, in the order given. Its match has no wildcard,
/// so a new variant does not compile here until it is named, and the
/// tests below then fail until the `ALL` list names it too.
macro_rules! every {
    ($ty:ident: $($variant:ident),+) => {{
        let every = [$($ty::$variant),+];
        for named in every {
            match named {
                $($ty::$variant)|+ => {}
            }
        }
        every
    }};
}

#[test]
fn star_kind_all_lists_every_kind_once_in_ring_order() {
    let every = every!(
        StarKind: Org,
        Entity,
        System,
        Component,
        Service,
        Workload,
        Host,
        Ext,
        Def,
        Run,
        Slo,
        Article,
        Gap,
        Cluster
    );
    assert_eq!(StarKind::ALL.as_slice(), every.as_slice());
}

#[test]
fn star_rel_all_lists_every_relation_once() {
    let every = every!(
        StarRel: Owns,
        Implements,
        Calls,
        RunsOn,
        DependsOn,
        TestedBy,
        Broke,
        Covers,
        Measures
    );
    assert_eq!(StarRel::ALL.as_slice(), every.as_slice());
}

#[test]
fn chaosgraph_relations_map_in_one_place() {
    use crate::EdgeRel;
    assert_eq!(
        StarRel::from_graph(EdgeRel::Targets),
        Some(StarRel::TestedBy)
    );
    assert_eq!(
        StarRel::from_graph(EdgeRel::Yielded),
        Some(StarRel::TestedBy)
    );
    assert_eq!(
        StarRel::from_graph(EdgeRel::Evidences),
        Some(StarRel::Covers)
    );
    assert_eq!(
        StarRel::from_graph(EdgeRel::MapsToCompliance),
        Some(StarRel::Covers)
    );
    assert_eq!(
        StarRel::from_graph(EdgeRel::Exhibited),
        Some(StarRel::Broke)
    );
    assert_eq!(
        StarRel::from_graph(EdgeRel::ObservedOn),
        Some(StarRel::Broke)
    );
    assert_eq!(StarRel::from_graph(EdgeRel::Injects), None);
}

#[test]
fn service_with_entity_id_implements_the_entity() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![ServiceRow {
            entity_tier: Some("critical".to_string()),
            ..svc_ent("checkout", "cif-0042")
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let implements = edge(&map, "svc:checkout", StarRel::Implements, "ent:cif-0042")
        .expect("svc implements ent");
    assert_eq!(implements.source, EdgeSource::Telemetry);
    assert_eq!(implements.id, "svc:checkout|implements|ent:cif-0042");
    let entity = node(&map, "ent:cif-0042");
    assert_eq!(entity.kind, StarKind::Entity);
    assert_eq!(entity.tier.as_deref(), Some("critical"));
    assert!((entity.criticality_weight - 3.0).abs() < f64::EPSILON);
    assert_eq!(
        node(&map, "svc:checkout").parent.as_deref(),
        Some("ent:cif-0042")
    );
    assert!(!node(&map, "svc:checkout").conflict);
}

#[test]
fn system_and_component_come_from_the_promoted_target_columns() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![ServiceRow {
            system: Some("shop".to_string()),
            component: Some("checkout".to_string()),
            ..svc_ent("checkout", "cif-0042")
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(node(&map, "sys:demo/shop").kind, StarKind::System);
    assert_eq!(
        node(&map, "cmp:demo/shop/checkout").parent.as_deref(),
        Some("sys:demo/shop")
    );
    assert_eq!(
        node(&map, "svc:checkout").parent.as_deref(),
        Some("cmp:demo/shop/checkout")
    );
    assert_eq!(
        node(&map, "sys:demo/shop").parent.as_deref(),
        Some("ent:cif-0042")
    );
    assert!(edge(&map, "ent:cif-0042", StarRel::Implements, "sys:demo/shop").is_some());
    assert!(edge(
        &map,
        "cmp:demo/shop/checkout",
        StarRel::Implements,
        "ent:cif-0042"
    )
    .is_some());
    assert!(map.nodes.iter().all(|n| !n.id.starts_with("tgt:")));
}

#[test]
fn owner_comes_from_telemetry_first() {
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-0042", "platform/data/data-team")]),
        services: vec![ServiceRow {
            entity_owner: Some("edge-team".to_string()),
            ..svc_ent("checkout", "cif-0042")
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(
        node(&map, "ent:cif-0042").parent.as_deref(),
        Some("org:platform/edge/edge-team")
    );
    let owns = edge(
        &map,
        "org:platform/edge/edge-team",
        StarRel::Owns,
        "ent:cif-0042",
    )
    .expect("owns edge");
    assert_eq!(owns.source, EdgeSource::Telemetry);
}

#[test]
fn owner_falls_back_to_the_org_yaml_assignment() {
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-0042", "platform/data/data-team")]),
        services: vec![ServiceRow {
            entity_owner: Some("no-such-team".to_string()),
            ..svc_ent("checkout", "cif-0042")
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(
        node(&map, "ent:cif-0042").parent.as_deref(),
        Some("org:platform/data/data-team")
    );
    let owns = edge(
        &map,
        "org:platform/data/data-team",
        StarRel::Owns,
        "ent:cif-0042",
    )
    .expect("owns edge");
    assert_eq!(owns.source, EdgeSource::Declared);
}

#[test]
fn owner_falls_back_to_the_experiment_name_assignment() {
    let inputs = StarInputs {
        org_units: org(),
        experiment_owners: owners(&[
            ("queue-dependency-loss", "platform/data/data-team"),
            ("queue-failover", "platform/data/data-team"),
        ]),
        services: vec![ServiceRow {
            system: Some("message-queue".to_string()),
            ..svc_ent("mq", "cif-0004")
        }],
        systems: vec![
            SystemRow {
                experiments: vec![exp("queue-dependency-loss", false)],
                ..sys("message-queue", &[("dr", "covered")])
            },
            SystemRow {
                experiments: vec![exp("queue-failover", true)],
                ..sys("storage", &[("dr", "covered")])
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(
        node(&map, "ent:cif-0004").parent.as_deref(),
        Some("org:platform/data/data-team")
    );
    // A system with no entity is owned directly, the same way.
    assert_eq!(
        node(&map, "sys:demo/storage").parent.as_deref(),
        Some("org:platform/data/data-team")
    );
    assert!(edge(
        &map,
        "org:platform/data/data-team",
        StarRel::Owns,
        "sys:demo/storage"
    )
    .is_some());
}

#[test]
fn owner_is_unassigned_when_nothing_resolves() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc_ent("checkout", "cif-0042")],
        systems: vec![SystemRow {
            experiments: vec![exp("service partition", true)],
            ..sys("service", &[("chaos", "covered")])
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(
        node(&map, "ent:cif-0042").parent.as_deref(),
        Some("org:(unassigned)")
    );
    assert_eq!(
        node(&map, "sys:demo/service").parent.as_deref(),
        Some("org:(unassigned)")
    );
    let unassigned = node(&map, "org:(unassigned)");
    assert_eq!(unassigned.parent.as_deref(), Some("org:"));
    assert_eq!(unassigned.org_kind.as_deref(), Some("unassigned"));
    assert_eq!(unassigned.children, 2);
    assert!(map
        .edges
        .iter()
        .all(|e| !(e.rel == StarRel::Owns && e.from == "org:(unassigned)")));
}

#[test]
fn unassigned_unit_is_absent_when_everything_is_owned() {
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-0042", "platform/edge/edge-team")]),
        services: vec![svc_ent("checkout", "cif-0042")],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert!(!has_node(&map, "org:(unassigned)"));
    assert_eq!(node(&map, "org:").label, "(company)");
    assert_eq!(
        node(&map, "org:platform/edge/edge-team").parent.as_deref(),
        Some("org:platform/edge")
    );
    assert_eq!(
        node(&map, "org:platform/edge/edge-team")
            .org_kind
            .as_deref(),
        Some("team")
    );
}

#[test]
fn two_entity_ids_on_one_service_set_conflict() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![
            svc_ent("checkout", "cif-0042"),
            svc_ent("checkout", "cif-0043"),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert!(node(&map, "svc:checkout").conflict);
    assert!(edge(&map, "svc:checkout", StarRel::Implements, "ent:cif-0042").is_some());
    assert!(edge(&map, "svc:checkout", StarRel::Implements, "ent:cif-0043").is_some());
    assert_eq!(
        node(&map, "svc:checkout").parent.as_deref(),
        Some("ent:cif-0042")
    );
}

#[test]
fn workload_joins_a_service_by_k8s_attributes() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![ServiceRow {
            k8s_namespace: Some("demo".to_string()),
            k8s_deployment: Some("checkout-v2".to_string()),
            ..svc("checkout")
        }],
        workloads: vec![workload("checkout-v2", &[("app", "something-else")])],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let runs_on = edge(
        &map,
        "svc:checkout",
        StarRel::RunsOn,
        "wl:demo/deployment/checkout-v2",
    )
    .expect("runs_on by k8s attributes");
    assert_eq!(runs_on.source, EdgeSource::Telemetry);
    let wl = node(&map, "wl:demo/deployment/checkout-v2");
    assert_eq!(wl.kind, StarKind::Workload);
    assert_eq!(wl.parent.as_deref(), Some("svc:checkout"));
    assert_eq!(wl.env.as_deref(), Some("demo"));
}

#[test]
fn workload_joins_a_service_by_app_label_fallback() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout")],
        workloads: vec![workload("checkout-deploy", &[("app", "checkout")])],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let runs_on = edge(
        &map,
        "svc:checkout",
        StarRel::RunsOn,
        "wl:demo/deployment/checkout-deploy",
    )
    .expect("runs_on by app label");
    assert_eq!(runs_on.source, EdgeSource::Declared);
}

#[test]
fn workload_labels_declare_system_component_and_entity() {
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-0004", "platform/data/data-team")]),
        systems: vec![sys("message-queue", &[("dr", "covered")])],
        workloads: vec![WorkloadRow {
            kind: "StatefulSet".to_string(),
            ..workload(
                "message-queue",
                &[
                    ("resilience.target.system", "message-queue"),
                    ("resilience.target.component", "broker"),
                    ("ict.entity.id", "cif-0004"),
                    ("ict.entity.tier", "critical"),
                ],
            )
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let wl = "wl:demo/statefulset/message-queue";
    let runs_on = edge(&map, "cmp:demo/message-queue/broker", StarRel::RunsOn, wl)
        .expect("component runs on workload");
    assert_eq!(runs_on.source, EdgeSource::Declared);
    assert_eq!(
        node(&map, wl).parent.as_deref(),
        Some("cmp:demo/message-queue/broker")
    );
    let implements = edge(
        &map,
        "ent:cif-0004",
        StarRel::Implements,
        "sys:demo/message-queue",
    )
    .expect("entity implements system");
    assert_eq!(implements.source, EdgeSource::Declared);
    assert_eq!(
        node(&map, "sys:demo/message-queue").parent.as_deref(),
        Some("ent:cif-0004")
    );
    assert_eq!(
        node(&map, "ent:cif-0004").parent.as_deref(),
        Some("org:platform/data/data-team")
    );
    assert_eq!(node(&map, "ent:cif-0004").tier.as_deref(), Some("critical"));
}

#[test]
fn workload_with_no_labels_joins_a_system_by_name() {
    let inputs = StarInputs {
        org_units: org(),
        systems: vec![sys("api-worker", &[("chaos", "covered")])],
        workloads: vec![workload("api-worker", &[])],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert!(edge(
        &map,
        "sys:demo/api-worker",
        StarRel::RunsOn,
        "wl:demo/deployment/api-worker"
    )
    .is_some());
}

#[test]
fn system_missing_in_every_discipline_is_a_gap() {
    let inputs = StarInputs {
        org_units: org(),
        systems: vec![
            sys("cache", &[("chaos", "missing"), ("dr", "missing")]),
            sys("queue", &[("chaos", "stale"), ("dr", "missing")]),
            sys("api", &[("chaos", "covered"), ("dr", "missing")]),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(node(&map, "sys:demo/cache").gap, Some(Gap::Missing));
    assert_eq!(node(&map, "sys:demo/queue").gap, Some(Gap::Stale));
    assert_eq!(node(&map, "sys:demo/api").gap, None);
    assert_eq!(
        node(&map, "sys:demo/api").evidence.by_discipline.get("dr"),
        Some(&"missing".to_string())
    );
    assert_eq!(map.counts.gaps, 2);
    assert_eq!(serde_json::to_value(Gap::Missing).unwrap(), "missing");
}

#[test]
fn declared_system_without_evidence_is_a_gap_and_rolls_up_to_its_entity() {
    let inputs = StarInputs {
        org_units: org(),
        workloads: vec![workload(
            "session-cache",
            &[
                ("resilience.target.system", "session-cache"),
                ("resilience.target.environment", "demo"),
                ("ict.entity.id", "cif-0005"),
            ],
        )],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let system = node(&map, "sys:demo/session-cache");
    assert_eq!(system.gap, Some(Gap::Missing));
    assert!(system.declared);
    assert_eq!(node(&map, "ent:cif-0005").gap, Some(Gap::Missing));
    assert_eq!(
        node(&map, "ent:cif-0005").parent.as_deref(),
        Some("org:(unassigned)")
    );
}

#[test]
fn called_service_with_no_tested_system_is_a_gap() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout"), svc("ledger")],
        calls: vec![CallRow {
            client: "checkout".to_string(),
            server: "ledger".to_string(),
            calls: 40,
            errors: 2,
            avg_duration_ns: 1_500.0,
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let calls = edge(&map, "svc:checkout", StarRel::Calls, "svc:ledger").expect("calls edge");
    assert_eq!(calls.source, EdgeSource::Observed);
    assert_eq!(calls.weight, Some(40));
    assert_eq!(calls.errors, Some(2));
    assert_eq!(node(&map, "svc:ledger").gap, Some(Gap::Missing));
    assert_eq!(node(&map, "svc:checkout").gap, None);
}

#[test]
fn evidence_counts_come_from_runs_and_roll_up_to_the_entity() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![ServiceRow {
            system: Some("message-queue".to_string()),
            ..svc_ent("mq", "cif-0004")
        }],
        systems: vec![SystemRow {
            experiments: vec![exp("queue-dependency-loss", false)],
            ..sys("message-queue", &[("dr", "covered")])
        }],
        runs: vec![
            run("r1", "queue-dependency-loss", "message-queue", true),
            RunRow {
                started_ns: 950,
                ..run("r2", "queue-dependency-loss", "message-queue", false)
            },
            RunRow {
                manual: true,
                ..run("m1", "tabletop", "message-queue", false)
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let system = node(&map, "sys:demo/message-queue");
    assert_eq!(system.evidence.runs, 2);
    assert_eq!(system.evidence.failed, 1);
    assert_eq!(system.evidence.manual, 1);
    assert_eq!(system.evidence.last_run_ns, Some(950));
    let entity = node(&map, "ent:cif-0004");
    assert_eq!(entity.evidence.runs, 2);
    assert_eq!(entity.evidence.failed, 1);
    assert_eq!(
        entity.evidence.by_discipline.get("dr"),
        Some(&"covered".to_string())
    );
    assert_eq!(entity.gap, None);
}

#[test]
fn definitions_are_tested_by_and_broke_edges_without_run_nodes() {
    let inputs = StarInputs {
        org_units: org(),
        systems: vec![SystemRow {
            experiments: vec![
                exp("queue-dependency-loss", false),
                exp("queue-failover", true),
            ],
            ..sys("message-queue", &[("dr", "covered")])
        }],
        definitions: vec![DefinitionRow {
            id: Some("def-7".to_string()),
            name: "queue-failover".to_string(),
        }],
        runs: vec![run("r1", "queue-dependency-loss", "message-queue", true)],
        covers: vec![CoverRow {
            from: CoverFrom::Experiment("queue-dependency-loss".to_string()),
            article: "compliance:DORA/Art.25".to_string(),
            evidenced: true,
        }],
        articles: vec![
            ArticleRow {
                id: "compliance:DORA/Art.25".to_string(),
                label: "DORA Art. 25".to_string(),
            },
            ArticleRow {
                id: "compliance:DORA/Art.11".to_string(),
                label: "DORA Art. 11".to_string(),
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let system = "sys:demo/message-queue";
    let tested = edge(
        &map,
        system,
        StarRel::TestedBy,
        "def:name/queue-dependency-loss",
    )
    .expect("tested_by definition");
    assert_eq!(tested.source, EdgeSource::Evidence);
    assert!(edge(
        &map,
        "def:name/queue-dependency-loss",
        StarRel::Broke,
        system
    )
    .is_some());
    assert!(edge(&map, system, StarRel::TestedBy, "def:def-7").is_some());
    assert!(edge(&map, "def:def-7", StarRel::Broke, system).is_none());
    assert_eq!(node(&map, "def:def-7").label, "queue-failover");
    assert_eq!(
        node(&map, "def:name/queue-dependency-loss").evidence.failed,
        1
    );
    assert!(edge(
        &map,
        "def:name/queue-dependency-loss",
        StarRel::Covers,
        "compliance:DORA/Art.25"
    )
    .is_some());
    assert_eq!(node(&map, "compliance:DORA/Art.25").kind, StarKind::Article);
    assert!(!has_node(&map, "compliance:DORA/Art.11"));
    assert!(map.nodes.iter().all(|n| n.kind != StarKind::Run));
}

#[test]
fn include_runs_adds_run_and_manual_nodes() {
    let inputs = StarInputs {
        org_units: org(),
        systems: vec![sys("message-queue", &[("dr", "covered")])],
        runs: vec![
            run("r1", "queue-dependency-loss", "message-queue", true),
            RunRow {
                manual: true,
                ..run("m1", "tabletop", "message-queue", false)
            },
        ],
        covers: vec![CoverRow {
            from: CoverFrom::Manual("m1".to_string()),
            article: "compliance:DORA/Art.11".to_string(),
            evidenced: false,
        }],
        articles: vec![ArticleRow {
            id: "compliance:DORA/Art.11".to_string(),
            label: "DORA Art. 11".to_string(),
        }],
        ..StarInputs::default()
    };
    let query = StarQuery {
        include_runs: true,
        ..StarQuery::default()
    };
    let map = assemble(&inputs, &query);

    let system = "sys:demo/message-queue";
    assert_eq!(node(&map, "run:r1").kind, StarKind::Run);
    assert!(edge(&map, system, StarRel::TestedBy, "run:r1").is_some());
    assert!(edge(
        &map,
        "run:r1",
        StarRel::TestedBy,
        "def:name/queue-dependency-loss"
    )
    .is_some());
    assert!(edge(&map, "run:r1", StarRel::Broke, system).is_some());
    assert!(edge(&map, system, StarRel::TestedBy, "man:m1").is_some());
    let covers =
        edge(&map, "man:m1", StarRel::Covers, "compliance:DORA/Art.11").expect("manual covers");
    assert_eq!(covers.source, EdgeSource::Declared);
}

#[test]
fn all_suppressed_risks_report_zero_open() {
    let inputs = StarInputs {
        org_units: org(),
        systems: vec![
            sys("message-queue", &[("dr", "covered")]),
            sys("storage", &[("dr", "covered")]),
        ],
        risks: vec![
            risk("message-queue", "high", true),
            RiskRow {
                suppression: Some(SuppressionRow {
                    actor: "ada".to_string(),
                    reason: "later".to_string(),
                    expires_at_ns: Some(12_000),
                }),
                ..risk("message-queue", "medium", true)
            },
            risk("storage", "medium", false),
            risk("storage", "critical", false),
            risk("storage", "high", true),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let suppressed = &node(&map, "sys:demo/message-queue").risks;
    assert_eq!(suppressed.open, 0);
    assert_eq!(suppressed.suppressed, 2);
    assert_eq!(suppressed.worst, None);
    assert_eq!(suppressed.suppression_expires_ns, Some(9_000));
    assert_eq!(suppressed.suppressed_by.as_deref(), Some("morgan"));
    assert_eq!(
        suppressed.suppression_reason.as_deref(),
        Some("accepted until the migration")
    );
    let mixed = &node(&map, "sys:demo/storage").risks;
    assert_eq!(mixed.open, 2);
    assert_eq!(mixed.suppressed, 1);
    assert_eq!(mixed.worst.as_deref(), Some("critical"));
    assert_eq!(mixed.recommended, vec!["dr".to_string()]);
    assert_eq!(map.counts.risks_open, 2);
    assert_eq!(map.counts.risks_suppressed, 3);
}

#[test]
fn risks_attach_to_workloads_services_and_definitions_by_subject() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout"), svc("ledger")],
        systems: vec![sys("api-worker", &[("chaos", "covered")])],
        workloads: vec![workload("api-worker", &[])],
        definitions: vec![DefinitionRow {
            id: Some("def-9".to_string()),
            name: "never-run".to_string(),
        }],
        risks: vec![
            RiskRow {
                subject: Some(RiskSubject::Workload {
                    namespace: "demo".to_string(),
                    name: "api-worker".to_string(),
                }),
                ..risk("api-worker", "medium", false)
            },
            RiskRow {
                environment: None,
                ..risk("ledger", "high", false)
            },
            RiskRow {
                target: None,
                environment: None,
                subject: Some(RiskSubject::Definition("def-9".to_string())),
                ..risk("", "low", false)
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(node(&map, "wl:demo/deployment/api-worker").risks.open, 1);
    assert_eq!(node(&map, "sys:demo/api-worker").risks.open, 0);
    assert_eq!(node(&map, "svc:ledger").risks.open, 1);
    assert_eq!(node(&map, "def:def-9").risks.open, 1);
}

#[test]
fn scope_hides_other_environments_and_environment_less_nodes() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![
            svc_ent("checkout", "cif-0042"),
            ServiceRow {
                environment: Some("production".to_string()),
                ..svc_ent("billing", "cif-0099")
            },
            ServiceRow {
                environment: None,
                ..svc("stray")
            },
        ],
        systems: vec![
            sys("shop", &[("chaos", "covered")]),
            SystemRow {
                environment: Some("production".to_string()),
                ..sys("vault", &[("chaos", "covered")])
            },
        ],
        runs: vec![RunRow {
            environment: Some("production".to_string()),
            ..run("r9", "vault-seal", "vault", true)
        }],
        workloads: vec![workload("orphan", &[])],
        ..StarInputs::default()
    };
    let query = StarQuery {
        env: Some("demo".to_string()),
        scope: Some(vec!["demo".to_string()]),
        ..StarQuery::default()
    };
    let map = assemble(&inputs, &query);

    assert!(has_node(&map, "svc:checkout"));
    assert!(has_node(&map, "ent:cif-0042"));
    assert!(has_node(&map, "sys:demo/shop"));
    for hidden in [
        "svc:billing",
        "ent:cif-0099",
        "sys:production/vault",
        "svc:stray",
        "def:name/vault-seal",
        "wl:demo/deployment/orphan",
    ] {
        assert!(!has_node(&map, hidden), "{hidden} leaked into scope demo");
    }
    assert!(map
        .nodes
        .iter()
        .all(|n| n.env.as_deref().is_none_or(|e| e == "demo")));
    assert_eq!(map.env.as_deref(), Some("demo"));

    let focused = assemble(
        &inputs,
        &StarQuery {
            focus: Some("sys:production/vault".to_string()),
            ..query
        },
    );
    assert!(focused.nodes.is_empty());
    assert!(focused.edges.is_empty());
}

fn chain() -> StarInputs {
    StarInputs {
        org_units: org(),
        entity_owners: owners(&[
            ("cif-0001", "platform/edge/edge-team"),
            ("cif-0002", "platform/edge/edge-team"),
            ("cif-0003", "platform/edge/edge-team"),
            ("cif-0004", "platform/edge/edge-team"),
        ]),
        services: vec![
            svc_ent("a", "cif-0001"),
            svc_ent("b", "cif-0002"),
            svc_ent("c", "cif-0003"),
            svc_ent("d", "cif-0004"),
        ],
        calls: vec![
            CallRow {
                client: "a".to_string(),
                server: "b".to_string(),
                calls: 1,
                ..CallRow::default()
            },
            CallRow {
                client: "b".to_string(),
                server: "c".to_string(),
                calls: 1,
                ..CallRow::default()
            },
            CallRow {
                client: "c".to_string(),
                server: "d".to_string(),
                calls: 1,
                ..CallRow::default()
            },
        ],
        ..StarInputs::default()
    }
}

#[test]
fn focus_keeps_the_neighbourhood_and_its_spine() {
    let inputs = chain();
    let query = StarQuery {
        focus: Some("svc:a".to_string()),
        depth: Some(1),
        ..StarQuery::default()
    };
    let map = assemble(&inputs, &query);

    // One hop: the callee and the entity; plus the spine up to the root.
    assert!(has_node(&map, "svc:a"));
    assert!(has_node(&map, "svc:b"));
    assert!(has_node(&map, "ent:cif-0001"));
    assert!(has_node(&map, "ent:cif-0002"));
    assert!(has_node(&map, "org:platform/edge/edge-team"));
    assert!(has_node(&map, "org:"));
    assert!(!has_node(&map, "svc:c"));
    assert!(!has_node(&map, "svc:d"));
    assert!(!has_node(&map, "org:platform/data"));
    assert_eq!(map.focus.as_deref(), Some("svc:a"));
    assert_eq!(map.depth, Some(1));
    assert!(map.counts.pruned > 0);
    assert!(map
        .edges
        .iter()
        .all(|e| has_node(&map, &e.from) && has_node(&map, &e.to)));
}

#[test]
fn focus_depth_defaults_to_two_and_widens_with_depth() {
    let inputs = chain();
    let default_depth = assemble(
        &inputs,
        &StarQuery {
            focus: Some("svc:a".to_string()),
            ..StarQuery::default()
        },
    );
    assert_eq!(default_depth.depth, Some(DEFAULT_DEPTH));
    assert!(has_node(&default_depth, "svc:c"));
    assert!(!has_node(&default_depth, "svc:d"));

    let wide = assemble(
        &inputs,
        &StarQuery {
            focus: Some("svc:a".to_string()),
            depth: Some(3),
            ..StarQuery::default()
        },
    );
    assert!(has_node(&wide, "svc:d"));
}

#[test]
fn an_entity_focus_resolves_whatever_its_case() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc_ent("checkout", "CIF-0042"), svc("Ledger")],
        ..StarInputs::default()
    };
    for asked in ["ent:CIF-0042", "ent:cif-0042", "ent:Cif-0042"] {
        let query = StarQuery {
            focus: Some(asked.to_string()),
            ..StarQuery::default()
        };
        let map = assemble(&inputs, &query);
        assert_eq!(map.focus_found, Some(true), "{asked}");
        assert_eq!(map.focus.as_deref(), Some("ent:cif-0042"), "the node's id");
        assert_eq!(node(&map, "ent:cif-0042").label, "CIF-0042");
    }

    // Only entity ids fold case: a service is named as it reports itself.
    let query = StarQuery {
        focus: Some("svc:ledger".to_string()),
        ..StarQuery::default()
    };
    assert_eq!(assemble(&inputs, &query).focus_found, Some(false));
}

#[test]
fn unknown_focus_returns_an_empty_map() {
    let map = assemble(
        &chain(),
        &StarQuery {
            focus: Some("svc:nope".to_string()),
            ..StarQuery::default()
        },
    );
    assert!(map.nodes.is_empty());
    assert_eq!(map.counts.nodes, 0);
    assert_eq!(map.focus_found, Some(false));
    assert_eq!(build(&chain()).focus_found, None, "no focus was asked for");
    let known = assemble(
        &chain(),
        &StarQuery {
            focus: Some("svc:a".to_string()),
            ..StarQuery::default()
        },
    );
    assert_eq!(known.focus_found, Some(true));
}

#[test]
fn kinds_filter_repoints_parents_to_the_nearest_kept_ancestor() {
    let map = assemble(
        &chain(),
        &StarQuery {
            kinds: Some(vec![StarKind::Org, StarKind::Service]),
            ..StarQuery::default()
        },
    );

    assert!(map
        .nodes
        .iter()
        .all(|n| matches!(n.kind, StarKind::Org | StarKind::Service)));
    assert_eq!(
        node(&map, "svc:a").parent.as_deref(),
        Some("org:platform/edge/edge-team")
    );
    assert_eq!(node(&map, "org:platform/edge/edge-team").children, 4);
    assert_eq!(map.counts.pruned, 4);
}

fn large() -> StarInputs {
    let mut inputs = StarInputs {
        org_units: org(),
        ..StarInputs::default()
    };
    for i in 0..20 {
        let entity = format!("cif-{i:04}");
        let team = if i < 10 {
            "edge/edge-team"
        } else {
            "data/data-team"
        };
        inputs
            .entity_owners
            .insert(entity.clone(), format!("platform/{team}"));
        let system = format!("system-{i:02}");
        for j in 0..3 {
            let name = format!("svc-{i:02}-{j}");
            inputs.services.push(ServiceRow {
                system: Some(system.clone()),
                ..svc_ent(&name, &entity)
            });
            inputs.workloads.push(workload(&name, &[("app", &name)]));
        }
        inputs.systems.push(SystemRow {
            experiments: vec![exp(&format!("exp-{i:02}"), i % 4 != 0)],
            ..sys(
                &system,
                &[("chaos", if i % 5 == 0 { "missing" } else { "covered" })],
            )
        });
        inputs.risks.push(risk(
            &system,
            if i % 2 == 0 { "high" } else { "low" },
            i % 3 == 0,
        ));
        inputs.calls.push(CallRow {
            client: format!("svc-{i:02}-0"),
            server: format!("svc-{:02}-1", (i + 1) % 20),
            calls: 5,
            errors: 1,
            avg_duration_ns: 100.0,
        });
    }
    inputs
}

#[test]
fn budget_clusters_the_deepest_rings_first() {
    let inputs = large();
    let full = build(&inputs);
    assert!(full.clusters.is_empty());
    assert_eq!(full.counts.clustered, 0);

    let query = StarQuery {
        budget: 120,
        ..StarQuery::default()
    };
    let map = assemble(&inputs, &query);

    assert!(map.nodes.len() <= 120, "{} nodes", map.nodes.len());
    assert_eq!(map.counts.nodes, map.nodes.len());
    assert_eq!(map.counts.edges, map.edges.len());
    assert!(!map.clusters.is_empty());
    assert_eq!(
        map.counts.clustered,
        map.clusters.iter().map(|c| c.members).sum::<usize>()
    );
    assert_eq!(
        full.nodes.len(),
        map.nodes.len() - map.clusters.len() + map.counts.clustered
    );
    // Satellites and workloads go before services and systems.
    assert!(map.nodes.iter().all(|n| n.kind != StarKind::Def));
    assert!(map.nodes.iter().any(|n| n.kind == StarKind::System));
    let cluster = node(&map, "cluster:org:platform/edge/edge-team");
    assert_eq!(cluster.kind, StarKind::Cluster);
    assert_eq!(
        cluster.parent.as_deref(),
        Some("org:platform/edge/edge-team")
    );
    assert_eq!(
        cluster.label,
        format!("edge-team ({})", cluster.members.unwrap_or_default())
    );
    assert!(map
        .edges
        .iter()
        .all(|e| has_node(&map, &e.from) && has_node(&map, &e.to) && e.from != e.to));
    assert!(map
        .nodes
        .iter()
        .all(|n| n.parent.as_deref().is_none_or(|p| has_node(&map, p))));
}

#[test]
fn clustering_merges_parallel_edges_and_keeps_the_worst_state() {
    let inputs = large();
    let map = assemble(
        &inputs,
        &StarQuery {
            budget: 12,
            ..StarQuery::default()
        },
    );

    let edge_team = "cluster:org:platform/edge/edge-team";
    let data_team = "cluster:org:platform/data/data-team";
    let merged = edge(&map, edge_team, StarRel::Calls, data_team).expect("merged calls edge");
    // Only svc-09-0 -> svc-10-1 crosses from the edge team to the data team.
    assert_eq!(merged.weight, Some(5));
    let summary = map
        .clusters
        .iter()
        .find(|c| c.id == edge_team)
        .expect("cluster summary");
    assert_eq!(summary.worst.gap, Some(Gap::Missing));
    assert_eq!(summary.worst.risk.as_deref(), Some("high"));
    assert_eq!(node(&map, edge_team).gap, Some(Gap::Missing));
    assert!(node(&map, edge_team).risks.suppressed > 0);
    assert!(map.nodes.iter().any(|n| n.kind == StarKind::Org));
}

#[test]
fn clustering_is_byte_identical_for_the_same_input() {
    let inputs = large();
    let query = StarQuery {
        budget: 60,
        ..StarQuery::default()
    };
    let first = serde_json::to_string(&assemble(&inputs, &query)).expect("serialise");
    let second = serde_json::to_string(&assemble(&inputs, &query)).expect("serialise");
    assert_eq!(first, second);
}

#[test]
fn output_is_stable_under_input_reordering() {
    let inputs = large();
    let mut shuffled = inputs.clone();
    shuffled.org_units.reverse();
    shuffled.services.reverse();
    shuffled.calls.reverse();
    shuffled.systems.reverse();
    shuffled.workloads.reverse();
    shuffled.risks.reverse();
    shuffled.services.rotate_left(7);
    for system in &mut shuffled.systems {
        system.disciplines.reverse();
        system.experiments.reverse();
    }

    for budget in [DEFAULT_BUDGET, 60] {
        let query = StarQuery {
            budget,
            ..StarQuery::default()
        };
        let a = serde_json::to_string(&assemble(&inputs, &query)).expect("serialise");
        let b = serde_json::to_string(&assemble(&shuffled, &query)).expect("serialise");
        assert_eq!(a, b, "budget {budget}");
    }
}

#[test]
fn nodes_and_edges_are_sorted_and_counted() {
    let map = build(&large());
    let node_ids: Vec<&str> = ids(&map);
    let mut sorted = node_ids.clone();
    sorted.sort_unstable();
    assert_eq!(node_ids, sorted);
    let edge_keys: Vec<(&str, StarRel, &str)> = map
        .edges
        .iter()
        .map(|e| (e.from.as_str(), e.rel, e.to.as_str()))
        .collect();
    let mut sorted_edges = edge_keys.clone();
    sorted_edges.sort_unstable();
    assert_eq!(edge_keys, sorted_edges);
    assert_eq!(map.counts.nodes, map.nodes.len());
    assert_eq!(map.counts.edges, map.edges.len());
}

#[test]
fn overlays_that_do_not_exist_yet_are_null() {
    let map = build(&large());
    assert!(map.maturity.is_none());
    assert!(map.disclaimer.contains("EVIDENCE"));
    let json = serde_json::to_value(&map).expect("serialise");
    for n in json["nodes"].as_array().expect("nodes") {
        assert!(n["slo"].is_null());
        assert!(n["dora"].is_null());
        assert!(n["maturity"].is_null());
        assert_eq!(n["slo_count"], 0);
    }
    assert_eq!(json["nodes"][0]["id"], "def:name/exp-00");
    assert_eq!(json["nodes"][0]["kind"], "def");
    assert_eq!(json["edges"][0]["source"], "evidence");
}

#[test]
fn declared_dependency_links_services_and_keeps_unseen_ones() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout")],
        depends: vec![DependsRow {
            from: "checkout".to_string(),
            to: "ledger".to_string(),
        }],
        gaps: vec![GapRow {
            id: "gap:tumult-net::partition".to_string(),
            label: "tumult-net::partition".to_string(),
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let depends =
        edge(&map, "svc:checkout", StarRel::DependsOn, "svc:ledger").expect("declared edge");
    assert_eq!(depends.source, EdgeSource::Declared);
    assert!(node(&map, "svc:ledger").declared);
    let gap = node(&map, "gap:tumult-net::partition");
    assert_eq!(gap.kind, StarKind::Gap);
    assert_eq!(gap.gap, Some(Gap::Missing));
}

#[test]
fn inputs_list_the_names_the_caller_resolves_owners_for() {
    let inputs = StarInputs {
        services: vec![svc_ent("checkout", " CIF-0042 "), svc("plain")],
        workloads: vec![workload("mq", &[("ict.entity.id", "cif-0004")])],
        systems: vec![SystemRow {
            experiments: vec![exp("queue-failover", true)],
            ..sys("mq", &[])
        }],
        runs: vec![run("r1", "queue-loss", "mq", false)],
        definitions: vec![DefinitionRow {
            id: Some("def-1".to_string()),
            name: "never-run".to_string(),
        }],
        ..StarInputs::default()
    };
    let entities: Vec<String> = inputs.entity_ids().into_iter().collect();
    assert_eq!(entities, ["CIF-0042", "cif-0004"]);
    let experiments: Vec<String> = inputs.experiment_names().into_iter().collect();
    assert_eq!(experiments, ["never-run", "queue-failover", "queue-loss"]);
}

#[test]
fn an_owner_the_caller_did_not_resolve_is_no_owner() {
    // The map never matches patterns itself: `cif-*` is a name here, not
    // a glob, so nothing is owned through it.
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-*", "platform/edge/edge-team")]),
        services: vec![svc_ent("checkout", "cif-0042")],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(
        node(&map, "ent:cif-0042").parent.as_deref(),
        Some("org:(unassigned)")
    );
}

#[test]
fn entity_ids_that_differ_only_by_case_are_one_node() {
    let rows = |first: &str, second: &str| StarInputs {
        org_units: org(),
        entity_owners: owners(&[
            ("CIF-0042", "platform/data/data-team"),
            ("cif-0042", "platform/data/data-team"),
        ]),
        services: vec![svc_ent("a", first), svc_ent("b", second)],
        workloads: vec![workload("c", &[("ict.entity.id", "Cif-0042")])],
        ..StarInputs::default()
    };
    let map = build(&rows("CIF-0042", "cif-0042"));
    let entities: Vec<&str> = ids(&map)
        .into_iter()
        .filter(|id| id.starts_with("ent:"))
        .collect();
    assert_eq!(entities, ["ent:cif-0042"]);
    let entity = node(&map, "ent:cif-0042");
    assert_eq!(entity.label, "cif-0042", "the agreed form is the one shown");
    assert_eq!(
        entity.flags,
        [Flag::MalformedId],
        "some reporter does not use the agreed form"
    );
    assert_eq!(
        entity.parent.as_deref(),
        Some("org:platform/data/data-team")
    );
    for service in ["svc:a", "svc:b"] {
        assert!(edge(&map, service, StarRel::Implements, "ent:cif-0042").is_some());
    }

    // Row order changes nothing.
    let swapped = build(&rows("cif-0042", "CIF-0042"));
    assert_eq!(
        serde_json::to_value(&swapped).expect("serialise"),
        serde_json::to_value(&map).expect("serialise")
    );

    // With no agreed spelling among them, the first in byte order shows.
    let shouting = build(&StarInputs {
        org_units: org(),
        services: vec![svc_ent("a", "Cif-0042"), svc_ent("b", "CIF-0042")],
        ..StarInputs::default()
    });
    assert_eq!(node(&shouting, "ent:cif-0042").label, "CIF-0042");
}

#[test]
fn entity_ids_are_shown_as_reported_and_malformed_ones_are_flagged() {
    let long = format!("cif-{}", "0".repeat(60));
    let inputs = StarInputs {
        org_units: org(),
        services: vec![
            svc_ent("a", "CIF-0042"),
            svc_ent("b", "cif-0043"),
            svc_ent("c", "cif"),
            svc_ent("d", &long),
            svc_ent("e", "9if-1"),
            svc_ent("f", "cif--1"),
            svc_ent("g", "cif-00a-b2"),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let flagged = |id: &str| node(&map, id).flags.contains(&Flag::MalformedId);
    assert!(flagged("ent:cif-0042"), "upper case is not the id form");
    assert_eq!(node(&map, "ent:cif-0042").label, "CIF-0042");
    assert!(!has_node(&map, "ent:CIF-0042"), "the node id is lower case");
    assert!(!flagged("ent:cif-0043"));
    assert!(flagged("ent:cif"), "one segment");
    assert!(flagged(&format!("ent:{long}")), "64 characters");
    assert!(flagged("ent:9if-1"), "starts with a digit");
    assert!(flagged("ent:cif--1"), "empty segment");
    assert!(!flagged("ent:cif-00a-b2"));
    let json = serde_json::to_value(node(&map, "ent:cif-0042")).expect("serialise");
    assert_eq!(json["flags"], serde_json::json!(["malformed_id"]));
    assert_eq!(
        serde_json::to_value(node(&map, "ent:cif-0043")).expect("serialise")["flags"],
        serde_json::json!([])
    );
}

#[test]
fn disagreeing_owners_are_flagged() {
    let owned = |service: &str, entity: &str, owner: &str| ServiceRow {
        entity_owner: Some(owner.to_string()),
        ..svc_ent(service, entity)
    };
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[
            ("cif-0001", "platform/data/data-team"),
            ("cif-0002", "platform/edge/edge-team"),
        ]),
        services: vec![
            // Telemetry says edge-team, org.yaml says data-team.
            owned("a", "cif-0001", "edge-team"),
            // Both agree.
            owned("b", "cif-0002", "platform/edge/edge-team"),
            // Two services report two owners, org.yaml says nothing.
            owned("c", "cif-0003", "edge-team"),
            owned("d", "cif-0003", "data-team"),
            // An owner nobody knows against a declared one.
            owned("e", "cif-0004", "ghost-team"),
        ],
        ..StarInputs::default()
    };
    let mut inputs = inputs;
    inputs.entity_owners.insert(
        "cif-0004".to_string(),
        "platform/data/data-team".to_string(),
    );
    let map = build(&inputs);

    let flags = |id: &str| node(&map, id).flags.clone();
    assert_eq!(flags("ent:cif-0001"), [Flag::OwnerConflict]);
    assert_eq!(
        node(&map, "ent:cif-0001").parent.as_deref(),
        Some("org:platform/edge/edge-team"),
        "telemetry still wins the placement"
    );
    assert!(flags("ent:cif-0002").is_empty());
    assert_eq!(flags("ent:cif-0003"), [Flag::MultipleOwners]);
    assert_eq!(flags("ent:cif-0004"), [Flag::OwnerConflict]);
}

#[test]
fn ids_escape_their_separators() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![ServiceRow {
            system: Some("pay/eu|1".to_string()),
            component: Some("api/v2".to_string()),
            environment: Some("eu/west".to_string()),
            ..svc_ent("gate|way/a", "cif-0042")
        }],
        runs: vec![RunRow {
            environment: Some("eu/west".to_string()),
            ..run("r/1|x", "exp/50%|a", "pay/eu|1", true)
        }],
        ..StarInputs::default()
    };
    let map = assemble(
        &inputs,
        &StarQuery {
            include_runs: true,
            ..StarQuery::default()
        },
    );

    let system = "sys:eu%2Fwest/pay%2Feu%7C1";
    assert_eq!(node(&map, system).label, "pay/eu|1");
    assert_eq!(node(&map, system).env.as_deref(), Some("eu/west"));
    let component = "cmp:eu%2Fwest/pay%2Feu%7C1/api%2Fv2";
    assert_eq!(node(&map, component).parent.as_deref(), Some(system));
    assert_eq!(node(&map, "svc:gate%7Cway%2Fa").label, "gate|way/a");
    assert_eq!(node(&map, "def:name/exp%2F50%25%7Ca").label, "exp/50%|a");
    assert!(has_node(&map, "run:r%2F1%7Cx"));
    for e in &map.edges {
        assert_eq!(e.id.matches('|').count(), 2, "{}", e.id);
    }
}

#[test]
fn a_dash_environment_is_not_the_missing_environment() {
    let on = |env: Option<&str>| ServiceRow {
        system: Some("pay".to_string()),
        environment: env.map(str::to_string),
        ..svc(&format!("pay-{}", env.unwrap_or("none")))
    };
    let inputs = StarInputs {
        org_units: org(),
        services: vec![on(Some("-")), on(None)],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(node(&map, "sys:-/pay").env, None);
    assert_eq!(node(&map, "sys:%2D/pay").env.as_deref(), Some("-"));
}

#[test]
fn a_definition_known_by_name_never_takes_a_registry_id() {
    let inputs = StarInputs {
        org_units: org(),
        definitions: vec![DefinitionRow {
            id: Some("queue-failover".to_string()),
            name: "registered-under-that-id".to_string(),
        }],
        systems: vec![sys("mq", &[("chaos", "covered")])],
        runs: vec![run("r1", "queue-failover", "mq", false)],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(
        node(&map, "def:queue-failover").label,
        "registered-under-that-id"
    );
    assert_eq!(node(&map, "def:queue-failover").evidence.runs, 0);
    assert_eq!(
        node(&map, "def:name/queue-failover").label,
        "queue-failover"
    );
    assert_eq!(node(&map, "def:name/queue-failover").evidence.runs, 1);
}

#[test]
fn entity_gap_is_best_of_and_the_roll_up_counts_what_it_hides() {
    let mut services = Vec::new();
    let mut systems = vec![SystemRow {
        experiments: vec![exp("pay-failover", false)],
        ..sys("pay-0", &[("chaos", "covered")])
    }];
    for i in 0..6 {
        services.push(ServiceRow {
            system: Some(format!("pay-{i}")),
            ..svc_ent(&format!("svc-{i}"), "cif-0042")
        });
    }
    systems.push(sys("pay-5", &[("chaos", "stale")]));
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-0042", "platform/edge/edge-team")]),
        services,
        systems,
        runs: vec![run("r1", "pay-failover", "pay-0", true)],
        risks: vec![
            risk("pay-0", "high", false),
            risk("pay-1", "low", true),
            risk("pay-1", "low", false),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let entity = node(&map, "ent:cif-0042");
    assert_eq!(entity.gap, None, "one tested system is enough: best of");
    let rollup = entity.rollup.as_ref().expect("entity roll-up");
    assert_eq!(rollup.systems, 6);
    assert_eq!(rollup.untested_systems, 4);
    assert_eq!(rollup.stale_systems, 1);
    assert_eq!(rollup.gaps, 5);
    assert_eq!(rollup.failed, 1);
    assert_eq!(rollup.risks_open, 2);
    assert_eq!(rollup.risks_suppressed, 1);

    // The same numbers reach every unit above the entity, and no other.
    for unit in [
        "org:platform/edge/edge-team",
        "org:platform/edge",
        "org:platform",
        "org:",
    ] {
        let up = node(&map, unit).rollup.as_ref().expect("org roll-up");
        assert_eq!(
            (up.systems, up.untested_systems, up.stale_systems),
            (6, 4, 1),
            "{unit}"
        );
        assert_eq!(
            (up.failed, up.risks_open, up.risks_suppressed),
            (1, 2, 1),
            "{unit}"
        );
        assert_eq!(up.gaps, 5, "{unit}");
    }
    let other = node(&map, "org:platform/data")
        .rollup
        .as_ref()
        .expect("roll-up");
    assert_eq!((other.systems, other.gaps, other.risks_open), (0, 0, 0));
    assert!(node(&map, "sys:demo/pay-0").rollup.is_none());
}

#[test]
fn a_map_built_from_capped_reads_says_it_is_truncated() {
    let whole = StarInputs {
        org_units: org(),
        services: vec![svc("checkout")],
        ..StarInputs::default()
    };
    assert!(!build(&whole).truncated);
    let json = serde_json::to_value(build(&whole)).expect("serialise");
    assert_eq!(json["truncated"], false);

    let capped = StarInputs {
        truncated: true,
        ..whole
    };
    assert!(build(&capped).truncated);
}

#[test]
fn risks_without_a_node_are_counted_as_unplaced() {
    let inputs = StarInputs {
        org_units: org(),
        systems: vec![sys("pay", &[("chaos", "covered")])],
        risks: vec![
            risk("pay", "high", false),
            risk("nowhere", "high", false),
            RiskRow {
                environment: None,
                ..risk("nobody", "low", true)
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(map.counts.risks_open, 1);
    assert_eq!(map.counts.risks_unplaced, 2);

    // A scoped caller counts only what is in its environments: not a
    // risk elsewhere, and not one with no environment at all.
    let scoped = |env: &str| {
        let query = StarQuery {
            scope: Some(vec![env.to_string()]),
            ..StarQuery::default()
        };
        assemble(&inputs, &query).counts.risks_unplaced
    };
    assert_eq!(scoped("other"), 0);
    assert_eq!(scoped("demo"), 1, "the one naming `nowhere` in demo");
}

#[test]
fn a_risk_on_a_node_dropped_for_scope_is_not_counted_as_unplaced() {
    let on_workload = |name: &str| RiskRow {
        target: None,
        environment: None,
        subject: Some(RiskSubject::Workload {
            namespace: "demo".to_string(),
            name: name.to_string(),
        }),
        ..risk("", "high", false)
    };
    let inputs = StarInputs {
        org_units: org(),
        services: vec![
            svc("checkout"),
            ServiceRow {
                environment: Some("production".to_string()),
                ..svc("billing")
            },
        ],
        workloads: vec![
            workload("checkout", &[("app", "checkout")]),
            workload("vault", &[("resilience.target.environment", "production")]),
        ],
        risks: vec![
            on_workload("checkout"),
            // Its workload is labelled for an environment out of scope.
            on_workload("vault"),
            // Its service reports only from production.
            RiskRow {
                environment: None,
                ..risk("billing", "high", false)
            },
        ],
        ..StarInputs::default()
    };

    // Everything has a node for a caller who may see everything.
    let open = build(&inputs);
    assert_eq!(open.counts.risks_unplaced, 0);
    assert_eq!(open.counts.risks_open, 3);

    let scoped = assemble(
        &inputs,
        &StarQuery {
            scope: Some(vec!["demo".to_string()]),
            ..StarQuery::default()
        },
    );
    assert!(!has_node(&scoped, "wl:demo/deployment/vault"));
    assert!(!has_node(&scoped, "svc:billing"));
    assert_eq!(node(&scoped, "wl:demo/deployment/checkout").risks.open, 1);
    assert_eq!(scoped.counts.risks_open, 1);
    assert_eq!(
        scoped.counts.risks_unplaced, 0,
        "a hidden node's risk must not show as a count"
    );
}

#[test]
fn gap_and_risk_counts_do_not_change_with_the_budget() {
    let full = build(&large());
    assert!(full.counts.gaps > 0);
    for budget in [60, 20, 5] {
        let map = assemble(
            &large(),
            &StarQuery {
                budget,
                ..StarQuery::default()
            },
        );
        assert!(map.counts.clustered > 0, "budget {budget} clusters");
        assert_eq!(map.counts.gaps, full.counts.gaps, "budget {budget}");
        assert_eq!(map.counts.risks_open, full.counts.risks_open);
        assert_eq!(map.counts.risks_suppressed, full.counts.risks_suppressed);
    }
}

#[test]
fn an_out_of_scope_workload_leaves_no_trace() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![ServiceRow {
            system: Some("pay".to_string()),
            ..svc_ent("checkout", "cif-0042")
        }],
        workloads: vec![
            workload(
                "pay-batch",
                &[
                    ("resilience.target.environment", "aaa"),
                    ("resilience.target.system", "pay"),
                    ("ict.entity.id", "cif-0042"),
                    ("ict.entity.tier", "critical"),
                    ("ict.entity.owner", "data-team"),
                ],
            ),
            // No environment of its own and nothing visible to hang from.
            workload(
                "drifter",
                &[
                    ("resilience.target.system", "elsewhere"),
                    ("ict.entity.id", "cif-0042"),
                    ("ict.entity.tier", "critical"),
                ],
            ),
        ],
        ..StarInputs::default()
    };
    let map = assemble(
        &inputs,
        &StarQuery {
            scope: Some(vec!["demo".to_string()]),
            ..StarQuery::default()
        },
    );
    let entity = node(&map, "ent:cif-0042");
    assert_eq!(entity.env.as_deref(), Some("demo"));
    assert_eq!(
        entity.tier, None,
        "the hidden workload's tier does not leak"
    );
    assert_eq!(entity.parent.as_deref(), Some("org:(unassigned)"));
    assert!(
        ids(&map).iter().all(|id| !id.contains("aaa")),
        "{:?}",
        ids(&map)
    );
    assert!(!ids(&map).iter().any(|id| id.starts_with("wl:")));

    // The unscoped caller still sees both.
    let open = build(&inputs);
    assert!(has_node(&open, "wl:demo/deployment/pay-batch"));
    assert!(has_node(&open, "sys:aaa/pay"));
    assert!(has_node(&open, "wl:demo/deployment/drifter"));
}

#[test]
fn experiment_owner_is_the_smallest_owned_experiment_name() {
    let inputs = StarInputs {
        org_units: org(),
        experiment_owners: owners(&[
            ("b-exp", "platform/edge/edge-team"),
            ("c-exp", "platform/data/data-team"),
        ]),
        systems: vec![SystemRow {
            experiments: vec![exp("c-exp", true), exp("a-exp", true), exp("b-exp", true)],
            ..sys("pay", &[("chaos", "covered")])
        }],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(
        node(&map, "sys:demo/pay").parent.as_deref(),
        Some("org:platform/edge/edge-team"),
        "a-exp has no owner, b-exp sorts before c-exp"
    );
}

fn peer(client: &str, name: &str, calls: u64) -> PeerRow {
    PeerRow {
        client: client.to_string(),
        peer: name.to_string(),
        environment: Some("demo".to_string()),
        calls,
        ..PeerRow::default()
    }
}

#[test]
fn a_called_peer_is_an_external_node_under_its_busiest_caller() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout"), svc("ledger")],
        calls: vec![CallRow {
            client: "checkout".to_string(),
            server: "ledger".to_string(),
            calls: 9,
            ..CallRow::default()
        }],
        peers: vec![
            PeerRow {
                errors: 1,
                avg_duration_ns: 2_000.0,
                technology: Some("postgresql".to_string()),
                ..peer("checkout", "payments-db", 2)
            },
            PeerRow {
                avg_duration_ns: 1_000.0,
                ..peer("ledger", "payments-db", 3)
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let db = node(&map, "ext:payments-db");
    assert_eq!(db.kind, StarKind::Ext);
    assert_eq!(db.label, "payments-db");
    assert_eq!(db.env.as_deref(), Some("demo"));
    assert_eq!(
        db.parent.as_deref(),
        Some("svc:ledger"),
        "three calls beat two"
    );
    assert_eq!(db.technology.as_deref(), Some("postgresql"));
    assert!(!db.declared);
    let calls = edge(&map, "svc:checkout", StarRel::Calls, "ext:payments-db").expect("calls edge");
    assert_eq!(calls.source, EdgeSource::Observed);
    assert_eq!(
        (calls.weight, calls.errors, calls.avg_duration_ns),
        (Some(2), Some(1), Some(2_000.0))
    );
    let other = edge(&map, "svc:ledger", StarRel::Calls, "ext:payments-db").expect("calls edge");
    assert_eq!((other.weight, other.errors), (Some(3), Some(0)));
    assert_eq!(node(&map, "svc:checkout").technology, None);
    assert_eq!(node(&map, "svc:ledger").children, 1);
    assert_eq!(
        node(&map, "svc:ledger").parent.as_deref(),
        Some("org:(unassigned)"),
        "a call between services moves no service"
    );
}

#[test]
fn a_peer_with_equal_callers_hangs_from_the_smaller_name_in_any_order() {
    let rows = vec![
        peer("ledger", "cache", 2),
        peer("checkout", "cache", 1),
        peer("checkout", "cache", 1),
    ];
    let mut reversed = rows.clone();
    reversed.reverse();
    for peers in [rows, reversed] {
        let inputs = StarInputs {
            org_units: org(),
            services: vec![svc("checkout"), svc("ledger")],
            peers,
            ..StarInputs::default()
        };
        let map = build(&inputs);
        assert_eq!(
            node(&map, "ext:cache").parent.as_deref(),
            Some("svc:checkout")
        );
        let calls = edge(&map, "svc:checkout", StarRel::Calls, "ext:cache").expect("calls edge");
        assert_eq!(calls.weight, Some(2), "two rows of one caller add up");
    }
}

#[test]
fn a_peer_takes_the_smallest_environment_and_technology_of_its_calls() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout"), svc("ledger")],
        peers: vec![
            PeerRow {
                environment: Some("staging".to_string()),
                technology: Some("postgresql".to_string()),
                ..peer("checkout", "orders", 1)
            },
            PeerRow {
                technology: Some("mysql".to_string()),
                ..peer("ledger", "orders", 1)
            },
            PeerRow {
                technology: None,
                ..peer("ledger", "orders", 1)
            },
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    let orders = node(&map, "ext:orders");
    assert_eq!(orders.env.as_deref(), Some("demo"));
    assert_eq!(orders.technology.as_deref(), Some("mysql"));
}

#[test]
fn a_peer_whose_caller_is_not_on_the_map_is_left_out() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout")],
        peers: vec![peer("ghost", "payments-db", 4)],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert!(!has_node(&map, "ext:payments-db"), "{:?}", ids(&map));
}

#[test]
fn a_scoped_caller_sees_a_peer_only_through_calls_in_its_environments() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![
            svc("checkout"),
            ServiceRow {
                environment: Some("production".to_string()),
                ..svc("billing")
            },
        ],
        peers: vec![
            peer("checkout", "shared-db", 2),
            PeerRow {
                environment: Some("alpha".to_string()),
                ..peer("checkout", "shared-db", 5)
            },
            PeerRow {
                environment: Some("production".to_string()),
                ..peer("billing", "billing-db", 1)
            },
        ],
        ..StarInputs::default()
    };
    let query = StarQuery {
        scope: Some(vec!["demo".to_string()]),
        ..StarQuery::default()
    };
    let map = assemble(&inputs, &query);

    let shared = node(&map, "ext:shared-db");
    assert_eq!(shared.env.as_deref(), Some("demo"), "alpha is hidden");
    assert_eq!(shared.parent.as_deref(), Some("svc:checkout"));
    let calls = edge(&map, "svc:checkout", StarRel::Calls, "ext:shared-db").expect("calls edge");
    assert_eq!(calls.weight, Some(2), "only the calls made in demo");
    assert!(!has_node(&map, "ext:billing-db"), "{:?}", ids(&map));

    let open = build(&inputs);
    assert_eq!(node(&open, "ext:shared-db").env.as_deref(), Some("alpha"));
    assert_eq!(
        node(&open, "ext:billing-db").env.as_deref(),
        Some("production")
    );
}

#[test]
fn a_called_peer_is_untested_unless_a_system_of_its_name_has_evidence() {
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout")],
        systems: vec![
            sys("Payments-DB", &[("chaos", "covered")]),
            sys("cache", &[("chaos", "missing")]),
        ],
        peers: vec![
            peer("checkout", "payments-db", 1),
            peer("checkout", "cache", 1),
            peer("checkout", "queue", 1),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(node(&map, "ext:payments-db").gap, None, "tested by name");
    assert_eq!(node(&map, "ext:cache").gap, Some(Gap::Missing));
    assert_eq!(node(&map, "ext:queue").gap, Some(Gap::Missing));
}

#[test]
fn a_peer_risk_belongs_to_its_external_node_and_never_to_a_service_of_its_name() {
    let on_peer = |name: &str| RiskRow {
        environment: None,
        subject: Some(RiskSubject::Peer(name.to_string())),
        ..risk(name, "medium", false)
    };
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout"), svc("payments-db"), svc("cache-db")],
        peers: vec![peer("checkout", "payments-db", 1)],
        // cache-db is a service on the map, and no peer of that name is.
        risks: vec![on_peer("payments-db"), on_peer("cache-db")],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    assert_eq!(node(&map, "ext:payments-db").risks.open, 1);
    assert_eq!(node(&map, "svc:payments-db").risks.open, 0);
    assert_eq!(node(&map, "svc:cache-db").risks.open, 0);
    assert_eq!(
        map.counts.risks_unplaced, 1,
        "the peer cache-db is not on the map"
    );
}

fn function(id: &str, tier: &str, unit: Option<&str>, services: &[&str]) -> FunctionRow {
    FunctionRow {
        id: id.to_string(),
        tier: tier.to_string(),
        org_unit: unit.map(str::to_string),
        services: services.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[test]
fn a_register_function_is_a_declared_entity_owned_by_its_unit() {
    let inputs = StarInputs {
        org_units: org(),
        functions: vec![function("cif-0042", "critical", Some("platform/edge"), &[])],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let entity = node(&map, "ent:cif-0042");
    assert_eq!(entity.kind, StarKind::Entity);
    assert!(entity.declared, "known from the register only");
    assert_eq!(entity.tier.as_deref(), Some("critical"));
    assert_eq!(entity.gap, Some(Gap::Missing), "nothing tests it");
    assert_eq!(entity.parent.as_deref(), Some("org:platform/edge"));
    let owns = edge(&map, "org:platform/edge", StarRel::Owns, "ent:cif-0042").expect("owns edge");
    assert_eq!(owns.source, EdgeSource::Declared);
}

#[test]
fn a_register_function_is_implemented_by_the_services_the_caller_resolved() {
    // A service of another entity, in another environment, seen later.
    let other = ServiceRow {
        environment: Some("aaa".to_string()),
        last_seen_ns: 2_000,
        ..svc_ent("other", "cif-0009")
    };
    let inputs = StarInputs {
        org_units: org(),
        services: vec![svc("checkout-api"), other],
        functions: vec![function(
            "cif-0042",
            "critical",
            None,
            &["checkout-api", "order-archive"],
        )],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    for service in ["svc:checkout-api", "svc:order-archive"] {
        let implements =
            edge(&map, service, StarRel::Implements, "ent:cif-0042").expect("implements edge");
        assert_eq!(implements.source, EdgeSource::Declared, "{service}");
        assert_eq!(
            node(&map, service).parent.as_deref(),
            Some("ent:cif-0042"),
            "{service}"
        );
    }
    assert!(
        !node(&map, "svc:checkout-api").declared,
        "seen in telemetry"
    );
    let archive = node(&map, "svc:order-archive");
    assert_eq!(archive.kind, StarKind::Service);
    assert!(archive.declared, "named by the register only");
    let entity = node(&map, "ent:cif-0042");
    assert_eq!(
        entity.env.as_deref(),
        Some("demo"),
        "from its services only"
    );
    assert_eq!(entity.last_seen_ns, Some(1_000));
    assert_eq!(entity.parent.as_deref(), Some("org:(unassigned)"));
    let reported = node(&map, "ent:cif-0009");
    assert_eq!(reported.env.as_deref(), Some("aaa"), "from its own service");
    assert_eq!(reported.last_seen_ns, Some(2_000));
}

#[test]
fn a_service_the_register_maps_to_two_functions_is_no_conflict() {
    let inputs = StarInputs {
        services: vec![svc("gateway")],
        functions: vec![
            function("cif-0001", "important", None, &["gateway"]),
            function("cif-0002", "critical", None, &["gateway"]),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let gateway = node(&map, "svc:gateway");
    assert!(!gateway.conflict, "one service may serve many functions");
    assert_eq!(
        gateway.parent.as_deref(),
        Some("ent:cif-0002"),
        "it hangs from the most critical"
    );
}

#[test]
fn the_register_unit_owns_a_function_after_telemetry_and_the_assignment() {
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[("cif-0002", "platform/data/data-team")]),
        experiment_owners: owners(&[("queue-failover", "platform/data/data-team")]),
        services: vec![
            ServiceRow {
                entity_owner: Some("edge-team".to_string()),
                ..svc_ent("a", "cif-0003")
            },
            ServiceRow {
                system: Some("mq".to_string()),
                ..svc_ent("b", "cif-0004")
            },
        ],
        systems: vec![SystemRow {
            experiments: vec![exp("queue-failover", true)],
            ..sys("mq", &[("chaos", "covered")])
        }],
        functions: vec![
            function("cif-0001", "other", Some("platform/edge"), &[]),
            function("cif-0002", "other", Some("platform/data"), &[]),
            function("cif-0003", "other", Some("platform/edge"), &[]),
            function("cif-0004", "other", Some("platform/edge"), &[]),
            function("cif-0005", "other", Some("platform/gone"), &[]),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let owner = |entity: &str| {
        let parent = node(&map, entity).parent.clone().unwrap_or_default();
        let source = edge(&map, &parent, StarRel::Owns, entity).map(|e| e.source);
        (parent, source)
    };
    let declared = Some(EdgeSource::Declared);
    assert_eq!(
        owner("ent:cif-0001"),
        ("org:platform/edge".into(), declared)
    );
    assert_eq!(
        owner("ent:cif-0002"),
        ("org:platform/data/data-team".into(), declared),
        "the assignment comes first"
    );
    assert_eq!(
        owner("ent:cif-0003"),
        (
            "org:platform/edge/edge-team".into(),
            Some(EdgeSource::Telemetry)
        ),
        "telemetry comes first"
    );
    assert_eq!(
        owner("ent:cif-0004"),
        ("org:platform/edge".into(), declared),
        "the register comes before the experiments"
    );
    assert_eq!(
        owner("ent:cif-0005"),
        ("org:(unassigned)".into(), None),
        "a unit that is not on the map owns nothing"
    );
}

#[test]
fn the_register_unit_disagrees_only_with_an_owner_outside_it() {
    let owned = |service: &str, entity: &str, owner: &str| ServiceRow {
        entity_owner: Some(owner.to_string()),
        ..svc_ent(service, entity)
    };
    let inputs = StarInputs {
        org_units: org(),
        entity_owners: owners(&[
            ("cif-0001", "platform/data/data-team"),
            ("cif-0002", "platform/edge/edge-team"),
        ]),
        services: vec![
            owned("c", "cif-0003", "edge-team"),
            owned("d", "cif-0004", "platform"),
            owned("e", "cif-0005", "ghost-team"),
            owned("f", "cif-0006", "data-team"),
        ],
        functions: vec![
            // The assignment names a team outside the register's unit.
            function("cif-0001", "other", Some("platform/edge"), &[]),
            // The assignment names a team inside it.
            function("cif-0002", "other", Some("platform/edge"), &[]),
            // Telemetry names a team outside it.
            function("cif-0003", "other", Some("platform/data"), &[]),
            // Telemetry names the domain above it.
            function("cif-0004", "other", Some("platform/data"), &[]),
            // Telemetry names a unit nobody knows.
            function("cif-0005", "other", Some("platform/data"), &[]),
            // Telemetry names a team inside it.
            function("cif-0006", "other", Some("platform/data"), &[]),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);

    let flags = |id: &str| node(&map, id).flags.clone();
    assert_eq!(flags("ent:cif-0001"), [Flag::OwnerConflict]);
    assert!(flags("ent:cif-0002").is_empty());
    assert_eq!(flags("ent:cif-0003"), [Flag::OwnerConflict]);
    assert!(flags("ent:cif-0004").is_empty());
    assert_eq!(flags("ent:cif-0005"), [Flag::OwnerConflict]);
    assert!(flags("ent:cif-0006").is_empty());
}

#[test]
fn inputs_list_register_functions_and_every_service_name() {
    let inputs = StarInputs {
        services: vec![svc_ent("checkout", "cif-0042")],
        depends: vec![DependsRow {
            from: "web".to_string(),
            to: "ledger".to_string(),
        }],
        functions: vec![function("cif-0050", "critical", None, &[])],
        ..StarInputs::default()
    };
    let entities: Vec<String> = inputs.entity_ids().into_iter().collect();
    assert_eq!(entities, ["cif-0042", "cif-0050"]);
    let services: Vec<String> = inputs.service_names().into_iter().collect();
    assert_eq!(services, ["checkout", "ledger", "web"]);
}

// Concentration: the critical or important functions of the register
// that reach an external peer through calls.

fn call(client: &str, server: &str) -> CallRow {
    CallRow {
        client: client.to_string(),
        server: server.to_string(),
        calls: 1,
        ..CallRow::default()
    }
}

/// The `dora` block of node `id`, as the API writes it.
fn dora(map: &StarMap, id: &str) -> serde_json::Value {
    serde_json::to_value(&node(map, id).dora).expect("serialise")
}

fn reached_by(count: usize, functions: &[&str]) -> serde_json::Value {
    serde_json::json!({ "critical_functions": count, "functions": functions })
}

/// Three critical functions reach `payments-db`: `orders` calls it,
/// `checkout` calls it through `ledger`, and `billing` names its
/// function in telemetry. A function of tier `other`, an entity the
/// register does not hold and a declared dependency reach it too.
fn concentrated() -> StarInputs {
    StarInputs {
        org_units: org(),
        services: vec![
            svc("orders"),
            svc("checkout"),
            svc("ledger"),
            svc_ent("billing", "cif-0003"),
            svc("reports"),
            ServiceRow {
                entity_tier: Some("critical".to_string()),
                ..svc_ent("audit", "cif-0099")
            },
            svc("batch"),
        ],
        calls: vec![call("checkout", "ledger")],
        peers: vec![
            peer("orders", "payments-db", 1),
            peer("ledger", "payments-db", 1),
            peer("billing", "payments-db", 1),
            peer("reports", "payments-db", 1),
            peer("audit", "payments-db", 1),
            peer("reports", "cache", 1),
        ],
        depends: vec![DependsRow {
            from: "batch".to_string(),
            to: "orders".to_string(),
        }],
        functions: vec![
            function("cif-0001", "critical", None, &["orders"]),
            function("cif-0002", "critical", None, &["checkout"]),
            function("cif-0003", "critical", None, &[]),
            function("cif-0004", "other", None, &["reports"]),
            function("cif-0005", "critical", None, &["batch"]),
        ],
        ..StarInputs::default()
    }
}

#[test]
fn a_peer_counts_the_critical_register_functions_whose_services_reach_it_through_calls() {
    let inputs = concentrated();
    let map = build(&inputs);

    let expected = reached_by(3, &["ent:cif-0001", "ent:cif-0002", "ent:cif-0003"]);
    assert_eq!(dora(&map, "ext:payments-db"), expected);
    assert!(
        dora(&map, "ext:cache").is_null(),
        "only a function of tier other reaches it"
    );
    for n in map.nodes.iter().filter(|n| n.kind != StarKind::Ext) {
        assert!(n.dora.is_none(), "{} has a dora block", n.id);
    }
    // The count is taken before a focus or a kind filter cuts the map.
    let focus = StarQuery {
        focus: Some("ext:payments-db".to_string()),
        depth: Some(1),
        ..StarQuery::default()
    };
    let kinds = StarQuery {
        kinds: Some(vec![StarKind::Ext]),
        ..StarQuery::default()
    };
    for query in [focus, kinds] {
        let cut = assemble(&inputs, &query);
        assert_eq!(dora(&cut, "ext:payments-db"), expected, "{query:?}");
    }
}

#[test]
fn a_peer_counts_an_important_function_as_a_critical_or_important_one() {
    let inputs = StarInputs {
        services: vec![svc("gateway")],
        peers: vec![peer("gateway", "broker", 1)],
        functions: vec![function("cif-0007", "important", None, &["gateway"])],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(dora(&map, "ext:broker"), reached_by(1, &["ent:cif-0007"]));
}

#[test]
fn a_cycle_of_calls_ends_and_counts_each_function_once() {
    // b -> a -> b is a cycle, and only a calls x.
    let inputs = StarInputs {
        services: vec![svc("a"), svc("b")],
        calls: vec![call("a", "b"), call("b", "a")],
        peers: vec![peer("a", "x", 1)],
        functions: vec![
            function("cif-0010", "critical", None, &["b"]),
            function("cif-0011", "critical", None, &["a", "b"]),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(
        dora(&map, "ext:x"),
        reached_by(2, &["ent:cif-0010", "ent:cif-0011"])
    );
}

#[test]
fn a_function_reaches_a_peer_through_at_most_four_calls() {
    // s1 -> s2 -> s3 -> s4 -> deep is four calls; s0 is one more.
    let names = ["s0", "s1", "s2", "s3", "s4"];
    let inputs = StarInputs {
        services: names.iter().map(|name| svc(name)).collect(),
        calls: names
            .windows(2)
            .map(|pair| call(pair[0], pair[1]))
            .collect(),
        peers: vec![peer("s4", "deep", 1)],
        functions: vec![
            function("cif-0020", "critical", None, &["s1"]),
            function("cif-0021", "critical", None, &["s0"]),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(dora(&map, "ext:deep"), reached_by(1, &["ent:cif-0020"]));
}

#[test]
fn a_peer_lists_at_most_ten_functions_and_counts_them_all() {
    let names: Vec<String> = (0..12).map(|i| format!("svc-{i:02}")).collect();
    let inputs = StarInputs {
        services: names.iter().map(|name| svc(name)).collect(),
        peers: names
            .iter()
            .map(|name| peer(name, "shared-db", 1))
            .collect(),
        functions: names
            .iter()
            .enumerate()
            .map(|(i, name)| function(&format!("cif-{i:04}"), "critical", None, &[name]))
            .collect(),
        ..StarInputs::default()
    };
    let map = build(&inputs);
    let listed: Vec<String> = (0..10).map(|i| format!("ent:cif-{i:04}")).collect();
    let block = dora(&map, "ext:shared-db");
    assert_eq!(block["critical_functions"], 12);
    assert_eq!(block["functions"], serde_json::json!(listed));
}

#[test]
fn a_scoped_caller_counts_only_functions_it_reaches_through_services_and_calls_it_may_see() {
    let production = |row: ServiceRow| ServiceRow {
        environment: Some("production".to_string()),
        ..row
    };
    let from_production = |row: PeerRow| PeerRow {
        environment: Some("production".to_string()),
        ..row
    };
    let inputs = StarInputs {
        services: vec![
            svc("orders"),
            production(svc("billing")),
            svc("checkout"),
            production(svc("payments")),
        ],
        peers: vec![
            peer("orders", "payments-db", 1),
            from_production(peer("billing", "payments-db", 1)),
            from_production(peer("payments", "payments-db", 1)),
        ],
        functions: vec![
            function("cif-0001", "critical", None, &["orders"]),
            function("cif-0002", "critical", None, &["billing"]),
            // Seen in demo through checkout; only payments calls the database.
            function("cif-0003", "critical", None, &["checkout", "payments"]),
        ],
        ..StarInputs::default()
    };
    let query = StarQuery {
        scope: Some(vec!["demo".to_string()]),
        ..StarQuery::default()
    };
    let scoped = assemble(&inputs, &query);
    assert!(has_node(&scoped, "ent:cif-0003"), "{:?}", ids(&scoped));
    assert_eq!(
        dora(&scoped, "ext:payments-db"),
        reached_by(1, &["ent:cif-0001"])
    );

    let open = build(&inputs);
    assert_eq!(
        dora(&open, "ext:payments-db"),
        reached_by(3, &["ent:cif-0001", "ent:cif-0002", "ent:cif-0003"])
    );
}

/// Peer name to the ids of the functions that reach it.
fn reach_of(rows: &[(&str, &[&str])]) -> BTreeMap<String, std::collections::BTreeSet<String>> {
    rows.iter()
        .map(|(peer, ids)| {
            let ids = ids.iter().map(|id| (*id).to_string()).collect();
            ((*peer).to_string(), ids)
        })
        .collect()
}

/// The register of information covers every ICT service, so the
/// reconciliation reads each function of the register that reaches a
/// peer, whatever its tier, by the id the register gives it. An entity
/// only the telemetry names is not a function of the register, and a
/// declared dependency is not a call.
#[test]
fn each_register_function_of_any_tier_is_listed_by_the_peers_it_reaches() {
    let inputs = concentrated();

    let reached = functions_by_peer(&inputs, None);

    assert_eq!(
        reached,
        reach_of(&[
            ("cache", &["cif-0004"]),
            (
                "payments-db",
                &["cif-0001", "cif-0002", "cif-0003", "cif-0004"]
            ),
        ])
    );
}

/// A peer and a function keep the names the telemetry and the register
/// give them, not the ids of their nodes.
#[test]
fn a_peer_reached_keeps_its_name_and_a_function_its_register_id() {
    let inputs = StarInputs {
        services: vec![svc("gateway"), svc_ent("billing", "CIF-0008")],
        peers: vec![
            peer("gateway", "Vendor/API", 1),
            peer("billing", "Vendor/API", 1),
        ],
        functions: vec![
            function("cif-0007", "other", None, &["gateway"]),
            function("CIF-0008", "important", None, &[]),
        ],
        ..StarInputs::default()
    };

    let reached = functions_by_peer(&inputs, None);

    assert_eq!(
        reached,
        reach_of(&[("Vendor/API", &["CIF-0008", "cif-0007"])])
    );
}

#[test]
fn a_scoped_caller_reaches_only_peers_through_services_and_calls_it_may_see() {
    let production = |row: ServiceRow| ServiceRow {
        environment: Some("production".to_string()),
        ..row
    };
    let inputs = StarInputs {
        services: vec![svc("orders"), production(svc("billing"))],
        peers: vec![
            peer("orders", "payments-db", 1),
            PeerRow {
                environment: Some("production".to_string()),
                ..peer("billing", "ledger-db", 1)
            },
        ],
        functions: vec![
            function("cif-0001", "other", None, &["orders"]),
            function("cif-0002", "critical", None, &["billing"]),
        ],
        ..StarInputs::default()
    };
    let demo = ["demo".to_string()];

    assert_eq!(
        functions_by_peer(&inputs, Some(&demo)),
        reach_of(&[("payments-db", &["cif-0001"])])
    );
    assert_eq!(
        functions_by_peer(&inputs, None),
        reach_of(&[("ledger-db", &["cif-0002"]), ("payments-db", &["cif-0001"])])
    );
}

// Possibly the same: two nodes that may be one thing under two names,
// listed for a person to review.

fn deployed(name: &str, namespace: &str, deployment: &str) -> ServiceRow {
    ServiceRow {
        k8s_namespace: Some(namespace.to_string()),
        k8s_deployment: Some(deployment.to_string()),
        ..svc(name)
    }
}

/// The `possibly_same` list of `map`, as the API writes it.
fn same(map: &StarMap) -> serde_json::Value {
    serde_json::to_value(&map.possibly_same).expect("serialise")
}

/// A reason with no counts, as the API writes it.
fn named(signal: &str, value: &str) -> serde_json::Value {
    serde_json::json!({ "signal": signal, "value": value, "shared": null, "of": null })
}

/// A reason with counts, as the API writes it.
fn counted(signal: &str, value: Option<&str>, shared: usize, of: usize) -> serde_json::Value {
    serde_json::json!({ "signal": signal, "value": value, "shared": shared, "of": of })
}

fn pair(a: &str, b: &str, reasons: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({ "a": a, "b": b, "reasons": reasons })
}

/// A whole list that holds every pair found.
fn listed(pairs: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({ "pairs": pairs, "truncated": false })
}

#[test]
fn two_services_with_one_deployment_and_one_name_are_one_pair_with_two_reasons() {
    let inputs = StarInputs {
        services: vec![
            deployed("checkout", "shop", "checkout"),
            deployed("checkout-svc", "shop", "checkout"),
            deployed("checkout-svc", "shop", "checkout-canary"),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    let expected = pair(
        "svc:checkout",
        "svc:checkout-svc",
        &[
            counted("k8s_deployment", Some("shop/checkout"), 1, 2),
            named("name", "checkout"),
        ],
    );
    assert_eq!(same(&map), listed(&[expected]));
}

#[test]
fn names_that_differ_once_normalised_are_no_pair() {
    let inputs = StarInputs {
        services: vec![
            svc("api"),
            svc("api-gw"),
            svc("orders"),
            svc("orders-v2"),
            // Nothing is left of these names to compare.
            svc("-"),
            svc("_"),
        ],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(same(&map), listed(&[]));
}

#[test]
fn every_suffix_case_and_separator_of_the_list_is_left_out_of_a_name() {
    let names = [
        "Ledger",
        "ledger-svc",
        "ledger_service",
        "LEDGER.api",
        "ledger app",
        "ledger-server",
        "le-dg_er",
    ];
    let inputs = StarInputs {
        services: names.iter().map(|name| svc(name)).collect(),
        ..StarInputs::default()
    };
    let map = build(&inputs);
    let pairs = same(&map)["pairs"].as_array().expect("pairs").clone();
    assert_eq!(pairs.len(), 21, "every two of seven names: {pairs:?}");
    for found in &pairs {
        assert_eq!(
            found["reasons"],
            serde_json::json!([named("name", "ledger")])
        );
    }
    assert_eq!(
        super::same::normalise("orders-api-svc").as_deref(),
        Some("ordersapi"),
        "one suffix only"
    );
}

#[test]
fn a_service_and_an_external_peer_with_one_name_are_a_pair() {
    let inputs = StarInputs {
        services: vec![svc("checkout")],
        peers: vec![
            peer("checkout", "payments-db", 1),
            peer("checkout", "orders-db", 1),
            peer("checkout", "orders_db", 1),
        ],
        // The register names the database as a service of the function.
        functions: vec![function("cif-0001", "critical", None, &["payments-db"])],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert!(node(&map, "svc:payments-db").declared);
    assert_eq!(
        same(&map),
        listed(&[
            pair(
                "ext:orders-db",
                "ext:orders_db",
                &[named("name", "ordersdb")]
            ),
            pair(
                "ext:payments-db",
                "svc:payments-db",
                &[named("peer_name", "paymentsdb")]
            ),
        ])
    );
}

#[test]
fn shared_call_neighbours_alone_make_no_pair() {
    let inputs = StarInputs {
        services: ["alpha", "beta", "x1", "x2", "x3"]
            .iter()
            .map(|name| svc(name))
            .collect(),
        calls: ["x1", "x2", "x3"]
            .iter()
            .flat_map(|caller| [call(caller, "alpha"), call(caller, "beta")])
            .collect(),
        peers: vec![peer("alpha", "db", 1), peer("beta", "db", 1)],
        ..StarInputs::default()
    };
    let map = build(&inputs);
    assert_eq!(same(&map), listed(&[]));
}

#[test]
fn shared_call_neighbours_support_a_pair_from_four_in_five_and_two_of_them() {
    let pairs = [
        ("orders", "orders-svc"),
        ("stock", "stock-svc"),
        ("cart", "cart-svc"),
        ("pay", "pay-svc"),
    ];
    let callers = |names: &[&str], targets: &[&str]| -> Vec<CallRow> {
        names
            .iter()
            .flat_map(|caller| targets.iter().map(|target| call(caller, target)))
            .collect()
    };
    let mut calls = Vec::new();
    // orders and orders-svc share four of five neighbours.
    calls.extend(callers(
        &["n1", "n2", "n3", "n4"],
        &["orders", "orders-svc"],
    ));
    calls.push(call("orders", "n5"));
    // stock and stock-svc share three of four.
    calls.extend(callers(&["m1", "m2", "m3"], &["stock", "stock-svc"]));
    calls.push(call("m4", "stock"));
    // cart and cart-svc share one of one.
    calls.extend(callers(&["c1"], &["cart", "cart-svc"]));
    // pay calls pay-svc, and both share two of two other neighbours.
    calls.extend(callers(&["p1", "p2"], &["pay", "pay-svc"]));
    calls.push(call("pay", "pay-svc"));
    let mut names: Vec<&str> = pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    names.extend([
        "n1", "n2", "n3", "n4", "n5", "m1", "m2", "m3", "m4", "c1", "p1", "p2",
    ]);
    let inputs = StarInputs {
        services: names.iter().map(|name| svc(name)).collect(),
        calls,
        ..StarInputs::default()
    };
    let map = build(&inputs);
    let neighbours = |shared, of| counted("call_neighbours", None, shared, of);
    assert_eq!(
        same(&map),
        listed(&[
            pair(
                "svc:orders",
                "svc:orders-svc",
                &[named("name", "orders"), neighbours(4, 5)]
            ),
            pair(
                "svc:pay",
                "svc:pay-svc",
                &[named("name", "pay"), neighbours(2, 2)]
            ),
            pair("svc:cart", "svc:cart-svc", &[named("name", "cart")]),
            pair("svc:stock", "svc:stock-svc", &[named("name", "stock")]),
        ])
    );
}

#[test]
fn a_scoped_caller_sees_no_pair_with_a_node_it_may_not_see() {
    let inputs = StarInputs {
        services: vec![
            deployed("checkout", "shop", "checkout"),
            ServiceRow {
                environment: Some("production".to_string()),
                ..deployed("checkout-svc", "shop", "checkout")
            },
            svc("cart"),
            svc("cart-svc"),
        ],
        peers: vec![peer("cart", "payments-db", 1)],
        functions: vec![function("cif-0001", "critical", None, &["payments-db"])],
        ..StarInputs::default()
    };
    let open = build(&inputs);
    assert_eq!(
        same(&open),
        listed(&[
            pair(
                "svc:checkout",
                "svc:checkout-svc",
                &[
                    counted("k8s_deployment", Some("shop/checkout"), 1, 1),
                    named("name", "checkout"),
                ]
            ),
            pair(
                "ext:payments-db",
                "svc:payments-db",
                &[named("peer_name", "paymentsdb")]
            ),
            pair("svc:cart", "svc:cart-svc", &[named("name", "cart")]),
        ])
    );

    // checkout-svc is in production, and the declared service has no
    // environment, so a caller confined to demo sees neither.
    let query = StarQuery {
        scope: Some(vec!["demo".to_string()]),
        ..StarQuery::default()
    };
    let scoped = assemble(&inputs, &query);
    assert!(has_node(&scoped, "ext:payments-db"), "{:?}", ids(&scoped));
    assert_eq!(
        same(&scoped),
        listed(&[pair("svc:cart", "svc:cart-svc", &[named("name", "cart")])])
    );
}

#[test]
fn the_pairs_come_in_a_stable_order_and_stop_at_one_hundred() {
    let numbered = |count: usize| -> Vec<ServiceRow> {
        (0..count)
            .flat_map(|i| [svc(&format!("s{i:03}")), svc(&format!("s{i:03}-svc"))])
            .collect()
    };
    // zz and zz-svc have two reasons, so they come first.
    let strong = [
        deployed("zz", "shop", "zz"),
        deployed("zz-svc", "shop", "zz"),
    ];

    let mut services = numbered(100);
    services.extend(strong.clone());
    let inputs = StarInputs {
        services,
        ..StarInputs::default()
    };
    let map = build(&inputs);
    let list = same(&map);
    assert_eq!(list["truncated"], true, "101 pairs");
    let pairs = list["pairs"].as_array().expect("pairs");
    assert_eq!(pairs.len(), 100);
    assert_eq!(
        (&pairs[0]["a"], &pairs[0]["b"]),
        (
            &serde_json::json!("svc:zz"),
            &serde_json::json!("svc:zz-svc")
        )
    );
    assert_eq!(pairs[1]["a"], "svc:s000");
    assert_eq!(pairs[99]["a"], "svc:s098", "s099 is cut");

    let mut reversed = inputs.clone();
    reversed.services.reverse();
    assert_eq!(same(&build(&reversed)), list);

    let mut services = numbered(99);
    services.extend(strong);
    let full = build(&StarInputs {
        services,
        ..StarInputs::default()
    });
    let list = same(&full);
    assert_eq!(list["truncated"], false, "100 pairs fit");
    assert_eq!(list["pairs"].as_array().expect("pairs").len(), 100);
}

#[test]
fn the_list_does_not_change_with_focus_kinds_or_budget() {
    let inputs = StarInputs {
        services: vec![
            deployed("checkout", "shop", "checkout"),
            deployed("checkout-svc", "shop", "checkout"),
        ],
        peers: vec![peer("checkout", "payments-db", 1)],
        ..StarInputs::default()
    };
    let whole = same(&build(&inputs));
    assert_eq!(whole["pairs"].as_array().expect("pairs").len(), 1);
    let focus = StarQuery {
        focus: Some("ext:payments-db".to_string()),
        depth: Some(1),
        ..StarQuery::default()
    };
    let kinds = StarQuery {
        kinds: Some(vec![StarKind::Ext]),
        ..StarQuery::default()
    };
    let budget = StarQuery {
        budget: 1,
        ..StarQuery::default()
    };
    for query in [focus, kinds, budget] {
        let cut = assemble(&inputs, &query);
        assert!(
            !has_node(&cut, "svc:checkout-svc"),
            "{query:?}: {:?}",
            ids(&cut)
        );
        assert_eq!(same(&cut), whole, "{query:?}");
    }
}

#[test]
fn a_deployment_of_a_node_the_map_does_not_hold_makes_no_pair() {
    let mut graph = super::graph::Graph::default();
    graph.ensure("svc:checkout", StarKind::Service, "checkout", false);
    let services = ["svc:checkout", "svc:hidden"].map(str::to_string);
    let k8s = BTreeMap::from([(
        ("shop".to_string(), "checkout".to_string()),
        services.into_iter().collect(),
    )]);
    assert_eq!(super::same::pairs(&graph, &k8s), PossiblySame::default());
}

#[test]
fn a_pair_changes_no_node_edge_or_count_of_the_map() {
    // basket and cart share two of the three deployments they report,
    // and both their call neighbours.
    let shared = vec![
        svc("checkout"),
        deployed("cart", "shop", "cart"),
        deployed("cart", "shop", "cart-v2"),
        deployed("basket", "shop", "basket"),
        deployed("basket", "shop", "cart"),
        deployed("basket", "shop", "cart-v2"),
    ];
    let apart: Vec<ServiceRow> = shared
        .iter()
        .map(|row| match row.service.as_str() {
            "basket" => deployed("basket", "shop", "basket"),
            _ => row.clone(),
        })
        .collect();
    let with_pair = |services: Vec<ServiceRow>| StarInputs {
        org_units: org(),
        services,
        calls: vec![call("checkout", "cart"), call("checkout", "basket")],
        peers: vec![peer("cart", "db", 1), peer("basket", "db", 1)],
        ..StarInputs::default()
    };
    let paired = build(&with_pair(shared));
    let alone = build(&with_pair(apart));

    assert_eq!(
        same(&paired),
        listed(&[pair(
            "svc:basket",
            "svc:cart",
            &[
                counted("k8s_deployment", Some("shop/cart"), 2, 3),
                counted("call_neighbours", None, 2, 2),
            ]
        )])
    );
    assert_eq!(same(&alone), listed(&[]));
    let rest = |map: &StarMap| {
        let mut body = serde_json::to_value(map).expect("serialise");
        body.as_object_mut()
            .expect("object")
            .remove("possibly_same");
        body
    };
    assert_eq!(rest(&paired), rest(&alone));
}

#[test]
fn a_declared_service_with_no_dependency_is_on_the_map() {
    let inputs = StarInputs {
        declared_services: vec!["bastion".to_string(), "checkout".to_string()],
        depends: vec![DependsRow {
            from: "checkout".to_string(),
            to: "ledger".to_string(),
        }],
        ..StarInputs::default()
    };
    assert!(inputs.service_names().contains("bastion"));
    let map = assemble(&inputs, &StarQuery::default());
    let alone = map
        .nodes
        .iter()
        .find(|n| n.id == "svc:bastion")
        .expect("declared service");
    assert_eq!(alone.kind, StarKind::Service);
    assert!(alone.declared);
    assert!(!map
        .edges
        .iter()
        .any(|e| e.from == "svc:bastion" || e.to == "svc:bastion"));
}

#[test]
fn a_service_and_a_dependency_say_which_sources_declare_them() {
    let declare = |source: &str, owner: &str, at_ns: i64| {
        let toml = format!(
            "[[service]]\nname = \"shop\"\nowner = \"{owner}\"\ndepends_on = [\"db\"]\n\
             [[service]]\nname = \"db\"\n"
        );
        let doc = crate::parse_topology(&toml).unwrap();
        crate::topology::Declarations::of_doc(&source.parse().unwrap(), &doc, at_ns)
    };
    let mut declarations = declare("catalog", "team-web", 9);
    let file = declare("file", "team-shop", 1);
    declarations.services.extend(file.services);
    declarations.dependencies.extend(file.dependencies);
    let mut off_the_map = declare("catalog", "team-web", 9).services.remove(0);
    off_the_map.service = "nowhere".to_string();
    declarations.services.push(off_the_map);
    let row = |from: &str, to: &str| DependsRow {
        from: from.to_string(),
        to: to.to_string(),
    };
    let inputs = StarInputs {
        services: vec![svc("shop"), svc("db"), svc("seen")],
        calls: vec![CallRow {
            client: "shop".to_string(),
            server: "db".to_string(),
            calls: 1,
            ..CallRow::default()
        }],
        declared_services: vec!["shop".to_string(), "db".to_string()],
        depends: vec![row("shop", "db")],
        declarations,
        ..StarInputs::default()
    };

    let map = build(&inputs);

    let shop = node(&map, "svc:shop");
    let said: Vec<_> = shop
        .declared_by
        .iter()
        .map(|by| (by.source.as_str(), by.owner.as_deref(), by.imported_at_ns))
        .collect();
    assert_eq!(
        said,
        [
            ("file", Some("team-shop"), Some(1)),
            ("catalog", Some("team-web"), Some(9))
        ]
    );
    assert_eq!(shop.flags, [Flag::SourcesDiffer]);
    assert!(!shop.declared, "seen in telemetry too");
    assert!(node(&map, "svc:db").flags.is_empty());
    assert!(node(&map, "svc:seen").declared_by.is_empty());
    assert!(!has_node(&map, "svc:nowhere"));
    let needs = edge(&map, "svc:shop", StarRel::DependsOn, "svc:db").expect("declared edge");
    let sources: Vec<&str> = needs
        .declared_by
        .iter()
        .map(|b| b.source.as_str())
        .collect();
    assert_eq!(sources, ["file", "catalog"]);
    let calls = edge(&map, "svc:shop", StarRel::Calls, "svc:db").expect("observed edge");
    assert_eq!(calls.source, EdgeSource::Observed);
    assert!(calls.declared_by.is_empty());
    let calls = serde_json::to_value(calls).unwrap();
    assert!(calls.get("declared_by").is_none(), "{calls}");
}

/// What the tool `source` measured, last seen at `last_seen_ns`.
fn seen(source: &str, last_seen_ns: i64) -> SeenBy {
    SeenBy {
        source: source.to_string(),
        last_seen_ns,
        calls_per_s: Some(2.0),
        ..SeenBy::default()
    }
}

fn outside_service(service: &str, environment: &str, seen: SeenBy) -> OutsideServiceRow {
    OutsideServiceRow {
        service: service.to_string(),
        environment: environment.to_string(),
        seen,
    }
}

fn outside_call(client: &str, server: &str, server_is_service: Option<bool>) -> OutsideCallRow {
    OutsideCallRow {
        client: client.to_string(),
        server: server.to_string(),
        server_is_service,
        environment: "demo".to_string(),
        seen: seen("signoz", 5),
    }
}

fn sources(list: &[SeenBy]) -> Vec<(&str, i64)> {
    list.iter()
        .map(|by| (by.source.as_str(), by.last_seen_ns))
        .collect()
}

#[test]
fn a_service_and_a_call_say_which_tools_saw_them_and_keep_the_numbers_of_telemetry() {
    let inputs = StarInputs {
        services: vec![svc("shop"), svc("mail")],
        calls: vec![CallRow {
            client: "shop".to_string(),
            server: "mail".to_string(),
            calls: 7,
            ..CallRow::default()
        }],
        declared_services: vec!["shop".to_string(), "ledger".to_string()],
        outside_services: vec![
            outside_service("shop", "demo", seen("signoz", 5)),
            outside_service("shop", "demo", seen("grafana", 6)),
            outside_service("shop", "test", seen("signoz", 9)),
            outside_service("ledger", "demo", seen("signoz", 5)),
            outside_service("only-there", "demo", seen("signoz", 5)),
        ],
        outside_calls: vec![outside_call("shop", "mail", None)],
        ..StarInputs::default()
    };

    let map = build(&inputs);

    let shop = node(&map, "svc:shop");
    assert_eq!(sources(&shop.seen_by), [("grafana", 6), ("signoz", 9)]);
    assert!(node(&map, "svc:mail").seen_by.is_empty());
    let new = node(&map, "svc:only-there");
    assert_eq!(new.env.as_deref(), Some("demo"));
    assert_eq!(new.last_seen_ns, Some(5));
    assert!(!new.declared, "a tool saw it");
    assert!(new.declared_by.is_empty(), "nobody declared it");
    assert!(!node(&map, "svc:ledger").declared);
    let call = edge(&map, "svc:shop", StarRel::Calls, "svc:mail").expect("one edge");
    assert_eq!(call.source, EdgeSource::Observed);
    assert_eq!(call.weight, Some(7), "the counts are not added up");
    assert_eq!(sources(&call.seen_by), [("signoz", 5)]);
}

#[test]
fn a_call_that_only_another_tool_saw_leads_to_a_service_it_or_the_map_knows_else_to_a_peer() {
    let inputs = StarInputs {
        outside_services: vec![outside_service("mail", "demo", seen("signoz", 5))],
        outside_calls: vec![
            outside_call("shop", "redis", None),
            outside_call("shop", "mail", None),
            outside_call("shop", "stock", Some(true)),
            outside_call("cart", "stock", None),
            outside_call("shop", "mail-queue", Some(false)),
        ],
        ..StarInputs::default()
    };

    let map = build(&inputs);

    for to in ["svc:mail", "svc:stock", "ext:redis", "ext:mail-queue"] {
        let call = edge(&map, "svc:shop", StarRel::Calls, to).expect(to);
        assert_eq!(call.source, EdgeSource::Reported);
        assert_eq!((call.weight, call.errors), (None, None));
    }
    assert!(edge(&map, "svc:cart", StarRel::Calls, "svc:stock").is_some());
    let peer = node(&map, "ext:redis");
    assert_eq!(peer.parent.as_deref(), Some("svc:shop"));
    assert_eq!(peer.env.as_deref(), Some("demo"));
}

#[test]
fn a_database_that_a_tool_names_by_its_kind_is_the_one_peer_of_that_kind() {
    let database = |client: &str, name: &str| PeerRow {
        technology: Some("postgresql".to_string()),
        ..peer(client, name, 1)
    };
    let inputs = StarInputs {
        services: vec![svc("one"), svc("two")],
        peers: vec![
            database("one", "orders"),
            peer("one", "cache", 1),
            database("two", "orders"),
            database("two", "stock"),
        ],
        outside_calls: vec![
            outside_call("one", "postgresql", None),
            outside_call("two", "postgresql", None),
        ],
        ..StarInputs::default()
    };

    let map = build(&inputs);

    let orders = edge(&map, "svc:one", StarRel::Calls, "ext:orders").expect("the call");
    assert_eq!(sources(&orders.seen_by), [("signoz", 5)]);
    assert!(edge(&map, "svc:one", StarRel::Calls, "ext:postgresql").is_none());
    assert!(edge(&map, "svc:two", StarRel::Calls, "ext:postgresql").is_some());
}

#[test]
fn a_caller_sees_only_what_other_tools_saw_in_its_environments() {
    // Production sees a service and a call of the same names.
    let elsewhere = |client: &str| OutsideCallRow {
        environment: "production".to_string(),
        seen: seen("signoz-production", 9),
        ..outside_call(client, "db", None)
    };
    let inputs = StarInputs {
        outside_services: vec![
            outside_service("shop", "demo", seen("signoz", 5)),
            outside_service("shop", "production", seen("signoz-production", 9)),
            outside_service("secret", "production", seen("signoz-production", 9)),
        ],
        outside_calls: vec![
            outside_call("shop", "db", None),
            elsewhere("shop"),
            elsewhere("hidden"),
        ],
        ..StarInputs::default()
    };

    let map = assemble(
        &inputs,
        &StarQuery {
            scope: Some(vec!["demo".to_string()]),
            ..StarQuery::default()
        },
    );

    let shop = node(&map, "svc:shop");
    assert_eq!(sources(&shop.seen_by), [("signoz", 5)]);
    assert_eq!(shop.last_seen_ns, Some(5));
    let call = edge(&map, "svc:shop", StarRel::Calls, "ext:db").expect("the call");
    assert_eq!(sources(&call.seen_by), [("signoz", 5)]);
    assert!(!has_node(&map, "svc:secret") && !has_node(&map, "svc:hidden"));
}

#[test]
fn of_two_environments_of_one_tool_the_one_seen_last_counts_whatever_the_order_of_the_rows() {
    let row = |environment: &str, last_seen_ns: i64, calls_per_s: f64| {
        let seen = SeenBy {
            calls_per_s: Some(calls_per_s),
            ..seen("signoz", last_seen_ns)
        };
        outside_service("shop", environment, seen)
    };
    let shown = |rows: [OutsideServiceRow; 2]| {
        let inputs = StarInputs {
            outside_services: rows.to_vec(),
            ..StarInputs::default()
        };
        node(&build(&inputs), "svc:shop").seen_by[0].calls_per_s
    };
    for (first, second, expected) in [
        (row("demo", 9, 1.0), row("test", 5, 2.0), 1.0),
        (row("demo", 5, 1.0), row("test", 9, 2.0), 2.0),
        (row("demo", 5, 1.0), row("test", 5, 2.0), 1.0),
    ] {
        assert_eq!(shown([first.clone(), second.clone()]), Some(expected));
        assert_eq!(shown([second, first]), Some(expected));
    }
}
