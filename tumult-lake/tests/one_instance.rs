//! One `DuckDB` instance per lake in a process.
//!
//! Every writer and reader that a process opens on one lake works on the
//! same `DuckDB` database. Two databases on one file in one process would
//! each write the file and lose each other's work, and closing one of
//! them would drop the file lock of the other. These tests re-exec this
//! test binary as a second process (via [`std::env::current_exe`]): a
//! file lock only shows between processes.

#![cfg(feature = "duckdb")]

use std::path::Path;
use std::process::Command;

use tumult_core::types::ExperimentStatus;
use tumult_lake::duckdb_store::sample_journal;
use tumult_lake::{AnalyticsStore, LogRow, Store};

/// Env var carrying the child's mode: `open-duckdb` or `read`.
const CHILD_MODE: &str = "TUMULT_ONE_INSTANCE_MODE";
/// Env var carrying the lake path the child opens.
const CHILD_LAKE: &str = "TUMULT_ONE_INSTANCE_LAKE";
/// Prefix the child prints its outcome under, for the parent to parse.
const MARK: &str = "ONE_INSTANCE_CHILD::";

/// Child entrypoint. During a normal `cargo test` run [`CHILD_MODE`] is
/// unset, so this returns at once. When a test re-execs this binary with
/// the env vars set, it does what the mode says and prints the outcome.
#[test]
fn one_instance_child() {
    let Some(mode) = std::env::var_os(CHILD_MODE) else {
        return;
    };
    let lake = std::env::var_os(CHILD_LAKE).expect("the child is given a lake");
    let lake = Path::new(&lake);
    let outcome = match mode.to_str().expect("a mode in UTF-8") {
        // `DuckDB` itself, without the writer lock of Tumult: what a tool
        // or an older build does.
        "open-duckdb" => match duckdb::Connection::open(lake) {
            Ok(_) => "OPEN_OK".to_string(),
            Err(e) => format!("OPEN_ERR::{e}"),
        },
        "read" => match Store::at(lake).read_only() {
            Ok(_) => "READ_OK".to_string(),
            Err(e) => format!("READ_ERR::{e}"),
        },
        other => panic!("unknown child mode: {other}"),
    };
    println!("{MARK}{outcome}");
    assert!(!outcome.is_empty(), "the child names its outcome");
}

/// Run the child in `mode` against `lake` to its end; its outcome.
fn run_child(mode: &str, lake: &Path) -> String {
    let output = Command::new(std::env::current_exe().expect("current test exe"))
        .args(["--exact", "one_instance_child", "--nocapture"])
        .env(CHILD_MODE, mode)
        .env(CHILD_LAKE, lake)
        .output()
        .expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .find_map(|line| line.split_once(MARK).map(|(_, token)| token.to_string()))
        .unwrap_or_else(|| panic!("the child printed no {MARK} marker; stdout:\n{stdout}"))
}

/// The child could not open the lake: `DuckDB` refused it the file.
#[track_caller]
fn assert_locked(outcome: &str) {
    assert!(
        outcome.starts_with("OPEN_ERR::") && outcome.contains("Could not set lock"),
        "another process must not open the lake: {outcome}"
    );
}

fn log(body: &str) -> LogRow {
    LogRow {
        ts_ns: 1,
        severity_text: "INFO".into(),
        body: body.into(),
        service_name: "checkout".into(),
        ..LogRow::default()
    }
}

#[test]
fn a_write_through_one_writer_is_seen_by_another_in_the_same_process() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let first = AnalyticsStore::open(&lake).unwrap();
    let second = AnalyticsStore::open(&lake).unwrap();

    first
        .ingest_journal(&sample_journal("e1", ExperimentStatus::Completed))
        .unwrap();

    assert_eq!(second.experiment_count().unwrap(), 1);
}

#[test]
fn two_writers_in_one_process_keep_the_writes_of_both() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let store = Store::open(&lake).unwrap();
    let first = store.writer().unwrap();
    let second = store.writer().unwrap();

    first.insert_logs(&[log("from the first writer")]).unwrap();
    second
        .insert_logs(&[log("from the second writer")])
        .unwrap();
    drop(first);
    drop(second);

    let bodies = store
        .read_only()
        .unwrap()
        .query_json_rows("SELECT body FROM logs ORDER BY body")
        .unwrap();
    assert_eq!(
        bodies,
        vec![
            serde_json::json!({"body": "from the first writer"}),
            serde_json::json!({"body": "from the second writer"}),
        ]
    );
}

#[test]
fn a_reader_beside_a_writer_keeps_the_lake_locked_for_other_processes() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let store = Store::open(&lake).unwrap();
    let writer = store.writer().unwrap();
    assert_locked(&run_child("open-duckdb", &lake));

    drop(store.read_only().unwrap());

    assert_locked(&run_child("open-duckdb", &lake));
    drop(writer);
    assert_eq!(
        run_child("open-duckdb", &lake),
        "OPEN_OK",
        "the lock goes with the last writer or reader"
    );
}

#[test]
fn a_writer_after_a_reader_keeps_the_lake_locked_when_the_reader_closes() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let store = Store::open(&lake).unwrap();
    let reader = store.read_only().unwrap();
    let writer = store.writer().unwrap();
    writer.insert_logs(&[log("after the reader")]).unwrap();

    drop(reader);

    assert_locked(&run_child("open-duckdb", &lake));
    let bodies = store
        .read_only()
        .unwrap()
        .query_json_rows("SELECT body FROM logs")
        .unwrap();
    assert_eq!(
        bodies,
        vec![serde_json::json!({"body": "after the reader"})]
    );
    drop(writer);
}

/// `DuckDB` stops a database on a fatal error, and every statement on it
/// fails after that. A writer opened while the stopped one is still held
/// gets a database that works.
#[test]
fn a_writer_after_a_fatal_error_gets_a_database_that_works() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let store = Store::open(&lake).unwrap();
    let stopped = store.writer().unwrap();
    stopped.insert_logs(&[log("before the stop")]).unwrap();
    stopped
        .execute("SET debug_checkpoint_abort = 'before_header'", [])
        .unwrap();
    assert!(stopped.execute("CHECKPOINT", []).is_err());
    assert!(stopped.schema_version().unwrap_err().is_fatal());

    let writer = store.writer().unwrap();
    writer.insert_logs(&[log("after the stop")]).unwrap();

    let bodies = store
        .read_only()
        .unwrap()
        .query_json_rows("SELECT body FROM logs ORDER BY body")
        .unwrap();
    assert_eq!(
        bodies,
        vec![
            serde_json::json!({"body": "after the stop"}),
            serde_json::json!({"body": "before the stop"}),
        ]
    );
    drop(stopped);
}
