//! The daemon reads the connectors file of its operator at the start, and
//! then the tools it names. A bad file gives no connector and does not stop
//! the daemon.
#![cfg(unix)]

mod daemon;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use daemon::{add_user, Daemon};
use serde_json::Value;
use tumult_test_utils::StandIn;

const KEY: &str = "k3y-that-nobody-may-see";

/// The log of a daemon that started, served and stopped with `text` as its
/// connectors file, and the logs that a viewer reads after that.
async fn logs_with(dir: &Path, text: &str) -> (String, String) {
    let viewer = add_user(dir, "vera", "viewer");
    let file = dir.join("connectors.toml");
    std::fs::write(dir.join("key"), KEY).expect("a key file");
    std::fs::write(&file, text).expect("a connectors file");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("a mode");
    let named = file.display().to_string();
    let settings = [("TUMULT_CONNECTORS_FILE", named.as_str())];
    let mut daemon = Daemon::spawn_with(dir, &settings);
    daemon.serves(dir).await;
    daemon.terminate();
    let log = std::fs::read_to_string(dir.join("tumultd.log")).expect("the log");
    let daemon = Daemon::start(dir).await;
    let stored = daemon.get("/api/logs?limit=1000", &viewer).await;
    daemon.terminate();
    (log, stored.to_string())
}

fn connector_in(dir: &Path) -> String {
    format!(
        "[[connector]]\nname = \"signoz-lab\"\nkind = \"signoz\"\nurl = \"https://signoz.test\"\n\
         environment = \"test\"\nkey_file = \"{}\"\nread = [\"alerts\"]\n",
        dir.join("key").display()
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_names_its_connectors_in_its_own_log_only() {
    let dir = tempfile::tempdir().expect("a temp dir");

    let (log, stored) = logs_with(dir.path(), &connector_in(dir.path())).await;

    assert!(log.contains("connectors.loaded"), "{log}");
    assert!(log.contains("signoz-lab"), "{log}");
    assert!(stored.contains("shutdown signal received"), "{stored}");
    for text in [&log, &stored] {
        assert!(!text.contains(KEY), "{text}");
    }
    assert!(!stored.contains("connectors.toml"), "{stored}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_with_a_connectors_file_that_is_not_valid_says_why_and_serves() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let text = format!("{}key = \"{KEY}\"\n", connector_in(dir.path()));

    let (log, stored) = logs_with(dir.path(), &text).await;

    assert!(log.contains("connectors.not_taken"), "{log}");
    assert!(log.contains("line 8: unknown field `key`"), "{log}");
    for text in [&log, &stored] {
        assert!(!text.contains(KEY), "{text}");
    }
}

/// The node `id` of the Star Map that `reader` sees.
async fn star(daemon: &Daemon, reader: &str, id: &str) -> Option<Value> {
    let map = daemon.get("/api/starmap?range=24h", reader).await;
    let nodes = map["nodes"].as_array().expect("the nodes").iter();
    nodes.filter(|node| node["id"] == id).cloned().next()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_daemon_shows_what_signoz_saw_and_how_its_connector_is() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let server = StandIn::signoz(KEY);
    let viewer = add_user(dir.path(), "vera", "viewer");
    let operator = add_user(dir.path(), "olga", "operator");
    let text = connector_in(dir.path())
        .replace("https://signoz.test", &server.url(""))
        .replace(
            "read = [\"alerts\"]",
            "read = [\"services\", \"calls\", \"alerts\"]\nprivate_address = true",
        );
    let file = dir.path().join("connectors.toml");
    for (path, text) in [(dir.path().join("key"), KEY), (file.clone(), text.as_str())] {
        std::fs::write(&path, text).expect("a file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("a mode");
    }
    let named = file.display().to_string();
    let settings = [("TUMULT_CONNECTORS_FILE", named.as_str())];
    let mut daemon = Daemon::spawn_with(dir.path(), &settings);
    daemon.serves(dir.path()).await;

    let mut shown = Value::Null;
    for _ in 0..200 {
        shown = daemon.get("/api/connectors", &operator).await;
        if shown["connectors"][0]["state"] == "up" {
            break;
        }
        // sleep: the daemon has no signal for a read that ended.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    assert_eq!(shown["connectors"][0]["name"], "signoz-lab");
    assert_eq!(shown["connectors"][0]["state"], "up", "{shown}");
    let shop = star(&daemon, &viewer, "svc:shop").await.expect("the shop");
    assert_eq!(shop["seen_by"][0]["source"], "signoz-lab");
    assert_eq!(shop["declared_by"], serde_json::json!([]));
    let database = star(&daemon, &viewer, "ext:postgresql").await;
    assert!(database.is_some(), "the database that the shop calls");
    let metrics = daemon.get_text("/metrics", &viewer).await;
    let good =
        "tumultd_connector_tries_total{connector=\"signoz-lab\",feed=\"calls\",result=\"good\"} 1";
    assert!(metrics.contains(good), "{metrics}");
    daemon.terminate();
}
