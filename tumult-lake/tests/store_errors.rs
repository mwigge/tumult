//! The kind of a store error, from real errors of a lake in a temp dir.
//!
//! `DuckDB` gives an error only as text. The lake reads the kind from the
//! type that `DuckDB` 2.0 writes at the start of the text. Each test here
//! makes the error happen for real, so a new `DuckDB` that writes other
//! text fails a test here.

#![cfg(feature = "duckdb")]

use std::path::{Path, PathBuf};
use std::process::Command;

use tumult_lake::{NewRun, Store, StoreError, StoreErrorKind, Writer};

/// A new lake in a temp dir, closed again.
fn lake() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("lake.duckdb");
    drop(Store::open(&path).expect("a new lake"));
    (dir, path)
}

fn queued_run(writer: &Writer, id: &str) {
    writer
        .insert_run(&NewRun {
            id: id.into(),
            registry_id: "reg-1".into(),
            params_json: None,
            queued_at_ns: 1,
            actor: None,
        })
        .expect("a queued run");
}

/// Two connections of one `DuckDB` database, so that each sees the
/// transaction of the other. Each `Writer` opens a database of its own.
fn two_connections(path: &Path) -> (duckdb::Connection, duckdb::Connection) {
    let first = duckdb::Connection::open(path).expect("a connection");
    let second = first.try_clone().expect("a second connection");
    (first, second)
}

fn kind_of(error: duckdb::Error) -> (StoreErrorKind, String) {
    let error = StoreError::from(error);
    (error.kind(), error.to_string())
}

#[test]
fn a_duplicate_key_is_a_constraint_error() {
    let (_dir, path) = lake();
    let writer = Store::at(&path).writer().unwrap();
    let error = writer
        .execute("INSERT INTO schema_meta VALUES ('version', 1)", [])
        .unwrap_err();
    assert_eq!(error.kind(), StoreErrorKind::Constraint, "{error}");
    assert!(!error.is_fatal(), "{error}");
}

#[test]
fn a_duplicate_key_found_when_the_second_writer_commits_is_a_constraint_error() {
    let (_dir, path) = lake();
    let (first, second) = two_connections(&path);
    for conn in [&first, &second] {
        conn.execute_batch("BEGIN; INSERT INTO schema_meta VALUES ('twice', 1)")
            .unwrap();
    }
    first.execute_batch("COMMIT").unwrap();
    let (kind, message) = kind_of(second.execute_batch("COMMIT").unwrap_err());
    assert_eq!(kind, StoreErrorKind::Constraint, "{message}");
}

#[test]
fn two_writers_of_one_row_conflict() {
    let (_dir, path) = lake();
    queued_run(&Store::at(&path).writer().unwrap(), "run-1");
    let (first, second) = two_connections(&path);
    first
        .execute_batch("BEGIN; UPDATE runs SET state = 'validating' WHERE id = 'run-1'")
        .unwrap();
    second.execute_batch("BEGIN").unwrap();
    let (kind, message) = kind_of(
        second
            .execute_batch("UPDATE runs SET state = 'failed' WHERE id = 'run-1'")
            .unwrap_err(),
    );
    assert_eq!(kind, StoreErrorKind::Conflict, "{message}");
}

#[test]
fn a_missing_table_is_a_catalog_error() {
    let (_dir, path) = lake();
    let writer = Store::at(&path).writer().unwrap();
    let error = writer
        .execute("SELECT count(*) FROM no_such_table", [])
        .unwrap_err();
    assert_eq!(error.kind(), StoreErrorKind::Catalog, "{error}");
}

#[test]
fn a_file_the_lake_cannot_write_is_an_io_error() {
    let (dir, path) = lake();
    let writer = Store::at(&path).writer().unwrap();
    let target = dir.path().join("missing").join("out.csv");
    let error = writer
        .execute(&format!("COPY (SELECT 1) TO '{}'", target.display()), [])
        .unwrap_err();
    assert_eq!(error.kind(), StoreErrorKind::Io, "{error}");
}

#[test]
fn a_lake_path_under_a_file_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a-file");
    std::fs::write(&file, b"not a folder").unwrap();
    let Err(error) = Store::open(&file.join("lake.duckdb")) else {
        panic!("a lake under a file must not open");
    };
    assert_eq!(error.kind(), StoreErrorKind::Io, "{error}");
}

#[test]
fn a_row_that_is_not_there_is_not_found() {
    let (_dir, path) = lake();
    let conn = duckdb::Connection::open(&path).unwrap();
    let (kind, message) = kind_of(
        conn.query_row("SELECT state FROM runs WHERE id = 'none'", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap_err(),
    );
    assert_eq!(kind, StoreErrorKind::NotFound, "{message}");
}

#[test]
fn an_error_of_another_type_is_other() {
    let (_dir, path) = lake();
    let writer = Store::at(&path).writer().unwrap();
    let error = writer
        .execute("SELECT no_such_column FROM runs", [])
        .unwrap_err();
    assert_eq!(error.kind(), StoreErrorKind::Other, "{error}");
}

/// `DuckDB` stops the database when a checkpoint cannot be written. That
/// error is fatal, and so is the error of every later statement.
#[test]
fn a_failed_checkpoint_is_fatal_for_every_later_statement() {
    let (_dir, path) = lake();
    let writer = Store::at(&path).writer().unwrap();
    queued_run(&writer, "run-1");
    writer
        .execute("SET debug_checkpoint_abort = 'before_header'", [])
        .unwrap();
    let error = writer.execute("CHECKPOINT", []).unwrap_err();
    assert_eq!(error.kind(), StoreErrorKind::Fatal, "{error}");
    assert!(error.is_fatal(), "{error}");
    let later = writer.schema_version().unwrap_err();
    assert!(later.is_fatal(), "{later}");
}

#[test]
fn a_run_that_is_no_longer_queued_refuses_the_claim() {
    let (_dir, path) = lake();
    let writer = Store::at(&path).writer().unwrap();
    queued_run(&writer, "run-1");
    writer.claim_run("run-1").unwrap();
    let error = writer.claim_run("run-1").unwrap_err();
    assert!(
        matches!(&error, StoreError::TransitionRefused { run_id } if run_id == "run-1"),
        "{error:?}"
    );
    assert_eq!(error.kind(), StoreErrorKind::Refused);
    assert!(!error.is_fatal());
}

/// Env var carrying the lake the child process opens.
const CHILD_LAKE: &str = "TUMULT_STORE_ERRORS_LAKE";
/// Prefix of each line the child prints, for the parent to read.
const MARK: &str = "STORE_ERRORS_CHILD::";

/// The name of the variant of `error` that an open of a held lake gives.
fn variant(error: &StoreError) -> &'static str {
    match error {
        StoreError::DuckDb(_) => "DuckDb",
        StoreError::StoreLocked { .. } => "StoreLocked",
        StoreError::WriterLock(_) => "WriterLock",
        _ => "another",
    }
}

/// Child entrypoint. In a normal `cargo test` run [`CHILD_LAKE`] is unset,
/// so this returns at once. A test re-runs this binary with it set: the
/// child opens the lake three ways and prints the kind of each error.
#[test]
fn store_errors_child() {
    let Some(lake) = std::env::var_os(CHILD_LAKE) else {
        return;
    };
    let lake = Path::new(&lake);
    let duckdb = duckdb::Connection::open(lake)
        .map(drop)
        .map_err(StoreError::from);
    let read = Store::at(lake).read_only().map(drop);
    let write = Store::open(lake).map(drop);
    let kinds: Vec<String> = [("duckdb", duckdb), ("read", read), ("write", write)]
        .into_iter()
        .map(|(open, result)| match result {
            Ok(()) => format!("{open}=opened"),
            Err(error) => format!("{open}={:?}/{}", error.kind(), variant(&error)),
        })
        .collect();
    for kind in &kinds {
        println!("{MARK}{kind}");
    }
    assert_eq!(kinds.len(), 3, "the child names the kind of each open");
}

/// The parent holds the writer lock of the lake, and the exclusive lock
/// that `DuckDB` takes for a read-write open. A writer of Tumult holds a
/// shared lock of `DuckDB` instead, which lets readers in
/// (`writer_lock.rs`).
#[test]
fn a_lake_that_another_process_holds_is_a_lock_error() {
    let (_dir, path) = lake();
    let _lock = tumult_lake::LakeLock::acquire(&path).unwrap();
    let _writer = duckdb::Connection::open(&path).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "store_errors_child", "--nocapture"])
        .env(CHILD_LAKE, &path)
        .output()
        .expect("the child runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let kinds: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.split_once(MARK).map(|(_, kind)| kind))
        .collect();
    assert_eq!(
        kinds,
        [
            "duckdb=Lock/DuckDb",
            "read=Lock/StoreLocked",
            "write=Lock/WriterLock"
        ],
        "{stdout}"
    );
}
