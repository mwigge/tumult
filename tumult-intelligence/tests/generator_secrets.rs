//! A database with a password: a draft reuses the name of the secret that the
//! registered step gives, with the address of that same step, and never holds
//! a value. Each definition is a file that goes through the parser and a real
//! lake to the generator.

use std::collections::BTreeMap;
use std::path::PathBuf;

use tumult_core::engine::parse_experiment;
use tumult_core::types::{Experiment, Provider, SecretValue};
use tumult_intelligence::generator::{Candidate, Lake, Refusal};
use tumult_lake::{RegisteredDefinition, Store};

const SLOW: &str = "tumult-db-postgres::inject-latency";
const KILL: &str = "tumult-db-postgres::kill-connections";
/// A password that no answer may hold.
const WRITTEN_OUT: &str = "hunter2-written-out";

/// The secret `db.password`, read from the variable `name`.
fn variable(name: &str) -> String {
    format!("secrets:\n  db:\n    password:\n      type: env\n      key: {name}\n")
}

/// One step of `function` with the arguments `given`.
fn step(function: &str, given: &[(&str, &str)]) -> String {
    let (plugin, function) = function.split_once("::").unwrap();
    let given: Vec<String> = given
        .iter()
        .map(|(name, value)| format!("        {name}: \"{value}\"\n"))
        .collect();
    let given = given.concat();
    format!(
        "  - name: {function}\n    activity_type: action\n    provider:\n      type: script\n      \
         plugin: {plugin}\n      function: {function}\n      arguments:\n{given}"
    )
}

/// An experiment on the `technology` system `orders-db` in `environment`.
fn file(title: &str, environment: &str, technology: &str, block: &str, steps: &[String]) -> String {
    format!(
        "title: {title}\ntarget:\n  system: orders-db\n  technology: {technology}\n  environment: \
         {environment}\n{block}method[{}]:\n{}",
        steps.len(),
        steps.concat()
    )
}

/// The port of the tests: the usual one for a server that is a container too.
fn port_of(host: &str) -> &'static str {
    match host {
        "orders-db" => "5432",
        _ => "6432",
    }
}

/// A step on `PostgreSQL` at `host` with the password `password`.
fn login(host: &str, user: &str, password: &str) -> String {
    step(
        KILL,
        &[
            ("pg_host", host),
            ("pg_port", port_of(host)),
            ("pg_user", user),
            ("pg_database", "orders"),
            ("pg_password", password),
        ],
    )
}

/// A file with `block` and one login with `password`.
fn with_password(block: &str, password: &str) -> String {
    let login = login("orders-db.lab", "app", password);
    file("drill", "staging", "postgresql", block, &[login])
}

const REFERENCE: &str = "${secrets.db.password}";

struct Made {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Made {
    /// A lake that knows the experiment files `files`.
    fn new(files: &[String]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lake.duckdb");
        let store = Store::open(&path).unwrap();
        let writer = store.writer().unwrap();
        for (at, toon) in (1..).zip(files) {
            let hash = tumult_lake::definition_hash(toon);
            let definition = RegisteredDefinition {
                id: tumult_lake::definition_id(&hash),
                name: parse_experiment(toon).unwrap().title,
                definition_toon: toon.clone(),
                content_hash: hash,
                registered_at_ns: at,
                registered_by: None,
            };
            writer.register_definition(&definition).unwrap();
        }
        drop((writer, store));
        Self { _dir: dir, path }
    }

    fn lake(&self, envs: &[&str]) -> Lake {
        let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
        Lake::read(&self.path, &envs).unwrap()
    }

    /// The draft of `function` for the definition `title`, or why there is
    /// none.
    fn draft(&self, title: &str, function: &str) -> Result<Candidate, Refusal> {
        let lake = self.lake(&["staging"]);
        let found = lake.suggest(50);
        let target = format!("def:{title}");
        let is_it = |on: &str, by: &str| on == target && by == function;
        let all = format!("{found:?}");
        assert!(!all.contains(WRITTEN_OUT), "{all}");
        let offered = found.candidates.into_iter();
        if let Some(one) = offered.into_iter().find(|c| is_it(&c.target, &c.function)) {
            assert_eq!(
                lake.draft(&one.id, &BTreeMap::new()).unwrap().draft,
                one.draft
            );
            return Ok(one);
        }
        let mut not = found.not_offered.into_iter();
        Err(not
            .find(|n| is_it(&n.target, &n.function))
            .expect(&all)
            .reason)
    }
}

/// The arguments of each step of `experiment` that logs in.
fn logins(experiment: &Experiment) -> Vec<BTreeMap<String, String>> {
    let probes = experiment.steady_state_hypothesis.iter();
    let probes = probes.flat_map(|hypothesis| &hypothesis.probes);
    let guards = experiment.guards.iter().map(|guard| &guard.probe);
    let steps = experiment.method.iter().chain(probes).chain(guards);
    steps
        .map(|step| match &step.provider {
            Provider::Script { arguments, .. } => arguments
                .iter()
                .map(|(name, value)| {
                    let text = value.as_str().map(str::to_string);
                    (name.clone(), text.unwrap_or_else(|| value.to_string()))
                })
                .collect(),
            other => panic!("no login: {other:?}"),
        })
        .collect()
}

/// Each step of the draft of `candidate` logs in at `host` as `user` with the
/// reference, and the draft declares it as `source` and nothing else.
fn assert_goes_to(candidate: &Candidate, host: &str, user: &str, source: &SecretValue) {
    let experiment = parse_experiment(&candidate.draft).unwrap();
    let steps = logins(&experiment);
    assert_eq!(steps.len(), 3, "the fault, the check and the guard");
    for step in steps {
        for (name, value) in [
            ("pg_host", host),
            ("pg_port", port_of(host)),
            ("pg_user", user),
            ("pg_database", "orders"),
            ("pg_password", REFERENCE),
        ] {
            assert_eq!(step[name], value, "{name}: {}", candidate.draft);
        }
    }
    let declared: Vec<_> = experiment
        .secrets
        .iter()
        .flat_map(|(group, all)| all.iter().map(move |(name, from)| (group, name, from)))
        .collect();
    assert_eq!(declared, [(&"db".into(), &"password".into(), source)]);
    assert!(experiment.configuration.is_empty());
}

fn env(key: &str) -> SecretValue {
    SecretValue::Env { key: key.into() }
}

#[test]
fn a_password_from_a_declared_variable_goes_into_the_draft_by_its_name() {
    let made = Made::new(&[with_password(&variable("ORDERS_DB_PASSWORD"), REFERENCE)]);

    let draft = made.draft("drill", SLOW).unwrap();

    assert_goes_to(&draft, "orders-db.lab", "app", &env("ORDERS_DB_PASSWORD"));
    let needs = draft.on_a_service.as_deref().unwrap_or_default();
    assert!(
        needs.contains("tumult tools allow-env ORDERS_DB_PASSWORD"),
        "{needs}"
    );
    let password = draft.arguments().iter().find(|a| a.name == "pg_password");
    assert_eq!(
        password.unwrap().source,
        "the registered definition drill",
        "the page says where it comes from"
    );
}

#[test]
fn a_password_from_a_declared_file_goes_into_the_draft_by_its_path() {
    let path = "/run/secrets/orders/password";
    let block = format!("secrets:\n  db:\n    password:\n      type: file\n      path: {path}\n");
    let made = Made::new(&[with_password(&block, REFERENCE)]);

    let draft = made.draft("drill", SLOW).unwrap();

    let source = SecretValue::File { path: path.into() };
    assert_goes_to(&draft, "orders-db.lab", "app", &source);
}

/// Only the secret that a step of the draft uses is in its block.
#[test]
fn a_draft_declares_no_other_secret_of_the_experiment() {
    let block = "secrets:\n  db:\n    admin:\n      type: env\n      key: ADMIN_PASSWORD\n    \
                 password:\n      type: env\n      key: ORDERS_DB_PASSWORD\n  api:\n    token:\n      \
                 type: env\n      key: API_TOKEN\n";
    let made = Made::new(&[with_password(block, REFERENCE)]);

    let draft = made.draft("drill", SLOW).unwrap();

    assert_goes_to(&draft, "orders-db.lab", "app", &env("ORDERS_DB_PASSWORD"));
}

#[test]
fn a_password_that_is_written_out_gets_no_draft_and_the_reason_says_how_to_move_it() {
    let made = Made::new(&[with_password("", WRITTEN_OUT)]);

    let refused = made.draft("drill", SLOW).unwrap_err();

    assert_eq!(
        refused.why,
        "it needs pg_password, which a step of its experiment has written out, and Tumult does not \
         copy a password"
    );
    assert_eq!(
        refused.what_to_do,
        "Move it to a variable. Name the variable in the block secrets of the experiment, write \
         ${secrets.<group>.<name>} in the step, and register it again. \
         https://tumult.rs/guides/variables-and-secrets.html shows how"
    );
}

/// Only the whole reference to a declared entry counts.
#[test]
fn a_password_in_any_other_form_gets_no_draft() {
    let declared = variable("ORDERS_DB_PASSWORD");
    let config = "configuration:\n  password:\n    type: env\n    key: ORDERS_DB_PASSWORD\n";
    let inline =
        format!("configuration:\n  password:\n    type: inline\n    value: {WRITTEN_OUT}\n");
    for (block, password) in [
        (declared.as_str(), "x${secrets.db.password}"),
        (&declared, "${secrets.db.password}x"),
        (&declared, "${secrets.db.password}${secrets.db.password}"),
        (&declared, " ${secrets.db.password}"),
        (&declared, "$${secrets.db.password}"),
        (&declared, "${secrets.db.other}"),
        (&declared, "${secrets.other.password}"),
        (&declared, "${secrets.db}"),
        (&declared, "${secrets.db.password.more}"),
        (&declared, "${password}"),
        ("", REFERENCE),
        (config, "${config.password}"),
        (&inline, "${config.password}"),
    ] {
        let made = Made::new(&[with_password(block, password)]);

        let refused = made.draft("drill", SLOW).expect_err(password);

        assert_eq!(
            refused.why,
            "it needs pg_password, which a step of its experiment does not take from a declared \
             secret alone",
            "{password}"
        );
        assert!(
            refused
                .what_to_do
                .starts_with("Write ${secrets.<group>.<name>} alone in the step"),
            "{refused}"
        );
    }
}

/// A name that a page would show otherwise than it is, or that a run would
/// fill in, goes into no draft.
#[test]
fn a_name_that_hides_something_gets_no_draft() {
    let long = "A".repeat(200);
    let file = |path: &str| {
        format!("secrets:\n  db:\n    password:\n      type: file\n      path: \"{path}\"\n")
    };
    for block in [
        variable("\"${secrets.db.password}\""),
        variable("\"A\u{202e}B\""),
        variable("\"A; B\""),
        variable("A-B"),
        file("/run/${secrets.db.password}"),
        file("/run/a\u{202e}b"),
        file(&format!("/run/{long}")),
    ] {
        let made = Made::new(&[with_password(&block, REFERENCE)]);

        let refused = made.draft("drill", SLOW).expect_err(&block);

        assert!(
            refused
                .why
                .contains("does not take from a declared secret alone"),
            "{refused}"
        );
    }
}

/// Each definition has its own server, user and secret. Both have the same
/// name for the secret and for the system.
#[test]
fn the_secret_of_one_definition_never_goes_to_the_server_of_another() {
    let on = |title: &str, host: &str, user: &str, name: &str| {
        let steps = [login(host, user, REFERENCE)];
        file(title, "staging", "postgresql", &variable(name), &steps)
    };
    let made = Made::new(&[
        on("east", "east.lab", "ann", "EAST_PASSWORD"),
        on("west", "west.lab", "bob", "WEST_PASSWORD"),
    ]);

    for function in [SLOW, KILL] {
        let east = made.draft("east", function).unwrap();
        assert_goes_to(&east, "east.lab", "ann", &env("EAST_PASSWORD"));
        assert!(!east.draft.contains("WEST") && !east.draft.contains("west"));
        let west = made.draft("west", function).unwrap();
        assert_goes_to(&west, "west.lab", "bob", &env("WEST_PASSWORD"));
    }
}

/// Two definitions of one server: the one that gives the secret keeps to its
/// own step, and the other does not borrow it.
#[test]
fn a_definition_does_not_borrow_the_secret_of_another_one_of_the_same_server() {
    let host = ("pg_host", "orders-db");
    let whole = login("orders-db", "app", REFERENCE);
    let owner = file(
        "owner",
        "staging",
        "postgresql",
        &variable("OWNER_PASSWORD"),
        &[whole],
    );
    let inside = step(
        KILL,
        &[("container_id", "orders-db"), ("pg_database", "orders")],
    );
    let guest = file("guest", "staging", "postgresql", "", &[inside]);
    let made = Made::new(&[owner.clone(), guest]);

    let refused = made.draft("guest", SLOW).unwrap_err();
    assert_eq!(
        refused.why,
        "it needs pg_password, and the step that gives the address does not give it"
    );
    assert!(!refused.to_string().contains("OWNER_PASSWORD"), "{refused}");
    let own = made.draft("owner", SLOW).unwrap();
    assert_goes_to(&own, "orders-db", "app", &env("OWNER_PASSWORD"));

    // A definition with no database does not take the one of another either.
    let bare = step(
        KILL,
        &[
            host,
            ("all", "true"),
            ("pg_port", "5432"),
            ("pg_password", REFERENCE),
        ],
    );
    let bare = file(
        "bare",
        "staging",
        "postgresql",
        &variable("BARE_PASSWORD"),
        &[bare],
    );
    let made = Made::new(&[owner, bare]);
    let refused = made.draft("bare", SLOW).unwrap_err();
    assert!(refused.why.contains("pg_database"), "{refused}");
}

/// Two steps of one definition on two servers, each with its own secret.
#[test]
fn the_secret_of_one_step_never_goes_to_the_server_of_another_step() {
    let block = "secrets:\n  db:\n    password:\n      type: env\n      key: OWN_PASSWORD\n    \
                 other:\n      type: env\n      key: OTHER_PASSWORD\n";
    let own = login("orders-db.lab", "app", REFERENCE);
    let other = login("elsewhere.lab", "root", "${secrets.db.other}");
    for steps in [[own.clone(), other.clone()], [other, own]] {
        let made = Made::new(&[file("drill", "staging", "postgresql", block, &steps)]);

        let draft = made.draft("drill", SLOW).unwrap();

        assert_goes_to(&draft, "orders-db.lab", "app", &env("OWN_PASSWORD"));
    }
}

/// A step with no address reaches the machine that runs Tumult, and one with
/// an address from the configuration a server that is not known.
#[test]
fn a_secret_whose_step_has_no_usable_address_gets_no_draft() {
    let block = format!(
        "configuration:\n  host:\n    type: env\n    key: DB_HOST\n{}",
        variable("ORDERS_DB_PASSWORD")
    );
    let nowhere = step(
        KILL,
        &[("pg_database", "orders"), ("pg_password", REFERENCE)],
    );
    let here = login("localhost", "app", REFERENCE);
    let made = Made::new(&[
        file("nowhere", "staging", "postgresql", &block, &[nowhere]),
        file("here", "staging", "postgresql", &block, &[here]),
    ]);
    for title in ["nowhere", "here"] {
        for function in [SLOW, KILL] {
            assert!(made.draft(title, function).is_err(), "{title} {function}");
        }
    }

    let filled = login("${config.host}", "app", REFERENCE);
    let made = Made::new(&[file("drill", "staging", "postgresql", &block, &[filled])]);
    let found = made.lake(&["staging"]).suggest(50);
    assert_eq!(found.candidates, []);
}

/// A step inside the container needs no password there, and the fault that
/// comes from outside takes that of the step from outside.
#[test]
fn a_step_in_the_container_beside_one_from_outside_sends_the_secret_from_outside_only() {
    let inside = [
        ("container_id", "orders-db"),
        ("pg_user", "app"),
        ("pg_database", "orders"),
    ];
    let outside = login("orders-db", "app", REFERENCE);
    let block = variable("ORDERS_DB_PASSWORD");
    for steps in [
        [step(KILL, &inside), outside.clone()],
        [outside, step(KILL, &inside)],
    ] {
        let made = Made::new(&[file("drill", "staging", "postgresql", &block, &steps)]);

        let slow = made.draft("drill", SLOW).unwrap();
        assert_goes_to(&slow, "orders-db", "app", &env("ORDERS_DB_PASSWORD"));

        let kill = made.draft("drill", KILL).unwrap();
        let experiment = parse_experiment(&kill.draft).unwrap();
        for step in logins(&experiment) {
            assert_eq!(step["container_id"], "orders-db", "{}", kill.draft);
            assert!(!step.contains_key("pg_password"), "{}", kill.draft);
        }
        assert!(experiment.secrets.is_empty(), "{}", kill.draft);
    }
}

/// A look at whether the server listens gives no password, as it does not log
/// in. The step that logs in says what the server asks for.
#[test]
fn a_step_that_logs_in_says_more_than_one_that_only_looks() {
    let ready = step(
        "tumult-db-postgres::ready",
        &[
            ("pg_host", "orders-db.lab"),
            ("pg_port", "6432"),
            ("pg_user", "app"),
            ("pg_database", "orders"),
        ],
    );
    let steps = [ready, login("orders-db.lab", "app", REFERENCE)];
    let block = variable("ORDERS_DB_PASSWORD");
    let made = Made::new(&[file("drill", "staging", "postgresql", &block, &steps)]);

    let draft = made.draft("drill", SLOW).unwrap();

    assert_goes_to(&draft, "orders-db.lab", "app", &env("ORDERS_DB_PASSWORD"));
}

/// A step that names two servers does not say which one the secret is for.
#[test]
fn a_secret_of_a_step_that_names_two_servers_gets_no_draft() {
    let both = step(
        KILL,
        &[
            ("container_id", "orders-db"),
            ("pg_host", "elsewhere.lab"),
            ("pg_database", "orders"),
            ("pg_password", REFERENCE),
        ],
    );
    let block = variable("ORDERS_DB_PASSWORD");
    let made = Made::new(&[file("drill", "staging", "postgresql", &block, &[both])]);

    for function in [SLOW, KILL] {
        if let Ok(draft) = made.draft("drill", function) {
            assert!(!draft.draft.contains("secrets"), "{}", draft.draft);
        }
    }
}

#[test]
fn mysql_and_redis_get_it_by_the_same_code() {
    for (technology, prefix, secret, function) in [
        (
            "mysql",
            "mysql",
            "mysql_password",
            "tumult-db-mysql::kill-connections",
        ),
        (
            "redis",
            "redis",
            "redis_auth",
            "tumult-db-redis::simulate-hang",
        ),
    ] {
        let host = format!("{prefix}_host");
        let mut given = vec![(host.as_str(), "orders-db.lab"), (secret, REFERENCE)];
        if technology == "mysql" {
            given.push(("mysql_database", "orders"));
        }
        let steps = [step(function, &given)];
        let block = variable("STORE_PASSWORD");
        let made = Made::new(&[file("drill", "staging", technology, &block, &steps)]);

        let draft = made.draft("drill", function).unwrap();

        let experiment = parse_experiment(&draft.draft).unwrap();
        for step in logins(&experiment) {
            assert_eq!(step[&host], "orders-db.lab", "{}", draft.draft);
            assert_eq!(step[secret], REFERENCE, "{}", draft.draft);
        }
        assert_eq!(experiment.secrets["db"]["password"], env("STORE_PASSWORD"));
    }
}

/// The demo registers this file at its start, so an alert that its database is
/// slow has a test from the first minute.
#[test]
fn the_database_of_the_demo_gets_a_test_from_the_experiment_that_the_demo_registers() {
    let toon = include_str!("../../demo/experiments/demo-postgres.toon").to_string();
    let title = parse_experiment(&toon).unwrap().title;
    let made = Made::new(&[toon]);
    let found = made.lake(&["demo"]).suggest(50);

    let target = format!("def:{title}");
    let of_it = |c: &&Candidate| c.target == target && c.function == SLOW;
    let slow = found.candidates.iter().find(of_it).expect("a test");

    let experiment = parse_experiment(&slow.draft).unwrap();
    for step in logins(&experiment) {
        assert_eq!(step["pg_host"], "demo-postgres");
        assert_eq!(step["pg_user"], "demo");
        assert_eq!(step["pg_password"], "${secrets.orders_db.password}");
    }
    let source = &experiment.secrets["orders_db"]["password"];
    assert_eq!(source, &env("DEMO_POSTGRES_PASSWORD"));
}

/// The name of a variable is told only to one who sees the environment of its
/// definition.
#[test]
fn a_caller_learns_no_name_of_another_environment() {
    let on = |title: &str, environment: &str, name: &str| {
        let steps = [login("orders-db.lab", "app", REFERENCE)];
        file(title, environment, "postgresql", &variable(name), &steps)
    };
    let made = Made::new(&[
        on("drill", "staging", "STAGING_PASSWORD"),
        on("prod drill", "prod", "PROD_PASSWORD"),
    ]);

    let told = format!("{:?}", made.lake(&["staging"]).suggest(50));

    assert!(told.contains("STAGING_PASSWORD"), "{told}");
    assert!(!told.contains("PROD_PASSWORD"), "{told}");
    let all = made.lake(&[]).suggest(50);
    for one in all.candidates {
        let name = match one.environment.value.as_str() {
            "prod" => "PROD_PASSWORD",
            _ => "STAGING_PASSWORD",
        };
        assert!(one.draft.contains(name), "{one:?}");
    }
}
