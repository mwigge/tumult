//! `POST /api/changes` and `GET /api/changes`: the changes of a service
//! that a person or a CI job records (DORA gap G19). An operator records a
//! change and a viewer lists it. A change outside the environments of the
//! caller is refused and not listed. A field the route does not take, a
//! text out of its bounds or a time no clock can have is refused, and
//! nothing is stored.

use serde_json::{json, Value};

use crate::common::*;

/// 2026-11-18T11:06:40Z.
const T0: i64 = 1_795_000_000 * NS;

/// A change the route takes.
fn a_change(service: &str, environment: Option<&str>, version: &str) -> Value {
    let mut body = json!({"service": service, "version": version, "source": "ci"});
    if let Some(environment) = environment {
        body["environment"] = json!(environment);
    }
    body
}

/// Record `body` with `token`; the stored change.
async fn record(srv: &TestServer, token: &str, body: Value) -> Value {
    let (status, stored) = post_auth(&srv.base, "/api/changes", token, body).await;
    assert_eq!(status, 201, "{stored}");
    stored
}

/// The changes listed for `query` with `token`.
async fn listed(srv: &TestServer, token: &str, query: &str) -> Vec<Value> {
    let (status, body) = get_auth(&srv.base, &format!("/api/changes{query}"), token).await;
    assert_eq!(status, 200, "{body}");
    body["changes"].as_array().unwrap().clone()
}

/// The `field` of each change of `changes`.
fn each(changes: &[Value], field: &str) -> Vec<Value> {
    changes.iter().map(|change| change[field].clone()).collect()
}

/// POST `body` with no token, as a client of a daemon without users.
async fn post_open(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

#[tokio::test]
async fn an_operator_records_a_change_and_a_viewer_lists_it() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "deployer", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "auditor", "viewer", &[]).await;
    let before = now_ns();

    let stored = record(
        &srv,
        &operator,
        json!({
            "service": "payments-api",
            "environment": "prod",
            "version": "1.5.0",
            "previous_version": "1.4.2",
            "changed_at_ns": T0,
            "source": "deploy",
            "reference": "abc123",
            "substantive": false,
            "by": "someone-else",
        }),
    )
    .await;

    let id = stored["id"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok(), "{id}");
    let recorded_at_ns = stored["recorded_at_ns"].as_i64().unwrap();
    assert!((before..=now_ns()).contains(&recorded_at_ns), "{stored}");
    assert_eq!(
        stored,
        json!({
            "id": id,
            "service": "payments-api",
            "environment": "prod",
            "version": "1.5.0",
            "previous_version": "1.4.2",
            "changed_at_ns": T0,
            "source": "deploy",
            "reference": "abc123",
            "substantive": false,
            "recorded_by": "deployer",
            "recorded_at_ns": recorded_at_ns,
        }),
        "with auth on, the user of the token records the change"
    );
    let (status, body) = get_auth(&srv.base, "/api/changes", &viewer).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"changes": [stored], "count": 1, "truncated": false})
    );
}

#[tokio::test]
async fn a_change_named_with_no_time_or_kind_went_live_when_it_was_recorded() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "deployer", "operator", &[]).await;
    let before = now_ns();

    let stored = record(
        &srv,
        &operator,
        json!({
            "service": "  ledger ",
            "version": " 5114f85 ",
            "previous_version": " ",
            "reference": "",
            "source": "manual",
        }),
    )
    .await;

    assert!(
        stored["changed_at_ns"].as_i64().unwrap() >= before,
        "{stored}"
    );
    assert_eq!(stored["changed_at_ns"], stored["recorded_at_ns"]);
    assert_eq!(stored["service"], "ledger");
    assert_eq!(stored["version"], "5114f85");
    for field in [
        "environment",
        "previous_version",
        "reference",
        "substantive",
    ] {
        assert_eq!(stored[field], Value::Null, "{field}: {stored}");
    }
}

#[tokio::test]
async fn a_viewer_may_list_the_changes_but_not_record_one() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "auditor", "viewer", &[]).await;

    let (status, body) = post_auth(
        &srv.base,
        "/api/changes",
        &viewer,
        a_change("payments-api", Some("prod"), "1.5.0"),
    )
    .await;

    assert_eq!(status, 403, "{body}");
    assert_eq!(listed(&srv, &viewer, "").await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_scoped_caller_records_and_lists_only_inside_its_environments() {
    let srv = spawn_server().await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;
    let stager = add_scoped_token(&srv, "stager", "operator", &["staging"]).await;
    let watcher = add_scoped_token(&srv, "watcher", "viewer", &["staging"]).await;

    let staged = record(&srv, &stager, a_change("ledger", Some("staging"), "2")).await;
    for environment in [Some("prod"), None] {
        let (status, body) = post_auth(
            &srv.base,
            "/api/changes",
            &stager,
            a_change("ledger", environment, "3"),
        )
        .await;
        assert_eq!(status, 403, "{environment:?}: {body}");
    }
    record(&srv, &admin, a_change("ledger", Some("prod"), "3")).await;
    record(&srv, &admin, a_change("ledger", None, "4")).await;

    assert_eq!(
        listed(&srv, &watcher, "").await,
        std::slice::from_ref(&staged)
    );
    assert_eq!(
        listed(&srv, &watcher, "?environment=staging").await,
        [staged]
    );
    let (status, body) = get_auth(&srv.base, "/api/changes?environment=prod", &watcher).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        each(&listed(&srv, &admin, "").await, "version"),
        [json!("4"), json!("3"), json!("2")]
    );
    assert_eq!(
        each(&listed(&srv, &admin, "?environment=prod").await, "version"),
        [json!("3")],
        "a change that names no environment is in none"
    );
}

#[tokio::test]
async fn a_change_the_route_cannot_take_is_refused_and_nothing_is_stored() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "deployer", "operator", &[]).await;
    let good = a_change("payments-api", Some("prod"), "1.5.0");
    let with = |field: &str, value: Value| {
        let mut body = good.clone();
        body[field] = value;
        body
    };
    let without = |field: &str| {
        let mut body = good.clone();
        body.as_object_mut().unwrap().remove(field);
        body
    };
    let long = "x".repeat(257);
    let refused = [
        (with("colour", json!("red")), 422, "unknown field `colour`"),
        (without("service"), 422, "missing field `service`"),
        (without("version"), 422, "missing field `version`"),
        (without("source"), 422, "missing field `source`"),
        (with("source", json!("cron")), 422, "unknown variant `cron`"),
        (with("substantive", json!("yes")), 422, "invalid type"),
        (with("service", json!("  ")), 400, "service must not be empty"),
        (
            with("service", json!(long)),
            400,
            "service must be at most 256 bytes without control characters",
        ),
        (
            with("service", json!("pay\nments")),
            400,
            "service must be at most 256 bytes without control characters",
        ),
        (with("environment", json!(long)), 400, "environment must be"),
        (with("reference", json!(long)), 400, "reference must be"),
        (with("version", json!("")), 400, "version must not be empty"),
        (
            with("version", json!("1.0\n2.0")),
            400,
            "version is not a version: a version holds no control characters",
        ),
        (
            with("previous_version", json!("9".repeat(129))),
            400,
            "previous_version is not a version: a version is at most 128 bytes",
        ),
        (
            with("changed_at_ns", json!(946_684_800 * NS - 1)),
            400,
            "changed_at_ns must lie between 2000-01-01 and 5 minutes ahead of the clock of the daemon",
        ),
        (
            with("changed_at_ns", json!(now_ns() + 600 * NS)),
            400,
            "changed_at_ns must lie between",
        ),
    ];

    for (body, status, error) in refused {
        let (got, answer) = post_auth(&srv.base, "/api/changes", &operator, body.clone()).await;
        assert_eq!(got, status, "{body}: {answer}");
        let said = answer["error"].as_str().unwrap_or_default();
        assert!(said.contains(error), "{body}: {said}");
    }
    assert_eq!(listed(&srv, &operator, "").await, Vec::<Value>::new());

    let edge = "x".repeat(256);
    let taken = record(
        &srv,
        &operator,
        json!({
            "service": edge,
            "environment": edge,
            "version": "9".repeat(128),
            "previous_version": "9".repeat(128),
            "reference": edge,
            "changed_at_ns": 946_684_800 * NS,
            "source": "webhook",
            "substantive": true,
        }),
    )
    .await;
    assert_eq!(taken["service"], json!(edge));
    assert_eq!(listed(&srv, &operator, "").await, [taken]);
}

#[tokio::test]
async fn while_auth_is_open_the_body_names_who_records_the_change() {
    let srv = spawn_server().await;
    let body = |by: Option<&str>| {
        let mut body = a_change("payments-api", Some("prod"), "1.5.0");
        if let Some(by) = by {
            body["by"] = json!(by);
        }
        body
    };

    let (status, answer) = post_open(&srv.base, "/api/changes", body(None)).await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(answer["error"], "'by' must not be empty");
    let (status, answer) = post_open(&srv.base, "/api/changes", body(Some(" "))).await;
    assert_eq!(
        (status, &answer["error"]),
        (400, &json!("'by' must not be empty"))
    );
    let long = "y".repeat(257);
    let (status, answer) = post_open(&srv.base, "/api/changes", body(Some(&long))).await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(
        answer["error"],
        "by must be at most 256 bytes without control characters"
    );

    let (status, answer) = post_open(&srv.base, "/api/changes", body(Some(" release-bot "))).await;
    assert_eq!(status, 201, "{answer}");
    assert_eq!(answer["recorded_by"], "release-bot");
}

#[tokio::test]
async fn the_list_keeps_one_service_and_a_window_newest_first() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "deployer", "operator", &[]).await;
    for (service, version, seconds) in [
        ("payments-api", "1.0.0", 10),
        ("ledger", "7", 20),
        ("payments-api", "1.1.0", 30),
        ("payments-api", "1.2.0", 40),
    ] {
        let mut body = a_change(service, Some("prod"), version);
        body["changed_at_ns"] = json!(T0 + seconds * NS);
        record(&srv, &operator, body).await;
    }
    let versions = |changes: Vec<Value>| each(&changes, "version");

    assert_eq!(
        versions(listed(&srv, &operator, "?service=payments-api").await),
        [json!("1.2.0"), json!("1.1.0"), json!("1.0.0")]
    );
    let window = format!("?from={}&to={}", T0 + 20 * NS, T0 + 30 * NS);
    assert_eq!(
        versions(listed(&srv, &operator, &window).await),
        [json!("1.1.0"), json!("7")]
    );
    let instant = format!("?from={}&to={}", T0 + 20 * NS, T0 + 20 * NS);
    assert_eq!(
        versions(listed(&srv, &operator, &instant).await),
        [json!("7")]
    );
    let (status, page) = get_auth(&srv.base, "/api/changes?limit=3", &operator).await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        (&page["count"], &page["truncated"]),
        (&json!(3), &json!(true))
    );
    let (_, page) = get_auth(&srv.base, "/api/changes?limit=4", &operator).await;
    assert_eq!(
        (&page["count"], &page["truncated"]),
        (&json!(4), &json!(false))
    );

    let long = "x".repeat(257);
    for (query, error) in [
        ("?colour=red".to_string(), "invalid query"),
        (
            format!("?from={}&to={}", T0 + NS, T0),
            "from must not be later than to",
        ),
        (
            format!("?service={long}"),
            "service must be at most 256 bytes",
        ),
    ] {
        let (status, body) = get_auth(&srv.base, &format!("/api/changes{query}"), &operator).await;
        assert_eq!(status, 400, "{query}: {body}");
        let said = body["error"].as_str().unwrap_or_default();
        assert!(said.contains(error), "{query}: {said}");
    }
}
