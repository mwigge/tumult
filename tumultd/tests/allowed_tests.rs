//! An admin allows a test over the API, on a real `tumultd serve`: who may,
//! what it changes, and that an admin gains nothing by doing it alone.

#![cfg(unix)]

mod daemon;

use std::path::Path;

use daemon::{add_user, scope_user, write_policy, Daemon};
use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;

/// One fault with its undo: tier T1 once an admin allows it in a test place.
const FAULT: &str = "
title: one fault with an undo
method[1]:
  - name: wait
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 1
rollbacks[1]:
  - name: undo
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: done
";

/// A fault that stays until something undoes it, and nothing does. It slows a
/// port of this machine that nobody uses.
const STAYS: &str = "
title: one fault with no undo
method[1]:
  - name: slow
    activity_type: action
    provider:
      type: native
      plugin: tumult-net
      function: inject_latency
      arguments:
        listen: \"127.0.0.1:1\"
        upstream: \"127.0.0.1:1\"
        delay_ms: 1
";

/// The head of [`FAULT`] with what the daemon wants of a fault that an agent
/// asks for.
const WHOLE: &str = "title: a whole fault with an undo
blast_radius: this host waits a second
target:
  system: shop
  environment: dev
guards[1]:
  - name: still-there
    min_breaches: 2
    probe:
      name: look
      activity_type: probe
      provider:
        type: native
        plugin: tumult-hold
        function: noop
        arguments:
          text: done
      tolerance:
        type: regex
        pattern: \".*\"
";

/// The same step, called a probe: a plan that only measures, so tier T0 for
/// a line that the operator wrote.
const PROBE: &str = "
title: a step that says it only measures
method[1]:
  - name: wait
    activity_type: probe
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 1
";

const FILE: &str = "lake.execution-bindings.json";
const DEV: (&str, &str) = ("TUMULT_ENVIRONMENT", "dev");

/// A daemon with the admin root.
struct Place {
    dir: tempfile::TempDir,
    daemon: Daemon,
    root: String,
}

impl Place {
    /// A daemon with `settings` and the users that `users` makes.
    async fn with<T>(settings: &[(&str, &str)], users: impl FnOnce(&Path) -> T) -> (Self, T) {
        let dir = tempfile::tempdir().expect("a folder");
        let root = add_user(dir.path(), "root", "admin");
        let made = users(dir.path());
        let mut daemon = Daemon::spawn_with(dir.path(), settings);
        daemon.serves(dir.path()).await;
        (Self { dir, daemon, root }, made)
    }

    /// A daemon with no user: whoever asks is its one admin.
    async fn without_sign_in(settings: &[(&str, &str)]) -> (Self, ()) {
        let dir = tempfile::tempdir().expect("a folder");
        let mut daemon = Daemon::spawn_with(dir.path(), settings);
        daemon.serves(dir.path()).await;
        let root = String::new();
        (Self { dir, daemon, root }, ())
    }

    /// The first step of `campaign`, once the supervisor made it.
    async fn first_step(&self, campaign: &Value) -> Value {
        let id = campaign["run_id"].as_str().expect("a campaign");
        let path = format!("/api/runs?gameday_id={id}");
        let deadline = std::time::Instant::now() + daemon::WITHIN;
        loop {
            let steps = self.daemon.get(&path, &self.root).await;
            if let Some(step) = steps["runs"].as_array().and_then(|runs| runs.first()) {
                return step.clone();
            }
            assert!(std::time::Instant::now() < deadline, "no step: {steps}");
            // sleep: poll interval of a bounded wait for the supervisor.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    async fn register(&self, toon: &str) -> String {
        let plan = json!({ "toon": toon });
        let (status, made) = self
            .daemon
            .post("/api/runs/validate", &self.root, &plan)
            .await;
        assert_eq!(status, 200, "{made}");
        assert_eq!(made["valid"], true, "{made}");
        made["registry_id"].as_str().expect("an id").to_string()
    }

    /// Allow the test `id` in `env`, as root does with one click.
    async fn allow(&self, id: &str, env: &str) -> Value {
        let ask = json!({"registry_id": id, "env": env});
        let (status, made) = self.daemon.post("/api/bindings", &self.root, &ask).await;
        assert_eq!(status, 201, "{made}");
        made["binding"].clone()
    }

    async fn dry_run(&self, token: &str, id: &str, env: &str) -> Value {
        let ask = json!({"registry_id": id, "env": env});
        let (status, seen) = self.daemon.post("/api/runs/dry-run", token, &ask).await;
        assert_eq!(status, 200, "{seen}");
        seen
    }

    async fn ask(&self, token: &str, id: &str, env: &str) -> (u16, Value) {
        let ask = json!({"registry_id": id, "env": env});
        self.daemon.post("/api/runs", token, &ask).await
    }

    async fn approve(&self, token: &str, run: &Value) -> (u16, Value) {
        let id = run["run_id"].as_str().expect("a run id");
        let detail = self.daemon.get(&format!("/api/runs/{id}"), token).await;
        let read = &detail["approval"]["request"];
        let shown = json!({"pin": read["pin_hash"], "binding": read["binding"]});
        let path = format!("/api/runs/{id}/approve");
        self.daemon.post(&path, token, &shown).await
    }

    fn file(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(FILE)).ok()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("tumultd.log")).expect("the log")
    }
}

/// The attack: an admin allows a test alone, under a name that no operator
/// said is not production, or in production, then runs it. Before and after
/// the click the run waits for another admin.
#[tokio::test(flavor = "multi_thread")]
async fn an_admin_who_allows_a_test_alone_gains_nothing_where_nobody_said_it_is_a_test_place() {
    let live = ("TUMULT_ENVIRONMENT", "live");
    let listed = ("TUMULT_PRODUCTION_ENVIRONMENTS", "customer-a");
    for (settings, env) in [
        (&[][..], "dev"),
        (&[], "lab"),
        (&[], "customer-a"),
        (&[], "prod"),
        (&[live], "dev"),
        (&[DEV], "prod"),
        (&[DEV, listed], "customer-a"),
    ] {
        let users = |dir: &Path| {
            (
                add_user(dir, "ruth", "admin"),
                add_user(dir, "anna", "approver"),
            )
        };
        let (place, (ruth, anna)) = Place::with(settings, users).await;
        for toon in [FAULT, PROBE] {
            let told = format!("{settings:?} {env}");
            let id = place.register(toon).await;
            let before = place.dry_run(&place.root, &id, env).await;
            // The page promises nothing that the click does not give.
            let promised = &before["execution_context"]["binding"];
            assert_eq!(promised["tier"], "T3", "{told}: {before}");
            assert_eq!(promised["approver_role"], "admin", "{told}: {before}");
            assert!(
                promised["needs_another_person"].is_string(),
                "{told}: {before}"
            );
            // It allows the test under another name too, and where it runs.
            place.allow(&id, "test").await;
            place.allow(&id, env).await;

            let after = place.dry_run(&place.root, &id, env).await;
            assert_eq!(after["execution_context"]["binding"]["allowed_here"], true);
            assert_eq!(after["tier"], "T3", "{told}: {after}");
            assert_eq!(after["needs_approval"], true, "{told}: {after}");
            let (status, run) = place.ask(&place.root, &id, env).await;
            assert_eq!(status, 202, "{told}: {run}");
            assert_eq!(run["state"], "pending_approval", "{told}: {run}");
            for token in [&place.root, &anna] {
                let (status, body) = place.approve(token, &run).await;
                assert_eq!(status, 403, "{told}: {body}");
            }
            let (status, body) = place.approve(&ruth, &run).await;
            assert_eq!(status, 200, "{told}: {body}");
        }
    }
}

/// Outside production, as the operator says, an allowed test starts with no
/// approval, and its run says who allowed it.
#[tokio::test(flavor = "multi_thread")]
async fn in_a_test_place_an_allowed_test_starts_alone_and_its_run_says_why() {
    let users = |dir: &Path| {
        let sam = add_user(dir, "sam", "operator");
        scope_user(dir, "sam", "staging");
        sam
    };
    let (place, sam) = Place::with(&[DEV], users).await;
    for (toon, tier) in [(FAULT, "T2"), (PROBE, "T0")] {
        let id = place.register(toon).await;
        // Sam may act in one environment only, so nothing unbound starts.
        let (status, said) = place.ask(&sam, &id, "staging").await;
        assert_eq!(status, 403, "{said}");
        let said = said["error"].as_str().expect("words");
        assert!(said.contains("Ask an admin"), "{said}");
        let seen = place.dry_run(&sam, &id, "staging").await;
        let offered = &seen["execution_context"]["binding"];
        assert_eq!(offered["you_may_change"], false, "{seen}");

        let seen = place.dry_run(&place.root, &id, "staging").await;
        assert_eq!(seen["tier"], "T3", "{seen}");
        assert_eq!(seen["needs_approval"], true, "{seen}");
        let offered = &seen["execution_context"]["binding"];
        assert_eq!(offered["you_may_change"], true, "{seen}");
        assert_eq!(offered["allowed_here"], false, "{seen}");
        assert_eq!(offered["tier"], tier, "{seen}");
        assert_eq!(offered["needs_approval"], false, "{seen}");
        assert_eq!(offered["approver_role"], Value::Null, "{seen}");
        assert_eq!(offered["how_to_start_alone"], Value::Null, "{seen}");
        place.allow(&id, "staging").await;

        let seen = place.dry_run(&sam, &id, "staging").await;
        assert_eq!(seen["tier"], tier, "{seen}");
        assert_eq!(seen["needs_approval"], false, "{seen}");
        assert_eq!(seen["approver_role"], Value::Null, "{seen}");
        let (status, run) = place.ask(&sam, &id, "staging").await;
        assert_eq!(status, 202, "{run}");
        assert_eq!(run["state"], "queued", "{run}");
        let run_id = run["run_id"].as_str().expect("a run id");
        let done = place.daemon.settled(&place.root, run_id).await;
        assert_eq!(done["run"]["state"], "passed", "{done}");
        assert_eq!(done["run"]["approved_by"], Value::Null, "{done}");
        assert_eq!(done["run"]["requested_by"], "sam", "{done}");
        let note = done["approval"]["note"].as_str().expect("a reason");
        let why = "root allowed this test in staging, on 20";
        assert!(
            note.starts_with(&format!("started without an approval: {why}")),
            "{note}"
        );
        let event = done["audit"]
            .as_array()
            .expect("a trail")
            .iter()
            .find(|event| event["event"] == "allowed_test");
        let event = event.expect("the reason is in the trail");
        assert!(event["detail"].as_str().expect("it").starts_with(why));
        // Another environment is another place: nobody allowed it there, so
        // it is asked for as any test that nobody allowed.
        let (status, run) = place.ask(&place.root, &id, "dev").await;
        assert_eq!(status, 202, "{run}");
        assert_eq!(run["state"], "pending_approval", "{run}");
        assert_eq!(run["tier"], "T3", "{run}");
    }
}

/// The first tests that a new user meets, from the files as they ship: the
/// starter of `tumult init` and a step of the `GameDay` of the demo.
#[tokio::test(flavor = "multi_thread")]
async fn the_starter_and_a_step_of_the_demo_gameday_start_alone_once_they_are_allowed() {
    // The policy of the demo lists what may stand in for its worker.
    let policy = |dir: &Path| {
        let listed = ["freeze-worker", "start-worker"];
        let listed = listed.map(|name| format!("tumult-rehearsal/{name}"));
        let file = PolicyFile {
            service_functions: listed.to_vec(),
            ..PolicyFile::default()
        };
        write_policy(dir, &file);
    };
    let (place, ()) = Place::with(&[("TUMULT_ENVIRONMENT", "demo")], policy).await;
    // The step of the demo brings its worker back with start-worker, which
    // needs `setsid`: macOS does not have it, and Tumult refuses the test there.
    let runs_here = |toon: &str| cfg!(target_os = "linux") || !toon.contains("start-worker");
    let tests = [
        (
            include_str!("../../tumult-authoring/src/templates/starter.toon"),
            "dev",
        ),
        (
            include_str!("../../demo/kronika/experiments/api-worker-freeze.toon"),
            "demo",
        ),
    ];
    for (toon, env) in tests.into_iter().filter(|(toon, _)| runs_here(toon)) {
        let id = place.register(toon).await;
        place.allow(&id, env).await;
        let (status, run) = place.ask(&place.root, &id, env).await;
        assert_eq!(status, 202, "{run}");
        assert_eq!(run["state"], "queued", "{run}");
        let run_id = run["run_id"].as_str().expect("a run id");
        let done = place.daemon.settled(&place.root, run_id).await;
        assert_eq!(done["run"]["state"], "passed", "{done}");
        let note = done["approval"]["note"].as_str().expect("a reason");
        assert!(
            note.starts_with("started without an approval: root"),
            "{note}"
        );
    }
}

/// A server of 3.1.1 with a bindings file and no `TUMULT_ENVIRONMENT`: its
/// line lowers the tier as before, and removes no approval.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_of_the_operator_starts_no_fault_alone_on_a_server_that_nobody_named() {
    let users = |dir: &Path| add_user(dir, "anna", "approver");
    let (place, anna) = Place::with(&[], users).await;
    let id = place.register(FAULT).await;
    let seen = place.dry_run(&place.root, &id, "dev").await;
    let line = json!([{"sha256": seen["binding_hash"], "env": "dev", "target": null}]);
    std::fs::write(place.dir.path().join(FILE), line.to_string()).expect("the file");
    let seen = place.dry_run(&place.root, &id, "dev").await;
    assert_eq!(seen["tier"], "T1", "{seen}");
    assert_eq!(seen["needs_approval"], true, "{seen}");
    let how = &seen["execution_context"]["binding"]["how_to_start_alone"];
    let how = how.as_str().expect("the one setting");
    assert!(how.contains("TUMULT_ENVIRONMENT=dev"), "{how}");
    let (_, run) = place.ask(&place.root, &id, "dev").await;
    assert_eq!(run["state"], "pending_approval", "{run}");
    let (status, said) = place.approve(&anna, &run).await;
    assert_eq!(status, 200, "{said}");
}

/// A fault that stays, or an environment that is production, waits as before.
#[tokio::test(flavor = "multi_thread")]
async fn a_fault_that_can_not_be_undone_waits_for_an_admin_also_when_it_is_allowed() {
    // The operator lists the function: a service runs it only then.
    let listed = |dir: &Path| {
        let policy = PolicyFile {
            service_functions: vec!["tumult-net/inject_latency".into()],
            targets: vec!["127.0.0.1:1".into()],
            ..PolicyFile::default()
        };
        write_policy(dir, &policy);
    };
    let (place, ()) = Place::with(&[DEV], listed).await;
    let id = place.register(STAYS).await;
    place.allow(&id, "dev").await;
    let (status, run) = place.ask(&place.root, &id, "dev").await;
    assert_eq!(status, 202, "{run}");
    assert_eq!(run["state"], "pending_approval", "{run}");
    assert_eq!(run["tier"], "T3", "{run}");
    // Outside production the admin may be the one who asked.
    let (status, said) = place.approve(&place.root, &run).await;
    assert_eq!(status, 200, "{said}");
}

/// The run waits in the queue, and its admin takes the test back: the run
/// does not start. Allowed once more by someone else, it does not either.
#[tokio::test(flavor = "multi_thread")]
async fn a_queued_run_does_not_start_when_its_test_is_not_allowed_any_more() {
    for sign_in in [true, false] {
        let settings = [DEV, ("TUMULTD_RUN_CONCURRENCY", "1")];
        let (place, ()) = if sign_in {
            Place::with(&settings, |_| ()).await
        } else {
            Place::without_sign_in(&settings).await
        };
        let long = place
            .register(&FAULT.replace("seconds: 1", "seconds: 4"))
            .await;
        let id = place.register(FAULT).await;
        place.allow(&long, "dev").await;
        let made = place.allow(&id, "dev").await;
        let (_, first) = place.ask(&place.root, &long, "dev").await;
        let (_, waits) = place.ask(&place.root, &id, "dev").await;
        assert_eq!(waits["state"], "queued", "{waits}");
        let path = format!("/api/bindings/{}/delete", made["id"].as_str().expect("id"));
        let (status, said) = place.daemon.post(&path, &place.root, &json!({})).await;
        assert_eq!(status, 200, "{said}");

        let first = first["run_id"].as_str().expect("a run");
        let first = place.daemon.settled(&place.root, first).await;
        assert_eq!(first["run"]["state"], "passed", "{first}");
        let waits = waits["run_id"].as_str().expect("a run");
        let ended = place.daemon.settled(&place.root, waits).await;
        assert_eq!(ended["run"]["state"], "failed", "{ended}");
        assert_eq!(ended["run"]["started_at_ns"], Value::Null, "{ended}");
        let error = ended["run"]["error"].as_str().expect("a reason");
        assert!(error.contains("not allowed in \"dev\" any more"), "{error}");
        let note = ended["approval"]["note"].as_str().expect("a note");
        assert!(note.starts_with("needs no approval"), "{note}");
    }
}

/// An agent with the token of an admin asks for a fault that is allowed: a
/// person approves it. It may not get around that with a schedule, and the
/// steps of its `GameDay` wait too.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_waits_for_a_person_also_for_an_allowed_fault() {
    let settings = [DEV, ("TUMULTD_GAMEDAY_TICK_S", "1")];
    let (place, ()) = Place::with(&settings, |_| ()).await;
    // What the daemon wants of a fault that an agent asks for.
    let whole = FAULT.replace("title: one fault with an undo\n", WHOLE);
    let id = place.register(&whole).await;
    place.allow(&id, "dev").await;
    let agent = |path: &str, body: Value| {
        let request = place.daemon.request(path, &place.root);
        let request = request
            .header("tumult-agent-client", "a client")
            .json(&body);
        async move {
            let answer = request.send().await.expect("an answer");
            let status = answer.status().as_u16();
            (status, answer.json::<Value>().await.expect("JSON"))
        }
    };
    let ask = json!({"registry_id": id, "env": "dev"});
    let (_, seen) = agent("/api/runs/dry-run", ask.clone()).await;
    assert_eq!(seen["needs_approval"], true, "{seen}");
    let (status, run) = agent("/api/runs", ask).await;
    assert_eq!(status, 202, "{run}");
    assert_eq!(run["state"], "pending_approval", "{run}");

    let nightly = json!({"name": "n", "registry_id": id, "interval_s": 60, "env": "dev"});
    let (status, said) = agent("/api/schedules", nightly.clone()).await;
    assert_eq!(status, 403, "{said}");
    let (status, made) = place
        .daemon
        .post("/api/schedules", &place.root, &nightly)
        .await;
    assert_eq!(status, 201, "{made}");
    let enable = format!("/api/schedules/{}/enable", made["id"].as_str().expect("id"));
    let (status, said) = agent(&enable, json!({"enabled": true})).await;
    assert_eq!(status, 403, "{said}");
    let (status, said) = agent(&enable, json!({"enabled": false})).await;
    assert_eq!(status, 200, "{said}");

    let day = "title: a day\nexperiments[1]:\n  - path: a.toon\n    compliance_maps[0]:\n";
    let body = json!({"toon": day, "experiments": {"a.toon": whole}});
    let (_, day) = place
        .daemon
        .post("/api/gamedays/validate", &place.root, &body)
        .await;
    let day = day["gameday_registry_id"].as_str().expect("a GameDay");
    let start = format!("/api/gamedays/{day}/runs");
    let (status, campaign) = agent(&start, json!({"env": "dev"})).await;
    assert_eq!(status, 202, "{campaign}");
    let step = place.first_step(&campaign).await;
    assert_eq!(step["state"], "pending_approval", "{step}");
}

/// The steps of a `GameDay` that a person starts do not wait.
#[tokio::test(flavor = "multi_thread")]
async fn the_allowed_steps_of_a_gameday_start_alone() {
    let settings = [DEV, ("TUMULTD_GAMEDAY_TICK_S", "1")];
    let (place, ()) = Place::with(&settings, |_| ()).await;
    let id = place.register(FAULT).await;
    place.allow(&id, "dev").await;
    let day = "title: a day\nexperiments[1]:\n  - path: a.toon\n    compliance_maps[0]:\n";
    let body = json!({"toon": day, "experiments": {"a.toon": FAULT}});
    let (_, day) = place
        .daemon
        .post("/api/gamedays/validate", &place.root, &body)
        .await;
    let day = day["gameday_registry_id"].as_str().expect("a GameDay");
    let start = format!("/api/gamedays/{day}/runs");
    let (status, campaign) = place
        .daemon
        .post(&start, &place.root, &json!({"env": "dev"}))
        .await;
    assert_eq!(status, 202, "{campaign}");
    let step = place.first_step(&campaign).await;
    let step = step["id"].as_str().expect("a run");
    let done = place.daemon.settled(&place.root, step).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    let allowed = done["run"]["allowed"].as_str().expect("a reason");
    assert!(
        allowed.starts_with("root allowed this test in dev"),
        "{allowed}"
    );
}

/// Only a person who is an admin of every environment makes or removes one.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_else_changes_which_tests_are_allowed() {
    let users = |dir: &Path| {
        let ada = add_user(dir, "ada", "admin");
        scope_user(dir, "ada", "dev");
        [
            add_user(dir, "vera", "viewer"),
            add_user(dir, "olga", "operator"),
            add_user(dir, "anna", "approver"),
            ada,
        ]
    };
    let (place, tokens) = Place::with(&[DEV], users).await;
    let id = place.register(FAULT).await;
    let ask = json!({"registry_id": id, "env": "dev"});
    for token in &tokens {
        let (status, said) = place.daemon.post("/api/bindings", token, &ask).await;
        assert_eq!(status, 403, "{said}");
    }
    let mint = json!({"name": "an agent", "kind": "mcp"});
    let (status, minted) = place.daemon.post("/api/tokens", &place.root, &mint).await;
    assert_eq!(status, 201, "{minted}");
    let agent = minted["token"].as_str().expect("a token").to_string();
    let as_an_agent = |path: String, token: String| {
        let request = place.daemon.request(&path, &token);
        let request = request.header("tumult-agent-client", "a client").json(&ask);
        async move { request.send().await.expect("an answer").status().as_u16() }
    };
    let bind = || "/api/bindings".to_string();
    assert_eq!(as_an_agent(bind(), place.root.clone()).await, 403);
    assert_eq!(as_an_agent(bind(), agent.clone()).await, 401);
    // A token for MCP does not open this route at all.
    let (status, said) = place.daemon.post("/api/bindings", &agent, &ask).await;
    assert_eq!(status, 401, "{said}");
    assert_eq!(place.file(), None);

    let made = place.allow(&id, "dev").await;
    let path = format!(
        "/api/bindings/{}/delete",
        made["id"].as_str().expect("an id")
    );
    let kept = place.file();
    for token in tokens.iter().chain([&agent]) {
        let (status, said) = place.daemon.post(&path, token, &json!({})).await;
        assert!([401, 403].contains(&status), "{said}");
    }
    assert_eq!(as_an_agent(path.clone(), place.root.clone()).await, 403);
    assert_eq!(place.file(), kept);
    let (status, said) = place.daemon.post(&path, &place.root, &json!({})).await;
    assert_eq!(status, 200, "{said}");
    let seen = place.dry_run(&place.root, &id, "dev").await;
    assert_eq!(seen["tier"], "T3", "{seen}");
    let (status, said) = place.daemon.post(&path, &place.root, &json!({})).await;
    assert_eq!(status, 404, "{said}");
}

/// The list holds no fingerprint for anyone, a reader sees their
/// environments only, and the log says who changed what.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_names_the_test_and_who_allowed_it_and_no_fingerprint() {
    let users = |dir: &Path| {
        // A line that an older version kept.
        let old = json!([{"sha256": "0".repeat(64), "env": "staging", "target": "db"}]);
        std::fs::write(dir.join(FILE), old.to_string()).expect("the old file");
        let vera = add_user(dir, "vera", "viewer");
        scope_user(dir, "vera", "dev");
        vera
    };
    let (place, vera) = Place::with(&[DEV], users).await;
    let id = place.register(FAULT).await;
    let hash = place.dry_run(&place.root, &id, "dev").await["binding_hash"].clone();
    let hash = hash.as_str().expect("a fingerprint").to_string();
    let made = place.allow(&id, "dev").await;
    // It is allowed once: the same click again changes nothing, and logs
    // nothing.
    let ask = json!({"registry_id": id, "env": "dev"});
    let (status, again) = place.daemon.post("/api/bindings", &place.root, &ask).await;
    assert_eq!((status, &again["binding"]), (200, &made), "{again}");
    assert_eq!(place.log().matches("binding.changed").count(), 1);
    assert!(place.file().expect("the file").contains(&hash));

    let all = place.daemon.get("/api/bindings", &place.root).await;
    assert_eq!(all["count"], 2, "{all}");
    assert_eq!(all["you_may_change"], true, "{all}");
    assert_eq!(all["kept_by_operator"], false, "{all}");
    assert_eq!(all["daemon_environment"], "dev", "{all}");
    let old = &all["bindings"][0];
    assert_eq!(old["id"], Value::Null, "{old}");
    assert_eq!(old["env"], "staging", "{old}");
    let new = &all["bindings"][1];
    assert_eq!(new["name"], "one fault with an undo", "{new}");
    assert_eq!(new["bound_by"], "root", "{new}");
    assert!(new["bound_at_ns"].is_i64(), "{new}");
    let hers = place.daemon.get("/api/bindings", &vera).await;
    assert_eq!(hers["bindings"], json!([new]), "{hers}");
    assert_eq!(hers["you_may_change"], false, "{hers}");
    for text in [
        all.to_string(),
        hers.to_string(),
        made.to_string(),
        place.log(),
    ] {
        assert!(!text.contains(&hash), "{text}");
        assert!(!text.contains(&"0".repeat(64)), "{text}");
    }
    let log = place.log();
    let line = log.lines().find(|line| line.contains("binding.changed"));
    assert!(line.expect("a line").contains("root"), "{log}");
}

/// What the admin saw is what is bound, and a plan that would not start is
/// not.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_would_not_start_or_was_not_seen_is_not_allowed() {
    let (place, ()) = Place::with(&[DEV], |_| ()).await;
    // Its value is missing, so there is no plan.
    let toon = FAULT.replace("seconds: 1", "seconds: \"${hold_s}\"");
    let body = json!({"toon": toon, "vars": {"hold_s": "1"}});
    let (_, made) = place
        .daemon
        .post("/api/runs/validate", &place.root, &body)
        .await;
    let ask = json!({"registry_id": made["registry_id"], "env": "dev"});
    let (status, said) = place.daemon.post("/api/bindings", &place.root, &ask).await;
    assert_eq!(status, 422, "{said}");
    assert_eq!(said["refusals"][0]["rule"], "definition", "{said}");
    assert_eq!(place.file(), None);
    // The binding is for one value, and another value is another test.
    let with = |hold_s: &str| json!({"registry_id": made["registry_id"], "env": "dev", "vars": {"hold_s": hold_s}});
    let (status, said) = place
        .daemon
        .post("/api/bindings", &place.root, &with("1"))
        .await;
    assert_eq!(status, 201, "{said}");
    for (hold_s, tier) in [("1", "T1"), ("2", "T3")] {
        let (_, seen) = place
            .daemon
            .post("/api/runs/dry-run", &place.root, &with(hold_s))
            .await;
        assert_eq!(seen["tier"], tier, "{seen}");
    }
    let kept = place.file();

    let id = place.register(FAULT).await;
    let seen = place.dry_run(&place.root, &id, "dev").await;
    let mut ask = json!({
        "registry_id": id, "env": "prod", "execution_hash": seen["execution_hash"],
    });
    let (status, said) = place.daemon.post("/api/bindings", &place.root, &ask).await;
    assert_eq!(status, 409, "{said}");
    // A caller names a test, and never sends a fingerprint.
    let forged = json!({"registry_id": id, "env": "dev", "sha256": seen["binding_hash"]});
    let (status, said) = place
        .daemon
        .post("/api/bindings", &place.root, &forged)
        .await;
    assert_eq!(status, 422, "{said}");
    ask["env"] = json!(" ");
    let (status, said) = place.daemon.post("/api/bindings", &place.root, &ask).await;
    assert_eq!(status, 400, "{said}");
    assert_eq!(place.file(), kept);
    ask["env"] = json!("dev");
    let (status, said) = place.daemon.post("/api/bindings", &place.root, &ask).await;
    assert_eq!(status, 201, "{said}");
}

/// The file that the operator names is read, and never written.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_the_operator_is_read_and_never_written() {
    let kept = tempfile::NamedTempFile::new().expect("a file");
    std::fs::write(kept.path(), "[]").expect("an empty list");
    let named = kept.path().to_str().expect("a path");
    let settings = [DEV, ("TUMULTD_EXECUTION_BINDINGS", named)];
    let (place, ()) = Place::with(&settings, |_| ()).await;
    let id = place.register(FAULT).await;
    let seen = place.dry_run(&place.root, &id, "dev").await;
    let offered = &seen["execution_context"]["binding"];
    assert_eq!(offered["kept_by_operator"], true, "{seen}");
    assert_eq!(offered["you_may_change"], false, "{seen}");
    let ask = json!({"registry_id": id, "env": "dev"});
    for path in ["/api/bindings", "/api/bindings/b-1/delete"] {
        let (status, said) = place.daemon.post(path, &place.root, &ask).await;
        assert_eq!(status, 409, "{said}");
        let said = said["error"].as_str().expect("words");
        assert!(said.contains("file of the operator"), "{said}");
    }
    let list = place.daemon.get("/api/bindings", &place.root).await;
    assert_eq!(list["you_may_change"], false, "{list}");
    assert_eq!(list["kept_by_operator"], true, "{list}");
    assert_eq!(std::fs::read_to_string(kept.path()).expect("it"), "[]");
    assert_eq!(place.file(), None);

    let line = json!([{"sha256": seen["binding_hash"], "env": "dev", "target": null}]);
    std::fs::write(kept.path(), line.to_string()).expect("a line");
    let seen = place.dry_run(&place.root, &id, "dev").await;
    assert_eq!(seen["tier"], "T1", "{seen}");
    std::fs::write(kept.path(), "{").expect("a broken file");
    let list = place.daemon.get("/api/bindings", &place.root).await;
    let said = list["error"].as_str().expect("words");
    assert!(said.contains("so no run starts"), "{said}");
}
