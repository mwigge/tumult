//! `tumult roi import`, `remove` and `reconcile` against a real daemon API
//! on loopback: the router
//! of the daemon over a lake in a temp dir, with its single writer and a
//! function register of one legal entity. The command runs as the real
//! `tumult` binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use serde_json::Value;
use tumult_lake::Store;

const LEI: &str = "529900T8BM49AURSDO55";

/// The org file of the test daemon: one legal entity and one function.
const ORG_FILE: &str = "nodes:
  - {name: platform, kind: domain}
legal_entities:
  - {lei: 529900T8BM49AURSDO55, name: Demo Bank, profile: full}
functions:
  - {id: cif-0001, name: Payments, tier: critical, org_unit: platform}
";

/// The register of information of the reader tests, as a folder.
fn package_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tumult-compliance/tests/fixtures/roi/package")
}

/// The daemon of a test: its API on a loopback port, over a lake of its own.
struct Daemon {
    base: String,
    dir: tempfile::TempDir,
    ingest: tumult_ingest::IngestWriter,
    runtime: tokio::runtime::Runtime,
}

impl Daemon {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let db_path = dir.path().join("lake.duckdb");
        Store::open(&db_path).expect("a new lake");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let (base, ingest) = runtime.block_on(serve(dir.path(), db_path));
        let daemon = Self {
            base,
            dir,
            ingest,
            runtime,
        };
        let declared = tumult_compliance::dora::register::parse(ORG_FILE).expect("a register");
        daemon.write(move |w| {
            w.sync_ict_register(&declared.ict, 1)
                .map_err(|e| e.to_string())
        });
        daemon
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// `tumult` with `args` against this daemon, with a home of its own.
    fn tumult(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tumult"))
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.dir.path())
            .env("TUMULT_LAKE_PATH", self.path("cli-lake.duckdb"))
            .env("TUMULT_DAEMON_URL", &self.base)
            .env_remove("TUMULT_DAEMON_TOKEN")
            .env_remove("RUST_LOG")
            .env_remove("TUMULT_LOG_FORMAT")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .output()
            .expect("run tumult")
    }

    /// Run one write on the lake through the single writer of the daemon.
    fn write(&self, f: impl FnOnce(&tumult_lake::Writer) -> Result<(), String> + Send + 'static) {
        self.runtime
            .block_on(self.ingest.write(tumult_ingest::Batch::Exec(Box::new(f))))
            .expect("a write");
    }

    /// The imports the lake keeps, by id.
    fn kept(&self) -> Vec<String> {
        Store::at(&self.path("lake.duckdb"))
            .read_only()
            .expect("a reader")
            .roi_imports(None)
            .expect("the imports")
            .into_iter()
            .map(|kept| kept.import.import_id)
            .collect()
    }
}

/// Serve the daemon API over the lake at `db_path`; its base URL and its
/// single writer.
async fn serve(dir: &Path, db_path: PathBuf) -> (String, tumult_ingest::IngestWriter) {
    let ingest =
        tumult_ingest::IngestWriter::spawn(Store::at(&db_path).writer().expect("a writer"), 16).0;
    let reports = dir.join("reports");
    std::fs::create_dir_all(&reports).expect("reports dir");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let org = tumult_compliance::OrgTree::from_yaml(ORG_FILE).expect("an org tree");
    let state = tumult_api::ApiState::new(
        db_path,
        metrics,
        reports,
        llm,
        org,
        Some(ingest.clone()),
        None,
        None,
        false,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        axum::serve(listener, tumult_api::router(state))
            .await
            .expect("the API serves");
    });
    (format!("http://{addr}"), ingest)
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Assert that `output` is a success and give its stdout.
fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        stdout(output),
        stderr(output)
    );
    stdout(output)
}

/// A folder imports as one package, and the same folder again is a
/// duplicate: it packs to the same bytes. Sent again, it is the register
/// in force again.
#[test]
fn a_package_folder_imports_once_and_again_is_a_duplicate() {
    let daemon = Daemon::start();
    let folder = package_folder();
    let folder = folder.to_str().expect("a UTF-8 path");

    let first = ok(&daemon.tumult(&["roi", "import", folder]));
    let again = ok(&daemon.tumult(&["roi", "import", folder]));

    let kept = daemon.kept();
    let id = &kept[0];
    assert_eq!(kept, [id.clone(), id.clone()]);
    assert_eq!(
        first,
        format!(
            "package.zip imported for {LEI} as {id}\n\
             it is the register in force\n\
             scope IND, reference date 2026-12-31, module dora/4.0\n\
             rows: b_06.01 2, b_05.01 2, b_02.02 2, b_07.01 1\n\
             personal data removed from 3 rows\n\
             not kept: b_01.01.csv\n"
        )
    );
    assert!(
        again.starts_with(&format!(
            "package.zip was imported for {LEI} before, as {id}: no row added, sent again now\n\
             it is the register in force\n"
        )),
        "{again}"
    );
}

/// An import that is not in force says which one is. Removing an import
/// says which register is in force after it.
#[test]
fn an_import_says_which_register_is_in_force_and_a_removed_one_says_what_is_left() {
    let daemon = Daemon::start();
    let folder = package_folder();
    ok(&daemon.tumult(&["roi", "import", folder.to_str().expect("a UTF-8 path")]));
    let table = folder.join("reports/b_06.01.csv");
    let table = table.to_str().expect("a UTF-8 path");

    let not_in_force = ok(&daemon.tumult(&["roi", "import", table, "--lei", LEI]));
    let kept = daemon.kept();
    let (package, loose) = (&kept[0], &kept[1]);
    let removed = ok(&daemon.tumult(&["roi", "remove", package]));
    let last = ok(&daemon.tumult(&["roi", "remove", loose]));
    let unknown = daemon.tumult(&["roi", "remove", "no-such-import"]);

    assert!(
        not_in_force.starts_with(&format!(
            "b_06.01.csv imported for {LEI} as {loose}\n\
             not in force: import {package} (package.zip, reference date 2026-12-31) is the \
             register in force\n"
        )),
        "{not_in_force}"
    );
    assert_eq!(
        removed,
        format!(
            "removed import {package} of {LEI}\n\
             the register in force is now import {loose} (b_06.01.csv, reference date -)\n"
        )
    );
    assert_eq!(
        last,
        format!("removed import {loose} of {LEI}\nno register of {LEI} is imported now\n")
    );
    assert!(!unknown.status.success());
    let said = stderr(&unknown);
    assert!(
        said.contains("no register of information was imported as no-such-import"),
        "{said}"
    );
    assert!(daemon.kept().is_empty());
}

#[test]
fn a_table_file_imports_for_the_lei_it_is_given_and_prints_its_warnings() {
    let daemon = Daemon::start();
    std::fs::write(
        daemon.path("b_06.01.csv"),
        "c0010,c0020,c0030,c0040,c0050,c0060,c0070,c0080,c0090,c0100\n\
         F1,eba_TA:x28,Payments,529900T8BM49AURSDO55,eba_BT:x30,,2026-09-01,2,1,eba_ZZ:x793\n",
    )
    .expect("a file");

    let output = ok(&daemon.tumult(&["roi", "import", "b_06.01.csv", "--lei", LEI]));

    let id = &daemon.kept()[0];
    assert_eq!(
        output,
        format!(
            "b_06.01.csv imported for {LEI} as {id}\n\
             it is the register in force\n\
             scope -, reference date -, module -\n\
             rows: b_06.01 1, b_05.01 0, b_02.02 0, b_07.01 0\n\
             warning: b_06.01.csv line 2: c0050 'eba_BT:x30' is not a criticality of the EBA list\n"
        )
    );
}

#[test]
fn the_answer_prints_as_json() {
    let daemon = Daemon::start();
    let folder = package_folder();

    let output = ok(&daemon.tumult(&[
        "roi",
        "import",
        folder.to_str().expect("a UTF-8 path"),
        "--json",
    ]));

    let answer: Value = serde_json::from_str(&output).expect("JSON");
    assert_eq!(answer["outcome"], "created");
    assert_eq!(answer["lei"], LEI);
    assert_eq!(answer["file_name"], "package.zip");
    assert_eq!(answer["skipped"], serde_json::json!(["b_01.01.csv"]));
}

#[test]
fn a_refused_file_fails_with_the_reason_of_the_daemon_and_nothing_is_kept() {
    let daemon = Daemon::start();
    std::fs::write(daemon.path("b_06.01.csv"), "c0010,c0040\nF1,x\n").expect("a file");

    let output = daemon.tumult(&["roi", "import", "b_06.01.csv"]);

    assert!(!output.status.success());
    let said = stderr(&output);
    assert!(
        said.contains("a table file does not name its legal entity: give its LEI"),
        "{said}"
    );
    assert!(daemon.kept().is_empty());
}

#[cfg(unix)]
#[test]
fn a_folder_with_a_symbolic_link_is_refused_before_anything_is_sent() {
    let daemon = Daemon::start();
    let folder = daemon.path("package");
    std::fs::create_dir_all(folder.join("reports")).expect("a folder");
    std::fs::copy(
        package_folder().join("reports/b_06.01.csv"),
        folder.join("reports/b_06.01.csv"),
    )
    .expect("a copy");
    std::os::unix::fs::symlink("/etc/passwd", folder.join("reports/b_07.01.csv")).expect("a link");

    let output = daemon.tumult(&["roi", "import", "package", "--lei", LEI]);

    assert!(!output.status.success());
    let said = stderr(&output);
    assert!(
        said.contains(
            "'reports/b_07.01.csv' is a symbolic link; a package holds files and folders only"
        ),
        "{said}"
    );
    assert!(daemon.kept().is_empty());
}

// `tumult roi reconcile`: the register in force, set against the peers
// the functions reach, as the daemon reconciles it.

/// A span of `payments-api`, the service of `cif-0001` by its telemetry:
/// its server span, or with `peer` a call to that peer, which sends no
/// span of its own.
fn payments_span(peer: Option<&str>) -> tumult_lake::SpanRow {
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("a clock after 1970")
            .as_nanos(),
    )
    .expect("a time in range");
    tumult_lake::SpanRow {
        ts_ns: now - 60_000_000_000,
        trace_id: "trace-payments".into(),
        span_id: peer.map_or_else(|| "span-payments".into(), |p| format!("client-{p}")),
        parent_span_id: peer.map(|_| "span-payments".into()),
        span_name: "call".into(),
        span_kind: if peer.is_some() { "Client" } else { "Server" }.into(),
        duration_ns: 1_000_000,
        status_code: "Ok".into(),
        status_message: String::new(),
        service_name: "payments-api".into(),
        service_version: Some("1.0.0".into()),
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some("payments".into()),
        target_technology: Some("http".into()),
        target_environment: Some("prod".into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: peer
            .map(|p| vec![("peer.service".to_string(), p.to_string())])
            .unwrap_or_default(),
        resource_attrs: vec![("ict.entity.id".into(), "cif-0001".into())],
        events: "[]".into(),
    }
}

#[test]
fn the_reconciliation_prints_each_peer_a_function_reaches_and_whether_the_register_covers_it() {
    let daemon = Daemon::start();
    let folder = package_folder();
    ok(&daemon.tumult(&["roi", "import", folder.to_str().expect("a UTF-8 path")]));
    let spans = vec![payments_span(None), payments_span(Some("payments-db"))];
    daemon.write(move |w| w.insert_spans(&spans).map_err(|e| e.to_string()));

    let answer: Value =
        serde_json::from_str(&ok(&daemon.tumult(&["roi", "reconcile", "--json"]))).expect("JSON");
    let text = ok(&daemon.tumult(&["roi", "reconcile", "--lei", LEI]));

    let id = &daemon.kept()[0];
    let peer = &answer["reconciliations"][0]["peers"][0];
    assert_eq!(peer["peer"], "payments-db", "{answer}");
    let risk = peer["risk_id"].as_str().expect("a risk id");
    assert_eq!(
        text,
        format!(
            "{LEI}: the register of 2026-12-31, import {id}\n\
             \x20 payments-db: not in the register, risk {risk}; reached by cif-0001 (critical)\n\
             1 of 1 peers not in the register\n"
        )
    );
}

#[test]
fn with_no_register_imported_nothing_is_reconciled() {
    let daemon = Daemon::start();

    let text = ok(&daemon.tumult(&["roi", "reconcile"]));

    assert_eq!(
        text,
        "no register of information is imported, so nothing is reconciled\n"
    );
}
