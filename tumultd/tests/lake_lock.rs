//! One writer per lake: a running daemon keeps every other process from
//! writing its lake, and readers still work beside it.
//!
//! The daemon is the real `tumultd serve`, in a process of its own, on a
//! lake in a temporary folder and on loopback ports.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use tumult_lake::{LockError, Store, StoreError};

mod ports;

/// What the error of a refused write says.
const IN_USE: &str = "in use by another Tumult process";

/// `tumultd` with `args`, on the lake in `dir` and with a clean environment.
fn tumultd(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
    command
        .args(args)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env("KRONIKA_METRICS_DIR", dir.join("metrics"))
        .env("KRONIKA_LAKE_INTERVAL", "off")
        .env("KRONIKA_OTLP_GRPC_ADDR", ports::ANY)
        .env("KRONIKA_OTLP_HTTP_ADDR", ports::ANY)
        .env_remove("KRONIKA_DB")
        .env_remove("KRONIKA_INGEST_TOKEN")
        .env_remove("KRONIKA_REPORT_INTERVAL")
        .env_remove("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
        .env_remove("KRONIKA_BOOTSTRAP_TOKEN")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .env_remove("RUST_LOG");
    command
}

/// A plain HTTP GET on loopback; the whole answer.
fn http_get(port: u16, path: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

/// A running `tumultd serve`.
struct Daemon {
    process: Child,
}

impl Daemon {
    /// Start the daemon on the lake in `dir` and wait until it serves.
    fn start(dir: &Path) -> Self {
        std::fs::create_dir_all(dir.join("metrics")).expect("a metrics folder");
        let log = dir.join("tumultd.stderr");
        let process = tumultd(dir, &["serve"])
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).expect("a file for the daemon stderr"))
            .spawn()
            .expect("start tumultd");
        let mut daemon = Self { process };
        let port = ports::http_port(&log, &mut daemon.process);
        let deadline = Instant::now() + Duration::from_secs(60);
        // An API request opens a reader of the daemon's own, as the web UI
        // does all the time.
        while !http_get(port, "/api/experiments").is_ok_and(|a| a.contains(" 200 OK")) {
            let ended = daemon.process.try_wait().expect("the daemon process");
            let written = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(
                ended.is_none(),
                "the daemon ended with {ended:?}: {written}"
            );
            assert!(
                Instant::now() < deadline,
                "the daemon did not serve within 60 s: {written}"
            );
            // sleep: poll interval of a bounded wait for the daemon to serve.
            std::thread::sleep(Duration::from_millis(100));
        }
        daemon
    }

    /// Kill the daemon, as a crash or `kill -9` ends it.
    fn kill(mut self) {
        self.process.kill().expect("kill the daemon");
        self.process.wait().expect("the daemon is gone");
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Cleanup of a test: a daemon that is gone already is fine.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A CSV of one span, for `tumultd import`.
fn one_span(dir: &Path) -> PathBuf {
    let csv = dir.join("spans.csv");
    std::fs::write(&csv, "trace_id,span_id,span_name\nt1,s1,imported\n").expect("a CSV");
    csv
}

#[test]
fn a_running_daemon_refuses_a_second_writer() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let daemon = Daemon::start(dir.path());

    let csv = one_span(dir.path());
    let import = tumultd(dir.path(), &["import", csv.to_str().unwrap()])
        .output()
        .expect("run tumultd import");
    assert!(
        !import.status.success() && stderr(&import).contains(IN_USE),
        "import beside the daemon: {}",
        stderr(&import)
    );
    let admin = tumultd(dir.path(), &["create-admin"])
        .output()
        .expect("run tumultd create-admin");
    assert!(
        !admin.status.success() && stderr(&admin).contains("POST /api/users"),
        "create-admin beside the daemon: {}",
        stderr(&admin)
    );
    match Store::open(&lake) {
        Ok(_) => panic!("a second writer process opened the daemon's lake"),
        Err(e) => assert!(
            matches!(&e, StoreError::WriterLock(LockError::InUse(in_use)) if in_use.lake == lake),
            "{e}"
        ),
    }

    drop(daemon);
}

#[test]
fn a_second_daemon_on_the_same_lake_exits_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let first = Daemon::start(dir.path());

    let mut second = tumultd(dir.path(), &["serve"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start a second tumultd");
    let deadline = Instant::now() + Duration::from_secs(30);
    let exited = loop {
        if let Some(status) = second.try_wait().expect("the second daemon") {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = second.kill();
            break None;
        }
        // sleep: poll interval of a bounded wait for the second daemon.
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut error = String::new();
    second
        .stderr
        .take()
        .expect("second daemon stderr")
        .read_to_string(&mut error)
        .expect("read stderr");
    second.wait().expect("the second daemon is gone");

    assert!(
        exited.is_some_and(|status| !status.success()) && error.contains(IN_USE),
        "the second daemon exits with the lock error: {exited:?} {error}"
    );
    drop(first);
}

#[test]
fn readers_work_beside_the_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let daemon = Daemon::start(dir.path());

    let reader = Store::at(&lake).read_only().expect("a reader opens");
    let rows = reader
        .query_json_rows("SELECT count(*) AS n FROM experiments")
        .expect("a reader queries");
    assert_eq!(rows[0]["n"], 0);
    drop(reader);

    drop(daemon);
}

#[test]
fn a_killed_daemon_leaves_the_lake_free() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let daemon = Daemon::start(dir.path());
    assert!(Store::open(&lake).is_err(), "the daemon holds the lake");

    daemon.kill();

    assert!(
        dir.path().join("lake.duckdb.lock").is_file(),
        "the killed daemon left its lock file"
    );
    let csv = one_span(dir.path());
    let import = tumultd(dir.path(), &["import", csv.to_str().unwrap()])
        .output()
        .expect("run tumultd import");
    assert!(import.status.success(), "{}", stderr(&import));
}

/// The file of one run, for `tumultd import`.
fn one_run(dir: &Path, id: &str) -> PathBuf {
    let status = tumult_core::types::ExperimentStatus::Completed;
    let run = tumult_lake::duckdb_store::sample_journal(id, status);
    let file = dir.join(format!("{id}.json"));
    std::fs::write(&file, serde_json::to_string(&run).expect("a journal")).expect("a file");
    file
}

/// Two commands that each write one thing wait for each other: neither is
/// the daemon, and both let go soon.
#[test]
fn imports_that_start_at_once_are_all_stored() {
    let dir = tempfile::tempdir().unwrap();
    for round in 0..3 {
        let imports: Vec<Child> = (0..4)
            .map(|n| {
                let file = one_run(dir.path(), &format!("run-{round}-{n}"));
                tumultd(dir.path(), &["import", file.to_str().unwrap()])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .expect("start tumultd import")
            })
            .collect();
        for import in imports {
            let ended = import.wait_with_output().expect("the import ends");
            assert!(ended.status.success(), "{}", stderr(&ended));
        }
    }
    let lake = Store::at(&dir.path().join("lake.duckdb"));
    let runs = lake
        .read_only()
        .unwrap()
        .query_json_rows("SELECT count(*) AS n FROM experiments")
        .unwrap();
    assert_eq!(runs[0]["n"], 12);
}

/// The word of a short writer that was killed hides no daemon: it is named
/// at once.
#[test]
fn a_daemon_is_named_at_once_although_a_killed_writer_left_its_word() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    std::fs::write(tumult_lake::lock_path(&lake), "short").unwrap();
    let daemon = Daemon::start(dir.path());

    let csv = one_span(dir.path());
    let started = Instant::now();
    let import = tumultd(dir.path(), &["import", csv.to_str().unwrap()])
        .output()
        .expect("run tumultd import");

    assert!(stderr(&import).contains(IN_USE), "{}", stderr(&import));
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(daemon);
}
