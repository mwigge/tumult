//! `GET /api/connectors`, and what a connector read as the Star Map and the
//! list of alerts show it, on a real server and a real lake in a temp dir.

use serde_json::{json, Value};
use tumult_api::{found_alerts, AlertLabels, ConnectorsFile, FoundAlert, KnownConnector};
use tumult_lake::{
    AlertSource, ConnectorFeed, OutsideCall, OutsideFacts, OutsideRead, OutsideService,
};

use crate::common::*;
use crate::starmap::node;

const MINUTE: i64 = 60 * NS;

fn connector(name: &str, environment: &str) -> KnownConnector {
    KnownConnector {
        name: name.into(),
        kind: "SigNoz",
        environment: environment.into(),
        feeds: vec!["services", "calls", "runs"],
    }
}

/// A file whose one connector `lab` reads the alerts of staging.
pub(crate) fn lab_reads_alerts() -> ConnectorsFile {
    ConnectorsFile::Taken(vec![KnownConnector {
        feeds: vec!["alerts"],
        ..connector("lab", "staging")
    }])
}

/// The feed `feed` of the connector `lab` of staging, tried a minute ago.
pub(crate) fn feed(feed: &str) -> ConnectorFeed {
    let at = now_ns() - MINUTE;
    ConnectorFeed {
        connector: "lab".into(),
        environment: "staging".into(),
        feed: feed.into(),
        read_to_ns: Some(at),
        last_try_ns: at,
        last_good_ns: Some(at),
        next_try_ns: at + 5 * MINUTE,
        facts: 2,
        ..ConnectorFeed::default()
    }
}

/// Store the state `feed`, with `facts` read just now.
pub(crate) async fn keep(srv: &TestServer, feed: ConnectorFeed, facts: Option<OutsideFacts>) {
    let at = now_ns();
    exec_write(srv, move |writer| {
        let read = facts.map(|facts| OutsideRead {
            seen_ns: at,
            asked_ns: at,
            facts,
        });
        let kept = writer.keep_outside(&feed, read.as_ref());
        kept.map_err(|e| e.to_string())
    })
    .await;
}

/// The connectors that the holder of `token` sees.
async fn connectors(srv: &TestServer, token: &str) -> Value {
    let (status, body) = get_auth(&srv.base, "/api/connectors", token).await;
    assert_eq!(status, 200, "{body}");
    body
}

#[tokio::test]
async fn a_connector_is_as_well_as_the_worst_of_its_feeds() {
    let file = ConnectorsFile::Taken(vec![connector("lab", "staging")]);
    let srv = spawn_server_with_connectors(file).await;
    let state = |body: &Value| body["connectors"][0]["state"].clone();
    let (_, body) = get(&srv.base, "/api/connectors").await;
    assert_eq!(state(&body), "unknown", "{body}");
    assert_eq!(body["file"], "taken");

    keep(&srv, feed("services"), None).await;
    keep(&srv, feed("calls"), None).await;
    let (_, body) = get(&srv.base, "/api/connectors").await;
    assert_eq!(state(&body), "unknown", "the runs were not tried: {body}");

    keep(&srv, feed("runs"), None).await;
    let (_, body) = get(&srv.base, "/api/connectors").await;
    assert_eq!(state(&body), "up", "{body}");
    let feeds = &body["connectors"][0]["feeds"];
    assert!(feeds[0]["read_to_ns"].is_i64(), "{feeds}");
    assert_eq!(feeds[2]["feed"], "runs");
    assert_eq!(feeds[2]["read_to_ns"], Value::Null, "{feeds}");
    assert_eq!(feeds[2]["facts"], 2);

    // The job looks no more: the next try is long due.
    let late = ConnectorFeed {
        next_try_ns: now_ns() - 16 * MINUTE,
        ..feed("calls")
    };
    keep(&srv, late, None).await;
    let (_, body) = get(&srv.base, "/api/connectors").await;
    assert_eq!(state(&body), "degraded", "{body}");
    let nearly = ConnectorFeed {
        next_try_ns: now_ns() - 13 * MINUTE,
        ..feed("calls")
    };
    keep(&srv, nearly, None).await;
    let (_, body) = get(&srv.base, "/api/connectors").await;
    assert_eq!(state(&body), "up", "{body}");
}

#[tokio::test]
async fn why_a_feed_fails_is_for_an_operator_and_a_scope_hides_the_other_environments() {
    let file = ConnectorsFile::Taken(vec![connector("lab", "staging"), connector("live", "prod")]);
    let srv = spawn_server_with_connectors(file).await;
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "vera", "viewer", &["staging"]).await;
    let failed = ConnectorFeed {
        problem: Some("the key file /etc/tumult/keys/signoz can not be used".into()),
        note: Some("a note".into()),
        ..feed("services")
    };
    keep(&srv, failed, None).await;

    let full = connectors(&srv, &operator).await;
    let outline = connectors(&srv, &viewer).await;

    assert_eq!(full["view"], "full");
    assert_eq!(full["connectors"].as_array().unwrap().len(), 2);
    let feed = &full["connectors"][0]["feeds"][0];
    assert!(feed["problem"].as_str().unwrap().contains("/etc/tumult"));
    assert_eq!(outline["view"], "outline");
    let seen = outline["connectors"].as_array().unwrap();
    assert_eq!(seen.len(), 1, "{outline}");
    assert_eq!(seen[0]["name"], "lab");
    assert_eq!(seen[0]["state"], "degraded");
    assert_eq!(seen[0]["feeds"][0]["problem"], Value::Null);
    assert_eq!(seen[0]["feeds"][0]["note"], "a note");
    assert!(!outline.to_string().contains("/etc/tumult"), "{outline}");
}

#[tokio::test]
async fn a_daemon_with_no_file_or_a_bad_one_says_which() {
    for (file, said) in [
        (ConnectorsFile::None, "none"),
        (ConnectorsFile::NotTaken, "not_taken"),
    ] {
        let srv = spawn_server_with_connectors(file).await;
        let (status, body) = get(&srv.base, "/api/connectors").await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["file"], said);
        assert_eq!(body["connectors"], json!([]));
    }
}

fn service(name: &str) -> OutsideService {
    OutsideService {
        service: name.into(),
        calls_per_s: Some(1.5),
        ..OutsideService::default()
    }
}

#[tokio::test]
async fn the_star_map_says_which_tool_saw_a_service_and_a_call_and_keeps_what_is_declared() {
    let srv = spawn_server().await;
    let topology = "[[service]]\nname = \"shop\"\nowner = \"team-shop\"\n";
    exec_write(&srv, move |writer| {
        let doc = tumult_graph::parse_topology(topology).map_err(|e| e.to_string())?;
        let source = "catalog".parse().map_err(|_| "a source".to_string())?;
        writer
            .import_topology(&source, &doc)
            .map_err(|e| e.to_string())
    })
    .await;
    let services = OutsideFacts::Services(vec![service("shop"), service("mail")]);
    keep(&srv, feed("services"), Some(services)).await;
    let call = |server: &str| OutsideCall {
        client: "shop".into(),
        server: server.into(),
        error_share: Some(0.5),
        ..OutsideCall::default()
    };
    let calls = OutsideFacts::Calls(vec![call("mail"), call("postgresql")]);
    keep(&srv, feed("calls"), Some(calls)).await;
    let staging = add_scoped_token(&srv, "vera", "viewer", &["staging"]).await;
    let production = add_scoped_token(&srv, "pat", "viewer", &["prod"]).await;

    let (_, map) = get_auth(&srv.base, "/api/starmap?range=24h", &staging).await;

    let shop = node(&map, "svc:shop").expect("the shop");
    assert_eq!(shop["seen_by"][0]["source"], "lab", "{shop}");
    assert_eq!(shop["seen_by"][0]["calls_per_s"], 1.5);
    let age = now_ns() - shop["seen_by"][0]["last_seen_ns"].as_i64().unwrap();
    assert!((0..5 * MINUTE).contains(&age), "{age}");
    assert_eq!(shop["declared_by"][0]["source"], "catalog");
    assert_eq!(shop["declared_by"][0]["owner"], "team-shop");
    assert_eq!(node(&map, "svc:mail").unwrap()["declared_by"], json!([]));
    let edges = map["edges"].as_array().unwrap();
    for to in ["svc:mail", "ext:postgresql"] {
        let id = format!("svc:shop|calls|{to}");
        let edge = edges.iter().find(|edge| edge["id"] == id).expect("a call");
        assert_eq!(edge["source"], "reported");
        assert_eq!(edge["seen_by"][0]["error_share"], 0.5);
        assert!(edge.get("weight").is_none(), "{edge}");
    }
    let (_, other) = get_auth(&srv.base, "/api/starmap?range=24h", &production).await;
    assert!(!other.to_string().contains("svc:mail"), "{other}");
}

#[tokio::test]
async fn what_a_tool_saw_before_the_range_of_the_map_is_not_on_it() {
    let srv = spawn_server().await;
    let at = now_ns() - 2 * 24 * 60 * MINUTE;
    exec_write(&srv, move |writer| {
        let read = OutsideRead {
            seen_ns: at,
            asked_ns: at,
            facts: OutsideFacts::Services(vec![service("long-gone")]),
        };
        let kept = writer.keep_outside(&feed("services"), Some(&read));
        kept.map_err(|e| e.to_string())
    })
    .await;

    let (_, day) = get(&srv.base, "/api/starmap?range=24h").await;
    let (_, week) = get(&srv.base, "/api/starmap?range=7d").await;

    assert!(!day.to_string().contains("svc:long-gone"));
    assert_eq!(node(&week, "svc:long-gone").unwrap()["label"], "long-gone");
}

/// Keep the open alert `Slow` that `lab` found in its tool.
async fn found_slow(srv: &TestServer) {
    let found = FoundAlert {
        fingerprint: "20a6f812049aa3ef".into(),
        labels: Some([("alertname".into(), "Slow".into())].into()),
        starts_at: "2026-11-18T11:06:40Z".into(),
        link: Some("https://signoz.example/alerts/overview?ruleId=1".into()),
        ..FoundAlert::default()
    };
    let names = AlertLabels::default();
    let source = AlertSource::Signoz;
    let (open, left_out) = found_alerts(vec![found], source, "staging", &names, now_ns());
    assert_eq!((open.len(), left_out), (1, 0));
    let alerts = OutsideFacts::Alerts {
        open,
        ended: Vec::new(),
        every_since_ns: Some(i64::MIN),
    };
    keep(srv, feed("alerts"), Some(alerts)).await;
}

#[tokio::test]
async fn an_alert_that_a_connector_found_is_in_the_list_with_its_source() {
    let srv = spawn_server_with_connectors(lab_reads_alerts()).await;
    found_slow(&srv).await;

    let (_, list) = get(&srv.base, "/api/alerts?source=signoz").await;

    let alert = &list["alerts"][0];
    assert_eq!(alert["name"], "Slow", "{list}");
    assert_eq!(alert["source"], "signoz");
    assert_eq!(alert["connector"], "lab");
    assert_eq!(alert["notices"], 0);
    assert!(alert["confirmed_ns"].is_i64());
    assert_eq!(
        alert["sent"]["source_url"],
        "https://signoz.example/alerts/overview?ruleId=1"
    );
    assert_eq!(list["receiver"]["last_notice_ns"], Value::Null);
    for other in ["grafana", "dynatrace"] {
        let (status, none) = get(&srv.base, &format!("/api/alerts?source={other}")).await;
        assert_eq!((status, &none["count"]), (200, &json!(0)), "{none}");
    }
}

/// How many alerts `GET /api/alerts` lists with `query`.
async fn listed(srv: &TestServer, query: &str) -> Value {
    let (status, list) = get(&srv.base, &format!("/api/alerts{query}")).await;
    assert_eq!(status, 200, "{list}");
    list["count"].clone()
}

#[tokio::test]
async fn an_alert_that_no_connector_reads_any_more_is_not_open_and_nobody_says_that_it_ended() {
    let removed = [
        ("no file", ConnectorsFile::None),
        ("an empty file", ConnectorsFile::Taken(Vec::new())),
        (
            "a file that no longer reads alerts",
            ConnectorsFile::Taken(vec![connector("lab", "staging")]),
        ),
        (
            "the name in another environment",
            ConnectorsFile::Taken(vec![KnownConnector {
                feeds: vec!["alerts"],
                ..connector("lab", "prod")
            }]),
        ),
    ];
    for (what, file) in removed {
        let srv = spawn_server_with_connectors(file).await;
        found_slow(&srv).await;

        let (_, list) = get(&srv.base, "/api/alerts").await;

        let alert = &list["alerts"][0];
        assert_eq!(alert["state"], "unknown", "{what}: {list}");
        assert_eq!(alert["resolved_at_ns"], Value::Null, "{what}");
        assert!(alert["confirmed_ns"].is_i64(), "{what}");
        assert_eq!(alert["test"]["can_make"], false, "{what}");
        let why = alert["test"]["why_not"].as_str().unwrap();
        assert!(why.contains("can not tell if this alert ended"), "{why}");
        let to_do = alert["test"]["what_to_do"].as_str().unwrap();
        assert!(to_do.contains("\"lab\""), "{to_do}");
        assert_eq!(listed(&srv, "?state=open").await, 0, "{what}");
        assert_eq!(listed(&srv, "?state=past").await, 1, "{what}");
        // It started long before today, and only an open one is listed then.
        assert_eq!(listed(&srv, "?range=24h").await, 0, "{what}");
    }
}

#[tokio::test]
async fn an_alert_stays_open_while_its_connector_reads_and_when_the_file_was_refused() {
    for (what, file) in [
        ("a connector that reads", lab_reads_alerts()),
        ("a refused file", ConnectorsFile::NotTaken),
    ] {
        let srv = spawn_server_with_connectors(file).await;
        found_slow(&srv).await;

        let (_, list) = get(&srv.base, "/api/alerts").await;

        assert_eq!(list["alerts"][0]["state"], "open", "{what}: {list}");
        assert_eq!(listed(&srv, "?state=open&range=24h").await, 1, "{what}");
        assert_eq!(listed(&srv, "?state=past").await, 0, "{what}");
    }
}
