//! Who calls over HTTP. A token for MCP that the daemon made names its
//! user, and the call has the role and the environments of that user. Any
//! other token gets 401, and no token shows in a log or an answer. Each
//! test serves the real API of the daemon over a lake in a temp dir.

use std::path::Path;

use tumult_test_utils::EnvGuard;

use super::{
    call_tool, exchange, post_mcp, start, start_limited, Reply, Tokens, INITIALIZE, OPERATOR_TOKEN,
    RUN_EXPERIMENT, VIEWER_TOKEN, WHOAMI,
};

/// The tokens a test daemon made, each a secret.
pub(super) struct People {
    /// For MCP, of the operator olga, who may act in every environment.
    pub(super) olga: String,
    /// For MCP, of the viewer vera.
    pub(super) vera: String,
    /// For MCP, of the operator sam, who may act in `staging` only.
    pub(super) sam: String,
    /// For the API, of olga.
    pub(super) olga_api: String,
    /// For MCP, of olga, revoked.
    revoked: String,
    /// For MCP, of olga, expired.
    expired: String,
}

impl People {
    fn every_secret(&self) -> [&str; 6] {
        [
            &self.olga,
            &self.vera,
            &self.sam,
            &self.olga_api,
            &self.revoked,
            &self.expired,
        ]
    }
}

/// A user of the lake of `writer` with `role` and `environments`.
fn user(writer: &tumult_lake::Writer, name: &str, role: &str, environments: &[&str]) {
    let row = tumult_lake::UserRow {
        id: format!("u-{name}"),
        username: name.into(),
        password_hash: tumult_auth::hash_password("a long test password").unwrap(),
        role: role.into(),
        must_change: false,
        disabled: false,
        created_at_ns: 1,
    };
    writer.create_user(&row).unwrap();
    let environments: Vec<String> = environments.iter().map(|e| (*e).to_string()).collect();
    writer.set_user_env_scopes(&row.id, &environments).unwrap();
}

/// A token of `kind` for the user `name`; its secret.
fn token(
    writer: &tumult_lake::Writer,
    name: &str,
    kind: &str,
    revoked: bool,
    expires_at_ns: Option<i64>,
) -> String {
    let secret = tumult_auth::new_token();
    let row = tumult_lake::TokenRow {
        id: uuid::Uuid::new_v4().to_string(),
        user_id: format!("u-{name}"),
        name: format!("{name} {kind}"),
        token_hash: tumult_auth::sha256_hex(&secret),
        created_at_ns: 1,
        last_used_at_ns: None,
        revoked,
        expires_at_ns,
        kind: kind.into(),
    };
    writer.create_token(&row).unwrap();
    secret
}

/// Serve the API of the daemon over a new lake at `lake`, with its people.
/// Its base URL and their tokens.
pub(super) async fn daemon(lake: &Path) -> (String, People) {
    let store = tumult_lake::Store::open(lake).unwrap();
    let writer = store.writer().unwrap();
    user(&writer, "olga", "operator", &[]);
    user(&writer, "vera", "viewer", &[]);
    user(&writer, "sam", "operator", &["staging"]);
    let mcp = tumult_lake::TOKEN_FOR_MCP;
    let people = People {
        olga: token(&writer, "olga", mcp, false, None),
        vera: token(&writer, "vera", mcp, false, None),
        sam: token(&writer, "sam", mcp, false, None),
        olga_api: token(&writer, "olga", tumult_lake::TOKEN_FOR_API, false, None),
        revoked: token(&writer, "olga", mcp, true, None),
        expired: token(&writer, "olga", mcp, false, Some(2)),
    };
    let ingest = tumult_ingest::IngestWriter::spawn(writer, 16).0;
    let reports = lake.with_file_name("reports");
    std::fs::create_dir_all(&reports).unwrap();
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = std::sync::Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        lake.to_path_buf(),
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
        Some(ingest),
        None,
        None,
        false,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, tumult_api::router(state))
            .await
            .expect("the API serves");
    });
    (format!("http://{addr}"), people)
}

/// A test MCP server beside a test daemon, and the tokens of the daemon.
pub(super) async fn beside_a_daemon(
    env: &mut EnvGuard,
) -> (super::TestServer, People, tempfile::TempDir) {
    let lake = tempfile::tempdir().unwrap();
    let (url, people) = daemon(&lake.path().join("daemon.duckdb")).await;
    let server = start(env, "127.0.0.1", Tokens::Daemon(url), None).await;
    (server, people, lake)
}

pub(super) fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_for_mcp_names_its_user_and_the_call_has_the_role_of_that_user() {
    let mut env = EnvGuard::lock();
    let (server, people, _lake) = beside_a_daemon(&mut env).await;

    let olga = call_tool(
        server.port,
        &[("Authorization", &bearer(&people.olga))],
        WHOAMI,
    )
    .await;
    let vera = call_tool(
        server.port,
        &[("Authorization", &bearer(&people.vera))],
        WHOAMI,
    )
    .await;
    let refused = call_tool(
        server.port,
        &[("Authorization", &bearer(&people.vera))],
        RUN_EXPERIMENT,
    )
    .await;

    assert_eq!(olga.status, 200, "{}\n{}", olga.head, olga.body);
    assert!(olga.body.contains(r#""role":"operator""#), "{}", olga.body);
    assert!(olga.body.contains(r#""user":"olga""#), "{}", olga.body);
    assert!(
        olga.body.contains(r#""through_agent":true"#),
        "{}",
        olga.body
    );
    assert!(vera.body.contains(r#""role":"viewer""#), "{}", vera.body);
    assert!(vera.body.contains(r#""user":"vera""#), "{}", vera.body);
    assert!(
        refused.body.contains("requires the 'operator' role"),
        "{}",
        refused.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_unknown_revoked_expired_or_api_token_gets_the_same_401() {
    let mut env = EnvGuard::lock();
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let unknown = format!("kro_{}", "0".repeat(64));

    let mut answers = Vec::new();
    for token in [
        None,
        Some(unknown.as_str()),
        Some(people.revoked.as_str()),
        Some(people.expired.as_str()),
        Some(people.olga_api.as_str()),
    ] {
        let bearer = token.map(bearer);
        let headers: Vec<(&str, &str)> = bearer
            .iter()
            .map(|value| ("Authorization", value.as_str()))
            .collect();
        let reply = exchange(
            server.port,
            &post_mcp(server.port, &headers, INITIALIZE),
            None,
        )
        .await;
        assert_eq!(
            reply.status, 401,
            "{token:?}: {}\n{}",
            reply.head, reply.body
        );
        assert!(reply.header("mcp-session-id").is_none(), "{}", reply.head);
        let challenge = reply
            .header("www-authenticate")
            .expect("a 401 names the scheme");
        assert!(challenge.starts_with("Bearer "), "{challenge}");
        if token.is_some() {
            answers.push((challenge, reply.body));
        }
    }
    answers.dedup();
    assert_eq!(answers.len(), 1, "a 401 says nothing of why: {answers:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_with_environments_is_refused_a_tool_that_reaches_every_environment() {
    let mut env = EnvGuard::lock();
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let stats = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tumult_store_stats","arguments":{}}}"#;

    let sam = call_tool(
        server.port,
        &[("Authorization", &bearer(&people.sam))],
        stats,
    )
    .await;
    let olga = call_tool(
        server.port,
        &[("Authorization", &bearer(&people.olga))],
        stats,
    )
    .await;
    let whoami = call_tool(
        server.port,
        &[("Authorization", &bearer(&people.sam))],
        WHOAMI,
    )
    .await;

    assert!(sam.body.contains("staging"), "{}", sam.body);
    assert!(sam.body.contains("every environment"), "{}", sam.body);
    assert!(!olga.body.contains("every environment"), "{}", olga.body);
    assert!(
        whoami.body.contains(r#""environments":["staging"]"#),
        "{}",
        whoami.body
    );
}

// One thread, so that the capture of the logs sees every task of the
// server and of the daemon.
#[tokio::test]
async fn the_old_shared_token_reads_and_is_told_how_to_make_a_token_for_a_tool_that_writes() {
    let mut env = EnvGuard::lock();
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let (server, _people, _lake) = beside_a_daemon(&mut env).await;
    let shared = bearer(OPERATOR_TOKEN);

    let read = call_tool(server.port, &[("Authorization", &shared)], WHOAMI).await;
    let write = call_tool(server.port, &[("Authorization", &shared)], RUN_EXPERIMENT).await;
    call_tool(server.port, &[("Authorization", &shared)], WHOAMI).await;
    let logs = capture.snapshot();

    assert!(
        read.body.contains(r#""authenticated":true"#),
        "{}",
        read.body
    );
    assert!(write.body.contains("shared token"), "{}", write.body);
    assert!(write.body.contains("for MCP"), "{}", write.body);
    let warned = logs.named("mcp.auth.shared_token");
    assert_eq!(warned.len(), 1, "one warning a start: {}", logs.raw);
    assert_eq!(warned[0]["level"], "WARN");
}

// One thread, so that the capture of the logs sees every task of the
// server and of the daemon.
#[tokio::test]
async fn no_token_shows_in_a_log_or_an_answer() {
    let mut env = EnvGuard::lock();
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::DEBUG);
    let (server, people, _lake) = beside_a_daemon(&mut env).await;

    let mut answers = String::new();
    for secret in people
        .every_secret()
        .into_iter()
        .chain([VIEWER_TOKEN, OPERATOR_TOKEN])
    {
        for call in [WHOAMI, RUN_EXPERIMENT] {
            let reply = call_tool_or_refusal(server.port, &bearer(secret), call).await;
            answers.push_str(&reply);
        }
    }
    let logs = capture.snapshot();

    for secret in people
        .every_secret()
        .into_iter()
        .chain([VIEWER_TOKEN, OPERATOR_TOKEN])
    {
        let hash = tumult_auth::sha256_hex(secret);
        for text in [secret, &secret[secret.len() - 16..], hash.as_str()] {
            assert!(!answers.contains(text), "an answer shows a token");
            assert!(!logs.raw.contains(text), "a log shows a token");
        }
    }
    assert!(
        logs.named("mcp.tool.audit").len() >= 2,
        "the calls were made: {}",
        logs.raw
    );
}

/// The answer to `call` with the `bearer`, or the refusal of its session.
async fn call_tool_or_refusal(port: u16, bearer: &str, call: &str) -> String {
    let headers = [("Authorization", bearer)];
    let opened = exchange(
        port,
        &post_mcp(port, &headers, INITIALIZE),
        Some("\"result\""),
    )
    .await;
    if opened.status != 200 {
        return format!("{}\n{}", opened.head, opened.body);
    }
    let reply = call_tool(port, &headers, call).await;
    format!(
        "{}\n{}\n{}\n{}",
        opened.head, opened.body, reply.head, reply.body
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_over_its_rate_gets_429_with_a_retry_hint_and_another_caller_does_not() {
    let mut env = EnvGuard::lock();
    let lake = tempfile::tempdir().unwrap();
    let (url, people) = daemon(&lake.path().join("daemon.duckdb")).await;
    let server = start_limited(&mut env, Tokens::Daemon(url), 3).await;
    let open = |token: &str| {
        let bearer = bearer(token);
        let port = server.port;
        async move {
            let headers = [("Authorization", bearer.as_str())];
            exchange(
                port,
                &post_mcp(port, &headers, INITIALIZE),
                Some("\r\n\r\n"),
            )
            .await
        }
    };

    let mut statuses = Vec::new();
    for _ in 0..4 {
        statuses.push(open(&people.olga).await.status);
    }
    let over = open(&people.olga).await;
    let vera = open(&people.vera).await;

    assert_eq!(statuses, [200, 200, 200, 429]);
    assert_eq!(over.status, 429, "{}\n{}", over.head, over.body);
    let retry = over
        .header("retry-after")
        .expect("a 429 says when to try again");
    assert!(retry.parse::<u64>().is_ok_and(|s| s >= 1), "{retry}");
    assert_eq!(vera.status, 200, "{}\n{}", vera.head, vera.body);
}

// One thread, so that the capture of the logs sees every task of the
// server and of the daemon.
#[tokio::test]
async fn each_call_writes_one_audit_line_that_names_the_user_and_the_client() {
    let mut env = EnvGuard::lock();
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let (server, people, _lake) = beside_a_daemon(&mut env).await;

    call_tool(
        server.port,
        &[("Authorization", &bearer(&people.vera))],
        WHOAMI,
    )
    .await;
    call_tool(
        server.port,
        &[("Authorization", &bearer(&people.vera))],
        RUN_EXPERIMENT,
    )
    .await;
    let logs = capture.snapshot();

    let lines = logs.named("mcp.tool.audit");
    assert_eq!(lines.len(), 2, "{}", logs.raw);
    let (read, refused) = (&lines[0], &lines[1]);
    assert_eq!(read["enduser.id"], "u-vera", "{read}");
    assert_eq!(read["enduser.name"], "vera", "{read}");
    assert_eq!(read["mcp.through_agent"], true, "{read}");
    assert_eq!(read["mcp.client.name"], "transport-test", "{read}");
    assert_eq!(read["gen_ai.tool.name"], "tumult_whoami", "{read}");
    assert_eq!(read["mcp.outcome"], "done", "{read}");
    assert_eq!(
        read["mcp.arguments.digest"],
        tumult_auth::sha256_hex("{}"),
        "{read}"
    );
    assert_eq!(
        refused["gen_ai.tool.name"], "tumult_run_experiment",
        "{refused}"
    );
    assert_eq!(refused["mcp.outcome"], "refused", "{refused}");
    assert_eq!(
        refused["mcp.arguments.digest"],
        tumult_auth::sha256_hex(r#"{"experiment_path":"none.toon"}"#),
        "{refused}"
    );
    assert!(
        !logs.raw.contains("none.toon"),
        "the arguments stay out of the log"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_with_its_bound_of_requests_open_gets_429_and_another_caller_does_not() {
    let mut env = EnvGuard::lock();
    env.set("TUMULT_MCP_CALLS_AT_ONCE", "1");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let open = |token: &str| {
        let bearer = bearer(token);
        let port = server.port;
        async move {
            let headers = [("Authorization", bearer.as_str())];
            let request = post_mcp(port, &headers, INITIALIZE);
            exchange(port, &request, Some("\r\n\r\n")).await
        }
    };
    assert_eq!(open(&people.vera).await.status, 200);
    // A request whose body has not all come holds the one slot of vera.
    let whole = post_mcp(
        server.port,
        &[("Authorization", &bearer(&people.vera))],
        INITIALIZE,
    );
    let half = &whole[..whole.len() - 10];
    let held = super::send(server.port, half).await;
    // sleep: the server reads the head of the request before the next one
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let over = open(&people.vera).await;
    let olga = open(&people.olga).await;

    assert_eq!(over.status, 429, "{}\n{}", over.head, over.body);
    assert_eq!(over.header("retry-after").as_deref(), Some("1"));
    assert_eq!(olga.status, 200, "{}", olga.body);
    drop(held);
}

// One thread, so that the capture of the logs sees every task of the
// server.
#[tokio::test]
async fn a_token_the_daemon_can_not_check_now_gets_503_with_a_retry_hint() {
    let mut env = EnvGuard::lock();
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::WARN);
    // Nothing listens on port 1 of loopback.
    let daemon = "http://user:a-password@127.0.0.1:1".to_string();
    let server = start(&mut env, "127.0.0.1", Tokens::Daemon(daemon), None).await;
    let token = format!("kro_{}", "0".repeat(64));

    let request = post_mcp(
        server.port,
        &[("Authorization", &bearer(&token))],
        INITIALIZE,
    );
    let reply = exchange(server.port, &request, Some("\r\n\r\n")).await;
    for n in 1..4 {
        let other = format!("kro_{}", n.to_string().repeat(64));
        let again = post_mcp(
            server.port,
            &[("Authorization", &bearer(&other))],
            INITIALIZE,
        );
        assert_eq!(
            exchange(server.port, &again, Some("\r\n\r\n")).await.status,
            503
        );
    }
    let logs = capture.snapshot();

    assert_eq!(reply.status, 503, "{}\n{}", reply.head, reply.body);
    assert_eq!(reply.header("retry-after").as_deref(), Some("5"));
    let lines = logs.named("mcp.http.daemon_unreachable");
    assert_eq!(lines.len(), 1, "at most one line a second: {}", logs.raw);
    let shown = lines[0]["server.address"].as_str().unwrap_or_default();
    assert!(shown.contains("127.0.0.1:1"), "{shown}");
    assert!(!logs.raw.contains("a-password"), "{}", logs.raw);
    assert!(!logs.raw.contains(&token), "a log shows the token");
}

/// A stand-in for the daemon: `answer` gives the reply to each question of
/// who a token names, and the daemon counts the questions.
pub(super) struct StandIn {
    pub(super) url: String,
    asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl StandIn {
    pub(super) fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// The answer of the stand-in for a token that names olga.
pub(super) fn olga_named() -> axum::response::Response {
    use axum::response::IntoResponse;
    axum::Json(serde_json::json!({
        "user_id": "u-olga", "username": "olga", "role": "operator", "environments": []
    }))
    .into_response()
}

pub(super) async fn stand_in<F>(answer: F) -> StandIn
where
    F: Fn(Option<String>) -> axum::response::Response + Clone + Send + Sync + 'static,
{
    stand_in_slow(std::time::Duration::ZERO, answer).await
}

/// A stand-in for the daemon that takes `delay` to answer each question.
pub(super) async fn stand_in_slow<F>(delay: std::time::Duration, answer: F) -> StandIn
where
    F: Fn(Option<String>) -> axum::response::Response + Clone + Send + Sync + 'static,
{
    use axum::response::IntoResponse;
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&asked);
    let principal = move |headers: axum::http::HeaderMap| {
        let answer = answer.clone();
        let counted = std::sync::Arc::clone(&counted);
        async move {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(delay).await;
            let token = headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "))
                .map(str::to_string);
            answer(token)
        }
    };
    let router = axum::Router::new()
        .route("/api/mcp/principal", axum::routing::get(principal))
        .route("/elsewhere", axum::routing::get(|| async { olga_named() }))
        .fallback(|| async { axum::http::StatusCode::NOT_FOUND.into_response() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("the stand-in serves");
    });
    StandIn {
        url: format!("http://{addr}"),
        asked,
    }
}

/// A token of the form of the daemon, made of `digit`.
pub(super) fn kro(digit: char) -> String {
    format!("kro_{}", digit.to_string().repeat(64))
}

/// The status of an `initialize` with the token `token`.
pub(super) async fn status_of(port: u16, token: &str) -> Reply {
    let request = post_mcp(port, &[("Authorization", &bearer(token))], INITIALIZE);
    exchange(port, &request, Some("\r\n\r\n")).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_that_names_no_one_is_asked_of_the_daemon_once_and_a_good_one_each_time() {
    let mut env = EnvGuard::lock();
    let good = kro('1');
    let known = good.clone();
    let daemon = stand_in(move |token| {
        use axum::response::IntoResponse;
        if token.as_deref() == Some(known.as_str()) {
            return olga_named();
        }
        axum::http::StatusCode::UNAUTHORIZED.into_response()
    })
    .await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let mut statuses = Vec::new();
    for _ in 0..20 {
        statuses.push(status_of(server.port, &kro('2')).await.status);
    }
    let bad_asks = daemon.asked();
    for _ in 0..3 {
        statuses.push(status_of(server.port, &good).await.status);
    }

    assert_eq!(statuses[..20], [401; 20]);
    assert_eq!(statuses[20..], [200; 3]);
    assert_eq!(bad_asks, 1, "a token that names no one is asked once");
    assert_eq!(daemon.asked(), 4, "a good token is asked each time");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_follows_no_redirect_of_the_daemon() {
    let mut env = EnvGuard::lock();
    let daemon = stand_in(|_| {
        use axum::response::IntoResponse;
        axum::response::Redirect::temporary("/elsewhere").into_response()
    })
    .await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let reply = status_of(server.port, &kro('1')).await;

    assert_eq!(reply.status, 503, "{}", reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_asks_the_daemon_without_a_proxy_of_the_environment() {
    let mut env = EnvGuard::lock();
    // Nothing listens on port 1: a request through this proxy fails.
    env.set("HTTP_PROXY", "http://127.0.0.1:1");
    env.set("http_proxy", "http://127.0.0.1:1");
    env.set("ALL_PROXY", "http://127.0.0.1:1");
    env.remove("NO_PROXY");
    env.remove("no_proxy");
    let daemon = stand_in(|_| olga_named()).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let reply = status_of(server.port, &kro('1')).await;

    assert_eq!(reply.status, 200, "{}", reply.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_of_the_daemon_over_its_size_bound_is_not_read() {
    let mut env = EnvGuard::lock();
    let daemon = stand_in(|_| {
        use axum::response::IntoResponse;
        axum::Json(serde_json::json!({
            "user_id": "u-olga", "username": "o".repeat(70 * 1024),
            "role": "operator", "environments": []
        }))
        .into_response()
    })
    .await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let reply = status_of(server.port, &kro('1')).await;

    assert_eq!(reply.status, 503, "{}", reply.body);
}

/// The answer of the daemon for olga, padded to exactly `size` bytes.
fn olga_in(size: usize) -> axum::response::Response {
    let answer = |name: &str| {
        serde_json::to_vec(&serde_json::json!({
            "user_id": "u-olga", "username": name, "role": "operator", "environments": []
        }))
        .unwrap()
    };
    let name = "o".repeat(size - answer("").len());
    let body = answer(&name);
    assert_eq!(body.len(), size);
    axum::response::Response::builder()
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_of_the_daemon_up_to_its_size_bound_is_read() {
    let mut env = EnvGuard::lock();
    let daemon = stand_in(|token| {
        let size = if token.as_deref() == Some(kro('1').as_str()) {
            64 * 1024
        } else {
            2 * 1024
        };
        olga_in(size)
    })
    .await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let at_the_bound = status_of(server.port, &kro('1')).await;
    let small = status_of(server.port, &kro('2')).await;

    assert_eq!(at_the_bound.status, 200, "{}", at_the_bound.body);
    assert_eq!(small.status, 200, "{}", small.body);
}

// One thread, so that the capture of the logs sees every task of the
// server.
#[tokio::test]
async fn a_refusal_at_the_gate_writes_a_log_line_at_most_once_a_second() {
    let mut env = EnvGuard::lock();
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;

    for _ in 0..5 {
        assert_eq!(
            status_of(server.port, "a-token-no-one-has").await.status,
            401
        );
    }
    let first = capture.snapshot();
    let first = first.named("mcp.http.refused");
    // sleep: past the second of the count-limited log line
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(
        status_of(server.port, "a-token-no-one-has").await.status,
        401
    );
    let logs = capture.snapshot();

    assert_eq!(first.len(), 1, "{}", logs.raw);
    assert_eq!(first[0]["http.response.status_code"], 401);
    let lines = logs.named("mcp.http.refused");
    assert_eq!(lines.len(), 2, "{}", logs.raw);
    assert_eq!(lines[1]["suppressed"], 4, "{}", logs.raw);
    assert!(!logs.raw.contains("a-token-no-one-has"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_without_a_token_gets_a_challenge_with_no_error_code() {
    let mut env = EnvGuard::lock();
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;

    let none = exchange(server.port, &post_mcp(server.port, &[], INITIALIZE), None).await;
    let bad = status_of(server.port, "a-token-no-one-has").await;

    assert_eq!(none.status, 401);
    assert_eq!(
        none.header("www-authenticate").as_deref(),
        Some(r#"Bearer realm="tumult-mcp""#)
    );
    assert_eq!(bad.status, 401);
    assert!(
        bad.header("www-authenticate")
            .is_some_and(|challenge| challenge.contains(r#"error="invalid_token""#)),
        "{}",
        bad.head
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_token_of_the_form_of_the_daemon_stops_the_start_beside_a_daemon() {
    let mut env = EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.set("HOME", home.path());
    env.set("TUMULT_LAKE_PATH", home.path().join("lake.duckdb"));
    env.remove("TUMULT_MCP_AUTH_CONFIG");
    env.set("TUMULT_MCP_TOKEN", kro('9'));
    env.set("TUMULT_DAEMON_URL", "http://127.0.0.1:1");
    let options = crate::server::ServeOptions {
        transport: crate::server::Transport::Http,
        host: "127.0.0.1".into(),
        port: 0,
        health_port: Some(0),
        workspace: Some(home.path().to_path_buf()),
        tool_policy: Some(tumult_test_utils::write_tool_policy(
            &home.path().join(".admin/.tumult"),
            std::iter::empty(),
        )),
    };

    let started = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        crate::server::serve(options),
    )
    .await;

    let error = started
        .expect("the start stops at once")
        .expect_err("the start is refused");
    assert!(error.to_string().contains("kro_"), "{error}");
}

// One thread, so that the capture of the logs sees every task of the
// server.
#[tokio::test]
async fn a_refused_host_is_logged_cut_and_at_most_once_a_second() {
    let mut env = EnvGuard::lock();
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::WARN);
    let server = start(&mut env, "127.0.0.1", Tokens::ViewerAndOperator, None).await;
    let host = format!("{}.example.test", "h".repeat(100));

    for _ in 0..3 {
        let request = post_mcp(server.port, &[], INITIALIZE).replacen(
            &format!("Host: 127.0.0.1:{}", server.port),
            &format!("Host: {host}"),
            1,
        );
        assert_eq!(exchange(server.port, &request, None).await.status, 403);
    }
    let logs = capture.snapshot();

    let lines = logs.named("mcp.http.host_refused");
    assert_eq!(lines.len(), 1, "{}", logs.raw);
    let shown = lines[0]["http.request.header.host"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(shown.chars().count(), 64, "{shown}");
    assert!(host.starts_with(shown));
}

/// The replies of `count` sessions that each call `tumult_whoami` as
/// `token`, all at once, each read to the end of the answer of the call.
async fn whoami_at_once(port: u16, token: &str, count: usize) -> Vec<Reply> {
    let calls: Vec<_> = (0..count)
        .map(|_| {
            let bearer = bearer(token);
            tokio::spawn(async move {
                call_tool(port, &[("Authorization", bearer.as_str())], WHOAMI).await
            })
        })
        .collect();
    let mut replies = Vec::new();
    for call in calls {
        replies.push(call.await.unwrap());
    }
    replies
}

/// The headers of the calls in a new session of `token`.
async fn session_of(port: u16, token: &str) -> Vec<(&'static str, String)> {
    let bearer = bearer(token);
    let opened = exchange(
        port,
        &post_mcp(port, &[("Authorization", &bearer)], INITIALIZE),
        Some("\"result\""),
    )
    .await;
    assert_eq!(opened.status, 200, "{}\n{}", opened.head, opened.body);
    let session = opened.header("mcp-session-id").expect("a session id");
    let headers = vec![
        ("Authorization", bearer),
        ("mcp-session-id", session),
        ("mcp-protocol-version", "2025-11-25".to_string()),
    ];
    let shown: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let note = exchange(port, &post_mcp(port, &shown, super::INITIALIZED), None).await;
    assert_eq!(note.status, 202, "{}\n{}", note.head, note.body);
    headers
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eight_and_sixteen_tool_calls_at_once_with_the_default_settings_all_get_through() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let port = server.port;
    let headers = session_of(port, &people.olga).await;
    let shown: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let call = post_mcp(port, &shown, WHOAMI);
    let (head, tail) = call.split_at(call.len() - 10);

    // Eight calls are open at once: their bodies have not all come.
    let mut open = Vec::new();
    for _ in 0..8 {
        open.push(super::send(port, head).await);
    }
    // sleep: the server reads the heads of the eight before the next eight
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    // Eight more come while the first eight are open, and wait.
    let waiting: Vec<_> = (0..8)
        .map(|_| {
            let call = call.clone();
            tokio::spawn(async move { exchange(port, &call, Some("\"id\":2")).await })
        })
        .collect();
    // sleep: the next eight wait for a place for a while
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let mut replies = Vec::new();
    for mut stream in open {
        tokio::io::AsyncWriteExt::write_all(&mut stream, tail.as_bytes())
            .await
            .unwrap();
        replies.push(super::read_reply(&mut stream, Some("\"id\":2")).await);
    }
    for waited in waiting {
        replies.push(waited.await.unwrap());
    }
    let alone = whoami_at_once(port, &people.vera, 8).await;

    assert_eq!(replies.len(), 16);
    for reply in replies.iter().chain(&alone) {
        assert_eq!(reply.status, 200, "{}\n{}", reply.head, reply.body);
        assert!(
            reply.body.contains(r#""authenticated":true"#),
            "{}",
            reply.body
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ninth_call_while_eight_are_open_waits_two_seconds_and_gets_429() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let headers = [("Authorization", bearer(&people.vera))];
    let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(
        exchange(
            server.port,
            &post_mcp(server.port, &headers, INITIALIZE),
            Some("\r\n\r\n")
        )
        .await
        .status,
        200
    );
    // Seven calls whose bodies have not all come hold seven places of vera.
    let whole = post_mcp(server.port, &headers, WHOAMI);
    let half = &whole[..whole.len() - 10];
    let mut held = Vec::new();
    for _ in 0..7 {
        held.push(super::send(server.port, half).await);
    }
    // sleep: the server reads the heads of the seven before the eighth
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let eighth = post_mcp(server.port, &headers, INITIALIZE);
    let eighth = exchange(server.port, &eighth, Some("\r\n\r\n")).await;
    assert_eq!(eighth.status, 200, "{}\n{}", eighth.head, eighth.body);
    held.push(super::send(server.port, half).await);
    // sleep: the server reads the head of the eighth before the ninth
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    let started = std::time::Instant::now();
    let ninth = exchange(
        server.port,
        &post_mcp(server.port, &headers, INITIALIZE),
        Some("\r\n\r\n"),
    )
    .await;
    let waited = started.elapsed();
    let olga = exchange(
        server.port,
        &post_mcp(
            server.port,
            &[("Authorization", &bearer(&people.olga))],
            INITIALIZE,
        ),
        Some("\r\n\r\n"),
    )
    .await;

    assert_eq!(ninth.status, 429, "{}\n{}", ninth.head, ninth.body);
    assert_eq!(ninth.header("retry-after").as_deref(), Some("1"));
    assert!(
        waited >= std::time::Duration::from_millis(1900)
            && waited < std::time::Duration::from_secs(4),
        "{waited:?}"
    );
    assert_eq!(olga.status, 200, "another user is not held: {}", olga.body);
    drop(held);
}

/// A journal that no read of it finishes until it is let go: a named pipe
/// in the folder of the journals. When it drops, each open read ends and
/// no new one starts, so a test that fails leaves no tool behind.
struct SlowJournal {
    path: std::path::PathBuf,
}

impl SlowJournal {
    fn in_folder(folder: &Path) -> Self {
        let path = folder.join("slow.toon");
        let made = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo: {made}");
        Self { path }
    }
}

impl Drop for SlowJournal {
    fn drop(&mut self) {
        // Open for both, so the open itself waits for no reader. A read
        // ends when the last writer goes.
        let writer = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path);
        let removed = std::fs::remove_file(&self.path);
        // sleep: each waiting open sees the writer before it goes
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(writer);
        if !std::thread::panicking() {
            removed.unwrap();
        }
    }
}

/// The call of `tool` with `arguments` in the revision without sessions.
fn stateless_call(port: u16, token: &str, tool: &str, arguments: &serde_json::Value) -> String {
    let body = serde_json::json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": { "name": "transport-test", "version": "1.0.0" },
            "io.modelcontextprotocol/clientCapabilities": {},
        }},
    });
    let headers = [
        ("Authorization", bearer(token)),
        ("mcp-protocol-version", "2026-07-28".to_string()),
        ("mcp-method", "tools/call".to_string()),
        ("mcp-name", tool.to_string()),
    ];
    let shown: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    post_mcp(port, &shown, &body.to_string())
}

/// Vera starts `slow`, a call of a tool that does not end yet, at least
/// twelve times, and closes each connection: more calls than the server runs at
/// once for all users. Gives the statuses of three answers: of olga, who
/// sends `quick` while the slow tools run, of one more call of vera then,
/// and of her eighth call at once when they have ended.
async fn beside_calls_nobody_waits_for(
    port: u16,
    vera: &str,
    slow_journal: SlowJournal,
    (slow, quick): (&str, &str),
) -> [u16; 3] {
    let bearer = bearer(vera);
    let open = post_mcp(port, &[("Authorization", &bearer)], INITIALIZE);
    // On a busy machine a caller may go before its tool runs, and that call
    // holds no place. So calls go on until the places of vera are taken.
    let started = std::time::Instant::now();
    let mut calls = 0;
    let over = loop {
        let caller = super::send(port, slow).await;
        // sleep: the tool runs before its caller goes
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        drop(caller);
        calls += 1;
        if calls < 12 {
            continue;
        }
        let over = exchange(port, &open, Some("\r\n\r\n")).await;
        if over.status == 429 || started.elapsed() > std::time::Duration::from_secs(30) {
            break over;
        }
    };

    let answer = exchange(port, quick, Some("\"id\":2"));
    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), answer)
        .await
        .expect("another user gets an answer while the slow tools run");

    assert!(answer.body.contains("authenticated"), "{}", answer.body);

    drop(slow_journal);
    // Seven calls whose bodies have not all come hold seven places. The
    // eighth waits at most two seconds for the tools to end.
    let mut held = Vec::new();
    for _ in 0..7 {
        held.push(super::send(port, &open[..open.len() - 10]).await);
    }
    // sleep: the server reads the heads of the seven before the eighth
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let eighth = exchange(port, &open, Some("\r\n\r\n")).await;
    drop(held);
    [answer.status, over.status, eighth.status]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_calls_nobody_waits_for_hold_back_no_other_user_in_a_session() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let port = server.port;
    let journal = SlowJournal::in_folder(&server.workspace());
    let vera = session_of(port, &people.vera).await;
    let olga = session_of(port, &people.olga).await;
    let shown = |headers: &[(&'static str, String)], body: &str| {
        let shown: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        post_mcp(port, &shown, body)
    };
    let analyze = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"tumult_analyze","arguments":{"journals_path":".","query":"SELECT 1"}}}"#;
    let (slow, quick) = (shown(&vera, analyze), shown(&olga, WHOAMI));

    let calls = (slow.as_str(), quick.as_str());
    let statuses = beside_calls_nobody_waits_for(port, &people.vera, journal, calls).await;

    // A tool holds the place of its user until it ends, and no longer.
    assert_eq!(statuses, [200, 429, 200]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_calls_nobody_waits_for_hold_back_no_other_user_without_sessions() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let port = server.port;
    let journal = SlowJournal::in_folder(&server.workspace());
    let analyze = serde_json::json!({ "journals_path": ".", "query": "SELECT 1" });
    let slow = stateless_call(port, &people.vera, "tumult_analyze", &analyze);
    let quick = stateless_call(port, &people.olga, "tumult_whoami", &serde_json::json!({}));

    let calls = (slow.as_str(), quick.as_str());
    let statuses = beside_calls_nobody_waits_for(port, &people.vera, journal, calls).await;

    // A tool holds the place of its user until it ends, and no longer.
    assert_eq!(statuses, [200, 429, 200]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_sessions_hold_no_place_of_their_user() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let bearer = bearer(&people.vera);
    let open = post_mcp(server.port, &[("Authorization", &bearer)], INITIALIZE);
    // Twelve sessions, whose clients never say they are ready.
    for n in 0..12 {
        let opened = exchange(server.port, &open, Some("\"result\"")).await;
        assert_eq!(opened.status, 200, "{n}: {}\n{}", opened.head, opened.body);
    }
}
