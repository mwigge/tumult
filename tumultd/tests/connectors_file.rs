//! The daemon reads the connectors file of its operator at the start. A bad
//! file gives no connector and does not stop the daemon.
#![cfg(unix)]

mod daemon;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use daemon::{add_user, Daemon};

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
