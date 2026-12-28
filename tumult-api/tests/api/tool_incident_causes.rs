//! What went wrong in an incident that a connector read: a person confirms it
//! from the post-mortem that Tumult keeps, and sees which test is missing. On
//! a real server and a real lake in a temp dir.

use serde_json::{json, Value};
use tumult_api::ConnectorsFile;
use tumult_lake::{IncidentStatus, PostMortem, ToolIncident};

use crate::common::*;
use crate::incident_causes::{passed_run, register_the_drill};
use crate::risks::store_runs;
use crate::tool_incidents::{incident, lab, lab_with, open, read, PAGER, T0};

const MINUTE: i64 = 60 * NS;

const POST_MORTEM: &str = "Kim looked at the graphs.\n\n\
    ## Root cause\nThe orders database had too many connections.\n";

/// The incident `reference` on `orders-db`, over at minute 1.
fn on_orders(reference: &str) -> ToolIncident {
    ToolIncident {
        services: vec!["orders-db".into()],
        post_mortem: PostMortem::Text(POST_MORTEM.into()),
        ..incident(reference, "Orders trouble at Acme")
    }
}

fn causes_of(reference: &str) -> String {
    format!("{PAGER}/{reference}/causes")
}

fn read_of(reference: &str) -> String {
    format!("{}/read", causes_of(reference))
}

async fn causes(srv: &TestServer, reference: &str, token: &str) -> Value {
    let (status, body) = get_auth(&srv.base, &causes_of(reference), token).await;
    assert_eq!(status, 200, "{reference}: {body}");
    body
}

async fn confirm(srv: &TestServer, reference: &str, token: &str) {
    let by_hand = json!({ "symptom": "connections-full" });
    let (status, said) = post_auth(&srv.base, &causes_of(reference), token, by_hand).await;
    assert_eq!((status, said), (200, json!({"confirmed": true})));
}

#[tokio::test]
async fn the_kept_post_mortem_leads_to_the_missing_test_and_nobody_sends_it() {
    let (srv, _, operator, viewer) = lab().await;
    register_the_drill(&srv).await;
    read(&srv, vec![on_orders("P1")]).await;

    let (status, found) = post_auth(&srv.base, &read_of("P1"), &operator, json!({})).await;

    assert_eq!(status, 200, "{found}");
    let first = &found["proposals"][0];
    assert_eq!(first["symptom"], "connections-full");
    assert_eq!(
        first["sentence"],
        "The orders database had too many connections."
    );
    assert!(!found.to_string().contains("Kim"), "{found}");
    let before = causes(&srv, "P1", &viewer).await;
    assert_eq!(before["causes"], json!([]), "a read confirms nothing");

    let answer = json!({
        "symptom": first["symptom"],
        "words": first["words"],
        "text_sha256": found["text_sha256"],
    });
    let (status, said) = post_auth(&srv.base, &causes_of("P1"), &operator, answer).await;
    assert_eq!((status, said), (200, json!({"confirmed": true})));

    let after = causes(&srv, "P1", &viewer).await;
    assert_eq!(after["causes"][0]["from_a_text"], true, "{after}");
    assert_eq!(after["services"], json!(["orders-db"]));
    assert_eq!(after["tests"][0]["state"], "missing", "{after}");
    let id = after["tests"][0]["tests"][0]["candidate"].as_str().unwrap();
    let (status, page) = get_auth(&srv.base, &format!("/api/candidates/{id}"), &viewer).await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(after["no_test"], Value::Null);
}

#[tokio::test]
async fn a_text_that_a_person_sends_is_read_in_the_place_of_the_kept_one() {
    let (srv, _, operator, _) = lab().await;
    read(&srv, vec![on_orders("P1")]).await;

    let text = json!({ "text": "The disk was full." });
    let (status, found) = post_auth(&srv.base, &read_of("P1"), &operator, text).await;

    assert_eq!(status, 200, "{found}");
    let proposals = found["proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1, "{found}");
    assert_eq!(proposals[0]["symptom"], "disk");
}

#[tokio::test]
async fn without_a_kept_post_mortem_the_read_says_what_to_do() {
    let (srv, _, operator, _) = lab().await;
    let none = ToolIncident {
        post_mortem: PostMortem::None,
        ..on_orders("P1")
    };
    read(&srv, vec![none]).await;

    let (status, said) = post_auth(&srv.base, &read_of("P1"), &operator, json!({})).await;

    assert_eq!(status, 400);
    let said = said.to_string();
    assert!(
        said.contains("there is no text to read. Paste the post-mortem"),
        "{said}"
    );
}

#[tokio::test]
async fn a_viewer_reads_no_word_of_the_text_by_its_causes_and_no_log_has_one() {
    let (srv, _, operator, viewer) = lab().await;
    register_the_drill(&srv).await;
    read(&srv, vec![on_orders("P1")]).await;
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::TRACE);

    let (status, refused) = post_auth(&srv.base, &read_of("P1"), &viewer, json!({})).await;
    assert_eq!(status, 403, "{refused}");
    let (status, found) = post_auth(&srv.base, &read_of("P1"), &operator, json!({})).await;
    assert_eq!(status, 200, "{found}");
    let wrong = json!({"text": 7});
    let (status, wrong) = post_auth(&srv.base, &read_of("P1"), &operator, wrong).await;
    assert_eq!(status, 422, "{wrong}");
    confirm(&srv, "P1", &operator).await;
    let seen = causes(&srv, "P1", &viewer).await;

    let logs = capture.snapshot();
    assert_eq!(logs.named("incidents.causes.read").len(), 1, "{}", logs.raw);
    for (what, text) in [
        ("the refusal", refused.to_string()),
        ("an error", wrong.to_string()),
        ("the causes", seen.to_string()),
        ("the log", logs.raw.clone()),
    ] {
        for word in ["Kim", "orders database", "Acme"] {
            assert!(!text.contains(word), "{what} has {word}: {text}");
        }
    }
    let digest = found["text_sha256"].as_str().unwrap();
    assert!(!logs.raw.contains(digest), "{}", logs.raw);
}

#[tokio::test]
async fn a_test_counts_only_when_it_ran_after_the_incident_was_over() {
    let (srv, _, operator, viewer) = lab().await;
    register_the_drill(&srv).await;
    let over = |reference: &str, ended: Option<i64>, changed: i64| ToolIncident {
        ended_at_ns: ended.map(|minute| T0 + minute * MINUTE),
        changed_at_ns: T0 + changed * MINUTE,
        ..on_orders(reference)
    };
    let still_open = ToolIncident {
        services: vec!["orders-db".into()],
        ..open("OPEN", "Orders trouble at Acme")
    };
    read(
        &srv,
        vec![
            over("BEFORE", Some(5), 90),
            over("AFTER", Some(30), 90),
            // The tool gives no end: it was over at its last change at the latest.
            over("NO-END-BEFORE", None, 5),
            over("NO-END-AFTER", None, 30),
            still_open,
        ],
    )
    .await;
    store_runs(&srv, vec![passed_run(T0 + 10 * MINUTE)]).await;

    for (reference, state) in [
        ("BEFORE", "tested"),
        ("AFTER", "run_again"),
        ("NO-END-BEFORE", "tested"),
        ("NO-END-AFTER", "run_again"),
        ("OPEN", "run_again"),
    ] {
        confirm(&srv, reference, &operator).await;
        let body = causes(&srv, reference, &viewer).await;
        assert_eq!(body["tests"][0]["state"], state, "{reference}: {body}");
        assert_eq!(body["no_test"], Value::Null, "{reference}");
    }
}

#[tokio::test]
async fn an_incident_that_nobody_reads_any_more_keeps_its_causes_and_leads_to_no_test() {
    let (srv, _, operator, viewer) = lab_with(ConnectorsFile::None).await;
    register_the_drill(&srv).await;
    let unread = ToolIncident {
        services: vec!["orders-db".into()],
        ..open("P1", "Orders trouble at Acme")
    };
    read(&srv, vec![unread]).await;

    confirm(&srv, "P1", &operator).await;

    let body = causes(&srv, "P1", &viewer).await;
    assert_eq!(body["causes"][0]["symptom"], "connections-full");
    assert_eq!(body["tests"], json!([]), "{body}");
    let page = get_auth(&srv.base, &format!("{PAGER}/P1"), &viewer).await.1;
    let of_the_title = &page["tool_incident"]["test"];
    for same in ["why_not", "what_to_do"] {
        assert_eq!(body["no_test"][same], of_the_title[same], "{same}");
    }
    let why = body["no_test"]["why_not"].as_str().unwrap();
    assert!(why.contains("can not tell if this incident ended"), "{why}");
}

#[tokio::test]
async fn a_cause_stays_when_the_tool_takes_the_incident_back_and_only_a_person_removes_it() {
    let (srv, _, operator, viewer) = lab().await;
    register_the_drill(&srv).await;
    read(&srv, vec![on_orders("P1")]).await;
    confirm(&srv, "P1", &operator).await;
    let back = ToolIncident {
        status: IncidentStatus::Withdrawn,
        ..on_orders("P1")
    };
    read(&srv, vec![back]).await;

    let body = causes(&srv, "P1", &viewer).await;
    assert_eq!(body["causes"][0]["confirmed_by"], "olga", "{body}");
    assert_eq!(body["tests"], json!([]));
    let why = body["no_test"]["why_not"].as_str().unwrap();
    assert!(why.contains("Its tool took it back"), "{why}");

    // There is nothing left to read, and nothing new to confirm.
    let disk = json!({ "symptom": "disk" });
    let pasted = json!({ "text": "The disk was full." });
    for (path, sent) in [
        (read_of("P1"), json!({})),
        (read_of("P1"), pasted),
        (causes_of("P1"), disk),
    ] {
        let (status, said) = post_auth(&srv.base, &path, &operator, sent).await;
        assert_eq!(status, 409, "{path}: {said}");
        let said = said.to_string();
        assert!(said.contains("Its tool took it back"), "{said}");
    }

    let url = format!("{}{}?symptom=connections-full", srv.base, causes_of("P1"));
    let gone = reqwest::Client::new().delete(url).bearer_auth(&operator);
    let gone: Value = gone.send().await.unwrap().json().await.unwrap();
    assert_eq!(gone, json!({"withdrawn": true}));
    assert_eq!(causes(&srv, "P1", &viewer).await["causes"], json!([]));

    // An incident that its tool shows again takes causes again.
    read(&srv, vec![on_orders("P1")]).await;
    confirm(&srv, "P1", &operator).await;
}

#[tokio::test]
async fn an_unknown_incident_of_a_tool_is_told_with_its_connector_on_each_route() {
    let (srv, _, operator, _) = lab().await;
    let symptom = json!({ "symptom": "disk" });
    let mut answers = vec![get_auth(&srv.base, &causes_of("P9"), &operator).await];
    for (path, sent) in [(read_of("P9"), json!({})), (causes_of("P9"), symptom)] {
        answers.push(post_auth(&srv.base, &path, &operator, sent).await);
    }
    let url = format!("{}{}?symptom=disk", srv.base, causes_of("P9"));
    let removed = reqwest::Client::new().delete(url).bearer_auth(&operator);
    let removed = removed.send().await.unwrap();
    answers.push((removed.status().as_u16(), removed.json().await.unwrap()));

    for (status, body) in answers {
        assert_eq!(status, 404, "{body}");
        let said = body.to_string();
        assert!(
            said.contains("no incident 'P9' of the connector pager"),
            "{said}"
        );
    }
}
