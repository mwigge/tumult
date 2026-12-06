//! `tumult` against a daemon that serves TLS with a certificate from a
//! private CA made in the test. The daemon is the routers of `tumultd`
//! over a lake in a temp dir: its API on HTTPS and its OTLP/gRPC ingest on
//! TLS, both on loopback. The commands run as the real `tumult` binary.
#![cfg(unix)]

mod lab;

use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use lab::{experiment, heal, inject, leave_marker, with_block, Lab};
use serde_json::Value;
use tumult_test_utils::{TestCa, TestCaFiles};

/// The paths of the requests that reached the API.
type Seen = Arc<Mutex<Vec<String>>>;

/// A daemon over TLS, on loopback ports, over a lake of its own.
struct TlsDaemon {
    /// The base URL of its API, `https://...`.
    api: String,
    /// Its OTLP/gRPC endpoint, `https://...`.
    otlp: String,
    ca_pem: String,
    seen: Seen,
    dir: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
}

impl TlsDaemon {
    /// A daemon whose certificate names `names` and nothing else.
    fn start(names: &[&str]) -> Self {
        Self::start_with(TestCa::new(names))
    }

    /// A daemon that serves the certificate of `ca`.
    fn start_with(ca: TestCa) -> Self {
        // The test binary links both rustls providers; the daemon uses
        // aws-lc-rs, as tumultd does.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let dir = tempfile::tempdir().expect("temp dir");
        let files = ca.write_to(dir.path());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let seen = Seen::default();
        let (api, otlp) = runtime.block_on(serve(dir.path(), &files, Arc::clone(&seen)));
        Self {
            api,
            otlp,
            ca_pem: ca.ca_pem,
            seen,
            dir,
            runtime,
        }
    }

    /// The PEM file of the CA that signed the certificate of the daemon.
    fn ca_file(&self) -> PathBuf {
        self.dir.path().join("ca.pem")
    }

    /// Whether a request for `path` reached the API.
    fn saw(&self, path: &str) -> bool {
        self.seen
            .lock()
            .expect("the list")
            .iter()
            .any(|p| p == path)
    }

    /// `GET path` from the API, as a client that trusts the CA.
    fn get(&self, path: &str) -> Value {
        let url = format!("{}{path}", self.api);
        let ca = reqwest::Certificate::from_pem(self.ca_pem.as_bytes()).expect("the CA");
        self.runtime.block_on(async move {
            reqwest::Client::builder()
                .add_root_certificate(ca)
                .build()
                .expect("a client")
                .get(&url)
                .send()
                .await
                .expect("an answer")
                .json()
                .await
                .expect("JSON")
        })
    }
}

/// Note the path of `request`, then pass it on.
async fn record(State(seen): State<Seen>, request: Request, next: Next) -> Response {
    seen.lock()
        .expect("the list")
        .push(request.uri().path().to_string());
    next.run(request).await
}

/// Serve the API over HTTPS and the OTLP/gRPC ingest over TLS, as tumultd
/// does with `KRONIKA_TLS_CERT` and `KRONIKA_TLS_KEY`, over a new lake in
/// `dir`. Their base URLs.
async fn serve(dir: &Path, files: &TestCaFiles, seen: Seen) -> (String, String) {
    let db_path = dir.join("lake.duckdb");
    let store = tumult_lake::Store::open(&db_path).expect("a new lake");
    let ingest = tumult_ingest::IngestWriter::spawn(store.writer().expect("a writer"), 64).0;
    let reports = dir.join("reports");
    std::fs::create_dir_all(&reports).expect("reports dir");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        db_path,
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
        Some(ingest.clone()),
        None,
        None,
        true,
    );
    let app = tumult_api::router(state).layer(axum::middleware::from_fn_with_state(seen, record));
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(&files.cert, &files.key)
        .await
        .expect("the certificate and key");
    let api = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let api_addr = api.local_addr().expect("an address");
    let api = axum_server::from_tcp_rustls(api.into_std().expect("a std listener"), tls)
        .expect("an HTTPS server");
    tokio::spawn(async move {
        api.serve(app.into_make_service_with_connect_info::<std::net::SocketAddr>())
            .await
            .expect("the API serves");
    });

    let cert_pem = std::fs::read(&files.cert).expect("the certificate");
    let key_pem = std::fs::read(&files.key).expect("the key");
    let grpc_tls = tumult_ingest::listener::tls_config(&cert_pem, &key_pem).expect("gRPC TLS");
    let grpc = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let otlp_addr = grpc.local_addr().expect("an address");
    let incoming = tumult_ingest::listener::incoming(
        grpc,
        tumult_ingest::listener::ConnectionLimits::default(),
        tumult_ingest::listener::Access::Open,
    )
    .with_tls(grpc_tls);
    let router = tumult_ingest::grpc::router_with_token(ingest, None);
    tokio::spawn(async move {
        router
            .serve_with_incoming(incoming)
            .await
            .expect("the ingest serves");
    });
    (
        format!("https://{api_addr}"),
        format!("https://{otlp_addr}"),
    )
}

/// `tumult` with `args` in `lab`, sent to `daemon`, trusting the CA file
/// `ca` when there is one.
fn tumult(lab: &Lab, daemon: &TlsDaemon, ca: Option<&Path>, args: &[&str]) -> Output {
    let mut command = lab.command(args);
    command
        .env("TUMULT_DAEMON_URL", &daemon.api)
        .env_remove("TUMULT_DAEMON_TOKEN")
        .env_remove("TUMULT_DAEMON_CA_FILE")
        .env_remove("OTEL_EXPORTER_OTLP_CERTIFICATE")
        .env_remove("OTEL_EXPORTER_OTLP_HEADERS");
    if let Some(ca) = ca {
        command.env("TUMULT_DAEMON_CA_FILE", ca);
    }
    command.output().expect("run tumult")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The run of `id` in the list of the daemon, once it satisfies `done`.
fn wait_for_run(daemon: &TlsDaemon, id: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let list = daemon.get("/api/experiments");
        let run = list["experiments"]
            .as_array()
            .and_then(|runs| runs.iter().find(|run| run["id"] == id))
            .cloned();
        if let Some(run) = run.filter(&done) {
            return run;
        }
        assert!(Instant::now() < deadline, "not there in 30 s: {list}");
        // sleep: poll interval, bounded by the deadline above
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_run_against_a_tls_daemon_with_a_private_ca_stores_its_journal_and_spans_there() {
    let daemon = TlsDaemon::start(&["127.0.0.1"]);
    let lab = Lab::with_state("ok");
    let target = "target:\n  system: lab-target\n  technology: file\n  environment: lab\n";
    let definition = with_block(
        &experiment(&[inject(), heal()].concat(), &leave_marker()),
        target,
    );
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");

    let output = lab
        .command(&["run", "experiment.toon", "--journal-path", "journal.toon"])
        .env("TUMULT_DAEMON_URL", &daemon.api)
        .env("TUMULT_DAEMON_CA_FILE", daemon.ca_file())
        .env("OTEL_EXPORTER_OTLP_ENDPOINT", &daemon.otlp)
        .env("OTEL_EXPORTER_OTLP_CERTIFICATE", daemon.ca_file())
        .env_remove("TUMULT_DAEMON_TOKEN")
        .env_remove("OTEL_EXPORTER_OTLP_HEADERS")
        .output()
        .expect("run tumult");

    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{printed}{}",
        stderr(&output)
    );
    let via = format!(
        "Ingested into persistent analytics store via daemon ({})",
        daemon.api
    );
    assert!(printed.contains(&via), "{printed}{}", stderr(&output));
    assert!(
        !lab.path("lake.duckdb").exists(),
        "the journal went to the local lake"
    );
    assert!(daemon.saw("/api/import/journal"));
    assert!(daemon.saw("/api/perf/lab-target/version"));
    // The spans came over OTLP/gRPC with TLS: the run is no longer a
    // journal alone.
    let id = lab.journal(&output).experiment_id;
    let run = wait_for_run(&daemon, &id, |run| run["journal_only"] == false);
    assert!(run["trace_id"].is_string(), "{run}");
}

#[test]
fn every_command_that_asks_the_daemon_reaches_it_over_tls_with_the_ca_file() {
    let daemon = TlsDaemon::start(&["127.0.0.1"]);
    let lab = Lab::with_state("ok");
    let ca = daemon.ca_file();
    let commands: [(&[&str], &str); 4] = [
        (&["gate", "lab-target", "--json"], "/api/gate/lab-target"),
        (&["perf", "lab-target", "--json"], "/api/perf/lab-target"),
        (&["manual", "list"], "/api/manual/experiments"),
        (&["topology", "suggest"], "/api/topology/suggest"),
    ];
    for (args, path) in commands {
        let output = tumult(&lab, &daemon, Some(&ca), args);
        assert!(daemon.saw(path), "{args:?}: {}", stderr(&output));
        assert!(
            !stderr(&output).contains("certificate"),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn a_daemon_certificate_from_an_unknown_ca_is_refused_with_the_reason() {
    let daemon = TlsDaemon::start(&["127.0.0.1"]);
    let lab = Lab::with_state("ok");

    let output = tumult(&lab, &daemon, None, &["gate", "lab-target"]);

    let why = stderr(&output);
    assert_ne!(output.status.code(), Some(0), "{why}");
    assert!(why.contains("UnknownIssuer"), "{why}");
    assert!(
        why.contains("not signed by a CA this client trusts"),
        "{why}"
    );
    assert!(why.contains("TUMULT_DAEMON_CA_FILE"), "{why}");
    assert!(!daemon.saw("/api/gate/lab-target"));
}

#[test]
fn a_self_signed_daemon_certificate_marked_as_a_ca_is_refused_with_the_fix() {
    let daemon = TlsDaemon::start_with(TestCa::self_signed_marked_as_ca(&["127.0.0.1"]));
    let lab = Lab::with_state("ok");

    let output = tumult(
        &lab,
        &daemon,
        Some(&daemon.ca_file()),
        &["gate", "lab-target"],
    );

    let why = stderr(&output);
    assert_ne!(output.status.code(), Some(0), "{why}");
    assert!(why.contains("CaUsedAsEndEntity"), "{why}");
    assert!(why.contains("is marked as a CA"), "{why}");
    assert!(why.contains("basicConstraints=critical,CA:FALSE"), "{why}");
    assert!(!daemon.saw("/api/gate/lab-target"));
}

#[test]
fn a_daemon_certificate_for_another_host_is_refused_with_the_reason() {
    let daemon = TlsDaemon::start(&["localhost"]);
    let lab = Lab::with_state("ok");

    let output = tumult(
        &lab,
        &daemon,
        Some(&daemon.ca_file()),
        &["gate", "lab-target"],
    );

    let why = stderr(&output);
    assert_ne!(output.status.code(), Some(0), "{why}");
    assert!(why.contains("not valid for name"), "{why}");
    assert!(
        why.contains("does not name the host of the daemon URL"),
        "{why}"
    );
    assert!(!daemon.saw("/api/gate/lab-target"));
}

#[test]
fn a_ca_file_that_cannot_be_used_is_named_in_the_error() {
    let daemon = TlsDaemon::start(&["127.0.0.1"]);
    let lab = Lab::with_state("ok");
    let not_pem = lab.path("not.pem");
    std::fs::write(&not_pem, "not a certificate\n").expect("a file");
    let missing = lab.path("missing.pem");

    for (ca, reason) in [
        (&missing, "cannot read"),
        (&not_pem, "holds no PEM certificate"),
    ] {
        let output = tumult(&lab, &daemon, Some(ca), &["gate", "lab-target"]);

        let why = stderr(&output);
        assert_ne!(output.status.code(), Some(0), "{why}");
        assert!(why.contains("TUMULT_DAEMON_CA_FILE"), "{why}");
        assert!(why.contains(&ca.display().to_string()), "{why}");
        assert!(why.contains(reason), "{why}");
    }
    assert!(!daemon.saw("/api/gate/lab-target"));
}

#[test]
fn a_run_that_cannot_trust_its_daemon_is_not_written_to_the_lake_and_exits_1() {
    let daemon = TlsDaemon::start(&["127.0.0.1"]);
    let lab = Lab::with_state("ok");
    std::fs::write(
        lab.path("experiment.toon"),
        experiment(&[inject(), heal()].concat(), &leave_marker()),
    )
    .expect("experiment");
    let missing = lab.path("missing.pem");

    // No CA file: the daemon certificate is refused. A CA file that cannot
    // be read: the journal is never sent.
    for (ca, reason) in [
        (None, "UnknownIssuer"),
        (Some(missing.as_path()), "cannot read"),
    ] {
        let output = tumult(
            &lab,
            &daemon,
            ca,
            &[
                "run",
                "experiment.toon",
                "--journal-path",
                "journal.toon",
                "--force",
            ],
        );

        let why = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{why}");
        let line = why
            .lines()
            .find(|line| line.starts_with("the run was not stored"))
            .unwrap_or_else(|| panic!("no line says the run was not stored: {why}"));
        assert!(line.contains(reason), "{line}");
        assert!(line.ends_with("Its journal is at journal.toon"), "{line}");
        assert!(
            !lab.path("lake.duckdb").exists(),
            "the journal went to the local lake: {why}"
        );
    }
    assert!(!daemon.saw("/api/import/journal"));
}

#[test]
fn the_target_version_request_says_why_the_daemon_certificate_was_refused() {
    let daemon = TlsDaemon::start(&["127.0.0.1"]);
    let lab = Lab::with_state("ok");
    let target = "target:\n  system: lab-target\n  technology: file\n  environment: lab\n";
    let definition = with_block(
        &experiment(&[inject(), heal()].concat(), &leave_marker()),
        target,
    );
    std::fs::write(lab.path("experiment.toon"), definition).expect("experiment");

    let output = tumult(
        &lab,
        &daemon,
        None,
        &[
            "run",
            "experiment.toon",
            "--journal-path",
            "journal.toon",
            "--no-ingest",
        ],
    );

    let why = stderr(&output);
    let unresolved: Vec<Value> = why
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["message"] == "experiment.target_version_unresolved")
        .collect();
    assert_eq!(unresolved.len(), 1, "{why}");
    let error = unresolved[0]["error"].as_str().expect("an error");
    assert!(error.contains("UnknownIssuer"), "{error}");
    assert!(error.contains("TUMULT_DAEMON_CA_FILE"), "{error}");
}
