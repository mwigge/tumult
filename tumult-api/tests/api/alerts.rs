//! The receiver of alerts: `POST /api/alerts/alertmanager` with a token for
//! alerts, and `GET /api/alerts`. The messages in `alerts/` have the form
//! that Alertmanager and Grafana send. Each test posts them to a real server
//! on a real lake in a temp dir.

use serde_json::{json, Value};

use crate::common::*;

const ALERTMANAGER: &str = include_str!("alerts/alertmanager-firing.json");
const GRAFANA: &str = include_str!("alerts/grafana-firing.json");
const ROUTE: &str = "/api/alerts/alertmanager";
/// 2026-11-18T11:06:40Z.
const T0: i64 = 1_795_000_000 * NS;

fn alertmanager() -> Value {
    serde_json::from_str(ALERTMANAGER).unwrap()
}

/// The first alert of the message of Alertmanager, alone, after `change`.
pub(crate) fn one_alert(change: impl FnOnce(&mut Value)) -> Value {
    let mut message = alertmanager();
    let mut alert = message["alerts"][0].take();
    change(&mut alert);
    message["alerts"] = json!([alert]);
    message["truncatedAlerts"] = json!(0);
    message
}

/// A token for the alerts of `environment`, made by the admin `root`.
pub(crate) async fn token_for_alerts(srv: &TestServer, root: &str, environment: &str) -> String {
    let body = json!({"name": "alertmanager", "kind": "alerts", "environment": environment});
    let (status, made) = post_auth(&srv.base, "/api/tokens", root, body).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["kind"], "alerts", "{made}");
    assert_eq!(made["environment"], environment, "{made}");
    assert_eq!(made["expires_at_ns"], Value::Null, "{made}");
    made["token"].as_str().unwrap().to_string()
}

/// The server with the admin `root` and a token for the alerts of staging.
async fn with_receiver() -> (TestServer, String, String) {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let sender = token_for_alerts(&srv, &root, "staging").await;
    (srv, root, sender)
}

/// Send the message of Alertmanager with no token.
async fn send_with_no_token(srv: &TestServer) -> (u16, Value) {
    let answer = reqwest::Client::new()
        .post(format!("{}{ROUTE}", srv.base))
        .json(&alertmanager())
        .send()
        .await
        .unwrap();
    (answer.status().as_u16(), answer.json().await.unwrap())
}

pub(crate) async fn send(srv: &TestServer, token: &str, message: &Value) -> (u16, Value) {
    post_auth(&srv.base, ROUTE, token, message.clone()).await
}

/// What `GET /api/alerts` with `query` says to the holder of `token`.
async fn alerts(srv: &TestServer, token: &str, query: &str) -> Value {
    let (status, body) = get_auth(&srv.base, &format!("/api/alerts{query}"), token).await;
    assert_eq!(status, 200, "{body}");
    body
}

/// The alert `name` in the answer `list`.
fn named<'a>(list: &'a Value, name: &str) -> &'a Value {
    let rows = list["alerts"].as_array().unwrap();
    rows.iter()
        .find(|a| a["name"] == name)
        .unwrap_or_else(|| panic!("no alert {name}: {list}"))
}

pub(crate) fn error_of(body: &Value) -> &str {
    body["error"]
        .as_str()
        .unwrap_or_else(|| panic!("no error: {body}"))
}

#[tokio::test]
async fn the_message_of_alertmanager_gives_a_row_for_each_alert() {
    let (srv, root, sender) = with_receiver().await;

    let (status, said) = send(&srv, &sender, &alertmanager()).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(
        said,
        json!({"stored": 2, "new": 2, "skipped": 0, "why": null, "truncated": 3})
    );

    let list = alerts(&srv, &root, "").await;
    assert_eq!(list["count"], 2, "{list}");
    let slow = named(&list, "CheckoutSlow");
    let started = T0 + 123_456_789;
    assert_eq!(slow["source"], "alertmanager");
    assert_eq!(slow["environment"], "staging");
    assert_eq!(slow["service"], "checkout");
    assert_eq!(slow["severity"], "critical");
    assert_eq!(slow["summary"], "Checkout answers slowly");
    assert_eq!(slow["started_at_ns"], started);
    assert_eq!(slow["resolved_at_ns"], Value::Null);
    assert_eq!(slow["notices"], 1);
    assert_eq!(slow["run"], Value::Null);
    assert_eq!(
        slow["sent"],
        json!({
            "labels": {
                "alertname": "CheckoutSlow",
                "job": "checkout-metrics",
                "service": "checkout",
                "severity": "critical",
            },
            "description": "The 95th percentile is over 2 s for 5 minutes.",
            "runbook_url": "https://runbooks.example.com/checkout-slow",
            "source_url": "http://prometheus.example.com:9090/graph?g0.expr=up&g0.tab=1",
        })
    );
    let down = named(&list, "TargetDown");
    assert_eq!(
        down["service"], "ledger",
        "the job names it when nothing else does"
    );
    assert_eq!(down["summary"], Value::Null);
}

#[tokio::test]
async fn the_message_of_grafana_gives_the_same_kind_of_row() {
    let (srv, root, sender) = with_receiver().await;
    let message: Value = serde_json::from_str(GRAFANA).unwrap();

    let (status, said) = send(&srv, &sender, &message).await;
    assert_eq!((status, &said["stored"]), (200, &json!(1)), "{said}");

    let list = alerts(&srv, &root, "?source=grafana").await;
    let alert = named(&list, "High error rate");
    assert_eq!(alert["source"], "grafana");
    assert_eq!(alert["service"], "checkout");
    assert_eq!(alert["severity"], "warning", "in small letters");
    assert_eq!(alert["summary"], "One request in ten fails");
    assert_eq!(alert["started_at_ns"], T0, "another time zone");
    let list = alerts(&srv, &root, "?source=alertmanager").await;
    assert_eq!(list["count"], 0, "{list}");
}

#[tokio::test]
async fn firing_twice_ending_and_firing_again_is_two_alerts() {
    let (srv, root, sender) = with_receiver().await;
    let first = one_alert(|_| ());
    let ended = one_alert(|alert| {
        alert["status"] = json!("resolved");
        alert["endsAt"] = json!("2026-11-18T11:16:40Z");
    });
    let again = one_alert(|alert| alert["startsAt"] = json!("2026-11-18T12:06:40Z"));

    let mut new = Vec::new();
    for message in [&first, &first, &ended, &again] {
        let (status, said) = send(&srv, &sender, message).await;
        assert_eq!(status, 200, "{said}");
        new.push(said["new"].as_i64().unwrap());
    }

    assert_eq!(new, [1, 0, 0, 1]);
    let past = alerts(&srv, &root, "?state=past").await;
    assert_eq!(past["count"], 1, "{past}");
    assert_eq!(past["alerts"][0]["resolved_at_ns"], T0 + 600 * NS);
    assert_eq!(past["alerts"][0]["notices"], 3);
    let open = alerts(&srv, &root, "?state=open").await;
    assert_eq!(open["count"], 1, "{open}");
    assert_eq!(open["alerts"][0]["started_at_ns"], T0 + 3600 * NS);
}

/// A sender may tell the end wrong. The alert still ends.
#[tokio::test]
async fn an_alert_that_ended_with_no_time_ended_when_its_notice_came() {
    let (srv, root, sender) = with_receiver().await;
    let before = now_ns();
    for ends in ["0001-01-01T00:00:00Z", "2999-01-01T00:00:00Z", "soon"] {
        let ended = one_alert(|alert| {
            alert["status"] = json!("resolved");
            alert["endsAt"] = json!(ends);
        });
        let (status, said) = send(&srv, &sender, &ended).await;
        assert_eq!(status, 200, "{said}");
        let list = alerts(&srv, &root, "").await;
        let at = list["alerts"][0]["resolved_at_ns"].as_i64().unwrap();
        assert!(at >= before && at <= now_ns(), "{ends}: {list}");
    }
}

#[tokio::test]
async fn only_a_live_token_for_alerts_opens_the_receiver_and_it_opens_no_other_route() {
    let (srv, root, sender) = with_receiver().await;
    let message = alertmanager();
    let body = json!({"name": "agent", "kind": "mcp"});
    let (_, made) = post_auth(&srv.base, "/api/tokens", &root, body).await;
    let mcp = made["token"].as_str().unwrap().to_string();
    let unknown = tumult_auth::new_token();

    for token in [root.as_str(), &mcp, &unknown, "kro_x", ""] {
        let (status, said) = send(&srv, token, &message).await;
        assert_eq!(status, 401, "{said}");
    }
    let (status, _) = send_with_no_token(&srv).await;
    assert_eq!(status, 401, "no token");

    let client = reqwest::Client::new();
    let mut opened = Vec::new();
    for (method, template, _) in tumult_api::auth::ROUTE_TABLE {
        // These two answer anyone: a sign-in, and who is signed in.
        if ["/api/auth/login", "/api/me"].contains(template) {
            continue;
        }
        let path = template.replace(['{', '}'], "");
        let asked = client
            .request(method.parse().unwrap(), format!("{}{path}", srv.base))
            .bearer_auth(&sender)
            .json(&json!({}));
        if asked.send().await.unwrap().status().as_u16() != 401 {
            opened.push(format!("{method} {template}"));
        }
    }
    assert_eq!(opened, ["POST /api/alerts/alertmanager"]);
    let (_, me) = get_auth(&srv.base, "/api/me", &sender).await;
    assert_eq!(me["authenticated"], false, "{me}");

    let (_, tokens) = get_auth(&srv.base, "/api/tokens", &root).await;
    let rows = tokens["tokens"].as_array().unwrap();
    let kept = rows.iter().find(|t| t["kind"] == "alerts").unwrap();
    assert_eq!(kept["environment"], "staging", "{kept}");
    assert!(kept["last_used_at_ns"].is_null(), "{kept}");
    let (status, _) = send(&srv, &sender, &message).await;
    assert_eq!(status, 200);
    let (_, tokens) = get_auth(&srv.base, "/api/tokens/mine", &root).await;
    let rows = tokens["tokens"].as_array().unwrap();
    let kept = rows.iter().find(|t| t["kind"] == "alerts").unwrap();
    assert_eq!(kept["environment"], "staging", "{kept}");
    assert!(kept["last_used_at_ns"].is_i64(), "{kept}");

    let revoke = format!("/api/tokens/{}/revoke", kept["id"].as_str().unwrap());
    post_auth(&srv.base, &revoke, &root, json!({})).await;
    let (status, _) = send(&srv, &sender, &message).await;
    assert_eq!(status, 401, "revoked");
}

#[tokio::test]
async fn the_token_stops_with_its_user_and_with_the_environments_of_its_user() {
    let (srv, root, sender) = with_receiver().await;
    let prod = json!({"environments": ["prod"]});
    let (status, said) = post_auth(&srv.base, "/api/users/u-root/scopes", &root, prod).await;
    assert_eq!(status, 200, "{said}");
    let (status, _) = send(&srv, &sender, &alertmanager()).await;
    assert_eq!(status, 401, "its user may not act in staging");

    exec_write(&srv, |writer| {
        let kept = ["prod".to_string(), "staging".to_string()];
        writer
            .set_user_env_scopes("u-root", &kept)
            .map_err(|e| e.to_string())
    })
    .await;
    let (status, _) = send(&srv, &sender, &alertmanager()).await;
    assert_eq!(status, 200);

    exec_write(&srv, |writer| {
        writer
            .set_user_disabled("u-root", true)
            .map_err(|e| e.to_string())
    })
    .await;
    let (status, _) = send(&srv, &sender, &alertmanager()).await;
    assert_eq!(status, 401, "its user is disabled");
}

#[tokio::test]
async fn only_an_admin_of_every_environment_makes_a_token_for_alerts_and_names_one_environment() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let otto = add_scoped_token(&srv, "otto", "admin", &["staging"]).await;
    let make = |token: String, extra: Value| {
        let mut body = json!({"name": "alertmanager"});
        let fields = extra.as_object().unwrap().clone();
        body.as_object_mut().unwrap().extend(fields);
        let base = srv.base.clone();
        async move { post_auth(&base, "/api/tokens", &token, body).await }
    };
    let good = json!({"kind": "alerts", "environment": "staging"});
    for token in [&olga, &otto] {
        let (status, said) = make(token.clone(), good.clone()).await;
        assert_eq!(status, 403, "{said}");
    }
    for bad in [
        json!({"kind": "alerts"}),
        json!({"kind": "alerts", "environment": "  "}),
        json!({"kind": "alerts", "environment": "a\nb"}),
        json!({"kind": "alerts", "environment": "e".repeat(129)}),
        json!({"kind": "api", "environment": "staging"}),
        json!({"kind": "mcp", "environment": "staging"}),
        json!({"environment": "staging"}),
    ] {
        let (status, said) = make(root.clone(), bad.clone()).await;
        assert_eq!(status, 400, "{bad}: {said}");
        assert!(error_of(&said).contains("environment"), "{said}");
    }
    let (status, said) = make(root.clone(), json!({"kind": "alert"})).await;
    assert_eq!(status, 400, "{said}");
    assert!(error_of(&said).contains("'alerts'"), "{said}");
    let longest = json!({"kind": "alerts", "environment": "e".repeat(128)});
    let (status, said) = make(root.clone(), longest).await;
    assert_eq!(status, 201, "{said}");
    let (status, said) = make(root, json!({})).await;
    assert_eq!(status, 201, "{said}");
    assert_eq!(said["environment"], Value::Null, "{said}");
}

#[tokio::test]
async fn an_alert_that_names_another_environment_than_its_token_is_not_kept() {
    let (srv, root, sender) = with_receiver().await;
    for label in ["environment", "env", "deployment.environment.name"] {
        let prod = one_alert(|alert| alert["labels"][label] = json!("prod"));
        let (status, said) = send(&srv, &sender, &prod).await;
        assert_eq!(status, 403, "{label}: {said}");
        let words = error_of(&said);
        assert!(
            words.contains("prod") && words.contains("staging"),
            "{words}"
        );
    }
    assert_eq!(alerts(&srv, &root, "").await["count"], 0);

    let mut mixed = alertmanager();
    mixed["alerts"][0]["labels"]["environment"] = json!("prod");
    mixed["alerts"][1]["labels"]["environment"] = json!("staging");
    let (status, said) = send(&srv, &sender, &mixed).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!((&said["stored"], &said["skipped"]), (&json!(1), &json!(1)));
    assert!(said["why"].as_str().unwrap().contains("prod"), "{said}");
    let list = alerts(&srv, &root, "").await;
    assert_eq!(list["alerts"][0]["name"], "TargetDown", "{list}");
}

#[tokio::test]
async fn a_message_of_another_form_is_refused_in_words_that_help() {
    let (srv, root, sender) = with_receiver().await;
    let mut other_version = alertmanager();
    other_version["version"] = json!("5");
    let no_start = one_alert(|alert| alert["startsAt"] = json!("yesterday"));
    let year_one = one_alert(|alert| alert["startsAt"] = json!("0001-01-01T00:00:00Z"));
    let later = one_alert(|alert| alert["startsAt"] = json!("2999-01-01T00:00:00Z"));
    let no_print = one_alert(|alert| alert["fingerprint"] = json!(""));
    for (message, word) in [
        (json!({"text": "a template of our own"}), "payload"),
        (json!([1]), "payload"),
        (other_version, "version"),
        (no_start, "startsAt"),
        (year_one, "startsAt"),
        (later, "startsAt"),
        (no_print, "fingerprint"),
    ] {
        let (status, said) = send(&srv, &sender, &message).await;
        assert_eq!(status, 400, "{said}");
        assert!(error_of(&said).contains(word), "{word}: {said}");
    }
    let empty = json!({"version": "4", "alerts": []});
    let (status, said) = send(&srv, &sender, &empty).await;
    assert_eq!((status, &said["stored"]), (200, &json!(0)), "{said}");
    assert_eq!(alerts(&srv, &root, "").await["count"], 0);
}

#[tokio::test]
async fn a_message_has_a_bound_in_bytes_and_in_alerts() {
    let (srv, root, sender) = with_receiver().await;
    let padded = |bytes: usize| {
        let mut message = one_alert(|_| ());
        message["message"] = json!("x".repeat(bytes));
        message
    };
    let (status, said) = send(&srv, &sender, &padded(4 * 1024 * 1024)).await;
    assert_eq!(status, 413, "{said}");
    let (status, said) = send(&srv, &sender, &padded(3 * 1024 * 1024)).await;
    assert_eq!(status, 200, "{said}");

    let mut many = one_alert(|_| ());
    let alert = many["alerts"][0].clone();
    let rows = (0..1002).map(|n| {
        let mut alert = alert.clone();
        alert["fingerprint"] = json!(format!("f{n}"));
        alert
    });
    many["alerts"] = rows.collect();
    let (status, said) = send(&srv, &sender, &many).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(
        (&said["stored"], &said["skipped"]),
        (&json!(1000), &json!(2)),
        "{said}"
    );
    assert!(
        said["why"].as_str().unwrap().contains("max_alerts"),
        "{said}"
    );
    let list = alerts(&srv, &root, "?limit=1000").await;
    assert_eq!(
        (&list["count"], &list["truncated"]),
        (&json!(1000), &json!(true))
    );
}

#[tokio::test]
async fn text_from_outside_is_kept_short_and_without_hidden_characters() {
    let (srv, root, sender) = with_receiver().await;
    let hostile = one_alert(|alert| {
        alert["labels"]["alertname"] = json!("<script>alert(1)</script>\u{202e}\u{1b}[2J");
        alert["labels"]["service"] = json!("s".repeat(500));
        alert["labels"]["api_token"] = json!("kept by nobody");
        alert["labels"]["note\u{200b}"] = json!("l".repeat(5000));
        alert["annotations"]["summary"] = json!(format!("one\ntwo {}", "x".repeat(900)));
        alert["annotations"]["description"] = json!("d".repeat(9000));
        alert["annotations"]["runbook_url"] = json!("javascript:alert(1)");
        alert["generatorURL"] = json!("https://user:secret@prometheus.example.com/");
        for n in 0..100 {
            alert["labels"][format!("zz{n:03}")] = json!("v");
        }
    });
    let (status, said) = send(&srv, &sender, &hostile).await;
    assert_eq!(status, 200, "{said}");

    let list = alerts(&srv, &root, "").await;
    let alert = &list["alerts"][0];
    assert_eq!(
        alert["name"], "<script>alert(1)</script>",
        "text stays text"
    );
    let length = |text: &Value| text.as_str().unwrap().chars().count();
    assert!(length(&alert["service"]) < 150, "{alert}");
    let summary = alert["summary"].as_str().unwrap();
    assert!(summary.starts_with("onetwo x"), "{summary}");
    assert!(length(&alert["summary"]) < 300, "{alert}");
    let sent = &alert["sent"];
    assert!(length(&sent["description"]) < 1100, "{sent}");
    assert_eq!(sent["runbook_url"], Value::Null, "{sent}");
    assert_eq!(sent["source_url"], Value::Null, "{sent}");
    assert_eq!(sent["labels"]["api_token"], "(hidden)", "{sent}");
    assert!(length(&sent["labels"]["note"]) < 300, "{sent}");
    assert_eq!(sent["labels"].as_object().unwrap().len(), 40, "{sent}");
}

#[tokio::test]
async fn a_reader_sees_the_alerts_of_its_environments_and_a_viewer_no_description() {
    let (srv, root, sender) = with_receiver().await;
    let prod = token_for_alerts(&srv, &root, "prod").await;
    send(&srv, &sender, &one_alert(|_| ())).await;
    send(&srv, &prod, &alertmanager()).await;
    let vera = add_scoped_token(&srv, "vera", "viewer", &["staging"]).await;
    let olga = add_scoped_token(&srv, "olga", "operator", &["staging"]).await;

    let seen = alerts(&srv, &vera, "").await;
    assert_eq!(
        (&seen["count"], &seen["view"]),
        (&json!(1), &json!("outline"))
    );
    assert_eq!(seen["alerts"][0]["environment"], "staging");
    assert_eq!(seen["alerts"][0]["sent"], Value::Null, "{seen}");
    let seen = alerts(&srv, &olga, "").await;
    assert_eq!((&seen["count"], &seen["view"]), (&json!(1), &json!("full")));
    assert!(seen["alerts"][0]["sent"]["labels"].is_object(), "{seen}");
    let (status, _) = get_auth(&srv.base, "/api/alerts?environment=prod", &vera).await;
    assert_eq!(status, 403);
    let seen = alerts(&srv, &root, "?environment=prod&service=checkout").await;
    assert_eq!(seen["count"], 1, "{seen}");
    for bad in ["state=closed", "source=nagios", "range=2y", "colour=red"] {
        let (status, said) = get_auth(&srv.base, &format!("/api/alerts?{bad}"), &root).await;
        assert_eq!(status, 400, "{bad}: {said}");
    }
    let seen = alerts(&srv, &root, "?environment=staging&limit=1").await;
    assert_eq!(
        (&seen["count"], &seen["truncated"]),
        (&json!(1), &json!(false))
    );
    let ended = one_alert(|alert| {
        alert["status"] = json!("resolved");
        alert["startsAt"] = json!("2020-01-01T00:00:00Z");
        alert["endsAt"] = json!("2020-01-01T00:10:00Z");
    });
    send(&srv, &sender, &ended).await;
    let hours_ago = |hours: i64| {
        chrono::DateTime::from_timestamp_nanos(now_ns() - hours * 3600 * NS).to_rfc3339()
    };
    let today = one_alert(|alert| {
        alert["status"] = json!("resolved");
        alert["startsAt"] = json!(hours_ago(20));
        alert["endsAt"] = json!(hours_ago(19));
    });
    send(&srv, &sender, &today).await;
    assert_eq!(alerts(&srv, &root, "?state=past").await["count"], 2);
    let last_day = alerts(&srv, &root, "?state=past&range=24h").await;
    assert_eq!(last_day["count"], 1, "{last_day}");
}

/// The seeded run `exp-fail` on `database` in `demo` started ten minutes ago
/// and injected its fault a second later.
#[tokio::test]
async fn an_alert_during_a_run_on_its_service_names_the_run_and_the_time_to_detect() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let sender = token_for_alerts(&srv, &root, "demo").await;
    let fault: i64 = {
        let reader = tumult_lake::Store::at(&srv.db_path).read_only().unwrap();
        let rows = reader
            .query_json_rows("SELECT ts_ns FROM spans WHERE span_id = 'span-exp-fail-action'");
        rows.unwrap()[0]["ts_ns"].as_i64().unwrap()
    };
    let at = chrono::DateTime::from_timestamp_nanos(fault + 42 * NS).to_rfc3339();
    let noticed = one_alert(|alert| {
        alert["labels"]["service"] = json!("database");
        alert["startsAt"] = json!(at);
    });
    let (status, said) = send(&srv, &sender, &noticed).await;
    assert_eq!(status, 200, "{said}");

    let list = alerts(&srv, &root, "?run=exp-fail").await;
    assert_eq!(
        list["alerts"][0]["run"],
        json!({"id": "exp-fail", "name": "cache-stampede", "detected_after_ns": 42 * NS}),
        "{list}"
    );
    let other = alerts(&srv, &root, "?run=exp-pass").await;
    assert_eq!(other["count"], 0, "{other}");
}

#[tokio::test]
async fn the_receiver_says_how_it_is() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let receiver = |list: Value| list["receiver"].clone();
    let off = receiver(alerts(&srv, &root, "").await);
    assert_eq!(off["state"], "off", "{off}");

    let sender = token_for_alerts(&srv, &root, "staging").await;
    let vera = add_scoped_token(&srv, "vera", "viewer", &["prod"]).await;
    let waits = receiver(alerts(&srv, &root, "").await);
    assert_eq!(waits, json!({"state": "unknown", "last_notice_ns": null}));
    let other = receiver(alerts(&srv, &vera, "").await);
    assert_eq!(other["state"], "off", "no token for prod: {other}");

    let before = now_ns();
    send(&srv, &sender, &alertmanager()).await;
    let up = receiver(alerts(&srv, &root, "").await);
    assert_eq!(up["state"], "up", "{up}");
    assert!(up["last_notice_ns"].as_i64().unwrap() >= before, "{up}");
}

/// Alertmanager sends a message again after a 5xx, and drops it after any
/// 4xx, 429 too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_or_broken_store_answers_503_with_retry_after_and_says_so() {
    let (srv, root, sender) = with_receiver().await;
    let post = || {
        reqwest::Client::new()
            .post(format!("{}{ROUTE}", srv.base))
            .bearer_auth(&sender)
            .json(&alertmanager())
            .send()
    };
    // The writer is held for longer than the receiver waits for it.
    let (held, hold) = std::sync::mpsc::channel::<()>();
    let ingest = srv.ingest.clone();
    let busy = tokio::spawn(async move {
        let wait = move |_: &tumult_lake::Writer| {
            let _ = hold.recv();
            Ok(())
        };
        ingest
            .write(tumult_ingest::Batch::Exec(Box::new(wait)))
            .await
    });
    tokio::task::yield_now().await;
    let answer = post().await.unwrap();
    assert_eq!(answer.status().as_u16(), 503);
    let after = answer.headers()["retry-after"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(after.parse::<u64>().unwrap() > 0, "{after}");
    let said: Value = answer.json().await.unwrap();
    assert!(error_of(&said).contains("again"), "{said}");
    held.send(()).unwrap();
    busy.await.unwrap().unwrap();

    let list = alerts(&srv, &root, "").await;
    assert_eq!(list["receiver"]["state"], "degraded", "{list}");
    let answer = post().await.unwrap();
    assert_eq!(answer.status().as_u16(), 200);
    assert_eq!(alerts(&srv, &root, "").await["receiver"]["state"], "up");

    exec_write(&srv, |writer| {
        let gone = writer.execute("DROP TABLE alert_events", []);
        gone.map(drop).map_err(|e| e.to_string())
    })
    .await;
    let answer = post().await.unwrap();
    assert_eq!(answer.status().as_u16(), 503);
    assert!(answer.headers().contains_key("retry-after"));
    let said: Value = answer.json().await.unwrap();
    assert!(!error_of(&said).contains("alert_events"), "{said}");
}

/// A daemon with no users has no token to tell who sends, or for which
/// environment.
#[tokio::test]
async fn a_daemon_with_no_users_takes_no_alerts_and_says_what_to_do() {
    let srv = spawn_server().await;
    let (status, said) = send_with_no_token(&srv).await;
    assert_eq!(status, 401, "{said}");
    assert!(error_of(&said).contains("create-admin"), "{said}");
    let (status, list) = get(&srv.base, "/api/alerts").await;
    assert_eq!((status, &list["count"]), (200, &json!(0)), "{list}");
}
