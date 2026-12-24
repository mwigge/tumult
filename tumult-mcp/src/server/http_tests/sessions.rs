//! How many sessions the server keeps open, and for how long.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tumult_test_utils::EnvGuard;

use super::identity::{bearer, beside_a_daemon};
use super::{call_tool, exchange, post_mcp, Reply, INITIALIZE, INITIALIZED, WHOAMI};
use crate::handler::{McpAuth, TumultHandler};
use crate::server::http::mcp_service;

const PER_USER_ENV: &str = "TUMULT_MCP_SESSIONS_PER_USER";
const IN_ALL_ENV: &str = "TUMULT_MCP_SESSIONS";
const MINUTE: Duration = Duration::from_secs(60);

/// Ask for a session with `token`.
async fn open(port: u16, token: &str) -> Reply {
    let headers = [("Authorization", token)];
    let request = post_mcp(port, &headers, INITIALIZE);
    exchange(port, &request, None).await
}

/// The id of the session that `reply` opened.
fn opened(reply: &Reply) -> String {
    assert_eq!(reply.status, 200, "{}\n{}", reply.head, reply.body);
    reply.header("mcp-session-id").expect("a session")
}

/// End `session` as a client does.
async fn end(port: u16, token: &str, session: &str) {
    let request = format!(
        "DELETE /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: {token}\r\n\
         Mcp-Session-Id: {session}\r\nConnection: close\r\n\r\n"
    );
    let ended = exchange(port, &request, None).await;
    assert_eq!(ended.status, 202, "{}\n{}", ended.head, ended.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_with_every_session_open_gets_a_429_that_says_what_to_do() {
    let mut env = EnvGuard::lock();
    env.set(PER_USER_ENV, "2");
    env.remove(IN_ALL_ENV);
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let (olga, vera) = (bearer(&people.olga), bearer(&people.vera));
    let first = opened(&open(server.port, &olga).await);
    let second = opened(&open(server.port, &olga).await);

    let third = open(server.port, &olga).await;
    let of_another = open(server.port, &vera).await;
    let in_session = [
        ("Authorization", olga.as_str()),
        ("mcp-session-id", second.as_str()),
    ];
    let still_open = exchange(
        server.port,
        &post_mcp(server.port, &in_session, INITIALIZED),
        None,
    )
    .await;
    end(server.port, &olga, &first).await;
    let after_one_ended = open(server.port, &olga).await;
    let full_again = open(server.port, &olga).await;

    assert_eq!(third.status, 429, "{}\n{}", third.head, third.body);
    assert_eq!(third.header("mcp-session-id"), None);
    assert_eq!(third.header("retry-after").as_deref(), Some("60"));
    for says in ["2 MCP sessions", "DELETE /mcp", "30 minutes"] {
        assert!(third.body.contains(says), "{says}: {}", third.body);
    }
    opened(&of_another);
    assert_eq!(still_open.status, 202, "{}", still_open.body);
    opened(&after_one_ended);
    assert_eq!(full_again.status, 429, "{}", full_again.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_with_every_session_open_gets_a_503_that_says_what_to_do() {
    let mut env = EnvGuard::lock();
    env.remove(PER_USER_ENV);
    env.set(IN_ALL_ENV, "2");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;
    let (olga, sam) = (bearer(&people.olga), bearer(&people.sam));
    let first = opened(&open(server.port, &olga).await);
    opened(&open(server.port, &bearer(&people.vera)).await);

    let refused = open(server.port, &sam).await;
    end(server.port, &olga, &first).await;
    let after_one_ended = open(server.port, &sam).await;

    assert_eq!(refused.status, 503, "{}\n{}", refused.head, refused.body);
    assert_eq!(refused.header("retry-after").as_deref(), Some("60"));
    for says in ["2 MCP sessions", "later"] {
        assert!(refused.body.contains(says), "{says}: {}", refused.body);
    }
    opened(&after_one_ended);
}

/// A guard: the token is checked before a session is made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_with_no_valid_token_takes_no_session() {
    let mut env = EnvGuard::lock();
    env.set(PER_USER_ENV, "1");
    env.set(IN_ALL_ENV, "1");
    let (server, people, _lake) = beside_a_daemon(&mut env).await;

    for token in [&people.olga_api, "kro_of_no_one", "of-no-one"] {
        assert_eq!(open(server.port, &bearer(token)).await.status, 401);
    }

    let olga = bearer(&people.olga);
    let reply = call_tool(server.port, &[("Authorization", &olga)], WHOAMI).await;
    assert!(reply.body.contains(r#""user":"olga""#), "{}", reply.body);
}

/// The answer of `service` to `method`, with `message` in `session`.
macro_rules! ask {
    ($service:expr, $method:expr, $session:expr, $message:expr) => {{
        let mut request = Request::builder()
            .method($method)
            .uri("/mcp")
            .header("host", "127.0.0.1")
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json");
        let session: Option<&str> = $session;
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        $service
            .handle(request.body(Body::from($message)).unwrap())
            .await
    }};
}

/// A session ends after 30 minutes without a request. One request, or a
/// stream the client holds, keeps it. The next request of a session that
/// ended gets the 404 of the standard, and the client opens a new one.
#[tokio::test(start_paused = true)]
async fn a_session_with_no_request_and_no_stream_for_30_minutes_gives_its_place_back() {
    let home = tempfile::tempdir().unwrap();
    let mut env = EnvGuard::lock();
    env.set("HOME", home.path());
    env.set("TUMULT_LAKE_PATH", home.path().join("lake.duckdb"));
    env.set(PER_USER_ENV, "1");
    env.remove(IN_ALL_ENV);
    let handler = TumultHandler::with_auth(home.path().to_path_buf(), McpAuth::default());
    let service = mcp_service(Arc::new(handler));
    let first = ask!(service, "POST", None, INITIALIZE);
    assert_eq!(first.status(), StatusCode::OK);
    let id = first.headers()["mcp-session-id"].to_str().unwrap();

    for _ in 0..2 {
        tokio::time::sleep(29 * MINUTE).await;
        let used = ask!(service, "POST", Some(id), INITIALIZED);
        assert_eq!(used.status(), StatusCode::ACCEPTED, "a request keeps it");
    }
    let stream = ask!(service, "GET", Some(id), "");
    assert_eq!(stream.status(), StatusCode::OK);
    tokio::time::sleep(120 * MINUTE).await;
    let held = ask!(service, "POST", Some(id), INITIALIZED);
    assert_eq!(held.status(), StatusCode::ACCEPTED, "a stream keeps it");

    drop(stream);
    tokio::time::sleep(31 * MINUTE).await;
    let gone = ask!(service, "POST", Some(id), INITIALIZED);
    let anew = ask!(service, "POST", None, INITIALIZE);

    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    assert_eq!(anew.status(), StatusCode::OK, "the place came back");
}
