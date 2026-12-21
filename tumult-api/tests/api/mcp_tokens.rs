//! Tokens for MCP. A user's token can be made for MCP: it names that user
//! to the MCP server, through `GET /api/mcp/principal`, and opens no other
//! route of the API. A token for the API does not name anyone to MCP. Each
//! test runs on a real lake in a temp dir.

use crate::common::*;
use serde_json::{json, Value};

/// Make a token for `user_id` as the admin `root`, with the body `extra`.
async fn make_token(base: &str, root: &str, user_id: &str, extra: Value) -> (u16, Value) {
    let mut body = json!({"name": "agent of olga", "user_id": user_id});
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    post_auth(base, "/api/tokens", root, body).await
}

/// The server with the admin `root` and the operator `olga`, who may act in
/// `staging` only. Gives the token of root and the token of olga for MCP.
async fn olga_for_mcp(srv: &TestServer) -> (String, String) {
    let root = add_scoped_token(srv, "root", "admin", &[]).await;
    add_scoped_token(srv, "olga", "operator", &["staging"]).await;
    let (status, made) = make_token(&srv.base, &root, "u-olga", json!({"kind": "mcp"})).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["kind"], "mcp", "{made}");
    let token = made["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("kro_"), "{made}");
    (root, token)
}

#[tokio::test]
async fn a_token_for_mcp_names_its_user_with_the_role_and_environments_of_the_user() {
    let srv = spawn_server().await;
    let (_, mcp) = olga_for_mcp(&srv).await;

    let (status, body) = get_auth(&srv.base, "/api/mcp/principal", &mcp).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({
            "user_id": "u-olga",
            "username": "olga",
            "role": "operator",
            "environments": ["staging"],
        })
    );
}

#[tokio::test]
async fn a_token_for_mcp_opens_no_other_route_of_the_api() {
    let srv = spawn_server().await;
    let (_, mcp) = olga_for_mcp(&srv).await;

    for path in ["/api/experiments", "/api/runs", "/api/users", "/api/tokens"] {
        let (status, body) = get_auth(&srv.base, path, &mcp).await;
        assert_eq!(status, 401, "{path}: {body}");
    }
    let (status, body) = post_auth(
        &srv.base,
        "/api/runs/validate",
        &mcp,
        json!({"toon": "title: x"}),
    )
    .await;
    assert_eq!(status, 401, "{body}");
}

#[tokio::test]
async fn a_token_for_the_api_names_no_one_to_mcp() {
    let srv = spawn_server().await;
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;

    let (status, body) = get_auth(&srv.base, "/api/mcp/principal", &olga).await;

    assert_eq!(status, 401, "{body}");
    assert_eq!(body, json!({"error": "authentication required"}));
}

#[tokio::test]
async fn a_revoked_or_expired_token_for_mcp_or_one_of_a_disabled_user_names_no_one() {
    let srv = spawn_server().await;
    let (root, mcp) = olga_for_mcp(&srv).await;
    let soon = now_ns() + 2_000_000_000;
    let (status, made) = make_token(
        &srv.base,
        &root,
        "u-olga",
        json!({"kind": "mcp", "expires_at_ns": soon}),
    )
    .await;
    assert_eq!(status, 201, "{made}");
    let expiring = made["token"].as_str().unwrap().to_string();
    let (status, _) = get_auth(&srv.base, "/api/mcp/principal", &expiring).await;
    assert_eq!(status, 200);

    // sleep: the token of two seconds expires
    tokio::time::sleep(std::time::Duration::from_millis(2_100)).await;
    let (status, _) = get_auth(&srv.base, "/api/mcp/principal", &expiring).await;
    assert_eq!(status, 401, "an expired token");

    let (_, tokens) = get_auth(&srv.base, "/api/tokens", &root).await;
    let id = tokens["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|token| token["kind"] == "mcp" && token["expires_at_ns"].as_i64() > Some(soon))
        .unwrap_or_else(|| panic!("the token for MCP is listed with its kind: {tokens}"))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, body) = post_auth(
        &srv.base,
        "/api/users/u-olga/disable",
        &root,
        json!({"disabled": true}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, _) = get_auth(&srv.base, "/api/mcp/principal", &mcp).await;
    assert_eq!(status, 401, "the user is disabled");
    post_auth(
        &srv.base,
        "/api/users/u-olga/disable",
        &root,
        json!({"disabled": false}),
    )
    .await;
    let (status, _) = get_auth(&srv.base, "/api/mcp/principal", &mcp).await;
    assert_eq!(status, 200, "the user is enabled again");

    let (status, body) = post_auth(
        &srv.base,
        &format!("/api/tokens/{id}/revoke"),
        &root,
        json!({}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, _) = get_auth(&srv.base, "/api/mcp/principal", &mcp).await;
    assert_eq!(status, 401, "a revoked token");
}

#[tokio::test]
async fn a_token_is_for_the_api_unless_it_is_made_for_mcp_and_no_other_kind_is_made() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_user(&srv, "olga", "olga-password-1", "operator", false).await;

    let (status, made) = make_token(&srv.base, &root, "u-olga", json!({})).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["kind"], "api", "{made}");
    let (status, made) = make_token(&srv.base, &root, "u-olga", json!({"kind": "api"})).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["kind"], "api", "{made}");
    let (status, made) = make_token(&srv.base, &root, "u-olga", json!({"kind": "agent"})).await;
    assert_eq!(status, 400, "{made}");
    assert!(
        made["error"].as_str().unwrap_or_default().contains("kind"),
        "{made}"
    );
}

const DAY_NS: i64 = 86_400 * 1_000_000_000;

fn now_ns() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    )
    .unwrap()
}

/// Sign `username` in with `password`; the session cookie.
async fn session_of(base: &str, username: &str, password: &str) -> String {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/auth/login"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    resp.headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("kro_session="))
        .map(|v| v.split(';').next().unwrap().to_string())
        .expect("a session cookie")
}

#[tokio::test]
async fn a_user_makes_a_token_for_mcp_of_their_own_and_no_other() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &["staging"]).await;
    add_user(&srv, "vera", "vera-password-1", "viewer", false).await;
    let vera = session_of(&srv.base, "vera", "vera-password-1").await;
    let before = now_ns();

    let (own, made) = post_auth(
        &srv.base,
        "/api/tokens",
        &olga,
        json!({"name": "agent", "kind": "mcp"}),
    )
    .await;
    let by_session = reqwest::Client::new()
        .post(format!("{}/api/tokens", srv.base))
        .header("Cookie", format!("kro_session={vera}"))
        .json(&json!({"name": "agent of vera", "kind": "mcp", "user_id": "u-vera"}))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16();
    let (other, _) = post_auth(
        &srv.base,
        "/api/tokens",
        &olga,
        json!({"name": "agent", "kind": "mcp", "user_id": "u-root"}),
    )
    .await;
    let (for_api, _) = post_auth(&srv.base, "/api/tokens", &olga, json!({"name": "script"})).await;
    let (by_admin, _) = make_token(&srv.base, &root, "u-olga", json!({"kind": "mcp"})).await;

    assert_eq!(own, 201, "{made}");
    let expires = made["expires_at_ns"]
        .as_i64()
        .expect("a token for MCP expires");
    assert!(
        expires > before + 29 * DAY_NS && expires < before + 31 * DAY_NS,
        "{made}"
    );
    assert_eq!(by_session, 201);
    assert_eq!((other, for_api, by_admin), (403, 403, 201));
    let mcp = made["token"].as_str().unwrap();
    let (status, _) = post_auth(
        &srv.base,
        "/api/tokens",
        mcp,
        json!({"name": "more", "kind": "mcp"}),
    )
    .await;
    assert_eq!(status, 401, "a token for MCP does not make tokens");
}

#[tokio::test]
async fn a_token_for_mcp_expires_within_ninety_days() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_scoped_token(&srv, "olga", "operator", &[]).await;
    let far = now_ns() + 91 * DAY_NS;
    let near = now_ns() + 90 * DAY_NS - 60 * 1_000_000_000;

    let (refused, said) = make_token(
        &srv.base,
        &root,
        "u-olga",
        json!({"kind": "mcp", "expires_at_ns": far}),
    )
    .await;
    let (made, _) = make_token(
        &srv.base,
        &root,
        "u-olga",
        json!({"kind": "mcp", "expires_at_ns": near}),
    )
    .await;
    let (for_api, _) = make_token(&srv.base, &root, "u-olga", json!({"expires_at_ns": far})).await;

    assert_eq!(refused, 400, "{said}");
    assert!(
        said["error"]
            .as_str()
            .unwrap_or_default()
            .contains("90 days"),
        "{said}"
    );
    assert_eq!((made, for_api), (201, 201));
}
