use crate::common::*;
use crate::gamedays::{EXP_A, EXP_B};
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// New run and Schedules offer only the definitions the run queue can run. A
// GameDay is a campaign of runs that starts on its own page.

const CAMPAIGN: &str = "
title: review campaign
description: two steps as one campaign

experiments[2]:
  - path: a.toon
    compliance_maps[0]:
  - path: b.toon
    compliance_maps[0]:
";

/// An admin, an operator and a viewer; returns their bearer tokens.
async fn people(srv: &TestServer) -> (String, String, String) {
    for (name, role) in [("root", "admin"), ("olga", "operator"), ("vicky", "viewer")] {
        add_user(srv, name, &format!("{name}-password-1"), role, false).await;
    }
    let (admin, _) = add_token(srv, "u-root", "t-root").await;
    let (operator, _) = add_token(srv, "u-olga", "t-olga").await;
    let (viewer, _) = add_token(srv, "u-vicky", "t-vicky").await;
    (admin, operator, viewer)
}

/// Register the campaign as `token`; returns the id of the GameDay and the
/// ids of its two steps.
async fn register_campaign(base: &str, token: &str) -> (String, Vec<String>) {
    let (status, body) = post_auth(
        base,
        "/api/gamedays/validate",
        token,
        json!({"toon": CAMPAIGN, "experiments": {"a.toon": EXP_A, "b.toon": EXP_B}}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let steps = body["experiments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["registry_id"].as_str().unwrap().to_string())
        .collect();
    let gameday = body["gameday_registry_id"].as_str().unwrap().to_string();
    (gameday, steps)
}

/// The ids of the definitions `GET /api/registry` offers to `token`.
async fn offered(base: &str, token: &str) -> Vec<String> {
    let (status, body) = get_auth(base, "/api/registry", token).await;
    assert_eq!(status, 200, "{body}");
    let ids: Vec<String> = body["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(body["count"], json!(ids.len()), "{body}");
    ids
}

#[tokio::test]
async fn the_registry_offers_the_steps_of_a_gameday_but_not_the_gameday() {
    let srv = spawn_server().await;
    let (admin, _, viewer) = people(&srv).await;
    let (gameday, steps) = register_campaign(&srv.base, &admin).await;

    for token in [&admin, &viewer] {
        let ids = offered(&srv.base, token).await;
        assert!(!ids.contains(&gameday), "{ids:?}");
        for step in &steps {
            assert!(ids.contains(step), "{ids:?}");
        }
    }
}

/// The refusal of a GameDay: a 422 in the JSON error shape that says what
/// it is and where it starts.
fn assert_gameday_refusal(status: u16, body: &Value, gameday: &str) {
    assert_eq!(status, 422, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("GameDay"), "{body}");
    assert!(error.contains(&format!("/gamedays/{gameday}")), "{body}");
    assert!(!error.contains("parse"), "{body}");
}

#[tokio::test]
async fn a_run_a_dry_run_or_a_schedule_of_a_gameday_is_refused_with_its_page() {
    let srv = spawn_server().await;
    let (admin, operator, _) = people(&srv).await;
    let (gameday, steps) = register_campaign(&srv.base, &admin).await;

    let asks = [
        (
            "/api/runs/dry-run",
            json!({"registry_id": gameday, "env": "dev"}),
        ),
        ("/api/runs", json!({"registry_id": gameday, "env": "dev"})),
        (
            "/api/schedules",
            json!({"name": "hourly campaign", "registry_id": gameday, "interval_s": 3600}),
        ),
    ];
    for (path, body) in asks {
        let (status, answer) = post_auth(&srv.base, path, &operator, body).await;
        assert_gameday_refusal(status, &answer, &gameday);
    }

    // A step of the campaign is an experiment the queue runs as usual.
    let (status, body) = post_auth(
        &srv.base,
        "/api/runs/dry-run",
        &operator,
        json!({"registry_id": steps[0], "env": "dev"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
}
