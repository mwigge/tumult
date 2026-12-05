//! A run that was meant to be stored and was not. The journal is still
//! written, one plain line on stderr says what was not stored, why and
//! where the journal is, and the run exits 1. A run that stores nothing on
//! purpose exits 0.
//!
//! The runs are real: the binary runs `sh` steps on a state file, with a
//! private home and lake. Nothing here goes beyond loopback.
#![cfg(unix)]

mod lab;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Output;
use std::sync::{Arc, Mutex};

use lab::{experiment, fatal_error, heal, inject, leave_marker, reads, Lab};

/// What the line of a run that was not stored starts with.
const NOT_STORED: &str = "the run was not stored";

/// A lab with an experiment whose method is `method`, and a plain file
/// where the folder of the lake would be: no lake can be made there.
fn lab_with_a_blocked_lake(method: &str) -> Lab {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("not-a-dir"), "a plain file\n").expect("a plain file");
    std::fs::write(
        lab.path("experiment.toon"),
        experiment(method, &leave_marker()),
    )
    .expect("experiment");
    lab
}

/// `tumult run` of the experiment of `lab` into the lake under the plain
/// file, with `more` arguments.
fn run_into_the_blocked_lake(lab: &Lab, more: &[&str]) -> Output {
    let mut args = vec!["run", "experiment.toon", "--journal-path", "journal.toon"];
    args.extend_from_slice(more);
    lab.command(&args)
        .env("TUMULT_LAKE_PATH", lab.path("not-a-dir/lake.duckdb"))
        .env_remove("TUMULT_CLICKHOUSE_URL")
        .output()
        .expect("run tumult")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The lines of stderr that say the run was not stored and are no log
/// event: what the binary says to a person.
fn not_stored_lines(output: &Output) -> Vec<String> {
    stderr(output)
        .lines()
        .filter(|line| serde_json::from_str::<serde_json::Value>(line).is_err())
        .filter(|line| line.starts_with(NOT_STORED))
        .map(str::to_string)
        .collect()
}

/// The one plain line that says the run was not stored.
fn not_stored_line(output: &Output) -> String {
    let lines = not_stored_lines(output);
    assert_eq!(
        lines.len(),
        1,
        "one plain line says the run was not stored: {}",
        stderr(output)
    );
    lines[0].clone()
}

#[test]
fn a_run_whose_lake_cannot_be_made_exits_1_and_says_why_and_where_its_journal_is() {
    let lab = lab_with_a_blocked_lake(&[inject(), heal()].concat());

    let output = run_into_the_blocked_lake(&lab, &[]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Status: Completed"), "{stdout}");
    assert!(!stdout.contains("Ingested"), "{stdout}");
    assert_eq!(output.status.code(), Some(1), "{stdout}{}", stderr(&output));
    let line = not_stored_line(&output);
    let lake = lab.path("not-a-dir/lake.duckdb");
    assert!(line.contains(&lake.display().to_string()), "{line}");
    assert!(line.ends_with("Its journal is at journal.toon"), "{line}");
    assert!(
        lab.path("journal.toon").is_file(),
        "the journal is still written"
    );
}

#[test]
fn a_run_that_deviated_and_was_not_stored_says_both_and_exits_1() {
    let lab = lab_with_a_blocked_lake(&[inject(), reads("during", "ok"), heal()].concat());

    let output = run_into_the_blocked_lake(&lab, &[]);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let line = not_stored_line(&output);
    assert!(line.contains("not-a-dir"), "{line}");
    let error = fatal_error(&output.stderr);
    assert!(error.contains("Deviated"), "{error}");
}

#[test]
fn a_run_that_prints_its_journal_as_json_prints_it_also_when_it_was_not_stored() {
    let lab = lab_with_a_blocked_lake(&[inject(), heal()].concat());

    let output = run_into_the_blocked_lake(&lab, &["--output-format", "json"]);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let journal: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("the journal as JSON on stdout");
    let written = lab.journal(&output);
    assert_eq!(journal["experiment_id"], written.experiment_id.as_str());
    not_stored_line(&output);
}

#[test]
fn a_run_that_stores_nothing_on_purpose_exits_0() {
    let lab = lab_with_a_blocked_lake(&[inject(), heal()].concat());

    for more in [
        &["--no-ingest", "--force"][..],
        &["--baseline-mode", "only", "--force"],
    ] {
        let output = run_into_the_blocked_lake(&lab, more);

        assert_eq!(
            output.status.code(),
            Some(0),
            "{more:?}: {}",
            stderr(&output)
        );
        assert!(
            not_stored_lines(&output).is_empty(),
            "{more:?}: {}",
            stderr(&output)
        );
    }
}

/// A daemon on loopback that refuses every request with 403 and the error
/// body of tumultd, and notes the request line of each.
struct RefusingDaemon {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl RefusingDaemon {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&seen);
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                if let Some(request) = refuse(connection) {
                    noted.lock().expect("the list").push(request);
                }
            }
        });
        Self { url, seen }
    }

    /// Whether a request with this request line reached the daemon.
    fn saw(&self, request: &str) -> bool {
        self.seen
            .lock()
            .expect("the list")
            .iter()
            .any(|line| line.starts_with(request))
    }
}

/// Read one request from `connection` and answer it with 403; its request
/// line. A request that cannot be read is not noted, and the test that
/// waits for it fails.
fn refuse(connection: TcpStream) -> Option<String> {
    let mut reader = BufReader::new(connection);
    let mut request = String::new();
    reader.read_line(&mut request).ok()?;
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok()?;
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let answer = r#"{"error":"insufficient role"}"#;
    let mut connection = reader.into_inner();
    write!(
        connection,
        "HTTP/1.1 403 Forbidden\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
        answer.len()
    )
    .ok()?;
    Some(request.trim_end().to_string())
}

#[test]
fn a_run_the_daemon_refuses_is_not_written_to_the_lake_and_exits_1() {
    let daemon = RefusingDaemon::start();
    let lab = Lab::with_state("ok");
    std::fs::write(
        lab.path("experiment.toon"),
        experiment(&[inject(), heal()].concat(), &leave_marker()),
    )
    .expect("experiment");

    let output = lab
        .command(&["run", "experiment.toon", "--journal-path", "journal.toon"])
        .env("TUMULT_DAEMON_URL", &daemon.url)
        .env("TUMULT_DAEMON_TOKEN", "kro_a-viewer-token")
        .env_remove("TUMULT_DAEMON_CA_FILE")
        .env_remove("TUMULT_CLICKHOUSE_URL")
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        daemon.saw("POST /api/import/journal"),
        "{}",
        stderr(&output)
    );
    let line = not_stored_line(&output);
    assert!(line.contains("403 Forbidden"), "{line}");
    assert!(line.contains("insufficient role"), "{line}");
    assert!(line.ends_with("Its journal is at journal.toon"), "{line}");
    assert!(
        !lab.path("lake.duckdb").exists(),
        "a journal the daemon refused went to the local lake"
    );
    assert!(lab.path("journal.toon").is_file(), "the journal is written");
}
