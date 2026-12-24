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

/// The GameDay page and the page of an experiment give the same warning.
#[tokio::test]
async fn validate_warns_of_each_file_in_an_old_form() {
    let srv = spawn_server().await;
    let (_, now) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(now["warnings"], json!([]), "{now}");

    // A quoted text over two lines.
    let day = GAMEDAY.replace("two-step drill", "\"two-step\ndrill\"");
    let old_a = EXP_A.replace("campaign step A", "\"campaign\nstep A\"");
    let experiments = json!({"a.toon": old_a, "b.toon": EXP_B});
    let (status, body) = validate_gameday(&srv.base, &day, experiments).await;

    assert_eq!(status, 200, "{body}");
    let warnings = body["warnings"].as_array().expect("warnings");
    let old = "is in an old form that a later release will not read: line";
    assert_eq!(warnings.len(), 2, "{body}");
    for (warning, file) in warnings
        .iter()
        .zip(["the GameDay", "the experiment \"a.toon\""])
    {
        assert_eq!(warning["rule"], "definition.old_form", "{body}");
        let reason = warning["reason"].as_str().unwrap();
        assert!(reason.starts_with(&format!("{file} {old}")), "{reason}");
    }
}

#[tokio::test]
async fn validate_refuses_an_experiment_of_a_gameday_that_is_too_long() {
    let srv = spawn_server().await;
    let long = format!("{EXP_A}{}", "# more\n".repeat(40_000));
    let experiments = json!({"a.toon": long, "b.toon": EXP_B});

    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiments).await;

    assert_eq!(status, 400, "{body}");
    let said = body["error"].as_str().unwrap();
    assert!(said.contains("\"a.toon\" is too large"), "{said}");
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

// ---------------------------------------------------------------------------
// /api/gamedays/{id}/scoreboard and /api/gamedays/board

/// The org of the scoreboard tests: step A is of `a-team`, step B of
/// `b-team`.
const SCORE_ORG: &str = "
nodes:
  - {name: platform, kind: domain}
  - {name: a-team, parent: platform}
  - {name: b-team, parent: platform}
assignments:
  - team: a-team
    targets: [\"campaign step A*\"]
  - team: b-team
    targets: [\"campaign step B*\"]
";

/// How a step of a finished campaign ended.
#[derive(Clone, Copy)]
enum Ended {
    /// It passed and its target was back after 4 s.
    Recovered,
    /// It failed: it watched to the end and its target stayed down.
    NotBack,
}

/// End the campaign `parent` in `state` at `ended_at_ns`, with one run and
/// one journal per step: `steps` holds the registry id of each experiment
/// and how it ended.
async fn finish_campaign(
    srv: &TestServer,
    parent: &str,
    state: &str,
    ended_at_ns: i64,
    steps: &[(String, Ended)],
) {
    let mut statements = vec![format!(
        "UPDATE runs SET state = '{state}', started_at_ns = {start}, ended_at_ns = {ended_at_ns} \
         WHERE id = '{parent}'",
        start = ended_at_ns - 100,
    )];
    for (index, (registry_id, ended)) in steps.iter().enumerate() {
        let run = format!("{parent}-step-{index}");
        let experiment = format!("{parent}-exp-{index}");
        let at = ended_at_ns - 90 + i64::try_from(index).unwrap();
        let (run_state, status, mttr, recovered_at) = match ended {
            Ended::Recovered => ("passed", "completed", "4.0", at.to_string()),
            Ended::NotBack => ("failed", "failed", "NULL", "NULL".to_string()),
        };
        statements.push(format!(
            "INSERT INTO runs (id, registry_id, state, experiment_id, queued_at_ns, \
             started_at_ns, ended_at_ns, gameday_id) VALUES ('{run}', '{registry_id}', \
             '{run_state}', '{experiment}', {at}, {at}, {at}, '{parent}')"
        ));
        statements.push(format!(
            "INSERT INTO experiments (experiment_id, title, status, started_at_ns, ended_at_ns, \
             duration_ms, method_step_count, rollback_count, impact_observed, mttr_s, \
             recovered_at_ns) VALUES ('{experiment}', 'step', '{status}', {at}, {at}, 1, 1, 1, \
             true, {mttr}, {recovered_at})"
        ));
        statements.push(format!(
            "INSERT INTO activity_results (experiment_id, name, activity_type, status, \
             started_at_ns, duration_ms, phase) VALUES ('{experiment}', 'action-1', 'action', \
             'succeeded', {at}, 1, 'method')"
        ));
    }
    exec_write(srv, move |w| {
        for sql in &statements {
            w.execute(sql, []).map_err(|e| format!("{sql}: {e}"))?;
        }
        Ok(())
    })
    .await;
}

/// Register the GameDay; returns its id and the registry ids of its two
/// experiments.
async fn registered(srv: &TestServer) -> (String, String, String) {
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let id = |value: &Value| value.as_str().unwrap().to_string();
    (
        id(&body["gameday_registry_id"]),
        id(&body["experiments"][0]["registry_id"]),
        id(&body["experiments"][1]["registry_id"]),
    )
}

fn close(value: &Value, want: f64) -> bool {
    value.as_f64().is_some_and(|got| (got - want).abs() < 1e-9)
}

/// A GameDay with no campaign has an empty scoreboard with every
/// achievement still to earn, and is on the board with no score. An
/// unknown GameDay is a 404.
#[tokio::test]
async fn a_gameday_with_no_campaign_has_an_empty_scoreboard() {
    let srv = spawn_server().await;
    let (gameday_id, _, _) = registered(&srv).await;

    let (status, body) = get(&srv.base, "/api/gamedays/reg-nope/scoreboard").await;
    assert_eq!(status, 404, "{body}");

    let (status, body) = get(&srv.base, &format!("/api/gamedays/{gameday_id}/scoreboard")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["bar"], 0.9, "{body}");
    assert_eq!(body["tiers"][0], json!({"tier": "gold", "from": 0.9}));
    assert_eq!(body["campaigns"], json!([]), "{body}");
    assert_eq!(body["best_run_id"], Value::Null, "{body}");
    let achievements = body["achievements"].as_array().unwrap();
    assert_eq!(achievements.len(), 8, "{body}");
    assert!(achievements.iter().all(|a| a["earned"] == false), "{body}");

    let (status, body) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["gamedays"][0]["id"], json!(gameday_id), "{body}");
    assert_eq!(body["gamedays"][0]["name"], "smoke campaign", "{body}");
    assert_eq!(body["gamedays"][0]["campaigns"], 0, "{body}");
    assert_eq!(body["gamedays"][0]["latest"], Value::Null, "{body}");
    assert_eq!(body["teams"], json!([]), "{body}");
}

/// A campaign that is not over is on the scoreboard with no score, and
/// the board says the GameDay is active.
#[tokio::test]
async fn a_running_campaign_has_no_score_yet() {
    let srv = spawn_server().await;
    let (gameday_id, _, _) = registered(&srv).await;
    let parent = launch(&srv.base, &gameday_id, "dev").await;

    let (status, body) = get(&srv.base, &format!("/api/gamedays/{gameday_id}/scoreboard")).await;
    assert_eq!(status, 200, "{body}");
    let campaign = &body["campaigns"][0];
    assert_eq!(campaign["run_id"], json!(parent), "{body}");
    assert_eq!(campaign["state"], "queued", "{body}");
    assert_eq!(campaign["score"], Value::Null, "{body}");
    assert_eq!(campaign["tier"], Value::Null, "{body}");
    assert_eq!(campaign["steps"], json!([]), "{body}");

    let (_, board) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(board["gamedays"][0]["active"], true, "{board}");
    assert_eq!(board["gamedays"][0]["campaigns"], 0, "{board}");
}

/// Two finished campaigns: the first has a step that fails and scores
/// bronze, the second passes every step and scores gold. The scoreboard
/// gives each its score, medal, change and achievements, newest first, and
/// the board ranks the teams of the org file by their points.
#[tokio::test]
async fn finished_campaigns_have_score_medal_change_and_team_points() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    let (gameday_id, reg_a, reg_b) = registered(&srv).await;
    let now = now_ns();

    let first = launch(&srv.base, &gameday_id, "dev").await;
    finish_campaign(
        &srv,
        &first,
        "failed",
        now - 2_000,
        &[
            (reg_a.clone(), Ended::Recovered),
            (reg_b.clone(), Ended::NotBack),
        ],
    )
    .await;
    let second = launch(&srv.base, &gameday_id, "dev").await;
    finish_campaign(
        &srv,
        &second,
        "passed",
        now - 1_000,
        &[(reg_a, Ended::Recovered), (reg_b, Ended::Recovered)],
    )
    .await;

    let (status, body) = get(&srv.base, &format!("/api/gamedays/{gameday_id}/scoreboard")).await;
    assert_eq!(status, 200, "{body}");
    let campaigns = body["campaigns"].as_array().unwrap();
    assert_eq!(campaigns.len(), 2, "{body}");

    // Newest first: every step passed and recovered in time.
    let gold = &campaigns[0];
    assert_eq!(gold["run_id"], json!(second), "{body}");
    assert!(close(&gold["score"]["overall"], 1.0), "{body}");
    assert_eq!(gold["tier"], "gold", "{body}");
    assert!(close(&gold["to_bar"], 0.0), "{body}");
    assert!(close(&gold["delta"], 0.275), "{body}");
    assert_eq!(gold["best"], true, "{body}");
    assert_eq!(
        gold["earned"],
        json!([
            "clean-sweep",
            "back-in-time",
            "over-the-bar",
            "comeback",
            "personal-best"
        ]),
        "{body}"
    );

    // Half passed, half recovered, no load declared, the one mapped
    // article covered: 0.30 x 0.5 + 0.25 x 0.5 + 0.25 + 0.20.
    let bronze = &campaigns[1];
    assert_eq!(bronze["run_id"], json!(first), "{body}");
    assert_eq!(bronze["score"]["pass_rate"], 0.5, "{body}");
    assert_eq!(bronze["score"]["recovery_compliance"], 0.5, "{body}");
    assert!(close(&bronze["score"]["overall"], 0.725), "{body}");
    assert_eq!(bronze["tier"], "bronze", "{body}");
    assert!(close(&bronze["to_bar"], 0.175), "{body}");
    assert_eq!(bronze["delta"], Value::Null, "{body}");
    assert_eq!(bronze["best"], false, "{body}");
    assert_eq!(
        bronze["earned"],
        json!(["first-gameday", "weakness-found"]),
        "{body}"
    );
    let steps = bronze["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{body}");
    assert_eq!(steps[0]["experiment"], "campaign step A", "{body}");
    assert_eq!(steps[0]["verdict"], "pass", "{body}");
    assert_eq!(steps[0]["recovery"], "within", "{body}");
    assert_eq!(steps[0]["recovery_s"], 4.0, "{body}");
    assert_eq!(steps[0]["target_s"], 30.0, "{body}");
    assert_eq!(steps[0]["team"], "a-team", "{body}");
    assert_eq!(steps[1]["verdict"], "fail", "{body}");
    assert_eq!(steps[1]["recovery"], "not_back", "{body}");
    assert_eq!(steps[1]["team"], "b-team", "{body}");

    assert_eq!(body["best_run_id"], json!(second), "{body}");
    let first_gameday = &body["achievements"][0];
    assert_eq!(first_gameday["id"], "first-gameday", "{body}");
    assert_eq!(first_gameday["earned"], true, "{body}");
    assert_eq!(first_gameday["first_run_id"], json!(first), "{body}");
    assert_eq!(first_gameday["first_at_ns"], json!(now - 2_000), "{body}");
    let regular = &body["achievements"][7];
    assert_eq!(regular["id"], "regular", "{body}");
    assert_eq!(regular["earned"], false, "{body}");

    let (status, board) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(status, 200, "{board}");
    let day = &board["gamedays"][0];
    assert_eq!(day["campaigns"], 2, "{board}");
    assert_eq!(day["active"], false, "{board}");
    assert_eq!(day["latest"]["run_id"], json!(second), "{board}");
    assert_eq!(day["latest"]["tier"], "gold", "{board}");
    assert_eq!(day["best"]["run_id"], json!(second), "{board}");
    assert!(close(&day["delta"], 0.275), "{board}");
    assert_eq!(day["achievements"], 7, "{board}");
    assert_eq!(day["achievements_total"], 8, "{board}");
    assert_eq!(
        board["points"],
        json!({"played": 1, "passed": 2, "recovered_in_time": 1}),
        "{board}"
    );
    // a-team: two steps passed and recovered in time, 2 x (1 + 2 + 1).
    // b-team: one failed step (1) and one that passed and recovered (4).
    assert_eq!(
        board["teams"],
        json!([
            {"rank": 1, "team": "a-team", "gamedays": 1, "steps": 2, "passed": 2,
             "failed": 0, "recovered_in_time": 2, "points": 8},
            {"rank": 2, "team": "b-team", "gamedays": 1, "steps": 2, "passed": 1,
             "failed": 1, "recovered_in_time": 1, "points": 5},
        ]),
        "{board}"
    );
}

/// A principal scoped to another environment sees no campaign of `dev`:
/// not on the scoreboard, and not as points on the board.
#[tokio::test]
async fn the_scores_follow_the_environment_scope() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    let (gameday_id, reg_a, reg_b) = registered(&srv).await;
    let parent = launch(&srv.base, &gameday_id, "dev").await;
    finish_campaign(
        &srv,
        &parent,
        "passed",
        now_ns() - 1_000,
        &[(reg_a, Ended::Recovered), (reg_b, Ended::Recovered)],
    )
    .await;
    let dev = add_scoped_token(&srv, "dev-viewer", "viewer", &["dev"]).await;
    let prod = add_scoped_token(&srv, "prod-viewer", "viewer", &["prod"]).await;
    let scoreboard = format!("/api/gamedays/{gameday_id}/scoreboard");

    let (status, body) = get_auth(&srv.base, &scoreboard, &dev).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["campaigns"][0]["tier"], "gold", "{body}");
    let (_, board) = get_auth(&srv.base, "/api/gamedays/board", &dev).await;
    assert_eq!(board["teams"][0]["points"], 4, "{board}");

    let (status, body) = get_auth(&srv.base, &scoreboard, &prod).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["campaigns"], json!([]), "{body}");
    let (status, board) = get_auth(&srv.base, "/api/gamedays/board", &prod).await;
    assert_eq!(status, 200, "{board}");
    assert_eq!(board["gamedays"][0]["latest"], Value::Null, "{board}");
    assert_eq!(board["teams"], json!([]), "{board}");
}

/// A GameDay that declares a shared load, which the daemon does not run:
/// the load is not measured and a campaign that passes every step in time
/// scores gold. A campaign that was aborted after one of two steps scores
/// half, says where it stopped, and its teams get half the pass points.
#[tokio::test]
async fn a_load_the_daemon_did_not_run_is_not_measured_and_a_stopped_campaign_scores_its_share() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    let under_load = format!("{GAMEDAY}load:\n  tool: k6\n  script: load.js\n");
    let (status, body) = validate_gameday(&srv.base, &under_load, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let id = |value: &Value| value.as_str().unwrap().to_string();
    let gameday_id = id(&body["gameday_registry_id"]);
    let reg_a = id(&body["experiments"][0]["registry_id"]);
    let reg_b = id(&body["experiments"][1]["registry_id"]);
    let now = now_ns();

    let whole = launch(&srv.base, &gameday_id, "dev").await;
    finish_campaign(
        &srv,
        &whole,
        "passed",
        now - 2_000,
        &[(reg_a.clone(), Ended::Recovered), (reg_b, Ended::Recovered)],
    )
    .await;
    let stopped = launch(&srv.base, &gameday_id, "dev").await;
    finish_campaign(
        &srv,
        &stopped,
        "aborted",
        now - 1_000,
        &[(reg_a, Ended::Recovered)],
    )
    .await;

    let (status, body) = get(&srv.base, &format!("/api/gamedays/{gameday_id}/scoreboard")).await;
    assert_eq!(status, 200, "{body}");
    let newest = &body["campaigns"][0];
    assert_eq!(newest["run_id"], json!(stopped), "{body}");
    // Every part of the step that ran is full: 1.0 times 1/2.
    assert!(close(&newest["score"]["overall"], 0.5), "{body}");
    assert!(close(&newest["reached"], 0.5), "{body}");
    assert_eq!(newest["tier"], "bronze", "{body}");
    assert_eq!(newest["stopped"], "stopped after 1 of 2 steps", "{body}");
    assert_eq!(newest["earned"], json!(["back-in-time"]), "{body}");
    assert!(close(&newest["delta"], -0.5), "{body}");
    let gold = &body["campaigns"][1];
    assert_eq!(
        gold["score"]["load_impact_tolerance"],
        Value::Null,
        "{body}"
    );
    assert!(close(&gold["score"]["overall"], 1.0), "{body}");
    assert_eq!(gold["tier"], "gold", "{body}");
    assert_eq!(gold["stopped"], Value::Null, "{body}");
    assert_eq!(body["best_run_id"], json!(whole), "{body}");

    let (status, board) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(status, 200, "{board}");
    let day = &board["gamedays"][0];
    assert_eq!(day["latest"]["tier"], "bronze", "{board}");
    assert_eq!(
        day["latest"]["stopped"], "stopped after 1 of 2 steps",
        "{board}"
    );
    assert_eq!(day["best"]["tier"], "gold", "{board}");
    // a-team: step A passed in time in both campaigns, 4 + (1 + 1 + 1): in
    // the stopped one its 2 pass points are halved. b-team: step B of the
    // whole one, 4.
    assert_eq!(
        board["teams"],
        json!([
            {"rank": 1, "team": "a-team", "gamedays": 1, "steps": 2, "passed": 2,
             "failed": 0, "recovered_in_time": 2, "points": 7},
            {"rank": 2, "team": "b-team", "gamedays": 1, "steps": 1, "passed": 1,
             "failed": 0, "recovered_in_time": 1, "points": 4},
        ]),
        "{board}"
    );
}

/// A GameDay with the plan of its day: the page and the board get it back,
/// and a plan that does not hold is refused with what is wrong.
#[tokio::test]
async fn a_gameday_keeps_the_plan_of_its_day() {
    let srv = spawn_server().await;
    let planned = format!(
        "{GAMEDAY}plan:\n  starts_at: \"2026-12-17T09:00:00+01:00\"\n  duration_min: 120\n  \
         location: Room 4\n  aim: gold\n  teams[1]: db-team\n  roles[1]:\n    - role: facilitator\n      \
         who: Morgan\n  agenda[2]:\n    - at_min: 0\n      title: Briefing\n    - at_min: 90\n      \
         title: Debrief\n"
    );
    let (status, body) = validate_gameday(&srv.base, &planned, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let id = body["gameday_registry_id"].as_str().unwrap().to_string();

    let (status, detail) = get(&srv.base, &format!("/api/gamedays/{id}")).await;
    assert_eq!(status, 200, "{detail}");
    assert_eq!(
        detail["plan"],
        json!({
            "starts_at": "2026-12-17T09:00:00+01:00",
            "duration_min": 120,
            "location": "Room 4",
            "aim": "gold",
            "teams": ["db-team"],
            "roles": [{"role": "facilitator", "who": "Morgan"}],
            "agenda": [{"at_min": 0, "title": "Briefing"}, {"at_min": 90, "title": "Debrief"}],
        }),
        "{detail}"
    );

    let (_, board) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(
        board["gamedays"][0]["starts_at"], "2026-12-17T09:00:00+01:00",
        "{board}"
    );
    assert_eq!(board["gamedays"][0]["aim"], "gold", "{board}");

    // A GameDay with no plan has none.
    let (status, body) = validate_gameday(&srv.base, GAMEDAY, experiment_map()).await;
    assert_eq!(status, 200, "{body}");
    let plain = body["gameday_registry_id"].as_str().unwrap();
    let (_, detail) = get(&srv.base, &format!("/api/gamedays/{plain}")).await;
    assert_eq!(detail["plan"], Value::Null, "{detail}");

    let wrong = planned.replace("aim: gold", "aim: platinum");
    let (status, body) = validate_gameday(&srv.base, &wrong, experiment_map()).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["error"], "plan.aim: 'platinum' is not a medal; use gold, silver or bronze",
        "{body}"
    );
}

// ---------------------------------------------------------------------------
// POST /api/import/gameday: a GameDay that `tumult gameday run` ran

/// Store one journal for each of `runs`, its experiment id and how it
/// ended, as `tumult gameday run` stores the runs of a GameDay before it
/// sends the GameDay.
async fn store_journals(srv: &TestServer, runs: &[(&str, Ended)]) {
    let mut statements = Vec::new();
    for (index, (experiment, ended)) in runs.iter().enumerate() {
        let at = now_ns() - 900 + i64::try_from(index).unwrap();
        let (status, mttr, recovered_at) = match ended {
            Ended::Recovered => ("completed", "4.0", at.to_string()),
            Ended::NotBack => ("failed", "NULL", "NULL".to_string()),
        };
        statements.push(format!(
            "INSERT INTO experiments (experiment_id, title, status, started_at_ns, ended_at_ns, \
             duration_ms, method_step_count, rollback_count, impact_observed, mttr_s, \
             recovered_at_ns) VALUES ('{experiment}', 'step', '{status}', {at}, {at}, 1, 1, 1, \
             true, {mttr}, {recovered_at})"
        ));
        statements.push(format!(
            "INSERT INTO activity_results (experiment_id, name, activity_type, status, \
             started_at_ns, duration_ms, phase) VALUES ('{experiment}', 'action-1', 'action', \
             'succeeded', {at}, 1, 'method')"
        ));
    }
    exec_write(srv, move |w| {
        for sql in &statements {
            w.execute(sql, []).map_err(|e| format!("{sql}: {e}"))?;
        }
        Ok(())
    })
    .await;
}

/// The campaign `id` that `tumult gameday run` sends: each of `runs` is the
/// experiment id and the status of the run of one step, in order.
fn cli_campaign(id: &str, runs: &[(&str, &str)]) -> Value {
    let start = now_ns() - 1_000;
    let runs: Vec<Value> = runs
        .iter()
        .zip(0_i64..)
        .map(|((experiment_id, status), index)| {
            json!({
                "experiment_id": experiment_id,
                "status": status,
                "started_at_ns": start + 10 * index,
                "ended_at_ns": start + 10 * index + 5,
            })
        })
        .collect();
    json!({"id": id, "started_at_ns": start, "ended_at_ns": start + 100, "runs": runs})
}

/// The body of `POST /api/import/gameday` for the GameDay of these tests.
fn cli_gameday(campaign: Value) -> Value {
    json!({"toon": GAMEDAY, "experiments": experiment_map(), "campaign": campaign})
}

/// The campaign of the command line of these tests: step A passed and was
/// back in time, step B failed.
fn cli_day_one() -> Value {
    cli_gameday(cli_campaign(
        "day-1",
        &[("cli-a", "completed"), ("cli-b", "failed")],
    ))
}

async fn import_gameday(base: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/import/gameday"))
        .json(&body)
        .send()
        .await
        .unwrap();
    (resp.status().as_u16(), resp.json().await.unwrap())
}

/// A GameDay of the command line with the text of a registered GameDay
/// joins it: its campaign is on the scoreboard with its source, its score
/// and its medal, and its steps score for the teams on the board.
#[tokio::test]
async fn a_gameday_of_the_command_line_joins_the_registered_gameday_with_its_score() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    let (gameday_id, _, _) = registered(&srv).await;
    store_journals(
        &srv,
        &[("cli-a", Ended::Recovered), ("cli-b", Ended::NotBack)],
    )
    .await;

    let (status, body) = import_gameday(&srv.base, cli_day_one()).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"imported": true, "gameday_registry_id": gameday_id, "campaign_id": "day-1"})
    );

    let (_, list) = get(&srv.base, "/api/gamedays").await;
    assert_eq!(list["count"], 1, "{list}");
    let (status, scores) = get(&srv.base, &format!("/api/gamedays/{gameday_id}/scoreboard")).await;
    assert_eq!(status, 200, "{scores}");
    let campaign = &scores["campaigns"][0];
    assert_eq!(campaign["run_id"], "day-1", "{scores}");
    assert_eq!(campaign["source"], "cli", "{scores}");
    assert_eq!(campaign["state"], "failed", "{scores}");
    assert_eq!(campaign["env"], Value::Null, "{scores}");
    // Half passed, half recovered, no load, the one mapped article covered.
    assert!(close(&campaign["score"]["overall"], 0.725), "{scores}");
    assert_eq!(campaign["tier"], "bronze", "{scores}");
    let steps = campaign["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{scores}");
    assert_eq!(steps[0]["experiment"], "campaign step A", "{scores}");
    assert_eq!(steps[0]["state"], "passed", "{scores}");
    assert_eq!(steps[0]["recovery"], "within", "{scores}");
    assert_eq!(steps[1]["verdict"], "fail", "{scores}");

    let (_, board) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(board["gamedays"][0]["sources"], json!(["cli"]), "{board}");
    assert_eq!(board["gamedays"][0]["latest"]["tier"], "bronze", "{board}");
    assert_eq!(board["teams"][0]["team"], "a-team", "{board}");
    assert_eq!(board["teams"][0]["points"], 4, "{board}");
    assert_eq!(board["teams"][1]["team"], "b-team", "{board}");
    assert_eq!(board["teams"][1]["points"], 1, "{board}");

    // Its runs are runs of the campaign, as the steps of a daemon campaign.
    let (_, children) = get(&srv.base, "/api/runs?gameday_id=day-1").await;
    assert_eq!(children["count"], 2, "{children}");
}

/// The same GameDay sent again is the same campaign: nothing more is
/// stored, and no step counts twice.
#[tokio::test]
async fn a_gameday_sent_twice_is_one_campaign() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    store_journals(
        &srv,
        &[("cli-a", Ended::Recovered), ("cli-b", Ended::NotBack)],
    )
    .await;

    let (status, first) = import_gameday(&srv.base, cli_day_one()).await;
    assert_eq!(status, 200, "{first}");
    assert_eq!(first["imported"], true, "{first}");
    let (status, again) = import_gameday(&srv.base, cli_day_one()).await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["imported"], false, "{again}");
    assert_eq!(
        again["gameday_registry_id"], first["gameday_registry_id"],
        "{again}"
    );

    let (_, list) = get(&srv.base, "/api/gamedays").await;
    assert_eq!(list["count"], 1, "{list}");
    let id = list["gamedays"][0]["id"].as_str().unwrap().to_string();
    let (_, scores) = get(&srv.base, &format!("/api/gamedays/{id}/scoreboard")).await;
    assert_eq!(scores["campaigns"].as_array().map(Vec::len), Some(1));
    let (_, children) = get(&srv.base, "/api/runs?gameday_id=day-1").await;
    assert_eq!(children["count"], 2, "{children}");
    let (_, board) = get(&srv.base, "/api/gamedays/board").await;
    assert_eq!(board["teams"][0]["points"], 4, "{board}");
    assert_eq!(board["teams"][1]["points"], 1, "{board}");
}

/// A GameDay of the command line that declares a load scores the load
/// impact its run measured.
#[tokio::test]
async fn a_gameday_of_the_command_line_scores_the_load_it_measured() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    store_journals(
        &srv,
        &[("cli-a", Ended::Recovered), ("cli-b", Ended::Recovered)],
    )
    .await;
    let mut campaign = cli_campaign("day-1", &[("cli-a", "completed"), ("cli-b", "completed")]);
    campaign["load_impact_tolerance"] = json!(0.8);
    let loaded =
        format!("{GAMEDAY}load:\n  tool: k6\n  script: load.js\n  vus: 1\n  duration_s: 1.0\n");
    let body = json!({"toon": loaded, "experiments": experiment_map(), "campaign": campaign});

    let (status, body) = import_gameday(&srv.base, body).await;
    assert_eq!(status, 200, "{body}");
    let id = body["gameday_registry_id"].as_str().unwrap();
    let (_, scores) = get(&srv.base, &format!("/api/gamedays/{id}/scoreboard")).await;
    let score = &scores["campaigns"][0]["score"];
    assert!(close(&score["load_impact_tolerance"], 0.8), "{scores}");
    // 0.30 + 0.25 + 0.25 x 0.8 + 0.20.
    assert!(close(&score["overall"], 0.95), "{scores}");
}

/// A GameDay of the command line names no environment: only a principal
/// with no environment scope sends one, and sees its campaign.
#[tokio::test]
async fn a_gameday_of_the_command_line_is_for_unscoped_principals_only() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    store_journals(
        &srv,
        &[("cli-a", Ended::Recovered), ("cli-b", Ended::NotBack)],
    )
    .await;
    let (status, body) = import_gameday(&srv.base, cli_day_one()).await;
    assert_eq!(status, 200, "{body}");
    let scoreboard = format!(
        "/api/gamedays/{}/scoreboard",
        body["gameday_registry_id"].as_str().unwrap()
    );
    let operator = add_scoped_token(&srv, "dev-operator", "operator", &["dev"]).await;
    let viewer = add_scoped_token(&srv, "viewer", "viewer", &[]).await;

    let day_two = cli_gameday(cli_campaign("day-2", &[("cli-a", "completed")]));
    let (status, body) = post_auth(&srv.base, "/api/import/gameday", &operator, day_two).await;
    assert_eq!(status, 403, "{body}");

    let (status, scores) = get_auth(&srv.base, &scoreboard, &viewer).await;
    assert_eq!(status, 200, "{scores}");
    assert_eq!(scores["campaigns"].as_array().map(Vec::len), Some(1));
    assert_eq!(scores["campaigns"][0]["run_id"], "day-1", "{scores}");
    let (status, scores) = get_auth(&srv.base, &scoreboard, &operator).await;
    assert_eq!(status, 200, "{scores}");
    assert_eq!(scores["campaigns"], json!([]), "{scores}");
    let (_, board) = get_auth(&srv.base, "/api/gamedays/board", &operator).await;
    assert_eq!(board["teams"], json!([]), "{board}");
}

/// A GameDay of the command line whose experiments all name one
/// environment is in that environment: a principal scoped to it sees its
/// campaign, and one scoped to another environment does not.
#[tokio::test]
async fn a_gameday_of_the_command_line_is_in_the_environment_its_experiments_name() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    store_journals(
        &srv,
        &[("cli-a", Ended::Recovered), ("cli-b", Ended::Recovered)],
    )
    .await;
    let in_lab = |text: &str| {
        text.replacen(
            "\nmethod[1]:",
            "\ntarget:\n  system: shop\n  environment: lab\nmethod[1]:",
            1,
        )
    };
    let body = json!({
        "toon": GAMEDAY,
        "experiments": {"a.toon": in_lab(EXP_A), "b.toon": in_lab(EXP_B)},
        "campaign": cli_campaign("day-1", &[("cli-a", "completed"), ("cli-b", "completed")]),
    });
    let (status, body) = import_gameday(&srv.base, body).await;
    assert_eq!(status, 200, "{body}");
    let scoreboard = format!(
        "/api/gamedays/{}/scoreboard",
        body["gameday_registry_id"].as_str().unwrap()
    );
    let learner = add_scoped_token(&srv, "learner", "viewer", &["lab"]).await;
    let demo = add_scoped_token(&srv, "demo-viewer", "viewer", &["demo"]).await;

    let (status, scores) = get_auth(&srv.base, &scoreboard, &learner).await;
    assert_eq!(status, 200, "{scores}");
    assert_eq!(scores["campaigns"][0]["run_id"], "day-1", "{scores}");
    assert_eq!(scores["campaigns"][0]["env"], "lab", "{scores}");
    assert_eq!(scores["campaigns"][0]["source"], "cli", "{scores}");
    let (status, scores) = get_auth(&srv.base, &scoreboard, &demo).await;
    assert_eq!(status, 200, "{scores}");
    assert_eq!(scores["campaigns"], json!([]), "{scores}");
}

/// A GameDay of the command line that stopped before its last experiment
/// scores as a campaign of the daemon that stopped: the score of its steps
/// times the share of the plan that they reached.
#[tokio::test]
async fn a_gameday_of_the_command_line_that_stopped_scores_the_share_it_ran() {
    let srv = spawn_server_with_org(SCORE_ORG).await;
    store_journals(&srv, &[("cli-a", Ended::Recovered)]).await;
    let mut campaign = cli_campaign("day-1", &[("cli-a", "completed")]);
    campaign["stopped"] = json!(true);

    let (status, body) = import_gameday(&srv.base, cli_gameday(campaign)).await;
    assert_eq!(status, 200, "{body}");
    let id = body["gameday_registry_id"].as_str().unwrap();

    let (_, scores) = get(&srv.base, &format!("/api/gamedays/{id}/scoreboard")).await;
    let stopped = &scores["campaigns"][0];
    assert_eq!(stopped["source"], "cli", "{scores}");
    assert_eq!(stopped["state"], "aborted", "{scores}");
    assert_eq!(stopped["stopped"], "stopped after 1 of 2 steps", "{scores}");
    assert!(close(&stopped["reached"], 0.5), "{scores}");
    // Its one step passed, was back in time and covered Art. 25: 1.0, for
    // half of the plan.
    assert!(close(&stopped["score"]["overall"], 0.5), "{scores}");
    assert_eq!(stopped["tier"], "bronze", "{scores}");

    let (_, board) = get(&srv.base, "/api/gamedays/board").await;
    assert!(
        close(&board["gamedays"][0]["latest"]["overall"], 0.5),
        "{board}"
    );
    assert_eq!(
        board["gamedays"][0]["latest"]["stopped"], "stopped after 1 of 2 steps",
        "{board}"
    );
    // a-team: 1 for the verdict, 2 x 1 x 1/2 for the pass, 1 for the
    // recovery in time.
    assert_eq!(board["teams"][0]["team"], "a-team", "{board}");
    assert_eq!(board["teams"][0]["points"], 3, "{board}");
}

/// A GameDay of 256,000 characters with a campaign id of 100 is taken; one
/// character more of GameDay is too large.
#[tokio::test]
async fn an_import_of_a_gameday_takes_what_is_at_its_limits() {
    let srv = spawn_server().await;
    let short = GAMEDAY.replace("description: two-step drill", "description: x");
    let sized = |chars: usize| {
        let padding = "x".repeat(chars - short.chars().count());
        short.replace("description: x", &format!("description: x{padding}"))
    };
    let body = |toon: String| {
        json!({"toon": toon, "experiments": experiment_map(),
               "campaign": cli_campaign(&"d".repeat(100), &[])})
    };

    let (status, answer) = import_gameday(&srv.base, body(sized(256_001))).await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(answer["error"], "gameday too large (max 256k chars)");

    let (status, answer) = import_gameday(&srv.base, body(sized(256_000))).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["campaign_id"], "d".repeat(100), "{answer}");
}

/// What `POST /api/import/gameday` refuses, with why; nothing is stored.
#[tokio::test]
async fn an_import_of_a_gameday_refuses_bad_input_and_stores_nothing() {
    let srv = spawn_server().await;
    let one_run = cli_campaign("day-1", &[("cli-a", "completed")]);
    let three_runs = cli_campaign(
        "day-1",
        &[("a", "completed"), ("b", "completed"), ("c", "completed")],
    );
    let mut no_id = one_run.clone();
    no_id["id"] = json!("");
    let mut long_id = one_run.clone();
    long_id["id"] = json!("x".repeat(101));
    let mut too_much_load = one_run.clone();
    too_much_load["load_impact_tolerance"] = json!(1.5);
    let cases = [
        (
            json!({"toon": "title: nope\nunknown_field: 1", "experiments": experiment_map(),
                   "campaign": one_run}),
            "gameday does not parse",
        ),
        (
            json!({"toon": GAMEDAY, "experiments": {"a.toon": EXP_A}, "campaign": one_run}),
            "experiment \"b.toon\" referenced by the gameday was not supplied",
        ),
        (
            json!({"toon": GAMEDAY,
                   "experiments": {"a.toon": EXP_A, "b.toon": "title: broken\nunknown_field: 1"},
                   "campaign": one_run}),
            "experiment \"b.toon\": ",
        ),
        (
            cli_gameday(three_runs),
            "the campaign holds 3 runs and the gameday 2 experiments",
        ),
        (
            cli_gameday(no_id),
            "campaign id must have 1 to 100 characters",
        ),
        (
            cli_gameday(long_id),
            "campaign id must have 1 to 100 characters",
        ),
        (
            cli_gameday(too_much_load),
            "load_impact_tolerance must be from 0 to 1",
        ),
    ];
    for (body, why) in cases {
        let (status, answer) = import_gameday(&srv.base, body).await;
        assert_eq!(status, 400, "{answer}");
        assert!(
            answer["error"].as_str().unwrap_or_default().contains(why),
            "{why}: {answer}"
        );
    }
    let (_, list) = get(&srv.base, "/api/gamedays").await;
    assert_eq!(list["gamedays"], json!([]), "{list}");
}
