//! Webhook CRUD tests (`/api/webhooks*`): admin-only management, the HMAC
//! secret is returned exactly once at creation and never listed, and the
//! SSRF guard rejects insecure/local URLs.

use crate::common::*;
use serde_json::json;
use tumult_test_utils::EnvGuard;

/// The address rule reads its lab settings from the environment, and one
/// test here turns them on. A test that counts on the rule holds the
/// environment, with the settings off.
fn address_rule_on() -> EnvGuard {
    let mut env = EnvGuard::lock();
    env.remove("TUMULTD_WEBHOOK_ALLOW_INSECURE")
        .remove("TUMULTD_WEBHOOK_ALLOW_LOCAL");
    env
}

#[tokio::test]
async fn webhook_crud_admin_only_secret_shown_once() {
    let _env = address_rule_on();
    let srv = spawn_server().await;
    add_user(&srv, "admin", "admin-password-1", "admin", false).await;
    add_user(&srv, "op", "op-password-1", "operator", false).await;
    let (admin, _) = add_token(&srv, "u-admin", "admin-token").await;
    let (op, _) = add_token(&srv, "u-op", "op-token").await;

    // Unauthenticated → 401; operator → 403 on both read and write.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/webhooks", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 401);
    let (status, _body) = get_auth(&srv.base, "/api/webhooks", &op).await;
    assert_eq!(status, 403, "operator may not manage webhooks");
    let (status, _body) = post_auth(
        &srv.base,
        "/api/webhooks",
        &op,
        json!({"name": "x", "url": "https://hooks.example.com/x"}),
    )
    .await;
    assert_eq!(status, 403);

    // Create: 201 with the signing secret in the response, exactly once.
    let (status, body) = post_auth(
        &srv.base,
        "/api/webhooks",
        &admin,
        json!({"name": "ci sink", "url": "https://hooks.example.com/x", "events": ["stop_requested"]}),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    let secret = body["secret"]
        .as_str()
        .expect("secret returned at creation");
    assert_eq!(secret.len(), 64, "64-hex secret");
    assert_eq!(body["events"], json!(["stop_requested"]));
    assert_eq!(body["enabled"], true);

    // List: the webhook is there WITHOUT the secret.
    let (status, body) = get_auth(&srv.base, "/api/webhooks", &admin).await;
    assert_eq!(status, 200);
    let hooks = body["webhooks"].as_array().unwrap();
    assert_eq!(hooks.len(), 1);
    assert_eq!(hooks[0]["name"], "ci sink");
    assert!(
        hooks[0].get("secret").is_none(),
        "never list secrets: {body}"
    );

    // SSRF guard: insecure scheme and loopback IPs are rejected.
    for bad_url in [
        "http://hooks.example.com/x",
        "https://127.0.0.1:8080/x",
        "https://169.254.169.254/latest",
        "https://192.168.1.10/x",
        "not-a-url",
    ] {
        let (status, body) = post_auth(
            &srv.base,
            "/api/webhooks",
            &admin,
            json!({"name": "bad", "url": bad_url}),
        )
        .await;
        assert_eq!(status, 400, "{bad_url}: {body}");
    }

    // Disable, delete; unknown ids 404.
    let (status, _body) = post_auth(
        &srv.base,
        &format!("/api/webhooks/{id}/enable"),
        &admin,
        json!({"enabled": false}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _body) = post_auth(
        &srv.base,
        "/api/webhooks/w-nope/enable",
        &admin,
        json!({"enabled": true}),
    )
    .await;
    assert_eq!(status, 404);
    let (status, _body) = post_auth(
        &srv.base,
        &format!("/api/webhooks/{id}/delete"),
        &admin,
        json!({}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, body) = get_auth(&srv.base, "/api/webhooks", &admin).await;
    assert_eq!(status, 200);
    assert_eq!(body["webhooks"], json!([]));
}

/// The reason the address rule gives.
const LOCAL_REFUSED: &str =
    "loopback, private and link-local addresses are not allowed (TUMULTD_WEBHOOK_ALLOW_LOCAL=1 permits them)";

#[tokio::test]
async fn create_refuses_the_localhost_names_and_loopback_written_as_ipv6() {
    let _env = address_rule_on();
    let srv = spawn_server().await;
    add_user(&srv, "admin", "admin-password-1", "admin", false).await;
    let (admin, _) = add_token(&srv, "u-admin", "admin-token").await;

    for url in [
        "https://localhost/hook",
        "https://hooks.localhost/hook",
        "https://[::ffff:127.0.0.1]/hook",
        "https://[::ffff:169.254.169.254]/hook",
    ] {
        let (status, body) = post_auth(
            &srv.base,
            "/api/webhooks",
            &admin,
            json!({"name": "refused", "url": url}),
        )
        .await;
        assert_eq!(status, 400, "{url}: {body}");
        assert_eq!(body["error"], LOCAL_REFUSED, "{url}");
    }

    // An address of a documentation range is not local: it is accepted.
    let (status, body) = post_auth(
        &srv.base,
        "/api/webhooks",
        &admin,
        json!({"name": "public", "url": "https://203.0.113.10/hook"}),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let (_, body) = get_auth(&srv.base, "/api/webhooks", &admin).await;
    assert_eq!(
        body["count"], 1,
        "only the accepted webhook is stored: {body}"
    );
}

#[tokio::test]
async fn turning_on_a_stored_webhook_checks_its_address_and_turning_off_always_works() {
    let _env = address_rule_on();
    let srv = spawn_server().await;
    add_user(&srv, "admin", "admin-password-1", "admin", false).await;
    let (admin, _) = add_token(&srv, "u-admin", "admin-token").await;
    // A row stored before the rule refused the localhost name.
    exec_write(&srv, |writer| {
        writer
            .create_webhook(&tumult_lake::WebhookRow {
                id: "w-stored".into(),
                name: "stored".into(),
                url: "https://localhost/hook".into(),
                secret: "stored-secret".into(),
                events: Vec::new(),
                enabled: true,
                created_by: Some("admin".into()),
                created_at_ns: 1,
            })
            .map_err(|e| e.to_string())
    })
    .await;

    let enable = |enabled: bool| {
        post_auth(
            &srv.base,
            "/api/webhooks/w-stored/enable",
            &admin,
            json!({"enabled": enabled}),
        )
    };
    let (status, body) = enable(false).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = enable(true).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], LOCAL_REFUSED);

    // Nothing is deleted: the webhook is still listed, and still off.
    let (_, body) = get_auth(&srv.base, "/api/webhooks", &admin).await;
    assert_eq!(body["webhooks"][0]["id"], "w-stored", "{body}");
    assert_eq!(body["webhooks"][0]["enabled"], false, "{body}");
}

#[tokio::test]
async fn a_webhook_for_an_event_name_that_never_happens_is_refused_with_the_known_names() {
    let srv = spawn_server().await;
    add_user(&srv, "admin", "admin-password-1", "admin", false).await;
    let (admin, _) = add_token(&srv, "u-admin", "admin-token").await;

    for (events, unknown) in [
        (json!(["completed"]), "completed"),
        (json!(["passed", "no_such_event"]), "no_such_event"),
    ] {
        let (status, body) = post_auth(
            &srv.base,
            "/api/webhooks",
            &admin,
            json!({"name": "done", "url": "https://hooks.example.com/x", "events": events}),
        )
        .await;
        assert_eq!(status, 422, "{events}: {body}");
        assert_eq!(
            body["error"],
            format!("unknown event name: {unknown}; the known names are in \"known\""),
            "{body}"
        );
        let known = body["known"].as_array().expect("the known names");
        for name in ["enqueued", "requested", "started", "passed", "failed"] {
            assert!(known.contains(&json!(name)), "{name} in {body}");
        }
    }
    let (_, body) = get_auth(&srv.base, "/api/webhooks", &admin).await;
    assert_eq!(body["count"], 0, "nothing is stored: {body}");
    assert!(
        body["known_events"]
            .as_array()
            .is_some_and(|names| names.contains(&json!("passed"))),
        "the list names the events a webhook can take: {body}"
    );
}

#[tokio::test]
async fn a_stored_webhook_with_an_unknown_event_name_still_lists() {
    let srv = spawn_server().await;
    add_user(&srv, "admin", "admin-password-1", "admin", false).await;
    let (admin, _) = add_token(&srv, "u-admin", "admin-token").await;
    // A row stored before create checked the names.
    exec_write(&srv, |writer| {
        writer
            .create_webhook(&tumult_lake::WebhookRow {
                id: "w-old".into(),
                name: "old".into(),
                url: "https://hooks.example.com/x".into(),
                secret: "stored-secret".into(),
                events: vec!["completed".into()],
                enabled: true,
                created_by: Some("admin".into()),
                created_at_ns: 1,
            })
            .map_err(|e| e.to_string())
    })
    .await;

    let (status, body) = get_auth(&srv.base, "/api/webhooks", &admin).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["webhooks"][0]["events"],
        json!(["completed"]),
        "{body}"
    );
}

/// One delivery a loopback receiver got: its body.
type Bodies = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// A plain http receiver on loopback; its URL and what it got.
async fn spawn_receiver() -> (String, Bodies) {
    let bodies = Bodies::default();
    let kept = std::sync::Arc::clone(&bodies);
    let app = axum::Router::new().route(
        "/hook",
        axum::routing::post(move |body: String| {
            let kept = std::sync::Arc::clone(&kept);
            async move {
                kept.lock().unwrap().push(body);
                "ok"
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, bodies)
}

#[tokio::test]
async fn a_webhook_made_through_the_api_for_a_known_event_gets_that_event() {
    // The receiver is loopback and plain http: the lab settings let it in.
    let mut env = EnvGuard::lock();
    env.set("TUMULTD_WEBHOOK_ALLOW_INSECURE", "1")
        .set("TUMULTD_WEBHOOK_ALLOW_LOCAL", "1");
    let srv = spawn_server().await;
    add_user(&srv, "admin", "admin-password-1", "admin", false).await;
    let (admin, _) = add_token(&srv, "u-admin", "admin-token").await;
    let (url, bodies) = spawn_receiver().await;

    let (status, body) = post_auth(
        &srv.base,
        "/api/webhooks",
        &admin,
        json!({"name": "queue", "url": url, "events": ["enqueued"]}),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    exec_write(&srv, |writer| {
        writer
            .insert_run(&tumult_lake::NewRun {
                id: "run-hook".into(),
                registry_id: "reg-hook".into(),
                params_json: None,
                queued_at_ns: now_ns(),
                actor: Some("tester".into()),
            })
            .map_err(|e| e.to_string())
    })
    .await;

    let delivered = tumult_ingest::webhooks::dispatch_pending(&srv.db_path, &srv.ingest)
        .await
        .unwrap();
    assert_eq!(delivered, 1, "the enqueued event of the run");
    let bodies = bodies.lock().unwrap();
    let event: serde_json::Value = serde_json::from_str(&bodies[0]).unwrap();
    assert_eq!(event["event"], "enqueued", "{event}");
    assert_eq!(event["run_id"], "run-hook", "{event}");
}
