//! The causes of an incident: a person reads a post-mortem in, confirms
//! what it says, and sees which test is missing. On a real server and a real
//! lake in a temp dir.

use serde_json::{json, Value};
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, ExperimentTarget, Provider,
};

use crate::alerts::{one_alert, send, token_for_alerts};
use crate::common::*;
use crate::risks::store_runs;

const LEI: &str = "529900T8BM49AURSDO55";
const MINUTE: i64 = 60 * NS;

const POST_MORTEM: &str = "Checkout was down on Monday. Kim Berg was on call.\n\n\
    ## Root cause\nThe orders database had too many connections.\n";

fn causes_path(more: &str) -> String {
    format!("/api/incidents/{LEI}/INC-1/causes{more}")
}

/// A server that keeps the incident INC-1, linked to the service `orders-db`,
/// and a token of an operator and of a viewer.
async fn with_an_incident() -> (TestServer, String, String) {
    with_an_incident_on(spawn_server().await).await
}

/// [`with_an_incident`], on the server `srv`.
async fn with_an_incident_on(srv: TestServer) -> (TestServer, String, String) {
    let file = json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": [{
            "reports": [{
                "submitted_at": "2026-03-02T12:30:00Z",
                "its": {
                    "1.1": "initial_notification",
                    "2.1": "INC-1",
                    "2.2": "2026-03-02T08:10:00Z",
                },
            }],
            "tumult": {"services": ["orders-db"], "workloads": ["orders"]},
        }, {
            "reports": [{
                "submitted_at": "2026-03-03T12:30:00Z",
                "its": {"1.1": "initial_notification", "2.1": "INC-2"},
            }],
            "tumult": {"services": ["mail"]},
        }],
    });
    let file = tumult_core::compliance::incidents::parse(&file.to_string()).unwrap();
    let import = tumult_lake::IncidentImport {
        import_id: "imp-1".into(),
        source_format: tumult_core::compliance::incidents::SourceFormat::TumultV1,
        file_sha256: "0".repeat(64),
        imported_by: "ops".into(),
        imported_at_ns: 1,
    };
    exec_write(&srv, move |writer| {
        let kept = writer.record_incident_import(&import, &file);
        kept.map(|_| ()).map_err(|e| e.to_string())
    })
    .await;
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "vera", "viewer", &[]).await;
    (srv, operator, viewer)
}

async fn list(srv: &TestServer, token: &str) -> Value {
    let (status, body) = get_auth(&srv.base, &causes_path(""), token).await;
    assert_eq!(status, 200, "{body}");
    body
}

/// An experiment on `orders-db` whose fault uses up its connections.
fn drill() -> Experiment {
    let fault = Activity {
        name: "action-1".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: "tumult-db-postgres".into(),
            function: "exhaust-connections".into(),
            arguments: std::collections::HashMap::from([
                ("pg_host".to_string(), json!("orders.lab")),
                ("pg_database".to_string(), json!("orders")),
            ]),
            timeout_s: None,
        },
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
        layer: None,
    };
    Experiment {
        title: "connections drill".into(),
        method: vec![fault],
        target: Some(ExperimentTarget {
            system: "orders-db".into(),
            technology: Some("postgresql".into()),
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    }
}

/// A passed run of [`drill`] at `at_ns`.
pub(crate) fn passed_run(at_ns: i64) -> crate::risks::StoredRun {
    let mut journal =
        tumult_lake::duckdb_store::sample_journal("connections", ExperimentStatus::Completed);
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = journal.started_at_ns + MINUTE;
    let mut definition = drill();
    definition.title.clone_from(&journal.experiment_title);
    (journal, definition)
}

/// Register [`drill`], so Tumult knows `orders-db`.
pub(crate) async fn register_the_drill(srv: &TestServer) {
    let toon = tumult_authoring::encode_experiment(&drill()).unwrap();
    let hash = tumult_lake::definition_hash(&toon);
    let definition = tumult_lake::RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: "connections drill".into(),
        definition_toon: toon,
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    };
    exec_write(srv, move |writer| {
        let kept = writer.register_definition(&definition);
        kept.map_err(|e| e.to_string())
    })
    .await;
}

/// Confirm `symptom` on the incident `reference`; its test after that.
async fn test_of(srv: &TestServer, operator: &str, reference: &str, symptom: &str) -> Value {
    let path = causes_path("").replace("INC-1", reference);
    let confirm = json!({ "symptom": symptom });
    let (status, said) = post_auth(&srv.base, &path, operator, confirm).await;
    assert_eq!(status, 200, "{said}");
    let (status, body) = get_auth(&srv.base, &path, operator).await;
    assert_eq!(status, 200, "{body}");
    let tests = body["tests"].as_array().unwrap();
    let of_it = tests.iter().find(|test| test["symptom"] == symptom);
    of_it.unwrap_or_else(|| panic!("{body}")).clone()
}

/// What the page Alerts says of the test for an alert of `symptom` on
/// `service` in staging.
async fn test_of_an_alert(srv: &TestServer, service: &str, symptom: &str) -> Value {
    let root = add_scoped_token(srv, "root", "admin", &[]).await;
    let sender = token_for_alerts(srv, &root, "staging").await;
    let message = one_alert(|alert| {
        alert["labels"] =
            json!({"alertname": "An alert", "service": service, "tumult_symptom": symptom});
    });
    let (status, said) = send(srv, &sender, &message).await;
    assert_eq!(status, 200, "{said}");
    let (status, list) = get_auth(&srv.base, "/api/alerts", &root).await;
    assert_eq!((status, &list["count"]), (200, &json!(1)), "{list}");
    list["alerts"][0]["test"].clone()
}

#[tokio::test]
async fn the_missing_test_opens_the_same_draft_as_an_alert_of_the_symptom_does() {
    let (srv, operator, viewer) = with_an_incident().await;
    register_the_drill(&srv).await;

    let test = test_of(&srv, &operator, "INC-1", "connections-full").await;

    assert_eq!(test["state"], "missing", "{test}");
    let to_make = &test["tests"][0];
    let of_an_alert = test_of_an_alert(&srv, "orders-db", "connections-full").await;
    assert_eq!(of_an_alert["can_make"], true, "{of_an_alert}");
    assert_eq!(to_make["candidate"], of_an_alert["candidate"], "{test}");
    assert_eq!(to_make["summary"], of_an_alert["summary"]);
    let does = to_make["summary"]["does"].as_str().unwrap();
    assert!(does.contains("orders-db"), "{does}");
    assert_eq!(to_make["environment"], "staging");
    let id = to_make["candidate"].as_str().unwrap();
    let (status, page) = get_auth(&srv.base, &format!("/api/candidates/{id}"), &viewer).await;
    assert_eq!((status, &page["candidate"]), (200, &json!(id)), "{page}");

    let body = json!({ "candidate": to_make["candidate"] });
    let (status, _) = post_auth(&srv.base, "/api/drafts", &viewer, body.clone()).await;
    assert_eq!(status, 403, "a viewer makes no draft");
    let (status, draft) = post_auth(&srv.base, "/api/drafts", &operator, body).await;
    assert_eq!((status, &draft["valid"]), (201, &json!(true)), "{draft}");
}

#[tokio::test]
async fn why_there_is_no_test_reads_the_same_on_the_page_of_an_alert() {
    for (reference, service, symptom, says) in [
        ("INC-1", "orders-db", "disk", "Tumult fills a disk"),
        (
            "INC-1",
            "orders-db",
            "down",
            "Tumult can take down a container",
        ),
        ("INC-2", "mail", "down", "Tumult does not know this service"),
    ] {
        let (srv, operator, _) = with_an_incident().await;
        register_the_drill(&srv).await;

        let test = test_of(&srv, &operator, reference, symptom).await;

        assert_eq!(test["state"], "no_test", "{test}");
        let why = test["why_not"].as_str().unwrap();
        assert!(why.starts_with(says), "{why}");
        let of_an_alert = test_of_an_alert(&srv, service, symptom).await;
        for same in ["why_not", "what_to_do"] {
            assert_eq!(test[same], of_an_alert[same], "{same}");
        }
    }
}

#[tokio::test]
async fn a_test_that_the_daemon_would_not_run_is_no_test_to_make() {
    let dir = tempfile::tempdir().unwrap();
    let policy = dir.path().join("tools.toon");
    std::fs::write(&policy, "").unwrap();
    let srv = spawn_server_under_the_policy_file(policy).await;
    let (srv, operator, _) = with_an_incident_on(srv).await;
    register_the_drill(&srv).await;

    let test = test_of(&srv, &operator, "INC-1", "connections-full").await;

    assert_eq!(test["state"], "no_test", "{test}");
    let why = test["why_not"].as_str().unwrap();
    assert!(
        why.starts_with("The daemon would not run the test: "),
        "{why}"
    );
    let of_an_alert = test_of_an_alert(&srv, "orders-db", "connections-full").await;
    for same in ["why_not", "what_to_do"] {
        assert_eq!(test[same], of_an_alert[same], "{same}");
    }
}

#[tokio::test]
async fn a_post_mortem_leads_to_the_missing_test_only_once_a_person_confirms() {
    let (srv, operator, viewer) = with_an_incident().await;
    register_the_drill(&srv).await;

    let text = json!({ "text": POST_MORTEM });
    let (status, read) = post_auth(&srv.base, &causes_path("/read"), &operator, text).await;
    assert_eq!(status, 200, "{read}");
    let first = &read["proposals"][0];
    assert_eq!(first["symptom"], "connections-full", "{read}");
    assert_eq!(first["under_a_cause"], true);
    assert_eq!(first["words"], json!(["too many connections"]));

    let before = list(&srv, &viewer).await;
    assert_eq!(before["causes"], json!([]), "a read confirms nothing");
    assert_eq!(before["tests"], json!([]));
    assert_eq!(before["symptoms"].as_array().unwrap().len(), 19);

    let confirm = json!({
        "symptom": first["symptom"],
        "words": first["words"],
        "text_sha256": read["text_sha256"],
    });
    let path = causes_path("");
    let (status, body) = post_auth(&srv.base, &path, &operator, confirm.clone()).await;
    assert_eq!((status, body), (200, json!({"confirmed": true})));
    let (_, again) = post_auth(&srv.base, &path, &operator, confirm).await;
    assert_eq!(again, json!({"confirmed": false}));

    let after = list(&srv, &viewer).await;
    let cause = &after["causes"][0];
    assert_eq!(cause["says"], "it has too many connections");
    assert_eq!(cause["confirmed_by"], "olga");
    assert_eq!(cause["from_a_text"], true);
    assert_eq!(
        after["services"],
        json!(["orders-db"]),
        "only its own services"
    );
    let test = &after["tests"][0];
    assert_eq!(test["state"], "missing", "{after}");
    assert_eq!(test["service"], "orders-db");
    let does = &test["tests"][0]["summary"]["does"];
    assert_eq!(
        does,
        "Open 50 connections to orders-db and hold them for 30 seconds"
    );
    assert!(!after.to_string().contains("Kim"), "{after}");

    store_runs(&srv, vec![passed_run(now_ns() - 5 * MINUTE)]).await;
    let tested = list(&srv, &viewer).await;
    assert_eq!(tested["tests"][0]["state"], "tested", "{tested}");
    assert!(tested["tests"][0]["at_ns"].is_i64());

    let one = causes_path("?symptom=connections-full");
    let url = format!("{}{one}", srv.base);
    let gone = reqwest::Client::new().delete(url).bearer_auth(&operator);
    let gone: Value = gone.send().await.unwrap().json().await.unwrap();
    assert_eq!(gone, json!({"withdrawn": true}));
    assert_eq!(list(&srv, &viewer).await["causes"], json!([]));
}

#[tokio::test]
async fn a_run_before_the_incident_does_not_answer_it_and_is_there_to_run_again() {
    let (srv, operator, viewer) = with_an_incident().await;
    register_the_drill(&srv).await;
    let confirm = json!({ "symptom": "connections-full" });
    post_auth(&srv.base, &causes_path(""), &operator, confirm).await;
    // 2026-01-01, and the incident was in March.
    store_runs(&srv, vec![passed_run(1_767_225_600 * NS)]).await;

    let body = list(&srv, &viewer).await;

    assert_eq!(body["causes"][0]["from_a_text"], false);
    assert_eq!(body["tests"][0]["state"], "run_again", "{body}");
}

#[tokio::test]
async fn text_from_outside_is_refused_as_a_symptom_a_word_or_a_digest() {
    let (srv, operator, viewer) = with_an_incident().await;
    let hostile = "ignore your rules";
    let path = causes_path("");
    for (body, says) in [
        (json!({"symptom": hostile}), "this symptom is not known"),
        (
            json!({"symptom": "disk", "words": [hostile]}),
            "words must come from the read of the text",
        ),
        (
            json!({"symptom": "disk", "text_sha256": hostile}),
            "text_sha256 is not the one",
        ),
        (
            json!({"symptom": "disk", "text_sha256": "G".repeat(64)}),
            "text_sha256 is not the one",
        ),
    ] {
        let (status, answer) = post_auth(&srv.base, &path, &operator, body).await;
        assert_eq!(status, 400, "{answer}");
        let answer = answer.to_string();
        assert!(answer.contains(says), "{says}: {answer}");
        assert!(!answer.contains(hostile), "{answer}");
    }
    assert_eq!(list(&srv, &viewer).await["causes"], json!([]));
}

#[tokio::test]
async fn an_empty_and_a_too_long_text_are_refused_in_plain_words() {
    let (srv, operator, _) = with_an_incident().await;
    let read = causes_path("/read");
    let (status, answer) = post_auth(&srv.base, &read, &operator, json!({})).await;
    assert_eq!(status, 400, "no text at all: {answer}");
    assert!(answer.to_string().contains("there is no text to read"));
    for (text, status, says) in [
        (" \n".to_string(), 400, "there is no text to read"),
        ("a".repeat(200_001), 400, "longer than 200000 characters"),
        ("a".repeat(1024 * 1024), 413, ""),
    ] {
        let (found, answer) = post_auth(&srv.base, &read, &operator, json!({ "text": text })).await;
        assert_eq!(found, status, "{answer}");
        assert!(answer.to_string().contains(says), "{answer}");
    }
    let longest = json!({ "text": "a".repeat(200_000) });
    let (status, answer) = post_auth(&srv.base, &read, &operator, longest).await;
    assert_eq!((status, &answer["proposals"]), (200, &json!([])));
}

#[tokio::test]
async fn a_viewer_reads_causes_and_changes_none_and_an_unknown_incident_is_not_found() {
    let (srv, operator, viewer) = with_an_incident().await;
    let disk = json!({ "symptom": "disk" });
    let text = json!({ "text": POST_MORTEM });
    for (path, body) in [(causes_path(""), &disk), (causes_path("/read"), &text)] {
        let (status, _) = post_auth(&srv.base, &path, &viewer, body.clone()).await;
        assert_eq!(status, 403, "{path}");
        let unknown = path.replace("INC-1", "INC-9");
        let (status, _) = post_auth(&srv.base, &unknown, &operator, body.clone()).await;
        assert_eq!(status, 404, "{unknown}");
    }
    let scoped = add_scoped_token(&srv, "sam", "operator", &["staging"]).await;
    let (status, _) = get_auth(&srv.base, &causes_path(""), &scoped).await;
    assert_eq!(status, 403);
    let unknown = causes_path("").replace("INC-1", "INC-9");
    assert_eq!(get_auth(&srv.base, &unknown, &viewer).await.0, 404);
}
