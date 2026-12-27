//! Fixture-driven tests for `tumult_graph::recommend::recommend`.

use std::collections::{BTreeSet, HashMap};

use tumult_graph::lineage::{ControlServiceStatus, LineageCell};
use tumult_graph::recommend::{
    recommend, recommend_report, service_facts, NoFit, RecommendationInput, ServiceFacts,
};
use tumult_graph::{AvailableAction, EdgeRecord, NodeSummary, TestedFaults};

const DORA: &str = "compliance:DORA/Art.25";
const NIS2: &str = "compliance:NIS2/Art.21(2)(b)";

fn empty_criticality() -> &'static std::collections::HashMap<String, f64> {
    use std::sync::OnceLock;
    static EMPTY: OnceLock<std::collections::HashMap<String, f64>> = OnceLock::new();
    EMPTY.get_or_init(std::collections::HashMap::new)
}

fn no_facts() -> &'static HashMap<String, ServiceFacts> {
    use std::sync::OnceLock;
    static EMPTY: OnceLock<HashMap<String, ServiceFacts>> = OnceLock::new();
    EMPTY.get_or_init(HashMap::new)
}

/// Facts of one service: its tier and the plugins runs used on it.
fn facts(service: &str, tier: Option<&str>, used: &[&str]) -> HashMap<String, ServiceFacts> {
    HashMap::from([(
        service.to_string(),
        ServiceFacts {
            tier: tier.map(String::from),
            used_plugins: used.iter().map(|p| (*p).to_string()).collect(),
        },
    )])
}

fn cell(article: &str, service: &str, status: ControlServiceStatus) -> LineageCell {
    LineageCell {
        article_id: article.to_string(),
        service_id: service.to_string(),
        status,
        evidence_strength: None,
        cause: None,
        experiments: Vec::new(),
    }
}

/// gateway -> api -> db.
fn fixture_edges() -> Vec<(String, String)> {
    vec![
        ("svc:gateway".to_string(), "svc:api".to_string()),
        ("svc:api".to_string(), "svc:db".to_string()),
    ]
}

fn fixture<'a>(
    lineage: &'a [LineageCell],
    depends_on: &'a [(String, String)],
    actions: &'a [AvailableAction],
    tested: &'a TestedFaults,
    strengths: &'a HashMap<String, String>,
) -> RecommendationInput<'a> {
    RecommendationInput {
        criticality: empty_criticality(),
        lineage,
        depends_on,
        available_actions: actions,
        tested_faults: tested,
        article_strength: strengths,
        service_facts: no_facts(),
    }
}

/// gateway -> api -> db; DORA/Art.25 broken on db; NIS2/Art.21(2)(b)
/// untested on gateway. Expected scores derived by hand in comments.
#[test]
fn ranks_broken_central_service_first_with_reasons() {
    let lineage = vec![
        cell(DORA, "svc:db", ControlServiceStatus::Broken),
        cell(NIS2, "svc:gateway", ControlServiceStatus::Untested),
    ];
    let depends_on = fixture_edges();
    let actions = vec![
        AvailableAction::new("tumult-net", "inject_latency"),
        AvailableAction::new("tumult-net", "drop_packets"),
    ];
    let tested = TestedFaults::from_fault_ids(["fault:tumult-net::inject_latency"]);
    let strengths: HashMap<String, String> = [
        (DORA.to_string(), "direct".to_string()),
        (NIS2.to_string(), "supporting".to_string()),
    ]
    .into_iter()
    .collect();
    let input = fixture(&lineage, &depends_on, &actions, &tested, &strengths);

    let recs = recommend(&input, 10);
    assert_eq!(recs.len(), 2);

    // db: 1.0 (broken) × 1.0 (direct) × 2.0 (in-degree 1/1) × 1.0 (d=0)
    //     × 1.25 (drop_packets untested) = 2.5
    assert_eq!(recs[0].service_id, "svc:db");
    assert_eq!(recs[0].article_id, DORA);
    assert_eq!(recs[0].plugin, "tumult-net");
    assert_eq!(recs[0].action, "drop_packets");
    assert_eq!(recs[0].strength, "direct");
    assert!(
        (recs[0].score - 2.5).abs() < 1e-9,
        "score {}",
        recs[0].score
    );

    // gateway: 0.6 × 0.7 (supporting) × 1.0 (in-degree 0) × 1/3 (d=2)
    //          × 1.25 = 0.175
    assert_eq!(recs[1].service_id, "svc:gateway");
    assert_eq!(recs[1].article_id, NIS2);
    assert!(
        (recs[1].score - 0.175).abs() < 1e-9,
        "score {}",
        recs[1].score
    );

    // api depends on db, and nothing depends on gateway.
    let says = |place: usize, words: &str| recs[place].reasons.iter().any(|r| r == words);
    assert!(says(0, "1 service depends on svc:db"), "{:?}", recs[0]);
    assert!(says(1, "0 services depend on svc:gateway"), "{:?}", recs[1]);
    for rec in &recs {
        assert!(!rec.reasons.is_empty());
        assert!(rec.reasons.iter().all(|r| !r.is_empty()));
    }
    assert!(recs[0]
        .reasons
        .iter()
        .any(|r| r.contains("broken on svc:db")));
    assert!(recs[1]
        .reasons
        .iter()
        .any(|r| r.contains("untested on svc:gateway")));
    assert!(recs[0].reasons.iter().any(|r| r.contains("never tested")));
}

#[test]
fn deterministic_and_limited() {
    let lineage = vec![
        cell(DORA, "svc:db", ControlServiceStatus::Broken),
        cell(NIS2, "svc:gateway", ControlServiceStatus::Untested),
    ];
    let depends_on = fixture_edges();
    let actions = vec![
        AvailableAction::new("tumult-net", "drop_packets"),
        AvailableAction::new("tumult-net", "inject_latency"),
    ];
    let tested = TestedFaults::default();
    let strengths: HashMap<String, String> = HashMap::new();
    let input = fixture(&lineage, &depends_on, &actions, &tested, &strengths);

    let first = recommend(&input, 10);
    let second = recommend(&input, 10);
    assert_eq!(first, second, "identical calls must yield identical output");

    let limited = recommend(&input, 1);
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0], first[0]);
    assert_eq!(limited[0].service_id, "svc:db");
}

#[test]
fn when_every_fitting_action_was_used_the_pick_is_the_plugins_first_action_without_bonus() {
    let lineage = vec![cell(DORA, "svc:db", ControlServiceStatus::Broken)];
    let actions = vec![
        AvailableAction::new("tumult-net", "inject_latency"),
        AvailableAction::new("tumult-net", "drop_packets"),
    ];
    let tested = TestedFaults::from_fault_ids([
        "fault:tumult-net::inject_latency",
        "fault:tumult-net::drop_packets",
    ]);
    let strengths = HashMap::new();
    let depends_on: Vec<(String, String)> = Vec::new();
    let used = facts("svc:db", None, &["tumult-net"]);
    let input = RecommendationInput {
        service_facts: &used,
        ..fixture(&lineage, &depends_on, &actions, &tested, &strengths)
    };

    let recs = recommend(&input, 10);
    assert_eq!(recs.len(), 1);
    // The first action in the order the plugin lists them.
    assert_eq!(recs[0].action, "inject_latency");
    // 1.0 (broken) × 0.4 (default indirect) × 1.0 (no edges) × 1.0 (d=0)
    assert!((recs[0].score - 0.4).abs() < 1e-9);
    assert!(!recs[0].reasons.iter().any(|r| r.contains("never tested")));
}

#[test]
fn empty_catalog_or_no_actionable_cells_yields_nothing() {
    let actions = vec![AvailableAction::new("tumult-net", "drop_packets")];
    let tested = TestedFaults::default();
    let strengths = HashMap::new();
    let depends_on = Vec::new();

    // Evidenced-only lineage: nothing to recommend.
    let lineage = vec![cell(DORA, "svc:db", ControlServiceStatus::Evidenced)];
    let input = fixture(&lineage, &depends_on, &actions, &tested, &strengths);
    assert!(recommend(&input, 10).is_empty());

    // Broken cell but empty catalog: nothing to recommend either.
    let broken = vec![cell(DORA, "svc:db", ControlServiceStatus::Broken)];
    let no_actions: Vec<AvailableAction> = Vec::new();
    let input = fixture(&broken, &depends_on, &no_actions, &tested, &strengths);
    assert!(recommend(&input, 10).is_empty());
}

#[test]
fn observed_traffic_boosts_score_and_unreachable_service_is_far() {
    let lineage = vec![
        cell(DORA, "svc:db", ControlServiceStatus::Broken),
        // Not connected to any broken service: blast-radius distance falls
        // back to the unreachable constant.
        cell(NIS2, "svc:island", ControlServiceStatus::Untested),
    ];
    let depends_on = fixture_edges();
    let actions = vec![AvailableAction::new("tumult-net", "drop_packets")];
    let tested = TestedFaults::default();
    let strengths: HashMap<String, String> = [(DORA.to_string(), "direct".to_string())]
        .into_iter()
        .collect();
    let criticality: HashMap<String, f64> = [
        ("svc:db".to_string(), 100.0),
        ("svc:gateway".to_string(), 50.0),
    ]
    .into_iter()
    .collect();
    // The island has no link; its edge tier is what makes a network fault fit.
    let island = facts("svc:island", Some("edge"), &[]);
    let input = RecommendationInput {
        lineage: &lineage,
        depends_on: &depends_on,
        available_actions: &actions,
        tested_faults: &tested,
        article_strength: &strengths,
        criticality: &criticality,
        service_facts: &island,
    };

    let recs = recommend(&input, 10);
    assert_eq!(recs.len(), 2);

    // db: 1.0 (broken) × 1.0 (direct) × 2.0 (in-degree 1/1) × 1.0 (d=0)
    //     × 1.25 (untested) × 2.0 (busiest service) = 5.0
    assert_eq!(recs[0].service_id, "svc:db");
    assert!(
        (recs[0].score - 5.0).abs() < 1e-9,
        "score {}",
        recs[0].score
    );
    assert!(recs[0]
        .reasons
        .iter()
        .any(|r| r.contains("observed traffic rate 100 (100% of busiest service)")));

    // island: 0.6 (untested) × 0.4 (unknown strength → indirect) × 1.0
    //         (in-degree 0) × 1/6 (unreachable) × 1.25 = 0.05; no
    //         criticality entry, so no traffic reason.
    assert_eq!(recs[1].service_id, "svc:island");
    assert!(
        (recs[1].score - 0.05).abs() < 1e-9,
        "score {}",
        recs[1].score
    );
    assert!(recs[1]
        .reasons
        .iter()
        .any(|r| r.contains("5 hop(s) from the nearest broken service")));
    assert!(!recs[1]
        .reasons
        .iter()
        .any(|r| r.contains("observed traffic")));
}

// ── Which fault fits a service ────────────────────────────────

/// One untested DORA cell on each of `services`.
fn untested_on(services: &[&str]) -> Vec<LineageCell> {
    services
        .iter()
        .map(|service| cell(DORA, service, ControlServiceStatus::Untested))
        .collect()
}

/// A catalog with the actions of each plugin, in the order it lists them.
fn catalog(plugins: &[(&str, &[&str])]) -> Vec<AvailableAction> {
    plugins
        .iter()
        .flat_map(|(plugin, actions)| {
            actions
                .iter()
                .map(move |action| AvailableAction::new(*plugin, *action))
        })
        .collect()
}

fn edges(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(src, dst)| ((*src).to_string(), (*dst).to_string()))
        .collect()
}

/// The facts of several services, merged.
fn all_facts(parts: Vec<HashMap<String, ServiceFacts>>) -> HashMap<String, ServiceFacts> {
    parts.into_iter().flatten().collect()
}

/// The `plugin::action` of the pick on `service`, and its fits reason.
fn pick_on(
    lineage: &[LineageCell],
    depends_on: &[(String, String)],
    actions: &[AvailableAction],
    tested: &TestedFaults,
    service_facts: &HashMap<String, ServiceFacts>,
    service: &str,
) -> (String, String) {
    let strengths = HashMap::new();
    let input = RecommendationInput {
        service_facts,
        ..fixture(lineage, depends_on, actions, tested, &strengths)
    };
    let recs = recommend(&input, 100);
    let rec = recs
        .iter()
        .find(|rec| rec.service_id == service)
        .unwrap_or_else(|| panic!("a pick on {service}: {recs:#?}"));
    let fit = rec
        .reasons
        .iter()
        .find(|reason| reason.starts_with("fits: "))
        .unwrap_or_else(|| panic!("a fits reason: {:?}", rec.reasons))
        .clone();
    (format!("{}::{}", rec.plugin, rec.action), fit)
}

#[test]
fn a_plugin_a_stored_run_used_on_a_service_fits_it_and_its_next_unused_action_is_picked() {
    let lineage = untested_on(&["svc:ledger"]);
    let depends_on = edges(&[("svc:checkout", "svc:ledger")]);
    let actions = catalog(&[
        ("tumult-containers", &["kill-container", "pause-container"]),
        ("tumult-net", &["inject_latency"]),
    ]);
    let tested = TestedFaults::from_fault_ids(["fault:tumult-containers::kill-container"]);
    let used = facts("svc:ledger", None, &["tumult-containers"]);

    let (fault, fit) = pick_on(
        &lineage,
        &depends_on,
        &actions,
        &tested,
        &used,
        "svc:ledger",
    );

    assert_eq!(fault, "tumult-containers::pause-container");
    assert_eq!(
        fit,
        "fits: a stored run used tumult-containers on svc:ledger"
    );
}

#[test]
fn a_plugin_whose_name_shares_a_word_with_the_service_name_fits_and_more_shared_words_win() {
    let lineage = untested_on(&["svc:orders-postgres", "svc:orders-db-postgres"]);
    let actions = catalog(&[
        ("tumult-db-mysql", &["kill-connections"]),
        ("tumult-db-postgres", &["kill-connections", "backup"]),
        ("tumult-net", &["inject_latency"]),
    ]);
    let tested = TestedFaults::default();

    let (fault, fit) = pick_on(
        &lineage,
        &[],
        &actions,
        &tested,
        no_facts(),
        "svc:orders-postgres",
    );
    assert_eq!(fault, "tumult-db-postgres::kill-connections");
    assert_eq!(
        fit,
        "fits: the name of svc:orders-postgres says postgres, and so does tumult-db-postgres"
    );

    let (fault, fit) = pick_on(
        &lineage,
        &[],
        &actions,
        &tested,
        no_facts(),
        "svc:orders-db-postgres",
    );
    assert_eq!(fault, "tumult-db-postgres::kill-connections");
    assert_eq!(
        fit,
        "fits: the name of svc:orders-db-postgres says db and postgres, and so does tumult-db-postgres"
    );
}

#[test]
fn the_tier_of_a_service_makes_the_plugins_of_its_family_fit() {
    let lineage = untested_on(&["svc:vault", "svc:front"]);
    let actions = catalog(&[
        ("tumult-containers", &["kill-container"]),
        ("tumult-db-postgres", &["kill-connections"]),
        ("tumult-net", &["inject_latency"]),
    ]);
    let tested = TestedFaults::default();
    let tiers = all_facts(vec![
        facts("svc:vault", Some("data"), &[]),
        facts("svc:front", Some("Edge"), &[]),
    ]);

    let (fault, fit) = pick_on(&lineage, &[], &actions, &tested, &tiers, "svc:vault");
    assert_eq!(fault, "tumult-db-postgres::kill-connections");
    assert_eq!(
        fit,
        "fits: svc:vault is in the data tier, and tumult-db-postgres is a database plugin"
    );

    let (fault, fit) = pick_on(&lineage, &[], &actions, &tested, &tiers, "svc:front");
    assert_eq!(fault, "tumult-net::inject_latency");
    assert_eq!(
        fit,
        "fits: svc:front is in the Edge tier, and tumult-net is a network plugin"
    );
}

#[test]
fn a_depends_on_link_makes_the_network_plugins_fit() {
    let lineage = untested_on(&["svc:gateway", "svc:api"]);
    let depends_on = fixture_edges();
    let actions = catalog(&[
        ("tumult-containers", &["kill-container"]),
        ("tumult-net", &["start_proxy", "inject_latency"]),
        ("tumult-network", &["add-latency"]),
    ]);
    let tested = TestedFaults::from_fault_ids(["fault:tumult-net::start_proxy"]);

    let (fault, fit) = pick_on(
        &lineage,
        &depends_on,
        &actions,
        &tested,
        no_facts(),
        "svc:api",
    );
    assert_eq!(fault, "tumult-net::inject_latency");
    assert_eq!(
        fit,
        "fits: svc:api has 2 depends_on links, and tumult-net is a network plugin"
    );

    let (_, fit) = pick_on(
        &lineage,
        &depends_on,
        &actions,
        &tested,
        no_facts(),
        "svc:gateway",
    );
    assert_eq!(
        fit,
        "fits: svc:gateway has 1 depends_on link, and tumult-net is a network plugin"
    );
}

#[test]
fn the_strongest_rule_that_a_catalog_plugin_meets_decides_the_pick() {
    let lineage = untested_on(&["svc:orders-postgres", "svc:cache-redis", "svc:store"]);
    let depends_on = edges(&[
        ("svc:orders-postgres", "svc:cache-redis"),
        ("svc:store", "svc:cache-redis"),
    ]);
    let actions = catalog(&[
        ("tumult-containers", &["kill-container"]),
        ("tumult-db-postgres", &["kill-connections"]),
        ("tumult-db-redis", &["flush-all"]),
        ("tumult-net", &["inject_latency"]),
    ]);
    let tested = TestedFaults::default();
    let known = all_facts(vec![
        // A run beats the name; a plugin no longer in the catalog counts for nothing.
        facts(
            "svc:orders-postgres",
            Some("edge"),
            &["tumult-containers", "tumult-gone"],
        ),
        // The name beats the tier and the link.
        facts("svc:cache-redis", Some("edge"), &["tumult-gone"]),
        // The tier beats the link.
        facts("svc:store", Some("data"), &[]),
    ]);

    let picked = |service: &str| pick_on(&lineage, &depends_on, &actions, &tested, &known, service);
    assert_eq!(
        picked("svc:orders-postgres").0,
        "tumult-containers::kill-container"
    );
    assert_eq!(picked("svc:cache-redis").0, "tumult-db-redis::flush-all");
    // Two database plugins fit the data tier: the first by name.
    assert_eq!(
        picked("svc:store").0,
        "tumult-db-postgres::kill-connections"
    );
}

#[test]
fn a_service_that_nothing_fits_gets_no_pick_and_is_named_with_the_reason() {
    let lineage = vec![
        cell(DORA, "svc:island", ControlServiceStatus::Broken),
        cell(NIS2, "svc:island", ControlServiceStatus::Untested),
        cell(DORA, "svc:api", ControlServiceStatus::Untested),
        cell(DORA, "svc:quiet", ControlServiceStatus::Evidenced),
    ];
    let depends_on = edges(&[("svc:api", "svc:db")]);
    let actions = catalog(&[
        ("tumult-db-postgres", &["kill-connections"]),
        ("tumult-net", &["inject_latency"]),
    ]);
    let tested = TestedFaults::default();
    let strengths = HashMap::new();
    let island = facts("svc:island", Some("batch"), &["tumult-gone"]);
    let input = RecommendationInput {
        service_facts: &island,
        ..fixture(&lineage, &depends_on, &actions, &tested, &strengths)
    };

    let report = recommend_report(&input, 10);

    let services: BTreeSet<&str> = report
        .recommendations
        .iter()
        .map(|rec| rec.service_id.as_str())
        .collect();
    assert_eq!(services, BTreeSet::from(["svc:api"]));
    assert_eq!(
        report.no_fit,
        vec![NoFit {
            service_id: "svc:island".into(),
            reason: "no stored run used a plugin on it, its name and tier match no plugin, \
                     and it has no depends_on link"
                .into(),
        }]
    );
    assert_eq!(recommend(&input, 10), report.recommendations);
}

#[test]
fn with_an_empty_catalog_every_service_is_named_as_one_nothing_fits() {
    let lineage = vec![
        cell(DORA, "svc:db", ControlServiceStatus::Broken),
        cell(NIS2, "svc:api", ControlServiceStatus::Untested),
    ];
    let depends_on = fixture_edges();
    let tested = TestedFaults::default();
    let strengths = HashMap::new();
    let input = fixture(&lineage, &depends_on, &[], &tested, &strengths);

    let report = recommend_report(&input, 10);

    assert!(report.recommendations.is_empty());
    let empty = |service: &str| NoFit {
        service_id: service.into(),
        reason: "the fault catalog is empty".into(),
    };
    assert_eq!(report.no_fit, vec![empty("svc:api"), empty("svc:db")]);
}

#[test]
fn service_facts_read_the_declared_tier_and_the_plugins_that_runs_used() {
    let node = |id: &str| NodeSummary {
        id: id.into(),
        kind: "service".into(),
        label: id.trim_start_matches("svc:").into(),
    };
    let services = vec![
        (
            node("svc:ledger"),
            serde_json::json!({"declared": true, "tier": "data"}),
        ),
        (node("svc:checkout"), serde_json::json!({"tier": 3})),
    ];
    let edge = |src: &str, rel: &str, dst: &str| EdgeRecord {
        src: src.into(),
        rel: rel.into(),
        dst: dst.into(),
        run_id: "run-1".into(),
        ts: 1,
        attrs: "{}".into(),
    };
    let observed = vec![
        edge(
            "fault:tumult-containers::kill-container",
            "observed_on",
            "svc:ledger",
        ),
        // A process fault has no plugin.
        edge("fault:pause-database", "observed_on", "svc:ledger"),
        // Another relation says nothing about plugins.
        edge("fault:tumult-db::kill", "caused_by", "svc:ledger"),
        edge(
            "fault:tumult-net::inject_latency",
            "observed_on",
            "svc:seen-in-a-run",
        ),
    ];

    let known = service_facts(&services, &observed);

    let expected = |tier: Option<&str>, used: &[&str]| ServiceFacts {
        tier: tier.map(String::from),
        used_plugins: used.iter().map(|p| (*p).to_string()).collect(),
    };
    assert_eq!(known.len(), 3, "{known:?}");
    assert_eq!(
        known["svc:ledger"],
        expected(Some("data"), &["tumult-containers"])
    );
    assert_eq!(known["svc:checkout"], expected(None, &[]));
    assert_eq!(known["svc:seen-in-a-run"], expected(None, &["tumult-net"]));
}
