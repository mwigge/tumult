//! `GET /api/risks`, `GET /api/posture` and `POST /api/risks/{id}/suppress`
//! — the passive risk scan over the seeded store.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, NfrCriticality, NfrKind, NfrOperator,
    NfrState, NfrVerdict, ObjectiveOutcome, PostResult, TestKind,
};
use tumult_lake::{ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment, SpanRow};

use crate::common::*;

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, body)
}

/// Seed: `database` has pg-failover (passed) and cache-stampede (failed),
/// both chaos. The scan flags the failed latest run and the six missing
/// disciplines, ranked highest first, and covers the target in the matrix.
#[tokio::test]
async fn risks_lists_ranked_findings_for_seeded_target() {
    let srv = spawn_server().await;
    let (status, body) = get(&srv.base, "/api/risks").await;
    assert_eq!(status, 200, "{body}");
    let risks = body["risks"].as_array().unwrap();
    assert!(!risks.is_empty(), "{body}");
    let ranks: Vec<u64> = risks.iter().map(|r| r["rank"].as_u64().unwrap()).collect();
    let mut sorted = ranks.clone();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(ranks, sorted, "ranked highest first");
    assert!(risks
        .iter()
        .all(|r| r["id"].as_str().unwrap().starts_with("r_")));
    assert!(
        risks.iter().any(|r| r["rule"] == "latest_run_failed"
            && r["target"] == "database"
            && r["detail"].as_str().unwrap().contains("cache-stampede")),
        "{body}"
    );
    assert!(
        risks
            .iter()
            .any(|r| r["rule"] == "discipline_gap" && r["target"] == "database"),
        "{body}"
    );
    assert_eq!(body["summary"]["total"], risks.len());
    assert_eq!(body["summary"]["suppressed"], 0);
    let coverage = &body["coverage"];
    assert!(
        coverage["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["target"] == "database"),
        "{body}"
    );
    assert_eq!(coverage["kinds"].as_array().unwrap().len(), 4);
    assert!(body["as_of_ns"].is_number());
}

#[tokio::test]
async fn posture_returns_score_summary_and_top_risks() {
    let srv = spawn_server().await;
    let (status, body) = get(&srv.base, "/api/posture").await;
    assert_eq!(status, 200, "{body}");
    let score = body["posture"]["score"].as_f64().unwrap();
    assert!((0.0..=100.0).contains(&score), "{body}");
    assert!(body["posture"]["band"].is_string());
    assert!(
        body["posture"]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["target"] == "database"),
        "{body}"
    );
    let top = body["top_risks"].as_array().unwrap();
    assert!(!top.is_empty() && top.len() <= 5, "{body}");
    assert_eq!(
        body["summary"]["total"],
        body["summary"]["total"].as_u64().unwrap()
    );
    assert!(body["coverage"]["targets"].is_array());
    assert!(body["nfrs"].is_array(), "{body}");
}

/// Suppressing a finding moves it from `risks` to `suppressed` with the
/// reason attached; the row comes back hash-chained.
#[tokio::test]
async fn suppress_moves_a_risk_aside() {
    let srv = spawn_server().await;
    let (_, before) = get(&srv.base, "/api/risks").await;
    let id = before["risks"][0]["id"].as_str().unwrap().to_string();
    let total = before["summary"]["total"].as_u64().unwrap();

    let (status, row) = post(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        json!({"reason": "accepted until Q1", "expires_in_days": 30, "actor": "ops"}),
    )
    .await;
    assert_eq!(status, 201, "{row}");
    assert_eq!(row["risk_id"], id);
    assert_eq!(row["actor"], "ops");
    assert!(row["expires_at_ns"].as_i64().unwrap() > row["at_ns"].as_i64().unwrap());
    assert!(row["prev_hash"].is_null());
    assert!(row["new_hash"].is_string());

    let (_, after) = get(&srv.base, "/api/risks").await;
    assert_eq!(after["summary"]["total"], total - 1, "{after}");
    assert_eq!(after["summary"]["suppressed"], 1);
    assert!(after["risks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["id"] != id));
    let hidden = &after["suppressed"][0];
    assert_eq!(hidden["id"], id);
    assert_eq!(hidden["suppression"]["reason"], "accepted until Q1");

    // A second suppression of the same finding chains onto the first.
    let (status, again) = post(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        json!({"reason": "extended", "actor": "ops"}),
    )
    .await;
    assert_eq!(status, 201, "{again}");
    assert_eq!(again["prev_hash"], row["new_hash"]);
}

#[tokio::test]
async fn suppress_validates_input_and_unknown_ids() {
    let srv = spawn_server().await;
    let (status, body) = post(
        &srv.base,
        "/api/risks/r_nope/suppress",
        json!({"reason": "x", "actor": "ops"}),
    )
    .await;
    assert_eq!(status, 404, "{body}");
    let (_, before) = get(&srv.base, "/api/risks").await;
    let id = before["risks"][0]["id"].as_str().unwrap();
    let (status, body) = post(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        json!({"reason": "  ", "actor": "ops"}),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    let (status, body) = post(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        json!({"reason": "x", "expires_in_days": 0, "actor": "ops"}),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    let (status, body) = post(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        json!({"reason": "x"}),
    )
    .await;
    assert_eq!(status, 400, "actor is required while auth is open: {body}");
}

/// Scoped principals: an `env` outside the scopes is a 403; a viewer may
/// read the scan but not suppress.
#[tokio::test]
async fn risks_respect_scopes_and_roles() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "risk-viewer", "viewer", &["demo"]).await;
    let (status, body) = get_auth(&srv.base, "/api/risks?env=prod", &viewer).await;
    assert_eq!(status, 403, "{body}");
    let (status, body) = get_auth(&srv.base, "/api/posture?env=demo", &viewer).await;
    assert_eq!(status, 200, "{body}");
    let (_, risks) = get_auth(&srv.base, "/api/risks", &viewer).await;
    let id = risks["risks"][0]["id"].as_str().unwrap();
    let (status, body) = post_auth(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        &viewer,
        json!({"reason": "nope"}),
    )
    .await;
    assert_eq!(status, 403, "{body}");
    let operator = add_scoped_token(&srv, "risk-operator", "operator", &["demo"]).await;
    let (status, body) = post_auth(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        &operator,
        json!({"reason": "accepted"}),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["actor"], "risk-operator");
}

fn risk_id(report: &Value, rule: &str, kind: Option<&str>) -> String {
    report["risks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule"] == rule && kind.is_none_or(|k| r["recommended_kind"] == k))
        .unwrap_or_else(|| panic!("no {rule} risk in {report}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Register a definition with the Redis server `system` of `environment` as
/// its target, and with steps that name its address and its container.
async fn register_a_redis(srv: &TestServer, system: &str, environment: &str) {
    let toon = format!(
        "title: {system} drill of {environment}
target:
  system: {system}
  technology: redis
  environment: {environment}
method[2]:
  - name: ping
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-redis
      function: simulate-hang
      arguments:
        redis_host: cache.{environment}.example.org
        redis_port: 6379
  - name: pause
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: {system}-1
"
    );
    let hash = tumult_lake::definition_hash(&toon);
    let definition = tumult_lake::RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: format!("{system} drill of {environment}"),
        definition_toon: toon,
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    };
    exec_write(srv, move |writer| {
        writer
            .register_definition(&definition)
            .map_err(|e| e.to_string())
    })
    .await;
}

/// The rows of the registry and of the drafts.
fn kept(srv: &TestServer) -> Vec<Value> {
    let sql = "SELECT (SELECT count(*) FROM run_registry) AS registry, \
               (SELECT count(*) FROM experiment_drafts) AS drafts";
    let reader = tumult_lake::Store::at(&srv.db_path).read_only().unwrap();
    reader.query_json_rows(sql).unwrap()
}

/// A discipline gap becomes the draft of a fault that fits the target, with
/// the discipline of the gap, plus an autopilot candidate with a `risk`
/// trigger. Asking again gives the same draft.
#[tokio::test]
async fn recommend_drafts_a_fault_that_fits_the_target_and_proposes_a_candidate() {
    let srv = spawn_server().await;
    register_a_redis(&srv, "database", "demo").await;
    let (_, report) = get(&srv.base, "/api/risks").await;
    let id = risk_id(&report, "discipline_gap", Some("robustness"));
    let path = format!("/api/risks/{id}/recommend");

    let (status, body) = post(&srv.base, &path, json!({})).await;

    assert_eq!(status, 201, "{body}");
    assert_eq!(body["risk_id"], id);
    assert_eq!(body["recommendation"]["type"], "scaffold");
    assert_eq!(body["recommendation"]["kind"], "robustness");
    assert_eq!(body["recommendation"]["target"], "database");
    let plugin = body["recommendation"]["plugin"].as_str().unwrap();
    assert!(
        ["tumult-db-redis", "tumult-containers"].contains(&plugin),
        "a fault of a Redis server in a container: {body}"
    );
    let exp = &body["experiment"];
    assert_eq!(exp["registered"], true);
    let toon = exp["toon"].as_str().unwrap();
    let definition =
        tumult_core::engine::parse_experiment(toon).unwrap_or_else(|e| panic!("{e}:\n{toon}"));
    assert_eq!(definition.kind, tumult_core::types::TestKind::Robustness);
    assert_eq!(
        tumult_intelligence::agent_policy::lacks(&definition, Default::default()),
        []
    );
    let target = definition.target.expect("the definition names its target");
    assert_eq!(target.system, "database");
    assert_eq!(target.environment.as_deref(), Some("demo"));
    let cand = &body["candidate"];
    assert_eq!(cand["trigger"]["type"], "risk");
    assert_eq!(cand["trigger"]["risk_id"], id);
    assert_eq!(cand["playbook_experiment"], exp["name"]);
    assert_eq!(cand["plugin"], plugin);
    assert!(body["validator"]["enactable"].is_boolean(), "{body}");
    // No autopilot policy on the test server: validated, not gated.
    assert!(body["decision"].is_null(), "{body}");

    let draft = format!("/api/drafts/{}", exp["draft"]["id"].as_str().unwrap());
    let (status, read) = get(&srv.base, &draft).await;
    assert_eq!((status, &read["definition_toon"]), (200, &json!(toon)));
    assert_eq!(read["registry_id"], exp["registry_id"], "{read}");
    let (status, again) = post(&srv.base, &path, json!({})).await;
    assert_eq!(status, 201, "{again}");
    assert_eq!(again["experiment"]["registry_id"], exp["registry_id"]);
    assert_eq!(again["experiment"]["registered"], false, "the same draft");
}

/// Nothing says what kind of system the target is, or nothing fits a test
/// of the discipline: the answer says so and nothing is kept.
#[tokio::test]
async fn recommend_keeps_nothing_when_no_test_fits_the_target() {
    let srv = spawn_server().await;
    let (_, report) = get(&srv.base, "/api/risks").await;
    let ask = |kind: &str| {
        let id = risk_id(&report, "discipline_gap", Some(kind));
        format!("/api/risks/{id}/recommend")
    };
    let before = kept(&srv);

    let (status, body) = post(&srv.base, &ask("robustness"), json!({})).await;

    assert_eq!(status, 422, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(
        error.starts_with("no robustness test fits database: no registered experiment"),
        "{body}"
    );
    assert_eq!(kept(&srv), before);

    register_a_redis(&srv, "database", "demo").await;
    let before = kept(&srv);
    let (status, body) = post(&srv.base, &ask("performance"), json!({})).await;
    assert_eq!(status, 422, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("no performance test"),
        "{body}"
    );
    assert_eq!(kept(&srv), before);
}

/// The target has the same name in an environment that the caller does not
/// see: the answer tells nothing of it.
#[tokio::test]
async fn recommend_tells_nothing_of_an_environment_the_caller_does_not_see() {
    let srv = spawn_server().await;
    register_a_redis(&srv, "database", "hidden-env").await;
    let operator = add_scoped_token(&srv, "rec-operator", "operator", &["demo"]).await;
    let (_, report) = get_auth(&srv.base, "/api/risks", &operator).await;
    let id = risk_id(&report, "discipline_gap", Some("robustness"));
    let path = format!("/api/risks/{id}/recommend");

    let (status, body) = post_auth(&srv.base, &path, &operator, json!({})).await;

    assert_eq!(status, 422, "{body}");
    assert!(!body.to_string().contains("hidden-env"), "{body}");
    assert!(
        body.to_string().contains("no registered experiment"),
        "{body}"
    );

    // With one in its own environment the draft is of that one alone.
    register_a_redis(&srv, "database", "demo").await;
    let (status, body) = post_auth(&srv.base, &path, &operator, json!({})).await;
    assert_eq!(status, 201, "{body}");
    assert!(!body.to_string().contains("hidden-env"), "{body}");
    let draft = body["experiment"]["draft"]["id"].as_str().unwrap();
    let other = add_scoped_token(&srv, "rec-other", "viewer", &["hidden-env"]).await;
    let path = format!("/api/drafts/{draft}");
    assert_eq!(get_auth(&srv.base, &path, &operator).await.0, 200);
    assert_eq!(get_auth(&srv.base, &path, &other).await.0, 404);
}

/// A failed-run finding asks for a rerun of an experiment that was never
/// registered (404); viewers are refused (403); unknown ids are 404. The
/// 422 for disciplines with no automated fault (security) is covered by
/// the handler's unit tests; the seed has no critical target to raise it.
#[tokio::test]
async fn recommend_refuses_what_it_cannot_automate() {
    let _env = point_discovery_at_workspace_plugins();
    let srv = spawn_server().await;
    let (_, report) = get(&srv.base, "/api/risks").await;
    let failed = risk_id(&report, "latest_run_failed", None);
    let (status, body) = post(
        &srv.base,
        &format!("/api/risks/{failed}/recommend"),
        json!({}),
    )
    .await;
    assert_eq!(status, 404, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("cache-stampede"),
        "{body}"
    );
    let (status, _) = post(&srv.base, "/api/risks/r_nope/recommend", json!({})).await;
    assert_eq!(status, 404);
    let viewer = add_scoped_token(&srv, "rec-viewer", "viewer", &["demo"]).await;
    let dr = risk_id(&report, "discipline_gap", Some("robustness"));
    let (status, body) = post_auth(
        &srv.base,
        &format!("/api/risks/{dr}/recommend"),
        &viewer,
        json!({}),
    )
    .await;
    assert_eq!(status, 403, "{body}");
}

/// Register a definition with the name `name` that has one step and no target.
/// Returns its id.
async fn register_a_step(srv: &TestServer, name: &str) -> String {
    let toon = crate::common::RUN_TOON.replace("api run test experiment", name);
    let hash = tumult_lake::definition_hash(&toon);
    let definition = tumult_lake::RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: name.into(),
        definition_toon: toon,
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    };
    let id = definition.id.clone();
    exec_write(srv, move |writer| {
        writer
            .register_definition(&definition)
            .map_err(|e| e.to_string())
    })
    .await;
    id
}

/// Ask for the test of the finding `finding`.
async fn press(srv: &TestServer, finding: &Value) -> (u16, Value) {
    let id = finding["id"].as_str().unwrap();
    post(&srv.base, &format!("/api/risks/{id}/recommend"), json!({})).await
}

/// The findings of `rule` in `report`.
fn of_rule<'r>(report: &'r Value, rule: &str) -> Vec<&'r Value> {
    let risks = report["risks"].as_array().unwrap();
    risks.iter().filter(|r| r["rule"] == rule).collect()
}

/// The finding names the definition by its id, and it is that one that is
/// started, also when a newer one has its name.
#[tokio::test]
async fn a_definition_that_never_ran_is_the_test_of_its_finding() {
    let srv = spawn_server().await;
    let id = register_a_step(&srv, "shop/checkout drill").await;
    let (_, report) = get(&srv.base, "/api/risks").await;

    let (status, body) = press(&srv, of_rule(&report, "never_run_definition")[0]).await;

    assert_eq!(status, 201, "{body}");
    assert_eq!(body["experiment"]["registry_id"], id);
    assert_eq!(body["experiment"]["name"], "shop/checkout drill");
    assert_eq!(body["experiment"]["draft"], Value::Null);
    assert_eq!(body["recommendation"]["type"], "rerun");
    assert_eq!(body["recommendation"]["experiment"], "shop/checkout drill");
}

/// A name may hold a slash, as the file of an experiment in a folder does.
#[tokio::test]
async fn a_failed_experiment_with_a_slash_in_its_name_is_found_to_run_again() {
    let srv = spawn_server().await;
    let mut runs = recovery_runs("shop/orders", "shop/cart", "shop/ledger");
    // A run that failed with no objective is a finding of the run itself.
    runs[1].0.status = ExperimentStatus::Deviated;
    let names: Vec<String> = runs
        .iter()
        .map(|(j, _)| j.experiment_title.clone())
        .collect();
    store_runs(&srv, runs).await;
    let mut ids = std::collections::BTreeMap::new();
    for name in names {
        ids.insert(name.clone(), register_a_step(&srv, &name).await);
    }
    let (_, report) = get(&srv.base, "/api/risks").await;

    let mut rules = BTreeSet::new();
    for rule in [
        "latest_run_failed",
        "objective_breached",
        "recovery_target_missed",
    ] {
        for finding in of_rule(&report, rule) {
            let title = finding["title"].as_str().unwrap();
            let detail = finding["detail"].as_str().unwrap();
            let named = |name: &&String| title.contains(*name) || detail.contains(*name);
            let Some(name) = ids.keys().find(named) else {
                continue;
            };
            let (status, body) = press(&srv, finding).await;
            assert_eq!(status, 201, "{finding}: {body}");
            assert_eq!(body["experiment"]["registry_id"], ids[name], "{finding}");
            rules.insert(rule);
        }
    }
    assert!(rules.contains("latest_run_failed"), "{report}");
    assert!(rules.contains("objective_breached"), "{report}");
}

/// The finding names a discipline, not an experiment: the newest experiment
/// of that discipline that is registered runs again.
#[tokio::test]
async fn stale_evidence_runs_the_newest_registered_experiment_of_its_discipline_again() {
    let srv = spawn_server().await;
    let run = |name: &str, kind: TestKind, days: i64| {
        let (mut journal, definition) =
            dr_run(name, "orders", ExperimentStatus::Completed, no_outage(9.0));
        journal.objectives = None;
        journal.kind = kind;
        journal.started_at_ns = now_ns() - days * 86_400 * NS;
        journal.ended_at_ns = journal.started_at_ns + 60 * NS;
        (journal, definition)
    };
    let runs = vec![
        run("orders oldest", TestKind::Chaos, 60),
        run("orders older", TestKind::Chaos, 50),
        run("orders not registered", TestKind::Chaos, 40),
        run("orders under load", TestKind::Performance, 35),
    ];
    store_runs(&srv, runs).await;
    register_a_step(&srv, "orders oldest").await;
    register_a_step(&srv, "orders under load").await;
    let older = register_a_step(&srv, "orders older").await;
    let (_, report) = get(&srv.base, "/api/risks").await;
    let stale = of_rule(&report, "stale_evidence");
    let of_chaos = stale.iter().find(|r| r["subject"] == "chaos").unwrap();

    let (status, body) = press(&srv, of_chaos).await;

    assert_eq!(status, 201, "{body}");
    assert_eq!(body["experiment"]["registry_id"], older, "{body}");
}

/// With no registered experiment to run again, a draft that fits is made, and
/// the answer is about the target, not about an experiment named `chaos`.
#[tokio::test]
async fn stale_evidence_with_no_registered_experiment_asks_for_a_draft() {
    let srv = spawn_server().await;
    let (mut journal, definition) = dr_run(
        "orders by hand",
        "orders",
        ExperimentStatus::Completed,
        no_outage(9.0),
    );
    journal.kind = TestKind::Chaos;
    journal.started_at_ns = now_ns() - 40 * 86_400 * NS;
    store_runs(&srv, vec![(journal, definition)]).await;
    let (_, report) = get(&srv.base, "/api/risks").await;
    let stale = of_rule(&report, "stale_evidence");

    let (status, body) = press(&srv, stale[0]).await;

    assert_eq!(status, 422, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.starts_with("no chaos test fits orders"), "{body}");
}

/// The list says of each finding what the press answers, in the same words,
/// and to read the list keeps nothing.
#[tokio::test]
async fn the_list_says_of_each_finding_what_the_press_answers() {
    let srv = spawn_server().await;
    register_a_redis(&srv, "database", "demo").await;
    register_a_step(&srv, "never run").await;
    store_runs(&srv, recovery_runs("orders", "cart", "ledger")).await;
    let pentest = manual_record("p", ExerciseType::Pentest, "edge", ManualOutcome::Passed);
    add_verified(&srv, pentest).await;
    let before = kept(&srv);

    let (status, report) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{report}");
    assert_eq!(kept(&srv), before, "to read the list keeps nothing");
    let mut said = BTreeSet::new();
    for finding in report["risks"].as_array().unwrap() {
        let test = &finding["test"];
        let (status, body) = press(&srv, finding).await;
        assert_eq!(test["can_make"], status == 201, "{finding}: {body}");
        if status == 201 {
            assert_eq!(*test, json!({"can_make": true}));
        } else {
            let what_to_do = test["what_to_do"].as_str().unwrap();
            let both = format!("{}. {what_to_do}", test["why_not"].as_str().unwrap());
            assert_eq!(both, body["error"].as_str().unwrap(), "{finding}");
            assert!(what_to_do.len() < 120, "one short line: {what_to_do}");
        }
        said.insert(status);
    }
    assert_eq!(said, BTreeSet::from([201, 404, 422]), "{report}");
}

/// A finding that was accepted has its answer too.
#[tokio::test]
async fn an_accepted_finding_says_whether_a_test_can_be_made() {
    let srv = spawn_server().await;
    register_a_redis(&srv, "database", "demo").await;
    let (_, report) = get(&srv.base, "/api/risks").await;
    let id = risk_id(&report, "discipline_gap", Some("robustness"));
    let accept = json!({"reason": "known", "actor": "olle"});
    let (status, body) = post(&srv.base, &format!("/api/risks/{id}/suppress"), accept).await;
    assert_eq!(status, 201, "{body}");

    let (_, report) = get(&srv.base, "/api/risks").await;

    let accepted = &report["suppressed"][0];
    assert_eq!(accepted["id"], id, "{report}");
    assert_eq!(accepted["test"]["can_make"], true, "{accepted}");
}

/// Only who may press the button is told: not a viewer, and not an agent,
/// which reads the same as every role.
#[tokio::test]
async fn a_viewer_and_an_agent_are_not_told_whether_a_test_can_be_made() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "olle", "operator", &["demo"]).await;
    let viewer = add_scoped_token(&srv, "vera", "viewer", &["demo"]).await;
    let of_agent = reqwest::Client::new()
        .get(format!("{}/api/risks", srv.base))
        .bearer_auth(&operator)
        .header("tumult-agent-client", "an agent")
        .send()
        .await
        .unwrap();
    let to_agent: Value = of_agent.json().await.unwrap();
    let (_, to_viewer) = get_auth(&srv.base, "/api/risks", &viewer).await;
    let (_, to_operator) = get_auth(&srv.base, "/api/risks", &operator).await;

    let told = |report: &Value| {
        let risks = report["risks"].as_array().unwrap();
        assert!(!risks.is_empty(), "{report}");
        risks.iter().filter(|r| r.get("test").is_some()).count()
    };
    assert_eq!((told(&to_viewer), told(&to_agent)), (0, 0));
    assert_eq!(
        told(&to_operator),
        to_operator["risks"].as_array().unwrap().len()
    );
}

/// The reason is of the environment of the finding, and names nothing of one
/// that the caller does not see.
#[tokio::test]
async fn the_list_tells_nothing_of_an_environment_the_caller_does_not_see() {
    let srv = spawn_server().await;
    register_a_redis(&srv, "database", "hidden-env").await;
    let operator = add_scoped_token(&srv, "olle", "operator", &["demo"]).await;
    let robustness = |report: &Value| {
        let id = risk_id(report, "discipline_gap", Some("robustness"));
        let risks = report["risks"].as_array().unwrap();
        risks.iter().find(|r| r["id"] == id).unwrap()["test"].clone()
    };

    let (_, scoped) = get_auth(&srv.base, "/api/risks", &operator).await;

    let test = robustness(&scoped);
    assert_eq!(test["can_make"], false, "{test}");
    assert!(!test.to_string().contains("hidden-env"), "{test}");
    let why = test["why_not"].as_str().unwrap();
    assert!(why.contains("no registered experiment"), "{test}");

    register_a_redis(&srv, "database", "demo").await;
    let (_, scoped) = get_auth(&srv.base, "/api/risks", &operator).await;
    assert_eq!(robustness(&scoped), json!({"can_make": true}));
}

/// The seed's root spans carry the target but the action spans do not, so
/// the `tumult` service reports level `none` with the target keys missing;
/// the contract and the summary come with it.
#[tokio::test]
async fn otel_conformance_reports_per_service_contract_coverage() {
    let srv = spawn_server().await;
    let (status, body) = get(&srv.base, "/api/otel/conformance?range=24h").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["contract"]["target"].as_array().unwrap().len(), 3);
    assert_eq!(body["contract"]["spine"].as_array().unwrap().len(), 4);
    let services = body["services"].as_array().unwrap();
    let tumult = services
        .iter()
        .find(|s| s["service"] == "tumult")
        .unwrap_or_else(|| panic!("{body}"));
    assert!(tumult["spans"].as_u64().unwrap() >= 2);
    assert_eq!(tumult["level"], "none");
    let missing: Vec<&str> = tumult["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert!(missing.contains(&"resilience.target.system"), "{tumult}");
    assert!(missing.contains(&"ict.entity.id"), "{tumult}");
    let keys = tumult["keys"].as_array().unwrap();
    let system = keys
        .iter()
        .find(|k| k["key"] == "resilience.target.system")
        .unwrap();
    assert!(
        system["present"].as_u64().unwrap() >= 1,
        "root spans carry it: {tumult}"
    );
    assert_eq!(body["summary"]["services"], services.len());
    let (status, body) = get(&srv.base, "/api/otel/conformance?range=bogus").await;
    assert_eq!(status, 400, "{body}");
}

/// A record of `exercise` named `name` against `target` in `demo`, ended
/// with `outcome` an hour ago and entered by alice.
pub(crate) fn manual_record(
    name: &str,
    exercise: ExerciseType,
    target: &str,
    outcome: ManualOutcome,
) -> NewManualExperiment {
    NewManualExperiment {
        experiment_name: name.into(),
        exercise_type: exercise,
        executed_at_ns: now_ns() - 3600 * NS,
        hypothesis: "the service holds".into(),
        method: "by hand".into(),
        outcome,
        hypothesis_met: Some(outcome == ManualOutcome::Passed),
        findings: None,
        action_items: vec![],
        target_system: Some(target.into()),
        target_environment: Some("demo".into()),
        blast_radius: None,
        recovery_time_s: None,
        duration_s: None,
        entered_by: "alice".into(),
        attestation: "attested".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: tumult_lake::ExerciseDetail::default(),
    }
}

/// Enter `record` and have a second person verify it.
pub(crate) async fn add_verified(srv: &TestServer, record: NewManualExperiment) {
    exec_write(srv, move |writer| {
        let id = writer
            .create_manual_draft(&record)
            .map_err(|e| e.to_string())?;
        writer
            .submit_manual(&id, None, "alice")
            .map_err(|e| e.to_string())?;
        writer
            .verify_manual(&id, "bob", None)
            .map_err(|e| e.to_string())
    })
    .await;
}

/// `discipline:status` of every coverage cell of `target`.
fn coverage_of(report: &Value, target: &str) -> Vec<String> {
    let row = report["coverage"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["target"] == target)
        .unwrap_or_else(|| panic!("no coverage row of {target} in {report}"));
    row["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let kind = c["kind"].as_str().unwrap();
            format!("{kind}:{}", c["status"].as_str().unwrap())
        })
        .collect()
}

/// `rule:subject` of every finding about `target`, sorted.
fn findings_of(report: &Value, target: &str) -> Vec<String> {
    let mut rows: Vec<String> = report["risks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["target"] == target)
        .map(|r| {
            let rule = r["rule"].as_str().unwrap();
            format!("{rule}:{}", r["subject"].as_str().unwrap())
        })
        .collect();
    rows.sort();
    rows
}

/// A server span of `service` in the checkout trace, the child of
/// `parent` when one is given.
fn call_span(service: &str, span_id: &str, parent: Option<&str>) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - 60 * NS,
        trace_id: "trace-checkout".into(),
        span_id: span_id.into(),
        parent_span_id: parent.map(str::to_string),
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        service_name: service.into(),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// The disciplines of the evidence rows of `experiment` in a DORA
/// article document.
fn evidence_kinds(doc: &Value, experiment: &str) -> BTreeSet<Option<String>> {
    doc["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["entities"].as_array().unwrap())
        .flat_map(|e| e["evidence"].as_array().unwrap())
        .filter(|row| row["experiment"] == experiment)
        .map(|row| row["kind"].as_str().map(str::to_string))
        .collect()
}

/// A pentest is security evidence in the risk view, as it is in the
/// DORA score: its target is covered in security and not in chaos.
#[tokio::test]
async fn a_verified_pentest_covers_its_target_in_security_and_not_in_chaos() {
    let srv = spawn_server().await;
    let pentest = manual_record(
        "edge-pentest",
        ExerciseType::Pentest,
        "edge",
        ManualOutcome::Passed,
    );
    add_verified(&srv, pentest).await;

    let (status, body) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        coverage_of(&body, "edge"),
        [
            "chaos:missing",
            "performance:missing",
            "robustness:missing",
            "security:covered"
        ]
    );
}

/// A tabletop is no test under the default house parameters: it counts
/// towards no discipline. A target whose only evidence is a tabletop is
/// covered in nothing, has a gap in every core discipline, has no
/// freshness and scores 0, and as a service that others call it is an
/// untested dependency. The record stays in the list of the target, so
/// a failed tabletop still raises its own finding, which names no
/// discipline to test next.
#[tokio::test]
async fn a_target_whose_only_evidence_is_a_tabletop_has_no_discipline_covered() {
    let srv = spawn_server().await;
    // checkout calls ledger.
    exec_write(&srv, |writer| {
        writer
            .insert_spans(&[
                call_span("checkout", "span-checkout", None),
                call_span("ledger", "span-ledger", Some("span-checkout")),
            ])
            .map_err(|e| e.to_string())
    })
    .await;
    let tabletop = manual_record(
        "ledger-tabletop",
        ExerciseType::Tabletop,
        "ledger",
        ManualOutcome::Failed,
    );
    add_verified(&srv, tabletop).await;

    let (status, risks) = get(&srv.base, "/api/risks").await;
    assert_eq!(status, 200, "{risks}");
    assert_eq!(
        coverage_of(&risks, "ledger"),
        [
            "chaos:missing",
            "performance:missing",
            "robustness:missing",
            "security:missing"
        ]
    );
    assert_eq!(
        findings_of(&risks, "ledger"),
        [
            "discipline_gap:chaos",
            "discipline_gap:performance",
            "discipline_gap:robustness",
            "latest_run_failed:ledger-tabletop",
            "untested_dependency:dependency"
        ]
    );
    let failed = risks["risks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule"] == "latest_run_failed" && r["subject"] == "ledger-tabletop")
        .unwrap();
    assert_eq!(failed["recommended_kind"], Value::Null, "{failed}");

    let (status, posture) = get(&srv.base, "/api/posture").await;
    assert_eq!(status, 200, "{posture}");
    let ledger = posture["posture"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["target"] == "ledger")
        .unwrap_or_else(|| panic!("no posture of ledger in {posture}"));
    assert_eq!(ledger["components"]["coverage"], 0.0, "{ledger}");
    assert_eq!(ledger["components"]["freshness"], Value::Null, "{ledger}");
    assert_eq!(ledger["score"], 0.0, "{ledger}");
    assert_eq!(ledger["band"], "poor", "{ledger}");
}

/// The house parameters are the one source of the discipline of a manual
/// exercise. A house that counts a tabletop as chaos, and lists no other
/// type, gets the tabletop as chaos evidence in the risk view, in the
/// DORA score and on the Star Map, and a drill as evidence of no
/// discipline in all three.
#[tokio::test]
async fn a_house_that_counts_a_tabletop_as_chaos_moves_every_view_alike() {
    let house = tempfile::TempDir::new().unwrap();
    let org_file = house.path().join("org.yaml");
    let manual_kinds = "score:\n  manual_kinds: {tabletop: chaos}\n";
    std::fs::write(
        &org_file,
        format!("{}{manual_kinds}", crate::dora::REGISTER),
    )
    .unwrap();
    let srv = spawn_server_with_score_file(org_file).await;
    crate::dora::register(&srv).await;
    let tabletop = manual_record(
        "api-tabletop",
        ExerciseType::Tabletop,
        "payments-api",
        ManualOutcome::Passed,
    );
    let drill = manual_record(
        "archive-drill",
        ExerciseType::Drill,
        "ledger-archive",
        ManualOutcome::Passed,
    );
    add_verified(&srv, tabletop).await;
    add_verified(&srv, drill).await;

    let (status, risks) = get(&srv.base, "/api/risks").await;
    assert_eq!(status, 200, "{risks}");
    assert_eq!(
        coverage_of(&risks, "payments-api"),
        [
            "chaos:covered",
            "performance:missing",
            "robustness:missing",
            "security:missing"
        ]
    );
    assert_eq!(
        coverage_of(&risks, "ledger-archive"),
        [
            "chaos:missing",
            "performance:missing",
            "robustness:missing",
            "security:missing"
        ]
    );

    let (status, dora) = get(&srv.base, "/api/dora/24?entity=cif-0001").await;
    assert_eq!(status, 200, "{dora}");
    assert_eq!(dora["params"]["source"], "org_file", "{dora}");
    assert_eq!(
        evidence_kinds(&dora, "api-tabletop"),
        BTreeSet::from([Some("chaos".to_string())]),
        "{dora}"
    );
    let drill_kinds = evidence_kinds(&dora, "archive-drill");
    assert!(drill_kinds.iter().all(Option::is_none), "{drill_kinds:?}");

    let (status, map) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{map}");
    let on_the_map = |system: &str| {
        let node = crate::starmap::node(&map, system);
        node.unwrap_or_else(|| panic!("no {system} in {map}"))["evidence"]["by_discipline"].clone()
    };
    assert_eq!(on_the_map("sys:demo/payments-api")["chaos"], "covered");
    assert_eq!(
        on_the_map("sys:demo/ledger-archive")["robustness"],
        "missing"
    );
}

/// A stored run: its journal and its definition.
pub(crate) type StoredRun = (Journal, Experiment);

/// The journal of the dr run `name` of `system` in `demo`, ended
/// `status` an hour ago, with the objectives the runner wrote.
fn dr_run(
    name: &str,
    system: &str,
    status: ExperimentStatus,
    objectives: ObjectiveOutcome,
) -> StoredRun {
    let started_at_ns = now_ns() - 3600 * NS;
    let journal = Journal {
        experiment_title: name.into(),
        kind: TestKind::Dr,
        started_at_ns,
        ended_at_ns: started_at_ns + 60 * NS,
        duration_ms: 60_000,
        objectives: Some(objectives),
        ..tumult_lake::duckdb_store::sample_journal(name, status)
    };
    let definition = Experiment {
        title: name.into(),
        target: Some(ExperimentTarget {
            system: system.into(),
            technology: None,
            environment: Some("demo".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// A blocking verdict of `kind` against `threshold`, as the runner writes
/// it: a run that did not recover has a lower bound and no margin.
fn objective(
    kind: NfrKind,
    threshold: f64,
    observed: Option<f64>,
    state: NfrState,
    recovered: Option<bool>,
) -> NfrVerdict {
    NfrVerdict {
        nfr_id: kind.to_string(),
        kind,
        metric: "recovery.mttr_s".into(),
        operator: NfrOperator::Lte,
        threshold,
        observed,
        state,
        margin: observed
            .filter(|_| recovered != Some(false))
            .map(|o| threshold - o),
        criticality: NfrCriticality::Blocking,
        recovered,
        reason: None,
    }
}

/// The objectives of a run that saw no outage: its RTO is inconclusive.
fn no_outage(rto_target_s: f64) -> ObjectiveOutcome {
    ObjectiveOutcome {
        rto_target_s: Some(rto_target_s),
        verdicts: vec![objective(
            NfrKind::Rto,
            rto_target_s,
            None,
            NfrState::Inconclusive,
            None,
        )],
        ..ObjectiveOutcome::default()
    }
}

/// Three dr runs: `<not_back>-failover` did not recover within a watch of
/// 29.1 s against an RTO of 2 s, `<unseen>-switchover` saw no outage, and
/// `<lossy>-restore` recovered in 3 s and lost 2.035 s of data against an
/// RPO of 1 s.
pub(crate) fn recovery_runs(not_back: &str, unseen: &str, lossy: &str) -> Vec<StoredRun> {
    let never_back = ObjectiveOutcome {
        rto_target_s: Some(2.0),
        verdicts: vec![objective(
            NfrKind::Rto,
            2.0,
            Some(29.1),
            NfrState::Breached,
            Some(false),
        )],
        ..ObjectiveOutcome::default()
    };
    let lost_data = ObjectiveOutcome {
        rto_target_s: Some(30.0),
        rto_measured_s: Some(3.0),
        rpo_target_s: Some(1.0),
        rpo_measured_s: Some(2.035),
        verdicts: vec![
            objective(NfrKind::Rto, 30.0, Some(3.0), NfrState::Met, Some(true)),
            objective(NfrKind::Rpo, 1.0, Some(2.035), NfrState::Breached, None),
        ],
    };
    vec![
        dr_run(
            &format!("{not_back}-failover"),
            not_back,
            ExperimentStatus::Deviated,
            never_back,
        ),
        dr_run(
            &format!("{unseen}-switchover"),
            unseen,
            ExperimentStatus::Completed,
            no_outage(30.0),
        ),
        dr_run(
            &format!("{lossy}-restore"),
            lossy,
            ExperimentStatus::Deviated,
            lost_data,
        ),
    ]
}

/// Store `runs` as journals.
pub(crate) async fn store_runs(srv: &TestServer, runs: Vec<StoredRun>) {
    exec_write(srv, move |writer| {
        for (journal, definition) in &runs {
            writer
                .ingest_journal(journal, Some(definition))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

/// A verified manual `exercise` named `name` of `target` that recovered in
/// `recovery_s` against an RTO of 3600 s and lost 60 s of data against an
/// RPO of 300 s.
fn dr_record(
    name: &str,
    exercise: ExerciseType,
    target: &str,
    recovery_s: f64,
) -> NewManualExperiment {
    NewManualExperiment {
        recovery_time_s: Some(recovery_s),
        exercise: ExerciseDetail {
            rto_target_s: Some(3600.0),
            rpo_target_s: Some(300.0),
            rpo_measured_s: Some(60.0),
            ..ExerciseDetail::default()
        },
        ..manual_record(name, exercise, target, ManualOutcome::Passed)
    }
}

/// The finding of `rule` about `target`.
fn finding<'a>(report: &'a Value, target: &str, rule: &str) -> &'a Value {
    report["risks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["target"] == target && r["rule"] == rule)
        .unwrap_or_else(|| panic!("no {rule} about {target} in {report}"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// A run that did not recover misses its RTO and says it did not
/// recover. A target whose only dr run saw no outage has an RTO that is
/// not proved. A run that lost more data than its RPO allows misses it.
/// A verified manual failover over its RTO misses it, named as a manual
/// record, and a verified manual restore within its targets proves the
/// RTO of its target. The resilience score gives the run that did not
/// recover 0 for recovery and leaves the run that saw no outage out.
#[tokio::test]
async fn recovery_findings_and_scores_read_what_the_runs_and_records_measured() {
    let srv = spawn_server().await;
    let mut runs = recovery_runs("orders-db", "search", "ledger");
    runs.push(dr_run(
        "catalog-switchover",
        "catalog",
        ExperimentStatus::Completed,
        no_outage(30.0),
    ));
    store_runs(&srv, runs).await;
    let failover = dr_record(
        "payments-db-failover",
        ExerciseType::Failover,
        "payments-db",
        4100.0,
    );
    let restore = dr_record("catalog-restore", ExerciseType::Restore, "catalog", 1200.0);
    add_verified(&srv, failover).await;
    add_verified(&srv, restore).await;

    let (status, risks) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{risks}");
    let not_back = finding(&risks, "orders-db", "recovery_target_missed");
    assert_eq!(not_back["subject"], "orders-db-failover/rto");
    assert!(
        text(not_back, "title").contains("did not recover"),
        "{not_back}"
    );
    assert!(
        text(not_back, "detail").contains("at least 29.1s"),
        "{not_back}"
    );
    let breached = finding(&risks, "orders-db", "objective_breached");
    assert!(
        text(breached, "detail").contains("not recovered"),
        "{breached}"
    );
    let unproved = finding(&risks, "search", "recovery_not_measured");
    assert_eq!(unproved["severity"], "low", "{unproved}");
    assert_eq!(unproved["evidence"], json!(["search-switchover"]));
    let lossy = finding(&risks, "ledger", "rpo_missed");
    assert_eq!(lossy["subject"], "ledger-restore/rpo");
    assert!(
        text(lossy, "title").contains("lost 2.035s of data against an RPO of 1s"),
        "{lossy}"
    );
    let drill = finding(&risks, "payments-db", "recovery_target_missed");
    assert!(
        text(drill, "title").starts_with("Manual record payments-db-failover"),
        "{drill}"
    );
    assert!(text(drill, "detail").contains("time of 4100s"), "{drill}");
    let catalog = findings_of(&risks, "catalog");
    assert!(
        catalog
            .iter()
            .all(|f| !f.starts_with("recovery_") && !f.starts_with("rpo_")),
        "the restore within its targets proves the RTO: {catalog:?}"
    );

    let (status, posture) = get(&srv.base, "/api/posture").await;
    assert_eq!(status, 200, "{posture}");
    let recovery = |target: &str| -> Value {
        posture["posture"]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["target"] == target)
            .unwrap_or_else(|| panic!("no posture of {target} in {posture}"))["components"]
            ["recovery"]
            .clone()
    };
    assert_eq!(recovery("orders-db"), json!(0.0));
    assert_eq!(recovery("search"), Value::Null);
    assert_eq!(recovery("ledger"), json!(100.0));
    assert_eq!(recovery("catalog"), json!(100.0));
    let over = recovery("payments-db").as_f64().unwrap();
    assert!(
        (over - 100.0 * (1.0 - 500.0 / 3600.0)).abs() < 1e-9,
        "{over}"
    );
}

/// Where a manual record counts as a test: its review status on the
/// experiments list, whether the compliance score scores it, the cell of
/// its target in the robustness column of the risk view (none while the
/// target has no row), whether DORA Art. 24 lists it
/// as evidence and the manual records the Star Map counts for its system.
#[derive(Debug, PartialEq)]
struct Counted {
    listed: Option<String>,
    scored: bool,
    robustness: Option<String>,
    in_dora: bool,
    on_the_map: u64,
}

/// Where the record named `name` of `payments-api` counts as a test.
async fn counted(base: &str, name: &str) -> Counted {
    let (status, runs) = get(base, "/api/experiments").await;
    assert_eq!(status, 200, "{runs}");
    let listed = runs["experiments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .map(|r| r["review_status"].as_str().unwrap().to_string());
    let (status, scores) = get(base, "/api/scores").await;
    assert_eq!(status, 200, "{scores}");
    let scored = scores["experiments"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == name);
    let (status, risks) = get(base, "/api/risks").await;
    assert_eq!(status, 200, "{risks}");
    let has_row = risks["coverage"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["target"] == "payments-api");
    let robustness = has_row
        .then(|| coverage_of(&risks, "payments-api"))
        .and_then(|cells| cells.into_iter().find(|c| c.starts_with("robustness:")));
    let (status, dora) = get(base, "/api/dora/24?entity=cif-0001").await;
    assert_eq!(status, 200, "{dora}");
    let in_dora = !evidence_kinds(&dora, name).is_empty();
    let (status, map) = get(base, "/api/starmap").await;
    assert_eq!(status, 200, "{map}");
    // A system with no evidence is not on the map at all.
    let on_the_map = crate::starmap::node(&map, "sys:demo/payments-api")
        .map_or(0, |system| system["evidence"]["manual"].as_u64().unwrap());
    Counted {
        listed,
        scored,
        robustness,
        in_dora,
        on_the_map,
    }
}

/// A draft is a record still being written: no list that counts evidence
/// shows it as a test, not the experiments list, the compliance score, the
/// risk view, the DORA score nor the Star Map. A submitted record is on
/// the experiments list as waiting for review, and a verified one counts
/// everywhere.
#[tokio::test]
async fn a_draft_manual_record_is_no_test_on_any_list_that_counts_evidence() {
    let house = tempfile::TempDir::new().unwrap();
    let org_file = house.path().join("org.yaml");
    std::fs::write(&org_file, crate::dora::REGISTER).unwrap();
    let srv = spawn_server_with_score_file(org_file).await;
    crate::dora::register(&srv).await;
    let base = srv.base.as_str();
    let name = "payments-api restore";
    let record = json!({
        "experiment_name": name,
        "exercise_type": "restore",
        "executed_at_ns": now_ns() - 3600 * NS,
        "hypothesis": "The ledger is back from the nightly backup within the hour",
        "method": "Restore the nightly backup to a fresh host",
        "outcome_status": "passed",
        "hypothesis_met": true,
        "target_system": "payments-api",
        "target_environment": "demo",
        "recovery_time_s": 600.0,
        "rto_target_s": 3600.0,
        "entered_by": "alice",
        "attestation": "I attest this record is the exercise as it was run."
    });
    let (status, made) = post(base, "/api/manual/experiments", record).await;
    assert_eq!(status, 201, "{made}");
    let id = made["id"].as_str().unwrap();
    let nowhere = Counted {
        listed: None,
        scored: false,
        robustness: None,
        in_dora: false,
        on_the_map: 0,
    };
    assert_eq!(counted(base, name).await, nowhere, "a draft");

    let path = format!("/api/manual/experiments/{id}");
    let (status, body) = post(base, &format!("{path}/submit"), json!({"by": "alice"})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        counted(base, name).await,
        Counted {
            listed: Some("submitted".into()),
            ..nowhere
        },
        "a submitted record"
    );

    let (status, body) = post(base, &format!("{path}/verify"), json!({"reviewer": "bob"})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        counted(base, name).await,
        Counted {
            listed: Some("verified".into()),
            scored: true,
            robustness: Some("robustness:covered".into()),
            in_dora: true,
            on_the_map: 1,
        },
        "a verified record"
    );
}

/// The `rule:subject` of each finding about `target` whose rule is one of
/// `rules`.
fn findings_by(report: &Value, target: &str, rules: &[&str]) -> Vec<String> {
    findings_of(report, target)
        .into_iter()
        .filter(|f| rules.iter().any(|rule| f.starts_with(&format!("{rule}:"))))
        .collect()
}

/// A target whose last DR test ran longer ago than its interval is one
/// finding. With no plan that covers it, the DR register gives it as
/// `dr_test_overdue`. A planned DR exercise of the target that is past
/// its due date is the finding of the plan, and the register gives none.
#[tokio::test]
async fn an_overdue_dr_test_is_one_finding_with_or_without_a_plan() {
    let srv = spawn_server().await;
    let mut failover = manual_record(
        "ledger-failover",
        ExerciseType::Failover,
        "ledger",
        ManualOutcome::Passed,
    );
    failover.executed_at_ns = now_ns() - 400 * 86_400 * NS;
    add_verified(&srv, failover).await;
    let overdue = ["dr_test_overdue", "manual_exercise_overdue"];

    let (status, risks) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{risks}");
    assert_eq!(
        findings_by(&risks, "ledger", &overdue),
        ["dr_test_overdue:dr_test"]
    );
    let finding = risks["risks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule"] == "dr_test_overdue")
        .unwrap();
    assert_eq!(finding["environment"], "demo", "{finding}");
    assert_eq!(finding["severity"], "high", "{finding}");
    assert_eq!(finding["recommended_kind"], "dr", "{finding}");

    let plan = json!({
        "name": "ledger failover",
        "exercise_type": "failover",
        "target_system": "ledger",
        "target_environment": "demo",
        "owner": "alice",
        "due_at_ns": now_ns() - 86_400 * NS,
        "interval_days": 365,
        "created_by": "alice",
    });
    let (status, made) = post(&srv.base, "/api/manual/plans", plan).await;
    assert_eq!(status, 201, "{made}");
    let plan_id = made["id"].as_str().unwrap();

    let (status, risks) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{risks}");
    assert_eq!(
        findings_by(&risks, "ledger", &overdue),
        [format!("manual_exercise_overdue:{plan_id}")]
    );
}

/// A blocking verdict on `nfr_id` of kind `rto` against 30 s, with the
/// margin and the `recovered` mark the journal gives it.
fn rto_marked(
    nfr_id: &str,
    observed: f64,
    state: NfrState,
    margin: Option<f64>,
    recovered: Option<bool>,
) -> NfrVerdict {
    NfrVerdict {
        nfr_id: nfr_id.into(),
        kind: NfrKind::Rto,
        metric: "recovery.mttr_s".into(),
        operator: NfrOperator::Lte,
        threshold: 30.0,
        observed: Some(observed),
        state,
        margin,
        criticality: NfrCriticality::Blocking,
        recovered,
        reason: None,
    }
}

/// The objectives of a run with an RTO of 30 s and `verdicts`.
fn rto_of(rto_measured_s: Option<f64>, verdicts: Vec<NfrVerdict>) -> ObjectiveOutcome {
    ObjectiveOutcome {
        rto_target_s: Some(30.0),
        rto_measured_s,
        verdicts,
        ..ObjectiveOutcome::default()
    }
}

/// The recovery part of the resilience score of `target`.
fn recovery_of(posture: &Value, target: &str) -> Value {
    posture["posture"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["target"] == target)
        .unwrap_or_else(|| panic!("no posture of {target} in {posture}"))["components"]["recovery"]
        .clone()
}

/// Whether a run recovered is the mark the lake keeps on its RTO verdict
/// (`nfr_verdicts.recovered`), and nothing else: not a missing margin, and
/// not an objective of kind `rto` of its own.
#[tokio::test]
async fn the_risk_view_reads_whether_a_run_recovered_from_the_lake_alone() {
    let srv = spawn_server().await;
    let marked = rto_of(
        None,
        vec![rto_marked(
            "rto",
            45.0,
            NfrState::Breached,
            Some(-15.0),
            Some(false),
        )],
    );
    let unmarked = rto_of(
        None,
        vec![rto_marked("rto", 45.0, NfrState::Breached, None, None)],
    );
    let own_kind = rto_of(
        Some(3.0),
        vec![
            rto_marked("rto", 3.0, NfrState::Met, Some(27.0), Some(true)),
            rto_marked("rto-spike", 45.0, NfrState::Breached, None, Some(false)),
        ],
    );
    let runs = [
        ("marked", marked),
        ("unmarked", unmarked),
        ("spike", own_kind),
    ]
    .into_iter()
    .map(|(target, objectives)| {
        let name = format!("{target}-failover");
        dr_run(&name, target, ExperimentStatus::Deviated, objectives)
    })
    .collect();
    store_runs(&srv, runs).await;
    let recovery = ["recovery_target_missed", "recovery_not_measured"];

    let (status, risks) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{risks}");
    assert_eq!(
        findings_by(&risks, "marked", &recovery),
        ["recovery_target_missed:marked-failover/rto"]
    );
    let missed = finding(&risks, "marked", "recovery_target_missed");
    assert!(
        text(missed, "title").contains("did not recover"),
        "{missed}"
    );
    assert_eq!(
        findings_by(&risks, "unmarked", &recovery),
        ["recovery_not_measured:rto"]
    );
    let breached = finding(&risks, "unmarked", "objective_breached");
    assert!(
        text(breached, "detail").contains("observed 45"),
        "{breached}"
    );
    assert_eq!(
        findings_by(&risks, "spike", &recovery),
        Vec::<String>::new()
    );
    let spike = finding(&risks, "spike", "objective_breached");
    assert_eq!(spike["subject"], "spike-failover/rto-spike");
    assert!(text(spike, "detail").contains("observed 45"), "{spike}");

    let (status, posture) = get(&srv.base, "/api/posture").await;
    assert_eq!(status, 200, "{posture}");
    assert_eq!(recovery_of(&posture, "marked"), json!(0.0));
    assert_eq!(recovery_of(&posture, "unmarked"), Value::Null);
    assert_eq!(recovery_of(&posture, "spike"), json!(100.0));
}

/// A late DR test and the runs of the last 30 days that measured no
/// recovery are one finding about the target, `dr_test_overdue`, in the
/// risk view and in the posture, which read one list.
#[tokio::test]
async fn an_overdue_dr_test_takes_in_the_runs_that_measured_no_recovery() {
    let srv = spawn_server().await;
    let mut failover = manual_record(
        "ledger-failover",
        ExerciseType::Failover,
        "ledger",
        ManualOutcome::Passed,
    );
    failover.executed_at_ns = now_ns() - 400 * 86_400 * NS;
    add_verified(&srv, failover).await;
    let (mut journal, definition) = dr_run(
        "ledger-switchover",
        "ledger",
        ExperimentStatus::Completed,
        no_outage(30.0),
    );
    journal.post_result = Some(PostResult {
        started_at_ns: journal.ended_at_ns - 30 * NS,
        ended_at_ns: journal.ended_at_ns,
        duration_s: 30.0,
        samples: 30,
        probes: vec![],
        recovery_time_s: 0.0,
        full_recovery: true,
        mttr_s: None,
        impact_observed: Some(false),
        outage_started_at_ns: None,
        recovered_at_ns: None,
    });
    store_runs(&srv, vec![(journal, definition)]).await;
    let about_recovery = [
        "dr_test_overdue",
        "manual_exercise_overdue",
        "recovery_not_measured",
    ];

    let (status, risks) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{risks}");
    assert_eq!(
        findings_by(&risks, "ledger", &about_recovery),
        ["dr_test_overdue:dr_test"]
    );
    let overdue = finding(&risks, "ledger", "dr_test_overdue");
    assert_eq!(
        overdue["evidence"].as_array().unwrap().last(),
        Some(&json!("ledger-switchover")),
        "{overdue}"
    );
    assert!(
        text(overdue, "detail").contains("1 DR run(s) of the last 30 days"),
        "{overdue}"
    );

    let (status, posture) = get(&srv.base, "/api/posture").await;
    assert_eq!(status, 200, "{posture}");
    assert_eq!(posture["summary"], risks["summary"]);
    let mut first: Vec<Value> = risks["risks"].as_array().unwrap()[..5].to_vec();
    for risk in &mut first {
        // The list alone says whether a test can be made.
        risk.as_object_mut().unwrap().remove("test").unwrap();
    }
    assert_eq!(posture["top_risks"], json!(first));
}
