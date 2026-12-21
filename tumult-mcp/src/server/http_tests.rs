//! The Streamable HTTP transport over real HTTP on loopback. Each test starts
//! the real server with `serve` and sends plain HTTP/1.1 requests to it, so
//! the Origin check and the token check run as they do for a real client.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tumult_test_utils::{capture_spans_async, EnvGuard};

use super::{serve, ServeOptions, Transport};

mod identity;

const VIEWER_TOKEN: &str = "viewer-token-of-the-transport-tests-0123456789";
const OPERATOR_TOKEN: &str = "operator-token-of-the-transport-tests-0123456789";
const ORIGINS_ENV: &str = "TUMULT_MCP_ALLOWED_ORIGINS";
const HOSTS_ENV: &str = "TUMULT_MCP_ALLOWED_HOSTS";
const ALLOW_ENV: &str = "TUMULT_MCP_HTTP_ALLOW";

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"transport-test","version":"1.0.0"}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const WHOAMI: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tumult_whoami","arguments":{}}}"#;
const RUN_EXPERIMENT: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tumult_run_experiment","arguments":{"experiment_path":"none.toon"}}}"#;

/// How a test server checks tokens.
#[derive(Clone)]
enum Tokens {
    /// No token is set: the server is open (loopback only).
    None,
    /// A viewer token and an operator token from an auth config file.
    ViewerAndOperator,
    /// The daemon at the URL checks each token for MCP, and the old shared
    /// tokens of [`Tokens::ViewerAndOperator`] are set too.
    Daemon(String),
}

/// A running test server. The temp dir holds its home, its lake, its auth
/// file and its workspace.
struct TestServer {
    port: u16,
    home: tempfile::TempDir,
}

impl TestServer {
    fn workspace(&self) -> std::path::PathBuf {
        self.home.path().join("workspace")
    }
}

/// Bind an ephemeral port and release it, so the server can take it.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Start the real server on `host` and wait until it answers on loopback.
async fn start(
    env: &mut EnvGuard,
    host: &str,
    tokens: Tokens,
    named_origins: Option<&str>,
) -> TestServer {
    env.remove("TUMULT_MCP_RATE_LIMIT_RPS");
    env.remove("TUMULT_MCP_RATE_LIMIT_BURST");
    launch(env, host, tokens, named_origins).await
}

/// Start the real server on loopback as [`start`] does, where each caller
/// may send `burst` requests and then almost none.
async fn start_limited(env: &mut EnvGuard, tokens: Tokens, burst: u32) -> TestServer {
    env.set("TUMULT_MCP_RATE_LIMIT_RPS", "0.01");
    env.set("TUMULT_MCP_RATE_LIMIT_BURST", burst.to_string());
    launch(env, "127.0.0.1", tokens, None).await
}

/// Start the real server with the rate limits of the environment.
async fn launch(
    env: &mut EnvGuard,
    host: &str,
    tokens: Tokens,
    named_origins: Option<&str>,
) -> TestServer {
    let home = tempfile::tempdir().unwrap();
    env.set("HOME", home.path());
    env.set("TUMULT_LAKE_PATH", home.path().join("lake.duckdb"));
    env.remove("TUMULT_DAEMON_URL");
    env.remove("TUMULT_DAEMON_TOKEN");
    env.remove("TUMULT_MCP_TOKEN");
    if !matches!(&tokens, Tokens::Daemon(_)) {
        env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    }
    env.remove(HOSTS_ENV);
    if let Tokens::Daemon(url) = &tokens {
        env.set("TUMULT_DAEMON_URL", url);
    }
    match tokens {
        Tokens::None => {
            env.remove("TUMULT_MCP_AUTH_CONFIG");
        }
        Tokens::ViewerAndOperator | Tokens::Daemon(_) => {
            let path = home.path().join("mcp-auth.toml");
            std::fs::write(
                &path,
                format!(
                    "[[tokens]]\ntoken = \"{VIEWER_TOKEN}\"\nrole = \"viewer\"\n\n\
                     [[tokens]]\ntoken = \"{OPERATOR_TOKEN}\"\nrole = \"operator\"\n"
                ),
            )
            .unwrap();
            env.set("TUMULT_MCP_AUTH_CONFIG", &path);
        }
    }
    match named_origins {
        Some(value) => env.set(ORIGINS_ENV, value),
        None => env.remove(ORIGINS_ENV),
    };

    let workspace = home.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let port = free_port();
    let options = ServeOptions {
        transport: Transport::Http,
        host: host.to_string(),
        port,
        health_port: Some(free_port()),
        workspace: Some(workspace),
        // The operator names the tool policy file of the test home.
        tool_policy: Some(tumult_test_utils::write_tool_policy(
            &home.path().join(".admin/.tumult"),
            std::iter::empty(),
        )),
    };
    tokio::spawn(async move {
        if let Err(error) = serve(options).await {
            panic!("the test server stopped: {error}");
        }
    });
    for attempt in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            return TestServer { port, home };
        }
        assert!(attempt < 99, "the server never listened on port {port}");
        // sleep: interval of the bounded connect poll
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    unreachable!("the poll returns or fails above")
}

/// One HTTP reply: the status code, the head and the body as text.
struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_string())
        })
    }
}

/// A POST of `body` to `/mcp` with the MCP headers and `extra` headers.
fn post_mcp(port: u16, extra: &[(&str, &str)], body: &str) -> String {
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nConnection: close\r\n\
         Content-Length: {}\r\n",
        body.len()
    );
    for (name, value) in extra {
        for part in [*name, ": ", *value, "\r\n"] {
            request.push_str(part);
        }
    }
    request.push_str("\r\n");
    request.push_str(body);
    request
}

/// Send one request on a new connection, and keep the connection.
async fn send(port: u16, request: &str) -> tokio::net::TcpStream {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    stream
}

/// Send one request on a new connection and read its reply.
async fn exchange(port: u16, request: &str, until: Option<&str>) -> Reply {
    let mut stream = send(port, request).await;
    read_reply(&mut stream, until).await
}

/// Read until the server closes the connection, or, for a stream that
/// stays open, until the body holds `until`.
async fn read_reply(stream: &mut tokio::net::TcpStream, until: Option<&str>) -> Reply {
    let mut raw = Vec::new();
    let read = async {
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).await.unwrap();
            raw.extend_from_slice(&chunk[..n]);
            let done = until.is_some_and(|needle| String::from_utf8_lossy(&raw).contains(needle));
            if n == 0 || done {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .expect("the server must finish its reply");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {text:?}"));
    Reply {
        status,
        head: head.to_string(),
        body: body.to_string(),
    }
}

/// Open a session with `headers` and call one tool in it.
async fn call_tool(port: u16, headers: &[(&str, &str)], call: &str) -> Reply {
    let opened = exchange(
        port,
        &post_mcp(port, headers, INITIALIZE),
        Some("\"result\""),
    )
    .await;
    assert_eq!(
        opened.status, 200,
        "initialize: {}\n{}",
        opened.head, opened.body
    );
    let session = opened
        .header("mcp-session-id")
        .expect("initialize must return a session id");
    let mut in_session = headers.to_vec();
    in_session.push(("mcp-session-id", session.as_str()));
    in_session.push(("mcp-protocol-version", "2025-11-25"));
    let note = exchange(port, &post_mcp(port, &in_session, INITIALIZED), None).await;
    assert_eq!(
        note.status, 202,
        "initialized: {}\n{}",
        note.head, note.body
    );
    exchange(port, &post_mcp(port, &in_session, call), Some("\"id\":2")).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_without_origin_and_with_a_valid_token_is_served() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let bearer = format!("Bearer {VIEWER_TOKEN}");

    let reply = call_tool(server.port, &[("Authorization", &bearer)], WHOAMI).await;

    assert_eq!(reply.status, 200, "{}\n{}", reply.head, reply.body);
    assert!(reply.body.contains(r#""role":"viewer""#), "{}", reply.body);
    assert!(
        reply.body.contains(r#""authenticated":true"#),
        "{}",
        reply.body
    );
    assert!(!reply.body.contains("Unauthorized"), "{}", reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_without_origin_and_without_a_token_gets_401() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;

    let reply = exchange(server.port, &post_mcp(server.port, &[], INITIALIZE), None).await;

    assert_eq!(reply.status, 401, "{}\n{}", reply.head, reply.body);
    assert!(reply.body.contains("invalid_token"), "{}", reply.body);
    let challenge = reply
        .header("www-authenticate")
        .expect("a 401 names the scheme");
    assert!(challenge.starts_with("Bearer "), "{challenge}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_sends_another_scheme_than_bearer_gets_401() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let basic = format!("Basic {VIEWER_TOKEN}");

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &[("Authorization", &basic)], INITIALIZE),
        None,
    )
    .await;

    assert_eq!(reply.status, 401, "{}\n{}", reply.head, reply.body);
    assert!(reply.body.contains("Bearer TOKEN"), "{}", reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_paths_of_the_removed_sse_transport_get_the_404_of_any_unknown_path() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::None, None).await;
    let get = |path: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAccept: text/event-stream\r\n\
             Connection: close\r\n\r\n",
            server.port
        )
    };
    let message = format!(
        "POST /messages?sessionId=any HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\
         Content-Type: application/json\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n{INITIALIZE}",
        server.port,
        INITIALIZE.len()
    );

    // Read the head only: a stream that is served would never end.
    let unknown = exchange(server.port, &get("/no-such-path"), Some("\r\n\r\n")).await;
    let stream = exchange(server.port, &get("/sse"), Some("\r\n\r\n")).await;
    let posted = exchange(server.port, &message, Some("\r\n\r\n")).await;

    assert_eq!(unknown.status, 404, "{}", unknown.head);
    assert_eq!(stream.status, 404, "{}", stream.head);
    assert_eq!(posted.status, 404, "{}", posted.head);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_without_origin_and_with_an_unknown_token_gets_401() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let headers = [("Authorization", "Bearer not-a-configured-token")];

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        None,
    )
    .await;

    assert_eq!(reply.status, 401, "{}\n{}", reply.head, reply.body);
    assert!(reply.header("mcp-session-id").is_none(), "{}", reply.head);
    assert!(!reply.body.contains("not-a-configured"), "{}", reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_without_origin_keeps_the_rule_of_its_shared_token() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;

    for token in [VIEWER_TOKEN, OPERATOR_TOKEN] {
        let bearer = format!("Bearer {token}");
        let reply = call_tool(server.port, &[("Authorization", &bearer)], RUN_EXPERIMENT).await;
        assert!(reply.body.contains("shared token"), "{}", reply.body);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_from_an_origin_that_is_not_allowed_gets_403_even_with_a_valid_token() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let bearer = format!("Bearer {OPERATOR_TOKEN}");
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Origin", "http://other-site.test"),
    ];

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        None,
    )
    .await;

    assert_eq!(reply.status, 403, "{}\n{}", reply.head, reply.body);
    assert!(reply.body.contains("Origin"), "{}", reply.body);
    assert!(reply.header("mcp-session-id").is_none(), "{}", reply.head);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_loopback_server_refuses_an_origin_that_is_not_allowed() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::None, None).await;
    let headers = [("Origin", "http://other-site.test")];

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        None,
    )
    .await;

    assert_eq!(reply.status, 403, "{}\n{}", reply.head, reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_loopback_server_serves_a_client_without_origin() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::None, None).await;

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &[], INITIALIZE),
        Some("\"result\""),
    )
    .await;

    assert_eq!(reply.status, 200, "{}\n{}", reply.head, reply.body);
    assert!(reply.header("mcp-session-id").is_some(), "{}", reply.head);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_from_a_loopback_origin_is_served() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let bearer = format!("Bearer {VIEWER_TOKEN}");
    let origin = format!("http://localhost:{}", server.port);
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Origin", origin.as_str()),
    ];

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        Some("\"result\""),
    )
    .await;

    assert_eq!(reply.status, 200, "{}\n{}", reply.head, reply.body);
    assert!(reply.header("mcp-session-id").is_some(), "{}", reply.head);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wide_bind_serves_an_origin_named_in_the_setting() {
    let mut env = EnvGuard::lock();
    let server = start(
        &mut env,
        "0.0.0.0",
        Tokens::ViewerAndOperator,
        Some("https://first.example.test, https://mcp.example.test/"),
    )
    .await;
    let bearer = format!("Bearer {VIEWER_TOKEN}");
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Origin", "https://mcp.example.test"),
    ];

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        Some("\"result\""),
    )
    .await;

    assert_eq!(reply.status, 200, "{}\n{}", reply.head, reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wide_bind_without_the_setting_refuses_a_host_name_origin() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "0.0.0.0", Tokens::ViewerAndOperator, None).await;
    let bearer = format!("Bearer {VIEWER_TOKEN}");
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Origin", "https://mcp.example.test"),
    ];

    let reply = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        None,
    )
    .await;

    assert_eq!(reply.status, 403, "{}\n{}", reply.head, reply.body);
}

/// A server beside a test daemon, where `operator` runs experiments over
/// HTTP with the token for MCP of an operator. The journal of a run goes
/// to the daemon with a token of the same operator for the API.
struct Running {
    server: TestServer,
    operator: String,
    _lake: tempfile::TempDir,
}

/// Start a [`Running`] server.
async fn start_running(env: &mut EnvGuard) -> Running {
    let lake = tempfile::tempdir().unwrap();
    let (url, people) = identity::daemon(&lake.path().join("daemon.duckdb")).await;
    let server = start(env, "127.0.0.1", Tokens::Daemon(url), None).await;
    env.set("TUMULT_DAEMON_TOKEN", &people.olga_api);
    Running {
        server,
        operator: people.olga,
        _lake: lake,
    }
}

/// Write an experiment into the workspace of the server, run it over HTTP
/// with `option` next to its path, and give the reply and whether it ran.
async fn run_over_http(running: &Running, option: &str) -> (Reply, bool) {
    let server = &running.server;
    let mark = server.home.path().join("ran");
    let _ = std::fs::remove_file(&mark);
    crate::tools::test_support::write_marking_experiment(&server.workspace(), &mark);
    // The operator allows the step of the experiment, as it is now.
    tumult_test_utils::allow_steps_in_folder(
        &server.home.path().join(".admin"),
        &server.workspace(),
    );
    let bearer = format!("Bearer {}", running.operator);
    let call = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"tumult_run_experiment","arguments":{{"experiment_path":"test.toon","force":true,{option}}}}}}}"#
    );
    let reply = call_tool(server.port, &[("Authorization", &bearer)], &call).await;
    (reply, mark.exists())
}

const NEVER: &str = r#""rollback_strategy":"never""#;
const NO_INGEST: &str = r#""no_ingest":true"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_over_http_is_refused_without_a_rollback_and_without_a_stored_journal() {
    let mut env = EnvGuard::lock();
    env.remove(ALLOW_ENV);
    let running = start_running(&mut env).await;

    for (option, argument, name) in [
        (NEVER, "rollback_strategy", "never"),
        (NO_INGEST, "no_ingest", "no_ingest"),
    ] {
        let (reply, ran) = run_over_http(&running, option).await;

        assert!(!ran, "{option}: {}", reply.body);
        assert!(reply.body.contains(argument), "{option}: {}", reply.body);
        assert!(
            reply.body.contains(&format!("{name} in {ALLOW_ENV}")),
            "{option}: {}",
            reply.body
        );
    }
    assert!(!running.server.workspace().join("journal.toon").exists());

    for option in [
        r#""rollback_strategy":"always""#,
        r#""rollback_strategy":"on-deviation","no_ingest":false"#,
    ] {
        let (reply, ran) = run_over_http(&running, option).await;
        assert!(ran, "{option}: {}", reply.body);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_setting_allows_over_http_the_options_it_names_and_no_other() {
    for (setting, allowed, refused) in [
        (" never ", &[NEVER][..], &[NO_INGEST][..]),
        ("no_ingest", &[NO_INGEST][..], &[NEVER][..]),
        ("never,no_ingest,", &[NEVER, NO_INGEST][..], &[][..]),
        ("", &[][..], &[NEVER, NO_INGEST][..]),
    ] {
        let mut env = EnvGuard::lock();
        env.set(ALLOW_ENV, setting);
        let running = start_running(&mut env).await;
        for option in allowed {
            let (reply, ran) = run_over_http(&running, option).await;
            assert!(ran, "{setting:?} {option}: {}", reply.body);
        }
        for option in refused {
            let (reply, ran) = run_over_http(&running, option).await;
            assert!(!ran, "{setting:?} {option}: {}", reply.body);
        }
    }
}

/// The error of a server over HTTP that `setting` with `value` stops.
async fn refused_start(setting: &str, value: &str) -> String {
    let home = tempfile::tempdir().unwrap();
    let mut env = EnvGuard::lock();
    env.set("HOME", home.path());
    env.remove("TUMULT_MCP_TOKEN");
    env.remove("TUMULT_MCP_AUTH_CONFIG");
    env.set(setting, value);

    let started = tokio::time::timeout(
        Duration::from_secs(5),
        serve(ServeOptions {
            transport: Transport::Http,
            port: free_port(),
            health_port: Some(free_port()),
            workspace: Some(home.path().to_path_buf()),
            ..ServeOptions::default()
        }),
    )
    .await
    .expect("the server stops and does not serve");

    started
        .expect_err("a setting that is not valid")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_the_setting_does_not_know_stops_the_start_over_http() {
    let error = refused_start(ALLOW_ENV, "never,always").await;
    assert!(error.contains(ALLOW_ENV), "{error}");
    assert!(error.contains("'always'"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_allowed_host_that_is_not_a_host_name_stops_the_start_over_http() {
    let error = refused_start(HOSTS_ENV, "tumult-mcp,https://mcp.example.test").await;
    assert!(error.contains(HOSTS_ENV), "{error}");
    assert!(error.contains("https://mcp.example.test"), "{error}");
}

/// The trace of someone else than the caller of a test.
const OTHER_TRACE: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";

/// Calls `tool` from within a trace, and gives the spans the call left in
/// that trace, each with the name of its parent. The caller names a trace in
/// the `header` of the request and in the `_meta` of the call: `mine`,
/// `other`, or none.
async fn spans_in_the_trace_of_the_caller(
    port: u16,
    tool: &str,
    arguments: serde_json::Value,
    (header, meta): (&str, &str),
) -> Vec<(String, String)> {
    let call = async {
        let context = opentelemetry::Context::current();
        let mine = tumult_otel::propagation::current_traceparent(&context).unwrap();
        let named = |trace: &str| trace.replace("mine", &mine).replace("other", OTHER_TRACE);
        let (header, meta) = (named(header), named(meta));
        let mut headers = Vec::new();
        if !header.is_empty() {
            headers.push(("traceparent", header.as_str()));
        }
        let mut params = serde_json::json!({ "name": tool, "arguments": arguments });
        if !meta.is_empty() {
            params["_meta"]["traceparent"] = meta.into();
        }
        let call = serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": params,
        });
        call_tool(port, &headers, &call.to_string()).await
    };
    let (reply, spans) = capture_spans_async(call).await;
    assert!(reply.body.contains(r#""id":2"#), "{}", reply.body);
    let name_of = |id| {
        let span = spans.iter().find(|span| span.span_context.span_id() == id);
        span.map_or("the caller".to_string(), |span| span.name.to_string())
    };
    spans
        .iter()
        .map(|span| (span.name.to_string(), name_of(span.parent_span_id)))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_span_of_a_call_joins_the_trace_its_caller_names() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::None, None).await;
    for (named, joins) in [
        (("mine", ""), true),
        (("", "mine"), true),
        // The call itself says more than the request that carries it.
        (("other", "mine"), true),
        (("mine", "other"), false),
        (("", ""), false),
        (("not a trace", ""), false),
    ] {
        let arguments = serde_json::json!({});
        let spans =
            spans_in_the_trace_of_the_caller(server.port, "tumult_whoami", arguments, named).await;
        let expected = [("mcp.tool.call".to_string(), "the caller".to_string())];
        assert_eq!(spans, expected[..usize::from(joins)], "{named:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_span_of_an_agentic_check_nests_under_the_span_of_its_call() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::None, None).await;
    for tool in ["tumult_agentic_smoke", "tumult_agentic_run_experiment"] {
        let arguments = serde_json::json!({ "scenario": "tool-timeout-fallback" });
        let spans =
            spans_in_the_trace_of_the_caller(server.port, tool, arguments, ("mine", "")).await;
        let nested = (
            "tumult.agentic.tool".to_string(),
            "mcp.tool.call".to_string(),
        );
        assert!(spans.contains(&nested), "{tool}: {spans:?}");
    }
}
