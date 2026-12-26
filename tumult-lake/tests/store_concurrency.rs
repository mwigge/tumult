//! Cross-process concurrency tests for the single-writer model.
//!
//! The writers of one process share the writer lock of the lake, so a
//! second same-process open of the same file never conflicts. The real
//! CLI-vs-MCP-server collision is only observable across processes. These
//! tests therefore re-exec this test binary as a child process (via
//! [`std::env::current_exe`]) while the parent holds the store open.

#![cfg(feature = "duckdb")]

use std::path::Path;
use std::process::Command;

use tumult_lake::{AnalyticsError, AnalyticsStore, LockError, Store};

/// Env var carrying the child's mode: `write`, `write-store` or `read`.
const CHILD_MODE: &str = "TUMULT_STORE_CONCURRENCY_MODE";
/// Env var carrying the store path the child should open.
const CHILD_PATH: &str = "TUMULT_STORE_CONCURRENCY_PATH";
/// Prefix the child prints its outcome under, for the parent to parse.
const MARK: &str = "CONCURRENCY_CHILD::";

/// Child entrypoint. During a normal `cargo test` run [`CHILD_MODE`] is unset,
/// so this returns immediately as a no-op. When the parent re-execs this binary
/// with the env vars set, it performs the requested open and prints the outcome.
#[test]
fn concurrency_child_worker() {
    let Ok(mode) = std::env::var(CHILD_MODE) else {
        return;
    };
    let path = std::env::var(CHILD_PATH).expect("child path env must be set");
    let path = Path::new(&path);

    match mode.as_str() {
        "write" => match AnalyticsStore::open_for_one_write(path) {
            Ok(_) => println!("{MARK}WRITE_OK"),
            Err(AnalyticsError::WriterLock(LockError::InUse(_))) => {
                println!("{MARK}WRITE_LAKE_IN_USE");
            }
            Err(AnalyticsError::StoreLocked { .. }) => println!("{MARK}WRITE_STORE_LOCKED"),
            Err(e) => println!("{MARK}WRITE_OTHER_ERR::{e}"),
        },
        "write-store" => match Store::open(path) {
            Ok(_) => println!("{MARK}WRITE_OK"),
            Err(e) => println!("{MARK}WRITE_OTHER_ERR::{e}"),
        },
        "read" => match AnalyticsStore::open_read_only(path) {
            Ok(store) => {
                let count = store.experiment_count().expect("read-only query works");
                println!("{MARK}READ_OK::{count}");
            }
            Err(e) => println!("{MARK}READ_ERR::{e}"),
        },
        other => panic!("unknown child mode: {other}"),
    }
}

/// Spawn a child process re-running [`concurrency_child_worker`] in `mode`
/// against `path`, and return the outcome token it printed.
fn run_child(mode: &str, path: &Path) -> String {
    let exe = std::env::current_exe().expect("current test exe");
    let output = Command::new(exe)
        .args(["--exact", "concurrency_child_worker", "--nocapture"])
        .env(CHILD_MODE, mode)
        .env(CHILD_PATH, path)
        .output()
        .expect("spawn child test process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    // With one test thread (as under coverage) libtest prints the name of the
    // test before its output, so the marker can sit inside a line.
    stdout
        .lines()
        .find_map(|line| line.split_once(MARK).map(|(_, token)| token))
        .unwrap_or_else(|| panic!("child printed no {MARK} marker; stdout:\n{stdout}"))
        .to_string()
}

/// A second read-WRITE open from another process, while the first writer holds
/// the store, fails with the clear typed writer lock error: not an opaque
/// `DuckDB` lock message.
#[test]
fn second_writer_gets_the_writer_lock_error() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");

    // Parent holds the exclusive write lock for the duration of the child run.
    let writer = AnalyticsStore::open(&db_path).unwrap();

    let outcome = run_child("write", &db_path);
    assert_eq!(
        outcome, "WRITE_LAKE_IN_USE",
        "a second cross-process writer must report the writer lock error"
    );

    drop(writer);
}

/// Two read-ONLY opens from different processes coexist: while the parent holds
/// the store open read-only, a child also opens it read-only and can query it.
#[test]
fn two_readers_coexist_across_processes() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");

    // Initialise the schema with a writer, then release the write lock.
    drop(AnalyticsStore::open(&db_path).unwrap());

    // Parent holds a read-only handle while the child opens read-only too.
    let reader = AnalyticsStore::open_read_only(&db_path).unwrap();
    let outcome = run_child("read", &db_path);
    assert_eq!(
        outcome, "READ_OK::0",
        "a second cross-process reader must open and query successfully"
    );

    // Parent's read-only handle is still usable.
    assert_eq!(reader.experiment_count().unwrap(), 0);
}

/// A read-write open from another process, while the parent reads the store,
/// is refused by `DuckDB` with a lock error. The store knows that error by
/// its kind and answers with the clear store-locked error.
#[test]
fn a_writer_is_told_the_store_is_locked_while_another_process_reads_it() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");
    drop(AnalyticsStore::open(&db_path).unwrap());

    let reader = AnalyticsStore::open_read_only(&db_path).unwrap();
    let outcome = run_child("write", &db_path);
    assert_eq!(
        outcome, "WRITE_STORE_LOCKED",
        "a writer beside a reader of another process is told the store is locked"
    );

    drop(reader);
}

/// A reader of another process that lets go in time costs the writer a wait
/// and not its write. The lake is not said to be in use while it waits: the
/// writer lock is free between two tries.
#[test]
fn a_writer_waits_for_a_reader_of_another_process_to_let_go() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");
    drop(AnalyticsStore::open(&db_path).unwrap());
    let reader = AnalyticsStore::open_read_only(&db_path).unwrap();

    let outcomes = std::thread::scope(|scope| {
        let writers = ["write", "write-store"].map(|mode| {
            let db_path = &db_path;
            scope.spawn(move || run_child(mode, db_path))
        });
        // sleep: longer than an open for reading waits, shorter than one
        // for writing
        std::thread::sleep(std::time::Duration::from_secs(3));
        drop(reader);
        writers.map(|writer| writer.join().expect("the child ends"))
    });

    assert_eq!(outcomes, ["WRITE_OK", "WRITE_OK"]);
}

/// Take the writer lock beside a child that waits for a reader: the child
/// holds it for the moment of each of its tries.
fn between_two_tries(lake: &Path) -> tumult_lake::LakeLock {
    loop {
        if let Ok(lock) = tumult_lake::LakeLock::acquire(lake) {
            return lock;
        }
    }
}

/// A writer that waits for a reader waits for the next writer too, such as
/// one more run that ends: that one says that it holds the lake for one
/// write.
#[test]
fn a_writer_that_waits_for_a_reader_waits_for_a_writer_that_comes_between() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");
    drop(AnalyticsStore::open(&db_path).unwrap());
    let reader = AnalyticsStore::open_read_only(&db_path).unwrap();
    let second = std::time::Duration::from_secs(1);

    let outcome = std::thread::scope(|scope| {
        let writer = scope.spawn(|| run_child("write", &db_path));
        // sleep: the child has met the reader
        std::thread::sleep(3 * second);
        let between = between_two_tries(&db_path);
        std::fs::write(tumult_lake::lock_path(&db_path), "short").unwrap();
        drop(reader);
        // sleep: the child meets the writer lock
        std::thread::sleep(second);
        drop(between);
        writer.join().expect("the child ends")
    });

    assert_eq!(outcome, "WRITE_OK");
}

/// A tumultd that takes the lock while a writer waits for a reader stays, so
/// the wait ends and it is named.
#[test]
fn a_writer_that_waits_for_a_reader_names_a_daemon_that_comes_between() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");
    drop(AnalyticsStore::open(&db_path).unwrap());
    let reader = AnalyticsStore::open_read_only(&db_path).unwrap();
    let second = std::time::Duration::from_secs(1);

    std::thread::scope(|scope| {
        let writer = scope.spawn(|| run_child("write", &db_path));
        // sleep: the child has met the reader
        std::thread::sleep(2 * second);
        let daemon = between_two_tries(&db_path);
        let came = std::time::Instant::now();
        assert_eq!(writer.join().expect("the child ends"), "WRITE_LAKE_IN_USE");
        assert!(came.elapsed() < second, "{:?}", came.elapsed());
        drop(daemon);
    });
    drop(reader);
}

/// A process that holds the writer lock, as tumultd does, is named at once:
/// a command beside it does not wait.
#[test]
fn a_writer_does_not_wait_for_a_process_that_holds_the_writer_lock() {
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");
    let writer = AnalyticsStore::open(&db_path).unwrap();

    let started = std::time::Instant::now();
    let outcome = run_child("write", &db_path);

    assert_eq!(outcome, "WRITE_LAKE_IN_USE");
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
    drop(writer);
}

/// Only a lock conflict is a locked store: a store that is not there fails
/// with the error of `DuckDB`.
#[test]
fn a_missing_store_is_not_a_locked_store() {
    let dir = tempfile::TempDir::new().unwrap();
    match AnalyticsStore::open_read_only(&dir.path().join("missing.duckdb")) {
        Ok(_) => panic!("a missing store must not open"),
        Err(error) => assert!(matches!(error, AnalyticsError::DuckDb(_)), "{error}"),
    }
}

/// Only a lock is worth a wait: a file that is no lake is told at once.
#[test]
fn a_writer_does_not_wait_for_a_file_that_is_no_lake() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("no-lake.duckdb");
    std::fs::write(&path, "this is a plain text and no database at all").unwrap();

    let started = std::time::Instant::now();
    let refused = AnalyticsStore::open(&path).map(drop);

    assert!(
        matches!(refused, Err(AnalyticsError::DuckDb(_))),
        "{refused:?}"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// A command that waits for a reader takes the writer lock for the moment of
/// each try, and an older one says nothing of it. The check before a run is
/// not refused for that.
///
/// The test stands in for the command: it holds the lock, by a file of its
/// own, while a check makes its first tries. A refusal is a fault only when it
/// came sooner than a check waits for a holder that says nothing. A later one
/// says that this machine kept the test from letting go.
#[test]
fn a_check_passes_beside_a_writer_that_waits() {
    const WAITS: std::time::Duration = std::time::Duration::from_secs(3);
    const HELD: std::time::Duration = std::time::Duration::from_millis(50);
    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("analytics.duckdb");
    drop(AnalyticsStore::open(&db_path).unwrap());
    let lock_file = std::fs::File::options()
        .write(true)
        .open(tumult_lake::lock_path(&db_path))
        .unwrap();
    let mut passed_after_a_wait = 0;

    for round in 0..20 {
        lock_file.lock().unwrap();
        let (begins, begun) = std::sync::mpsc::channel();
        let (checked, took) = std::thread::scope(|scope| {
            let check = scope.spawn(|| {
                begins.send(()).unwrap();
                let begun = std::time::Instant::now();
                let checked = tumult_lake::LakeLock::check(&db_path);
                (checked, begun.elapsed())
            });
            begun.recv().unwrap();
            // sleep: the check meets the lock
            std::thread::sleep(HELD);
            lock_file.unlock().unwrap();
            check.join().unwrap()
        });

        assert!(
            checked.is_ok() || took >= WAITS,
            "{round}: refused after {took:?}"
        );
        passed_after_a_wait += usize::from(checked.is_ok() && took >= HELD / 2);
    }

    assert!(passed_after_a_wait > 0, "no check met the lock and passed");
}
