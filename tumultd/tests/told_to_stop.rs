//! A daemon that is told to stop while a run runs, on a real `tumultd serve`:
//! it says what it waits for, and a second signal ends the run.

#![cfg(unix)]

mod daemon;

use std::path::Path;
use std::time::Instant;

use daemon::{add_user, Daemon, WITHIN};
use serde_json::Value;
use tumult_lake::Store;

/// It waits far longer than the test does, and its rollback leaves a trace.
const LONG: &str = "
title: a long wait
blast_radius: One test
method[1]:
  - name: wait
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 300
rollbacks[1]:
  - name: undo
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: undone
";

/// The first line of the log of the daemon in `dir` with the event `name`.
async fn told(dir: &Path, name: &str) -> Value {
    let deadline = Instant::now() + WITHIN;
    loop {
        let log = std::fs::read_to_string(dir.join("tumultd.log")).unwrap_or_default();
        let mut lines = log
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok());
        if let Some(line) = lines.find(|line: &Value| line["event.name"] == name) {
            return line;
        }
        assert!(Instant::now() < deadline, "no {name} in {log}");
        // sleep: poll interval of a bounded wait for a line of the log.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_told_to_stop_names_the_run_it_waits_for_and_a_second_signal_ends_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let olga = add_user(dir.path(), "olga", "operator");
    let root = add_user(dir.path(), "root", "admin");
    let mut daemon = Daemon::start(dir.path()).await;
    let id = daemon.launch(&olga, &root, LONG).await;
    daemon.in_state(&root, &id, &["running"]).await;

    daemon.signal(libc::SIGTERM);
    let waits = told(dir.path(), "daemon.stop.waits_for_runs").await;

    assert_eq!(waits["level"], "WARN", "{waits}");
    assert_eq!(waits["resilience.run.ids"], id.as_str(), "{waits}");
    let said = waits["message"].as_str().expect("a message");
    for words in ["until its runs end", "Ctrl+C", "once more", "roll back"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    // sleep: several looks at the runs, of which only a new list is told.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    let said = log.matches("daemon.stop.waits_for_runs").count();
    assert_eq!(said, 1, "it says it once: {log}");
    assert!(!daemon.has_ended(), "it waits for the run");

    daemon.signal(libc::SIGTERM);

    assert!(daemon.ends_within(WITHIN), "the second signal ends the run");
    told(dir.path(), "daemon.stop.ends_runs").await;
    let store = Store::open(&dir.path().join("lake.duckdb")).expect("the lake");
    let reader = store.read_only().expect("a reader");
    let run = reader.run_get(&id).expect("a query").expect("the run");
    assert_eq!(run["state"], "aborted", "{run}");
    assert_eq!(run["rollback_status"], "completed", "{run}");
}

/// With nothing to wait for it says nothing of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_with_no_run_stops_at_the_first_signal() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut daemon = Daemon::start(dir.path()).await;

    daemon.signal(libc::SIGTERM);

    assert!(daemon.ends_within(WITHIN), "it ends");
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    assert!(!log.contains("waits_for_runs"), "{log}");
}
