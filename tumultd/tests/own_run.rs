//! The settings of the operator that say where a daemon runs, on a real
//! `tumultd serve`: who may approve a run follows them, and a list that can
//! not be read stops the start.

#![cfg(unix)]

mod daemon;

use daemon::{add_user, scope_user, Daemon};
use serde_json::{json, Value};
use tumult_lake::Store;

/// A plan that nothing binds, so its runs are tier T3.
const PLAN: &str = "
title: a run of one person
method[1]:
  - name: wait
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 1
";

/// Root asks for a run of [`PLAN`] in `env` on a daemon with `settings`, and
/// approves it: the answer, and the request as root read it.
async fn ask_and_approve(settings: &[(&str, &str)], env: &str) -> (u16, Value, Value) {
    let dir = tempfile::tempdir().expect("a folder");
    let root = add_user(dir.path(), "root", "admin");
    let mut daemon = Daemon::spawn_with(dir.path(), settings);
    daemon.serves(dir.path()).await;
    let plan = json!({ "toon": PLAN });
    let (status, made) = daemon.post("/api/runs/validate", &root, &plan).await;
    assert_eq!(status, 200, "{made}");
    let ask = json!({"registry_id": made["registry_id"], "env": env});
    let (status, asked) = daemon.post("/api/runs", &root, &ask).await;
    assert_eq!(status, 202, "{asked}");
    let id = asked["run_id"].as_str().expect("a run id");
    let detail = daemon.get(&format!("/api/runs/{id}"), &root).await;
    let request = detail["approval"]["request"].clone();
    let shown = json!({"pin": request["pin_hash"], "binding": request["binding"]});
    let path = format!("/api/runs/{id}/approve");
    let (status, answer) = daemon.post(&path, &root, &shown).await;
    (status, answer, request)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_settings_of_the_daemon_say_who_may_approve() {
    let dev = ("TUMULT_ENVIRONMENT", "dev");
    let listed = ("TUMULT_PRODUCTION_ENVIRONMENTS", "customer-a, customer-b");
    for (settings, env, expected) in [
        (&[][..], "dev", 403),
        (&[dev], "dev", 200),
        (&[dev], "customer-a", 200),
        (&[dev, listed], "customer-a", 403),
        (&[dev, listed], "customer-c", 200),
        (&[("TUMULT_ENVIRONMENT", "customer-b"), listed], "dev", 403),
        (&[("TUMULT_ENVIRONMENT", "production")], "dev", 403),
    ] {
        let (status, answer, request) = ask_and_approve(settings, env).await;
        assert_eq!(status, expected, "{settings:?} {env}: {answer}");
        let own = settings.iter().find(|(name, _)| *name == dev.0);
        assert_eq!(
            request["daemon_environment"],
            json!(own.map(|(_, name)| name))
        );
    }
}

#[test]
fn a_list_of_production_names_that_can_not_be_read_stops_the_start() {
    let dir = tempfile::tempdir().expect("a folder");
    let settings = [("TUMULT_PRODUCTION_ENVIRONMENTS", "customer-a;customer-b")];

    let daemon = Daemon::spawn_with(dir.path(), &settings);

    assert!(daemon.refuses_to_start());
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    assert!(
        log.contains("TUMULT_PRODUCTION_ENVIRONMENTS can not be read"),
        "{log}"
    );
}

/// A run whose plan names no environment is filed under the one it was
/// asked for in, whatever the daemon is called, and only a reader of that
/// environment sees it: in the lists of the evidence, in the traces, in the
/// logs and in the metrics.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_is_filed_under_the_environment_it_was_asked_for_in() {
    for settings in [
        &[][..],
        &[("TUMULT_ENVIRONMENT", "demo")],
        &[(
            "OTEL_RESOURCE_ATTRIBUTES",
            "deployment.environment.name=demo",
        )],
    ] {
        let dir = tempfile::tempdir().expect("a folder");
        let olga = add_user(dir.path(), "olga", "operator");
        let root = add_user(dir.path(), "root", "admin");
        let dora = add_user(dir.path(), "dora", "viewer");
        let dana = add_user(dir.path(), "dana", "viewer");
        scope_user(dir.path(), "dora", "dev");
        scope_user(dir.path(), "dana", "demo");
        let mut daemon = Daemon::spawn_with(dir.path(), settings);
        daemon.serves(dir.path()).await;
        let id = daemon.launch(&olga, &root, PLAN).await;
        let done = daemon.settled(&root, &id).await;
        assert_eq!(done["run"]["state"], "passed", "{settings:?}: {done}");
        // The last events and points come with the end of the daemon.
        daemon.terminate();
        let mut daemon = Daemon::spawn_with(dir.path(), settings);
        daemon.serves(dir.path()).await;

        let evidence = done["run"]["experiment_id"].as_str().expect("evidence");
        let list = |token: String| {
            let daemon = &daemon;
            async move {
                daemon
                    .get("/api/experiments?range=1h", &token)
                    .await
                    .to_string()
            }
        };
        assert!(list(dora.clone()).await.contains(evidence), "{settings:?}");
        assert!(!list(dana.clone()).await.contains(evidence), "{settings:?}");
        for path in [
            "/api/traces?range=1h",
            "/api/logs?range=1h&limit=1000",
            "/api/metrics/catalog",
            "/api/runs",
        ] {
            let seen = daemon.get(path, &dana).await.to_string();
            for of_the_run in [evidence, id.as_str(), "a run of one person", "tumult."] {
                assert!(!seen.contains(of_the_run), "{settings:?} {path}: {seen}");
            }
        }
        daemon.terminate();

        let store = Store::open(&dir.path().join("lake.duckdb")).expect("the lake");
        let reader = store.read_only().expect("a reader");
        let filed = reader
            .query_json_rows("SELECT target_environment AS env FROM run_roots")
            .expect("the run");
        assert_eq!(filed, [json!({"env": "dev"})], "{settings:?}");
    }
}

/// A name that does not say whether it is production is told at the start,
/// of the daemon and of each binding. A test word or a production word is
/// clear, and so is a name in the list.
#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_warns_at_the_start_of_a_name_that_is_not_clear() {
    let listed = ("TUMULT_PRODUCTION_ENVIRONMENTS", "eu-west-1,customer-a");
    for (settings, bound, expected) in [
        (
            &[("TUMULT_ENVIRONMENT", "eu-west-1")][..],
            "customer-a",
            &["customer-a", "eu-west-1"][..],
        ),
        (&[("TUMULT_ENVIRONMENT", "lab-2")], "eu-prod", &[]),
        (
            &[("TUMULT_ENVIRONMENT", "eu-west-1"), listed],
            "customer-a",
            &[],
        ),
        (&[], "qa", &[]),
    ] {
        let dir = tempfile::tempdir().expect("a folder");
        let bindings = json!([{"sha256": "0".repeat(64), "env": bound, "target": null}]);
        std::fs::write(
            dir.path().join("lake.execution-bindings.json"),
            bindings.to_string(),
        )
        .expect("the bindings");
        let mut daemon = Daemon::spawn_with(dir.path(), settings);
        daemon.serves(dir.path()).await;
        daemon.terminate();
        let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
        let warned: Vec<Value> = log
            .lines()
            .filter(|line| line.contains("environment.not_clear"))
            .map(|line| serde_json::from_str(line).expect("a line of JSON"))
            .collect();
        for line in &warned {
            let message = line["message"].as_str().expect("a message");
            assert!(message.contains("whether it is production"), "{message}");
            assert!(
                message.contains("TUMULT_PRODUCTION_ENVIRONMENTS"),
                "{message}"
            );
        }
        let warned: Vec<&str> = warned
            .iter()
            .filter_map(|line| line["tumult.environment"].as_str())
            .collect();
        assert_eq!(warned, expected, "{settings:?} {bound}: {log}");
    }
}
