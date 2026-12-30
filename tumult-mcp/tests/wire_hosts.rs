//! The names a client may call the server by over HTTP, seen from outside:
//! the `Host` header of a request says which name its client used.

mod support;

use serde_json::{json, Value};
use support::{daemon::Daemon, HttpServer, Reply, Setup};

/// Opens a session as a client that knows the server by the name `host`.
fn open_as(http: &HttpServer, host: &str, token: Option<&str>) -> Reply {
    let opening = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": support::initialize_params("2025-11-25"),
    });
    let bearer = token.map(|token| format!("Bearer {token}"));
    let mut headers = vec![("host", host)];
    headers.extend(
        bearer
            .iter()
            .map(|bearer| ("authorization", bearer.as_str())),
    );
    http.post(&headers, &opening)
}

fn assert_served(http: &HttpServer, host: &str) {
    let reply = open_as(http, host, None);
    assert_eq!(reply.status, 200, "{host}: {}", reply.body);
}

fn assert_refused(reply: &Reply, host: &str) {
    assert_eq!(reply.status, 403, "{host}: {}", reply.body);
    assert_eq!(reply.header("mcp-session-id"), None, "{host}");
    let said = reply.json();
    assert_eq!(said["code"], -32015, "{said}");
    assert_eq!(said["data"], Value::Null, "{said}");
    let message = said["message"].as_str().expect("a message");
    assert!(message.contains(&format!("{host:?}")), "{message}");
    assert!(message.contains("TUMULT_MCP_ALLOWED_HOSTS"), "{message}");
}

#[test]
fn a_request_to_a_name_the_server_does_not_know_gets_403() {
    let setup = Setup::new();
    let http = setup.http_server(&[]);
    for host in [
        "other.example.test",
        "other.example.test:3100",
        "localhost.example.test",
    ] {
        assert_refused(&open_as(&http, host, None), host);
    }
}

#[test]
fn a_valid_token_does_not_open_a_name_the_server_does_not_know() {
    let setup = Setup::new();
    let daemon = Daemon::start(&setup.home.join("daemon"));
    let http = setup.http_server(&[("TUMULT_DAEMON_URL", &daemon.url)]);
    let host = "other.example.test";
    for token in [None, Some(&daemon.operator)] {
        assert_refused(&open_as(&http, host, token.map(String::as_str)), host);
    }
}

#[test]
fn a_request_of_the_newer_revision_passes_the_same_check() {
    let setup = Setup::new();
    let http = setup.http_server(&[]);
    let host = "other.example.test";
    let reply = http.ask(None, &[("host", host)], "tools/list", &json!({}));
    assert_refused(&reply, host);
}

#[test]
fn every_loopback_name_is_served_on_any_port() {
    let setup = Setup::new();
    let http = setup.http_server(&[]);
    for host in [
        "localhost",
        "LocalHost:9100",
        "127.0.0.1",
        "127.0.0.1:80",
        "[::1]",
        "[::1]:3100",
    ] {
        assert_served(&http, host);
    }
}

#[test]
fn the_names_of_the_setting_are_served_and_no_others() {
    let setup = Setup::new();
    let http = setup.http_server(&[(
        "TUMULT_MCP_ALLOWED_HOSTS",
        "tumult-mcp, MCP.example.test:8443,[fd00::5],",
    )]);
    for host in [
        "tumult-mcp:3100",
        "mcp.example.test",
        "mcp.example.test:443",
        "[fd00::5]:3100",
        "localhost",
    ] {
        assert_served(&http, host);
    }
    for host in [
        "example.test",
        "a.mcp.example.test",
        "tumult-mcp.example.test",
    ] {
        assert_refused(&open_as(&http, host, None), host);
    }
}

/// An operator who serves pages of a name behind a proxy has named its
/// origin before this check was there.
#[test]
fn the_name_of_an_allowed_origin_is_served() {
    let setup = Setup::new();
    let http = setup.http_server(&[("TUMULT_MCP_ALLOWED_ORIGINS", "https://mcp.example.test")]);
    assert_served(&http, "mcp.example.test");
    let host = "other.example.test";
    assert_refused(&open_as(&http, host, None), host);
}
