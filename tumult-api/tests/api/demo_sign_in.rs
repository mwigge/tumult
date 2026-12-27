//! The passwords of people on a server in the form of a demo, and on every
//! other one, through the real routes.

use serde_json::{json, Value};

use crate::auth_approvals::login;
use crate::common::{
    add_token, add_user, exec_write, get, get_auth, post_auth, spawn_server,
    spawn_server_of_a_demo, TestServer,
};

/// The server with the user `admin`, who has `password`; the token of admin.
async fn with_admin(srv: &TestServer, password: &str) -> String {
    add_user(srv, "admin", password, "admin", false).await;
    add_token(srv, "u-admin", "bootstrap").await.0
}

/// What `GET /api/me` says to a page before the sign-in.
async fn asked_by_the_sign_in_page(srv: &TestServer) -> Value {
    let (status, me) = get(&srv.base, "/api/me").await;
    assert_eq!(status, 200, "{me}");
    me
}

#[tokio::test]
async fn a_demo_takes_a_short_password_everywhere_and_asks_for_no_change() {
    let srv = spawn_server_of_a_demo().await;
    let admin = with_admin(&srv, "admin").await;

    let bob = json!({"username": "bob", "role": "viewer", "password": "admin"});
    let (status, made) = post_auth(&srv.base, "/api/users", &admin, bob).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["must_change"], false, "{made}");
    let (status, body, _) = login(&srv.base, "bob", "admin").await;
    assert_eq!(
        (status, &body["must_change"]),
        (200, &json!(false)),
        "{body}"
    );

    let reset = format!("/api/users/{}/password", made["id"].as_str().unwrap());
    let (status, body) = post_auth(&srv.base, &reset, &admin, json!({"password": "b"})).await;
    assert_eq!(
        (status, &body["must_change"]),
        (200, &json!(false)),
        "{body}"
    );
    let (status, body, _) = login(&srv.base, "bob", "b").await;
    assert_eq!(
        (status, &body["must_change"]),
        (200, &json!(false)),
        "{body}"
    );

    let (status, body) = post_auth(&srv.base, &reset, &admin, json!({"password": ""})).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "password must not be empty");
}

/// The health check and the seed of the demo use a token of admin, so a
/// change of the password of admin keeps it. Any other server revokes it.
#[tokio::test]
async fn a_change_of_the_password_keeps_the_tokens_in_a_demo_only() {
    for (srv, kept) in [
        (spawn_server_of_a_demo().await, 200),
        (spawn_server().await, 401),
    ] {
        let admin = with_admin(&srv, "admin-password-1").await;
        let change = json!({
            "current_password": "admin-password-1",
            "new_password": "admin-password-2",
        });
        let route = "/api/auth/change-password";
        let (status, body) = post_auth(&srv.base, route, &admin, change).await;
        assert_eq!(status, 200, "{body}");

        let (status, _) = get_auth(&srv.base, "/api/experiments", &admin).await;

        assert_eq!(status, kept);
        let (status, _, _) = login(&srv.base, "admin", "admin-password-2").await;
        assert_eq!(status, 200);
    }
}

#[tokio::test]
async fn a_demo_says_that_admin_has_the_known_password_only_while_it_works() {
    let srv = spawn_server_of_a_demo().await;
    assert_eq!(
        asked_by_the_sign_in_page(&srv).await["demo_sign_in"],
        false,
        "a demo with no user admin"
    );
    let admin = with_admin(&srv, "admin").await;
    assert_eq!(asked_by_the_sign_in_page(&srv).await["demo_sign_in"], true);
    let (_, me) = get_auth(&srv.base, "/api/me", &admin).await;
    assert_eq!(me["demo_sign_in"], true, "the labs ask with a token: {me}");

    // A disabled user does not sign in, whatever the password.
    for (disabled, known) in [(true, false), (false, true)] {
        exec_write(&srv, move |w| {
            w.set_user_disabled("u-admin", disabled)
                .map_err(|e| e.to_string())
        })
        .await;
        let me = asked_by_the_sign_in_page(&srv).await;
        assert_eq!(me["demo_sign_in"], known, "disabled: {disabled}");
    }

    let hash = tumult_auth::hash_password("another").unwrap();
    exec_write(&srv, move |w| {
        w.set_user_password("u-admin", &hash)
            .map_err(|e| e.to_string())
    })
    .await;
    assert_eq!(
        asked_by_the_sign_in_page(&srv).await,
        json!({"auth_required": true, "authenticated": false, "demo_sign_in": false})
    );
}

/// On every other server nothing changes, even when admin has that
/// password.
#[tokio::test]
async fn a_server_that_is_no_demo_says_nothing_of_a_password_and_keeps_its_rules() {
    let srv = spawn_server().await;
    let admin = with_admin(&srv, "admin").await;

    assert_eq!(
        asked_by_the_sign_in_page(&srv).await,
        json!({"auth_required": true, "authenticated": false})
    );
    let bob = json!({"username": "bob", "role": "viewer", "password": "eleven-char"});
    let (status, body) = post_auth(&srv.base, "/api/users", &admin, bob).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "password must be at least 12 characters");
    let reset = json!({"password": "eleven-char"});
    let (status, body) = post_auth(&srv.base, "/api/users/u-admin/password", &admin, reset).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "password must be at least 12 characters");
    let change = json!({"current_password": "admin", "new_password": "eleven-char"});
    let (status, body) = post_auth(&srv.base, "/api/auth/change-password", &admin, change).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "new_password must be at least 12 characters");
}
