//! One writer per lake: a running daemon keeps every other process from
//! writing its lake, and readers still work beside it.
//!
//! The daemon is the real `tumultd serve`, in a process of its own, on a
//! lake in a temporary folder and on loopback ports.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use tumult_lake::{LockError, Store, StoreError};

/// What the error of a refused write says.
const IN_USE: &str = "in use by another Tumult process";

/// A loopback port nobody listens on right now.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
        .port()
}

/// `tumultd` with `args`, on the lake in `dir` and with a clean environment.
fn tumultd(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
    command
        .args(args)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env("KRONIKA_METRICS_DIR", dir.join("metrics"))
        .env("KRONIKA_LAKE_INTERVAL", "off")
        .env(
            "KRONIKA_OTLP_GRPC_ADDR",
            format!("127.0.0.1:{}", free_port()),
        )
        .env(
            "KRONIKA_OTLP_HTTP_ADDR",
            format!("127.0.0.1:{}", free_port()),
        )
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

/// How often a daemon is started on fresh ports. A port that was free
/// when the test picked it can be taken by another process before the
/// daemon binds it.
const START_TRIES: u32 = 5;

/// What a daemon writes when one of its ports was taken.
const PORT_TAKEN: &str = "Address already in use";

/// A running `tumultd serve`.
struct Daemon {
    process: Child,
}

impl Daemon {
    /// Start the daemon on the lake in `dir` and wait until it serves. A
    /// start that lost a port to another process is tried again on new
    /// ports.
    fn start(dir: &Path) -> Self {
        std::fs::create_dir_all(dir.join("metrics")).expect("a metrics folder");
        let mut tries = 1;
        loop {
            match Self::try_start(dir) {
                Ok(daemon) => return daemon,
                Err(written) if written.contains(PORT_TAKEN) && tries < START_TRIES => {
                    tries += 1;
                }
                Err(written) => panic!("the daemon exited before it served: {written}"),
            }
        }
    }

    /// Start the daemon once and wait until it serves. When it exits
    /// first, what it wrote to stderr.
    fn try_start(dir: &Path) -> Result<Self, String> {
        let http_port = free_port();
        let stderr_path = dir.join("tumultd.stderr");
        let stderr = std::fs::File::create(&stderr_path).expect("a file for the daemon stderr");
        let process = tumultd(dir, &["serve"])
            .env("KRONIKA_OTLP_HTTP_ADDR", format!("127.0.0.1:{http_port}"))
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .expect("start tumultd");
        let mut daemon = Self { process };
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            // An API request opens a reader of the daemon's own, as the
            // web UI does all the time.
            if http_get(http_port, "/api/experiments").is_ok_and(|a| a.contains(" 200 OK")) {
                return Ok(daemon);
            }
            if let Some(status) = daemon.process.try_wait().expect("the daemon process") {
                let written = std::fs::read_to_string(&stderr_path).unwrap_or_default();
                return Err(format!("{status}: {written}"));
            }
            assert!(
                Instant::now() < deadline,
                "the daemon did not serve within 60 s: {}",
                std::fs::read_to_string(&stderr_path).unwrap_or_default()
            );
            // sleep: poll interval of a bounded wait for the daemon to serve.
            std::thread::sleep(Duration::from_millis(100));
        }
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
