//! The settings of the operator that say where a daemon runs, on a real
//! `tumultd serve`: who may approve a run follows them, and a list that can
//! not be read stops the start.

#![cfg(unix)]

mod daemon;

use daemon::{add_user, Daemon};
use serde_json::{json, Value};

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
