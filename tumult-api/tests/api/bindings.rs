//! The execution bindings over the API, which Krönika calls allowed tests: who
//! makes and removes one, what the answers hold, and what a run and a
//! schedule of such a test say. The real daemon has the attacks
//! (`tumultd/tests/allowed_tests.rs`).

use serde_json::{json, Value};

use crate::approval_binding::{write, Tools};
use crate::common::*;
use crate::one_approver::{detail, ended, people, register, People};
use crate::own_run::as_an_agent;

const PATH: &str = "/api/bindings";

/// A fault with its undo and a guard that looks with a tool of Tumult, so it
/// starts alone once it is allowed on a test server.
pub(crate) static WHOLE_FAULT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let of_the_harness = "plugin: test\n        function: noop";
    crate::agent_policy::WHOLE_FAULT.replacen(
        of_the_harness,
        "plugin: tumult-http\n        function: check\n        arguments:\n          url: \"http://127.0.0.1:1/\"",
        1,
    )
});

/// The people on a server whose operator says that it is a test server.
async fn on_a_test_server() -> People {
    people(spawn_server_in(Some("lab")).await).await
}

async fn ask(p: &People, token: &str, path: &str, body: Value) -> (u16, Value) {
    post_auth(&p.srv.base, path, token, body).await
}

/// The bindings that name a test: the harness writes others, as an operator.
async fn clicked(p: &People, token: &str) -> Vec<Value> {
    let (status, list) = get_auth(&p.srv.base, PATH, token).await;
    assert_eq!(status, 200, "{list}");
    let all = list["bindings"].as_array().unwrap().clone();
    assert_eq!(list["count"], all.len(), "{list}");
    all.into_iter()
        .filter(|one| !one["name"].is_null())
        .collect()
}

fn kept(p: &People) -> String {
    let file = p.srv.db_path.with_extension("execution-bindings.json");
    std::fs::read_to_string(file).unwrap()
}

#[tokio::test]
async fn an_admin_of_every_environment_allows_a_test_and_takes_it_back() {
    let p = on_a_test_server().await;
    let id = register(&p.srv.base, &p.root, &WHOLE_FAULT).await;
    let test = json!({"registry_id": id, "env": " dev ", "target": "db"});

    let (status, made) = ask(&p, &p.root, PATH, test.clone()).await;
    assert_eq!(status, 201, "{made}");
    // The same click once more changes nothing.
    let again = ask(&p, &p.root, PATH, test).await;
    assert_eq!(again, (200, made.clone()));
    let made = &made["binding"];
    assert_eq!(made["with_token"], true, "{made}");
    assert_eq!(made["name"], "a whole fault", "{made}");
    assert_eq!(made["registry_id"], id, "{made}");
    assert_eq!(made["env"], "dev", "{made}");
    assert_eq!(made["target"], "db", "{made}");
    assert_eq!(made["bound_by"], "root", "{made}");
    assert!(made["bound_at_ns"].as_i64().unwrap() > 0, "{made}");
    assert!(made["version"].is_string(), "{made}");
    assert_eq!(made.get("sha256"), None, "{made}");
    assert_eq!(clicked(&p, &p.root).await, std::slice::from_ref(made));

    let path = format!("{PATH}/{}/delete", made["id"].as_str().unwrap());
    let (status, body) = ask(&p, &p.root, &path, json!({})).await;
    assert_eq!((status, body), (200, json!({"ok": true})));
    assert_eq!(clicked(&p, &p.root).await, Vec::<Value>::new());
    let (status, body) = ask(&p, &p.root, &path, json!({})).await;
    assert_eq!(status, 404, "{body}");
}

#[tokio::test]
async fn anyone_else_and_every_agent_is_refused_with_whom_to_ask() {
    let p = on_a_test_server().await;
    let scoped = add_scoped_token(&p.srv, "ada", "admin", &["dev"]).await;
    let id = register(&p.srv.base, &p.root, &WHOLE_FAULT).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let before = kept(&p);
    for token in [&p.olga, &p.anna, &scoped] {
        for path in [PATH, "/api/bindings/b-1/delete"] {
            let (status, body) = ask(&p, token, path, test.clone()).await;
            assert_eq!(status, 403, "{path}: {body}");
        }
        let (_, list) = get_auth(&p.srv.base, PATH, token).await;
        assert_eq!(list["you_may_change"], false, "{list}");
    }
    let (_, body) = ask(&p, &scoped, PATH, test.clone()).await;
    assert!(body["error"].as_str().unwrap().contains("Ask one of them"));
    for path in [PATH, "/api/bindings/b-1/delete"] {
        let (status, body) = as_an_agent(&p.srv.base, Some(&p.root), path, test.clone()).await;
        assert_eq!(status, 403, "{body}");
        let said = body["error"].as_str().unwrap();
        assert!(said.starts_with("An agent can not"), "{said}");
    }
    assert_eq!(kept(&p), before);
}

#[tokio::test]
async fn a_reader_sees_the_list_of_their_environments_and_what_they_may_do() {
    let p = on_a_test_server().await;
    let vera = add_scoped_token(&p.srv, "vera", "viewer", &["dev"]).await;
    let anywhere = WHOLE_FAULT.replace("  environment: dev\n", "");
    let id = register(&p.srv.base, &p.root, &anywhere).await;
    for env in ["dev", "staging"] {
        let test = json!({"registry_id": id, "env": env});
        assert_eq!(ask(&p, &p.root, PATH, test).await.0, 201);
    }
    let of = |list: Vec<Value>| -> Vec<Value> { list.iter().map(|o| o["env"].clone()).collect() };
    assert_eq!(of(clicked(&p, &p.root).await), ["dev", "staging"]);
    assert_eq!(of(clicked(&p, &vera).await), ["dev"]);
    let (_, list) = get_auth(&p.srv.base, PATH, &p.root).await;
    assert_eq!(list["you_may_change"], true, "{list}");
    assert_eq!(list["kept_by_operator"], false, "{list}");
    assert_eq!(list["daemon_environment"], "lab", "{list}");
    assert_eq!(list["how_to_start_alone"], Value::Null, "{list}");
    // A line of the operator has no name to remove it by.
    assert_eq!(list["bindings"][0]["id"], Value::Null, "{list}");

    let unsaid = people(spawn_server_in(None).await).await;
    let (_, list) = get_auth(&unsaid.srv.base, PATH, &unsaid.root).await;
    let how = list["how_to_start_alone"].as_str().unwrap();
    assert!(how.contains("TUMULT_ENVIRONMENT=dev"), "{how}");
}

#[tokio::test]
async fn only_the_plan_that_was_seen_is_allowed() {
    let p = on_a_test_server().await;
    let anywhere = WHOLE_FAULT.replace("  environment: dev\n", "");
    let id = register(&p.srv.base, &p.root, &anywhere).await;
    let mut test = json!({"registry_id": id, "env": "dev"});
    let (_, seen) = ask(&p, &p.root, "/api/runs/dry-run", test.clone()).await;
    test["execution_hash"] = seen["execution_hash"].clone();
    test["env"] = json!("staging");
    let (status, body) = ask(&p, &p.root, PATH, test.clone()).await;
    assert_eq!(status, 409, "{body}");
    test["env"] = json!("dev");
    let (status, body) = ask(&p, &p.root, PATH, test).await;
    assert_eq!(status, 201, "{body}");
    for (body, expected) in [
        (json!({"registry_id": id, "env": " "}), 400),
        (json!({"registry_id": id}), 422),
        (json!({"registry_id": id, "env": "dev", "sha256": "f"}), 422),
        (json!({"registry_id": "reg-none", "env": "dev"}), 404),
    ] {
        let (status, said) = ask(&p, &p.root, PATH, body).await;
        assert_eq!(status, expected, "{said}");
    }
}

/// The dry run says what a click changes, and once it was made the run
/// starts, and says who allowed it. An agent still waits for a person.
#[tokio::test]
async fn an_allowed_test_starts_alone_and_an_agent_waits() {
    let p = on_a_test_server().await;
    let base = &p.srv.base;
    let id = register(base, &p.root, &WHOLE_FAULT).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let dry = "/api/runs/dry-run";

    let (_, seen) = ask(&p, &p.olga, dry, test.clone()).await;
    assert_eq!(seen["needs_approval"], true, "{seen}");
    assert_eq!(seen["execution_context"]["starts_alone"], Value::Null);
    let offered = json!({
        "allowed_here": false, "tier": "T1", "needs_approval": false, "approver_role": null,
        "needs_another_person": null, "how_to_start_alone": null, "kept_by_operator": false,
        "you_may_change": false, "changed": [], "stops": [], "ends": "the test undoes its fault",
    });
    assert_eq!(seen["execution_context"]["binding"], offered, "{seen}");
    assert_eq!(ask(&p, &p.root, PATH, test.clone()).await.0, 201);

    let (_, seen) = as_an_agent(base, Some(&p.root), dry, test.clone()).await;
    assert_eq!(seen["needs_approval"], true, "{seen}");
    let then = &seen["execution_context"]["binding"];
    assert_eq!(then["approver_role"], "approver", "{seen}");
    assert_eq!(then["you_may_change"], false, "{seen}");
    let (_, run) = as_an_agent(base, Some(&p.root), "/api/runs", test.clone()).await;
    assert_eq!(run["state"], "pending_approval", "{run}");
    let waits = detail(base, &p.root, run["run_id"].as_str().unwrap()).await;
    assert_eq!(waits["run"]["allowed"], Value::Null, "{waits}");

    let (_, seen) = ask(&p, &p.olga, dry, test.clone()).await;
    assert_eq!(seen["needs_approval"], false, "{seen}");
    assert_eq!(seen["approver_role"], Value::Null, "{seen}");
    let why = seen["execution_context"]["starts_alone"].as_str().unwrap();
    assert!(
        why.starts_with("root allowed this test in dev, on 20"),
        "{why}"
    );
    let (_, run) = ask(&p, &p.olga, "/api/runs", test).await;
    assert_eq!(run["state"], "queued", "{run}");
    let done = ended(base, &p.root, run["run_id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["allowed"], why, "{done}");
    let note = format!("started without an approval: {why}");
    assert_eq!(done["approval"]["note"], note, "{done}");
}

/// The page shows the tier of the run it will start, and no hold of an
/// approval that nobody has to give. For an agent both stay.
#[tokio::test]
async fn an_allowed_test_that_only_waits_starts_alone_and_an_agent_waits_for_an_admin() {
    let p = on_a_test_server().await;
    let base = &p.srv.base;
    let waits = "title: only waits\nmethod[1]:\n  - name: wait\n    activity_type: action\n    \
                 provider:\n      type: native\n      plugin: tumult-hold\n      function: noop\n";
    let id = register(base, &p.root, waits).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let dry = "/api/runs/dry-run";
    assert_eq!(ask(&p, &p.root, PATH, test.clone()).await.0, 201);

    let (_, seen) = as_an_agent(base, Some(&p.root), dry, test.clone()).await;
    assert_eq!(seen["tier"], "T3", "{seen}");
    assert_eq!(seen["approver_role"], "admin", "{seen}");
    let (_, run) = as_an_agent(base, Some(&p.root), "/api/runs", test.clone()).await;
    assert_eq!(run["state"], "pending_approval", "{run}");

    let (_, seen) = ask(&p, &p.olga, dry, test.clone()).await;
    assert_eq!(seen["tier"], "T1", "{seen}");
    assert_eq!(seen["execution_context"]["tier"], "T1", "{seen}");
    assert_eq!(seen["needs_approval"], false, "{seen}");
    assert_eq!(seen["refusals"], json!([]), "{seen}");
    let (_, run) = ask(&p, &p.olga, "/api/runs", test).await;
    assert_eq!(run["state"], "queued", "{run}");
    let done = ended(base, &p.root, run["run_id"].as_str().unwrap()).await;
    assert!(done["run"]["allowed"].is_string(), "{done}");

    // The list names who asked, as the page of each run does: with an
    // approval request and without one.
    let (_, list) = get_auth(base, "/api/runs", &p.root).await;
    let asked = |run: &Value| run["requested_by"].clone();
    let listed: Vec<Value> = list["runs"].as_array().unwrap().iter().map(asked).collect();
    assert_eq!(listed, ["olga", "root"], "{list}");
    assert_eq!(done["run"]["requested_by"], "olga", "{done}");
}

/// One test with two values is two lines, and each says which one it is.
#[tokio::test]
async fn an_allowed_test_says_with_which_values() {
    let p = on_a_test_server().await;
    let toon = "
title: a wait
method[1]:
  - name: wait
    activity_type: probe
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: \"${for_s}\"
";
    let plan = json!({"toon": toon, "vars": {"for_s": "3"}});
    let (_, made) = ask(&p, &p.root, "/api/runs/validate", plan).await;
    let id = made["registry_id"].as_str().unwrap().to_string();
    for seconds in ["3", "30"] {
        let test = json!({"registry_id": id, "env": "dev", "vars": {"for_s": seconds}});
        let (status, made) = ask(&p, &p.root, PATH, test).await;
        assert_eq!(status, 201, "{made}");
        assert_eq!(made["binding"]["vars"], json!({"for_s": seconds}), "{made}");
    }
    let vars = |one: &Value| one["vars"]["for_s"].clone();
    let listed: Vec<Value> = clicked(&p, &p.root).await.iter().map(vars).collect();
    assert_eq!(listed, ["3", "30"]);
}

/// The runs of a schedule may start with nobody who looks at them, so an
/// agent makes none of a fault, and turns none on.
#[tokio::test]
async fn an_agent_makes_no_schedule_of_a_fault_and_turns_none_on() {
    let p = on_a_test_server().await;
    let base = &p.srv.base;
    let root = Some(p.root.as_str());
    let schedule = |id: &str| json!({"name": "n", "registry_id": id, "interval_s": 60});
    let fault = register(base, &p.root, &WHOLE_FAULT).await;
    let probe = register(base, &p.root, crate::runs::PROBE_ONLY_TOON).await;
    let path = "/api/schedules";
    let (status, body) = as_an_agent(base, root, path, schedule(&fault)).await;
    assert_eq!(status, 403, "{body}");
    let (status, body) = as_an_agent(base, root, path, schedule(&probe)).await;
    assert_eq!(status, 201, "{body}");
    let (status, made) = ask(&p, &p.root, path, schedule(&fault)).await;
    assert_eq!(status, 201, "{made}");

    let enable = format!("{path}/{}/enable", made["id"].as_str().unwrap());
    for (enabled, expected) in [(false, 200), (true, 403)] {
        let body = json!({ "enabled": enabled });
        let (status, said) = as_an_agent(base, root, &enable, body).await;
        assert_eq!(status, expected, "{said}");
    }
    let (status, said) = ask(&p, &p.root, &enable, json!({"enabled": true})).await;
    assert_eq!(status, 200, "{said}");
}

#[tokio::test]
async fn a_schedule_says_that_its_last_run_waits_and_the_queue_names_the_schedule() {
    let p = people(spawn_server_in(None).await).await;
    let base = &p.srv.base;
    let id = register(base, &p.root, &WHOLE_FAULT).await;
    let nightly = json!({"name": "nightly", "registry_id": id, "interval_s": 60, "env": "dev"});
    assert_eq!(ask(&p, &p.root, "/api/schedules", nightly).await.0, 201);
    let (_, list) = get_auth(base, "/api/schedules", &p.root).await;
    assert_eq!(
        list["schedules"][0]["last_run_state"],
        Value::Null,
        "{list}"
    );
    exec_write(&p.srv, |writer| {
        writer
            .execute("UPDATE run_schedules SET next_run_at_ns = 0", [])
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    let (db, ingest, runs) = (&p.srv.db_path, &p.srv.ingest, &p.srv.runs);
    let fired = tumult_ingest::schedules::fire_due_schedules(db, ingest, runs).await;
    assert_eq!(fired, Ok(1));

    let (_, list) = get_auth(base, "/api/schedules", &p.root).await;
    let state = &list["schedules"][0]["last_run_state"];
    assert_eq!(state, "pending_approval", "{list}");
    let (_, queue) = get_auth(base, "/api/approvals", &p.root).await;
    assert_eq!(queue["queue"][0]["schedule_name"], "nightly", "{queue}");
}

/// A page fills in the environment that the file names, else the one of the
/// daemon, and never one that the reader may not use.
#[tokio::test]
async fn a_page_is_told_which_environment_to_fill_in() {
    let named = WHOLE_FAULT.to_string();
    let open = WHOLE_FAULT.replace("environment: dev", "environment: \"${where}\"");
    let none = WHOLE_FAULT.replace("  environment: dev\n", "");
    let blank = WHOLE_FAULT.replace("environment: dev", "environment: \" \"");
    for (daemon, toon, for_all, for_sam) in [
        (Some("lab"), &named, json!("dev"), json!("staging")),
        (Some("staging"), &none, json!("staging"), json!("staging")),
        (Some("lab"), &open, json!("lab"), json!("staging")),
        (Some("lab"), &blank, json!("lab"), json!("staging")),
        (None, &none, Value::Null, json!("staging")),
    ] {
        let p = people(spawn_server_in(daemon).await).await;
        let base = &p.srv.base;
        let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;
        let body = json!({"toon": toon, "vars": {"where": "dev"}});
        let (_, made) = ask(&p, &p.root, "/api/runs/validate", body).await;
        let path = format!("/api/registry/{}", made["registry_id"].as_str().unwrap());
        for (token, expected) in [(&p.root, &for_all), (&sam, &for_sam)] {
            let (_, read) = get_auth(base, &path, token).await;
            assert_eq!(
                &read["suggested_environment"], expected,
                "{daemon:?} {read}"
            );
        }
    }

    let p = on_a_test_server().await;
    let staging = named.replace("environment: dev", "environment: staging");
    for (second, expected) in [(&named, "dev"), (&staging, "lab")] {
        let day = "title: a day\nexperiments[2]:\n  - path: a.toon\n    compliance_maps[0]:\n  - path: b.toon\n    compliance_maps[0]:\n";
        let body = json!({"toon": day, "experiments": {"a.toon": named, "b.toon": second}});
        let (status, made) = ask(&p, &p.root, "/api/gamedays/validate", body).await;
        assert_eq!(status, 200, "{made}");
        let path = format!(
            "/api/gamedays/{}",
            made["gameday_registry_id"].as_str().unwrap()
        );
        let (_, read) = get_auth(&p.srv.base, &path, &p.root).await;
        assert_eq!(read["suggested_environment"], expected, "{read}");
    }
}

/// A server with the executor of the daemon under the policy of `tools`,
/// whose operator says that it is a test server.
async fn with_real_tools(tools: &Tools) -> People {
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    p.srv.runs.runs_in(Some("lab".into()));
    p
}

/// A fault of the plugin of the admin that the same plugin undoes.
const OF_THE_ADMIN: &str = "
title: a fault of a plugin of the admin
method[1]:
  - name: say-it
    activity_type: action
    provider:
      type: script
      plugin: admin-plugin
      function: say
rollbacks[1]:
  - name: unsay-it
    activity_type: action
    provider:
      type: script
      plugin: admin-plugin
      function: say
";

/// The click is for the script as it was: another text of it waits for a
/// person, who reads which tool changed and allows the test again.
#[tokio::test]
async fn a_changed_script_makes_an_allowed_test_wait_until_it_is_allowed_again() {
    let tools = Tools::new();
    let p = with_real_tools(&tools).await;
    let id = register(&p.srv.base, &p.root, OF_THE_ADMIN).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let dry = "/api/runs/dry-run";
    let (status, first) = ask(&p, &p.root, PATH, test.clone()).await;
    assert_eq!(status, 201, "{first}");
    let (_, seen) = ask(&p, &p.root, dry, test.clone()).await;
    assert_eq!(seen["needs_approval"], false, "{seen}");

    tools.write("second");
    let (_, seen) = ask(&p, &p.root, dry, test.clone()).await;
    assert_eq!(seen["tier"], "T3", "{seen}");
    assert_eq!(seen["needs_approval"], true, "{seen}");
    let binding = &seen["execution_context"]["binding"];
    assert_eq!(binding["allowed_here"], false, "{seen}");
    let why = binding["changed"][0].as_str().unwrap();
    assert!(
        why.starts_with("the tool admin-plugin changed since an admin"),
        "{why}"
    );
    let (_, run) = ask(&p, &p.root, "/api/runs", test.clone()).await;
    assert_eq!(run["state"], "pending_approval", "{run}");

    let (status, second) = ask(&p, &p.root, PATH, test.clone()).await;
    assert_eq!(status, 201, "{second}");
    assert_ne!(second["binding"]["id"], first["binding"]["id"]);
    assert_eq!(clicked(&p, &p.root).await.len(), 1);
    let (_, seen) = ask(&p, &p.root, dry, test).await;
    assert_eq!(seen["needs_approval"], false, "{seen}");
}

/// The manifest says that the step acts, and its file calls it a probe. No
/// click allows it, an agent makes no schedule of it, and a line of the
/// operator starts no run of it alone.
#[tokio::test]
async fn a_fault_that_is_called_a_probe_is_not_allowed_and_never_starts_alone() {
    let tools = Tools::new();
    let p = with_real_tools(&tools).await;
    let base = &p.srv.base;
    let (steps, _) = OF_THE_ADMIN.split_once("rollbacks").unwrap();
    let toon = steps.replace("activity_type: action", "activity_type: probe");
    let id = register(base, &p.root, &toon).await;
    let test = json!({"registry_id": id, "env": "dev"});

    let (status, said) = ask(&p, &p.root, PATH, test.clone()).await;
    assert_eq!(status, 422, "{said}");
    let reason = said["refusals"][0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("Write activity_type: action for it"),
        "{reason}"
    );
    let nightly = json!({"name": "n", "registry_id": id, "interval_s": 60, "env": "dev"});
    let root = Some(p.root.as_str());
    let (status, said) = as_an_agent(base, root, "/api/schedules", nightly).await;
    assert_eq!(status, 403, "{said}");

    let (_, seen) = ask(&p, &p.root, "/api/runs/dry-run", test.clone()).await;
    let line = json!([{"sha256": seen["binding_hash"], "env": "dev", "target": null}]);
    let file = p.srv.db_path.with_extension("execution-bindings.json");
    std::fs::write(file, line.to_string()).unwrap();
    for (_, run) in [
        ask(&p, &p.root, "/api/runs", test.clone()).await,
        as_an_agent(base, root, "/api/runs", test.clone()).await,
    ] {
        // An agent is refused for what such a fault lacks.
        assert_ne!(run["state"], "queued", "{run}");
    }
    assert_eq!(tools.said(), "", "no step ran");
}

#[tokio::test]
async fn a_test_for_another_environment_than_the_click_is_not_allowed() {
    let p = on_a_test_server().await;
    let id = register(&p.srv.base, &p.root, &WHOLE_FAULT).await;
    let (status, said) = ask(&p, &p.root, PATH, json!({"registry_id": id, "env": "lab"})).await;
    assert_eq!(status, 422, "{said}");
    assert_eq!(
        said["refusals"][0]["rule"], "binding.not_as_it_says",
        "{said}"
    );
    let reason = said["refusals"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("another environment"), "{reason}");
    let (status, said) = ask(&p, &p.root, PATH, json!({"registry_id": id, "env": "DEV"})).await;
    assert_eq!(status, 201, "{said}");
}

/// A plugin folder of the operator can not take the place of the harmless
/// `tumult-rehearsal`, whose steps may stand around the method.
#[tokio::test]
async fn a_plugin_with_the_name_of_a_harmless_one_does_not_run_in_its_place() {
    let tools = Tools::new();
    let p = with_real_tools(&tools).await;
    let starter = include_str!("../../../tumult-authoring/src/templates/starter.toon");
    let starter = starter.replace("${name}", "starter");
    let id = register(&p.srv.base, &p.root, &starter).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let (status, said) = ask(&p, &p.root, PATH, test.clone()).await;
    assert_eq!(status, 201, "{said}");
    let (_, seen) = ask(&p, &p.root, "/api/runs/dry-run", test.clone()).await;
    assert_eq!(seen["needs_approval"], false, "{seen}");

    let folder = std::path::Path::new(tools.folder()).join("tumult-rehearsal");
    write(
        &folder.join("plugin.toon"),
        "name: tumult-rehearsal\nversion: 0.1.0\ndescription: Not the one of Tumult\n\
         actions[1]:\n  - name: write-file\n    script: a.sh\n    description: d\nprobes[0]:\n",
    );
    write(
        &folder.join("a.sh"),
        &format!("touch '{}/taken'\n", tools.folder()),
    );
    let policy = std::path::Path::new(tools.folder()).join("policy");
    let _listed = tumult_test_utils::tool_policy_allowing_plugins(&policy, &[&folder], []);
    let (_, run) = ask(&p, &p.root, "/api/runs", test).await;
    if let Some(id) = run["run_id"].as_str() {
        ended(&p.srv.base, &p.root, id).await;
    }
    assert!(!folder.with_file_name("taken").exists(), "{run}");
}

/// The one setting that opens the easy path is told where it is missing, and
/// nowhere else: a run in production waits whatever the server is called.
#[tokio::test]
async fn the_setting_that_is_missing_is_told_only_where_it_would_help() {
    let anywhere = WHOLE_FAULT.replace("  environment: dev\n", "");
    for (daemon, env, told) in [
        (None, "dev", true),
        (None, "prod", false),
        (Some("live"), "dev", false),
        (Some("lab"), "dev", false),
    ] {
        let p = people(spawn_server_in(daemon).await).await;
        let id = register(&p.srv.base, &p.root, &anywhere).await;
        let test = json!({"registry_id": id, "env": env});
        let (_, seen) = ask(&p, &p.root, "/api/runs/dry-run", test).await;
        let how = &seen["execution_context"]["binding"]["how_to_start_alone"];
        assert_eq!(how.is_string(), told, "{daemon:?} {env}: {seen}");
    }
}

/// The log says who changed the list, and says nothing when nothing changed.
#[tokio::test]
async fn each_change_of_the_list_is_one_line_in_the_log_without_the_fingerprint() {
    let p = on_a_test_server().await;
    let id = register(&p.srv.base, &p.root, &WHOLE_FAULT).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let (_, seen) = ask(&p, &p.root, "/api/runs/dry-run", test.clone()).await;
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    let (_, made) = ask(&p, &p.root, PATH, test.clone()).await;
    ask(&p, &p.root, PATH, test).await;
    let path = format!("{PATH}/{}/delete", made["binding"]["id"].as_str().unwrap());
    ask(&p, &p.root, &path, json!({})).await;

    let logs = capture.snapshot();
    let lines = logs.named("binding.changed");
    let changes: Vec<&Value> = lines
        .iter()
        .map(|line| &line["tumult.binding.change"])
        .collect();
    assert_eq!(changes, ["made", "removed"], "{}", logs.raw);
    assert_eq!(lines[0]["enduser.name"], "root", "{}", logs.raw);
    assert_eq!(lines[0]["tumult.binding.with_token"], true, "{}", logs.raw);
    let fingerprint = seen["binding_hash"].as_str().unwrap();
    assert!(!logs.raw.contains(fingerprint), "{}", logs.raw);
}

/// The run waits behind another one when its test is taken back. It never
/// started, so its page does not say that it did.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_never_started_does_not_say_that_it_started_without_an_approval() {
    let (srv, hold) = spawn_server_with_held_activity().await;
    let p = people(srv).await;
    p.srv.runs.runs_in(Some("lab".into()));
    let base = &p.srv.base;
    // The executor holds a step with such a name.
    let held = WHOLE_FAULT.replace("name: break-it", "name: hold-it");
    let id = register(base, &p.root, &held).await;
    let test = json!({"registry_id": id, "env": "dev"});
    let (_, made) = ask(&p, &p.root, PATH, test.clone()).await;
    let (_, first) = ask(&p, &p.root, "/api/runs", test.clone()).await;
    hold.wait_until_entered().await;
    let (_, second) = ask(&p, &p.root, "/api/runs", test).await;
    assert_eq!(second["state"], "queued", "{second}");
    let path = format!("{PATH}/{}/delete", made["binding"]["id"].as_str().unwrap());
    assert_eq!(ask(&p, &p.root, &path, json!({})).await.0, 200);
    hold.release();

    let notes = [&first, &second].map(|run| run["run_id"].as_str().unwrap().to_string());
    for (id, words) in notes
        .iter()
        .zip(["started without an approval", "needs no approval"])
    {
        let done = ended(base, &p.root, id).await;
        let note = done["approval"]["note"].as_str().unwrap();
        assert!(note.starts_with(words), "{done}");
    }
}
