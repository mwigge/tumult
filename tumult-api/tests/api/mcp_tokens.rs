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
        .find(|token| token["kind"] == "mcp" && token["expires_at_ns"].is_null())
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
