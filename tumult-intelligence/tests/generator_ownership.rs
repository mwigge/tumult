//! Whose a container or a host is. A definition can act on another system: the
//! database of an application, the client of a database. A draft for one
//! system never acts on another, and when it is not clear whose a server is,
//! there is no draft and the reason says so.

use std::collections::{BTreeMap, HashMap};
use tumult_core::types::*;
use tumult_intelligence::generator::{
    generate, Candidate, FitTable, Knowledge, Lake, NotOffered, Peak, Property, Target,
};
use tumult_lake::{RegisteredDefinition, Store};

/// A step of `plugin::function` with `args`.
fn step(plugin: &str, function: &str, args: &[(&str, &str)], kind: ActivityType) -> Activity {
    Activity {
        name: function.into(),
        activity_type: kind,
        provider: Provider::Script {
            plugin: plugin.into(),
            function: function.into(),
            arguments: args
                .iter()
                .map(|(n, v)| ((*n).to_string(), (*v).into()))
                .collect::<HashMap<_, _>>(),
            timeout_s: Some(10.0),
        },
        ..Default::default()
    }
}
/// The definition `title` of the system `system` in staging.
fn def(
    title: &str,
    system: &str,
    tech: &str,
    method: Vec<Activity>,
    probes: Vec<Activity>,
) -> Experiment {
    Experiment {
        title: title.into(),
        target: Some(ExperimentTarget {
            system: system.into(),
            technology: Some(tech.into()),
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        method,
        steady_state_hypothesis: Some(Hypothesis {
            title: "h".into(),
            probes,
        }),
        ..Default::default()
    }
}
/// The candidates of a lake with `defs`, each of which gives its draft, and the
/// faults not offered.
fn offered(defs: &[Experiment]) -> (Vec<Candidate>, Vec<NotOffered>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lake.duckdb");
    let store = Store::open(&path).unwrap();
    let writer = store.writer().unwrap();
    for (at, e) in (1..).zip(defs) {
        let toon = tumult_authoring::encode_experiment(e).unwrap();
        let hash = tumult_lake::definition_hash(&toon);
        writer
            .register_definition(&RegisteredDefinition {
                id: tumult_lake::definition_id(&hash),
                name: e.title.clone(),
                definition_toon: toon,
                content_hash: hash,
                registered_at_ns: at,
                registered_by: None,
            })
            .unwrap();
    }
    drop((writer, store));
    let lake = Lake::read(&path, &["staging".to_string()]).unwrap();
    let found = lake.suggest(50);
    for c in &found.candidates {
        assert!(lake.draft(&c.id, &BTreeMap::new()).is_ok());
    }
    (found.candidates, found.not_offered)
}

const A: ActivityType = ActivityType::Action;
const P: ActivityType = ActivityType::Probe;

fn in_container(plugin: &str, function: &str, container: &str, kind: ActivityType) -> Activity {
    step(plugin, function, &[("container_id", container)], kind)
}

/// Each `(target, function)` that sets an argument to `value`.
fn aimed_at(found: &[Candidate], value: &str) -> Vec<(String, String)> {
    found
        .iter()
        .filter(|c| c.fault.arguments.iter().any(|a| a.value == value))
        .map(|c| (c.target.clone(), c.function.clone()))
        .collect()
}

/// Why `target` gets no pause of a container.
fn no_pause(not: &[NotOffered], target: &str) -> String {
    let of_it = not
        .iter()
        .find(|n| n.target == target && n.function == PAUSE);
    let why = of_it.unwrap_or_else(|| panic!("{not:#?}")).reason.clone();
    assert!(!why.contains("truncated"), "{why}");
    why
}

const PAUSE: &str = "tumult-containers::pause-container";

fn app_takes_down(container: &str) -> Experiment {
    let pause = in_container("tumult-containers", "pause-container", container, A);
    def(
        "app without its database",
        "app",
        "http",
        vec![pause],
        vec![],
    )
}

fn database(title: &str, system: &str, container: &str) -> Experiment {
    let kill = in_container("tumult-db-postgres", "kill-connections", container, A);
    def(title, system, "postgresql", vec![kill], vec![])
}

#[test]
fn the_container_of_a_database_is_no_part_of_the_application_that_takes_it_down() {
    let both = [
        app_takes_down("orders-db-1"),
        database("orders drill", "orders-db", "orders-db-1"),
    ];
    let (found, not) = offered(&both);

    let aimed = aimed_at(&found, "orders-db-1");
    assert!(!aimed.is_empty(), "the database keeps its own");
    for (target, function) in aimed {
        assert_eq!(target, "def:orders drill", "{function}");
    }
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("acts on orders-db-1"), "{why}");
}

/// The name of the container holds the one of the application too. Only the
/// experiment of the database says whose it is.
#[test]
fn a_container_with_a_name_alike_belongs_to_the_system_that_works_in_it() {
    let mut app = app_takes_down("orders-db-1");
    app.target.as_mut().unwrap().system = "orders".into();
    let alone = offered(std::slice::from_ref(&app)).0;
    assert_eq!(aimed_at(&alone, "orders-db-1").len(), 2);

    let both = [app, database("orders drill", "orders-db", "orders-db-1")];
    let (found, not) = offered(&both);
    for (target, function) in aimed_at(&found, "orders-db-1") {
        assert_eq!(target, "def:orders drill", "{function}");
    }
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("Ask for a draft for orders-db"), "{why}");
}

/// A name that says nothing of the system is not enough: no other definition
/// has to be there for the application to be spared a wrong fault.
#[test]
fn a_container_that_nothing_ties_to_the_system_gets_no_draft() {
    let (found, not) = offered(&[app_takes_down("orders-db-1")]);
    assert_eq!(aimed_at(&found, "orders-db-1"), []);
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("orders-db-1"), "{why}");

    // The name of its container holds the one of the system: it is its own.
    let (found, _) = offered(&[app_takes_down("shop-app-1")]);
    assert_eq!(aimed_at(&found, "shop-app-1").len(), 2);
}

#[test]
fn a_container_that_two_systems_work_in_gets_no_draft() {
    let cache = in_container("tumult-db-redis", "redis-ping", "stack-1", P);
    let defs = [
        database("orders drill", "orders", "stack-1"),
        def("cache drill", "cache", "redis", vec![cache], vec![]),
    ];
    let (found, not) = offered(&defs);
    assert_eq!(aimed_at(&found, "stack-1"), []);
    for (target, other) in [("def:orders drill", "cache"), ("def:cache drill", "orders")] {
        let why = no_pause(&not, target);
        assert!(why.contains("stack-1") && why.contains(other), "{why}");
    }
    // Two drills of one database are no two systems.
    let twice = [
        database("orders drill", "orders", "db-1"),
        database("restore", "orders-db", "db-1"),
    ];
    assert_eq!(aimed_at(&offered(&twice).0, "db-1").len(), 6);
}

/// The drill of a database looks at its client: the client is not the target.
#[test]
fn the_container_of_a_client_that_a_probe_reads_is_not_the_database() {
    let kill = step(
        "tumult-db-postgres",
        "kill-connections",
        &[("pg_host", "db.shop")],
        A,
    );
    let look = in_container("tumult-containers", "container-status", "shop-web", P);
    let drill = def(
        "orders drill",
        "orders-db",
        "postgresql",
        vec![kill],
        vec![look],
    );
    let (found, not) = offered(&[drill]);
    assert_eq!(aimed_at(&found, "shop-web"), []);
    assert_eq!(aimed_at(&found, "db.shop").len(), 1, "{found:#?}");
    assert!(no_pause(&not, "def:orders drill").contains("looks at shop-web"));
}

#[test]
fn a_target_is_never_put_together_from_two_servers() {
    let kill = step(
        "tumult-db-postgres",
        "kill-connections",
        &[("pg_host", "db-a.shop")],
        A,
    );
    let named = [
        ("pg_host", "db-b.shop"),
        ("pg_port", "5433"),
        ("pg_database", "billing"),
        ("pg_user", "billing"),
    ];
    let other = step("tumult-db-postgres", "ready", &named, P);
    // A step that names no server acts on the machine that runs Tumult.
    let here = step(
        "tumult-db-postgres",
        "ready",
        &[("pg_database", "local")],
        P,
    );
    let by_name = [("pg_host", "127.0.0.1"), ("pg_database", "local")];
    let here_by_name = step("tumult-db-postgres", "ready", &by_name, P);
    let drill = def(
        "orders drill",
        "orders-db",
        "postgresql",
        vec![kill, other, here, here_by_name],
        vec![],
    );
    let (found, not) = offered(&[drill]);
    let found = format!("{found:#?}{not:#?}");
    for of_another in ["5433", "billing", "\"local\"", "db-b.shop"] {
        assert!(!found.contains(of_another), "{of_another}: {found}");
    }
    assert!(found.contains("db-a.shop"), "{found}");
}

/// Inside a container `localhost` is the container. A step that names no
/// container acts on the machine that runs Tumult, another server.
#[test]
fn this_machine_in_a_container_is_not_the_one_that_runs_tumult() {
    let inside = [("container_id", "orders-db-1"), ("pg_host", "localhost")];
    let kill = step("tumult-db-postgres", "kill-connections", &inside, A);
    let here = [("pg_database", "local"), ("pg_user", "me")];
    let look = step("tumult-db-postgres", "ready", &here, P);
    let drill = def(
        "orders drill",
        "orders-db",
        "postgresql",
        vec![kill],
        vec![look],
    );
    let (found, _) = offered(&[drill]);
    assert!(!aimed_at(&found, "orders-db-1").is_empty(), "{found:#?}");
    assert_eq!(aimed_at(&found, "local"), []);
    assert_eq!(aimed_at(&found, "me"), []);
}

/// A container and a host that both have the name of the system are one
/// server. Two containers with its name are not.
#[test]
fn a_container_and_a_host_with_the_name_of_the_system_are_one_server() {
    let hang = |arguments: &[(&str, &str)]| step("tumult-db-redis", "simulate-hang", arguments, A);
    let pause = |container| in_container("tumult-containers", "pause-container", container, A);
    let drill = |steps| def("cache drill", "cache", "redis", steps, vec![]);
    let both = drill(vec![
        hang(&[("redis_host", "cache.shop")]),
        pause("cache-1"),
    ]);
    let (found, _) = offered(&[both]);
    assert_eq!(aimed_at(&found, "cache-1").len(), 2);
    assert_eq!(aimed_at(&found, "cache.shop").len(), 2);

    let third = [("container_id", "cache-2"), ("redis_db", "3")];
    let ping = step("tumult-db-redis", "redis-ping", &third, P);
    let (found, _) = offered(&[drill(vec![pause("cache-1"), ping])]);
    assert_eq!(aimed_at(&found, "cache-2").len(), 2, "a tool works in it");
    assert_eq!(aimed_at(&found, "cache-1"), []);
    let pings = |container| {
        let on = [("container_id", container), ("redis_db", container)];
        step("tumult-db-redis", "redis-ping", &on, P)
    };
    let (found, _) = offered(&[drill(vec![pings("cache-1"), pings("cache-2")])]);
    assert!(!format!("{found:?}").contains("cache-2"), "{found:#?}");
    assert_eq!(aimed_at(&found, "cache-1").len(), 2);

    let apart = drill(vec![hang(&[("redis_host", "10.0.0.7")]), pause("cache-1")]);
    let (found, not) = offered(&[apart]);
    assert_eq!(aimed_at(&found, "cache-1"), []);
    let why = no_pause(&not, "def:cache drill");
    assert!(why.contains("two servers, 10.0.0.7 and cache-1"), "{why}");
}

fn check(url: &str, more: &[(&str, serde_json::Value)]) -> Activity {
    let mut arguments = HashMap::from([("url".to_string(), url.into())]);
    arguments.extend(more.iter().map(|(n, v)| ((*n).to_string(), v.clone())));
    let mut check = step("x", "health", &[], P);
    check.provider = Provider::Native {
        plugin: "tumult-http".into(),
        function: "check".into(),
        arguments,
    };
    check
}

fn web(probes: Vec<Activity>) -> Experiment {
    let kill = in_container("tumult-containers", "kill-container", "web", A);
    def("web", "web", "http", vec![kill], probes)
}

/// An application is healthy when its own check says so, not when its
/// container runs.
#[test]
fn an_application_with_a_check_of_its_own_is_judged_by_it() {
    let own = check(
        "http://web.shop/health",
        &[("body_contains", "ok".into()), ("timeout_s", 5.into())],
    );
    let (found, _) = offered(&[web(vec![own])]);
    let kill = found
        .iter()
        .find(|c| c.function.ends_with("kill-container"));
    let kill = kill.unwrap();
    assert_eq!(kill.probe.function, "tumult-http::check");
    assert_eq!(kill.proves.probe, "tumult-http::check");
    let draft = tumult_core::engine::parse_experiment(&kill.draft).unwrap();
    let looks = draft.steady_state_hypothesis.unwrap().probes;
    for look in looks.iter().chain(draft.guards.iter().map(|g| &g.probe)) {
        let Provider::Native { arguments, .. } = &look.provider else {
            panic!("{look:?}");
        };
        assert_eq!(arguments["url"], "http://web.shop/health");
        assert_eq!(
            arguments["body_contains"], "ok",
            "it is the check of the file"
        );
        assert!(look.tolerance.is_some());
    }
    // A look of the guard is short, so the end of the outage is seen in time.
    let wait = |look: &Activity| match &look.provider {
        Provider::Native { arguments, .. } => arguments["timeout_s"].as_f64(),
        Provider::Script { timeout_s, .. } => *timeout_s,
        Provider::Process { .. } => None,
    };
    assert_eq!(wait(&looks[0]), Some(5.0));
    assert_eq!(wait(&draft.guards[0].probe), Some(2.0));
    let hang = step(
        "tumult-db-redis",
        "simulate-hang",
        &[("redis_host", "cache.shop")],
        A,
    );
    let (found, _) = offered(&[def("drill", "cache", "redis", vec![hang], vec![])]);
    for candidate in found {
        let draft = tumult_core::engine::parse_experiment(&candidate.draft).unwrap();
        let looks = draft.steady_state_hypothesis.unwrap().probes;
        assert_eq!(wait(&looks[0]), Some(10.0));
        assert_eq!(wait(&draft.guards[0].probe), Some(2.0));
    }
    assert!(kill.proves.hypothesis.starts_with("web is healthy again"));
}

/// Without one, a draft says what it looks at, and what it does not.
#[test]
fn an_application_without_a_check_of_its_own_is_not_called_healthy() {
    let with_a_header = check(
        "http://web.shop/health",
        &[(
            "headers",
            serde_json::json!({ "authorization": "Bearer s3cr3t" }),
        )],
    );
    for probes in [vec![], vec![with_a_header]] {
        let (found, not) = offered(&[web(probes)]);
        assert!(!format!("{found:?}{not:?}").contains("s3cr3t"));
        let kill = found
            .iter()
            .find(|c| c.function.ends_with("kill-container"));
        let kill = kill.unwrap();
        assert_eq!(kill.probe.function, "tumult-containers::container-status");
        let draft = tumult_core::engine::parse_experiment(&kill.draft).unwrap();
        assert!(
            draft.title.contains("its container runs again"),
            "{}",
            draft.title
        );
        let said = &kill.proves.hypothesis;
        assert!(said.contains("the container of web runs again"), "{said}");
        assert!(
            said.contains("does not look at the health of web"),
            "{said}"
        );
        for text in [
            said,
            &draft.title,
            &draft.steady_state_hypothesis.unwrap().title,
        ] {
            assert!(!text.contains("is healthy"), "{text}");
        }
    }
}

fn busy(url: &str) -> (Vec<Candidate>, Vec<NotOffered>) {
    let mut shop = Target::new("def:shop", "shop", "ext").with(Property::Url, url, "a test");
    shop.technology = Some("http".into());
    shop.environment = Some("staging".into());
    let peak = Peak {
        service: "shop".into(),
        requests: 6000,
        at_ns: 1,
        mean_ms: 5.0,
        p95_ms: 9.0,
        environment: Some("staging".into()),
    };
    let knowledge = Knowledge {
        peaks: vec![peak],
        ..Knowledge::default()
    };
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let made = generate(&[shop], &table, &knowledge, &plugins, 50);
    (made.candidates, made.not_offered)
}

/// A query, a fragment and the part before `@` can hold a secret.
#[test]
fn an_address_that_can_hold_a_secret_gets_no_draft_and_is_not_repeated() {
    for url in [
        "http://shop.lab/health?token=s3cr3t",
        "http://shop.lab/health#s3cr3t",
        "http://u:s3cr3t@shop.lab/",
        "http://u:s3cr3t@localhost:8080/",
        "http://s3cr3t@shop.lab",
        "http://shop.lab?s3cr3t",
    ] {
        let (found, not) = busy(url);
        assert_eq!(found, [], "{url}");
        let said = format!("{not:?}");
        assert!(!said.contains("s3cr3t"), "{said}");
        assert!(
            said.contains("load::oha") && said.contains("address"),
            "{said}"
        );
    }
    assert_eq!(busy("http://shop.lab/health").0.len(), 1);

    // Nor does it come out of a lake, by a check or by a load.
    let mut app = web(vec![check("http://web.shop/health?token=s3cr3t", &[])]);
    app.load = Some(tumult_core::types::LoadConfig {
        tool: tumult_core::types::LoadTool::Oha,
        script: "http://u:s3cr3t@web.shop/".into(),
        vus: Some(1),
        duration_s: Some(1.0),
        thresholds: HashMap::new(),
        profile: None,
        max_rps: None,
    });
    let (found, not) = offered(&[app]);
    assert!(!format!("{found:?}{not:?}").contains("s3cr3t"));
}

/// The check of an application can read another service, which has a
/// definition of its own: a load goes to neither by mistake.
#[test]
fn the_address_of_another_system_is_no_address_of_this_one() {
    let api = def(
        "api",
        "orders-api",
        "http",
        vec![in_container(
            "tumult-containers",
            "pause-container",
            "orders-api",
            A,
        )],
        vec![check("http://orders-api:8080/health", &[])],
    );
    let web = web(vec![check("http://orders-api:8080/health", &[])]);
    let (found, _) = offered(&[web, api]);
    let pause = |target: &str| {
        let of_it = |c: &&Candidate| c.target == target && c.function == PAUSE;
        found.iter().find(of_it).unwrap().probe.function.clone()
    };
    assert_eq!(pause("def:api"), "tumult-http::check");
    assert_eq!(pause("def:web"), "tumult-containers::container-status");
}

/// Whose the host of an address is: that of the system that works in it, also
/// under another name, and its own when both names are in it.
#[test]
fn the_host_of_an_address_is_the_one_of_who_works_there() {
    let probe_of = |defs: &[Experiment]| {
        let found = offered(defs).0;
        let kill = |c: &&Candidate| c.target == "def:web" && c.function.ends_with("kill-container");
        found.iter().find(kill).unwrap().probe.function.clone()
    };
    let web_at = |url: &str| web(vec![check(url, &[])]);
    let ping = step(
        "tumult-db-redis",
        "redis-ping",
        &[("redis_host", "store.lab")],
        P,
    );
    let sessions = def("sessions drill", "sessions", "redis", vec![ping], vec![]);
    let elsewhere = web_at("http://store.lab:8080/health");
    assert_eq!(
        probe_of(std::slice::from_ref(&elsewhere)),
        "tumult-http::check"
    );
    assert_eq!(
        probe_of(&[elsewhere, sessions]),
        "tumult-containers::container-status"
    );

    let shop = def(
        "shop",
        "shop",
        "http",
        vec![check("http://web.shop/", &[])],
        vec![],
    );
    let own = web_at("http://web.shop/health");
    assert_eq!(probe_of(&[own, shop]), "tumult-http::check");
}
