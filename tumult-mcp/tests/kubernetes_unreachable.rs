//! What the `tumult-mcp` binary does with a Kubernetes step when the
//! cluster cannot be reached.
//!
//! The server runs over stdio, as an agent starts it. The kubeconfig of the
//! test names a port on loopback where nothing listens, so no step leaves
//! this machine. Building the Kubernetes client needs a TLS crypto
//! provider: without one the step panicked before it tried to connect.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use serde_json::{json, Value};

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

/// One Kubernetes step: scale a deployment. A server runs it with no
/// entry of the operator, as it deletes nothing.
const SCALE_A_DEPLOYMENT: &str = r#"title: Scale a deployment
description: One Kubernetes step on a cluster that cannot be reached
method[1]:
  - name: scale-api
    activity_type: action
    provider:
      type: native
      plugin: tumult-kubernetes
      function: scale_deployment
      arguments:
        namespace: shop
        name: api
        replicas: 2
rollbacks[0]:
"#;

/// The tool policy of the operator: a service reaches the namespace of the
/// step only when the policy lists it.
const POLICY: &str = "targets[1]: \"namespace:shop\"\n";

/// What the error of a step says when the cluster refused the connection.
const NOT_REACHED: &str = "client error (Connect)";

/// How long the server has for one answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(120);

/// A `tumult-mcp` on stdio, with `home` as its home and its workspace.
struct Server {
    process: Child,
    input: ChildStdin,
    lines: Receiver<String>,
}

impl Server {
    fn start(home: &Path, policy: &Path) -> Self {
        let log = File::create(home.join("stderr.log")).expect("a log file");
        let mut process = Command::new(env!("CARGO_BIN_EXE_tumult-mcp"))
            .current_dir(home)
            .env("HOME", home)
            .env("TUMULT_LAKE_PATH", home.join("lake.duckdb"))
            .env("KUBECONFIG", home.join("kubeconfig.yaml"))
            .env("TUMULT_TOOL_POLICY", policy)
            .env_remove("KUBERNETES_SERVICE_HOST")
            .env_remove("KUBERNETES_SERVICE_PORT")
            .env_remove("RUST_LOG")
            .env_remove("TUMULT_MCP_TOKEN")
            .env_remove("TUMULT_MCP_AUTH_CONFIG")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .expect("start tumult-mcp");
        let input = process.stdin.take().expect("the input of the server");
        let output = process.stdout.take().expect("the output of the server");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        Self {
            process,
            input,
            lines,
        }
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").expect("write to the server");
        self.input.flush().expect("flush to the server");
    }

    /// The answer to the request `id`; other messages are passed over.
    fn answer(&self, id: u64) -> Value {
        loop {
            let line = self
                .lines
                .recv_timeout(ANSWER_WITHIN)
                .expect("the server answers");
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("not JSON-RPC ({e}): {line}"));
            if message["id"] == id {
                return message;
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Cleanup of a test: a server that is gone already is fine.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn a_kubernetes_step_run_over_mcp_fails_with_a_connection_error() {
    let home = tempfile::tempdir().expect("a home");
    std::fs::write(home.path().join("kubeconfig.yaml"), KUBECONFIG).expect("kubeconfig");
    std::fs::write(home.path().join("experiment.toon"), SCALE_A_DEPLOYMENT).expect("experiment");
    let admin = tempfile::tempdir().expect("a folder of the admin");
    let policy = admin.path().join("tools.toon");
    std::fs::write(&policy, POLICY).expect("tool policy");
    let lake = home.path().join("lake.duckdb");
    let mut server = Server::start(home.path(), &policy);

    server.send(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}
        }
    }));
    let ready = server.answer(1);
    assert!(ready.get("result").is_some(), "{ready}");
    server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "tumult_run_experiment",
            "arguments": {
                "experiment_path": "experiment.toon",
                "journal_path": "journal.toon",
                "store_path": lake.to_str().expect("a UTF-8 path")
            }
        }
    }));
    let ran = server.answer(2);

    let report = &ran["result"]["structuredContent"];
    let step = &report["journal"]["method_results"][0];
    assert_eq!(step["name"], "scale-api", "{ran}");
    assert_eq!(step["status"], "failed", "{ran}");
    let error = step["error"].as_str().unwrap_or_default();
    assert!(!error.contains("panicked"), "{error}");
    assert!(error.contains(NOT_REACHED), "{error}");
    assert_eq!(report["ingestion"], "ingested", "{ran}");
}
