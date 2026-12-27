//! A run asked for with a token for MCP: the three routes that look at it,
//! ask for it and follow it, each within the environments of the user; and
//! the key of a request, with which it is asked for once.

use serde_json::{json, Value};

use crate::common::*;
use crate::one_approver::{approve, detail, shown_with};

/// A fault that an agent may ask for, bound as the other definitions of
/// these tests are: its runs are of the tier of their environment.
pub(crate) static AGENT_TOON: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    crate::agent_policy::WHOLE_FAULT
        .replace("title: a whole fault", "title: a fault of an agent")
        .replace("environment: dev", "environment: staging")
});

/// The server with the admin `root` and the operator olga of `staging`; the
/// tokens of root for the API and of olga for MCP.
async fn olga_of_staging(srv: &TestServer) -> (String, String) {
    let root = add_scoped_token(srv, "root", "admin", &[]).await;
    add_scoped_token(srv, "olga", "operator", &["staging"]).await;
    (root, token_for_mcp(srv, "olga").await)
}

/// A token for MCP of the user `name`.
async fn token_for_mcp(srv: &TestServer, name: &str) -> String {
    let secret = tumult_auth::new_token();
    let row = tumult_lake::TokenRow {
        id: format!("t-{name}-mcp"),
        user_id: format!("u-{name}"),
        name: format!("agent of {name}"),
        token_hash: tumult_auth::sha256_hex(&secret),
        created_at_ns: 1,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: tumult_lake::TOKEN_FOR_MCP.into(),
        environment: None,
    };
    exec_write(srv, move |writer| {
        writer.create_token(&row).map_err(|e| e.to_string())
    })
    .await;
    secret
}

async fn registered(srv: &TestServer, token: &str) -> String {
    let body = json!({"toon": *AGENT_TOON});
    let (status, body) = post_auth(&srv.base, "/api/runs/validate", token, body).await;
    assert_eq!(status, 200, "{body}");
    body["registry_id"].as_str().expect("an id").to_string()
}

async fn ask(srv: &TestServer, token: &str, body: &Value) -> (u16, Value) {
    post_auth(&srv.base, "/api/runs", token, body.clone()).await
}

/// How many runs the lake has.
fn runs(srv: &TestServer) -> i64 {
    let reader = tumult_lake::Store::at(&srv.db_path).read_only().unwrap();
    let rows = reader.query_json_rows("SELECT COUNT(*) AS n FROM runs");
    rows.unwrap()[0]["n"].as_i64().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_for_mcp_validates_a_definition_and_registers_it_as_its_user() {
    let srv = spawn_server().await;
    let (root, olga) = olga_of_staging(&srv).await;

    let id = registered(&srv, &olga).await;

    let (_, def) = get_auth(&srv.base, &format!("/api/registry/{id}"), &root).await;
    assert_eq!(def["definition"]["registered_by"], "olga", "{def}");
    let (status, _) = get_auth(&srv.base, &format!("/api/registry/{id}"), &olga).await;
    assert_eq!(status, 401, "the registry itself stays closed");
}

/// What `tumult validate` says of the same two files.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fault_of_the_file_is_told_in_the_words_of_the_cli() {
    let srv = spawn_server().await;
    let (_, olga) = olga_of_staging(&srv).await;
    let placeholder = RUN_TOON.replace("title: api run", "title: ${zone} run");
    let requirement = RUN_TOON.replace(
        "method[3]:",
        "regulatory:\n  frameworks[1]: DORA\n  requirements[1]:\n    - id: dora.art12.9\n      \
         description: d\n      evidence: e\nmethod[3]:",
    );
    for (toon, words) in [
        (placeholder, "template: nothing gives a value to ${zone}. "),
        (requirement, "did you mean 'dora.art12'?"),
    ] {
        let body = json!({"toon": toon});
        let (_, said) = post_auth(&srv.base, "/api/runs/validate", &olga, body).await;
        assert_eq!(said["valid"], false, "{said}");
        assert!(said["error"].as_str().unwrap().contains(words), "{said}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_for_mcp_dry_runs_only_in_the_environments_of_its_user() {
    let srv = spawn_server().await;
    let (_, olga) = olga_of_staging(&srv).await;
    let id = registered(&srv, &olga).await;
    let look = |env: &str| {
        let body = json!({"registry_id": id, "env": env});
        post_auth_owned(&srv.base, "/api/runs/dry-run", &olga, body)
    };

    let (own, seen) = look("staging").await;
    let (other, said) = look("prod").await;

    assert_eq!(own, 200, "{seen}");
    assert_eq!(seen["execution_context"]["env"], "staging", "{seen}");
    assert_eq!(other, 403, "{said}");
    assert_eq!(runs(&srv), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_for_mcp_reads_only_the_runs_of_its_user_and_releases_none() {
    let srv = spawn_server().await;
    let (root, olga) = olga_of_staging(&srv).await;
    let id = registered(&srv, &olga).await;
    let staging = json!({"registry_id": id, "env": "staging"});
    let prod = json!({"registry_id": id, "env": "prod"});
    let (_, own) = ask(&srv, &olga, &staging).await;
    let (_, other) = ask(&srv, &root, &prod).await;
    let own = own["run_id"].as_str().unwrap().to_string();
    let other = other["run_id"].as_str().unwrap();

    let seen = detail(&srv.base, &olga, &own).await;
    assert_eq!(seen["run"]["requested_by"], "olga", "{seen}");
    let (status, _) = get_auth(&srv.base, &format!("/api/runs/{other}"), &olga).await;
    assert_eq!(status, 404);

    let root_agent = token_for_mcp(&srv, "root").await;
    for token in [&olga, &root_agent] {
        for how in ["approve", "reject", "break-glass", "stop", "retry-rollback"] {
            let path = format!("/api/runs/{own}/{how}");
            let (status, body) = post_auth(&srv.base, &path, token, json!({})).await;
            assert_eq!(status, 401, "{how}: {body}");
        }
        let (status, _) = post_auth(&srv.base, "/api/runs/stop-all", token, json!({})).await;
        assert_eq!(status, 401);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_key_asks_for_one_run_whatever_its_tier_and_however_often_it_is_sent() {
    let srv = spawn_server().await;
    let (root, olga) = olga_of_staging(&srv).await;
    // A run with probes alone is tier T0: it starts at once.
    let probes = json!({"toon": crate::runs::PROBE_ONLY_TOON});
    let (_, probes) = post_auth(&srv.base, "/api/runs/validate", &root, probes).await;
    for (registry_id, state) in [
        (json!(registered(&srv, &olga).await), "pending_approval"),
        (probes["registry_id"].clone(), "queued"),
    ] {
        let before = runs(&srv);
        let body = json!({
            "registry_id": registry_id, "env": "staging", "request_key": format!("k {state}"),
        });

        let at_once = tokio::join!(
            ask(&srv, &olga, &body),
            ask(&srv, &olga, &body),
            ask(&srv, &olga, &body),
        );
        let (later, again) = ask(&srv, &olga, &body).await;

        let answers = [at_once.0, at_once.1, at_once.2];
        let first = answers.iter().filter(|(status, _)| *status == 202);
        assert_eq!(first.count(), 1, "{answers:?}");
        for (status, answer) in &answers {
            assert!([200, 202].contains(status), "{answer}");
            assert_eq!(answer["run_id"], again["run_id"], "{answer}");
            assert_eq!(answer["already_asked"] == true, *status == 200, "{answer}");
        }
        assert_eq!(later, 200, "{again}");
        assert_eq!(runs(&srv), before + 1, "{state}");
        let id = again["run_id"].as_str().unwrap();
        let trail = detail(&srv.base, &root, id).await["audit"].to_string();
        assert_eq!(trail.matches("requested_context").count(), 1, "{trail}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_names_one_request_of_one_user() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_scoped_token(&srv, "olga", "operator", &["staging", "prod"]).await;
    let olga = token_for_mcp(&srv, "olga").await;
    let id = registered(&srv, &olga).await;
    let body = json!({
        "registry_id": id, "env": "staging", "request_key": "k-1",
    });
    let (_, first) = ask(&srv, &olga, &body).await;

    let with = |name: &str, value: Value| {
        let mut other = body.clone();
        other[name] = value;
        other
    };
    for other in [
        with("env", json!("prod")),
        with("target", json!("orders")),
        with("vars", json!({"a": "b"})),
        with("registry_id", json!(probe_only(&srv, &root).await)),
    ] {
        let (status, said) = ask(&srv, &olga, &other).await;
        assert_eq!(status, 409, "{other}: {said}");
        let said = said["error"].as_str().unwrap();
        assert!(said.contains("request_key"), "{said}");
        // A caller that lost the first answer still finds the run.
        for word in [first["run_id"].as_str().unwrap(), "pending_approval"] {
            assert!(said.contains(word), "{said}");
        }
    }
    let (status, theirs) = ask(&srv, &root, &body).await;
    assert_eq!(status, 202, "{theirs}");
    assert_ne!(theirs["run_id"], first["run_id"]);

    // The plan is the one that was asked for, so an old preview is no
    // reason to refuse, and the state is the one of now.
    let run_id = first["run_id"].as_str().unwrap();
    assert_eq!(approve(&srv.base, &root, run_id).await.0, 200);
    let old = with("execution_hash", json!("of another day"));
    let (status, again) = ask(&srv, &olga, &old).await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["run_id"], run_id);
    assert_ne!(again["state"], "pending_approval", "{again}");

    let (status, longest) = ask(&srv, &olga, &with("request_key", json!("k".repeat(128)))).await;
    assert_eq!(status, 202, "{longest}");
    for key in [String::new(), "  ".into(), "k".repeat(129)] {
        let (status, said) = ask(&srv, &olga, &with("request_key", json!(key))).await;
        assert_eq!(status, 400, "{said}");
    }
}

/// The run is of an environment the user no longer has: a read of it is a
/// 404, so the refusal of its key does not name it either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_names_no_run_outside_the_environments_of_now() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_scoped_token(&srv, "olga", "operator", &["staging", "prod"]).await;
    let olga = token_for_mcp(&srv, "olga").await;
    let id = probe_only(&srv, &root).await;
    let body = |env: &str| json!({"registry_id": id, "env": env, "request_key": "k-1"});
    let (_, first) = ask(&srv, &olga, &body("prod")).await;
    let run_id = first["run_id"].as_str().unwrap();
    exec_write(&srv, |writer| {
        writer
            .set_user_env_scopes("u-olga", &["staging".to_string()])
            .map_err(|e| e.to_string())
    })
    .await;

    let (status, said) = ask(&srv, &olga, &body("staging")).await;

    assert_eq!(status, 409, "{said}");
    assert!(!said.to_string().contains(run_id), "{said}");
}

/// What a person read is the plan, where it goes and what it aims at. The
/// hash of a dry run is good for all of that and for nothing else, also for
/// a run of probes that starts with no approval.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hash_of_a_dry_run_is_good_for_its_environment_and_target_only() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_scoped_token(&srv, "olga", "operator", &[]).await;
    let olga = token_for_mcp(&srv, "olga").await;
    let fault = registered(&srv, &olga).await;
    for id in [fault.clone(), probe_only(&srv, &root).await] {
        let run = |env: Option<&str>, target: Option<&str>| {
            let mut asked = json!({"registry_id": id, "target": target});
            if let Some(env) = env {
                asked["env"] = json!(env);
            }
            asked
        };
        let own = run(Some("staging"), None);
        let mut hashes = Vec::new();
        for look in [own.clone(), run(None, None)] {
            let (_, seen) = post_auth(&srv.base, "/api/runs/dry-run", &olga, look).await;
            hashes.push(seen["execution_hash"].clone());
        }
        let before = runs(&srv);

        for (hash, mut other) in [
            (&hashes[0], run(Some("prod"), None)),
            (&hashes[0], run(Some("staging"), Some("orders"))),
            // The dry run named no environment, so it was one for dev.
            (&hashes[1], own.clone()),
        ] {
            other["execution_hash"] = hash.clone();
            let (status, said) = ask(&srv, &olga, &other).await;
            if other["env"] == "prod" && said["refusals"][0]["rule"] == "agent.environment" {
                // The plan of the fault itself is for staging.
                assert_eq!((status, &id), (422, &fault), "{other}: {said}");
                continue;
            }
            assert_eq!(status, 409, "{other}: {said}");
            let said = said["error"].as_str().unwrap();
            assert!(said.contains("environment and the target"), "{said}");
        }
        assert_eq!(runs(&srv), before, "nothing was asked for");
        let mut same = own;
        same["execution_hash"] = hashes[0].clone();
        assert_eq!(ask(&srv, &olga, &same).await.0, 202);
    }
}

/// The agent of the admin root asks. No other way in makes root another
/// person: not a second token, not the web session, not the token for MCP
/// sent as a cookie. Another admin approves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_one_who_asked_approves_with_no_sign_in_of_theirs() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    let ada = add_scoped_token(&srv, "ada", "admin", &[]).await;
    let (second, _) = add_token(&srv, "u-root", "root-second").await;
    let agent = token_for_mcp(&srv, "root").await;
    let id = registered(&srv, &agent).await;
    let (_, asked) = ask(&srv, &agent, &json!({"registry_id": id, "env": "staging"})).await;
    let run = asked["run_id"].as_str().unwrap();
    let shown = shown_with(&srv.base, &root, run, json!({})).await;
    let client = reqwest::Client::new();
    let signed_in = client
        .post(format!("{}/api/auth/login", srv.base))
        .json(&json!({"username": "root", "password": "root-password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(signed_in.status().as_u16(), 200);
    let cookie = signed_in.headers()["set-cookie"].to_str().unwrap();
    let session = cookie.split(';').next().unwrap().to_string();

    for (what, header, value, expected) in [
        (
            "a second token",
            "authorization",
            format!("Bearer {second}"),
            403,
        ),
        ("the web session", "cookie", session, 403),
        (
            "the token for MCP",
            "authorization",
            format!("Bearer {agent}"),
            401,
        ),
        (
            "the same as a cookie",
            "cookie",
            format!("kro_session={agent}"),
            401,
        ),
        (
            "another admin",
            "authorization",
            format!("Bearer {ada}"),
            200,
        ),
    ] {
        let answer = client
            .post(format!("{}/api/runs/{run}/approve", srv.base))
            .header(header, value)
            .json(&shown)
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status().as_u16(), expected, "{what}");
    }
}

/// A run outside the environments of the user gives the answer of one that
/// is not there, and asking there names no run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_of_another_environment_reads_as_one_that_is_not_there() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_scoped_token(&srv, "olga", "operator", &["staging"]).await;
    let olga = token_for_mcp(&srv, "olga").await;
    let id = registered(&srv, &olga).await;
    let prod = json!({"registry_id": id, "env": "prod", "request_key": "k-1"});
    let (_, asked) = ask(&srv, &root, &prod).await;
    let hidden = asked["run_id"].as_str().unwrap().to_string();
    let invented = "0".repeat(hidden.len());

    let mut told = Vec::new();
    for run in [&hidden, &invented] {
        let (status, body) = get_auth(&srv.base, &format!("/api/runs/{run}"), &olga).await;
        told.push((status, body.to_string().replace(run.as_str(), "ID")));
    }
    assert_eq!(told[0], told[1]);
    assert_eq!(told[0].0, 404);

    let (status, said) = ask(&srv, &olga, &prod).await;
    assert_eq!(status, 403, "{said}");
    assert!(!said.to_string().contains(&hidden), "{said}");
}

/// No spelling of a path, no other method and no header that rewrites one
/// opens a route that is closed to a token for MCP, also of an admin.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_route_stays_closed_however_its_path_is_written() {
    let srv = spawn_server().await;
    let root = add_scoped_token(&srv, "root", "admin", &[]).await;
    add_scoped_token(&srv, "olga", "operator", &[]).await;
    let (olga, agent) = (
        token_for_mcp(&srv, "olga").await,
        token_for_mcp(&srv, "root").await,
    );
    let id = registered(&srv, &olga).await;
    let (_, asked) = ask(&srv, &olga, &json!({"registry_id": id, "env": "staging"})).await;
    let run = asked["run_id"].as_str().unwrap();
    let shown = shown_with(&srv.base, &root, run, json!({})).await;
    let client = reqwest::Client::new();

    for (method, path) in [
        ("POST", format!("/api/runs/{run}/approve/")),
        ("POST", format!("/api/runs/{run}/%61pprove")),
        ("POST", format!("/api/runs/{run}/APPROVE")),
        ("POST", format!("/api//runs/{run}/approve")),
        ("POST", format!("/api/runs/{run}%2Fapprove")),
        (
            "POST",
            format!("/api/runs/{run}/approve?x=/api/runs/dry-run"),
        ),
        ("POST", format!("/api/runs/dry-run/%2e%2e/{run}/approve")),
        ("PUT", format!("/api/runs/{run}/approve")),
        ("POST", format!("/api/runs/{run}")),
        ("DELETE", format!("/api/runs/{run}")),
        ("PATCH", "/api/runs".to_string()),
        ("GET", "/api/runs".to_string()),
        ("HEAD", "/api/runs".to_string()),
        ("GET", "/api/runs/".to_string()),
        ("GET", format!("/api/runs/{run}/audit/verify")),
        ("GET", format!("/api/runs/{run}/impact")),
        ("POST", "/api/runs/dry-run/".to_string()),
        ("POST", "/API/runs".to_string()),
    ] {
        let answer = client
            .request(method.parse().unwrap(), format!("{}{path}", srv.base))
            .bearer_auth(&agent)
            .header("x-http-method-override", "GET")
            .header("x-original-url", "/api/runs/dry-run")
            .json(&shown)
            .send()
            .await
            .unwrap();
        let status = answer.status().as_u16();
        let closed = [401, 403, 404, 405].contains(&status);
        assert!(closed, "{method} {path}: {status}");
    }
    let after = detail(&srv.base, &olga, run).await;
    assert_eq!(after["run"]["state"], "pending_approval", "{after}");
}

async fn probe_only(srv: &TestServer, token: &str) -> String {
    let body = json!({"toon": crate::runs::PROBE_ONLY_TOON});
    let (_, body) = post_auth(&srv.base, "/api/runs/validate", token, body).await;
    body["registry_id"].as_str().unwrap().to_string()
}

async fn post_auth_owned(base: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
    post_auth(base, path, token, body).await
}
