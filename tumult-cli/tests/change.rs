//! `tumult change` against a real daemon API on loopback: the router of
//! the daemon over a lake in a temp dir, with its single writer. The
//! commands run as the real `tumult` binary. The `tumult` steps of the CI
//! templates in `deploy/ci` run there too, through the shell, as a job
//! runs them.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;

use serde_json::{json, Value};
use tumult_lake::Store;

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
        Self {
            base,
            dir,
            ingest,
            runtime,
        }
    }

    /// `tumult` with `args` against this daemon, with a home of its own,
    /// sending `token` when there is one.
    fn tumult_as(&self, token: Option<&str>, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.dir.path())
            .env("TUMULT_LAKE_PATH", self.dir.path().join("cli-lake.duckdb"))
            .env("TUMULT_DAEMON_URL", &self.base)
            .env_remove("TUMULT_DAEMON_TOKEN")
            .env_remove("RUST_LOG")
            .env_remove("TUMULT_LOG_FORMAT")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT");
        if let Some(token) = token {
            command.env("TUMULT_DAEMON_TOKEN", token);
        }
        command.output().expect("run tumult")
    }

    /// `command`, a step of a CI template, run by `sh -e` as a job runs
    /// it, against this daemon: with this `tumult` first on the path, a
    /// home of its own and the variables `vars` of the job.
    fn job(&self, command: &str, vars: &[(&str, &str)]) -> Output {
        let bin = Path::new(env!("CARGO_BIN_EXE_tumult"))
            .parent()
            .expect("the directory of the binary");
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Command::new("sh")
            .args(["-e", "-c", command])
            .current_dir(self.dir.path())
            .env("PATH", path)
            .env("HOME", self.dir.path())
            .env("TUMULT_LAKE_PATH", self.dir.path().join("cli-lake.duckdb"))
            .env("TUMULT_DAEMON_URL", &self.base)
            .env_remove("TUMULT_DAEMON_TOKEN")
            .env_remove("RUST_LOG")
            .env_remove("TUMULT_LOG_FORMAT")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .envs(vars.iter().copied())
            .output()
            .expect("run sh")
    }

    fn tumult(&self, args: &[&str]) -> Output {
        self.tumult_as(None, args)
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
            created_at_ns: now_ns(),
        };
        let token = tumult_auth::new_token();
        let row = tumult_lake::TokenRow {
            id: format!("t-{username}"),
            user_id: user.id.clone(),
            name: username.into(),
            token_hash: tumult_auth::sha256_hex(&token),
            created_at_ns: now_ns(),
            last_used_at_ns: None,
            revoked: false,
            expires_at_ns: None,
            kind: tumult_lake::TOKEN_FOR_API.into(),
            environment: None,
        };
        self.runtime
            .block_on(
                self.ingest
                    .write(tumult_ingest::Batch::Exec(Box::new(move |w| {
                        w.create_user(&user).map_err(|e| e.to_string())?;
                        w.create_token(&row).map_err(|e| e.to_string())
                    }))),
            )
            .expect("a write");
        token
    }

    /// Run `write` on the lake through the daemon's single writer.
    fn write(
        &self,
        write: impl FnOnce(&tumult_lake::Writer) -> Result<(), String> + Send + 'static,
    ) {
        self.runtime
            .block_on(
                self.ingest
                    .write(tumult_ingest::Batch::Exec(Box::new(write))),
            )
            .expect("a write");
    }
}

/// Serve the daemon API over the lake at `db_path`; its base URL and its
/// single writer.
async fn serve(dir: &Path, db_path: std::path::PathBuf) -> (String, tumult_ingest::IngestWriter) {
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
    let state = tumult_api::ApiState::new(
        db_path,
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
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

fn now_ns() -> i64 {
    chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range")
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

/// Assert that `output` failed with exit code 1; its stderr.
fn refused(output: &Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
    stderr(output)
}

/// 2026-11-18T11:06:40Z.
const T0: i64 = 1_795_000_000_000_000_000;

#[test]
fn a_change_recorded_from_the_command_line_is_listed_by_it() {
    let daemon = Daemon::start();

    let stored = json_of(&daemon.tumult(&[
        "change",
        "record",
        "--service",
        "payments-api",
        "--service-version",
        "1.5.0",
        "--previous-version",
        "1.4.2",
        "--env",
        "prod",
        "--at",
        "2026-11-18T11:06:40Z",
        "--source",
        "ci",
        "--reference",
        "abc123",
        "--substantive",
        "false",
        "--by",
        "release-bot",
        "--json",
    ]));
    let other = ok(&daemon.tumult(&[
        "change",
        "record",
        "--service",
        "ledger",
        "--service-version",
        "7",
        "--by",
        "alice",
    ]));

    let id = stored["id"].as_str().expect("an id");
    assert_eq!(
        stored,
        json!({
            "id": id,
            "service": "payments-api",
            "environment": "prod",
            "version": "1.5.0",
            "previous_version": "1.4.2",
            "changed_at_ns": T0,
            "source": "ci",
            "reference": "abc123",
            "substantive": false,
            "recorded_by": "release-bot",
            "recorded_at_ns": stored["recorded_at_ns"],
        })
    );
    assert!(
        other.starts_with("recorded change ") && other.ends_with(": ledger 7\n"),
        "{other}"
    );
    let listed = json_of(&daemon.tumult(&[
        "change",
        "list",
        "--service",
        "payments-api",
        "--env",
        "prod",
        "--from",
        "2026-11-18",
        "--to",
        "2026-11-18",
        "--json",
    ]));
    assert_eq!(
        listed,
        json!({"changes": [stored], "count": 1, "truncated": false})
    );
    let text = ok(&daemon.tumult(&["change", "list"]));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert_eq!(lines[0], "2 changes");
    assert!(
        lines[1].ends_with("  ledger  7  -  manual  -  substantive: -  by alice"),
        "{text}"
    );
    assert_eq!(
        lines[2],
        "2026-11-18T11:06:40Z  payments-api  1.4.2 -> 1.5.0  prod  ci  abc123  \
         substantive: no  by release-bot"
    );
    let first = ok(&daemon.tumult(&["change", "list", "--limit", "1"]));
    assert!(
        first.starts_with("1 change\n")
            && first.contains("  ledger  ")
            && first.ends_with("more changes match: narrow the filter or raise --limit\n"),
        "{first}"
    );
    let none = ok(&daemon.tumult(&["change", "list", "--service", "nothing"]));
    assert_eq!(none, "no recorded changes\n");
}

#[test]
fn a_change_the_daemon_refuses_exits_1_with_what_it_said() {
    let daemon = Daemon::start();
    let record = |extra: &[&str]| {
        let mut args = vec![
            "change",
            "record",
            "--service",
            "payments-api",
            "--service-version",
            "1.5.0",
        ];
        args.extend_from_slice(extra);
        daemon.tumult(&args)
    };

    let no_one = refused(&record(&[]));
    assert!(no_one.contains("'by' must not be empty"), "{no_one}");
    assert!(
        no_one.contains("name who acts with --by <NAME>"),
        "{no_one}"
    );
    let future = refused(&record(&["--by", "alice", "--at", "2200-01-01"]));
    assert!(
        future.contains("changed_at_ns must lie between 2000-01-01"),
        "{future}"
    );
    let unreadable = refused(&record(&["--by", "alice", "--at", "soon"]));
    assert!(unreadable.contains("'soon'"), "{unreadable}");
    let unknown = record(&["--by", "alice", "--source", "cron"]);
    assert_eq!(unknown.status.code(), Some(2), "{}", stderr(&unknown));
    assert!(
        stderr(&unknown).contains("[possible values: ci, deploy, manual, webhook]"),
        "{}",
        stderr(&unknown)
    );
    let listed = json_of(&daemon.tumult(&["change", "list", "--json"]));
    assert_eq!(listed["changes"], json!([]));
}

#[test]
fn with_auth_on_the_user_of_the_token_records_the_change() {
    let daemon = Daemon::start();
    let operator = daemon.user_with_token("deployer", "operator");
    let viewer = daemon.user_with_token("auditor", "viewer");
    let args = [
        "change",
        "record",
        "--service",
        "payments-api",
        "--service-version",
        "1.5.0",
        "--env",
        "prod",
        "--json",
    ];

    let denied = refused(&daemon.tumult_as(Some(&viewer), &args));
    let stored = json_of(&daemon.tumult_as(Some(&operator), &args));

    assert!(denied.contains("403"), "{denied}");
    assert_eq!(stored["recorded_by"], "deployer");
    let listed = json_of(&daemon.tumult_as(Some(&viewer), &["change", "list", "--json"]));
    assert_eq!(listed["changes"], json!([stored]));
}

/// A firm under the full framework with one critical function, which
/// payments-api supports.
const FIRM: &str = "
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Review Firm
    profile: full
functions:
  - id: cif-0001
    name: Payments
    tier: critical
    services: [payments-api]
";

/// The register of the firm and a chaos run of payments-api in prod that
/// passed six hours ago.
fn tested_firm(daemon: &Daemon) {
    let declared = tumult_compliance::dora::register::parse(FIRM).expect("a register");
    let at = now_ns();
    daemon.write(move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map_err(|e| e.to_string())
    });
    passed_run(
        daemon,
        "payments-chaos",
        tumult_core::types::TestKind::Chaos,
        at - 6 * 3600 * 1_000_000_000,
    );
}

/// The run `name` of `kind` against payments-api in prod, started at
/// `started_at_ns`, that passed.
fn passed_run(daemon: &Daemon, name: &str, kind: tumult_core::types::TestKind, started_at_ns: i64) {
    use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal};
    let journal = Journal {
        experiment_title: name.into(),
        kind,
        started_at_ns,
        ended_at_ns: started_at_ns + 60_000_000_000,
        duration_ms: 60_000,
        ..tumult_lake::duckdb_store::sample_journal(name, ExperimentStatus::Completed)
    };
    let definition = Experiment {
        title: name.into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
            technology: None,
            environment: Some("prod".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    daemon.write(move |w| {
        w.ingest_journal(&journal, Some(&definition))
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
}

#[test]
fn a_recorded_change_asks_for_a_retest_that_the_gate_warns_or_fails_on() {
    let daemon = Daemon::start();
    tested_firm(&daemon);
    ok(&daemon.tumult(&[
        "change",
        "record",
        "--service",
        "payments-api",
        "--service-version",
        "1.5.0",
        "--previous-version",
        "1.4.2",
        "--env",
        "prod",
        "--source",
        "ci",
        "--by",
        "release-bot",
    ]));
    let gate = |extra: &[&str]| {
        let mut args = vec!["gate", "payments-api"];
        args.extend_from_slice(extra);
        daemon.tumult(&args)
    };

    let warned = ok(&gate(&[]));
    let off = ok(&gate(&["--retest", "off", "--fail-on", "warn"]));
    refused(&gate(&["--fail-on", "warn"]));
    let failed = gate(&["--retest", "fail"]);
    let markdown = ok(&gate(&[
        "--format",
        "markdown",
        "--service-version",
        "1.6.0",
        "--env",
        "prod",
        "--fail-on",
        "never",
    ]));

    assert!(warned.starts_with("gate payments-api: WARN"), "{warned}");
    assert!(
        warned.contains("  functions: cif-0001 (critical)\n")
            && warned.contains("  re-test: asked (retest=warn)\n")
            && warned.contains("  - re-test asked for cif-0001 after payments-api 1.5.0 in prod"),
        "{warned}"
    );
    assert!(off.starts_with("gate payments-api: PASS"), "{off}");
    assert_eq!(failed.status.code(), Some(1), "{}", stderr(&failed));
    assert!(
        stdout(&failed).starts_with("gate payments-api: FAIL"),
        "{}",
        stdout(&failed)
    );
    assert!(
        markdown.starts_with("## Tumult gate: payments-api\n\n**WARN**"),
        "{markdown}"
    );
    assert!(
        markdown.contains(
            "| cif-0001 | Art. 11(6)(a), substantive changes | prod | \
             payments-api 1.4.2 to 1.5.0 | asked |"
        ),
        "{markdown}"
    );
    assert!(
        markdown.contains(
            "Version 1.6.0 after 1.5.0 in prod: substantive, \
             asks for a re-test (dora.art11.6.a.change)."
        ),
        "{markdown}"
    );
}

/// `line` of a template with each GitHub expression of a variable,
/// `${{ vars.NAME }}`, as the shell variable `$NAME`, and the commit,
/// `${{ github.sha }}`, as `$GITHUB_SHA`.
fn with_variables(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find("${{") {
        out.push_str(&rest[..start]);
        let end = start + rest[start..].find("}}").expect("a closed expression");
        let expression = rest[start + 3..end].trim();
        let name = match expression.strip_prefix("vars.") {
            Some(name) => name,
            None if expression == "github.sha" => "GITHUB_SHA",
            None => panic!("an expression this test does not read: {expression}"),
        };
        out.push('$');
        out.push_str(name);
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The `tumult` commands of the CI template `file` of `deploy/ci`, by job:
/// the `run` of each step of a GitHub job, and each line of the `script`
/// and the `after_script` of a GitLab job.
fn template_jobs(file: &str) -> BTreeMap<String, Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../deploy/ci")
        .join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {file}: {e}"));
    let yaml: serde_yaml::Value =
        serde_yaml::from_str(&text).unwrap_or_else(|e| panic!("{file} is no YAML: {e}"));
    let jobs = yaml
        .get("jobs")
        .unwrap_or(&yaml)
        .as_mapping()
        .unwrap_or_else(|| panic!("{file} holds no jobs"));
    let mut out = BTreeMap::new();
    for (name, job) in jobs {
        let lines: Vec<&str> = match job.get("steps").and_then(serde_yaml::Value::as_sequence) {
            Some(steps) => steps
                .iter()
                .filter_map(|step| step.get("run")?.as_str())
                .collect(),
            None => ["script", "after_script"]
                .iter()
                .filter_map(|key| job.get(key)?.as_sequence())
                .flatten()
                .filter_map(serde_yaml::Value::as_str)
                .collect(),
        };
        // A command may set variables before it: `NAME=value tumult ...`.
        let commands = lines
            .iter()
            .map(|line| with_variables(line.trim()))
            .filter(|line| line.split_whitespace().find(|w| !w.contains('=')) == Some("tumult"))
            .collect();
        let name = name
            .as_str()
            .unwrap_or_else(|| panic!("{file}: a job name"));
        out.insert(name.to_owned(), commands);
    }
    out
}

#[test]
fn each_ci_template_records_the_deployed_version_and_holds_the_release_until_a_retest() {
    for file in ["github-gate.yml", "gitlab-gate.yml"] {
        let jobs = template_jobs(file);
        let gate = &jobs["resilience-gate"][0];
        let record = jobs
            .get("record-change")
            .and_then(|commands| commands.first())
            .unwrap_or_else(|| panic!("{file} records no change: {jobs:?}"));
        let daemon = Daemon::start();
        tested_firm(&daemon);
        let viewer = daemon.user_with_token("gate", "viewer");
        let operator = daemon.user_with_token("deployer", "operator");
        // The variables of the jobs: the tokens, the target, its
        // environment, the version the deploy put live and the commit.
        let vars = [
            ("TUMULT_DAEMON_TOKEN", viewer.as_str()),
            ("TUMULT_CHANGE_TOKEN", operator.as_str()),
            ("TUMULT_GATE_TARGET", "payments-api"),
            ("TUMULT_GATE_ENV", "prod"),
            ("TUMULT_SERVICE_VERSION", "1.5.0"),
            ("GITHUB_SHA", "abc123"),
            ("CI_COMMIT_SHA", "abc123"),
        ];
        let job = |command: &str| daemon.job(command, &vars);

        let before = ok(&job(gate));
        ok(&job(record));
        let held = job(gate);
        passed_run(
            &daemon,
            "payments-dr",
            tumult_core::types::TestKind::Dr,
            now_ns(),
        );
        let after = ok(&job(gate));

        assert!(
            before.starts_with("gate payments-api: PASS"),
            "{file}: {before}"
        );
        let listed = json_of(&daemon.tumult_as(Some(&viewer), &["change", "list", "--json"]));
        let change = &listed["changes"][0];
        assert_eq!(
            (
                &change["service"],
                &change["version"],
                &change["environment"],
                &change["source"],
                &change["reference"],
                &change["recorded_by"]
            ),
            (
                &json!("payments-api"),
                &json!("1.5.0"),
                &json!("prod"),
                &json!("ci"),
                &json!("abc123"),
                &json!("deployer")
            ),
            "{file}: the token of the change records it"
        );
        assert_eq!(held.status.code(), Some(1), "{file}: {}", stderr(&held));
        assert!(
            stdout(&held).contains("re-test asked for cif-0001 after payments-api 1.5.0 in prod"),
            "{file}: {}",
            stdout(&held)
        );
        assert!(
            after.starts_with("gate payments-api: PASS"),
            "{file}: {after}"
        );
    }
}
