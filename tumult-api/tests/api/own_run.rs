//! The person who asked for a run may approve it outside production. The
//! daemon decides what production is, from everything it knows of the run
//! and whatever the way it was asked for, and it needs a word of the
//! operator that the place is not production: no one gets a run in
//! production through alone by calling it something else.

use serde_json::{json, Value};

use crate::agent_policy::WHOLE_FAULT;
use crate::common::*;
use crate::one_approver::{approve, detail, ended, people, register, People};

/// What a requester is told who may not approve their run in production.
const PRODUCTION: &str =
    "You asked for this run, and it is for production, so another person has to approve it.";

/// What the records say of a run one person asked for and approved.
const ALONE: &str = "approved by the person who asked for it";

/// A fault whose plan is aimed at `environment`.
fn aimed_at(environment: &str) -> String {
    WHOLE_FAULT
        .replace("title: a whole fault", "title: a fault of one person")
        .replace(
            "environment: dev",
            &format!("environment: \"{environment}\""),
        )
}

/// How a person asks for a run, with the environment they name.
#[derive(Debug, Clone, Copy)]
enum Way {
    /// `POST /api/runs`, as **New run** does.
    Request,
    Schedule,
    GameDay,
}

const WAYS: [Way; 3] = [Way::Request, Way::Schedule, Way::GameDay];

/// The run of `toon` in `env` that root, the admin, asked for by `way`. It
/// waits for an approval.
async fn asked_by(way: Way, p: &People, toon: &str, env: &str) -> String {
    asked_for(way, p, toon, Some(env)).await
}

/// [`asked_by`], for a request that may name no environment.
async fn asked_for(way: Way, p: &People, toon: &str, env: Option<&str>) -> String {
    let base = &p.srv.base;
    let with_env = |mut body: Value| {
        if let Some(env) = env {
            body["env"] = json!(env);
        }
        body
    };
    let (db, ingest, runs) = (&p.srv.db_path, &p.srv.ingest, &p.srv.runs);
    match way {
        Way::Request => {
            let id = register(base, &p.root, toon).await;
            let body = with_env(json!({"registry_id": id}));
            let (status, made) = post_auth(base, "/api/runs", &p.root, body).await;
            assert_eq!(status, 202, "{made}");
        }
        Way::Schedule => {
            let id = register(base, &p.root, toon).await;
            let body = with_env(json!({"name": "nightly", "registry_id": id, "interval_s": 3600}));
            let (status, made) = post_auth(base, "/api/schedules", &p.root, body).await;
            assert_eq!(status, 201, "{made}");
            exec_write(&p.srv, |writer| {
                writer
                    .execute("UPDATE run_schedules SET next_run_at_ns = 0", [])
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await;
            let fired = tumult_ingest::schedules::fire_due_schedules(db, ingest, runs).await;
            assert_eq!(fired, Ok(1));
        }
        Way::GameDay => {
            let day = "title: a day\nexperiments[1]:\n  - path: a.toon\n    compliance_maps[0]:\n";
            let body = json!({"toon": day, "experiments": {"a.toon": toon}});
            let (status, made) = post_auth(base, "/api/gamedays/validate", &p.root, body).await;
            assert_eq!(status, 200, "{made}");
            let id = made["gameday_registry_id"].as_str().unwrap();
            let path = format!("/api/gamedays/{id}/runs");
            let (status, made) = post_auth(base, &path, &p.root, with_env(json!({}))).await;
            assert_eq!(status, 202, "{made}");
            let started = tumult_ingest::gamedays::advance_campaigns(db, ingest, runs).await;
            assert_eq!(started, Ok(1));
        }
    }
    let (_, queue) = get_auth(base, "/api/approvals", &p.root).await;
    assert_eq!(queue["count"], 1, "{queue}");
    queue["queue"][0]["run_id"].as_str().unwrap().to_string()
}

/// Bind the plan of `toon` to each of `environments`, as an admin does in
/// the bindings file.
fn bind(p: &People, toon: &str, environments: &[&str]) {
    let sources = tumult_ingest::runs::no_server_sources();
    let (plan, injected) = tumult_ingest::prepare_run(toon, &Default::default(), &sources).unwrap();
    let hash = tumult_ingest::execution_policy::execution_hash(&plan, &injected).unwrap();
    let bindings: Vec<Value> = environments
        .iter()
        .map(|env| json!({"sha256": hash, "env": env, "target": null}))
        .collect();
    let path = p.srv.db_path.with_extension("execution-bindings.json");
    std::fs::write(path, serde_json::to_vec(&bindings).unwrap()).unwrap();
}

/// Root asked for the run `run_id` and may not approve it, for `why`:
/// nothing is recorded, and the pages say so before they try.
async fn assert_needs_another_person(p: &People, run_id: &str, why: &str, told: &str) {
    let base = &p.srv.base;
    let (status, body) = approve(base, &p.root, run_id).await;
    assert_eq!(status, 403, "{told}: {body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains(why), "{told}: {body}");
    let waits = detail(base, &p.root, run_id).await;
    assert_eq!(waits["run"]["state"], "pending_approval", "{told}: {waits}");
    assert_eq!(waits["approval"]["decisions"], json!([]), "{told}: {waits}");
    let request = &waits["approval"]["request"];
    assert_eq!(request["needs_another_person"], error, "{told}: {request}");
}

/// The attack: ask for `dev` on a test server with a plan aimed at
/// production, then approve it yourself.
#[tokio::test]
async fn a_plan_aimed_at_production_needs_another_person_whatever_the_run_is_called() {
    for way in WAYS {
        for (env, plan) in [("dev", "prod"), ("lab", "EU.Live2"), ("prod", "dev")] {
            let p = people(spawn_server_in(Some("dev")).await).await;
            let told = format!("{way:?} {env} {plan}");
            let run_id = asked_by(way, &p, &aimed_at(plan), env).await;

            assert_needs_another_person(&p, &run_id, PRODUCTION, &told).await;

            let ruth = add_scoped_token(&p.srv, "ruth", "admin", &[]).await;
            let (status, body) = approve(&p.srv.base, &ruth, &run_id).await;
            assert_eq!(status, 200, "{told}: {body}");
        }
    }
}

/// Each of bound and unbound, on a daemon whose operator says nothing, says
/// that it is a test server, or says production.
#[tokio::test]
async fn the_requester_approves_alone_only_where_the_operator_says_it_is_not_production() {
    let plan = aimed_at("dev");
    let unsaid = Some("TUMULT_ENVIRONMENT");
    for way in WAYS {
        for (bound, daemon, refused) in [
            (true, None, None),
            (true, Some("lab"), None),
            (true, Some("prod-eu"), Some(PRODUCTION)),
            (true, Some("devprod"), Some(PRODUCTION)),
            (false, None, unsaid),
            (false, Some("lab"), None),
            (false, Some("customer-a"), None),
            (false, Some("nonprod"), None),
            (false, Some("live"), Some(PRODUCTION)),
        ] {
            // The names are read in one place: one way to ask tries them all.
            let another_name = matches!(daemon, Some("devprod" | "customer-a" | "nonprod"));
            if another_name && !matches!(way, Way::Request) {
                continue;
            }
            let told = format!("{way:?} bound {bound} on {daemon:?}");
            let p = people(spawn_server_in(daemon).await).await;
            if bound {
                bind(&p, &plan, &["dev"]);
            }
            let run_id = asked_by(way, &p, &plan, "dev").await;
            if let Some(why) = refused {
                assert_needs_another_person(&p, &run_id, why, &told).await;
                continue;
            }
            let (status, body) = approve(&p.srv.base, &p.root, &run_id).await;
            assert_eq!(status, 200, "{told}: {body}");
        }
    }
}

#[tokio::test]
async fn a_run_one_person_asked_for_and_approved_says_so_in_its_records() {
    let p = people(spawn_server_in(Some("demo")).await).await;
    let base = &p.srv.base;
    let run_id = asked_by(Way::Request, &p, &aimed_at("demo"), "demo").await;
    let waits = detail(base, &p.root, &run_id).await;
    let request = &waits["approval"]["request"];
    assert_eq!(request["needs_another_person"], Value::Null, "{waits}");
    assert_eq!(request["daemon_environment"], "demo", "{waits}");
    assert_eq!(waits["approval"]["cannot_approve"], Value::Null, "{waits}");
    assert_eq!(waits["run"]["approved_by_requester"], false, "{waits}");

    assert_eq!(approve(base, &p.root, &run_id).await.0, 200);

    let done = ended(base, &p.root, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(done["run"]["approved_by"], "root", "{done}");
    assert_eq!(done["run"]["approved_by_requester"], true, "{done}");
    let audit = done["audit"].as_array().unwrap();
    let approved = audit.iter().find(|e| e["event"] == "approved").unwrap();
    assert!(
        approved["detail"].as_str().unwrap().contains(ALONE),
        "{approved}"
    );
}

/// An older client names no environment. The run goes to `dev`, and nothing
/// takes that for what the person said: the operator alone decides.
#[tokio::test]
async fn a_request_that_names_no_environment_leaves_the_word_to_the_operator() {
    let plan = WHOLE_FAULT.replace("  environment: dev\n", "");
    for way in WAYS {
        for (daemon, refused) in [
            (None, Some("TUMULT_ENVIRONMENT")),
            (Some("dev"), None),
            (Some("prod"), Some(PRODUCTION)),
        ] {
            let told = format!("{way:?} on {daemon:?}");
            let p = people(spawn_server_in(daemon).await).await;
            let run_id = asked_for(way, &p, &plan, None).await;
            let waits = detail(&p.srv.base, &p.root, &run_id).await;
            let request = &waits["approval"]["request"];
            assert_eq!(request["env"], "dev", "{told}: {request}");
            assert_eq!(request["env_stated"], false, "{told}: {request}");
            if let Some(why) = refused {
                assert_needs_another_person(&p, &run_id, why, &told).await;
                continue;
            }
            assert_eq!(
                approve(&p.srv.base, &p.root, &run_id).await.0,
                200,
                "{told}"
            );
        }
    }
    let p = people(spawn_server_in(None).await).await;
    let run_id = asked_by(Way::Schedule, &p, &plan, "dev").await;
    let waits = detail(&p.srv.base, &p.root, &run_id).await;
    assert_eq!(waits["approval"]["request"]["env_stated"], true, "{waits}");
}

/// A schedule shows where its runs go, and that no one said so.
#[tokio::test]
async fn a_schedule_without_an_environment_goes_to_dev_and_says_so() {
    let p = people(spawn_server_in(None).await).await;
    let base = &p.srv.base;
    asked_for(Way::Schedule, &p, &aimed_at("dev"), None).await;
    let dora = add_scoped_token(&p.srv, "dora", "operator", &["dev"]).await;
    let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;

    let (_, seen) = get_auth(base, "/api/schedules", &dora).await;
    let (_, hidden) = get_auth(base, "/api/schedules", &sam).await;

    assert_eq!(seen["schedules"][0]["env"], "dev", "{seen}");
    assert_eq!(seen["schedules"][0]["env_stated"], false, "{seen}");
    assert_eq!(hidden["count"], 0, "{hidden}");
}

/// A plan bound to production too is one of production, whatever this run
/// is called.
#[tokio::test]
async fn a_plan_that_is_also_bound_to_production_needs_another_person() {
    let plan = aimed_at("dev");
    for production in ["production", "devprod"] {
        let p = people(spawn_server_in(Some("dev")).await).await;
        bind(&p, &plan, &["dev", production]);
        let run_id = asked_by(Way::Request, &p, &plan, "dev").await;
        assert_needs_another_person(&p, &run_id, PRODUCTION, production).await;
    }
}

/// Before anyone is asked, the dry run says whether the one who asks may
/// approve the run. A run that needs no approval needs no one.
#[tokio::test]
async fn a_dry_run_says_whether_the_one_who_asks_may_approve_the_run() {
    let p = people(spawn_server_in(Some("dev")).await).await;
    let base = &p.srv.base;
    let fault = register(base, &p.root, &aimed_at("dev")).await;
    let measures = register(base, &p.root, crate::runs::PROBE_ONLY_TOON).await;
    for (id, env, tier, another) in [
        (&fault, "dev", "T3", false),
        (&fault, "prod", "T3", true),
        (&measures, "prod", "T0", false),
    ] {
        let ask = json!({"registry_id": id, "env": env});
        let (_, seen) = post_auth(base, "/api/runs/dry-run", &p.root, ask).await;
        let context = &seen["execution_context"];
        assert_eq!(context["tier"], tier, "{env}: {seen}");
        assert_eq!(context["daemon_environment"], "dev", "{seen}");
        let told = context["needs_another_person"].as_str();
        assert_eq!(
            told.is_some_and(|told| told.starts_with(PRODUCTION)),
            another,
            "{seen}"
        );
        assert!(another || told.is_none(), "{seen}");
    }
}

/// The name in the plan may come from a value of the run or of its
/// configuration.
#[tokio::test]
async fn an_environment_filled_in_by_a_value_is_read_with_its_value() {
    let configured = aimed_at("${config.zone}").replace(
        "title: a fault of one person\n",
        "title: a fault of one person\nconfiguration:\n  zone:\n    type: inline\n    value: prod\n",
    );
    for (toon, vars) in [
        (aimed_at("${where}"), json!({"where": "prod"})),
        (configured, json!({})),
    ] {
        let p = people(spawn_server_in(Some("dev")).await).await;
        let base = &p.srv.base;
        let body = json!({"toon": toon, "vars": vars});
        let (_, made) = post_auth(base, "/api/runs/validate", &p.root, body).await;
        assert_eq!(made["valid"], true, "{made}");
        let ask = json!({"registry_id": made["registry_id"], "env": "dev", "vars": vars});
        let (status, asked) = post_auth(base, "/api/runs", &p.root, ask).await;
        assert_eq!(status, 202, "{asked}");
        let run_id = asked["run_id"].as_str().unwrap();
        assert_needs_another_person(&p, run_id, PRODUCTION, &toon).await;
    }
}

/// The agent of root asks as root. A plan for production is not asked for
/// as `dev`, no token for MCP approves, and root approves only outside
/// production.
#[tokio::test]
async fn a_run_asked_for_through_mcp_follows_the_rule_of_its_user() {
    let p = people(spawn_server_in(Some("dev")).await).await;
    let base = &p.srv.base;
    let ask = json!({"name": "agent of root", "kind": "mcp"});
    let (_, made) = post_auth(base, "/api/tokens", &p.root, ask).await;
    let agent = made["token"].as_str().unwrap();
    let production = register(base, &p.root, &aimed_at("prod")).await;
    let dev = register(base, &p.root, &aimed_at("dev")).await;
    let ask = |id: &str, env: &str| json!({"registry_id": id, "env": env});

    let (status, body) = post_auth(base, "/api/runs", agent, ask(&production, "dev")).await;
    assert_eq!(status, 422, "{body}");

    let (_, asked) = post_auth(base, "/api/runs", agent, ask(&production, "prod")).await;
    let run_id = asked["run_id"].as_str().unwrap();
    assert_needs_another_person(&p, run_id, PRODUCTION, "through MCP").await;

    let (_, asked) = post_auth(base, "/api/runs", agent, ask(&dev, "dev")).await;
    let run_id = asked["run_id"].as_str().unwrap();
    assert_eq!(asked["state"], "pending_approval", "it starts by no one");
    assert_eq!(approve(base, agent, run_id).await.0, 401);
    assert_eq!(approve(base, &p.root, run_id).await.0, 200);
}

/// The role, the environments and the reject stay as they are for anyone.
#[tokio::test]
async fn the_requester_needs_the_role_and_the_environments_of_any_approver() {
    let plan = aimed_at("dev");
    let p = people(spawn_server_in(Some("dev")).await).await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, &plan).await;
    let ask = json!({"registry_id": id, "env": "dev"});
    for (token, why) in [(&p.olga, 403), (&p.anna, 403)] {
        let (_, asked) = post_auth(base, "/api/runs", token, ask.clone()).await;
        let run_id = asked["run_id"].as_str().unwrap();
        assert_eq!(approve(base, token, run_id).await.0, why);
    }
    // The lake alone would take the last one: only the plan says production.
    let hidden = register(base, &p.root, &aimed_at("prod")).await;
    for (id, env, expected) in [(&id, "dev", 200), (&id, "prod", 403), (&hidden, "dev", 403)] {
        let ask = json!({"registry_id": id, "env": env});
        let (_, asked) = post_auth(base, "/api/runs", &p.root, ask).await;
        let path = format!("/api/runs/{}/reject", asked["run_id"].as_str().unwrap());
        let (status, body) = post_auth(base, &path, &p.root, json!({})).await;
        assert_eq!(status, expected, "{body}");
    }
}

/// While sign-in is off there is one identity: it is the one who asked.
#[tokio::test]
async fn without_sign_in_the_open_identity_follows_the_same_rule() {
    for (env, expected) in [("dev", 200), ("prod", 403)] {
        let srv = spawn_server_in(Some("dev")).await;
        let body = json!({"toon": aimed_at(env)});
        let post = |path: String, body: Value| async move {
            let client = reqwest::Client::new();
            let answer = client.post(path).json(&body).send().await.unwrap();
            let status = answer.status().as_u16();
            (status, answer.json::<Value>().await.unwrap())
        };
        let (_, made) = post(format!("{}/api/runs/validate", srv.base), body).await;
        let ask = json!({"registry_id": made["registry_id"], "env": env});
        let (_, asked) = post(format!("{}/api/runs", srv.base), ask).await;
        let run_id = asked["run_id"].as_str().unwrap();
        let shown = crate::one_approver::shown_without_sign_in(&srv.base, run_id).await;
        let path = format!("{}/api/runs/{run_id}/approve", srv.base);
        let (status, body) = post(path, shown).await;
        assert_eq!(status, expected, "{env}: {body}");
    }
}

/// A request of an older version names no environment the daemon can read,
/// or its plan can not be read any more: it counts as production.
#[tokio::test]
async fn a_request_whose_place_is_not_known_counts_as_production() {
    for change in [
        "UPDATE approval_requests SET env = ''",
        "UPDATE run_registry SET definition_toon = 'no plan'",
    ] {
        let p = people(spawn_server_in(Some("dev")).await).await;
        let run_id = asked_by(Way::Request, &p, &aimed_at("dev"), "dev").await;
        exec_write(&p.srv, move |writer| {
            writer
                .execute(change, [])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .await;
        assert_needs_another_person(&p, &run_id, "counts as production", change).await;
    }
}
