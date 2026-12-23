//! The blast radius of a plan: the target its steps name, how many there
//! are, and what the Star Map knows to depend on it.

use serde_json::{json, Value};
use tumult_lake::SpanRow;

use crate::common::*;
use crate::runs::register_toon;

/// The experiment of the demo: it pauses a container and unpauses it.
const DEMO: &str = include_str!("../../../demo/experiments/demo-container.toon");

/// The topology of the demo around its database, smaller.
const TOPOLOGY: &str = r#"
[[service]]
name = "demo-traffic"
depends_on = ["demo-app"]

[[service]]
name = "demo-app"
depends_on = ["demo-postgres"]

[[service]]
name = "order-archive"
depends_on = ["demo-postgres"]

[[service]]
name = "demo-postgres"

[[service]]
name = "alone"
"#;

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let sent = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    (sent.status().as_u16(), sent.json().await.unwrap())
}

async fn scope_of(srv: &TestServer, toon: &str) -> Value {
    let registry_id = register_toon(&srv.base, toon).await;
    let ask = json!({"registry_id": registry_id, "env": "demo"});
    let (status, body) = post(&srv.base, "/api/runs/dry-run", ask).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
    body["plan"]["scope"].clone()
}

/// A span of `service` in `env`. A run span names `system` as its target.
fn span(id: &str, service: &str, env: &str, system: Option<&str>) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - 300 * NS,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}"),
        parent_span_id: None,
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        duration_ns: NS / 100,
        status_code: "Ok".into(),
        status_message: String::new(),
        service_name: service.into(),
        service_version: None,
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: system.map(str::to_string),
        target_technology: None,
        target_environment: Some(env.into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    }
}

/// A client span of `service` in `env` that calls `peer`, which answers
/// with no span.
fn call(id: &str, service: &str, env: &str, peer: &str) -> SpanRow {
    SpanRow {
        span_kind: "Client".into(),
        span_attrs: vec![("server.address".into(), peer.into())],
        ..span(id, service, env, None)
    }
}

async fn store(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// The map of the demo: the topology, the app that sends telemetry, and
/// the database as the system that experiments test.
async fn demo_map() -> TestServer {
    let srv = spawn_server().await;
    let sent = reqwest::Client::new()
        .post(format!("{}/api/topology", srv.base))
        .body(TOPOLOGY)
        .send()
        .await
        .unwrap();
    assert_eq!(sent.status().as_u16(), 200);
    let rows = vec![
        span("app", "demo-app", "demo", None),
        span("probe", "a-prober", "demo", Some("demo-postgres")),
    ];
    store(&srv, rows).await;
    srv
}

/// What the Star Map says of the one target `name` in `env`.
async fn asked(srv: &TestServer, token: Option<&str>, name: &str, env: &str) -> Value {
    let path = format!("/api/starmap/dependants?env={env}&target={name}");
    let (status, body) = match token {
        Some(token) => get_auth(&srv.base, &path, token).await,
        None => get(&srv.base, &path).await,
    };
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["targets"][0]["target"], name, "{body}");
    body["targets"][0]["nodes"].clone()
}

fn labels(node: &Value) -> Vec<&str> {
    let dependants = node["dependants"].as_array().expect("dependants");
    dependants
        .iter()
        .map(|one| one["label"].as_str().expect("a label"))
        .collect()
}

#[tokio::test]
async fn the_plan_of_the_demo_names_its_container_and_its_declared_target() {
    let srv = spawn_server().await;

    let scope = scope_of(&srv, DEMO).await;

    for step in [0, 1] {
        assert_eq!(
            scope["actions"][step]["targets"],
            json!({"container_id": "demo-postgres"}),
            "{scope}"
        );
    }
    assert_eq!(
        scope["target"],
        json!({"system": "demo-postgres", "environment": "demo"})
    );
}

#[tokio::test]
async fn two_steps_on_one_container_affect_one_target() {
    let srv = spawn_server().await;

    let scope = scope_of(&srv, DEMO).await;

    assert_eq!(
        scope["affects"],
        json!({
            "targets": [{"name": "demo-postgres", "namespace": null}],
            "steps_without_target": 0,
        })
    );
}

#[tokio::test]
async fn a_plan_whose_steps_name_nothing_says_how_many_do_not() {
    let srv = spawn_server().await;
    let scope = scope_of(&srv, RUN_TOON).await;
    assert_eq!(
        scope["affects"],
        json!({"targets": [], "steps_without_target": 3})
    );
    assert_eq!(scope["target"], Value::Null);
}

#[tokio::test]
async fn the_target_is_two_nodes_and_the_one_with_dependants_comes_first() {
    let srv = demo_map().await;

    let nodes = asked(&srv, None, "demo-postgres", "demo").await;

    assert_eq!(nodes.as_array().unwrap().len(), 2, "{nodes}");
    let service = &nodes[0];
    assert_eq!(service["id"], "svc:demo-postgres", "{nodes}");
    assert_eq!(
        labels(service),
        ["demo-app", "order-archive", "demo-traffic"]
    );
    assert_eq!(service["total"], 3);
    assert_eq!(service["direct"], 2);
    assert_eq!(service["dependants"][0]["hops"], 1);
    assert_eq!(service["dependants"][0]["through"], Value::Null);
    assert_eq!(service["dependants"][2]["hops"], 2);
    assert_eq!(service["dependants"][2]["through"], "demo-app");
    let system = &nodes[1];
    assert_eq!(system["id"], "sys:demo/demo-postgres", "{nodes}");
    assert_eq!(system["total"], 0);
}

/// The link of the page: the map with the focus, the depth and the
/// environment that the answer gives shows each dependant.
#[tokio::test]
async fn the_map_the_answer_points_to_shows_each_dependant() {
    let srv = demo_map().await;
    let nodes = asked(&srv, None, "demo-postgres", "demo").await;
    let service = &nodes[0];
    // The declared database names no environment, so a map of one
    // environment leaves it out.
    assert_eq!(service["map_env"], Value::Null, "{service}");
    assert_eq!(service["depth"], 2, "{service}");
    assert_eq!(nodes[1]["map_env"], "demo", "{nodes}");

    let path = "/api/starmap?focus=svc:demo-postgres&depth=2";
    let (_, map) = get(&srv.base, path).await;

    assert_eq!(map["focus_found"], true, "{map}");
    let shown: Vec<&Value> = map["nodes"].as_array().unwrap().iter().collect();
    for one in service["dependants"].as_array().unwrap() {
        assert!(shown.iter().any(|node| node["id"] == one["id"]), "{one}");
    }
}

#[tokio::test]
async fn a_target_no_one_depends_on_is_on_the_map_with_no_dependant() {
    let srv = demo_map().await;
    let nodes = asked(&srv, None, "alone", "demo").await;
    assert_eq!(nodes[0]["id"], "svc:alone", "{nodes}");
    assert_eq!(nodes[0]["dependants"], json!([]));
    assert_eq!(nodes[0]["depth"], 1);
}

#[tokio::test]
async fn a_target_that_is_not_on_the_map_has_no_node() {
    let srv = demo_map().await;
    assert_eq!(asked(&srv, None, "nowhere", "demo").await, json!([]));
}

#[tokio::test]
async fn several_targets_are_answered_in_the_order_they_were_asked_once_each() {
    let srv = demo_map().await;
    let path = "/api/starmap/dependants?target=nowhere&target=demo-app&target=nowhere";
    let (status, body) = get(&srv.base, path).await;
    assert_eq!(status, 200, "{body}");
    let targets = body["targets"].as_array().unwrap();
    let names: Vec<&Value> = targets.iter().map(|one| &one["target"]).collect();
    assert_eq!(names, ["nowhere", "demo-app"]);
    assert_eq!(body["env"], Value::Null);
    assert_eq!(body["range"], "7d");
}

/// `shop-db` is called in two environments, by a service of each.
async fn two_environments() -> TestServer {
    let srv = spawn_server().await;
    let rows = vec![
        span("a", "demo-shop", "demo", None),
        call("ac", "demo-shop", "demo", "shop-db"),
        span("b", "secret-shop", "prod", None),
        call("bc", "secret-shop", "prod", "shop-db"),
    ];
    store(&srv, rows).await;
    srv
}

#[tokio::test]
async fn a_user_with_scopes_sees_no_name_and_no_count_of_another_environment() {
    let srv = two_environments().await;
    let token = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;

    let nodes = asked(&srv, Some(&token), "shop-db", "demo").await;
    assert_eq!(labels(&nodes[0]), ["demo-shop"], "{nodes}");
    assert_eq!(nodes[0]["total"], 1);
    assert_eq!(nodes[0]["map_env"], "demo");

    let path = "/api/starmap/dependants?target=shop-db";
    let (status, open) = get_auth(&srv.base, path, &token).await;
    assert_eq!(status, 200, "{open}");
    assert!(!open.to_string().contains("secret"), "{open}");
    assert_eq!(open["targets"][0]["nodes"][0]["total"], 1, "{open}");

    let path = "/api/starmap/dependants?target=shop-db&env=prod";
    let (status, refused) = get_auth(&srv.base, path, &token).await;
    assert_eq!(status, 403, "{refused}");
    assert!(!refused.to_string().contains("secret"), "{refused}");
}

#[tokio::test]
async fn the_answer_of_one_user_is_never_served_to_another() {
    let srv = two_environments().await;
    let everyone = add_scoped_token(&srv, "everything", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let path = "/api/starmap/dependants?target=shop-db";
    let (_, all) = get_auth(&srv.base, path, &everyone).await;
    assert_eq!(all["targets"][0]["nodes"][0]["total"], 2, "{all}");
    let (_, one) = get_auth(&srv.base, path, &scoped).await;
    assert_eq!(one["targets"][0]["nodes"][0]["total"], 1, "{one}");
}

/// A declared service names no environment, so the map hides it from a
/// user with scopes, and so does this answer.
#[tokio::test]
async fn a_user_with_scopes_sees_only_the_nodes_the_map_shows_them() {
    let srv = demo_map().await;
    let token = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let nodes = asked(&srv, Some(&token), "demo-postgres", "demo").await;
    assert_eq!(nodes.as_array().unwrap().len(), 1, "{nodes}");
    assert_eq!(nodes[0]["id"], "sys:demo/demo-postgres");
    assert!(!nodes.to_string().contains("order-archive"), "{nodes}");
}

/// A plan for one environment shows no service that runs only in another,
/// also to a user who may see both.
#[tokio::test]
async fn an_environment_leaves_out_what_runs_only_in_another() {
    let srv = two_environments().await;
    for (env, only) in [("demo", "demo-shop"), ("prod", "secret-shop")] {
        let nodes = asked(&srv, None, "shop-db", env).await;
        assert_eq!(labels(&nodes[0]), [only], "{nodes}");
    }
}

#[tokio::test]
async fn a_question_without_a_target_or_with_too_many_is_refused() {
    let srv = spawn_server().await;
    let many: Vec<String> = (0..11).map(|n| format!("target=t{n}")).collect();
    let long = format!("target={}", "x".repeat(254));
    for query in ["env=demo", "target=", &many.join("&"), &long] {
        let path = format!("/api/starmap/dependants?{query}");
        let (status, body) = get(&srv.base, &path).await;
        assert_eq!(status, 400, "{query}: {body}");
    }
    let most = many[..10].join("&");
    let longest = format!("target={}", "x".repeat(253));
    for query in [most, longest] {
        let path = format!("/api/starmap/dependants?{query}");
        let (status, body) = get(&srv.base, &path).await;
        assert_eq!(status, 200, "{query}: {body}");
    }
}

/// What the page of a run does: it reads the environment of the run in its
/// trail and asks for the plan there. A user with scopes that leave out
/// `dev` gets the plan so, and a 403 for a question without one.
#[tokio::test]
async fn a_user_with_scopes_reads_the_plan_in_the_environment_of_the_run() {
    let srv = spawn_server().await;
    let token = add_scoped_token(&srv, "demo-only", "operator", &["demo"]).await;
    let olga = add_scoped_token(&srv, "everything", "operator", &[]).await;
    let ask = json!({"toon": DEMO});
    let (status, made) = post_auth(&srv.base, "/api/runs/validate", &olga, ask).await;
    assert_eq!(status, 200, "{made}");
    let registry_id = &made["registry_id"];
    let ask = json!({"registry_id": registry_id, "env": "demo"});
    let (status, started) = post_auth(&srv.base, "/api/runs", &olga, ask).await;
    assert_eq!(status, 202, "{started}");

    let path = format!("/api/runs/{}", started["run_id"].as_str().unwrap());
    let (status, run) = get_auth(&srv.base, &path, &token).await;
    assert_eq!(status, 200, "{run}");
    let trail = run["audit"].as_array().expect("a trail");
    let kept = trail
        .iter()
        .find(|entry| entry["event"] == "requested_context")
        .and_then(|entry| entry["detail"].as_str())
        .expect("the context of the request");
    let context: Value = serde_json::from_str(kept).expect("JSON");
    assert_eq!(context, json!({"env": "demo", "target": null}));

    let ask = json!({"registry_id": registry_id, "env": context["env"]});
    let (status, plan) = post_auth(&srv.base, "/api/runs/dry-run", &token, ask).await;
    assert_eq!(status, 200, "{plan}");
    assert_eq!(
        plan["plan"]["scope"]["affects"]["targets"][0]["name"],
        "demo-postgres"
    );
    let ask = json!({"registry_id": registry_id});
    let (status, refused) = post_auth(&srv.base, "/api/runs/dry-run", &token, ask).await;
    assert_eq!(status, 403, "{refused}");
}

/// The map of the blast radius of `focus` in `env`.
async fn view(srv: &TestServer, token: Option<&str>, focus: &str, env: &str) -> Value {
    let path = format!("/api/starmap?view=blast&focus={focus}&env={env}");
    let (status, map) = match token {
        Some(token) => get_auth(&srv.base, &path, token).await,
        None => get(&srv.base, &path).await,
    };
    assert_eq!(status, 200, "{map}");
    map
}

fn sorted(rows: &Value, key: &str) -> Vec<String> {
    let mut found: Vec<String> = rows
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row[key].as_str().expect("text").to_string())
        .collect();
    found.sort();
    found
}

/// The view of the map holds the target, what the answer for the page of a
/// run names, the other node of the name, and only the edges of the walk.
#[tokio::test]
async fn the_view_of_a_blast_radius_draws_what_the_page_of_the_run_names() {
    let srv = demo_map().await;
    let said = asked(&srv, None, "demo-postgres", "demo").await;

    let map = view(&srv, None, "svc:demo-postgres", "demo").await;

    assert_eq!(map["focus_found"], true, "{map}");
    assert_eq!(
        sorted(&map["nodes"], "id"),
        [
            "svc:demo-app",
            "svc:demo-postgres",
            "svc:demo-traffic",
            "svc:order-archive",
            "sys:demo/demo-postgres",
        ]
    );
    assert_eq!(
        sorted(&map["edges"], "id"),
        [
            "svc:demo-app|depends_on|svc:demo-postgres",
            "svc:demo-traffic|depends_on|svc:demo-app",
            "svc:order-archive|depends_on|svc:demo-postgres",
        ]
    );
    let blast = &map["blast"];
    for one in said[0]["dependants"].as_array().unwrap() {
        let id = one["id"].as_str().unwrap();
        assert_eq!(blast["steps"][id], one["hops"], "{map}");
    }
    assert_eq!(blast["steps"].as_object().unwrap().len(), 3);
    for key in ["total", "direct", "depth", "map_env"] {
        assert_eq!(blast[key], said[0][key], "{key}: {map}");
    }
    assert_eq!(blast["same"], json!(["sys:demo/demo-postgres"]));
    assert_eq!(blast["parts"], json!([]));
    let floating = map["nodes"].as_array().unwrap();
    assert!(
        floating.iter().all(|node| node["parent"].is_null()),
        "{map}"
    );
    assert_eq!(map["counts"]["nodes"], 5);
}

#[tokio::test]
async fn the_view_of_a_blast_radius_keeps_to_the_scopes_and_the_environment() {
    let srv = two_environments().await;
    let token = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let everyone = add_scoped_token(&srv, "everything", "viewer", &[]).await;
    for (token, env, only) in [
        (Some(token.as_str()), "demo", "svc:demo-shop"),
        (Some(everyone.as_str()), "prod", "svc:secret-shop"),
    ] {
        let map = view(&srv, token, "ext:shop-db", env).await;
        assert_eq!(sorted(&map["nodes"], "id"), ["ext:shop-db", only], "{map}");
        assert_eq!(map["blast"]["total"], 1);
    }
    let demo = demo_map().await;
    let scoped = add_scoped_token(&demo, "demo-only", "viewer", &["demo"]).await;
    let map = view(&demo, Some(&scoped), "svc:demo-postgres", "demo").await;
    assert_eq!(map["focus_found"], false, "it names no environment: {map}");
    assert_eq!(map["nodes"], json!([]));
    assert!(map.get("blast").is_none(), "{map}");
    let refused = "/api/starmap?view=blast&focus=ext:shop-db&env=prod";
    let (status, body) = get_auth(&srv.base, refused, &token).await;
    assert_eq!(status, 403, "{body}");
}

#[tokio::test]
async fn a_view_is_the_blast_radius_of_a_node_or_a_bad_request() {
    let srv = demo_map().await;
    for query in ["view=blast", "view=other&focus=svc:demo-app"] {
        let (status, body) = get(&srv.base, &format!("/api/starmap?{query}")).await;
        assert_eq!(status, 400, "{query}: {body}");
    }
    // The two views of one node are two answers of the cache.
    let map = view(&srv, None, "svc:demo-app", "demo").await;
    assert_eq!(map["blast"]["total"], 1, "{map}");
    let (_, around) = get(&srv.base, "/api/starmap?focus=svc:demo-app&env=demo").await;
    assert!(around.get("blast").is_none(), "{around}");
}
