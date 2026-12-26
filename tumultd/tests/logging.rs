//! The daemon binary's logging contract: structured events on stderr,
//! nothing but command output on stdout.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

#[cfg(unix)]
mod ports;

/// Runs `tumultd import <missing file>` against a private store: a cheap
/// subcommand that logs nothing on its way to a fatal error.
fn failing_import(dir: &Path, format: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
    command
        .arg("import")
        .arg(dir.join("missing.csv"))
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("TUMULT_ENVIRONMENT")
        .env_remove("OTEL_SERVICE_NAME")
        .env_remove("OTEL_RESOURCE_ATTRIBUTES")
        .env_remove("KRONIKA_DB");
    if let Some(format) = format {
        command.env("TUMULT_LOG_FORMAT", format);
    }
    command.output().expect("run tumultd")
}

fn json_lines(stderr: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(|line| {
            serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("stderr line is not JSON ({e}): {line}"))
        })
        .collect()
}

#[test]
fn fatal_error_is_a_structured_event_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let output = failing_import(dir.path(), None);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stdout.is_empty(),
        "stdout carries only command output: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let events = json_lines(&output.stderr);
    let fatal = events.last().expect("at least one event");
    assert_eq!(fatal["event.name"], "process.fatal");
    assert_eq!(fatal["level"], "ERROR");
    assert_eq!(fatal["service.name"], "tumultd");
    let message = fatal["error.message"].as_str().unwrap();
    assert!(message.starts_with("import "), "{message}");
    assert!(message.contains("missing.csv"), "{message}");
    for event in &events {
        for key in ["timestamp", "level", "target", "message", "service.name"] {
            assert!(event.get(key).is_some(), "missing {key}: {event}");
        }
    }
}

#[test]
fn text_format_is_an_explicit_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let output = failing_import(dir.path(), Some("text"));

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let last = stderr.lines().last().expect("at least one line");
    assert!(serde_json::from_str::<Value>(last).is_err(), "{last}");
    assert!(
        last.contains("exiting because of an unrecoverable error"),
        "{last}"
    );
    assert!(last.contains("missing.csv"), "{last}");
}

#[test]
fn service_name_follows_the_otel_convention() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tumultd"))
        .arg("import")
        .arg(dir.path().join("missing.csv"))
        .env("TUMULT_LAKE_PATH", dir.path().join("lake.duckdb"))
        .env("OTEL_SERVICE_NAME", "tumultd-eu")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("KRONIKA_DB")
        .output()
        .expect("run tumultd");

    let events = json_lines(&output.stderr);
    assert_eq!(events.last().unwrap()["service.name"], "tumultd-eu");
}

/// A `tumultd serve` child that is killed if the test leaves it running.
#[cfg(unix)]
struct Daemon {
    process: Option<std::process::Child>,
    /// The file the daemon writes its log to.
    log: std::path::PathBuf,
}

#[cfg(unix)]
impl Daemon {
    /// Starts the daemon on a private store and free loopback ports and
    /// waits until it answers `/healthz`.
    fn start(dir: &Path) -> Self {
        Self::start_with(dir, &[])
    }

    /// [`Daemon::start`], with the variables `vars` set as well.
    fn start_with(dir: &Path, vars: &[(&str, &str)]) -> Self {
        let log = dir.join("tumultd.stderr");
        let child = serve_command(dir)
            .envs(vars.iter().copied())
            .stderr(std::fs::File::create(&log).expect("a log file"))
            .spawn()
            .expect("spawn tumultd");
        // Owned before waiting, so a daemon that never answers is killed.
        let mut daemon = Self {
            process: Some(child),
            log,
        };
        let process = daemon.process.as_mut().expect("daemon is running");
        let http_port = ports::http_port(&daemon.log, process);
        daemon.wait_until_healthy(http_port);
        daemon
    }

    /// Waits for `/healthz`. A daemon that has exited fails the test at once
    /// with what it wrote, rather than after the whole wait.
    fn wait_until_healthy(&mut self, http_port: u16) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while !is_healthy(http_port) {
            self.assert_running();
            assert!(
                std::time::Instant::now() < deadline,
                "tumultd did not answer /healthz"
            );
            // sleep: the interval of the bounded poll for /healthz
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    fn assert_running(&mut self) {
        let child = self.process.as_mut().expect("daemon is running");
        let ended = child.try_wait().expect("poll tumultd");
        assert!(
            ended.is_none(),
            "tumultd exited before it was healthy ({ended:?}): {}",
            std::fs::read_to_string(&self.log).unwrap_or_default()
        );
    }

    /// Sends SIGTERM and returns everything the daemon wrote.
    fn terminate(mut self) -> Output {
        let child = self.process.take().expect("daemon is running");
        let status = Command::new("kill")
            .arg(child.id().to_string())
            .status()
            .expect("run kill");
        assert!(status.success(), "kill failed");
        let mut output = child.wait_with_output().expect("wait for tumultd");
        output.stderr = std::fs::read(&self.log).expect("the log of tumultd");
        output
    }
}

#[cfg(unix)]
impl Drop for Daemon {
    fn drop(&mut self) {
        let Some(child) = self.process.as_mut() else {
            return;
        };
        // Best effort: the test is already failing when this runs.
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// `tumultd serve` on a private store under `dir`, on loopback ports that
/// the system picks, with no setting of the machine it runs on.
#[cfg(unix)]
fn serve_command(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
    command
        .arg("serve")
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env("KRONIKA_OTLP_GRPC_ADDR", ports::ANY)
        .env("KRONIKA_OTLP_HTTP_ADDR", ports::ANY)
        .env(
            "KRONIKA_METRICS_DIR",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../metrics"),
        )
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("TUMULT_ENVIRONMENT")
        .env_remove("OTEL_SERVICE_NAME")
        .env_remove("KRONIKA_DB")
        .env_remove("KRONIKA_INGEST_TOKEN")
        .env_remove("KRONIKA_TLS_CERT")
        .env_remove("KRONIKA_TLS_KEY")
        .env_remove("KRONIKA_SCORE_SNAPSHOT_INTERVAL")
        .env_remove("KRONIKA_REGISTER_RELOAD_INTERVAL")
        .env_remove("TUMULTD_FORECAST_URL")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command
}

#[cfg(unix)]
fn is_healthy(http_port: u16) -> bool {
    use std::io::{Read, Write};

    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", http_port)) else {
        return false;
    };
    let request = b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    if stream.write_all(request).is_err() {
        return false;
    }
    let mut response = String::new();
    // A reset connection reads as "not healthy yet".
    let _ = stream.read_to_string(&mut response);
    response.starts_with("HTTP/1.1 200")
}

/// The daemon exports its own log events to its own OTLP listener. A clean
/// stop must flush them while that listener still accepts, not after it is
/// gone: a late flush loses the events and logs an export error on every
/// shutdown.
#[cfg(unix)]
#[test]
fn clean_shutdown_reports_no_failed_telemetry_export() {
    let dir = tempfile::tempdir().unwrap();
    let output = Daemon::start(dir.path()).terminate();

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    let events = json_lines(&output.stderr);
    let unexpected: Vec<&Value> = events
        .iter()
        .filter(|event| {
            event["level"] == "ERROR"
                || event["target"]
                    .as_str()
                    .is_some_and(|target| target.starts_with("opentelemetry"))
        })
        .collect();
    assert!(unexpected.is_empty(), "{unexpected:#?}");
    assert_eq!(events.last().unwrap()["event.name"], "daemon.stopped");
    // No export error is only half of it: the events must have arrived.
    let ingested = ingested_log_bodies(&dir.path().join("lake.duckdb"));
    assert!(
        ingested
            .iter()
            .any(|body| body == "shutdown signal received"),
        "the daemon's last exported event is in its own store: {ingested:?}"
    );
}

/// The daemon exports its own telemetry to its own OTLP listener, so the
/// export must not begin before that listener is bound: on a slow start
/// (a large store to open, a loaded host) the first batches would find
/// nobody there, be lost, and log an export error. The bind guard is the
/// last step before the addresses are bound; its warning marks that point.
#[cfg(unix)]
#[test]
fn own_telemetry_export_begins_once_its_listener_is_bound() {
    let dir = tempfile::tempdir().unwrap();
    let output = Daemon::start(dir.path()).terminate();

    let events = json_lines(&output.stderr);
    let position = |name: &str| {
        events
            .iter()
            .position(|event| event["event.name"] == name)
            .unwrap_or_else(|| panic!("no {name} event in {events:#?}"))
    };
    assert!(
        position("auth.disabled.loopback") < position("otel.exporter.initialized"),
        "the exporters start after the bind guard: {events:#?}"
    );
}

/// The one event named `name` in `events`.
#[cfg(unix)]
fn event<'a>(events: &'a [Value], name: &str) -> &'a Value {
    let found: Vec<&Value> = events
        .iter()
        .filter(|event| event["event.name"] == name)
        .collect();
    let [one] = found[..] else {
        panic!("not one {name} event in {events:#?}");
    };
    one
}

/// A person who starts the daemon by hand reads what to open, and the one
/// setting that is missing.
#[cfg(unix)]
#[test]
fn the_start_says_what_to_open_and_that_it_does_not_know_where_it_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut daemon = Daemon::start(dir.path());
    let port = ports::http_port(&daemon.log, daemon.process.as_mut().unwrap());
    let output = daemon.terminate();

    let events = json_lines(&output.stderr);
    let ready = event(&events, "daemon.ready");
    assert_eq!(ready["url.full"], format!("http://127.0.0.1:{port}/"));
    assert_eq!(event(&events, "environment.not_set")["level"], "WARN");

    let dir = tempfile::tempdir().unwrap();
    let output = Daemon::start_with(dir.path(), &[("TUMULT_ENVIRONMENT", "dev")]).terminate();
    let events = json_lines(&output.stderr);
    assert!(
        events
            .iter()
            .all(|event| event["event.name"] != "environment.not_set"),
        "{events:#?}"
    );
}

/// A number in a log event is a JSON number and a value that is not set
/// is left out: never the debug text of an option, as `Some(86400)`.
#[cfg(unix)]
#[test]
fn the_score_jobs_event_logs_numbers_and_leaves_out_what_is_not_set() {
    let dir = tempfile::tempdir().unwrap();
    let output = Daemon::start(dir.path()).terminate();
    let events = json_lines(&output.stderr);
    let enabled = event(&events, "score.jobs.enabled");
    assert_eq!(enabled["score.snapshot.interval_s"], 86_400, "{enabled}");
    assert_eq!(enabled["score.reload.interval_s"], 60, "{enabled}");
    let path = enabled["file.path"].as_str().expect("the org file path");
    assert!(path.ends_with("org.yaml"), "{enabled}");
    assert!(!path.starts_with("Some("), "{enabled}");

    let dir = tempfile::tempdir().unwrap();
    let off = [
        ("KRONIKA_SCORE_SNAPSHOT_INTERVAL", "off"),
        ("KRONIKA_REGISTER_RELOAD_INTERVAL", "0"),
    ];
    let output = Daemon::start_with(dir.path(), &off).terminate();
    let events = json_lines(&output.stderr);
    let enabled = event(&events, "score.jobs.enabled");
    assert!(
        enabled.get("score.snapshot.interval_s").is_none(),
        "{enabled}"
    );
    assert!(
        enabled.get("score.reload.interval_s").is_none(),
        "{enabled}"
    );
}

/// A forecast URL the daemon can never use stops the start before the
/// daemon binds an address or starts its own telemetry: the fatal event
/// names the setting and comes first, with no export error before it.
#[cfg(unix)]
#[test]
fn a_bad_forecast_url_stops_the_start_before_anything_is_bound() {
    let dir = tempfile::tempdir().unwrap();
    let output = serve_command(dir.path())
        .env("TUMULTD_FORECAST_URL", "ftp://x")
        .output()
        .expect("run tumultd");

    assert_eq!(output.status.code(), Some(1));
    let events = json_lines(&output.stderr);
    let names: Vec<&str> = events
        .iter()
        .filter_map(|event| event["event.name"].as_str())
        .collect();
    assert_eq!(names.last(), Some(&"process.fatal"), "{events:#?}");
    let fatal = events.last().unwrap();
    let message = fatal["error.message"].as_str().unwrap();
    assert!(message.starts_with("TUMULTD_FORECAST_URL: "), "{message}");
    for late in ["auth.disabled.loopback", "otel.exporter.initialized"] {
        assert!(
            !names.contains(&late),
            "{late} before the refusal: {events:#?}"
        );
    }
    let exporters: Vec<&Value> = events
        .iter()
        .filter(|event| {
            event["target"]
                .as_str()
                .is_some_and(|target| target.starts_with("opentelemetry"))
        })
        .collect();
    assert!(exporters.is_empty(), "{exporters:#?}");
}

/// The bodies of the log events the daemon ingested from itself, read from
/// its store once it has exited and released it.
#[cfg(unix)]
fn ingested_log_bodies(store: &Path) -> Vec<String> {
    let rows = tumult_lake::Store::open(store)
        .expect("open the stopped daemon's store")
        .read_only()
        .expect("read the store")
        .query_json_rows("SELECT body FROM logs WHERE service_name = 'tumultd'")
        .expect("query the ingested logs");
    rows.iter()
        .filter_map(|row| row["body"].as_str().map(str::to_owned))
        .collect()
}
