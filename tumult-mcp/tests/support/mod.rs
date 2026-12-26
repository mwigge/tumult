//! The real `tumult-mcp` process, for the tests that speak to it as a client
//! does: newline-delimited JSON-RPC over stdio, and Streamable HTTP. Nothing
//! here names a type of the MCP SDK, so a test that uses it says what a
//! client sees, whatever the server is built on.

// Each test file uses its own part of this module.
#![allow(dead_code)]

pub mod daemon;
pub mod facts_lake;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// How long a test waits for an answer that has to come.
const ANSWER_WAIT: Duration = Duration::from_secs(120);

/// The folder the admin of a test server keeps its tool policy in.
fn admin_of(home: &Path) -> PathBuf {
    home.join(".admin")
}

/// The admin of a test server allows the steps of the experiments in
/// `workspace` as they are now, in the tool policy file its operator names.
fn allow_the_steps_in(home: &Path, workspace: &Path) {
    tumult_test_utils::allow_steps_in_folder(&admin_of(home), workspace);
}

/// The `tumult-mcp` program with `home` as its home and `lake` as its lake,
/// and without any setting of the machine the test runs on. Its operator
/// names the tool policy file of [`allow_the_steps_in`].
fn program(workspace: &Path, home: &Path, lake: &Path, env: &[(&str, &str)]) -> Command {
    // The file the operator names is there before the server starts.
    let policy = admin_of(home).join(".tumult").join("tools.toon");
    if !policy.exists() {
        let folder = admin_of(home).join(".tumult");
        std::fs::create_dir_all(&folder).expect("the folder of the admin");
        tumult_test_utils::write_tool_policy(&folder, std::iter::empty());
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumult-mcp"));
    command
        .current_dir(workspace)
        // As a shell does: without it a server in a folder behind a link, such
        // as each temp folder on macOS, does not know the name with the link.
        .env("PWD", workspace)
        .env("HOME", home)
        .env("TUMULT_LAKE_PATH", lake)
        .env(
            "TUMULT_TOOL_POLICY",
            admin_of(home).join(".tumult").join("tools.toon"),
        );
    for setting in [
        "TUMULT_ANALYTICS_PATH",
        "TUMULT_MCP_TOKEN",
        "TUMULT_MCP_AUTH_CONFIG",
        "TUMULT_MCP_WORKSPACE",
        "TUMULT_MCP_ALLOWED_HOSTS",
        "TUMULT_MCP_ALLOWED_ORIGINS",
        "TUMULT_MCP_KRONIKA_URL",
        "TUMULT_MCP_RATE_LIMIT_RPS",
        "TUMULT_MCP_RATE_LIMIT_BURST",
        "TUMULT_MCP_CALLS_AT_ONCE",
        "TUMULT_DAEMON_URL",
        "TUMULT_DAEMON_TOKEN",
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "RUST_LOG",
        "TUMULT_PLUGIN_PATH",
    ] {
        command.env_remove(setting);
    }
    command.envs(env.iter().copied());
    command
}

/// Send `signal` to the process `pid`.
#[cfg(unix)]
pub fn signal(pid: u32, signal: &str) {
    let sent = Command::new("kill")
        .args([format!("-{signal}"), pid.to_string()])
        .status()
        .expect("run kill");
    assert!(sent.success(), "kill -{signal} {pid}");
}

/// How `child` ended, or `None` when it still runs after `wait`.
pub fn ended_within(child: &mut Child, wait: Duration) -> Option<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("ask for the exit status") {
            return Some(status);
        }
        if start.elapsed() > wait {
            return None;
        }
        // sleep: interval of the bounded exit poll
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A `tumult-mcp` server on stdio, started in a workspace of its own.
pub struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
    home: PathBuf,
    workspace: PathBuf,
}

impl Server {
    /// Start the server in `workspace`, with `home` as its home and `lake`
    /// as its configured lake, and finish the `initialize` handshake.
    pub fn start(workspace: &Path, home: &Path, lake: &Path) -> Self {
        Self::start_with(workspace, home, lake, &[])
    }

    /// [`Server::start`], with the variables of `env` set as well.
    pub fn start_with(workspace: &Path, home: &Path, lake: &Path, env: &[(&str, &str)]) -> Self {
        Self::start_given(workspace, home, lake, env, &[])
    }

    /// [`Server::start_with`], with the flags `args`.
    pub fn start_given(
        workspace: &Path,
        home: &Path,
        lake: &Path,
        env: &[(&str, &str)],
        args: &[&str],
    ) -> Self {
        let mut server = Self::spawn(workspace, home, lake, env, args);
        server.initialize("2025-06-18");
        server
    }

    /// [`Server::start_given`], without the handshake.
    pub fn spawn(
        workspace: &Path,
        home: &Path,
        lake: &Path,
        env: &[(&str, &str)],
        args: &[&str],
    ) -> Self {
        let child = program(workspace, home, lake, env)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tumult-mcp");
        Self::of(child, workspace, home)
    }

    /// The server on stdio with a health port of its own, and that port.
    pub fn start_with_health(workspace: &Path, home: &Path, lake: &Path) -> (Self, u16) {
        let mut child = program(workspace, home, lake, &SAYS_ITS_PORTS)
            .args(["--health-port", "0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start tumult-mcp");
        let log = log_of(&mut child);
        let mut server = Self::of(child, workspace, home);
        let [port] = ports_said(&log, ["mcp.health.listening"]);
        server.initialize("2025-06-18");
        (server, port)
    }

    /// The server that runs as `child`, which gives its input and output.
    fn of(mut child: Child, workspace: &Path, home: &Path) -> Self {
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            next_id: 0,
            home: home.to_path_buf(),
            workspace: workspace.to_path_buf(),
        }
    }

    /// Ask for the revision `protocol` of the standard, and give the answer.
    pub fn initialize(&mut self, protocol: &str) -> Value {
        let answer = self.request("initialize", initialize_params(protocol));
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        answer
    }

    pub fn send(&mut self, message: &Value) {
        self.send_line(&message.to_string());
    }

    /// Send one line as it is, also one that is no JSON.
    pub fn send_line(&mut self, line: &str) {
        allow_the_steps_in(&self.home, &self.workspace);
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{line}").expect("write a request");
        stdin.flush().expect("flush a request");
    }

    /// Send one request and return its answer: the `result` or the `error`.
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.request_within(method, params, ANSWER_WAIT)
            .unwrap_or_else(|| panic!("the server gave no answer to {method}"))
    }

    /// [`Server::request`], or `None` when no answer comes within `wait`.
    pub fn request_within(&mut self, method: &str, params: Value, wait: Duration) -> Option<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        message["params"] = params;
        self.send(&message);
        self.message_within(wait, |message| message["id"] == id)
    }

    /// The next message `wanted` takes, or `None` when none comes within
    /// `wait` or the server closes its output.
    pub fn message_within(
        &mut self,
        wait: Duration,
        wanted: impl Fn(&Value) -> bool,
    ) -> Option<Value> {
        let start = Instant::now();
        while let Some(left) = wait.checked_sub(start.elapsed()) {
            let line = self.lines.recv_timeout(left).ok()?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if wanted(&message) {
                return Some(message);
            }
        }
        None
    }

    /// Call `tool` with `arguments` and return its result.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let mut params = json!({ "name": tool });
        params["arguments"] = arguments;
        let answer = self.request("tools/call", params);
        answer
            .get("result")
            .cloned()
            .unwrap_or_else(|| panic!("{tool} answered no result: {answer}"))
    }

    /// The tools the server lists.
    pub fn tools(&mut self) -> Vec<Value> {
        let answer = self.request("tools/list", json!({}));
        answer["result"]["tools"]
            .as_array()
            .unwrap_or_else(|| panic!("tools/list answered no tools: {answer}"))
            .clone()
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Close the input of the server, as a client that goes away does.
    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    /// How the server ended, or `None` when it still runs after `wait`.
    pub fn ended_within(&mut self, wait: Duration) -> Option<ExitStatus> {
        ended_within(&mut self.child, wait)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The parameters of an `initialize` request for the revision `protocol`.
pub fn initialize_params(protocol: &str) -> Value {
    json!({
        "protocolVersion": protocol,
        "capabilities": {},
        "clientInfo": { "name": "wire-test", "version": "0.0.0" },
    })
}

/// The revision of the standard without a handshake and without sessions.
pub const STATELESS: &str = "2026-07-28";

/// `params` with what each request of the revision [`STATELESS`] says about
/// itself.
pub fn stateless(params: &Value) -> Value {
    let mut params = params.clone();
    let meta = &mut params["_meta"];
    meta["io.modelcontextprotocol/protocolVersion"] = json!(STATELESS);
    meta["io.modelcontextprotocol/clientInfo"] = json!({ "name": "wire-test", "version": "0.0.0" });
    meta["io.modelcontextprotocol/clientCapabilities"] = json!({});
    params
}

/// The text of a tool result.
pub fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

pub fn is_error(result: &Value) -> bool {
    result["isError"] == true
}

/// A temp folder with a workspace, a home and a lake path outside the
/// workspace, as a user has them.
pub struct Setup {
    _root: tempfile::TempDir,
    pub workspace: PathBuf,
    pub home: PathBuf,
    pub lake: PathBuf,
    pub outside: PathBuf,
}

impl Setup {
    pub fn new() -> Self {
        let root = tempfile::tempdir().expect("temp dir");
        let workspace = root.path().join("ws");
        let home = root.path().join("home");
        let lakes = root.path().join("lakes");
        let outside = root.path().join("outside");
        for dir in [&workspace, &home, &lakes, &outside] {
            std::fs::create_dir_all(dir).expect("create a folder");
        }
        Self {
            workspace,
            home,
            lake: lakes.join("lake.duckdb"),
            outside,
            _root: root,
        }
    }

    pub fn server(&self) -> Server {
        Server::start(&self.workspace, &self.home, &self.lake)
    }

    /// A stdio server whose input is a socket the test holds open. rmcp reads
    /// a socket with the stdin of Tokio, as it reads every stdin on macOS: a
    /// read that cannot be cancelled. The server and the other end.
    #[cfg(unix)]
    pub fn server_on_a_socket(&self) -> (Child, std::os::unix::net::UnixStream) {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().expect("a socket pair");
        let child = program(&self.workspace, &self.home, &self.lake, &[])
            .stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tumult-mcp");
        (child, ours)
    }

    /// [`Setup::server`], with the variables of `env` set as well.
    pub fn server_with(&self, env: &[(&str, &str)]) -> Server {
        Server::start_with(&self.workspace, &self.home, &self.lake, env)
    }

    /// The `tumult-mcp` program of this setup, with the variables of `env`
    /// set, for a test that reads what the server says when it ends.
    pub fn command(&self, env: &[(&str, &str)]) -> Command {
        program(&self.workspace, &self.home, &self.lake, env)
    }

    /// The tool policy file the operator of a test server names.
    pub fn named_policy(&self) -> PathBuf {
        admin_of(&self.home).join(".tumult").join("tools.toon")
    }

    /// [`Setup::named_policy`], with the steps of the workspace allowed.
    pub fn policy_of_the_steps(&self) -> PathBuf {
        allow_the_steps_in(&self.home, &self.workspace);
        self.named_policy()
    }

    /// [`Setup::server_with`], without the handshake.
    pub fn bare_server(&self, env: &[(&str, &str)]) -> Server {
        Server::spawn(&self.workspace, &self.home, &self.lake, env, &[])
    }

    /// The server over HTTP on loopback, with the variables of `env` set.
    pub fn http_server(&self, env: &[(&str, &str)]) -> HttpServer {
        HttpServer::start(self, env)
    }

    /// Write an auth config with one token per role, and give its path. The
    /// token of a role is [`token`].
    pub fn auth_config(&self) -> String {
        let config = ["viewer", "operator", "approver", "admin"]
            .map(|role| {
                let token = token(role);
                format!("[[tokens]]\ntoken = \"{token}\"\nrole = \"{role}\"\n\n")
            })
            .concat();
        let path = self.home.join("mcp-auth.toml");
        std::fs::write(&path, config).expect("write the auth config");
        path.to_str().expect("a UTF-8 path").to_owned()
    }
}

/// The token [`Setup::auth_config`] gives the role `role`.
pub fn token(role: &str) -> String {
    format!("{role}-token-of-the-wire-tests-0123456789")
}

/// Write, as `name` in `dir`, an experiment whose one action runs `path`
/// with `arguments`.
pub fn write_process_experiment(dir: &Path, name: &str, path: &str, arguments: &[&str]) {
    write_experiment(dir, name, &process_experiment(path, arguments));
}

/// [`write_process_experiment`], with what an agent has to give a fault: a
/// guard, a rollback, an environment and a blast radius.
pub fn write_whole_experiment(dir: &Path, name: &str, path: &str, arguments: &[&str]) {
    use tumult_core::types::{Activity, ActivityType, ExperimentTarget, Guard};
    let mut experiment = process_experiment(path, arguments);
    experiment.rollbacks = vec![Activity {
        name: "undo".into(),
        ..process_experiment("true", &[]).method.remove(0)
    }];
    experiment.guards = vec![Guard {
        name: "healthy".into(),
        probe: Activity {
            name: "look".into(),
            activity_type: ActivityType::Probe,
            provider: process_experiment("echo", &["up"])
                .method
                .remove(0)
                .provider,
            tolerance: Some(tumult_core::types::Tolerance::Regex {
                pattern: "^up".into(),
            }),
            ..Default::default()
        },
        min_breaches: 1,
        back_within_s: None,
    }];
    experiment.target = Some(ExperimentTarget {
        system: "shop".into(),
        technology: None,
        environment: Some("staging".into()),
        criticality: None,
        namespace: None,
        version: None,
    });
    experiment.blast_radius = Some("One file".into());
    write_experiment(dir, name, &experiment);
}

fn write_experiment(dir: &Path, name: &str, experiment: &tumult_core::types::Experiment) {
    let toon = tumult_core::toon::write(experiment).expect("encode the experiment");
    std::fs::write(dir.join(name), toon).expect("write the experiment");
}

fn process_experiment(path: &str, arguments: &[&str]) -> tumult_core::types::Experiment {
    tumult_core::types::Experiment {
        title: "Stdio test experiment".into(),
        method: vec![tumult_core::types::Activity {
            name: "echo-action".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: path.into(),
                arguments: arguments.iter().map(ToString::to_string).collect(),
                env: std::collections::HashMap::new(),
                timeout_s: Some(60.0),
            },
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// The settings that make a server write each of its start lines as JSON.
const SAYS_ITS_PORTS: [(&str, &str); 2] = [("RUST_LOG", "info"), ("TUMULT_LOG_FORMAT", "json")];

/// The log lines of `child`, read to their end so that it never waits for
/// its reader.
fn log_of(child: &mut Child) -> Receiver<String> {
    let stderr = BufReader::new(child.stderr.take().expect("stderr"));
    let (sender, lines) = channel();
    std::thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            // The test stops listening once it knows the ports.
            let _ = sender.send(line);
        }
    });
    lines
}

/// The ports a server on port 0 got, by the name of the log line that says
/// so. The system picks them as the server binds, so no other process can
/// take one in between.
fn ports_said<const N: usize>(log: &Receiver<String>, events: [&str; N]) -> [u16; N] {
    let mut seen = String::new();
    let mut ports = [None; N];
    let start = Instant::now();
    while ports.contains(&None) {
        let left = ANSWER_WAIT.saturating_sub(start.elapsed());
        let line = log
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("the server did not say its ports: {seen}"));
        let said: Value = serde_json::from_str(&line).unwrap_or_default();
        for (event, port) in events.iter().zip(&mut ports) {
            if said["event.name"] == *event {
                *port = said["server.port"]
                    .as_u64()
                    .map(|port| u16::try_from(port).expect("a port"));
            }
        }
        seen.push_str(&line);
        seen.push('\n');
    }
    ports.map(|port| port.expect("each port was said"))
}

/// A `tumult-mcp` server on Streamable HTTP, on a loopback port of its own.
pub struct HttpServer {
    child: Child,
    home: PathBuf,
    workspace: PathBuf,
    pub port: u16,
    pub health_port: u16,
    client: reqwest::Client,
    runtime: tokio::runtime::Runtime,
}

impl HttpServer {
    fn start(setup: &Setup, env: &[(&str, &str)]) -> Self {
        let mut child = program(&setup.workspace, &setup.home, &setup.lake, env)
            .envs(SAYS_ITS_PORTS)
            .args(["--transport", "http", "--port", "0", "--health-port", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start tumult-mcp");
        let log = log_of(&mut child);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let mut server = Self {
            child,
            home: setup.home.clone(),
            workspace: setup.workspace.clone(),
            port: 0,
            health_port: 0,
            client: reqwest::Client::builder()
                .no_proxy()
                .pool_max_idle_per_host(0)
                .build()
                .expect("an HTTP client"),
            runtime,
        };
        [server.port, server.health_port] =
            ports_said(&log, ["mcp.server.listening", "mcp.health.listening"]);
        server
    }

    /// POST `body` to `/mcp` with the MCP headers and `headers`, and read
    /// the reply to its end, or up to the answer with the id of `body`.
    pub fn post(&self, headers: &[(&str, &str)], body: &Value) -> Reply {
        self.send(reqwest::Method::POST, headers, Some(body))
    }

    pub fn send(
        &self,
        method: reqwest::Method,
        headers: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Reply {
        allow_the_steps_in(&self.home, &self.workspace);
        let mut request = self
            .client
            .request(method, format!("http://127.0.0.1:{}/mcp", self.port))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .timeout(ANSWER_WAIT);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let id = body.map_or(Value::Null, |body| body["id"].clone());
        if let Some(body) = body {
            request = request.body(body.to_string());
        }
        self.runtime.block_on(async move {
            let mut response = request.send().await.expect("the server replies");
            let mut reply = Reply {
                status: response.status().as_u16(),
                headers: response.headers().clone(),
                body: String::new(),
            };
            while let Some(chunk) = response.chunk().await.expect("read the reply") {
                reply.body.push_str(&String::from_utf8_lossy(&chunk));
                if !id.is_null() && reply.message(&id).is_some() {
                    break;
                }
            }
            reply
        })
    }

    /// Open a session of revision 2025-11-25 with the token `token`.
    pub fn session(&self, token: Option<&str>) -> Session<'_> {
        Session::open(self, token)
    }

    /// Send one request of the revision [`STATELESS`], which needs no
    /// session, with the token `token` and the headers `extra`.
    pub fn ask(
        &self,
        token: Option<&str>,
        extra: &[(&str, &str)],
        method: &str,
        params: &Value,
    ) -> Reply {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![("mcp-protocol-version", STATELESS), ("mcp-method", method)];
        let name = params["name"].as_str().or(params["uri"].as_str());
        headers.extend(name.map(|name| ("mcp-name", name)));
        headers.extend(
            bearer
                .iter()
                .map(|bearer| ("authorization", bearer.as_str())),
        );
        headers.extend_from_slice(extra);
        let params = stateless(params);
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        self.post(&headers, &body)
    }

    /// The body the health port gives, read over a plain socket.
    pub fn health(&self) -> String {
        health(self.health_port)
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// How the server ended, or `None` when it still runs after `wait`.
    pub fn ended_within(&mut self, wait: Duration) -> Option<ExitStatus> {
        ended_within(&mut self.child, wait)
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The reply of the health endpoint on `port`, once it listens.
pub fn health(port: u16) -> String {
    for _ in 0..1500 {
        let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else {
            // sleep: interval of the bounded connect poll
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .expect("ask for the health");
        let mut reply = String::new();
        stream.read_to_string(&mut reply).expect("read the health");
        return reply;
    }
    panic!("the health endpoint never listened on port {port}");
}

/// One HTTP reply.
pub struct Reply {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: String,
}

impl Reply {
    /// The JSON-RPC message with the id `id`, from a JSON body or from a
    /// stream of events.
    pub fn message(&self, id: &Value) -> Option<Value> {
        self.body
            .lines()
            .map(|line| line.strip_prefix("data:").unwrap_or(line).trim())
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|message| message["id"] == *id)
    }

    /// The body, which is one JSON value.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {} {}", self.status, self.body))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

/// A session of revision 2025-11-25 over HTTP.
pub struct Session<'a> {
    server: &'a HttpServer,
    pub id: String,
    token: Option<String>,
}

impl<'a> Session<'a> {
    fn open(server: &'a HttpServer, token: Option<&str>) -> Self {
        let opening = json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": initialize_params("2025-11-25"),
        });
        let bearer = token.map(|token| format!("Bearer {token}"));
        let headers: Vec<(&str, &str)> = bearer
            .iter()
            .map(|bearer| ("authorization", bearer.as_str()))
            .collect();
        let opened = server.post(&headers, &opening);
        let id = opened
            .header("mcp-session-id")
            .unwrap_or_else(|| panic!("no session: {} {}", opened.status, opened.body))
            .to_owned();
        let session = Self {
            server,
            id,
            token: token.map(str::to_owned),
        };
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let noted = session.post_as(session.token.as_deref(), &note);
        assert_eq!(noted.status, 202, "{}", noted.body);
        session
    }

    /// POST `body` in this session with the token `token`.
    pub fn post_as(&self, token: Option<&str>, body: &Value) -> Reply {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![
            ("mcp-session-id", self.id.as_str()),
            ("mcp-protocol-version", "2025-11-25"),
        ];
        headers.extend(
            bearer
                .iter()
                .map(|bearer| ("authorization", bearer.as_str())),
        );
        self.server.post(&headers, body)
    }

    /// Resume, with the token `token`, the stream that gave `last_event`,
    /// and return what it sends in `wait`.
    pub fn resume_as(&self, token: Option<&str>, last_event: &str, wait: Duration) -> String {
        let server = self.server;
        let mut request = server
            .client
            .get(format!("http://127.0.0.1:{}/mcp", server.port))
            .header("accept", "text/event-stream")
            .header("mcp-session-id", &self.id)
            .header("mcp-protocol-version", "2025-11-25")
            .header("last-event-id", last_event);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let mut read = String::new();
        server.runtime.block_on(async {
            let reading = async {
                let mut reply = request.send().await.expect("the server replies");
                while let Some(chunk) = reply.chunk().await.expect("read the stream") {
                    read.push_str(&String::from_utf8_lossy(&chunk));
                }
            };
            // A stream stays open, so the end of the wait is the usual one.
            let _ = tokio::time::timeout(wait, reading).await;
        });
        read
    }

    /// Send one request with the token `token` and return its answer.
    pub fn request_as(&self, token: Option<&str>, method: &str, params: &Value) -> Value {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let reply = self.post_as(token, &body);
        reply
            .message(&json!(id))
            .unwrap_or_else(|| panic!("no answer to {method}: {} {}", reply.status, reply.body))
    }

    /// Send one request with the token of the session and return its answer.
    pub fn request(&self, method: &str, params: &Value) -> Value {
        self.request_as(self.token.as_deref(), method, params)
    }

    /// Call `tool` with the token `token` and return its result.
    pub fn call_as(&self, token: Option<&str>, tool: &str, arguments: &Value) -> Value {
        let params = json!({ "name": tool, "arguments": arguments });
        let answer = self.request_as(token, "tools/call", &params);
        answer
            .get("result")
            .cloned()
            .unwrap_or_else(|| panic!("{tool} answered no result: {answer}"))
    }

    /// Call `tool` with the token of the session and return its result.
    pub fn call(&self, tool: &str, arguments: &Value) -> Value {
        self.call_as(self.token.as_deref(), tool, arguments)
    }
}
