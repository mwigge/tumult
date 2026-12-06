//! The first admin made from `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` changes
//! that password at the first sign in, and a restart with the setting still
//! there keeps the password the admin chose.
//!
//! The daemon is the real `tumultd serve`, in a process of its own, on a
//! lake in a temporary folder and on loopback ports.

use std::fs::File;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// The password of the bootstrap setting.
const BOOTSTRAP_PASSWORD: &str = "bootstrap-password-1";

/// The bootstrap token: `kro_` and 20 characters or more.
const BOOTSTRAP_TOKEN: &str = "kro_bootstrap_token_0123456789abcdef";

/// The password the admin chooses at the first sign in.
const CHOSEN_PASSWORD: &str = "the-chosen-password-2";

/// How long the daemon has to serve.
const WITHIN: Duration = Duration::from_secs(60);

/// A loopback port nobody listens on right now.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
        .port()
}

/// A running `tumultd serve` with the bootstrap settings.
struct Daemon {
    process: Child,
    base: String,
}

impl Daemon {
    /// Start the daemon on the lake in `dir` and wait until it serves.
    async fn start(dir: &Path, http: &reqwest::Client) -> Self {
        std::fs::create_dir_all(dir.join("metrics")).expect("a metrics folder");
        let log = File::create(dir.join("tumultd.log")).expect("a log file");
        let http_port = free_port();
        let process = Command::new(env!("CARGO_BIN_EXE_tumultd"))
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
            .env("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD", BOOTSTRAP_PASSWORD)
            .env("KRONIKA_BOOTSTRAP_TOKEN", BOOTSTRAP_TOKEN)
            .env_remove("KRONIKA_DB")
            .env_remove("KRONIKA_TLS_CERT")
            .env_remove("KRONIKA_TLS_KEY")
            .env_remove("KRONIKA_INGEST_TOKEN")
            .env_remove("KRONIKA_REPORT_INTERVAL")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .env_remove("RUST_LOG")
            .stdout(log.try_clone().expect("a log file"))
            .stderr(log)
            .spawn()
            .expect("start tumultd");
        let mut daemon = Self {
            process,
            base: format!("http://127.0.0.1:{http_port}"),
        };
        let deadline = Instant::now() + WITHIN;
        loop {
            let answer = http.get(format!("{}/api/me", daemon.base)).send().await;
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

    /// Stop the daemon and wait until it is gone, so the lake is free.
    fn stop(mut self) {
        self.process.kill().expect("stop the daemon");
        self.process.wait().expect("the daemon is gone");
    }

    /// Sign in; the status, the answer and the session cookie.
    async fn sign_in(
        &self,
        http: &reqwest::Client,
        password: &str,
    ) -> (u16, Value, Option<String>) {
        let answer = http
            .post(format!("{}/api/auth/login", self.base))
            .json(&json!({"username": "admin", "password": password}))
            .send()
            .await
            .expect("the daemon answers");
        let status = answer.status().as_u16();
        let cookie = answer
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::to_string);
        (status, answer.json().await.expect("JSON"), cookie)
    }

    /// `GET path` with `header` set to `value`; the status and the answer.
    async fn get(
        &self,
        http: &reqwest::Client,
        path: &str,
        header: &str,
        value: &str,
    ) -> (u16, Value) {
        let answer = http
            .get(format!("{}{path}", self.base))
            .header(header, value)
            .send()
            .await
            .expect("the daemon answers");
        let status = answer.status().as_u16();
        (status, answer.json().await.expect("JSON"))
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
async fn the_bootstrap_admin_changes_its_password_at_the_first_sign_in_and_a_restart_keeps_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let http = reqwest::Client::new();
    let bearer = format!("Bearer {BOOTSTRAP_TOKEN}");
    let daemon = Daemon::start(dir.path(), &http).await;

    let (status, body, cookie) = daemon.sign_in(&http, BOOTSTRAP_PASSWORD).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], true, "{body}");
    let cookie = cookie.expect("a session");
    let (status, body) = daemon
        .get(&http, "/api/experiments", "Cookie", &cookie)
        .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["error"], "password_change_required");
    let (status, body) = daemon
        .get(&http, "/api/experiments", "Authorization", &bearer)
        .await;
    assert_eq!(
        status, 200,
        "the bootstrap token works before the change: {body}"
    );

    let answer = http
        .post(format!("{}/api/auth/change-password", daemon.base))
        .header("Cookie", &cookie)
        .json(&json!({"current_password": BOOTSTRAP_PASSWORD, "new_password": CHOSEN_PASSWORD}))
        .send()
        .await
        .expect("the daemon answers");
    assert_eq!(answer.status().as_u16(), 200);
    let (status, body) = daemon
        .get(&http, "/api/experiments", "Authorization", &bearer)
        .await;
    assert_eq!(
        status, 200,
        "the bootstrap token works after the change: {body}"
    );
    daemon.stop();

    // The setting is still there at the next start.
    let daemon = Daemon::start(dir.path(), &http).await;
    let (status, body, _) = daemon.sign_in(&http, BOOTSTRAP_PASSWORD).await;
    assert_eq!(status, 401, "the bootstrap password is gone: {body}");
    let (status, body, cookie) = daemon.sign_in(&http, CHOSEN_PASSWORD).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], false, "{body}");
    let (status, body) = daemon
        .get(
            &http,
            "/api/experiments",
            "Cookie",
            &cookie.expect("a session"),
        )
        .await;
    assert_eq!(status, 200, "{body}");
}
