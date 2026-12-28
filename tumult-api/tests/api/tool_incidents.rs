//! The incidents that a connector read from an incident tool, over the API:
//! apart from those of a legal entity, with the test each leads to, and with
//! no word of them for a Viewer. Each test has a real server on a real lake
//! in a temp dir.

use serde_json::{json, Value};
use tumult_lake::{
    IncidentSource, IncidentStatus, OutsideFacts, OutsideRead, PostMortem, RegisteredDefinition,
    ToolIncident,
};

use crate::alerts::{one_alert, send, token_for_alerts};
use crate::common::*;
use crate::connectors::feed;
use crate::drafts::redis;

const T0: i64 = 1_795_000_000 * NS;
const PAGER: &str = "/api/incidents/tool:pager";

/// The incident `reference` with the title `title` on `cache`.
fn incident(reference: &str, title: &str) -> ToolIncident {
    ToolIncident {
        reference: reference.into(),
        title: title.into(),
        status: IncidentStatus::Over,
        severity: Some("P1".into()),
        link: Some(format!("https://team.pager.example/incidents/{reference}")),
        services: vec!["cache".into()],
        started_at_ns: T0,
        ended_at_ns: Some(T0 + 60 * NS),
        changed_at_ns: T0 + 90 * NS,
        post_mortem: PostMortem::Text("## Cause\n<script>alert(1)</script>".into()),
    }
}

/// Keep `seen` as the connector `pager` of staging read them.
async fn read(srv: &TestServer, seen: Vec<ToolIncident>) {
    let facts = OutsideFacts::Incidents {
        source: IncidentSource::PagerDuty,
        seen,
        asked: Vec::new(),
    };
    let read = OutsideRead {
        seen_ns: T0 + 120 * NS,
        asked_ns: T0 + 120 * NS,
        facts,
    };
    let mut feed = feed("incidents");
    feed.connector = "pager".into();
    exec_write(srv, move |writer| {
        writer
            .keep_outside(&feed, Some(&read))
            .map_err(|e| e.to_string())
    })
    .await;
}

/// A server that knows the Redis server `cache` of staging, with a token of
/// an admin, an operator and a viewer.
async fn lab() -> (TestServer, String, String, String) {
    let srv = spawn_server_in(Some("dev")).await;
    let toon = redis("staging");
    let hash = tumult_lake::definition_hash(&toon);
    let definition = RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: "cache drill".into(),
        definition_toon: toon,
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    };
    exec_write(&srv, move |writer| {
        writer
            .register_definition(&definition)
            .map_err(|e| e.to_string())
    })
    .await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "vera", "viewer", &[]).await;
    (srv, root, operator, viewer)
}

async fn get(srv: &TestServer, path: &str, token: &str) -> Value {
    let (status, body) = get_auth(&srv.base, path, token).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

#[tokio::test]
async fn an_incident_of_a_tool_is_in_the_list_apart_with_the_test_it_leads_to() {
    let (srv, _, operator, _) = lab().await;
    read(&srv, vec![incident("P1", "Cache is down")]).await;

    let list = get(&srv, "/api/incidents", &operator).await;

    // No legal entity reported it, so none has it.
    assert_eq!(
        (&list["lei"], &list["incidents"]),
        (&Value::Null, &json!([]))
    );
    assert_eq!(list["from_tools"]["truncated"], false);
    let one = &list["from_tools"]["incidents"][0];
    assert_eq!(one["lei"], "tool:pager");
    assert_eq!(
        (&one["connector"], &one["tool"]),
        (&json!("pager"), &json!("PagerDuty"))
    );
    assert_eq!(
        (&one["reference"], &one["title"]),
        (&json!("P1"), &json!("Cache is down"))
    );
    assert_eq!(
        (&one["environment"], &one["status"]),
        (&json!("staging"), &json!("over"))
    );
    assert_eq!(one["severity"], "P1");
    assert_eq!(one["link"], "https://team.pager.example/incidents/P1");
    assert_eq!(one["started_at"], "2026-11-18T11:06:40Z");
    assert_eq!(one["ended_at"], "2026-11-18T11:07:40Z");
    assert_eq!(one["changed_at"], "2026-11-18T11:08:10Z");
    assert_eq!(one["first_seen_at"], "2026-11-18T11:08:40Z");
    assert_eq!(one["links"][0]["target"], "cache");
    assert!(
        one.get("post_mortem").is_none(),
        "the list has no long text"
    );
    let test = &one["test"];
    assert_eq!(test["can_make"], true, "{test}");

    let suggestions = get(&srv, "/api/alerts/suggestions", &operator).await;
    let suggestion = &suggestions["suggestions"][0];
    assert_eq!(suggestion["id"], test["suggestion"]);
    assert_eq!(suggestion["test"]["candidate"], test["candidate"]);
    let came = &suggestion["alerts"];
    assert_eq!(
        (&came["alerts"], &came["incidents"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(
        came["incidents_named"],
        json!([{"owner": "tool:pager", "reference": "P1"}])
    );
}

#[tokio::test]
async fn an_alert_and_an_incident_of_the_same_trouble_lead_to_one_suggestion() {
    let (srv, root, operator, _) = lab().await;
    read(&srv, vec![incident("P1", "Cache is down")]).await;
    let sender = token_for_alerts(&srv, &root, "staging").await;
    let message = one_alert(|alert| {
        alert["labels"] = json!({"alertname": "CacheDown", "service": "cache"});
        alert["startsAt"] = json!("2026-11-18T11:06:40Z");
    });
    let (status, said) = send(&srv, &sender, &message).await;
    assert_eq!(status, 200, "{said}");

    let suggestions = get(&srv, "/api/alerts/suggestions", &operator).await;
    assert_eq!(suggestions["total"], 1, "{suggestions}");
    let alerts = get(&srv, "/api/alerts", &operator).await;
    let incidents = get(&srv, "/api/incidents", &operator).await;
    assert_eq!(
        alerts["alerts"][0]["test"],
        incidents["from_tools"]["incidents"][0]["test"]
    );
}

#[tokio::test]
async fn a_viewer_reads_no_text_of_an_incident_of_a_tool() {
    let (srv, _, operator, viewer) = lab().await;
    read(&srv, vec![incident("P1", "Cache is down")]).await;
    let path = format!("{PAGER}/P1");

    let full = get(&srv, &path, &operator).await;
    assert_eq!(
        (&full["view"], &full["lei"]),
        (&json!("full"), &json!("tool:pager"))
    );
    let one = &full["tool_incident"];
    assert_eq!(one["title"], "Cache is down");
    assert_eq!(one["post_mortem"], "## Cause\n<script>alert(1)</script>");

    for path in [path.as_str(), "/api/incidents", "/api/alerts/suggestions"] {
        let text = get(&srv, path, &viewer).await.to_string();
        assert!(text.contains("P1"), "{path}: {text}");
        for word in ["Cache is down", "script", "post_mortem"] {
            assert!(!text.contains(word), "{path} {word}: {text}");
        }
    }
    // An incident belongs to no one environment for this page.
    let scoped = add_scoped_token(&srv, "sven", "operator", &["staging"]).await;
    assert_eq!(get_auth(&srv.base, &path, &scoped).await.0, 403);
}

#[tokio::test]
async fn a_person_links_an_incident_to_the_service_that_tumult_knows() {
    let (srv, _, operator, _) = lab().await;
    let elsewhere = ToolIncident {
        services: Vec::new(),
        ..incident("P1", "Cache is down")
    };
    read(&srv, vec![elsewhere]).await;
    let path = format!("{PAGER}/P1");
    let test = get(&srv, &path, &operator).await["tool_incident"]["test"].clone();
    assert_eq!(test["why_not"], "The incident is linked to no service.");
    assert!(test["what_to_do"].as_str().unwrap().contains("add a link"));

    for service in ["unknown", "cache"] {
        let link = json!({"kind": "service", "target": service});
        let links = format!("{path}/links");
        let (status, body) = post_auth(&srv.base, &links, &operator, link).await;
        assert_eq!((status, &body["added"]), (200, &json!(true)), "{body}");
    }

    let one = get(&srv, &path, &operator).await["tool_incident"].clone();
    assert_eq!(
        one["test"]["can_make"], true,
        "the service that has one: {one}"
    );
    assert_eq!(one["links"][1]["added_by"], "olga");
}

#[tokio::test]
async fn an_incident_that_leads_to_no_test_says_why_and_what_to_do() {
    let (srv, _, operator, _) = lab().await;
    let on = |reference: &str, title: &str, service: &str| ToolIncident {
        services: vec![service.into()],
        ..incident(reference, title)
    };
    read(
        &srv,
        vec![
            on("ODD", "Something odd", "cache"),
            on("ELSEWHERE", "It is down", "mail"),
            incident("BACK", "Cache hangs"),
        ],
    )
    .await;
    read(
        &srv,
        vec![ToolIncident {
            status: IncidentStatus::Withdrawn,
            ..incident("BACK", "Cache hangs")
        }],
    )
    .await;
    let why = |reference: &'static str| {
        let (srv, operator) = (&srv, &operator);
        async move {
            let one = get(srv, &format!("{PAGER}/{reference}"), operator).await;
            let test = &one["tool_incident"]["test"];
            assert_eq!(test["can_make"], false, "{test}");
            assert!(!test["what_to_do"].as_str().unwrap().is_empty());
            test["why_not"].as_str().unwrap().to_owned()
        }
    };
    assert!(why("ODD").await.contains("does not know from the title"));
    assert!(why("ELSEWHERE")
        .await
        .contains("does not know this service"));
    assert!(why("BACK").await.contains("says that it was no incident"));
}

#[tokio::test]
async fn an_incident_that_is_not_there_is_told_with_its_connector() {
    let (srv, _, operator, _) = lab().await;
    let (status, body) = get_auth(&srv.base, &format!("{PAGER}/P9"), &operator).await;
    assert_eq!(status, 404);
    let said = body.to_string();
    assert!(
        said.contains("no incident 'P9' of the connector pager"),
        "{said}"
    );
    let list = get(&srv, "/api/incidents", &operator).await;
    assert_eq!(
        list["from_tools"],
        json!({"incidents": [], "truncated": false})
    );
}

#[tokio::test]
async fn the_list_has_the_two_hundred_newest_incidents_of_tools() {
    let (srv, _, operator, _) = lab().await;
    let many = |count: i64| -> Vec<ToolIncident> {
        (0..count)
            .map(|n| ToolIncident {
                started_at_ns: T0 + n,
                ended_at_ns: None,
                post_mortem: PostMortem::NotRead,
                ..incident(&format!("P{n}"), "Cache is down")
            })
            .collect()
    };
    read(&srv, many(200)).await;
    let list = get(&srv, "/api/incidents", &operator).await;
    assert_eq!(list["from_tools"]["truncated"], false);
    read(&srv, many(201)).await;
    let list = get(&srv, "/api/incidents", &operator).await;
    let found = list["from_tools"]["incidents"].as_array().unwrap();
    assert_eq!(
        (found.len(), &list["from_tools"]["truncated"]),
        (200, &json!(true))
    );
    assert_eq!(found[0]["reference"], "P200");
    assert_eq!(found[0]["ended_at"], Value::Null);
}
