//! What the daemon says to a dry run: the tier, who approves it, the tools
//! and each refusal with its rule. It starts nothing and stores nothing.
//! The server has the executor and the checks of the daemon.

use serde_json::{json, Value};
use tumult_lake::Store;

use crate::approval_binding::{Tools, PLUGIN_TOON};
use crate::common::*;
use crate::one_approver::{people, register, People};

async fn asked(tools: &Tools) -> People {
    people(spawn_server_under_the_policy_file(tools.policy_file()).await).await
}

async fn dry_run(p: &People, token: &str, toon: &str) -> (String, Value) {
    let registry_id = register(&p.srv.base, &p.olga, toon).await;
    let body = json!({"registry_id": registry_id, "env": "dev"});
    let (status, body) = post_auth(&p.srv.base, "/api/runs/dry-run", token, body).await;
    assert_eq!(status, 200, "{body}");
    (registry_id, body)
}

/// The rules of the refusals of `body`, each with what it stops.
fn rules(body: &Value) -> Vec<(&str, &str)> {
    body["refusals"]
        .as_array()
        .expect("the refusals")
        .iter()
        .map(|refusal| {
            let text = |key: &str| refusal[key].as_str().expect("text");
            (text("rule"), text("stops"))
        })
        .collect()
}

/// How many rows each table that a run writes has.
fn rows_of_runs(p: &People) -> Vec<Value> {
    let sql = "SELECT (SELECT count(*) FROM runs) AS runs, \
               (SELECT count(*) FROM run_audit) AS audit, \
               (SELECT count(*) FROM run_registry) AS registry, \
               (SELECT count(*) FROM run_execution_pins) AS pins, \
               (SELECT count(*) FROM approval_requests) AS requests, \
               (SELECT count(*) FROM experiments) AS experiments";
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    reader.query_json_rows(sql).unwrap()
}

/// The one step plan, with a blank line where 3.1.2 takes none.
fn in_an_old_form() -> String {
    PLUGIN_TOON.replacen(
        "      plugin: admin-plugin",
        "\n      plugin: admin-plugin",
        1,
    )
}

#[tokio::test]
async fn a_file_in_an_old_form_runs_with_a_warning_and_one_of_now_has_none() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    for (toon, warned) in [(in_an_old_form(), true), (PLUGIN_TOON.to_string(), false)] {
        let send = json!({"toon": toon});
        let (_, kept) = post_auth(&p.srv.base, "/api/runs/validate", &p.olga, send).await;
        let (_, looked) = dry_run(&p, &p.olga, &toon).await;

        assert_eq!(kept["valid"], true, "{kept}");
        assert_eq!(looked["allowed"], true, "{looked}");
        for answer in [kept, looked] {
            let warnings = answer["warnings"].as_array().expect("warnings");
            let old: Vec<&Value> = warnings
                .iter()
                .filter(|warning| warning["rule"] == "definition.old_form")
                .collect();
            assert_eq!(old.len(), usize::from(warned), "{answer}");
            let says = "line 8: remove the blank line";
            assert!(
                old.iter()
                    .all(|one| one["reason"].as_str().unwrap().contains(says)),
                "{answer}"
            );
        }
    }
}

#[tokio::test]
async fn a_dry_run_gives_the_tier_the_approver_and_the_tools_and_stores_nothing() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    register(&p.srv.base, &p.olga, PLUGIN_TOON).await;
    let before = rows_of_runs(&p);
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    let (registry_id, body) = dry_run(&p, &p.olga, PLUGIN_TOON).await;

    let logs = capture.snapshot();
    assert_eq!(body["allowed"], true, "{body}");
    assert_eq!(body["refusals"], json!([]), "{body}");
    assert_eq!(body["tier"], "T3", "{body}");
    assert_eq!(body["needs_approval"], true, "{body}");
    assert_eq!(body["approver_role"], "admin", "{body}");
    let digest = tumult_plugin::tree::folder_digest(&tools.plugin()).unwrap();
    assert_eq!(body["tools"]["admin-plugin"], digest, "{body}");
    assert!(!body.to_string().contains(tools.folder()), "{body}");
    assert_eq!(rows_of_runs(&p), before);
    assert_eq!(tools.said(), "", "no step ran");
    let lines = logs.named("api.run.dry_run");
    assert_eq!(lines.len(), 1, "{}", logs.raw);
    assert_eq!(lines[0]["enduser.id"], "u-olga", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.registry.id"], json!(registry_id));
    assert_eq!(lines[0]["tumult.run.tier"], "T3", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.run.allowed"], true, "{}", logs.raw);
}

/// A step that no entry of the policy allows, and a plugin no one provides.
const REFUSED_TOON: &str = "
title: steps the daemon refuses
method[2]:
  - name: free-step
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: free
  - name: unknown-tool
    activity_type: action
    provider:
      type: script
      plugin: not-there
      function: say
rollbacks[1]:
  - name: rest
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: nothing to undo
";

#[tokio::test]
async fn each_way_to_ask_for_a_plan_names_the_same_refusals_with_their_rules() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let base = &p.srv.base;
    let registry_id = register_directly(&p, REFUSED_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "dev"});
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    let (_, body) = post_auth(base, "/api/runs/dry-run", &p.olga, ask.clone()).await;

    let logs = capture.snapshot();
    assert_eq!(body["valid"], true, "{body}");
    assert_eq!(body["allowed"], false, "{body}");
    let expected = [
        ("definition", "run"),
        ("tool.process_not_listed", "run"),
        ("tool.plugin_not_provided", "run"),
    ];
    assert_eq!(rules(&body), expected, "{body}");
    let reasons = body["refusals"].to_string();
    assert!(reasons.contains("step 'free-step'"), "{body}");
    assert!(reasons.contains("step 'unknown-tool'"), "{body}");
    assert!(!body.to_string().contains(tools.folder()), "{body}");
    let line = &logs.named("api.run.dry_run")[0];
    assert_eq!(
        line["tumult.run.refused_by"],
        "definition,tool.process_not_listed,tool.plugin_not_provided"
    );
    assert_eq!(line["tumult.run.allowed"], false);

    // No one is asked to approve the run, and validate stores no such plan.
    let before = rows_of_runs(&p);
    let (status, asked) = post_auth(base, "/api/runs", &p.olga, ask).await;
    assert_eq!(status, 422, "{asked}");
    let toon = json!({"toon": REFUSED_TOON.replace("title: steps", "title: more steps")});
    let (status, validated) = post_auth(base, "/api/runs/validate", &p.olga, toon).await;
    assert_eq!((status, &validated["valid"]), (200, &json!(false)));
    for answer in [&asked, &validated] {
        let named: Vec<&str> = answer["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .map(|refusal| refusal["rule"].as_str().unwrap())
            .collect();
        assert_eq!(named, expected.map(|(rule, _)| rule), "{answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains("step 'free-step'"), "{answer}");
    }
    assert_eq!(rows_of_runs(&p), before);
}

/// The program of a step is not on the machine of the daemon.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_program_refuses_a_plan_and_names_the_function_and_the_program_only() {
    let tools = Tools::new();
    tools.need_a_missing_program();
    let p = asked(&tools).await;
    let registry_id = register_directly(&p, PLUGIN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "dev"});

    let (_, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    let (status, asked) = post_auth(&p.srv.base, "/api/runs", &p.olga, ask).await;

    assert_eq!(rules(&body), [("tool.not_ready", "run")], "{body}");
    let reason = body["refusals"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("admin-plugin/say needs"), "{body}");
    assert!(reason.contains("no-such-program"), "{body}");
    assert!(!reason.contains("/usr"), "it names no folder: {body}");
    assert_eq!(status, 422, "{asked}");
    assert_eq!(asked["error"], reason, "{asked}");
}

/// The steps of the daemon reach Docker over TCP, as in the demo stack, and
/// a step needs its socket: nobody is asked to approve a run that must fail.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_that_needs_the_docker_socket_is_refused_where_docker_is_reached_over_tcp() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("DOCKER_HOST", "tcp://docker-proxy:2375");
    let tools = Tools::new();
    tools.need_the_docker_socket();
    let p = asked(&tools).await;
    let registry_id = register_directly(&p, PLUGIN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "dev"});
    let before = rows_of_runs(&p);

    let (_, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    let (status, asked) = post_auth(&p.srv.base, "/api/runs", &p.olga, ask).await;

    assert_eq!(
        rules(&body),
        [("tool.docker_socket_needed", "run")],
        "{body}"
    );
    let reason = body["refusals"][0]["reason"].as_str().unwrap();
    let said = "step 'say-it' uses admin-plugin/say, which needs the Docker socket. This machine \
                reaches Docker over tcp";
    assert!(reason.starts_with(said), "{body}");
    assert!(!reason.contains("docker-proxy"), "{body}");
    assert_eq!(status, 422, "{asked}");
    assert_eq!(asked["error"], reason, "{asked}");
    assert_eq!(rows_of_runs(&p), before);
}

/// Every experiment of a GameDay is judged before the first one starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_with_an_experiment_that_can_not_start_is_not_valid_and_does_not_start() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let base = &p.srv.base;
    let day = json!({
        "toon": "title: a day\nexperiments[2]:\n  - path: one.toon\n  - path: two.toon\n",
        "experiments": {"one.toon": PLUGIN_TOON, "two.toon": REFUSED_TOON},
    });
    let path = "/api/gamedays/validate";

    let (status, body) = post_auth(base, path, &p.olga, day.clone()).await;

    assert_eq!(status, 400, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.starts_with("experiment \"two.toon\""), "{body}");
    assert!(error.contains("step 'free-step'"), "{body}");

    // It was valid once, and then the admin withdrew the plugin.
    let mut runs = day;
    let other = PLUGIN_TOON.replace("title: one", "title: another");
    runs["experiments"]["two.toon"] = json!(other);
    let (status, body) = post_auth(base, path, &p.olga, runs).await;
    assert_eq!(status, 200, "{body}");
    let id = body["gameday_registry_id"].as_str().unwrap();
    tools.unlist();
    let before = rows_of_runs(&p);
    let start = format!("/api/gamedays/{id}/runs");
    let (status, body) = post_auth(base, &start, &p.olga, json!({"env": "dev"})).await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(rows_of_runs(&p), before);
}

/// The policy file is there and can not be taken: no tool is known.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_policy_that_is_not_taken_refuses_a_dry_run_and_a_request_and_names_no_folder() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let registry_id = register(&p.srv.base, &p.olga, PLUGIN_TOON).await;
    std::fs::write(tools.policy_file(), "not a policy").unwrap();
    let ask = json!({"registry_id": registry_id, "env": "dev"});

    let (_, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    let (status, refused) = post_auth(&p.srv.base, "/api/runs", &p.olga, ask).await;

    assert_eq!(body["allowed"], false, "{body}");
    assert_eq!(rules(&body), [("definition", "run")], "{body}");
    let reason = body["refusals"][0]["reason"].as_str().unwrap();
    assert!(reason.starts_with(tumult_exec::POLICY_NOT_TAKEN), "{body}");
    assert_eq!(body["tools"], json!({}), "{body}");
    assert_eq!(status, 422, "{refused}");
    assert_eq!(refused["error"], reason, "{refused}");
    for answer in [&body, &refused] {
        assert!(!answer.to_string().contains(tools.folder()), "{answer}");
    }
}

/// A plan that names a secret file of the host the policy does not list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_never_gives_a_secret_and_refuses_one_the_policy_does_not_list() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let secrets = tools.secret_folder("the-secret-value");
    let toon = format!(
        "secrets:\n  account:\n    token:\n      type: file\n      path: {}\n{}",
        secrets.join("token").display(),
        PLUGIN_TOON.replace("nothing to undo", "\"${secrets.account.token}\"")
    );
    let listed = register_directly(&p, &toon).await;
    let ask = json!({"registry_id": listed, "env": "dev"});
    let path = "/api/runs/dry-run";

    let (status, body) = post_auth(&p.srv.base, path, &p.olga, ask.clone()).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], false, "{body}");
    assert_eq!(rules(&body), [("tool.server_source", "run")], "{body}");
    assert!(!body.to_string().contains("the-secret-value"), "{body}");

    tools.list_secrets(&secrets);
    let (status, body) = post_auth(&p.srv.base, path, &p.olga, ask).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
    assert!(!body.to_string().contains("the-secret-value"), "{body}");
}

/// Store the definition `toon`: the API registers none the policy refuses.
async fn register_directly(p: &People, toon: &str) -> String {
    let toon = toon.to_string();
    exec_write(&p.srv, move |writer| {
        writer
            .register_definition(&tumult_lake::RegisteredDefinition {
                id: "reg-direct".into(),
                name: "a stored plan".into(),
                definition_toon: toon,
                content_hash: "hash-direct".into(),
                registered_at_ns: 0,
                registered_by: None,
            })
            .map_err(|e| e.to_string())
    })
    .await;
    "reg-direct".into()
}

/// A rule of the autopilot policy holds the approval, not the request.
#[tokio::test]
async fn a_dry_run_says_which_rule_would_hold_the_approval_now() {
    let policy = "[autopilot]\nenabled = false\n";
    let p = people(spawn_server_with_autopilot_policy(policy, &[]).await).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    let ask = |env: &str| json!({"registry_id": registry_id, "env": env});
    let path = "/api/runs/dry-run";

    let (_, prod) = post_auth(&p.srv.base, path, &p.olga, ask("prod")).await;
    let (_, dev) = post_auth(&p.srv.base, path, &p.olga, ask("dev")).await;

    assert_eq!(prod["tier"], "T3", "{prod}");
    assert_eq!(prod["allowed"], true, "{prod}");
    assert_eq!(rules(&prod), [("policy.enabled", "approval")], "{prod}");
    assert_eq!(
        prod["refusals"][0]["reason"],
        "the autopilot policy is turned off"
    );
    assert_eq!(dev["tier"], "T1", "{dev}");
    assert_eq!(dev["approver_role"], "approver", "{dev}");
    assert_eq!(dev["refusals"], json!([]), "{dev}");

    let p = people(spawn_server_with_a_broken_autopilot_policy().await).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "prod"});
    let (_, body) = post_auth(&p.srv.base, path, &p.olga, ask).await;
    assert_eq!(rules(&body), [("autopilot_policy", "approval")], "{body}");
}

#[tokio::test]
async fn a_dry_run_that_only_reads_needs_no_approval_and_one_without_an_environment_is_for_dev() {
    let p = people(spawn_server().await).await;
    let registry_id = register(&p.srv.base, &p.olga, crate::runs::PROBE_ONLY_TOON).await;
    let path = "/api/runs/dry-run";

    let ask = json!({"registry_id": registry_id, "env": "dev"});
    let (_, reads) = post_auth(&p.srv.base, path, &p.olga, ask).await;
    let ask = json!({"registry_id": registry_id});
    let (_, nowhere) = post_auth(&p.srv.base, path, &p.olga, ask).await;

    assert_eq!(reads["tier"], "T0", "{reads}");
    assert_eq!(reads["plan"]["scope"]["only_measures"], true, "{reads}");
    assert_eq!(reads["needs_approval"], false, "{reads}");
    assert_eq!(reads["approver_role"], Value::Null, "{reads}");
    assert_eq!(nowhere, reads);
}

/// The execution is bound to other environments than the one asked for: there
/// it is unbound, as any other. Only a user who may use some environments is
/// refused.
#[tokio::test]
async fn an_execution_bound_elsewhere_waits_for_an_admin_and_a_scoped_user_is_refused() {
    let p = people(spawn_server().await).await;
    let lena = add_scoped_token(&p.srv, "lena", "operator", &["lab"]).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    let ask = json!({"registry_id": registry_id, "env": "lab"});
    let path = "/api/runs/dry-run";

    let (_, body) = post_auth(&p.srv.base, path, &p.olga, ask.clone()).await;
    assert_eq!(body["allowed"], true, "{body}");
    assert_eq!(body["tier"], "T3", "{body}");
    assert_eq!(body["approver_role"], "admin", "{body}");

    let (_, body) = post_auth(&p.srv.base, path, &lena, ask).await;
    assert_eq!(body["allowed"], false, "{body}");
    assert_eq!(rules(&body), [("execution.not_bound", "run")], "{body}");
    assert_eq!(body["tier"], Value::Null, "{body}");
}

/// The fingerprint can help to guess a weak secret: only an admin of every
/// environment sees it.
#[tokio::test]
async fn only_an_admin_of_every_environment_sees_the_fingerprint_of_a_dry_run() {
    let p = people(spawn_server().await).await;
    let scoped = add_scoped_token(&p.srv, "petra", "admin", &["dev"]).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;

    for (token, sees) in [(&p.root, true), (&p.olga, false), (&scoped, false)] {
        let ask = json!({"registry_id": registry_id, "env": "dev"});
        let (_, body) = post_auth(&p.srv.base, "/api/runs/dry-run", token, ask).await;
        assert_eq!(body["valid"], true, "{body}");
        assert_eq!(body["binding_hash"].is_string(), sees, "{body}");
    }
}

/// A plan that the tool policy refuses is not bound: the answer has the
/// refusals of its dry run.
#[tokio::test]
async fn a_plan_the_daemon_refuses_is_not_bound() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let registry_id = register_directly(&p, REFUSED_TOON).await;
    let file = p.srv.db_path.with_extension("execution-bindings.json");
    let before = std::fs::read_to_string(&file).unwrap();
    let ask = json!({"registry_id": registry_id, "env": "dev"});

    let (_, seen) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.root, ask.clone()).await;
    let (status, body) = post_auth(&p.srv.base, "/api/bindings", &p.root, ask).await;

    assert_eq!(status, 422, "{body}");
    assert!(!body["refusals"].as_array().unwrap().is_empty(), "{body}");
    assert_eq!(
        body["refusals"][0]["rule"], seen["refusals"][0]["rule"],
        "{body}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

/// A schedule of a plan the daemon refuses would fail at each fire, where
/// no one reads why.
#[tokio::test]
async fn a_schedule_of_a_plan_the_daemon_refuses_is_not_made() {
    let tools = Tools::new();
    let p = asked(&tools).await;
    let registry_id = register_directly(&p, REFUSED_TOON).await;
    let nightly = json!({
        "name": "nightly", "registry_id": registry_id, "interval_s": 3_600, "env": "dev",
    });

    let (status, body) = post_auth(&p.srv.base, "/api/schedules", &p.olga, nightly).await;

    assert_eq!(status, 422, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("step 'free-step'"), "{body}");
    assert!(
        rules_of(&body).contains(&"tool.process_not_listed"),
        "{body}"
    );
    let (_, list) = get_auth(&p.srv.base, "/api/schedules", &p.olga).await;
    assert_eq!(list["count"], 0, "{list}");
}

fn rules_of(body: &Value) -> Vec<&str> {
    let refusals = body["refusals"].as_array().expect("the refusals").iter();
    refusals.filter_map(|one| one["rule"].as_str()).collect()
}
