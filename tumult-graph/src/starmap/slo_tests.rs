//! The SLOs on the Star Map: each SLO in use is a `slo` node that
//! `measures` the service it names, and the service counts its SLOs.

use super::*;

fn svc(name: &str, environment: &str) -> ServiceRow {
    ServiceRow {
        service: name.to_string(),
        environment: Some(environment.to_string()),
        spans: 10,
        last_seen_ns: 1_000,
        ..ServiceRow::default()
    }
}

fn slo(id: &str, service: &str, environment: Option<&str>) -> SloRow {
    SloRow {
        id: id.to_string(),
        name: format!("{id} name"),
        service: service.to_string(),
        environment: environment.map(str::to_string),
        standing: None,
    }
}

fn node<'a>(map: &'a StarMap, id: &str) -> Option<&'a StarNode> {
    map.nodes.iter().find(|n| n.id == id)
}

fn measures(map: &StarMap) -> Vec<(&str, &str, EdgeSource)> {
    map.edges
        .iter()
        .filter(|e| e.rel == StarRel::Measures)
        .map(|e| (e.from.as_str(), e.to.as_str(), e.source))
        .collect()
}

#[test]
fn an_slo_is_a_node_that_measures_the_service_it_names() {
    let inputs = StarInputs {
        services: vec![svc("checkout", "demo")],
        slos: vec![slo("checkout-availability", "checkout", Some("demo"))],
        ..StarInputs::default()
    };

    let map = assemble(&inputs, &StarQuery::default());

    let found = node(&map, "slo:checkout-availability").expect("slo node");
    assert_eq!(
        (found.kind, found.label.as_str(), found.env.as_deref()),
        (StarKind::Slo, "checkout-availability name", Some("demo"))
    );
    assert!(found.declared, "an SLO is declared, not seen in telemetry");
    assert_eq!(
        measures(&map),
        [(
            "slo:checkout-availability",
            "svc:checkout",
            EdgeSource::Declared
        )]
    );
    let service = node(&map, "svc:checkout").expect("service node");
    assert_eq!(service.slo_count, 1);
    assert!(!service.declared, "the service sent spans");
}

#[test]
fn an_slo_node_carries_how_the_slo_stands_and_no_other_node_does() {
    let standing = SloStanding {
        status: "active".to_string(),
        target: 0.995,
        window_days: 28,
        attainment: Some(0.9982),
        budget_left: Some(0.64),
    };
    let inputs = StarInputs {
        services: vec![svc("checkout", "demo")],
        slos: vec![SloRow {
            standing: Some(standing.clone()),
            ..slo("checkout-availability", "checkout", Some("demo"))
        }],
        ..StarInputs::default()
    };

    let map = assemble(&inputs, &StarQuery::default());

    let found = node(&map, "slo:checkout-availability").expect("slo node");
    assert_eq!(found.slo.as_ref(), Some(&standing));
    let service = node(&map, "svc:checkout").expect("service node");
    assert_eq!(
        service.slo, None,
        "a service counts its SLOs, it has no standing"
    );
    let json = serde_json::to_value(found).expect("serialise");
    assert_eq!(
        json["slo"],
        serde_json::json!({
            "status": "active",
            "target": 0.995,
            "window_days": 28,
            "attainment": 0.9982,
            "budget_left": 0.64,
        })
    );
}

#[test]
fn each_slo_of_a_service_counts_on_it_and_a_service_without_telemetry_is_declared() {
    let inputs = StarInputs {
        slos: vec![
            slo("ledger-latency", "ledger", Some("demo")),
            slo("ledger-availability", "ledger", Some("demo")),
        ],
        ..StarInputs::default()
    };

    let map = assemble(&inputs, &StarQuery::default());

    let service = node(&map, "svc:ledger").expect("declared service node");
    assert_eq!(service.slo_count, 2);
    assert!(service.declared, "no span named the service");
    assert_eq!(
        measures(&map),
        [
            (
                "slo:ledger-availability",
                "svc:ledger",
                EdgeSource::Declared
            ),
            ("slo:ledger-latency", "svc:ledger", EdgeSource::Declared),
        ]
    );
}

#[test]
fn a_scoped_caller_sees_only_the_slos_of_its_environments() {
    let inputs = StarInputs {
        services: vec![svc("checkout", "demo"), svc("vault", "production")],
        slos: vec![
            slo("checkout-availability", "checkout", Some("demo")),
            slo("checkout-anywhere", "checkout", None),
            slo("checkout-on-canary", "checkout", Some("canary")),
            slo("vault-availability", "vault", Some("production")),
            slo("ledger-availability", "ledger", Some("demo")),
        ],
        ..StarInputs::default()
    };
    let scoped = StarQuery {
        scope: Some(vec!["demo".to_string()]),
        ..StarQuery::default()
    };

    let map = assemble(&inputs, &scoped);
    let whole = assemble(&inputs, &StarQuery::default());

    let slos = |map: &StarMap| -> Vec<String> {
        map.nodes
            .iter()
            .filter(|n| n.kind == StarKind::Slo)
            .map(|n| n.id.clone())
            .collect()
    };
    assert_eq!(
        slos(&map),
        ["slo:checkout-availability", "slo:ledger-availability"],
        "a service no span names takes the environment of its SLO"
    );
    assert_eq!(
        node(&map, "svc:checkout").expect("service node").slo_count,
        1,
        "the count holds only the SLOs the caller may see"
    );
    assert_eq!(
        node(&whole, "svc:checkout")
            .expect("service node")
            .env
            .as_deref(),
        Some("demo"),
        "an SLO does not move a service that sent spans"
    );
    assert_eq!(slos(&whole).len(), 5);
    assert_eq!(node(&whole, "svc:checkout").expect("service").slo_count, 3);
}
