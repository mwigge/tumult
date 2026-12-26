//! One writer per lake, across processes.
//!
//! A process that holds a writer of the lake keeps every other process
//! from writing it, the way the daemon does. These tests re-exec this
//! test binary as a second process (via [`std::env::current_exe`]): a
//! lock only shows between processes.

#![cfg(feature = "duckdb")]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

use tumult_lake::{
    lock_path, AnalyticsError, AnalyticsStore, Hold, LakeLock, LockError, Store, StoreError,
};

/// Env var carrying the child's mode: `hold`, `hold-for-one-write`, `write`, `write-analytics`,
/// `read` or `read-on-and-on`.
const CHILD_MODE: &str = "TUMULT_WRITER_LOCK_MODE";
/// Env var carrying the lake path the child opens.
const CHILD_LAKE: &str = "TUMULT_WRITER_LOCK_LAKE";
/// Prefix the child prints its outcome under, for the parent to parse.
const MARK: &str = "WRITER_LOCK_CHILD::";

/// Open the lake at `path` as the daemon does: a writer it keeps, and a
/// reader of its own opened and closed beside it, as for an API request.
fn hold_like_the_daemon(path: &Path) -> (Store, tumult_lake::Writer) {
    let store = Store::open(path).expect("the holder opens the lake");
    let writer = store.writer().expect("the holder writes the lake");
    drop(store.read_only().expect("the holder reads the lake"));
    (store, writer)
}

/// The outcome of a write open of a [`Store`], as the child prints it.
fn store_outcome<T>(opened: Result<T, StoreError>) -> String {
    match opened {
        Ok(_) => "WRITE_OK".to_string(),
        Err(StoreError::WriterLock(LockError::InUse(e))) => format!("LAKE_IN_USE::{e}"),
        Err(e) => format!("WRITE_ERR::{e}"),
    }
}

/// The outcome of a write open of an [`AnalyticsStore`], as the child
/// prints it.
fn analytics_outcome<T>(opened: Result<T, AnalyticsError>) -> String {
    match opened {
        Ok(_) => "WRITE_OK".to_string(),
        Err(AnalyticsError::WriterLock(LockError::InUse(e))) => format!("LAKE_IN_USE::{e}"),
        Err(e) => format!("WRITE_ERR::{e}"),
    }
}

/// Child entrypoint. During a normal `cargo test` run [`CHILD_MODE`] is
/// unset, so this returns at once. When a test re-execs this binary with
/// the env vars set, it does what the mode says and prints the outcome.
#[test]
fn writer_lock_child() {
    let Some(mode) = std::env::var_os(CHILD_MODE) else {
        return;
    };
    let lake = std::env::var_os(CHILD_LAKE).expect("the child is given a lake");
    let lake = Path::new(&lake);
    let outcome = match mode.to_str().expect("a mode in UTF-8") {
        "hold" => {
            let held = hold_like_the_daemon(lake);
            println!("{MARK}HELD");
            // Hold the lake until the parent closes stdin, or kills this
            // process.
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).expect("read stdin");
            drop(held);
            "RELEASED".to_string()
        }
        "hold-for-one-write" => {
            let held = Store::open_to_write(lake, Hold::OneWrite).expect("the lake opens");
            println!("{MARK}HELD");
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).expect("read stdin");
            drop(held);
            "RELEASED".to_string()
        }
        "write" => store_outcome(Store::open(lake)),
        "write-analytics" => analytics_outcome(AnalyticsStore::open_for_one_write(lake)),
        "read" => match Store::at(lake).read_only() {
            Ok(reader) => {
                let rows = reader
                    .query_json_rows("SELECT count(*) AS n FROM experiments")
                    .expect("a reader can query");
                format!("READ_OK::{}", rows[0]["n"])
            }
            Err(e) => format!("READ_ERR::{e}"),
        },
        "read-on-and-on" => {
            let (stop, stopped) = std::sync::mpsc::channel::<()>();
            std::thread::spawn(move || {
                std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).expect("read stdin");
                drop(stop);
            });
            let mut reader = Store::at(lake).read_only().expect("the lake opens");
            println!("{MARK}HELD");
            // Each read is over in less than a second, and the next one starts at once.
            while stopped.recv_timeout(std::time::Duration::from_millis(700))
                == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                drop(reader);
                reader = Store::at(lake).read_only().expect("the lake opens again");
            }
            "RELEASED".to_string()
        }
        other => panic!("unknown child mode: {other}"),
    };
    println!("{MARK}{outcome}");
    assert!(!outcome.is_empty(), "the child names its outcome");
}

fn child(mode: &str, lake: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("current test exe"));
    command
        .args(["--exact", "writer_lock_child", "--nocapture"])
        .env(CHILD_MODE, mode)
        .env(CHILD_LAKE, lake);
    command
}

/// The first outcome the child printed on `stdout`.
fn next_outcome(stdout: impl BufRead) -> String {
    stdout
        .lines()
        .map(|line| line.expect("child stdout"))
        .find_map(|line| line.split_once(MARK).map(|(_, token)| token.to_string()))
        .unwrap_or_else(|| panic!("the child printed no {MARK} marker"))
}

/// Run the child in `mode` against `lake` to its end; its outcome.
fn run_child(mode: &str, lake: &Path) -> String {
    let output = child(mode, lake).output().expect("spawn the child");
    next_outcome(output.stdout.as_slice())
}

/// A second process that holds the lake like the daemon, until it is
/// released or killed.
struct Holder {
    process: Child,
    stdout: BufReader<ChildStdout>,
}

impl Holder {
    fn start(lake: &Path) -> Self {
        Self::start_as("hold", lake)
    }

    fn start_as(mode: &str, lake: &Path) -> Self {
        let mut process = child(mode, lake)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn the holder");
        let mut stdout = BufReader::new(process.stdout.take().expect("holder stdout"));
        assert_eq!(
            next_outcome(&mut stdout),
            "HELD",
            "the holder holds the lake"
        );
        Self { process, stdout }
    }

    /// Close the holder's stdin: it drops the lake and exits.
    fn release(mut self) {
        drop(self.process.stdin.take());
        assert_eq!(next_outcome(&mut self.stdout), "RELEASED");
        assert!(self.process.wait().expect("the holder exits").success());
    }

    /// Kill the holder, as a crash or `kill -9` ends the daemon.
    fn kill(mut self) {
        self.process.kill().expect("kill the holder");
        self.process.wait().expect("the holder is gone");
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        // A test that failed early: leave no holder behind.
        if self.process.try_wait().is_ok_and(|status| status.is_none()) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

/// The open was refused with the typed error, and the error names the
/// lake.
fn assert_refused(outcome: &str, lake: &Path) {
    assert!(
        outcome.starts_with("LAKE_IN_USE::") && outcome.contains(&lake.display().to_string()),
        "a second writer of {} is refused: {outcome}",
        lake.display()
    );
}

#[test]
fn a_second_writer_process_is_refused_while_the_daemon_holds_the_lake() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let held = hold_like_the_daemon(&lake);

    assert_refused(&run_child("write", &lake), &lake);
    assert_refused(&run_child("write-analytics", &lake), &lake);

    drop(held);
    assert_eq!(run_child("write", &lake), "WRITE_OK");
}

#[test]
fn a_reader_process_works_beside_the_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let held = hold_like_the_daemon(&lake);

    assert_eq!(run_child("read", &lake), "READ_OK::0");

    drop(held);
}

#[test]
fn the_lock_is_gone_when_the_holder_exits() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let holder = Holder::start(&lake);

    assert_refused(&store_outcome(Store::open(&lake)), &lake);

    holder.release();
    assert!(Store::open(&lake).is_ok(), "the lake is free again");
}

#[test]
fn a_killed_holder_leaves_a_lock_file_that_blocks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let holder = Holder::start(&lake);
    assert_refused(&analytics_outcome(AnalyticsStore::open(&lake)), &lake);

    holder.kill();

    assert!(
        dir.path().join("lake.duckdb.lock").is_file(),
        "the killed holder left its lock file"
    );
    assert!(
        AnalyticsStore::open(&lake).is_ok(),
        "the stale file blocks nothing"
    );
}

#[test]
fn a_lake_with_two_writers_in_one_process_stays_held_until_the_last_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let store = Store::open(&lake).unwrap();
    let first = store.writer().unwrap();
    let second = store.writer().unwrap();

    drop(second);
    assert_refused(&run_child("write", &lake), &lake);

    drop(first);
    assert_eq!(run_child("write", &lake), "WRITE_OK");
}

#[test]
fn a_check_refuses_a_lake_that_another_process_holds_and_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let holder = Holder::start(&lake);

    let in_use = LakeLock::check(&lake).expect_err("another process holds the lake");

    assert_eq!(in_use.lake, lake);
    holder.release();
    assert!(LakeLock::check(&lake).is_ok(), "the lake is free again");
}

#[test]
fn a_check_lets_go_of_the_lock_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");

    assert!(LakeLock::check(&lake).is_ok(), "the lake is free");

    assert_eq!(run_child("write", &lake), "WRITE_OK");
}

#[test]
fn a_check_passes_a_lake_this_process_holds() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let held = hold_like_the_daemon(&lake);

    let checked = LakeLock::check(&lake);

    assert!(checked.is_ok(), "{checked:?}");
    drop(held);
}

/// The process that opened the lake for one write is waited for, by a writer
/// and by the check before a run.
#[test]
fn a_writer_and_a_check_wait_for_a_process_that_holds_the_lake_for_one_write() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let holder = Holder::start_as("hold-for-one-write", &lake);

    std::thread::scope(|scope| {
        let writers =
            ["write", "write-analytics"].map(|mode| scope.spawn(|| run_child(mode, &lake)));
        let check = scope.spawn(|| LakeLock::check(&lake));
        // sleep: longer than a holder that says nothing is waited for
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(!check.is_finished(), "the check waits");
        holder.release();
        assert!(check.join().unwrap().is_ok());
        for writer in writers {
            assert_eq!(writer.join().unwrap(), "WRITE_OK");
        }
    });
}

/// A writer that was killed leaves its word behind and no lock. The word
/// hides no daemon that comes after it.
#[test]
fn the_word_of_a_killed_writer_blocks_nothing_and_hides_no_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let mut holder = Holder::start_as("hold-for-one-write", &lake);
    holder.process.kill().unwrap();
    holder.process.wait().unwrap();
    let word = || std::fs::read_to_string(lock_path(&lake)).unwrap();
    assert_eq!(word(), "short", "the word stays");

    assert_eq!(run_child("write", &lake), "WRITE_OK");
    std::fs::write(lock_path(&lake), "short").unwrap();
    let daemon = Holder::start(&lake);
    assert_eq!(word(), "long", "the daemon writes over the word");
    let started = std::time::Instant::now();
    assert_refused(&run_child("write", &lake), &lake);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    daemon.release();
}

/// A program that reads on and on leaves the lake for a moment only, between
/// two reads. A writer that waits gets its turn all the same.
#[test]
fn a_writer_gets_its_turn_beside_a_process_that_reads_on_and_on() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    drop(Store::open(&lake).unwrap());
    let reader = Holder::start_as("read-on-and-on", &lake);

    for mode in ["write", "write-analytics"] {
        let started = std::time::Instant::now();
        assert_eq!(run_child(mode, &lake), "WRITE_OK", "{mode}");
        // One read, and the time to start the process.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{mode}: {:?}",
            started.elapsed()
        );
    }
    reader.release();
}

/// The file in which a waiting writer asks for its turn.
fn turn_file(lake: &Path) -> std::path::PathBuf {
    lake.with_extension("duckdb.turn")
}

/// A writer behind a reader asks for its turn for as long as it waits, so
/// that the next readers let it go first.
#[test]
fn a_writer_that_waits_for_a_reader_asks_for_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    drop(Store::open(&lake).unwrap());
    let reads = Store::at(&lake);
    let reader = reads.read_only().unwrap();
    let mut writer = child("write", &lake)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let is_asked = || {
        let file = std::fs::File::open(turn_file(&lake)).ok()?;
        let refused = file.try_lock().err()?;
        Some(matches!(refused, std::fs::TryLockError::WouldBlock))
    };
    while is_asked() != Some(true) {
        let asks = std::time::Instant::now() < end && writer.try_wait().unwrap().is_none();
        if !asks {
            writer.kill().unwrap();
            writer.wait().unwrap();
            panic!("the writer waits and does not ask for its turn");
        }
        // sleep: between two looks at the file of the writer
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(reader);

    let done = writer.wait_with_output().unwrap();
    assert!(done.status.success());
    assert_eq!(next_outcome(done.stdout.as_slice()), "WRITE_OK");
    assert_eq!(is_asked(), None, "no one waits any more");
}

/// How long it takes to open the lake to read it.
fn time_to_read(lake: &Path) -> std::time::Duration {
    let started = std::time::Instant::now();
    drop(Store::at(lake).read_only().expect("the lake opens"));
    started.elapsed()
}

/// A writer that waits holds a reader up for a short time only, and one that
/// was killed not at all: the system took its lock.
#[test]
fn a_reader_lets_a_writer_go_first_for_a_short_time_only() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    drop(Store::open(&lake).unwrap());
    let second = std::time::Duration::from_secs(1);

    let waits = std::fs::File::create(turn_file(&lake)).unwrap();
    assert!(time_to_read(&lake) < second, "no one waits");
    waits.try_lock_shared().unwrap();
    let held_up = time_to_read(&lake);
    assert!(held_up >= 2 * second && held_up < 6 * second, "{held_up:?}");

    // A process that reads already does not stop itself.
    let reads = Store::at(&lake);
    waits.unlock().unwrap();
    let first = reads.read_only().unwrap();
    waits.try_lock_shared().unwrap();
    assert!(time_to_read(&lake) < second);
    drop((first, waits));
}

/// A pipe in the place of that file holds no reader up.
#[cfg(unix)]
#[test]
fn a_reader_does_not_wait_at_a_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    drop(Store::open(&lake).unwrap());
    let made = Command::new("mkfifo").arg(turn_file(&lake)).status();
    assert!(made.unwrap().success());

    // In a child: a reader that waits at the pipe waits for good.
    let mut reader = child("read", &lake).stdout(Stdio::null()).spawn().unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while reader.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > end {
            reader.kill().unwrap();
            reader.wait().unwrap();
            panic!("the reader waits at the pipe");
        }
        // sleep: between two looks at a process that ends
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
