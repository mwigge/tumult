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

/// Ask `method` `path` with the bearer `token`; the status.
async fn asked(base: &str, method: &str, path: &str, token: &str) -> u16 {
    reqwest::Client::new()
        .request(method.parse().unwrap(), format!("{base}{path}"))
        .bearer_auth(token)
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

/// Every route of the API, each asked with a token for MCP: only the reads
/// of the MCP server, who the token names, the look at a run and the request
/// for one take it.
#[tokio::test]
async fn a_token_for_mcp_opens_the_reads_of_mcp_one_by_one_and_no_other_route_of_the_api() {
    let srv = spawn_server().await;
    let (_, mcp) = olga_for_mcp(&srv).await;

    let mut opened = Vec::new();
    for (method, template, _) in tumult_api::auth::ROUTE_TABLE {
        // These two answer anyone: a sign-in, and who is signed in.
        if ["/api/auth/login", "/api/me"].contains(template) {
            continue;
        }
        let path = template.replace(['{', '}'], "");
        if asked(&srv.base, method, &path, &mcp).await != 401 {
            opened.push(format!("{method} {template}"));
        }
    }

    opened.sort();
    // Written out, not taken from the code: a route more is a decision.
    assert_eq!(
        opened,
        [
            "GET /api/backlog",
            "GET /api/candidates",
            "GET /api/dora/{article}",
            "GET /api/dr",
            "GET /api/drafts/{id}",
            "GET /api/experiments",
            "GET /api/experiments/{id}",
            "GET /api/gamedays/board",
            "GET /api/gamedays/{id}/scoreboard",
            "GET /api/mcp/principal",
            "GET /api/risks",
            "GET /api/runs/{id}",
            "GET /api/slos",
            "GET /api/slos/{id}/runs",
            "GET /api/starmap",
            "POST /api/drafts",
            "POST /api/runs",
            "POST /api/runs/dry-run",
            "POST /api/runs/validate",
        ]
    );
    let (status, me) = get_auth(&srv.base, "/api/me", &mcp).await;
    assert_eq!((status, &me["authenticated"]), (200, &json!(false)), "{me}");
}

#[tokio::test]
async fn a_token_for_the_api_names_no_one_to_mcp() {
    let srv = spawn_server().await;
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;

    let (status, body) = get_auth(&srv.base, "/api/mcp/principal", &olga).await;

    assert_eq!(status, 401, "{body}");
    assert_eq!(
        body,
        json!({"error": "you are not signed in, or your token is not valid. Sign in again, or send another token"})
    );
}

#[tokio::test]
async fn a_revoked_or_expired_token_for_mcp_or_one_of_a_disabled_user_names_no_one() {
    let srv = spawn_server().await;
    let (root, mcp) = olga_for_mcp(&srv).await;
    // Long enough for the first use on a busy machine.
    let soon = now_ns() + 10_000_000_000;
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

    let left = u64::try_from(soon - now_ns()).unwrap_or(0);
    // sleep: until the token expires
    tokio::time::sleep(std::time::Duration::from_nanos(left + 100_000_000)).await;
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

#[tokio::test]
async fn a_token_name_has_one_to_128_characters_and_no_control_or_format_character() {
    let srv = spawn_server().await;
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;

    let mut statuses = Vec::new();
    for name in [
        "n".repeat(129),
        "line\nbreak".to_string(),
        "   ".to_string(),
        "\u{200B}".to_string(),
        "agent\u{202E}name".to_string(),
    ] {
        let (status, said) = post_auth(
            &srv.base,
            "/api/tokens",
            &olga,
            json!({"name": name, "kind": "mcp"}),
        )
        .await;
        statuses.push(status);
        assert!(said["error"].as_str().is_some(), "{said}");
    }
    let (status, said) = post_auth(
        &srv.base,
        "/api/tokens",
        &olga,
        json!({"name": "n".repeat(129), "kind": "mcp"}),
    )
    .await;
    let (longest, _) = post_auth(
        &srv.base,
        "/api/tokens",
        &olga,
        json!({"name": "n".repeat(128), "kind": "mcp"}),
    )
    .await;

    assert_eq!(statuses, [400; 5]);
    assert_eq!(status, 400);
    assert!(said["error"].as_str().unwrap().contains("128"), "{said}");
    assert_eq!(longest, 201);
}

/// Store `count` live tokens for MCP of `user_id`, as the lake holds them
/// once made. Gives their ids.
async fn stored_tokens(srv: &TestServer, user_id: &str, count: usize) -> Vec<String> {
    let mut ids = Vec::new();
    for n in 0..count {
        let row = tumult_lake::TokenRow {
            id: format!("t-{user_id}-{n}"),
            user_id: user_id.into(),
            name: format!("agent {n}"),
            token_hash: tumult_auth::sha256_hex(&tumult_auth::new_token()),
            created_at_ns: now_ns(),
            last_used_at_ns: None,
            revoked: false,
            expires_at_ns: None,
            kind: tumult_lake::TOKEN_FOR_MCP.into(),
            environment: None,
        };
        ids.push(row.id.clone());
        exec_write(srv, move |w| {
            w.create_token(&row).map_err(|e| e.to_string())
        })
        .await;
    }
    ids
}

#[tokio::test]
async fn a_user_holds_at_most_twenty_live_tokens_for_mcp() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let ids = stored_tokens(&srv, "u-olga", 20).await;

    let (own, said) = post_auth(
        &srv.base,
        "/api/tokens",
        &olga,
        json!({"name": "one more", "kind": "mcp"}),
    )
    .await;
    let (by_admin, _) = make_token(&srv.base, &root, "u-olga", json!({"kind": "mcp"})).await;
    let (for_api, _) = make_token(&srv.base, &root, "u-olga", json!({})).await;
    let (revoked, _) = post_auth(
        &srv.base,
        &format!("/api/tokens/{}/revoke", ids[0]),
        &olga,
        json!({}),
    )
    .await;
    let (after, _) = post_auth(
        &srv.base,
        "/api/tokens",
        &olga,
        json!({"name": "in its place", "kind": "mcp"}),
    )
    .await;

    assert_eq!(own, 409, "{said}");
    assert!(said["error"].as_str().unwrap().contains("20"), "{said}");
    assert_eq!((by_admin, for_api, revoked, after), (409, 201, 200, 201));
}

#[tokio::test]
async fn at_most_ten_tokens_for_mcp_are_made_for_one_user_in_a_minute() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;
    add_scoped_token(&srv, "vera", "viewer", &[]).await;
    let mut made = Vec::new();
    for n in 0..10 {
        let (status, body) = post_auth(
            &srv.base,
            "/api/tokens",
            &olga,
            json!({"name": format!("agent {n}"), "kind": "mcp"}),
        )
        .await;
        assert_eq!(status, 201, "{n}: {body}");
        made.push(body["id"].as_str().unwrap().to_string());
    }
    for id in &made {
        let (status, _) = post_auth(
            &srv.base,
            &format!("/api/tokens/{id}/revoke"),
            &olga,
            json!({}),
        )
        .await;
        assert_eq!(status, 200);
    }

    let over = reqwest::Client::new()
        .post(format!("{}/api/tokens", srv.base))
        .header("Authorization", format!("Bearer {olga}"))
        .json(&json!({"name": "one more", "kind": "mcp"}))
        .send()
        .await
        .unwrap();
    let (status, retry_after) = (
        over.status().as_u16(),
        over.headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok()),
    );
    let said: Value = over.json().await.unwrap();
    let (by_admin, _) = make_token(&srv.base, &root, "u-olga", json!({"kind": "mcp"})).await;
    let (for_api, _) = make_token(&srv.base, &root, "u-olga", json!({})).await;
    let (for_vera, _) = make_token(&srv.base, &root, "u-vera", json!({"kind": "mcp"})).await;

    assert_eq!(status, 429, "{said}");
    assert!(
        retry_after.is_some_and(|secs| (1..=60).contains(&secs)),
        "{retry_after:?}"
    );
    assert!(said["error"].as_str().unwrap().contains("10"), "{said}");
    assert_eq!(
        (by_admin, for_api, for_vera),
        (429, 201, 201),
        "the bound is of the user the token is for, and of tokens for MCP only"
    );
}

/// Make a token for MCP for olga, as olga with `olga_api`; its id.
async fn own_token(base: &str, olga_api: &str) -> (String, String) {
    let (status, made) = post_auth(
        base,
        "/api/tokens",
        olga_api,
        json!({"name": "agent", "kind": "mcp"}),
    )
    .await;
    assert_eq!(status, 201, "{made}");
    (
        made["id"].as_str().unwrap().to_string(),
        made["token"].as_str().unwrap().to_string(),
    )
}

#[tokio::test]
async fn a_user_lists_their_own_tokens_without_a_secret() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &["staging"]).await;
    let (id, mcp) = own_token(&srv.base, &olga).await;
    make_token(&srv.base, &root, "u-root", json!({"kind": "mcp"})).await;

    let (status, mine) = get_auth(&srv.base, "/api/tokens/mine", &olga).await;
    let (by_mcp, _) = get_auth(&srv.base, "/api/tokens/mine", &mcp).await;

    assert_eq!(status, 200, "{mine}");
    let tokens = mine["tokens"].as_array().unwrap();
    assert!(tokens.iter().all(|t| t["user_id"] == "u-olga"), "{mine}");
    assert!(
        tokens
            .iter()
            .any(|t| t["id"] == id.as_str() && t["kind"] == "mcp"),
        "{mine}"
    );
    let text = mine.to_string();
    assert!(
        !text.contains("token_hash") && !text.contains(&mcp),
        "{mine}"
    );
    assert_eq!(by_mcp, 401, "a token for MCP opens no route of the API");
}

#[tokio::test]
async fn a_user_revokes_their_own_token_for_mcp_and_no_other() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &["staging"]).await;
    let (own_id, own_mcp) = own_token(&srv.base, &olga).await;
    let (_, root_made) = make_token(&srv.base, &root, "u-root", json!({"kind": "mcp"})).await;
    let (_, tokens) = get_auth(&srv.base, "/api/tokens/mine", &olga).await;
    let api_id = tokens["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "api")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let revoke = |id: String| {
        let (base, olga) = (srv.base.clone(), olga.clone());
        async move { post_auth(&base, &format!("/api/tokens/{id}/revoke"), &olga, json!({})).await }
    };
    let others = [
        revoke(root_made["id"].as_str().unwrap().to_string()).await,
        revoke(api_id).await,
        revoke("no-such-token".to_string()).await,
    ];
    let own = revoke(own_id.clone()).await;
    let again = revoke(own_id).await;
    let (named, _) = get_auth(&srv.base, "/api/mcp/principal", &own_mcp).await;
    let (still, _) = get_auth(
        &srv.base,
        "/api/mcp/principal",
        root_made["token"].as_str().unwrap(),
    )
    .await;

    assert_eq!(
        others[0], others[2],
        "another's token is as unknown as none"
    );
    assert_eq!(
        others[1], others[2],
        "an own token for the API is as unknown as none"
    );
    assert_eq!(others[2].0, 404);
    assert_eq!(own.0, 200, "{}", own.1);
    assert_eq!(again.0, 200, "an own token revoked before: {}", again.1);
    assert_eq!((named, still), (401, 200));
}

#[tokio::test]
async fn only_an_admin_of_every_environment_revokes_the_token_of_another() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let vera = add_scoped_token(&srv, "vera", "operator", &[]).await;
    let sam = add_scoped_token(&srv, "sam", "admin", &["staging"]).await;
    let (_, made) = make_token(&srv.base, &root, "u-root", json!({"kind": "mcp"})).await;
    let other = made["id"].as_str().unwrap().to_string();
    let (sam_own, _) = own_token(&srv.base, &sam).await;

    let revoke = |token: String, id: String| {
        let base = srv.base.clone();
        async move {
            post_auth(
                &base,
                &format!("/api/tokens/{id}/revoke"),
                &token,
                json!({}),
            )
            .await
            .0
        }
    };
    let by_operator = revoke(vera.clone(), other.clone()).await;
    let by_bound_admin = revoke(sam.clone(), other.clone()).await;
    let own_of_bound_admin = revoke(sam.clone(), sam_own).await;
    let by_admin = revoke(root.clone(), other).await;

    assert_eq!(
        (by_operator, by_bound_admin, own_of_bound_admin, by_admin),
        (404, 404, 200, 200)
    );
}
