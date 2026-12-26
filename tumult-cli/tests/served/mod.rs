//! The daemon and the MCP server, for the tests that ask each way into
//! Tumult the same thing. The daemon is the real API with the run queue
//! and the executor of `tumultd`, over a lake in a temp dir.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde_json::{json, Value};

/// A daemon that serves on loopback.
pub struct Daemon {
    /// Its address.
    pub base: String,
    pub lake: PathBuf,
    pub ingest: tumult_ingest::IngestWriter,
    pub queue: tumult_ingest::RunQueue,
}

/// The API of a daemon under the policy file `policy`, with its lake in
/// `dir`.
pub async fn daemon(dir: &Path, policy: PathBuf) -> Daemon {
    let lake = dir.join("daemon.duckdb");
    let writer = tumult_lake::Store::open(&lake)
        .and_then(|store| store.writer())
        .expect("a lake");
    let ingest = tumult_ingest::IngestWriter::spawn(writer, 16).0;
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(policy),
    };
    let (for_steps, for_check) = (reader.clone(), reader.clone());
    let queue = tumult_ingest::RunQueue::spawn_serving(
        ingest.clone(),
        lake.clone(),
        tumult_ingest::RunQueueConfig::default(),
        Arc::new(move |env| tumult_exec::for_service(&for_steps, env)),
        Arc::new(move |experiment, vars| {
            let policy = tumult_exec::take_policy(&for_check)?;
            tumult_exec::check::check_under(experiment, vars, &policy, |_| ())
                .map_err(|e| e.to_string())
        }),
        Arc::new(move || tumult_exec::take_policy(&reader)),
    );
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        lake.clone(),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics"),
        dir.join("reports"),
        llm,
        tumult_compliance::OrgTree::empty(),
        Some(ingest.clone()),
        Some(queue.clone()),
        None,
        false,
    )
    // A test server: the one who asks for a run may approve it.
    .with_own_environment(Some("dev".into()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move { axum::serve(listener, tumult_api::router(state)).await });
    Daemon {
        base: format!("http://{addr}"),
        lake,
        ingest,
        queue,
    }
}

/// The results of the calls `calls` of the MCP server that `server` starts
/// over stdio.
pub fn mcp_calls(mut server: Command, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut child = server
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the MCP server");
    let mut input = child.stdin.take().expect("its input");
    let mut lines = BufReader::new(child.stdout.take().expect("its output")).lines();
    let mut ask = |id: usize, method: &str, params: Value| {
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(input, "{message}").expect("write a request");
        loop {
            let line = lines.next().expect("an answer").expect("a line");
            let answer: Value = serde_json::from_str(&line).unwrap_or_default();
            if answer["id"] == id {
                return answer["result"].clone();
            }
        }
    };
    ask(
        0,
        "initialize",
        json!({
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "one-check", "version": "0"},
        }),
    );
    let results = calls
        .iter()
        .enumerate()
        .map(|(n, (tool, arguments))| {
            ask(
                n + 1,
                "tools/call",
                json!({"name": tool, "arguments": arguments}),
            )
        })
        .collect();
    let _gone = child.kill();
    let _status = child.wait();
    results
}
