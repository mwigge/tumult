//! What the daemon does with a Kubernetes step of a run when the cluster
//! cannot be reached.
//!
//! The daemon is the real `tumultd serve`, in a process of its own, with a
//! lake in a temporary folder, on loopback ports and without TLS. The
//! kubeconfig of the test names a port on loopback where nothing listens,
//! so no step leaves this machine. Building the Kubernetes client needs a
//! TLS crypto provider: without one the step panicked before it tried to
//! connect.

use std::collections::HashMap;
use std::fs::File;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tumult_lake::{run_state, Store};

/// A kubeconfig whose one cluster listens on a closed loopback port.
const KUBECONFIG: &str = "apiVersion: v1
kind: Config
clusters:
- cluster:
    server: https://127.0.0.1:1
  name: closed
contexts:
- context:
    cluster: closed
    user: nobody
  name: closed
current-context: closed
users:
- name: nobody
  user: {}
";

/// One Kubernetes probe: is a pod ready. A run of probes only starts at
/// once when its execution is bound to the environment.
const PROBE_A_POD: &str = r"title: Read a pod
description: One Kubernetes probe on a cluster that cannot be reached
method[1]:
  - name: pod-ready
    activity_type: probe
    provider:
      type: native
      plugin: tumult-kubernetes
      function: pod_is_ready
      arguments:
        namespace: shop
        name: api-0
rollbacks[0]:
";

/// The steps of the stored runs.
const STORED_STEPS: &str = "SELECT name, status, error FROM activity_results";

/// What the error of a step says when the cluster refused the connection.
const NOT_REACHED: &str = "client error (Connect)";

/// The tool policy of the operator: a service reaches the namespace of the
/// step only when the policy lists it.
const POLICY: &str = "targets[1]: \"namespace:shop\"\n";

/// How long the daemon has to serve, and a run to end.
const WITHIN: Duration = Duration::from_secs(60);

/// A loopback port nobody listens on right now.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
        .port()
}

/// Bind the execution of `toon` to the environment `dev`, in the file the
/// daemon reads next to the lake at `lake`.
fn bind_to_dev(toon: &str, lake: &Path) {
    let (experiment, injected) = tumult_ingest::prepare_run(
        toon,
        &HashMap::new(),
        &tumult_ingest::runs::no_server_sources(),
    )
    .expect("a valid definition");
    let hash = tumult_ingest::execution_policy::execution_hash(&experiment, &injected)
        .expect("an execution hash");
    let bindings = json!([{"sha256": hash, "env": "dev", "target": null}]);
    std::fs::write(
        lake.with_extension("execution-bindings.json"),
        bindings.to_string(),
    )
    .expect("the bindings");
}

/// A running `tumultd serve`.
struct Daemon {
    process: Child,
    base: String,
}

impl Daemon {
    /// Start the daemon in `dir`, with the kubeconfig of the test.
    async fn start(dir: &Path, http: &reqwest::Client) -> Self {
        std::fs::create_dir_all(dir.join("metrics")).expect("a metrics folder");
        std::fs::write(dir.join("kubeconfig.yaml"), KUBECONFIG).expect("kubeconfig");
        let policy = dir.join("admin").join("tools.toon");
        std::fs::create_dir_all(dir.join("admin")).expect("a folder of the admin");
        std::fs::write(&policy, POLICY).expect("tool policy");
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
            .env("KUBECONFIG", dir.join("kubeconfig.yaml"))
            .env("TUMULT_TOOL_POLICY", &policy)
            .env_remove("KUBERNETES_SERVICE_HOST")
            .env_remove("KUBERNETES_SERVICE_PORT")
            .env_remove("KRONIKA_DB")
            .env_remove("KRONIKA_TLS_CERT")
            .env_remove("KRONIKA_TLS_KEY")
            .env_remove("KRONIKA_INGEST_TOKEN")
            .env_remove("KRONIKA_REPORT_INTERVAL")
            .env_remove("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
            .env_remove("KRONIKA_BOOTSTRAP_TOKEN")
            .env_remove("TUMULTD_EXECUTION_BINDINGS")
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

    async fn post(&self, http: &reqwest::Client, path: &str, body: &Value) -> Value {
        let answer = http
            .post(format!("{}{path}", self.base))
            .json(body)
            .send()
            .await
            .expect("the daemon answers");
        let status = answer.status();
        let body: Value = answer.json().await.expect("a JSON answer");
        assert!(status.is_success(), "{path}: {status} {body}");
        body
    }

    /// The state of the run `id` once it ended.
    async fn ended(&self, http: &reqwest::Client, id: &str) -> String {
        let deadline = Instant::now() + WITHIN;
        loop {
            let detail: Value = http
                .get(format!("{}/api/runs/{id}", self.base))
                .send()
                .await
                .expect("the daemon answers")
                .json()
                .await
                .expect("a JSON answer");
            let state = detail["run"]["state"].as_str().unwrap_or_default();
            if run_state::TERMINAL.contains(&state) {
                return state.to_string();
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
async fn a_kubernetes_step_of_a_daemon_run_fails_with_a_connection_error() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = dir.path().join("lake.duckdb");
    let http = reqwest::Client::new();
    let daemon = Daemon::start(dir.path(), &http).await;
    bind_to_dev(PROBE_A_POD, &lake);

    let definition = daemon
        .post(&http, "/api/runs/validate", &json!({"toon": PROBE_A_POD}))
        .await;
    let asked = daemon
        .post(
            &http,
            "/api/runs",
            &json!({"registry_id": definition["registry_id"], "vars": {}, "env": "dev"}),
        )
        .await;
    assert_eq!(asked["state"], run_state::QUEUED, "{asked}");
    let state = daemon
        .ended(&http, asked["run_id"].as_str().expect("a run id"))
        .await;

    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).unwrap_or_default();
    assert!(!log.contains("panicked"), "{log}");
    // A probe of the method that fails makes the run deviate.
    assert_eq!(state, run_state::DEVIATED);
    let reader = Store::at(&lake)
        .read_only()
        .expect("a reader beside the daemon");
    let steps = reader.query_json_rows(STORED_STEPS).expect("stored steps");
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0]["name"], "pod-ready");
    assert_eq!(steps[0]["status"], "failed");
    let error = steps[0]["error"].as_str().unwrap_or_default();
    assert!(!error.contains("panicked"), "{error}");
    assert!(error.contains(NOT_REACHED), "{error}");
}
