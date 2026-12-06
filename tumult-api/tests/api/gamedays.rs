use crate::common::*;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// /api/gamedays* — GameDay registration and inspection (campaign execution
// lands separately)

pub(crate) const EXP_A: &str = "
title: campaign step A
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: rollback-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

pub(crate) const EXP_B: &str = "
title: campaign step B
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: rollback-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

const GAMEDAY: &str = "
title: smoke campaign
description: two-step drill
tags[1]: demo

regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: Art. 25
      description: scenario testing
      evidence: quarterly gameday

experiments[2]:
  - path: a.toon
    compliance_maps[1]: Art. 25
  - path: b.toon
    compliance_maps[0]:

scoring:
  pass_threshold: 0.75
  mttr_target_s: 30.0
  recovery_required: true
";

async fn validate_gameday(base: &str, toon: &str, experiments: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/gamedays/validate"))
        .json(&json!({"toon": toon, "experiments": experiments}))
        .send()
        .await
        .unwrap();
    (resp.status().as_u16(), resp.json().await.unwrap())
}

fn experiment_map() -> Value {
    json!({"a.toon": EXP_A, "b.toon": EXP_B})
}

/// G3: a `compliance_maps` id the DORA registry does not know is
/// refused with the id and the hint, and nothing is registered. An old
/// row id passes.
#[tokio::test]
async fn validate_refuses_an_unknown_dora_id_of_a_gameday_and_registers_nothing() {
    let srv = spawn_server().await;
    let wrong = GAMEDAY.replace("compliance_maps[1]: Art. 25", "compliance_maps[1]: Art. 99");
    let (status, body) = validate_gameday(&srv.base, &wrong, experiment_map()).await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains(
            "experiment a.toon: compliance_maps: 'Art. 99' is not a requirement id of the \
             DORA registry; did you mean 'dora.art9'?"
        ),
        "{body}"
    );
    let (_, list) = get(&srv.base, "/api/gamedays").await;
    assert_eq!(list["gamedays"], json!([]), "{list}");

    let old = GAMEDAY.replace(
        "compliance_maps[1]: Art. 25",
        "compliance_maps[1]: dora.art11.6a",
    );
    let (status, body) = validate_gameday(&srv.base, &old, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn validate_registers_gameday_and_experiments() {
    let srv = spawn_server().await;

    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
    let gameday_id = body["gameday_registry_id"].as_str().unwrap().to_string();
    let experiments = body["experiments"].as_array().unwrap();
    assert_eq!(experiments.len(), 2);
    assert_eq!(experiments[0]["path"], "a.toon");
    assert_eq!(experiments[1]["path"], "b.toon");
    let reg_a = experiments[0]["registry_id"].as_str().unwrap().to_string();

    // The gameday and its experiments share the registry; re-validating
    // dedups onto the same ids.
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200);
    assert_eq!(body["gameday_registry_id"], gameday_id);
    assert_eq!(body["experiments"][0]["registry_id"], reg_a);

    // The experiments are ordinary runnable definitions.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/registry/{reg_a}", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["definition"]["name"], "campaign step A");

    // The gameday appears in the list, the experiment definitions do not
    // crowd it.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/gamedays", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    let days = body["gamedays"].as_array().unwrap();
    assert_eq!(days.len(), 1, "{body}");
    assert_eq!(days[0]["id"], gameday_id);
    assert_eq!(days[0]["name"], "smoke campaign");

    // The detail returns the parsed campaign plan in order.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/gamedays/{gameday_id}", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["title"], "smoke campaign");
    assert_eq!(body["description"], "two-step drill");
    assert_eq!(body["tags"], json!(["demo"]));
    assert_eq!(body["scoring"]["pass_threshold"], 0.75);
    assert_eq!(body["regulatory"]["frameworks"], json!(["DORA"]));
    let steps = body["experiments"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["name"], "campaign step A");
    assert_eq!(steps[0]["registry_id"], reg_a);
    assert_eq!(steps[0]["compliance_maps"], json!(["Art. 25"]));
    assert_eq!(steps[1]["name"], "campaign step B");

    // Unknown id: 404.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/gamedays/reg-nope", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);
}

#[tokio::test]
async fn validate_rejects_bad_input() {
    let srv = spawn_server().await;

    // Experiment path referenced but not supplied.
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, json!({"a.toon": EXP_A})).await;
    assert_eq!(status, 400, "{body}");

    // The gameday itself does not parse.
    let (status, body) =
        validate_gameday(&srv.base, "title: nope\nunknown_field: 1", experiment_map()).await;
    assert_eq!(status, 400, "{body}");

    // An experiment that fails the run pipeline.
    let (status, body) = validate_gameday(
        &srv.base,
        GAMEDAY,
        json!({"a.toon": EXP_A, "b.toon": "title: broken\nmethod[0]:"}),
    )
    .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn start_campaign_creates_the_parent_run() {
    let srv = spawn_server().await;
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let gameday_id = body["gameday_registry_id"].as_str().unwrap().to_string();

    // Unknown gameday: 404.
    let resp = reqwest::Client::new()
        .post(format!("{}/api/gamedays/reg-nope/runs", srv.base))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 404);

    // Launch: 202 with the parent run id and the step count.
    let resp = reqwest::Client::new()
        .post(format!("{}/api/gamedays/{gameday_id}/runs", srv.base))
        .json(&json!({"env": "dev"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 202);
    let body: Value = resp.json().await.unwrap();
    let run_id = body["run_id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], "queued");
    assert_eq!(body["steps"], 2);

    // A second campaign for the same gameday conflicts while the first is
    // active.
    let resp = reqwest::Client::new()
        .post(format!("{}/api/gamedays/{gameday_id}/runs", srv.base))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 409);

    // The parent is an ordinary run row; its (empty) child list is
    // filterable by gameday_id.
    let resp = reqwest::Client::new()
        .get(format!("{}/api/runs/{run_id}", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let resp = reqwest::Client::new()
        .get(format!("{}/api/runs?gameday_id={run_id}", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["count"], 0, "no children yet: {body}");
}

/// Launch a campaign of `gameday_id` into `env`; returns the parent run id.
async fn launch(base: &str, gameday_id: &str, env: &str) -> String {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/gamedays/{gameday_id}/runs"))
        .json(&json!({"env": env}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 202);
    let body: Value = resp.json().await.unwrap();
    body["run_id"].as_str().unwrap().to_string()
}

/// A campaign parent keeps its environment in `params_json`, and the API
/// sends it as a JSON object, not as a string of JSON: in the run and in
/// the run list.
#[tokio::test]
async fn a_campaign_parent_sends_its_environment_as_an_object() {
    let srv = spawn_server().await;
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let gameday_id = body["gameday_registry_id"].as_str().unwrap().to_string();
    let parent = launch(&srv.base, &gameday_id, "staging").await;
    let params = json!({"env": "staging"});

    let (status, detail) = get(&srv.base, &format!("/api/runs/{parent}")).await;
    assert_eq!(status, 200, "{detail}");
    assert_eq!(detail["run"]["params_json"], params, "{detail}");

    let (status, list) = get(&srv.base, "/api/runs").await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(list["runs"][0]["id"], json!(parent), "{list}");
    assert_eq!(list["runs"][0]["params_json"], params, "{list}");
}

/// `GET /api/runs?registry_id=` lists the campaigns of a GameDay, however
/// many runs came after them. An unknown id is an empty list.
#[tokio::test]
async fn the_run_list_finds_a_campaign_by_its_gameday() {
    let srv = spawn_server().await;
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let gameday_id = body["gameday_registry_id"].as_str().unwrap().to_string();
    let parent = launch(&srv.base, &gameday_id, "dev").await;

    // 60 runs of another experiment come after the campaign.
    let other = crate::runs::register_toon(&srv.base, RUN_TOON).await;
    for _ in 0..60 {
        let resp = reqwest::Client::new()
            .post(format!("{}/api/runs", srv.base))
            .json(&json!({"registry_id": other}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 202);
    }
    let (status, newest) = get(&srv.base, "/api/runs?limit=50").await;
    assert_eq!(status, 200, "{newest}");
    let ids: Vec<&str> = newest["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|run| run["id"].as_str())
        .collect();
    assert!(
        !ids.contains(&parent.as_str()),
        "the newest 50 runs hold no campaign"
    );

    let (status, body) = get(
        &srv.base,
        &format!("/api/runs?registry_id={gameday_id}&limit=50"),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["count"], 1, "{body}");
    assert_eq!(body["runs"][0]["id"], json!(parent), "{body}");
    assert_eq!(body["runs"][0]["registry_id"], json!(gameday_id), "{body}");

    let (status, body) = get(&srv.base, "/api/runs?registry_id=reg-nope").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["count"], 0, "{body}");
    assert_eq!(body["runs"], json!([]), "{body}");

    let long = "r".repeat(101);
    let (status, body) = get(&srv.base, &format!("/api/runs?registry_id={long}")).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "registry id too long", "{body}");

    // An id of 100 characters is the longest the list takes.
    let longest = "r".repeat(100);
    let (status, body) = get(&srv.base, &format!("/api/runs?registry_id={longest}")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["count"], 0, "{body}");
}

/// Two simultaneous launches of the same gameday race; the single-writer
/// check-and-insert serializes them, so exactly one is accepted (202) and
/// the other conflicts (409) — never two active campaigns.
#[tokio::test]
async fn concurrent_campaign_launches_yield_exactly_one_winner() {
    let srv = spawn_server().await;
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let gameday_id = body["gameday_registry_id"].as_str().unwrap().to_string();

    let mut handles = Vec::new();
    for _ in 0..2 {
        let base = srv.base.clone();
        let id = gameday_id.clone();
        handles.push(tokio::spawn(async move {
            let resp = reqwest::Client::new()
                .post(format!("{base}/api/gamedays/{id}/runs"))
                .json(&json!({"env": "dev"}))
                .send()
                .await
                .unwrap();
            resp.status().as_u16()
        }));
    }
    let mut accepted = 0;
    let mut conflicts = 0;
    for handle in handles {
        match handle.await.unwrap() {
            202 => accepted += 1,
            409 => conflicts += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!((accepted, conflicts), (1, 1));
}
