//! The candidates of the generator over a real lake in a temp dir: which
//! rule fires for which fault on which target, in what order, and that the
//! same input gives the same output byte for byte, in any order.

use std::collections::HashMap;
use std::path::Path;

use tumult_core::slo::SloDefinition;
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, ExperimentTarget, Provider,
};
use tumult_intelligence::generator::{
    generate, FaultRun, FitTable, Generated, Knowledge, Property, SloOn, Target,
    DEPENDENCY_WITHOUT_FALLBACK, FINDING_WITHOUT_RETEST, NEVER_TESTED, SLO_WITHOUT_EXPERIMENT,
    TESTED_LONG_AGO,
};
use tumult_lake::{AnalyticsStore, SloStatus, Store};

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// The start of the newest run of the lake of the tests: the time the
/// rules compare with.
const NEWEST_NS: i64 = 1_800_000_000 * 1_000_000_000;

fn plugins() -> tumult_plugin::discovery::DiscoveryReport {
    tumult_plugin::discovery::bundled()
}

fn table() -> FitTable {
    FitTable::bundled().expect("the fit table reads")
}

/// A `PostgreSQL` server in a container.
fn orders_db() -> Target {
    let mut target = Target::new("ext:orders-db", "orders-db", "ext").with(
        Property::Container,
        "orders-db-1",
        "the Star Map detail container",
    );
    target.technology = Some("postgresql".into());
    target.environment = Some("staging".into());
    target
}

/// A Redis server reached by its host name.
fn cache() -> Target {
    let mut target = Target::new("ext:cache", "cache", "ext")
        .with(Property::Host, "cache.shop", "the Star Map detail endpoint")
        .with(Property::Port, "6379", "the Star Map detail endpoint");
    target.technology = Some("redis".into());
    target.environment = Some("staging".into());
    target
}

/// Store one run of `function` of `plugin` on `system`, started `days`
/// before the newest run, that ended with `status`.
fn store_run(
    lake: &Path,
    id: &str,
    system: &str,
    function: (&str, &str),
    status: ExperimentStatus,
    days: i64,
) {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.experiment_title = format!("{} on {system}", function.1);
    journal.started_at_ns = NEWEST_NS - days * DAY_NS;
    journal.ended_at_ns = journal.started_at_ns + 60_000_000_000;
    let step = journal.method_results[0].name.clone();
    let definition = Experiment {
        title: journal.experiment_title.clone(),
        target: Some(ExperimentTarget {
            system: system.into(),
            technology: None,
            environment: None,
            criticality: None,
            namespace: None,
            version: None,
        }),
        method: vec![Activity {
            name: step,
            activity_type: ActivityType::Action,
            provider: Provider::Script {
                plugin: function.0.into(),
                function: function.1.into(),
                arguments: HashMap::new(),
                timeout_s: None,
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let store = AnalyticsStore::open(lake).expect("the lake opens");
    assert!(store
        .ingest_journal_with_experiment(&journal, Some(&definition))
        .expect("the run is stored"));
}

/// A lake that shows each rule once:
///
/// - kill-connections failed on orders-db, and no run passed since;
/// - api depends on orders-db, and no run on orders-db passed;
/// - simulate-hang passed on cache 45 days before the newest run;
/// - cache has an SLO in use that no run measured.
fn lake(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("lake.duckdb");
    store_run(
        &path,
        "run-orders",
        "orders-db",
        ("tumult-db-postgres", "kill-connections"),
        ExperimentStatus::Deviated,
        0,
    );
    store_run(
        &path,
        "run-cache",
        "cache",
        ("tumult-db-redis", "simulate-hang"),
        ExperimentStatus::Completed,
        45,
    );
    let topology = tumult_graph::parse_topology(
        "[[service]]\nname = \"api\"\ndepends_on = [\"orders-db\"]\n\n\
         [[service]]\nname = \"orders-db\"\n",
    )
    .expect("the topology parses");
    AnalyticsStore::open(&path)
        .expect("the lake opens")
        .import_topology(
            &tumult_graph::topology::TopologySource::default(),
            &topology,
        )
        .expect("the topology is stored");
    let slo = SloDefinition::from_yaml(
        "id: cache-up\nname: cache-up\nservice: cache\nsli:\n  kind: availability\n  \
         source: spans\n  good:\n    http_status_below: 500\nobjective:\n  target: 0.99\n  \
         window_days: 28\n",
    )
    .expect("the SLO parses");
    Store::open(&path)
        .expect("the store opens")
        .writer()
        .expect("a writer")
        .save_slo(&slo, SloStatus::Active, "ops", NEWEST_NS)
        .expect("the SLO is kept");
    path
}

fn knowledge(path: &Path) -> Knowledge {
    let store = AnalyticsStore::open_read_only(path).expect("the lake opens read-only");
    Knowledge::read(&store).expect("the lake reads")
}

/// `(target, function, rules)` of each candidate, in order.
fn summary(generated: &Generated) -> Vec<(String, String, Vec<&'static str>)> {
    generated
        .candidates
        .iter()
        .map(|c| {
            (
                c.target.clone(),
                c.function.clone(),
                c.why.iter().map(|f| f.rule).collect(),
            )
        })
        .collect()
}

#[test]
fn the_lake_gives_each_rule_its_fault_and_the_most_urgent_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = lake(dir.path());
    let knowledge = knowledge(&path);

    assert_eq!(knowledge.as_of_ns, Some(NEWEST_NS));
    let generated = generate(
        &[cache(), orders_db()],
        &table(),
        &knowledge,
        &plugins(),
        10,
    );

    let s = |v: &str| v.to_string();
    let found = summary(&generated);
    let rules_of = |target: &str, function: &str| {
        found
            .iter()
            .find(|(t, f, _)| t == target && f == function)
            .map_or_else(
                || panic!("no candidate {function} on {target}: {found:#?}"),
                |(_, _, rules)| rules.clone(),
            )
    };
    assert_eq!(
        rules_of("ext:orders-db", "tumult-db-postgres::kill-connections"),
        [FINDING_WITHOUT_RETEST, DEPENDENCY_WITHOUT_FALLBACK]
    );
    assert_eq!(
        rules_of("ext:orders-db", "tumult-containers::pause-container"),
        [DEPENDENCY_WITHOUT_FALLBACK, NEVER_TESTED]
    );
    assert_eq!(
        rules_of("ext:cache", "tumult-db-redis::simulate-hang"),
        [SLO_WITHOUT_EXPERIMENT, TESTED_LONG_AGO]
    );
    assert_eq!(
        rules_of("ext:cache", "tumult-db-redis::block-clients"),
        [SLO_WITHOUT_EXPERIMENT, NEVER_TESTED]
    );
    assert_eq!(
        found.first().map(|(t, f, _)| (t.clone(), f.clone())),
        Some((
            s("ext:orders-db"),
            s("tumult-db-postgres::kill-connections")
        ))
    );
    let long_ago = generated
        .candidates
        .iter()
        .find(|c| c.function == "tumult-db-redis::simulate-hang")
        .unwrap();
    let fired = long_ago
        .why
        .iter()
        .find(|f| f.rule == TESTED_LONG_AGO)
        .unwrap();
    assert_eq!(fired.inputs["days"], "45");
    let ranks: Vec<usize> = generated
        .candidates
        .iter()
        .map(|c| c.why[0].rank())
        .collect();
    let mut sorted = ranks.clone();
    sorted.sort_unstable();
    assert_eq!(ranks, sorted);
}

#[test]
fn a_redis_node_gets_only_faults_that_fit_redis_and_its_values_say_where_they_came_from() {
    let generated = generate(&[cache()], &table(), &Knowledge::default(), &plugins(), 10);

    let functions: Vec<&str> = generated
        .candidates
        .iter()
        .map(|c| c.function.as_str())
        .collect();
    assert_eq!(
        functions,
        [
            "tumult-db-redis::block-clients",
            "tumult-db-redis::simulate-hang"
        ]
    );
    for candidate in &generated.candidates {
        let named: Vec<(&str, &str, &str)> = candidate
            .arguments()
            .iter()
            .map(|a| (a.name.as_str(), a.value.as_str(), a.source.as_str()))
            .collect();
        assert_eq!(
            named,
            [
                ("redis_host", "cache.shop", "the Star Map detail endpoint"),
                ("redis_port", "6379", "the Star Map detail endpoint"),
            ]
        );
        assert_eq!(candidate.probe.function, "tumult-db-redis::redis-ping");
        assert_eq!(candidate.tier.now, "T3");
        assert!(!candidate.draft.contains("postgres"), "{}", candidate.draft);
    }
}

#[test]
fn the_same_input_gives_the_same_output_byte_for_byte_in_any_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = lake(dir.path());
    let knowledge = knowledge(&path);
    let mut shuffled = knowledge.clone();
    shuffled.runs.reverse();
    shuffled.slos.reverse();
    shuffled.depends_on.reverse();
    shuffled.runs.push(FaultRun {
        ..knowledge.runs[0].clone()
    });
    shuffled.slos.push(SloOn {
        ..knowledge.slos[0].clone()
    });

    let once = generate(
        &[cache(), orders_db()],
        &table(),
        &knowledge,
        &plugins(),
        10,
    );
    let again = generate(
        &[cache(), orders_db()],
        &table(),
        &knowledge,
        &plugins(),
        10,
    );
    let other_order = generate(
        &[orders_db(), cache(), orders_db()],
        &table(),
        &shuffled,
        &plugins(),
        10,
    );

    let bytes = |g: &Generated| serde_json::to_string(g).unwrap();
    assert!(!once.candidates.is_empty());
    assert_eq!(bytes(&once), bytes(&again));
    assert_eq!(bytes(&once), bytes(&other_order));
}

#[test]
fn a_fault_that_can_not_be_aimed_is_not_offered_and_says_why() {
    let mut bare = Target::new("ext:ledger", "ledger", "ext");
    bare.technology = Some("postgresql".into());
    bare.environment = Some("staging".into());

    let generated = generate(&[bare], &table(), &Knowledge::default(), &plugins(), 10);

    assert!(
        generated.candidates.is_empty(),
        "{:#?}",
        generated.candidates
    );
    let kill = generated
        .not_offered
        .iter()
        .find(|n| n.function == "tumult-db-postgres::kill-connections")
        .expect("kill-connections is named");
    assert!(
        kill.reason
            .why
            .contains("Tumult knows no container or host of"),
        "{}",
        kill.reason
    );
    let inject = generated
        .not_offered
        .iter()
        .find(|n| n.function == "tumult-db-postgres::inject-latency")
        .expect("inject-latency is named");
    assert!(
        inject.reason.why.contains("pg_database"),
        "{}",
        inject.reason
    );
}

#[test]
fn each_candidate_says_what_a_service_needs_to_run_it() {
    let generated = generate(&[cache()], &table(), &Knowledge::default(), &plugins(), 10);

    let block = generated
        .candidates
        .iter()
        .find(|c| c.function == "tumult-db-redis::block-clients")
        .expect("block-clients is offered");
    let needs = block.on_a_service.as_deref().unwrap_or_default();
    assert!(
        needs.starts_with("on the daemon an admin has to allow this first: step '"),
        "{needs}"
    );
    for step in [
        "step 'block-clients' names a target in redis_host",
        "step 'redis-ping-is-healthy' ",
    ] {
        assert!(needs.contains(step), "{step} in {needs}");
    }
    assert!(needs.contains("redis_host"), "{needs}");
}

/// The value of the argument `name` of `step`, when it sets it.
fn value_of<'a>(step: &'a tumult_intelligence::generator::Step, name: &str) -> Option<&'a str> {
    step.arguments
        .iter()
        .find(|a| a.name == name)
        .map(|a| a.value.as_str())
}

#[test]
fn every_database_fault_and_its_check_aim_at_the_server_the_node_records() {
    let mut db = orders_db()
        .with(
            Property::Host,
            "orders-db.shop",
            "the Star Map detail endpoint",
        )
        .with(Property::Database, "orders", "the Star Map detail database");
    db.label = "orders".into();
    let mut bare = Target::new("ext:ledger", "ledger", "ext")
        .with(
            Property::Host,
            "ledger.shop",
            "the Star Map detail endpoint",
        )
        .with(Property::Database, "ledger", "the Star Map detail database");
    bare.technology = Some("postgresql".into());
    bare.environment = Some("staging".into());

    let generated = generate(&[db, bare], &table(), &Knowledge::default(), &plugins(), 50);

    let postgres: Vec<_> = generated
        .candidates
        .iter()
        .filter(|c| c.function.starts_with("tumult-db-postgres::"))
        .collect();
    assert_eq!(postgres.len(), 6, "{:#?}", generated.not_offered);
    for candidate in postgres {
        let server = |step| {
            let host = value_of(step, "pg_host");
            let container = value_of(step, "container_id");
            (host, container)
        };
        let (fault_host, fault_container) = server(&candidate.fault);
        let (probe_host, probe_container) = server(&candidate.probe);
        let id = format!("{} on {}", candidate.function, candidate.target);
        if candidate.target == "ext:ledger" {
            assert_eq!(fault_host, Some("ledger.shop"), "{id}");
            assert_eq!(probe_host, Some("ledger.shop"), "{id}");
            continue;
        }
        if let Some(container) = fault_container {
            assert_eq!(fault_host, None, "{id}: localhost in the container");
            assert_eq!(probe_container, Some(container), "{id}");
            assert_eq!(probe_host, None, "{id}");
            continue;
        }
        assert_eq!(fault_host, Some("orders-db.shop"), "{id}");
        assert_eq!(probe_host, Some("orders-db.shop"), "{id}");
        assert_eq!(probe_container, None, "{id}");
    }
}

#[test]
fn a_node_whose_host_is_this_machine_gets_no_fault_and_a_named_container_still_does() {
    for host in [
        "localhost",
        "127.0.0.1",
        "127.1.2.3",
        "::1",
        "0.0.0.0",
        "::",
        "host.docker.internal",
        "db.localhost",
    ] {
        let mut node = Target::new("ext:cache", "cache", "ext")
            .with(Property::Host, host, "a test")
            .with(Property::Port, "6379", "a test");
        node.technology = Some("redis".into());
        node.environment = Some("staging".into());

        let generated = generate(&[node], &table(), &Knowledge::default(), &plugins(), 50);

        assert!(generated.candidates.is_empty(), "{host}");
        let block = generated
            .not_offered
            .iter()
            .find(|n| n.function == "tumult-db-redis::block-clients")
            .unwrap_or_else(|| panic!("{host}: block-clients is named"));
        assert!(
            block.reason.why.contains("the machine that runs Tumult"),
            "{host}: {}",
            block.reason
        );
    }
    let mut boxed = orders_db().with(Property::Host, "localhost", "a test");
    boxed.label = "boxed".into();

    let generated = generate(&[boxed], &table(), &Knowledge::default(), &plugins(), 50);

    let offered: Vec<&str> = generated
        .candidates
        .iter()
        .map(|c| c.function.as_str())
        .collect();
    assert!(
        offered.contains(&"tumult-containers::pause-container"),
        "{offered:?}"
    );
    assert!(
        !offered.contains(&"tumult-db-postgres::inject-latency"),
        "{offered:?}"
    );
}

#[test]
fn a_fault_a_service_runs_only_when_listed_names_its_entry_in_the_service_note() {
    let mut ledger = Target::new("ext:ledger", "ledger", "ext")
        .with(Property::Host, "ledger.shop", "a test")
        .with(Property::Database, "ledger", "a test");
    ledger.technology = Some("postgresql".into());
    ledger.environment = Some("staging".into());

    let generated = generate(&[ledger], &table(), &Knowledge::default(), &plugins(), 50);

    let note = |function: &str| {
        generated
            .candidates
            .iter()
            .find(|c| c.function == function)
            .unwrap_or_else(|| panic!("{function} is offered"))
            .on_a_service
            .clone()
            .unwrap_or_default()
    };
    let exhaust = note("tumult-db-postgres::exhaust-connections");
    assert!(
        exhaust.contains("tools allow-function tumult-db-postgres/exhaust-connections"),
        "{exhaust}"
    );
    let kill = note("tumult-db-postgres::kill-connections");
    assert!(!kill.contains("allow-function"), "{kill}");
}
