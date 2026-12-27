//! `tumult incident` against a real daemon API on loopback: the router of
//! the daemon over a lake in a temp dir, with its single writer and a
//! function register of one legal entity. The commands run as the real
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
  - {lei: 529900T8BM49AURSDO55, name: Demo Firm, profile: full}
functions:
  - {id: cif-0001, name: Payments, tier: critical, org_unit: platform}
";

/// One incident with an initial report, a description and a record.
const TUMULT_FILE: &str = r#"{
  "format": "tumult.incidents/v1",
  "lei": "529900T8BM49AURSDO55",
  "period": {"from": "2026-01-01", "to": "2026-12-31"},
  "incidents": [{
    "reports": [{
      "submitted_at": "2026-03-02T12:30:00Z",
      "its": {
        "1.1": "initial_notification",
        "1.8": "kim@example.com",
        "2.1": "INC-1",
        "2.4": "Card payments failed."
      },
      "records": [{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}]
    }]
  }]
}"#;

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
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.dir.path())
            .env("TUMULT_LAKE_PATH", self.path("cli-lake.duckdb"))
            .env("TUMULT_DAEMON_URL", &self.base)
            .env_remove("TUMULT_DAEMON_TOKEN")
            .env_remove("RUST_LOG")
            .env_remove("TUMULT_LOG_FORMAT")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT");
        command
    }

    fn tumult(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run tumult")
    }

    /// `tumult` with `args`, sending `token` to the daemon.
    fn tumult_as(&self, token: &str, args: &[&str]) -> Output {
        self.command(args)
            .env("TUMULT_DAEMON_TOKEN", token)
            .output()
            .expect("run tumult")
    }

    /// Run one write on the lake through the single writer of the daemon.
    fn write(&self, f: impl FnOnce(&tumult_lake::Writer) -> Result<(), String> + Send + 'static) {
        self.runtime
            .block_on(self.ingest.write(tumult_ingest::Batch::Exec(Box::new(f))))
            .expect("a write");
    }

    /// A user with `role` and a `kro_` token for it; the token.
    fn user_with_token(&self, username: &str, role: &str) -> String {
        let user = tumult_lake::UserRow {
            id: format!("u-{username}"),
            username: username.into(),
            password_hash: tumult_auth::hash_password("a long test password").expect("a hash"),
            role: role.into(),
            must_change: false,
            disabled: false,
            created_at_ns: 1,
        };
        let token = tumult_auth::new_token();
        let row = tumult_lake::TokenRow {
            id: format!("t-{username}"),
            user_id: user.id.clone(),
            name: username.into(),
            token_hash: tumult_auth::sha256_hex(&token),
            created_at_ns: 1,
            last_used_at_ns: None,
            revoked: false,
            expires_at_ns: None,
            kind: tumult_lake::TOKEN_FOR_API.into(),
            environment: None,
        };
        self.write(move |w| {
            w.create_user(&user).map_err(|e| e.to_string())?;
            w.create_token(&row).map_err(|e| e.to_string())
        });
        token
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

fn json_of(output: &Output) -> Value {
    let text = ok(output);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// A fixture of the adapters, copied into the folder of the daemon as `name`.
fn copy_fixture(daemon: &Daemon, fixture: &str, name: &str) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tumult-core/tests/fixtures/incidents")
        .join(fixture);
    std::fs::copy(&from, daemon.path(name))
        .unwrap_or_else(|e| panic!("copy {}: {e}", from.display()));
}

#[test]
fn an_import_prints_what_it_did_with_each_incident_and_again_says_duplicate() {
    let daemon = Daemon::start();
    std::fs::write(daemon.path("incidents.json"), TUMULT_FILE).expect("a file");
    let import = ["incident", "import", "incidents.json", "--format", "tumult"];

    let not_kept = "not kept: 1.8 (personal or security data that Tumult does not store)";

    let first = ok(&daemon.tumult(&import));
    let again = ok(&daemon.tumult(&import));
    let shown = ok(&daemon.tumult(&["incident", "show", LEI, "INC-1"]));

    assert_eq!(first, format!("{LEI} INC-1: created\n{not_kept}\n"));
    assert_eq!(again, format!("{LEI} INC-1: duplicate\n{not_kept}\n"));
    assert!(
        shown.ends_with(
            "fields:\n  \
             1.1: initial_notification\n  \
             2.1: INC-1\n  \
             2.4: Card payments failed.\n\
             records:\n  \
             2026-03-02T08:20:00Z  failed over to site B\n"
        ),
        "{shown}"
    );
}

#[test]
fn link_and_unlink_change_the_links_of_a_kept_incident_and_say_what_they_did() {
    let daemon = Daemon::start();
    std::fs::write(daemon.path("incidents.json"), TUMULT_FILE).expect("a file");
    let not_kept = "not kept: 1.8 (personal or security data that Tumult does not store)";
    let unmatched = "warning: test 'db-failover' matches no run or manual record yet: a test \
                     link names an experiment by its title, and the incident closes once a \
                     run of that title passes";

    let imported = ok(&daemon.tumult(&[
        "incident",
        "import",
        "incidents.json",
        "--format",
        "tumult",
        "--link",
        "test=db-failover",
    ]));
    let again = ok(&daemon.tumult(&["incident", "link", LEI, "INC-1", "test=db-failover"]));
    let function = ok(&daemon.tumult(&["incident", "link", LEI, "INC-1", "function=cif-0001"]));
    let shown = ok(&daemon.tumult(&["incident", "show", LEI, "INC-1"]));
    let unlinked = ok(&daemon.tumult(&["incident", "unlink", LEI, "INC-1", "test=db-failover"]));
    let gone = ok(&daemon.tumult(&["incident", "unlink", LEI, "INC-1", "test=db-failover"]));
    let unknown = daemon.tumult(&["incident", "link", LEI, "INC-1", "function=cif-9999"]);
    let shapeless = daemon.tumult(&["incident", "link", LEI, "INC-1", "cif-0001"]);
    let after = ok(&daemon.tumult(&["incident", "show", LEI, "INC-1"]));

    assert_eq!(
        imported,
        format!("{LEI} INC-1: created\n{not_kept}\n{unmatched}\n")
    );
    assert_eq!(
        again,
        format!("{LEI} INC-1: test=db-failover linked already\n{unmatched}\n")
    );
    assert_eq!(function, format!("{LEI} INC-1: function=cif-0001 linked\n"));
    assert!(
        shown.contains("links: test db-failover, function cif-0001\n"),
        "{shown}"
    );
    assert_eq!(
        unlinked,
        format!("{LEI} INC-1: test=db-failover unlinked\n")
    );
    assert_eq!(
        gone,
        format!("{LEI} INC-1: test=db-failover was not linked\n")
    );
    assert_eq!(unknown.status.code(), Some(1), "{}", stdout(&unknown));
    assert!(
        stderr(&unknown).contains(
            "function 'cif-9999' is not in the register of the legal entity \
             529900T8BM49AURSDO55: link one of its functions (cif-0001)"
        ),
        "{}",
        stderr(&unknown)
    );
    assert_eq!(shapeless.status.code(), Some(1), "{}", stdout(&shapeless));
    assert!(
        stderr(&shapeless)
            .contains("link 'cif-0001' is not KIND=TARGET, such as function=cif-0001"),
        "{}",
        stderr(&shapeless)
    );
    assert!(after.contains("links: function cif-0001\n"), "{after}");
}

#[test]
fn a_file_with_no_incident_prints_its_period() {
    let daemon = Daemon::start();
    let none = format!(
        r#"{{"format": "tumult.incidents/v1", "lei": "{LEI}",
            "period": {{"from": "2026-01-01", "to": "2026-06-30"}}, "incidents": []}}"#
    );
    std::fs::write(daemon.path("none.json"), none).expect("a file");

    let printed = ok(&daemon.tumult(&["incident", "import", "none.json", "--format", "tumult"]));

    assert_eq!(
        printed,
        format!("{LEI}: no incident from 2026-01-01 to 2026-06-30\n")
    );
}

#[test]
fn a_report_to_fi_is_imported_with_its_links_and_read_back_by_list_and_show() {
    let daemon = Daemon::start();
    copy_fixture(&daemon, "fi-se-v2/initial.json", "initial.json");
    copy_fixture(&daemon, "fi-se-v2/reclassified.json", "reclassified.json");
    ok(&daemon.tumult(&[
        "incident",
        "import",
        "reclassified.json",
        "--format",
        "fi-se-v2",
    ]));

    let answer = json_of(&daemon.tumult(&[
        "incident",
        "import",
        "initial.json",
        "--format",
        "fi-se-v2",
        "--submitted-at",
        "2026-03-02T12:30:00Z",
        "--link",
        "function=cif-0001",
        "--link",
        "test=db-failover",
        "--json",
    ]));
    let list = ok(&daemon.tumult(&["incident", "list"]));
    let shown = ok(&daemon.tumult(&["incident", "show", LEI, "INC-2026-042"]));
    let as_json = json_of(&daemon.tumult(&["incident", "list", "--lei", LEI, "--json"]));

    assert_eq!(answer["source_format"], "fi-se-v2");
    assert_eq!(answer["imports"][0]["incidents"][0]["outcome"], "created");
    assert_eq!(
        list,
        format!(
            "Incidents of {LEI}: 2\n\
             INC-2026-042  initial  major  2026-03-02T12:30:00Z  function cif-0001, test \
             db-failover\n\
             INC-2026-077  reclassified  not major  2026-05-12T23:59:59Z  -\n"
        )
    );
    assert!(
        shown.starts_with(&format!(
            "INC-2026-042 of {LEI}\n\
             stage: initial (major)\n\
             submitted: 2026-03-02T12:30:00Z\n\
             versions: 1\n\
             authority reference: -\n\
             2.2: 2026-03-02T08:10:00Z\n\
             2.3: 2026-03-02T09:00:00Z\n\
             links: function cif-0001, test db-failover\n\
             history:\n  \
             initial  2026-03-02T12:30:00Z\n\
             fields:\n"
        )),
        "{shown}"
    );
    for line in [
        "  2.4: Card payments failed after a failover of the primary database.\n",
        "  2.5: critical_services_affected, duration_and_service_downtime\n",
        "  2.9: true\n",
    ] {
        assert!(shown.contains(line), "{line}{shown}");
    }
    assert!(!shown.contains("records:"), "{shown}");
    assert_eq!(as_json["incidents"][0]["reference"], "INC-2026-042");
    assert_eq!(as_json["view"], "full");
}

#[test]
fn a_viewer_is_shown_no_text_of_an_incident() {
    let daemon = Daemon::start();
    std::fs::write(daemon.path("incidents.json"), TUMULT_FILE).expect("a file");
    let operator = daemon.user_with_token("olga", "operator");
    let viewer = daemon.user_with_token("vicky", "viewer");
    ok(&daemon.tumult_as(
        &operator,
        &["incident", "import", "incidents.json", "--format", "tumult"],
    ));

    let shown = ok(&daemon.tumult_as(&viewer, &["incident", "show", LEI, "INC-1"]));

    assert_eq!(
        shown,
        format!(
            "INC-1 of {LEI}\n\
             stage: initial (major)\n\
             submitted: 2026-03-02T12:30:00Z\n\
             versions: 1\n\
             authority reference: -\n\
             links: -\n\
             history:\n  \
             initial  2026-03-02T12:30:00Z\n\
             the text of the incident is for the operator role and up\n"
        )
    );
}

#[test]
fn a_refused_import_exits_1_with_the_reason_of_the_daemon() {
    let daemon = Daemon::start();
    std::fs::write(daemon.path("incidents.json"), TUMULT_FILE).expect("a file");

    let refused = daemon.tumult(&[
        "incident",
        "import",
        "incidents.json",
        "--format",
        "tumult",
        "--lei",
        LEI,
    ]);
    let missing = daemon.tumult(&["incident", "import", "nope.json", "--format", "tumult"]);
    let empty = ok(&daemon.tumult(&["incident", "list"]));

    assert_eq!(refused.status.code(), Some(1), "{}", stdout(&refused));
    assert!(
        stderr(&refused).contains(
            "lei, reference and submitted_at are for a file of an authority; a file of \
             tumult.incidents/v1 states them itself"
        ),
        "{}",
        stderr(&refused)
    );
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        stderr(&missing).contains("failed to read nope.json"),
        "{}",
        stderr(&missing)
    );
    assert_eq!(empty, format!("Incidents of {LEI}: none\n"));
}
