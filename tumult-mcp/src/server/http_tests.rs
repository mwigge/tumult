//! The Streamable HTTP transport over real HTTP on loopback. Each test starts
//! the real server with `serve` and sends plain HTTP/1.1 requests to it, so
//! the Origin check and the token check run as they do for a real client.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tumult_test_utils::EnvGuard;

use super::{serve, ServeOptions, Transport};

const VIEWER_TOKEN: &str = "viewer-token-of-the-transport-tests-0123456789";
const OPERATOR_TOKEN: &str = "operator-token-of-the-transport-tests-0123456789";
const ORIGINS_ENV: &str = "TUMULT_MCP_ALLOWED_ORIGINS";

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"transport-test","version":"1.0.0"}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const WHOAMI: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tumult_whoami","arguments":{}}}"#;
const RUN_EXPERIMENT: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tumult_run_experiment","arguments":{"experiment_path":"none.toon"}}}"#;

/// How a test server checks tokens.
#[derive(Clone, Copy)]
enum Tokens {
    /// No token is set: the server is open (loopback only).
    None,
    /// A viewer token and an operator token from an auth config file.
    ViewerAndOperator,
}

/// A running test server. The temp dir holds its home and its auth file.
struct TestServer {
    port: u16,
    _home: tempfile::TempDir,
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
    let home = tempfile::tempdir().unwrap();
    env.set("HOME", home.path());
    env.remove("TUMULT_MCP_TOKEN");
    env.remove("TUMULT_MCP_RATE_LIMIT_RPS");
    env.remove("TUMULT_MCP_RATE_LIMIT_BURST");
    match tokens {
        Tokens::None => {
            env.remove("TUMULT_MCP_AUTH_CONFIG");
        }
        Tokens::ViewerAndOperator => {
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

    let port = free_port();
    let options = ServeOptions {
        transport: Transport::Http,
        host: host.to_string(),
        port,
        health_port: Some(free_port()),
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
            return TestServer { port, _home: home };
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

/// Open a session of the older SSE transport, without an Origin, and return
/// its connection and the message endpoint it names. The session lives as
/// long as the connection.
async fn open_sse_session(port: u16) -> (tokio::net::TcpStream, String) {
    let open = format!(
        "GET /sse HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\
         Connection: close\r\n\r\n"
    );
    let mut connection = send(port, &open).await;
    let stream = read_reply(&mut connection, Some("sessionId=")).await;
    assert_eq!(stream.status, 200, "{}\n{}", stream.head, stream.body);
    let endpoint = stream
        .body
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .expect("the stream names its message endpoint")
        .to_string();
    assert!(endpoint.starts_with("/messages?sessionId="), "{endpoint}");
    (connection, endpoint)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_older_sse_transport_takes_a_message_sent_as_soon_as_its_session_opens() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::None, None).await;

    // A client sends its first message the moment it reads the endpoint.
    // Several sessions give a late start of a session stream more chances
    // to show.
    for session in 0..20 {
        let (connection, endpoint) = open_sse_session(server.port).await;
        let message = format!(
            "POST {endpoint} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\
             Content-Type: application/json\r\nConnection: close\r\n\
             Content-Length: {}\r\n\r\n{INITIALIZE}",
            server.port,
            INITIALIZE.len()
        );
        let accepted = exchange(server.port, &message, None).await;
        drop(connection);

        assert_eq!(
            accepted.status, 202,
            "session {session}: {}\n{}",
            accepted.head, accepted.body
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_without_origin_and_with_an_unknown_token_is_refused_by_the_tool() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;

    let reply = call_tool(
        server.port,
        &[("Authorization", "Bearer not-a-configured-token")],
        WHOAMI,
    )
    .await;

    assert!(reply.body.contains("Unauthorized"), "{}", reply.body);
    assert!(
        !reply.body.contains(r#""authenticated":true"#),
        "{}",
        reply.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_without_origin_keeps_the_role_check_of_its_token() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let bearer = format!("Bearer {VIEWER_TOKEN}");

    let reply = call_tool(server.port, &[("Authorization", &bearer)], RUN_EXPERIMENT).await;

    assert!(
        reply.body.contains("requires the 'operator' role"),
        "{}",
        reply.body
    );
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
