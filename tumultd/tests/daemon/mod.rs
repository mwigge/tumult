//! A real `tumultd serve` in a process of its own, on a lake in a
//! temporary folder and on loopback ports, with sign-in on.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::fs::{File, OpenOptions};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;
use tumult_lake::{run_state, Store, TokenRow, UserRow};

/// How long the daemon has to serve, and a run to reach a state.
pub const WITHIN: Duration = Duration::from_secs(60);

/// A loopback port for one daemon of these tests. It lies below the ports
/// that a system gives out by itself, so no client and no other listener gets
/// it before the daemon binds it. Two test processes can start at the same
/// port, so each keeps the ones it took for itself: see [`claim`].
fn free_port() -> u16 {
    static TAKEN: AtomicU32 = AtomicU32::new(0);
    let first = std::process::id() % 120 * 100;
    loop {
        let next = first + TAKEN.fetch_add(1, Ordering::Relaxed);
        let port = u16::try_from(20_000 + next % 12_000).expect("a port");
        if claim(port) && TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// Take `port` for this test process until it ends, with a lock on a file
/// that every test process knows. False when it is taken. Without it a test
/// could reach the daemon of another one, which binds the port first.
pub fn claim(port: u16) -> bool {
    static CLAIMED: Mutex<Vec<File>> = Mutex::new(Vec::new());
    let path = std::env::temp_dir().join(format!("tumultd-test-port-{port}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .expect("the lock file of a port");
    let free = file.try_lock().is_ok();
    if free {
        CLAIMED.lock().expect("the claimed ports").push(file);
    }
    free
}

/// Make the user `name` with the role `role` in the lake of `dir`; its
/// token.
pub fn add_user(dir: &Path, name: &str, role: &str) -> String {
    let token = tumult_auth::new_token();
    let store = Store::open(&dir.join("lake.duckdb")).expect("a lake");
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
            kind: tumult_lake::TOKEN_FOR_API.into(),
            environment: None,
            token_hash: tumult_auth::sha256_hex(&token),
            created_at_ns: 1,
            last_used_at_ns: None,
            revoked: false,
            expires_at_ns: None,
        })
        .expect("a token");
    token
}

/// Let the user `name` of the lake of `dir` act in `environment` only.
pub fn scope_user(dir: &Path, name: &str, environment: &str) {
    let store = Store::open(&dir.join("lake.duckdb")).expect("a lake");
    let writer = store.writer().expect("a writer");
    writer
        .set_user_env_scopes(&format!("u-{name}"), &[environment.to_string()])
        .expect("a scope");
}

/// Write `file` as the tool policy of the operator, `tools.toon` in `dir`,
/// for its owner only.
pub fn write_policy(dir: &Path, file: &PolicyFile) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("tools.toon");
    std::fs::write(&path, file.to_toon().expect("the policy as TOON")).expect("a policy file");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("a mode");
    path
}

/// A running `tumultd serve`.
pub struct Daemon {
    process: Child,
    base: String,
    http: reqwest::Client,
}

impl Daemon {
    /// Start the daemon on the lake in `dir` and wait until it serves.
    pub async fn start(dir: &Path) -> Self {
        let mut daemon = Self::spawn(dir);
        daemon.serves(dir).await;
        daemon
    }

    /// Start the daemon on the lake in `dir`. It serves once it recovered
    /// the runs of an earlier one. Its temp folder is `tmp` in `dir`, and
    /// its tool policy `tools.toon` in `dir`, when that is there.
    pub fn spawn(dir: &Path) -> Self {
        Self::spawn_with(dir, &[])
    }

    /// As [`Self::spawn`], with the variables `settings` of its operator.
    pub fn spawn_with(dir: &Path, settings: &[(&str, &str)]) -> Self {
        for folder in ["metrics", "tmp"] {
            std::fs::create_dir_all(dir.join(folder)).expect("a folder");
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("tumultd.log"))
            .expect("a log file");
        let http_port = free_port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
        command
            .arg("serve")
            .current_dir(dir)
            .env("HOME", dir)
            .env("TMPDIR", dir.join("tmp"))
            .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
            .env("KRONIKA_METRICS_DIR", dir.join("metrics"))
            .env("KRONIKA_LAKE_INTERVAL", "off")
            .env(
                "KRONIKA_OTLP_GRPC_ADDR",
                format!("127.0.0.1:{}", free_port()),
            )
            .env("KRONIKA_OTLP_HTTP_ADDR", format!("127.0.0.1:{http_port}"))
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone().expect("a log file"))
            .stderr(log);
        for name in [
            "KRONIKA_AUTOPILOT_POLICY",
            "KRONIKA_DB",
            "KRONIKA_TLS_CERT",
            "KRONIKA_TLS_KEY",
            "KRONIKA_INGEST_TOKEN",
            "KRONIKA_REPORT_INTERVAL",
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "KRONIKA_BOOTSTRAP_TOKEN",
            "KRONIKA_DEMO_SIGN_IN",
            "TUMULTD_EXECUTION_BINDINGS",
            "TUMULT_ENVIRONMENT",
            "OTEL_RESOURCE_ATTRIBUTES",
            "TUMULT_PRODUCTION_ENVIRONMENTS",
            "TUMULT_TOOL_POLICY",
            "TUMULT_CONNECTORS_FILE",
            "TUMULT_OTEL_ENDPOINT",
            "OTEL_EXPORTER_OTLP_ENDPOINT",
            "RUST_LOG",
        ] {
            command.env_remove(name);
        }
        command.envs(settings.iter().copied());
        let tools = dir.join("tools.toon");
        if tools.exists() {
            command.arg("--tool-policy").arg(tools);
        }
        Self {
            process: command.spawn().expect("start tumultd"),
            base: format!("http://127.0.0.1:{http_port}"),
            http: reqwest::Client::new(),
        }
    }

    /// Whether the daemon ended with an error before it served.
    pub fn refuses_to_start(mut self) -> bool {
        let deadline = Instant::now() + WITHIN;
        loop {
            if let Some(status) = self.process.try_wait().expect("the daemon process") {
                return !status.success();
            }
            if Instant::now() > deadline {
                return false;
            }
            // sleep: poll interval of a bounded wait for the end of the daemon.
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Wait until the daemon serves.
    pub async fn serves(&mut self, dir: &Path) {
        let deadline = Instant::now() + WITHIN;
        while !self.answers().await {
            let exited = self.process.try_wait().expect("the daemon process");
            let log = || std::fs::read_to_string(dir.join("tumultd.log")).unwrap_or_default();
            assert!(exited.is_none(), "the daemon exited: {exited:?}: {}", log());
            assert!(
                Instant::now() < deadline,
                "the daemon did not serve: {}",
                log()
            );
            // sleep: poll interval of a bounded wait for the daemon to serve.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The address of the API, as a client reaches it.
    pub fn address(&self) -> &str {
        &self.base
    }

    async fn answers(&self) -> bool {
        let answer = self.http.get(format!("{}/api/me", self.base)).send().await;
        answer.is_ok_and(|answer| answer.status().is_success())
    }

    /// End the daemon as a crash does: SIGKILL, with no clean-up.
    pub fn crash(mut self) {
        self.process.kill().expect("kill the daemon");
        self.process.wait().expect("reap the daemon");
    }

    /// Send `signal` to the daemon.
    pub fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.process.id()).expect("a pid");
        // SAFETY: the daemon this test started, not reaped yet.
        unsafe { libc::kill(pid, signal) };
    }

    /// Whether the daemon ended.
    pub fn has_ended(&mut self) -> bool {
        let status = self.process.try_wait().expect("the daemon process");
        status.is_some()
    }

    /// Whether the daemon ends within `limit`.
    pub fn ends_within(&mut self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while !self.has_ended() {
            if Instant::now() > deadline {
                return false;
            }
            // sleep: poll interval of a bounded wait for the end of the daemon.
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// End the daemon with SIGTERM: it stops cleanly and sends its last
    /// events to its lake.
    pub fn terminate(mut self) {
        let pid = i32::try_from(self.process.id()).expect("a pid");
        // SAFETY: the daemon this test started, not reaped yet.
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let status = self.process.wait().expect("reap the daemon");
        assert!(status.success(), "{status}");
    }

    pub async fn post(&self, path: &str, token: &str, body: &Value) -> (u16, Value) {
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

    /// A `POST` of `token` to `path` that the test sends itself.
    pub fn request(&self, path: &str, token: &str) -> reqwest::RequestBuilder {
        let url = format!("{}{path}", self.base);
        self.http.post(url).bearer_auth(token)
    }

    pub async fn get(&self, path: &str, token: &str) -> Value {
        self.http
            .get(format!("{}{path}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .expect("the daemon answers")
            .json()
            .await
            .expect("a JSON answer")
    }

    /// The text that `path` answers.
    pub async fn get_text(&self, path: &str, token: &str) -> String {
        let request = self.http.get(format!("{}{path}", self.base));
        let answer = request.bearer_auth(token).send().await;
        let answer = answer.expect("the daemon answers").text().await;
        answer.expect("a text")
    }

    /// Start a run of `toon` in `dev`: `operator` asks, `admin` approves.
    pub async fn launch(&self, operator: &str, admin: &str, toon: &str) -> String {
        let (status, registered) = self
            .post("/api/runs/validate", operator, &json!({"toon": toon}))
            .await;
        assert_eq!(status, 200, "{registered}");
        assert!(registered["registry_id"].is_string(), "{registered}");
        let request = json!({"registry_id": registered["registry_id"], "env": "dev"});
        let (status, asked) = self.post("/api/runs", operator, &request).await;
        assert_eq!(status, 202, "{asked}");
        let id = asked["run_id"].as_str().expect("a run id").to_string();
        let detail = self.get(&format!("/api/runs/{id}"), admin).await;
        let read = &detail["approval"]["request"];
        let shown = json!({"pin": read["pin_hash"], "binding": read["binding"]});
        let (status, approved) = self
            .post(&format!("/api/runs/{id}/approve"), admin, &shown)
            .await;
        assert_eq!(status, 200, "{approved}");
        id
    }

    /// The run `id` once it is in one of `states`.
    pub async fn in_state(&self, token: &str, id: &str, states: &[&str]) -> Value {
        let deadline = Instant::now() + WITHIN;
        loop {
            let detail = self.get(&format!("/api/runs/{id}"), token).await;
            let state = detail["run"]["state"].as_str().unwrap_or_default();
            if states.contains(&state) {
                return detail;
            }
            assert!(Instant::now() < deadline, "not in {states:?}: {detail}");
            // sleep: poll interval of a bounded wait for the state of the run.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The run `id` once it ended or waits for its rollback.
    pub async fn settled(&self, token: &str, id: &str) -> Value {
        let states: Vec<&str> = run_state::TERMINAL
            .iter()
            .copied()
            .chain([run_state::ROLLBACK_PENDING])
            .collect();
        self.in_state(token, id, &states).await
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Cleanup of a test: a daemon that is gone already is fine.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
