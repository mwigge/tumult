//! A run that an agent asks for, with a fault: the daemon refuses it until
//! the plan has a guard, a rollback, an environment and a blast radius. A
//! person is warned of the same, and asks for the run as before.

use serde_json::{json, Value};

use crate::common::*;
use crate::one_approver::{people, register, People};

/// A fault with nothing an agent has to give it.
pub(crate) const BARE_FAULT: &str = "
title: a bare fault
method[1]:
  - name: break-it
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

/// The same fault with all of it.
pub(crate) const WHOLE_FAULT: &str = "
title: a whole fault
blast_radius: One test
target:
  system: shop
  environment: dev
guards[1]:
  - name: healthy
    min_breaches: 2
    probe:
      name: look
      activity_type: probe
      provider:
        type: native
        plugin: test
        function: noop
      tolerance:
        type: regex
        pattern: \"^ok\"
method[1]:
  - name: break-it
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: mend-it
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

const ALL_FOUR: [&str; 4] = [
    "agent.guard",
    "agent.rollback",
    "agent.environment",
    "agent.blast_radius",
];

/// A token for MCP of olga.
async fn agent_of_olga(p: &People) -> String {
    let ask = json!({"name": "agent of olga", "kind": "mcp"});
    let (status, made) = post_auth(&p.srv.base, "/api/tokens", &p.olga, ask).await;
    assert_eq!(status, 201, "{made}");
    made["token"].as_str().unwrap().to_string()
}

fn rules(answer: &Value, key: &str) -> Vec<String> {
    let named = answer[key].as_array().unwrap_or_else(|| panic!("{answer}"));
    let rule = |one: &Value| one["rule"].as_str().unwrap().to_string();
    named.iter().map(rule).collect()
}

async fn runs(p: &People) -> usize {
    let (_, body) = get_auth(&p.srv.base, "/api/runs", &p.root).await;
    body["runs"].as_array().unwrap().len()
}

#[tokio::test]
async fn an_agent_is_refused_a_fault_that_lacks_what_its_policy_asks_for() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let agent = agent_of_olga(&p).await;
    let id = register(base, &p.olga, BARE_FAULT).await;
    let ask = json!({"registry_id": id, "env": "dev"});

    let (_, seen) = post_auth(base, "/api/runs/dry-run", &agent, ask.clone()).await;
    let (status, asked) = post_auth(base, "/api/runs", &agent, ask).await;

    assert_eq!(seen["allowed"], false, "{seen}");
    assert_eq!(rules(&seen, "refusals"), ALL_FOUR, "{seen}");
    assert_eq!(seen["refusals"][0]["stops"], "run", "{seen}");
    assert_eq!(seen["warnings"], json!([]), "{seen}");
    assert_eq!(status, 422, "{asked}");
    assert_eq!(rules(&asked, "refusals"), ALL_FOUR, "{asked}");
    let error = asked["error"].as_str().unwrap();
    assert!(error.contains("activity 'break-it'"), "{asked}");
    assert_eq!(runs(&p).await, 0, "no one is asked to approve it");
}

#[tokio::test]
async fn a_person_is_warned_of_the_same_and_asks_for_the_run_as_before() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, BARE_FAULT).await;
    let ask = json!({"registry_id": id, "env": "dev"});

    let (_, seen) = post_auth(base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    let (status, asked) = post_auth(base, "/api/runs", &p.olga, ask).await;

    assert_eq!(seen["allowed"], true, "{seen}");
    assert_eq!(seen["refusals"], json!([]), "{seen}");
    assert_eq!(rules(&seen, "warnings"), ALL_FOUR, "{seen}");
    let reason = seen["warnings"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("guards"), "{seen}");
    assert_eq!(status, 202, "{asked}");
}

#[tokio::test]
async fn an_agent_asks_for_a_fault_that_has_all_of_it() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let agent = agent_of_olga(&p).await;
    let id = register(base, &p.olga, WHOLE_FAULT).await;
    let ask = json!({"registry_id": id, "env": "dev"});

    let (_, seen) = post_auth(base, "/api/runs/dry-run", &agent, ask.clone()).await;
    let (status, asked) = post_auth(base, "/api/runs", &agent, ask).await;

    assert_eq!(seen["allowed"], true, "{seen}");
    assert_eq!(seen["warnings"], json!([]), "{seen}");
    assert_eq!(status, 202, "{asked}");
    assert_eq!(asked["state"], "pending_approval", "{asked}");
}

/// The MCP server over stdio asks with the token for the API of the person
/// who started it, and with none while sign-in is off. It names the client
/// each time, so the daemon knows that an agent asks.
#[tokio::test]
async fn an_agent_over_stdio_is_an_agent_whatever_its_token_is() {
    let p = people(spawn_server().await).await;
    let open = spawn_server().await;
    let id = register(&p.srv.base, &p.olga, BARE_FAULT).await;
    let taken: Value = reqwest::Client::new()
        .post(format!("{}/api/runs/validate", open.base))
        .json(&json!({"toon": BARE_FAULT}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let open_id = taken["registry_id"].as_str().unwrap();

    for (base, token, id) in [
        (&p.srv.base, Some(&p.olga), id.as_str()),
        (&open.base, None, open_id),
    ] {
        for (path, status) in [("runs/dry-run", 200), ("runs", 422)] {
            let mut request = reqwest::Client::new()
                .post(format!("{base}/api/{path}"))
                .header("Tumult-Agent-Client", "")
                .json(&json!({"registry_id": id, "env": "dev"}));
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            let answer = request.send().await.unwrap();
            assert_eq!(answer.status().as_u16(), status, "{path}");
            let answer: Value = answer.json().await.unwrap();
            assert_eq!(rules(&answer, "refusals"), ALL_FOUR, "{answer}");
        }
    }
}

/// The plan is for dev, and the run is asked for in prod. A person is warned
/// of it, and the answer does not name the environment of the plan.
#[tokio::test]
async fn a_fault_is_asked_for_in_the_environment_of_its_plan() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let agent = agent_of_olga(&p).await;
    let id = register(base, &p.olga, WHOLE_FAULT).await;
    let ask = json!({"registry_id": id, "env": "production"});
    let path = "/api/runs/dry-run";

    let (_, seen) = post_auth(base, path, &agent, ask.clone()).await;
    let (status, asked) = post_auth(base, "/api/runs", &agent, ask.clone()).await;
    let (_, of_a_person) = post_auth(base, path, &p.olga, ask).await;

    assert_eq!(seen["allowed"], false, "{seen}");
    assert_eq!(rules(&seen, "refusals"), ["agent.environment"], "{seen}");
    assert_eq!(status, 422, "{asked}");
    assert_eq!(rules(&asked, "refusals"), ["agent.environment"], "{asked}");
    let error = asked["error"].as_str().unwrap();
    assert!(error.contains("'production'"), "{asked}");
    assert_eq!(of_a_person["allowed"], true, "{of_a_person}");
    assert_eq!(rules(&of_a_person, "warnings"), ["agent.environment"]);
    assert_eq!(runs(&p).await, 0);
}

/// The one fault of the plan stands in its rollbacks.
#[tokio::test]
async fn an_agent_is_refused_a_fault_wherever_it_stands_in_the_plan() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let agent = agent_of_olga(&p).await;
    let hidden = "
title: a fault in the rollbacks
method[1]:
  - name: wait
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: x
rollbacks[1]:
  - name: break-it
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: kill-container
      arguments:
        container_id: db
";
    let id = register(base, &p.olga, hidden).await;
    let ask = json!({"registry_id": id, "env": "dev"});

    let (status, asked) = post_auth(base, "/api/runs", &agent, ask).await;

    assert_eq!(status, 422, "{asked}");
    assert_eq!(rules(&asked, "refusals"), ALL_FOUR, "{asked}");
}
