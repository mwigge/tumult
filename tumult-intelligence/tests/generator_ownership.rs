//! Whose a container or a host is. A definition can act on another system: the
//! database of an application, the client of a database. A draft for one
//! system never acts on another, and when it is not clear whose a server is,
//! there is no draft and the reason says so.

use std::collections::{BTreeMap, HashMap};
use tumult_core::types::*;
use tumult_intelligence::generator::{
    generate, registered_targets, Candidate, FitTable, Knowledge, Lake, NotOffered, Peak, Property,
    Target,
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
    let path = lake_of(dir.path(), defs);
    let lake = Lake::read(&path, &["staging".to_string()]).unwrap();
    let found = lake.suggest(50);
    for c in &found.candidates {
        assert!(lake.draft(&c.id, &BTreeMap::new()).is_ok());
    }
    (found.candidates, found.not_offered)
}

/// A lake in `dir` that has `defs`.
fn lake_of(dir: &std::path::Path, defs: &[Experiment]) -> std::path::PathBuf {
    let path = dir.join("lake.duckdb");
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
    path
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
    let why = of_it
        .unwrap_or_else(|| panic!("{not:#?}"))
        .reason
        .to_string();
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

/// The names that Docker Compose gives: the service, with its project in front
/// and the number of the replica behind. `true`: the container is `app`.
#[test]
fn a_container_is_the_system_by_its_whole_name_or_its_name_in_a_project() {
    for (container, is_app) in [
        ("app", true),
        ("APP", true),
        ("app-1", true),
        ("app_1", true),
        ("app-12", true),
        ("shop-app-1", true),
        ("shop_app_1", true),
        ("my-shop-app-1", true),
        // Without the number that Compose gives, it can be any service.
        ("payments-app", false),
        ("shop_app", false),
        // Another service, whose name begins as the one of the system.
        ("app-db-1", false),
        ("app-replica", false),
        ("app-1-old", false),
        ("app.old", false),
        ("app-v2", false),
        ("myapp", false),
        ("myapp-1", false),
        ("app1", false),
    ] {
        let (found, not) = offered(&[app_takes_down(container)]);
        let drafts = if is_app { 2 } else { 0 };
        assert_eq!(aimed_at(&found, container).len(), drafts, "{container}");
        if !is_app {
            let why = no_pause(&not, "def:app without its database");
            assert!(why.contains(container), "{why}");
        }
    }
}

/// `shop` pauses its database, and has a health check of its own: nothing of
/// this says that the database is `shop`.
#[test]
fn an_application_never_takes_its_database_by_the_name_of_the_project() {
    let mut shop = app_takes_down("shop-db-1");
    shop.target.as_mut().unwrap().system = "shop".into();
    let health = check("http://shop.lab/health", &[]);
    shop.steady_state_hypothesis.as_mut().unwrap().probes = vec![health];
    let db = database("orders drill", "orders", "shop-db-1");
    for defs in [vec![shop.clone()], vec![shop.clone(), db.clone()]] {
        let (found, not) = offered(&defs);
        for (target, function) in aimed_at(&found, "shop-db-1") {
            assert_eq!(target, "def:orders drill", "{function}");
        }
        assert!(no_pause(&not, "def:app without its database").contains("shop-db-1"));
    }
    // The database `db` of the project is in it.
    let mut of_db = database("db drill", "db", "shop-db-1");
    of_db.method = vec![in_container(
        "tumult-containers",
        "pause-container",
        "shop-db-1",
        A,
    )];
    assert_eq!(aimed_at(&offered(&[of_db.clone()]).0, "shop-db-1").len(), 3);
    let (found, not) = offered(&[shop, of_db]);
    assert!(aimed_at(&found, "shop-db-1")
        .iter()
        .all(|(t, _)| t == "def:db drill"));
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("shop-db-1"), "{why}");
}

/// Two projects have an `app`, or a system is named as the project and the
/// service together: then the name in front says too little.
#[test]
fn a_project_in_front_is_not_believed_when_another_one_is_there() {
    let two = [
        app_takes_down("shop-app-1"),
        database("orders drill", "orders", "pay-app-1"),
    ];
    let (found, not) = offered(&two);
    assert_eq!(aimed_at(&found, "shop-app-1"), []);
    let why = no_pause(&not, "def:app without its database");
    assert!(
        why.contains("not clear") && why.contains("pay-app-1"),
        "{why}"
    );

    let mut whole = app_takes_down("shop-app-1");
    whole.title = "shop-app drill".into();
    whole.target.as_mut().unwrap().system = "shop-app".into();
    let (found, not) = offered(&[app_takes_down("shop-app-1"), whole]);
    for (target, _) in aimed_at(&found, "shop-app-1") {
        assert_eq!(target, "def:shop-app drill");
    }
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("Ask for a draft for shop-app"), "{why}");

    // The system `shop-app` is there, and its experiment names no container.
    let look = check("http://shop-app.lab/health", &[]);
    let by_address = def("shop-app drill", "shop-app", "http", vec![look], vec![]);
    let (found, not) = offered(&[app_takes_down("shop-app-1"), by_address]);
    assert_eq!(aimed_at(&found, "shop-app-1"), []);
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("Ask for a draft for shop-app"), "{why}");
}

/// Two systems of one technology fit the name of a container by its end alone,
/// and no tool works in it: they are not known to be one system.
#[test]
fn a_container_that_two_systems_of_one_technology_fit_by_its_end_gets_no_draft() {
    let mut other = app_takes_down("eu-shop-app-1");
    other.title = "shop-app drill".into();
    other.target.as_mut().unwrap().system = "shop-app".into();
    let (found, not) = offered(&[app_takes_down("eu-shop-app-1"), other]);
    assert_eq!(aimed_at(&found, "eu-shop-app-1"), []);
    for target in ["def:app without its database", "def:shop-app drill"] {
        let why = no_pause(&not, target);
        assert!(why.contains("not clear whose eu-shop-app-1 is"), "{why}");
    }
}

/// The drill of a database that pauses its replica.
#[test]
fn a_replica_is_not_the_database_and_never_joined_with_it() {
    let pause = in_container("tumult-containers", "pause-container", "db-replica", A);
    let look = step(
        "tumult-db-postgres",
        "query-scalar",
        &[("pg_host", "db"), ("question", "select-one")],
        P,
    );
    for probes in [vec![], vec![look]] {
        let drill = def(
            "replication drill",
            "db",
            "postgresql",
            vec![pause.clone()],
            probes,
        );
        let (found, not) = offered(&[drill]);
        assert_eq!(aimed_at(&found, "db-replica"), [], "{found:#?}");
        assert!(no_pause(&not, "def:replication drill").contains("db-replica"));
    }
}

/// The drill of `db` cuts its replica with a tool of the database first, and
/// looks at `db` after: the exact name says more than the tool.
#[test]
fn a_tool_that_works_in_a_replica_does_not_make_it_the_database() {
    for argument in ["pg_host", "container_id"] {
        let on = |function: &str, server: &str, kind| {
            let mut arguments = vec![(argument, server)];
            if function == "query-scalar" {
                arguments.push(("question", "select-one"));
            }
            step("tumult-db-postgres", function, &arguments, kind)
        };
        let drill = def(
            "replication drill",
            "db",
            "postgresql",
            vec![on("kill-connections", "db-replica", A)],
            vec![on("query-scalar", "db", P)],
        );
        let of_replica = def(
            "replica drill",
            "db-replica",
            "postgresql",
            vec![on("kill-connections", "db-replica", A)],
            vec![],
        );
        for defs in [vec![drill.clone()], vec![drill, of_replica]] {
            let (found, _) = offered(&defs);
            for (target, function) in aimed_at(&found, "db-replica") {
                assert_eq!(target, "def:replica drill", "{function}");
            }
            let own = aimed_at(&found, "db");
            assert!(
                own.iter()
                    .any(|(target, function)| target == "def:replication drill"
                        && function.ends_with("kill-connections")),
                "{found:#?}"
            );
        }
    }
}

/// A server with the exact name of another system is of that one, also when
/// a tool of the same technology works in it.
#[test]
fn a_server_is_of_the_system_that_has_its_name() {
    let defs = [
        database("report drill", "reports", "db"),
        database("db drill", "db", "db"),
    ];
    let (found, not) = offered(&defs);
    let aimed = aimed_at(&found, "db");
    assert_eq!(aimed.len(), 3, "{aimed:?}");
    assert!(aimed.iter().all(|(target, _)| target == "def:db drill"));
    let why = no_pause(&not, "def:report drill");
    assert!(why.contains("Ask for a draft for db"), "{why}");
}

/// Two replicas of one Compose service are one system, and the draft takes the
/// first. The same service of two projects is not.
#[test]
fn the_replicas_of_one_service_are_one_system() {
    let mut both = app_takes_down("shop-app-1");
    both.method.extend(app_takes_down("shop-app-2").method);
    let mut second = app_takes_down("shop-app-2");
    second.title = "app drill 2".into();
    for defs in [vec![both], vec![app_takes_down("shop-app-1"), second]] {
        let (found, not) = offered(&defs);
        let first = aimed_at(&found, "shop-app-1");
        assert_eq!(first.len(), 2, "{not:#?}");
    }
}

/// One host with two servers: the port, the database and the user of one step
/// say nothing of the other.
#[test]
fn a_draft_takes_every_connection_value_from_one_step() {
    let kill =
        |arguments: &[(&str, &str)]| step("tumult-db-postgres", "kill-connections", arguments, A);
    let look = |arguments: &[(&str, &str)]| step("tumult-db-postgres", "ready", arguments, P);
    let drill = |method, probe| def("drill", "orders", "postgresql", vec![method], vec![probe]);
    let of_kill = |experiment: Experiment| {
        let (found, not) = offered(&[experiment]);
        let kill = found
            .into_iter()
            .find(|c| c.function.ends_with("kill-connections"));
        let kill = kill.unwrap_or_else(|| panic!("{not:#?}"));
        let set = kill.fault.arguments.iter();
        set.map(|a| format!("{}={}", a.name, a.value))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let here = [("pg_host", "db.shop"), ("pg_database", "orders")];
    let there = [
        ("pg_host", "db.shop"),
        ("pg_port", "5433"),
        ("pg_database", "billing"),
        ("pg_user", "bill"),
    ];
    let own = "pg_database=orders pg_host=db.shop";
    assert_eq!(of_kill(drill(kill(&here), look(&there))), own);
    // The same server, and the default port in words: the step that says more.
    let same = [
        ("pg_host", "db.shop"),
        ("pg_port", "5432"),
        ("pg_database", "orders"),
        ("pg_user", "demo"),
    ];
    let more = "pg_database=orders pg_host=db.shop pg_port=5432 pg_user=demo";
    assert_eq!(of_kill(drill(kill(&here), look(&same))), more);
    // Another port with the same database is another server.
    let twin = [
        ("pg_host", "db.shop"),
        ("pg_port", "5433"),
        ("pg_database", "orders"),
        ("pg_user", "bill"),
    ];
    assert_eq!(of_kill(drill(kill(&here), look(&twin))), own);
    // Another database of the same server: its user is not the one of this.
    let other = [
        ("pg_host", "db.shop"),
        ("pg_database", "billing"),
        ("pg_user", "bill"),
    ];
    assert_eq!(of_kill(drill(kill(&here), look(&other))), own);
}

/// The targets of a lake with `defs`.
fn targets(defs: &[Experiment]) -> Vec<Target> {
    let dir = tempfile::tempdir().unwrap();
    let path = lake_of(dir.path(), defs);
    let store = tumult_lake::AnalyticsStore::open_read_only(&path).unwrap();
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    registered_targets(&store, &table, &plugins)
        .unwrap()
        .targets
}

/// A person put a load on the address of another system: no draft repeats it.
/// What a target knows beside its server stays when others tell of the server.
#[test]
fn the_load_of_a_target_goes_to_no_other_system() {
    let load = |system: &str, url: &str| {
        let kill = in_container("tumult-containers", "kill-container", system, A);
        let mut drill = def(system, system, "http", vec![kill], vec![]);
        drill.load = Some(tumult_core::types::LoadConfig {
            tool: tumult_core::types::LoadTool::Oha,
            script: url.into(),
            vus: Some(1),
            duration_s: Some(1.0),
            thresholds: HashMap::new(),
            profile: None,
            max_rps: None,
        });
        drill
    };
    // The script of k6 is a file, and no address.
    let mut by_a_file = load("web", "load/web.js");
    by_a_file.load.as_mut().unwrap().tool = tumult_core::types::LoadTool::K6;
    assert!(!targets(&[by_a_file])[0]
        .properties
        .contains_key(&Property::Url));

    let api = load("orders-api", "http://orders-api:8080/");
    let gateway = "http://gateway.lab/orders";
    let cache = step(
        "tumult-db-redis",
        "redis-ping",
        &[("redis_host", "gateway.lab")],
        P,
    );
    let looks_there = in_container("tumult-containers", "container-status", "gateway.lab", P);
    for (url, other, is_kept) in [
        ("http://orders-api:8080/", None, false),
        (gateway, None, true),
        // Another system works there, or only looks at it.
        (
            gateway,
            Some(def("edge", "edge", "redis", vec![cache], vec![])),
            false,
        ),
        (
            gateway,
            Some(def("edge", "edge", "redis", vec![looks_there], vec![])),
            true,
        ),
    ] {
        let mut defs = vec![load("web", url), api.clone()];
        defs.extend(other);
        let all = targets(&defs);
        let web = all.iter().find(|target| target.label == "web").unwrap();
        let address = web.properties.get(&Property::Url);
        assert_eq!(address.is_some(), is_kept, "{url}: {web:?}");
        assert_eq!(web.left_out.contains_key(&Property::Url), !is_kept, "{url}");
        let api = all
            .iter()
            .find(|target| target.label == "orders-api")
            .unwrap();
        assert!(api.properties.contains_key(&Property::Url), "its own");
    }
}

/// Steps of other definitions that disagree give nothing, also not the values
/// they agree on or that only one has.
#[test]
fn definitions_that_disagree_give_no_value_at_all() {
    let kill = |title: &str, more: &[(&str, &str)]| {
        let mut arguments = vec![("container_id", "orders-1")];
        arguments.extend(more);
        let kill = step("tumult-db-postgres", "kill-connections", &arguments, A);
        def(title, "orders", "postgresql", vec![kill], vec![])
    };
    let bare = kill("bare", &[]);
    let one = kill("one", &[("pg_user", "a"), ("pg_database", "orders")]);
    let two = kill("two", &[("pg_user", "b")]);
    let database = |defs: &[Experiment]| {
        let all = targets(defs);
        let bare = all.iter().find(|target| target.id == "def:bare").unwrap();
        bare.properties
            .get(&Property::Database)
            .map(|known| known.value.clone())
    };
    assert_eq!(
        database(&[bare.clone(), one.clone()]).as_deref(),
        Some("orders")
    );
    assert_eq!(database(&[bare, one, two]), None);
}

/// Another definition of the same server gives its whole set, or nothing.
#[test]
fn the_values_of_another_definition_come_as_one_set() {
    let kill = |title: &str, arguments: &[(&str, &str)]| {
        let kill = step("tumult-db-postgres", "kill-connections", arguments, A);
        def(title, "orders", "postgresql", vec![kill], vec![])
    };
    let bare = kill("bare", &[("pg_host", "db.shop"), ("pg_database", "orders")]);
    let whole = |port: &'static str, database: &'static str| {
        let arguments = [
            ("pg_host", "db.shop"),
            ("pg_port", port),
            ("pg_database", database),
            ("pg_user", "demo"),
        ];
        kill("whole", &arguments)
    };
    let user = |other: Experiment| {
        let (found, _) = offered(&[bare.clone(), other]);
        let of_it = |c: &&Candidate| c.target == "def:bare" && c.function.ends_with("connections");
        let kill = found.iter().find(of_it).unwrap();
        kill.fault.arguments.iter().any(|a| a.name == "pg_user")
    };
    assert!(user(whole("5432", "orders")));
    assert!(!user(whole("5433", "orders")), "another server");
    assert!(!user(whole("5432", "billing")), "another database");
}

/// A name that says nothing of the system is not enough: no other definition
/// has to be there for the application to be spared a wrong fault.
#[test]
fn a_container_that_nothing_ties_to_the_system_gets_no_draft() {
    let (found, not) = offered(&[app_takes_down("orders-db-1")]);
    assert_eq!(aimed_at(&found, "orders-db-1"), []);
    let why = no_pause(&not, "def:app without its database");
    assert!(why.contains("orders-db-1"), "{why}");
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

/// A step on this machine says nothing of the container beside it, also when it
/// comes first.
#[test]
fn a_step_on_this_machine_is_not_the_target_when_another_server_is_named() {
    let local = [("pg_host", "localhost"), ("pg_database", "local")];
    let kill = step("tumult-db-postgres", "kill-connections", &local, A);
    let look = in_container("tumult-db-postgres", "ready", "orders-db-1", P);
    let drill = def(
        "drill",
        "orders-db",
        "postgresql",
        vec![kill.clone()],
        vec![look],
    );
    let (found, _) = offered(&[drill]);
    assert_eq!(aimed_at(&found, "orders-db-1").len(), 3, "{found:#?}");
    assert_eq!(aimed_at(&found, "local"), []);

    let alone = def("drill", "orders-db", "postgresql", vec![kill], vec![]);
    let (found, not) = offered(&[alone]);
    assert_eq!(found, []);
    let said = format!("{not:?}");
    assert!(said.contains("the machine that runs Tumult"), "{said}");
}

/// Two systems on two ports of one host are two servers. A container answers on
/// every port, so a host with its name can be it.
#[test]
fn two_systems_on_two_ports_of_a_host_keep_their_own() {
    let on = |port: &str| {
        let arguments = [("pg_host", "db.shop"), ("pg_port", port)];
        step("tumult-db-postgres", "kill-connections", &arguments, A)
    };
    let cache = step(
        "tumult-db-redis",
        "simulate-hang",
        &[("redis_host", "db.shop")],
        A,
    );
    let orders = |port| {
        def(
            "orders drill",
            "orders",
            "postgresql",
            vec![on(port)],
            vec![],
        )
    };
    let sessions = def("sessions drill", "sessions", "redis", vec![cache], vec![]);
    // Each tool has a usual port of its own.
    for port in ["5433", "5432"] {
        let (found, _) = offered(&[orders(port), sessions.clone()]);
        let aimed = aimed_at(&found, "db.shop");
        for target in ["def:orders drill", "def:sessions drill"] {
            let has_one = aimed.iter().any(|(t, _)| t == target);
            assert!(has_one, "{port} {target}: {aimed:?}");
        }
    }

    let ping = in_container("tumult-db-redis", "redis-ping", "db.shop", P);
    let inside = def("sessions drill", "sessions", "redis", vec![ping], vec![]);
    let (found, not) = offered(&[orders("5433"), inside]);
    assert_eq!(aimed_at(&found, "db.shop"), [], "{found:#?}");
    assert!(no_pause(&not, "def:sessions drill").contains("not clear whose"));
}

/// A container and a host with one name are one server. A part of a name does
/// not join them.
#[test]
fn a_container_and_a_host_are_one_server_only_by_the_same_name() {
    let hang = |arguments: &[(&str, &str)]| step("tumult-db-redis", "simulate-hang", arguments, A);
    let pause = |container| in_container("tumult-containers", "pause-container", container, A);
    let drill = |steps| def("cache drill", "cache", "redis", steps, vec![]);
    let one = drill(vec![hang(&[("redis_host", "store")]), pause("store")]);
    let (found, _) = offered(&[one]);
    assert_eq!(aimed_at(&found, "store").len(), 4, "{found:#?}");

    // The usual port in words is no other one.
    let arguments = [("redis_host", "store"), ("redis_port", "6379")];
    let (found, _) = offered(&[drill(vec![hang(&arguments), pause("store")])]);
    assert_eq!(aimed_at(&found, "store").len(), 4, "{found:#?}");
    // One in a project of the same name is another server.
    let two = drill(vec![pause("cache"), pause("shop-cache-1")]);
    let (found, _) = offered(&[two]);
    assert_eq!(aimed_at(&found, "shop-cache-1"), []);
    let two = drill(vec![
        hang(&[("redis_host", "cache")]),
        pause("shop-cache-1"),
    ]);
    let why = no_pause(&offered(&[two]).1, "def:cache drill");
    assert!(why.contains("two servers"), "{why}");

    for (host, port) in [("cache.shop", "6379"), ("cache-1", "6380")] {
        let apart = drill(vec![
            hang(&[("redis_host", host), ("redis_port", port)]),
            pause("cache-1"),
        ]);
        let (found, not) = offered(&[apart]);
        let faults = aimed_at(&found, "cache-1");
        assert!(
            faults.iter().all(|(_, f)| !f.contains("container")),
            "{host}: {faults:?}"
        );
        let why = no_pause(&not, "def:cache drill");
        assert!(why.contains("two servers"), "{why}");
    }
    // The container has the name of the system and the address has not.
    let apart = drill(vec![hang(&[("redis_host", "10.0.0.7")]), pause("cache-1")]);
    let (found, not) = offered(&[apart]);
    assert_eq!(aimed_at(&found, "cache-1").len(), 2, "{found:#?}");
    assert_eq!(aimed_at(&found, "10.0.0.7"), []);
    let hang = not.iter().find(|n| n.function.ends_with("simulate-hang"));
    let why = hang
        .expect("a reason for the fault by address")
        .reason
        .to_string();
    assert!(why.contains("two servers, cache-1 and 10.0.0.7"), "{why}");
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
        assert_eq!(
            kill.summary.passes,
            "Its container must run again within 10 seconds."
        );
        let said = &kill.proves.hypothesis;
        assert_eq!(draft.description.as_ref(), Some(said));
        assert!(said.contains("The container of web runs again"), "{said}");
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
    // Its host is another one, whoever works there.
    let elsewhere = web_at("http://store.lab:8080/health");
    for defs in [vec![elsewhere.clone()], vec![elsewhere, sessions]] {
        assert_eq!(probe_of(&defs), "tumult-containers::container-status");
    }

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

/// The health of a system is what its steady state reads of itself: no check
/// of the method, which can wait for a failure, and none of another host.
#[test]
fn a_check_of_the_method_or_of_another_host_is_no_health() {
    let kill = || in_container("tumult-containers", "kill-container", "web", A);
    let own = || check("http://web.lab/health", &[]);
    let payments = || check("http://payments.lab/health", &[]);
    let judged_by = |method, probes| {
        let (found, _) = offered(&[def("web", "web", "http", method, probes)]);
        let kill = found
            .iter()
            .find(|c| c.function.ends_with("kill-container"));
        let kill = kill.unwrap();
        let url = kill.probe.arguments.iter().find(|a| a.name == "url");
        (
            kill.probe.function.clone(),
            url.map(|url| url.value.clone()),
        )
    };
    let state = || ("tumult-containers::container-status".to_string(), None);
    let health = |url: &str| ("tumult-http::check".to_string(), Some(url.to_string()));
    let fails = check("http://web.lab/health", &[("expect_status", 503.into())]);
    assert_eq!(judged_by(vec![kill(), fails], vec![]), state());
    assert_eq!(judged_by(vec![kill()], vec![payments()]), state());
    let both = vec![payments(), own()];
    assert_eq!(
        judged_by(vec![kill()], both),
        health("http://web.lab/health")
    );
    let by_container = check("http://web:8080/health", &[]);
    assert_eq!(
        judged_by(vec![kill()], vec![by_container]),
        health("http://web:8080/health")
    );
}

/// A check whose answer or address looks like a key is not copied. A short
/// password can not be told from a word, and the docs say so.
#[test]
fn a_check_that_looks_like_it_holds_a_key_is_not_copied() {
    const KEY: &str = "a8f5f167f44f4964e6c998dee827110c";
    for (url, more) in [
        (format!("http://web.lab/{KEY}/health"), vec![]),
        ("http://web.lab/health".into(), vec![("body_contains", KEY)]),
        (
            "http://web.lab/health".into(),
            vec![("body_regex", "token=abc")],
        ),
        (
            "http://web.lab/health".into(),
            vec![("json_pointer", "/db/password")],
        ),
        (
            "http://web.lab/health".into(),
            vec![("json_pointer", "/a"), ("json_equals", KEY)],
        ),
    ] {
        let more: Vec<_> = more.iter().map(|(n, v)| (*n, (*v).into())).collect();
        let (found, not) = offered(&[web(vec![check(&url, &more)])]);
        let kill = found
            .iter()
            .find(|c| c.function.ends_with("kill-container"));
        assert_eq!(
            kill.unwrap().probe.function,
            "tumult-containers::container-status"
        );
        let said = format!("{found:?}{not:?}");
        assert!(!said.contains(KEY) && !said.contains("abc"), "{said}");
    }
    let plain = check(
        "http://web.lab/api/v1/health-check-of-the-shop",
        &[("body_contains", "\"version\":\"3.1.2\"".into())],
    );
    let (found, _) = offered(&[web(vec![plain])]);
    assert!(found
        .iter()
        .any(|c| c.probe.function == "tumult-http::check"));
}
