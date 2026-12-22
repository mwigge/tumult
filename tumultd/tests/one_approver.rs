//! One admin approves a run that another user asked for, and it starts.
//!
//! The daemon is the real `tumultd serve`, in a process of its own, on a
//! lake in a temporary folder and on loopback ports. Sign-in is on: an
//! operator asks, an admin approves. The step of the run writes a file, so
//! the test sees whether the daemon ran it.
//!
//! The step is a `process` step, so it runs only under an exact entry of
//! the tool policy that the operator gives the daemon. Without one, no one
//! is asked to approve the plan.

use std::fs::File;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tumult_lake::{run_state, Store, TokenRow, UserRow};

/// How long the daemon has to serve, and a run to end.
const WITHIN: Duration = Duration::from_secs(60);

/// The file the step of the run writes.
const MARK: &str = "the-step-ran";

/// A loopback port nobody listens on right now.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
        .port()
}

/// An experiment whose one step writes [`MARK`] in `dir`. Nothing binds it
/// to an environment, so a run of it is tier T3.
fn definition(dir: &Path) -> String {
    format!(
        "title: one approver
method[1]:
  - name: write-a-file
    activity_type: action
    provider:
      type: process
      path: touch
      arguments[1]: \"{}\"
rollbacks[0]:
",
        dir.join(MARK).display()
    )
}

/// Make the user `name` with the role `role` in the lake; its token.
/// Write `folder/tools.toon` with an exact entry for the process step of
/// `toon`.
fn allow_the_step(folder: &Path, toon: &str) {
    let experiment = tumult_core::engine::parse_experiment(toon).expect("the definition");
    tumult_test_utils::write_tool_policy(folder, &tumult_test_utils::providers_of(&experiment));
}

/// `toon` with `policy` named as the tool policy in its configuration and
/// in the environment of its step.
fn naming_its_own_policy(toon: &str, policy: &Path) -> String {
    let named = toon
        .replacen(
            "title: one approver\n",
            &format!(
                "title: one approver\nconfiguration:\n  TUMULT_TOOL_POLICY:\n    type: inline\n    \
                 value: \"{}\"\n",
                policy.display()
            ),
            1,
        )
        .replacen(
            "      path: touch\n",
            &format!(
                "      path: touch\n      env:\n        TUMULT_TOOL_POLICY: \"{}\"\n",
                policy.display()
            ),
            1,
        );
    assert_ne!(named, toon);
    named
}

fn add_user(lake: &Path, name: &str, role: &str) -> String {
    let token = tumult_auth::new_token();
    let store = Store::open(lake).expect("a lake");
    let writer = store.writer().expect("a writer");
    writer
        .create_user(&UserRow {
            id: format!("u-{name}"),
            username: name.into(),
            password_hash: "!".into(),
            role: role.into(),
            must_change: false,
            disabled: false,
            created_at_ns: 1,
        })
        .expect("a user");
    writer
        .create_token(&TokenRow {
            id: format!("t-{name}"),
            user_id: format!("u-{name}"),
            name: name.into(),
            token_hash: tumult_auth::sha256_hex(&token),
            created_at_ns: 1,
            last_used_at_ns: None,
            revoked: false,
            expires_at_ns: None,
            kind: tumult_lake::TOKEN_FOR_API.into(),
        })
        .expect("a token");
    token
}

/// A running `tumultd serve`.
struct Daemon {
    process: Child,
    base: String,
    http: reqwest::Client,
}

impl Daemon {
    /// Start the daemon on the lake in `dir` and wait until it serves.
    /// `policy` is its autopilot policy file, when it has one.
    async fn start(dir: &Path, policy: Option<&Path>) -> Self {
        std::fs::create_dir_all(dir.join("metrics")).expect("a metrics folder");
        let log = File::create(dir.join("tumultd.log")).expect("a log file");
        let http_port = free_port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
        command
            .arg("serve")
            .current_dir(dir)
            .env("HOME", dir)
            .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
            .env("KRONIKA_METRICS_DIR", dir.join("metrics"))
            .env("KRONIKA_LAKE_INTERVAL", "off")
            .env(
                "KRONIKA_OTLP_GRPC_ADDR",
                format!("127.0.0.1:{}", free_port()),
            )
            .env("KRONIKA_OTLP_HTTP_ADDR", format!("127.0.0.1:{http_port}"))
            .env_remove("KRONIKA_AUTOPILOT_POLICY")
            .env_remove("KRONIKA_DB")
            .env_remove("KRONIKA_TLS_CERT")
            .env_remove("KRONIKA_TLS_KEY")
            .env_remove("KRONIKA_INGEST_TOKEN")
            .env_remove("KRONIKA_REPORT_INTERVAL")
            .env_remove("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
            .env_remove("KRONIKA_BOOTSTRAP_TOKEN")
            .env_remove("TUMULTD_EXECUTION_BINDINGS")
            .env_remove("TUMULT_TOOL_POLICY")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .env_remove("RUST_LOG")
            .stdout(log.try_clone().expect("a log file"))
            .stderr(log);
        if let Some(policy) = policy {
            command.env("KRONIKA_AUTOPILOT_POLICY", policy);
        }
        // The operator names the tool policy file of the test, when it has
        // one.
        let tools = dir.join("tools.toon");
        if tools.exists() {
            command.arg("--tool-policy").arg(tools);
        }
        let mut daemon = Self {
            process: command.spawn().expect("start tumultd"),
            base: format!("http://127.0.0.1:{http_port}"),
            http: reqwest::Client::new(),
        };
        let deadline = Instant::now() + WITHIN;
        loop {
            let answer = daemon
                .http
                .get(format!("{}/api/me", daemon.base))
                .send()
                .await;
            if answer.is_ok_and(|a| a.status().is_success()) {
                return daemon;
            }
            let exited = daemon.process.try_wait().expect("the daemon process");
            assert!(exited.is_none(), "the daemon exited: {exited:?}");
            assert!(Instant::now() < deadline, "the daemon did not serve");
            // sleep: poll interval of a bounded wait for the daemon to serve.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn post(&self, path: &str, token: &str, body: &Value) -> (u16, Value) {
        let answer = self
            .http
            .post(format!("{}{path}", self.base))
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .expect("the daemon answers");
        let status = answer.status().as_u16();
        (status, answer.json().await.expect("a JSON answer"))
    }

    async fn run(&self, token: &str, id: &str) -> Value {
        self.http
            .get(format!("{}/api/runs/{id}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .expect("the daemon answers")
            .json()
            .await
            .expect("a JSON answer")
    }

    /// What an approval of the run `id` says that the approver read.
    async fn shown(&self, token: &str, id: &str) -> Value {
        let detail = self.run(token, id).await;
        let request = &detail["approval"]["request"];
        json!({"pin": request["pin_hash"], "binding": request["binding"]})
    }

    /// Ask for a run of [`definition`] in `dev` as `token`; it waits.
    async fn ask(&self, token: &str, dir: &Path) -> String {
        self.ask_for(token, &definition(dir)).await
    }

    /// Ask for a run of `toon` in `dev` as `token`; it waits.
    async fn ask_for(&self, token: &str, toon: &str) -> String {
        let (status, registered) = self
            .post("/api/runs/validate", token, &json!({"toon": toon}))
            .await;
        assert_eq!(status, 200, "{registered}");
        let request = json!({"registry_id": registered["registry_id"], "env": "dev"});
        let (status, asked) = self.post("/api/runs", token, &request).await;
        assert_eq!(status, 202, "{asked}");
        assert_eq!(asked["tier"], "T3", "{asked}");
        assert_eq!(asked["state"], run_state::PENDING_APPROVAL, "{asked}");
        asked["run_id"].as_str().expect("a run id").to_string()
    }

    /// The run `id` once it ended.
    async fn ended(&self, token: &str, id: &str) -> Value {
        let deadline = Instant::now() + WITHIN;
        loop {
            let detail = self.run(token, id).await;
            let state = detail["run"]["state"].as_str().unwrap_or_default();
            if run_state::TERMINAL.contains(&state) {
                return detail;
            }
            assert!(Instant::now() < deadline, "the run did not end: {detail}");
            // sleep: poll interval of a bounded wait for the run to end.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Cleanup of a test: a daemon that is gone already is fine.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_one_user_asks_for_and_one_admin_approves_starts_and_ends_in_the_lake() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = dir.path().join("lake.duckdb");
    let operator = add_user(&lake, "olga", "operator");
    let admin = add_user(&lake, "root", "admin");
    allow_the_step(dir.path(), &definition(dir.path()));
    let daemon = Daemon::start(dir.path(), None).await;
    let id = daemon.ask(&operator, dir.path()).await;
    assert!(
        !dir.path().join(MARK).exists(),
        "nothing runs before approval"
    );

    let (status, approved) = daemon
        .post(
            &format!("/api/runs/{id}/approve"),
            &admin,
            &daemon.shown(&admin, &id).await,
        )
        .await;

    assert_eq!(status, 200, "{approved}");
    assert_eq!(approved["state"], run_state::QUEUED, "{approved}");
    let done = daemon.ended(&operator, &id).await;
    assert_eq!(done["run"]["state"], run_state::PASSED, "{done}");
    assert!(dir.path().join(MARK).exists(), "the step ran");
    assert!(
        !lake.with_extension("execution-bindings.json").exists(),
        "no bindings file was needed or written"
    );

    let reader = Store::at(&lake)
        .read_only()
        .expect("a reader beside the daemon");
    let request = reader
        .approval_request(&id)
        .expect("a read")
        .expect("the request");
    assert_eq!(request["quorum_required"], 1, "{request}");
    assert_eq!(request["requested_by"], "olga", "{request}");
    assert!(request["consumed_at_ns"].is_number(), "{request}");
    let decisions = reader.approval_decisions(&id).expect("a read");
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    assert_eq!(decisions[0]["approver"], "root");
    assert!(reader.verify_run_audit_chain(&id).expect("a read"));
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    let tools = dir.path().join("tools.toon").display().to_string();
    assert!(
        log.lines()
            .any(|line| line.contains("tool_policy.loaded") && line.contains(&tools)),
        "{log}"
    );
}

/// The policy names limits the daemon cannot read, so it does not guess
/// that there are none.
#[tokio::test(flavor = "multi_thread")]
async fn an_autopilot_policy_that_does_not_load_holds_every_t3_approval() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = dir.path().join("lake.duckdb");
    let operator = add_user(&lake, "olga", "operator");
    let admin = add_user(&lake, "root", "admin");
    let policy = dir.path().join("policy.toml");
    std::fs::write(&policy, "autopilot = [").expect("a broken policy");
    allow_the_step(dir.path(), &definition(dir.path()));
    let daemon = Daemon::start(dir.path(), Some(&policy)).await;
    let id = daemon.ask(&operator, dir.path()).await;

    let (status, answer) = daemon
        .post(
            &format!("/api/runs/{id}/approve"),
            &admin,
            &daemon.shown(&admin, &id).await,
        )
        .await;

    assert_eq!(status, 422, "{answer}");
    let error = answer["error"].as_str().expect("an error");
    assert!(error.contains("KRONIKA_AUTOPILOT_POLICY"), "{answer}");
    let waiting = daemon.run(&operator, &id).await;
    assert_eq!(
        waiting["run"]["state"],
        run_state::PENDING_APPROVAL,
        "{waiting}"
    );
    assert_eq!(
        waiting["approval"]["cannot_approve"]["reason"], "autopilot_policy",
        "{waiting}"
    );
    assert!(!dir.path().join(MARK).exists(), "nothing ran");
}

/// No tool policy of the operator names the step, so the daemon does not
/// take the plan, no one is asked to approve it, and the reason names the
/// step and the rule. The run names a policy file of its own, in its
/// configuration and in the environment of its step, that would allow it:
/// the daemon does not read it.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_with_a_free_process_step_is_refused_before_anyone_approves_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = dir.path().join("lake.duckdb");
    let operator = add_user(&lake, "olga", "operator");
    let own = dir.path().join("own");
    let toon = naming_its_own_policy(&definition(dir.path()), &own.join("tools.toon"));
    allow_the_step(&own, &toon);
    let daemon = Daemon::start(dir.path(), None).await;

    // The step may not name a policy; with no name in it, it is not listed.
    for (toon, rule) in [
        (toon, "tool.step_variable_refused"),
        (definition(dir.path()), "tool.process_not_listed"),
    ] {
        let (status, answer) = daemon
            .post("/api/runs/validate", &operator, &json!({"toon": toon}))
            .await;

        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["valid"], false, "{answer}");
        let refusal = &answer["refusals"][0];
        assert_eq!(refusal["rule"], rule, "{answer}");
        let reason = refusal["reason"].as_str().unwrap_or_default();
        assert!(reason.contains("activity 'write-a-file'"), "{answer}");
    }
    assert!(!dir.path().join(MARK).exists(), "the free step ran");
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    assert!(log.contains("tool_policy.none"), "{log}");
}

/// Others may write the tool policy file of the operator from a moment on
/// while the run waits, so the daemon does not take it. No approval starts the run, and what a caller
/// of the API reads names neither the file nor why.
#[tokio::test(flavor = "multi_thread")]
async fn a_policy_file_that_is_not_taken_refuses_the_run_and_the_api_names_no_path() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = dir.path().join("lake.duckdb");
    let operator = add_user(&lake, "olga", "operator");
    let admin = add_user(&lake, "root", "admin");
    allow_the_step(dir.path(), &definition(dir.path()));
    let tools = dir.path().join("tools.toon");
    let daemon = Daemon::start(dir.path(), None).await;
    let id = daemon.ask(&operator, dir.path()).await;
    std::fs::set_permissions(&tools, std::fs::Permissions::from_mode(0o666)).expect("a mode");

    let (status, approved) = daemon
        .post(
            &format!("/api/runs/{id}/approve"),
            &admin,
            &daemon.shown(&admin, &id).await,
        )
        .await;
    let (_, validated) = daemon
        .post(
            "/api/runs/validate",
            &operator,
            &json!({"toon": definition(dir.path())}),
        )
        .await;

    let waiting = daemon.run(&operator, &id).await;
    let said = format!("{approved}{validated}{waiting}");
    assert_eq!(status, 422, "{said}");
    assert_eq!(
        waiting["run"]["state"],
        run_state::PENDING_APPROVAL,
        "{said}"
    );
    assert!(!dir.path().join(MARK).exists(), "the step ran");
    for answer in [&approved, &validated] {
        let answer = answer.to_string();
        assert!(answer.contains(tumult_exec::POLICY_NOT_TAKEN), "{answer}");
    }
    for hidden in [tools.display().to_string(), "written by others".into()] {
        assert!(!said.contains(&hidden), "{said}");
    }
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    assert!(log.contains("tool_policy.not_taken"), "{log}");
}

/// Start the daemon in `dir` with the tool policy file `named`, and the
/// system file `system` when given; how it ended within the bound, and
/// what it said.
fn start_that_ends(
    dir: &Path,
    named: &Path,
    system: Option<&Path>,
) -> (Option<std::process::ExitStatus>, String) {
    std::fs::create_dir_all(dir.join("metrics")).expect("a metrics folder");
    let log = dir.join("tumultd.log");
    let out = File::create(&log).expect("a log file");
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
    command
        .arg("serve")
        .arg("--tool-policy")
        .arg(named)
        .current_dir(dir)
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
        .env_remove("TUMULT_TOOL_POLICY")
        .env_remove("TUMULT_TEST_SYSTEM_POLICY")
        .env_remove("KRONIKA_DB")
        .env_remove("KRONIKA_TLS_CERT")
        .env_remove("KRONIKA_TLS_KEY")
        .env_remove("KRONIKA_INGEST_TOKEN")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .env_remove("RUST_LOG")
        .stdin(std::process::Stdio::null())
        .stdout(out.try_clone().expect("a log file"))
        .stderr(out);
    if let Some(system) = system {
        command.env("TUMULT_TEST_SYSTEM_POLICY", system);
    }
    let mut process = command.spawn().expect("start tumultd");
    let deadline = Instant::now() + WITHIN;
    let ended = loop {
        if let Some(status) = process.try_wait().expect("the daemon process") {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = process.kill();
            let _ = process.wait();
            break None;
        }
        // sleep: poll interval of a bounded wait for the daemon to stop.
        std::thread::sleep(Duration::from_millis(50));
    };
    (ended, std::fs::read_to_string(&log).expect("the log"))
}

/// A tool policy file the operator names must be there: the daemon does
/// not start without it.
#[test]
fn the_daemon_does_not_start_when_the_named_tool_policy_file_is_missing() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let missing = dir.path().join("no-such-tools.toon");

    let (ended, said) = start_that_ends(dir.path(), &missing, None);

    assert!(
        ended.is_some_and(|status| !status.success()),
        "{ended:?} {said}"
    );
    assert!(said.contains("does not exist"), "{said}");
}

/// Beside the system file, a file the operator names would not rule: the
/// daemon does not start, and says which file rules.
#[test]
fn the_daemon_does_not_start_when_a_named_tool_policy_file_is_beside_the_system_file() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let system = dir.path().join("etc").join("tools.toon");
    let named = dir.path().join("srv").join("tools.toon");
    for file in [&system, &named] {
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
        std::fs::write(file, "").expect("a policy file");
    }

    let (ended, said) = start_that_ends(dir.path(), &named, Some(&system));

    assert!(
        ended.is_some_and(|status| !status.success()),
        "{ended:?} {said}"
    );
    assert!(said.contains(&system.display().to_string()), "{said}");
    assert!(said.contains(&named.display().to_string()), "{said}");
    assert!(
        said.contains(&format!("Only {} rules", system.display())),
        "{said}"
    );
}
