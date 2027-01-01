//! The drafts of experiments over the API: a candidate becomes a draft that
//! only those who see its environment find, that runs only as any run does,
//! and that starts and decides nothing.

use std::collections::HashMap;

use serde_json::{json, Value};
use tumult_core::types::{Activity, ActivityType, Experiment, ExperimentTarget, Provider};
use tumult_lake::{RegisteredDefinition, Store, MAX_DRAFTS};

use crate::common::*;
use crate::one_approver::{approve, detail, people, register, People};

const HANG: &str = "tumult-db-redis::simulate-hang";

fn step(plugin: &str, function: &str, arguments: HashMap<String, Value>) -> Activity {
    Activity {
        name: function.into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: plugin.into(),
            function: function.into(),
            arguments,
            timeout_s: None,
        },
        ..Default::default()
    }
}

/// A definition with a step aimed at the Redis server `cache` of
/// `environment`.
pub(crate) fn redis(environment: &str) -> String {
    let arguments = HashMap::from([
        ("redis_host".to_string(), json!("cache")),
        ("redis_port".to_string(), json!(6379)),
    ]);
    let container = HashMap::from([("container_id".to_string(), json!("cache"))]);
    let experiment = Experiment {
        title: format!("cache drill of {environment}"),
        target: Some(ExperimentTarget {
            system: "cache".into(),
            technology: Some("redis".into()),
            environment: Some(environment.into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        method: vec![
            step("tumult-db-redis", "simulate-hang", arguments),
            step("tumult-containers", "pause-container", container),
        ],
        ..Default::default()
    };
    tumult_authoring::encode_experiment(&experiment).unwrap()
}

/// The server with a definition in staging and one in prod.
async fn lab() -> People {
    let p = people(spawn_server().await).await;
    for environment in ["staging", "prod"] {
        let toon = redis(environment);
        let hash = tumult_lake::definition_hash(&toon);
        let definition = RegisteredDefinition {
            id: tumult_lake::definition_id(&hash),
            name: format!("cache drill of {environment}"),
            definition_toon: toon,
            content_hash: hash,
            registered_at_ns: 1,
            registered_by: None,
        };
        exec_write(&p.srv, move |writer| {
            writer
                .register_definition(&definition)
                .map_err(|e| e.to_string())
        })
        .await;
    }
    p
}

/// The id of the candidate that hangs the cache of `environment`.
async fn hang(p: &People, token: &str, environment: &str) -> String {
    candidate_of(p, token, environment, HANG).await
}

/// The id of the candidate `function` on the cache of `environment`.
async fn candidate_of(p: &People, token: &str, environment: &str, function: &str) -> String {
    let path = format!("/api/candidates?env={environment}&limit=50");
    let (status, found) = get_auth(&p.srv.base, &path, token).await;
    assert_eq!(status, 200, "{found}");
    let candidates = found["candidates"].as_array().unwrap();
    let found_one = candidates.iter().find(|c| c["function"] == function);
    found_one.unwrap_or_else(|| panic!("{found}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn draft(p: &People, token: &str, candidate: &str, values: Value) -> (u16, Value) {
    let body = json!({ "candidate": candidate, "values": values });
    post_auth(&p.srv.base, "/api/drafts", token, body).await
}

/// How many rows the lake has of what a run or a decision writes.
fn rows_of_runs(p: &People) -> Vec<Value> {
    let sql = "SELECT (SELECT count(*) FROM runs) AS runs, \
               (SELECT count(*) FROM run_audit) AS audit, \
               (SELECT count(*) FROM approval_requests) AS requests, \
               (SELECT count(*) FROM approval_decisions) AS decisions";
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    reader.query_json_rows(sql).unwrap()
}

#[tokio::test]
async fn a_candidate_becomes_a_draft_with_its_reasons_and_starts_nothing() {
    let p = lab().await;
    let before = rows_of_runs(&p);
    let candidate = hang(&p, &p.olga, "staging").await;
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

    let (status, made) = draft(&p, &p.olga, &candidate, json!({"duration": "20"})).await;

    let logs = capture.snapshot();
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["valid"], true, "{made}");
    assert_eq!(made["made"], true);
    assert_eq!(made["version"], 1);
    assert_eq!(made["environment"], "staging");
    assert_eq!(made["target"], "cache");
    assert_eq!(made["drafted_by"], "olga");
    assert_eq!(made["client"], Value::Null, "no agent asked");
    assert_eq!(
        (&made["tier"], &made["bound"]),
        (&json!("T3"), &json!(false))
    );
    let toon = made["definition_toon"].as_str().unwrap();
    assert!(toon.contains("duration: 20"), "{toon}");
    assert_eq!(made["content_hash"], tumult_lake::definition_hash(toon));
    assert_eq!(made["reasons"]["why"][0]["rule"], "never-tested");
    assert_eq!(made["reasons"].get("draft"), None, "the text is given once");
    let next = made["next"].to_string();
    assert!(next.contains("an admin approves"), "{next}");
    assert_eq!(rows_of_runs(&p), before, "nothing was started or decided");
    let line = &logs.named("api.draft.kept")[0];
    assert_eq!(line["enduser.name"], "olga", "{}", logs.raw);
    assert_eq!(line["tumult.draft.id"], made["id"]);

    // Asked twice it is one draft, and the page of it says the same.
    let (status, again) = draft(&p, &p.olga, &candidate, json!({"duration": "20"})).await;
    assert_eq!((status, &again["made"]), (200, &json!(false)), "{again}");
    assert_eq!(again["versions"].as_array().unwrap().len(), 1);
    let path = format!("/api/drafts/{}", made["id"].as_str().unwrap());
    let (status, read) = get_auth(&p.srv.base, &path, &p.anna).await;
    assert_eq!(status, 200, "{read}");
    for key in ["definition_toon", "content_hash", "reasons", "drafted_by"] {
        assert_eq!(read[key], made[key], "{key}");
    }
}

/// How many drafts the lake keeps.
fn kept_drafts(p: &People) -> Vec<Value> {
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    let sql = "SELECT count(*) AS drafts FROM experiment_drafts";
    reader.query_json_rows(sql).unwrap()
}

/// A person looks at a suggested test before they make anything of it. A
/// viewer, who may make no draft, reads the same.
#[tokio::test]
async fn a_look_at_a_candidate_shows_all_of_its_draft_and_keeps_none() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let vera = add_scoped_token(&p.srv, "vera", "viewer", &[]).await;
    let path = format!("/api/candidates/{candidate}");

    let (status, seen) = get_auth(base, &path, &vera).await;
    let (_, by_olga) = get_auth(base, &path, &p.olga).await;

    assert_eq!(status, 200, "{seen}");
    assert_eq!(seen, by_olga);
    assert_eq!(seen["drafts"], json!([]));
    assert_eq!(kept_drafts(&p), [json!({"drafts": 0})]);
    assert_eq!(
        seen["reasons"]["summary"]["does"],
        "Freeze cache for 5 seconds"
    );
    let (status, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    assert_eq!(status, 201, "{made}");
    for same in [
        "name",
        "environment",
        "target",
        "definition_toon",
        "candidate",
        "reasons",
        "tier",
        "bound",
        "next",
    ] {
        assert!(!made[same].is_null(), "{same}: {made}");
        assert_eq!(seen[same], made[same], "{same}");
    }
    // The next look leads to what was made of it.
    let (_, seen) = get_auth(base, &path, &vera).await;
    assert_eq!(seen["drafts"][0]["id"], made["id"], "{seen}");
}

#[tokio::test]
async fn a_candidate_of_another_environment_is_not_there_to_look_at() {
    let p = lab().await;
    let base = &p.srv.base;
    let pia = add_scoped_token(&p.srv, "pia", "operator", &["prod"]).await;
    let candidate = hang(&p, &p.olga, "staging").await;

    let path = format!("/api/candidates/{candidate}");
    let (status, body) = get_auth(base, &path, &pia).await;
    assert_eq!(status, 404, "{body}");
    let (status, _) = get_auth(base, "/api/candidates/cand-none", &p.olga).await;
    assert_eq!(status, 404);
    for (chars, status) in [(100, 404), (101, 400)] {
        let long = format!("/api/candidates/{}", "x".repeat(chars));
        assert_eq!(get_auth(base, &long, &p.olga).await.0, status, "{chars}");
    }
    let ask = json!({"candidate": candidate, "env": "prod", "target": "cache"});
    let (status, body) = post_auth(base, "/api/runs/dry-run", &pia, ask).await;
    assert_eq!(status, 404, "{body}");
}

/// The dry run of a candidate is that of its draft, so a person who saw it
/// can ask for the run by its hash.
#[tokio::test]
async fn a_dry_run_of_a_candidate_is_the_one_of_its_draft() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let look =
        |env: &str, target: &str| json!({"candidate": candidate, "env": env, "target": target});

    let ask = look("staging", "cache");
    let (status, looked) = post_auth(base, "/api/runs/dry-run", &p.olga, ask).await;

    assert_eq!((status, &looked["valid"]), (200, &json!(true)), "{looked}");
    assert_eq!(kept_drafts(&p), [json!({"drafts": 0})]);
    let (_, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    let mut ask = json!({
        "registry_id": made["registry_id"], "env": "staging", "target": "cache",
    });
    let (_, dry) = post_auth(base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    assert_eq!(looked, dry);
    ask["execution_hash"] = looked["execution_hash"].clone();
    let (status, run) = post_auth(base, "/api/runs", &p.olga, ask).await;
    assert_eq!(status, 202, "{run}");

    // It holds where the candidate is, and on its target only.
    for ask in [look("prod", "cache"), look("staging", "other")] {
        let (status, body) = post_auth(base, "/api/runs/dry-run", &p.olga, ask).await;
        assert_eq!(status, 422, "{body}");
    }
    for ask in [
        json!({"env": "staging"}),
        json!({"env": "staging", "candidate": candidate, "registry_id": made["registry_id"]}),
    ] {
        let (status, body) = post_auth(base, "/api/runs/dry-run", &p.olga, ask).await;
        assert_eq!(status, 400, "{body}");
        assert!(body.to_string().contains("candidate"), "{body}");
    }
}

#[tokio::test]
async fn a_changed_draft_is_a_new_version_and_an_approval_does_not_carry_over() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, first) = draft(&p, &p.olga, &candidate, json!({"duration": "4"})).await;
    let ask = |made: &Value| json!({"registry_id": made["registry_id"], "env": "staging", "target": "cache"});
    let (status, asked) = post_auth(base, "/api/runs", &p.olga, ask(&first)).await;
    assert_eq!(status, 202, "{asked}");
    assert_eq!(
        (&asked["tier"], &asked["state"]),
        (&json!("T3"), &json!("pending_approval"))
    );
    let run = asked["run_id"].as_str().unwrap();
    assert_eq!(approve(base, &p.olga, run).await.0, 403, "an operator");
    assert_eq!(approve(base, &p.root, run).await.0, 200);

    let (status, second) = draft(&p, &p.olga, &candidate, json!({"duration": "6"})).await;

    assert_eq!((status, &second["version"]), (201, &json!(2)), "{second}");
    assert_eq!(second["id"], first["id"]);
    assert_ne!(second["content_hash"], first["content_hash"]);
    assert_eq!(second["versions"].as_array().unwrap().len(), 2);
    let (_, asked) = post_auth(base, "/api/runs", &p.olga, ask(&second)).await;
    assert_eq!(asked["state"], "pending_approval", "{asked}");
    let waits = detail(base, &p.olga, asked["run_id"].as_str().unwrap()).await;
    assert_eq!(waits["approval"]["decisions"], json!([]), "{waits}");
}

/// Tumult reads a draft by its id and a run by its text, so an equal title
/// joins nothing.
#[tokio::test]
async fn two_drafts_with_one_title_stay_two_and_a_run_of_one_is_none_of_the_other() {
    let p = lab().await;
    let base = &p.srv.base;
    let mut made = Vec::new();
    for environment in ["staging", "prod"] {
        let candidate = hang(&p, &p.olga, environment).await;
        made.push(draft(&p, &p.olga, &candidate, json!({})).await.1);
    }
    let [staging, prod] = made.as_slice() else {
        panic!("{made:?}");
    };

    assert_eq!(staging["name"], "Freeze cache for 5 seconds");
    assert_eq!(staging["name"], prod["name"]);
    assert_ne!(staging["id"], prod["id"]);
    assert_ne!(staging["registry_id"], prod["registry_id"]);
    let ask = json!({"registry_id": staging["registry_id"], "env": "staging", "target": "cache"});
    let (status, run) = post_auth(base, "/api/runs", &p.olga, ask).await;
    assert_eq!(status, 202, "{run}");
    let runs_of = |draft: &Value| format!("/api/drafts/{}", draft["id"].as_str().unwrap());
    let (_, of_staging) = get_auth(base, &runs_of(staging), &p.olga).await;
    let (_, of_prod) = get_auth(base, &runs_of(prod), &p.olga).await;
    assert_eq!(of_staging["came_of_it"]["runs"][0]["run_id"], run["run_id"]);
    assert_eq!(of_prod["came_of_it"]["runs"], json!([]));
}

/// A draft that an older Tumult made is not written again: its runs and its
/// approvals are of that text.
#[tokio::test]
async fn an_older_draft_keeps_its_title_and_the_next_version_has_the_plain_one() {
    const OLD: &str = "simulate-hang on cache: back within 15 s";
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, first) = draft(&p, &p.olga, &candidate, json!({"duration": "6"})).await;
    let toon = first["definition_toon"].as_str().unwrap();
    let title = format!("title: {}", first["name"].as_str().unwrap());
    assert!(
        toon.starts_with("version: v1\n") && toon.contains(&title),
        "{toon}"
    );
    let old = toon.replace(&title, &format!("title: \"{OLD}\""));
    let id = first["id"].as_str().unwrap().to_string();
    let hash = tumult_lake::definition_hash(&old);
    let definition = RegisteredDefinition {
        id: tumult_lake::draft_definition_id(&hash),
        name: OLD.into(),
        definition_toon: old,
        content_hash: hash,
        registered_at_ns: now_ns(),
        registered_by: Some("olga".into()),
    };
    let mut reasons = first["reasons"].clone();
    reasons.as_object_mut().unwrap().remove("summary");
    let kept = tumult_lake::NewDraft {
        id: id.clone(),
        kind: "experiment".into(),
        environment: "staging".into(),
        candidate: candidate.clone(),
        drafted_by: "olga".into(),
        drafted_by_id: "olga".into(),
        client: None,
        reasons_json: reasons.to_string(),
    };
    exec_write(&p.srv, move |writer| {
        let kept = writer.keep_draft(&kept, &definition);
        kept.map(|_| ()).map_err(|e| e.to_string())
    })
    .await;

    let (status, now) = draft(&p, &p.olga, &candidate, json!({})).await;

    assert_eq!((status, &now["version"]), (201, &json!(3)), "{now}");
    assert_eq!(now["id"], json!(id));
    assert_eq!(now["name"], "Freeze cache for 5 seconds");
    let path = format!("/api/drafts/{id}?version=2");
    let (_, before) = get_auth(base, &path, &p.olga).await;
    assert_eq!(before["name"], OLD, "{before}");
}

#[tokio::test]
async fn a_draft_is_seen_only_by_those_who_see_its_environment() {
    let p = lab().await;
    let base = &p.srv.base;
    let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;
    let pia = add_scoped_token(&p.srv, "pia", "operator", &["prod"]).await;
    let (_, all) = get_auth(base, "/api/candidates?limit=50", &sam).await;
    assert_eq!(all["targets"], 1, "{all}");
    assert!(!all.to_string().contains("prod"), "{all}");
    let (status, _) = get_auth(base, "/api/candidates?env=prod", &sam).await;
    assert_eq!(status, 403);

    // A user with environments keeps a draft for one of them.
    let candidate = hang(&p, &sam, "staging").await;
    let (status, made) = draft(&p, &sam, &candidate, json!({})).await;
    assert_eq!(status, 201, "{made}");
    assert!(
        made["next"].to_string().contains("An admin binds it"),
        "{made}"
    );
    let id = made["id"].as_str().unwrap();
    let registry_id = made["registry_id"].as_str().unwrap();

    let path = format!("/api/drafts/{id}");
    assert_eq!(get_auth(base, &path, &sam).await.0, 200);
    assert_eq!(
        get_auth(base, &path, &p.anna).await.0,
        200,
        "sees every one"
    );
    let hidden = get_auth(base, &path, &pia).await;
    let invented = get_auth(base, "/api/drafts/draft-0", &pia).await;
    assert_eq!(hidden, invented);
    assert_eq!(hidden.0, 404);

    // Nor does the registry, a dry run, a request or a schedule tell of it.
    let listed = |body: &Value| body["definitions"].to_string().contains(registry_id);
    let (_, of_sam) = get_auth(base, "/api/registry", &sam).await;
    let (_, of_pia) = get_auth(base, "/api/registry", &pia).await;
    assert!(listed(&of_sam) && !listed(&of_pia), "{of_pia}");
    let row = of_sam["definitions"].as_array().unwrap().iter();
    let row = row.clone().find(|row| row["id"] == registry_id).unwrap();
    assert_eq!(
        row["draft"],
        json!({"id": id, "version": 1, "environment": "staging"})
    );
    let unknown = |id: &str| {
        json!({"error": format!(
            "unknown registry id {id:?}. Check the text of the experiment once more: that gives it \
             a new id"
        )})
    };
    let (status, body) = get_auth(base, &format!("/api/registry/{registry_id}"), &pia).await;
    assert_eq!((status, body), (404, unknown(registry_id)));
    let ask = json!({
        "registry_id": registry_id, "env": "prod", "name": "nightly", "interval_s": 86_400,
    });
    for path in ["/api/runs/dry-run", "/api/runs", "/api/schedules"] {
        let (status, body) = post_auth(base, path, &pia, ask.clone()).await;
        assert_eq!((status, body), (404, unknown(registry_id)), "{path}");
    }
    // Nor does the id of a candidate, and nothing is kept there.
    let kept = || {
        let reader = Store::at(&p.srv.db_path).read_only().unwrap();
        let sql = "SELECT count(*) AS n FROM experiment_drafts";
        reader.query_json_rows(sql).unwrap()
    };
    let before = kept();
    let hidden = draft(&p, &pia, &candidate, json!({})).await;
    let invented = draft(&p, &pia, "cand-0", json!({})).await;
    assert_eq!(hidden, invented);
    assert_eq!((hidden.0, kept()), (404, before));

    // One who sees both runs it in its own environment only.
    for path in ["/api/runs/dry-run", "/api/runs", "/api/schedules"] {
        let (status, body) = post_auth(base, path, &p.olga, ask.clone()).await;
        assert_eq!(status, 422, "{path}: {body}");
        assert!(
            body["error"].as_str().unwrap().contains("staging"),
            "{body}"
        );
    }
}

/// The user with environments asks for the run once an admin bound it.
#[tokio::test]
async fn a_bound_draft_has_the_tier_of_its_shape() {
    let p = lab().await;
    let base = &p.srv.base;
    let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;
    let pause = "tumult-containers::pause-container";
    let candidate = candidate_of(&p, &sam, "staging", pause).await;
    let (_, made) = draft(&p, &sam, &candidate, json!({})).await;
    let ask = json!({
        "registry_id": made["registry_id"], "env": "staging", "target": "cache",
    });
    let (status, body) = post_auth(base, "/api/runs", &sam, ask.clone()).await;
    assert_eq!(status, 403, "{body}");

    let (_, seen) = post_auth(base, "/api/runs/dry-run", &p.root, ask.clone()).await;
    let bound = json!([{"sha256": seen["binding_hash"], "env": "staging", "target": "cache"}]);
    let file = p.srv.db_path.with_extension("execution-bindings.json");
    std::fs::write(file, bound.to_string()).unwrap();

    let path = format!("/api/drafts/{}", made["id"].as_str().unwrap());
    let (_, read) = get_auth(base, &path, &sam).await;
    assert_eq!(read["bound"], true, "{read}");
    assert_eq!(read["tier"], made["reasons"]["tier"]["bound"], "{read}");
    // The undo in its method is a second kind of action, and the classifier
    // does not tell an undo from a fault: an admin approves the run.
    assert_eq!(read["tier"], "T3", "{read}");
    let (status, body) = post_auth(base, "/api/runs", &sam, ask).await;
    assert_eq!((status, &body["tier"]), (202, &read["tier"]), "{body}");
}

#[tokio::test]
async fn only_a_candidate_and_its_values_come_from_the_caller() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    for extra in ["toon", "path", "script", "url", "program", "environment"] {
        let mut body = json!({ "candidate": candidate });
        body[extra] = json!("x");
        let (status, body) = post_auth(base, "/api/drafts", &p.olga, body).await;
        assert_eq!(status, 422, "{extra}: {body}");
    }
    for (name, value) in [("redis_host", "db.prod"), ("duration", "3600"), ("x", "zz")] {
        let (status, body) = draft(&p, &p.olga, &candidate, json!({ name: value })).await;
        assert_eq!(status, 422, "{name}: {body}");
        assert!(
            body["error"].as_str().unwrap().contains("duration"),
            "{body}"
        );
        assert!(!body.to_string().contains(value), "{body}");
    }
    // A viewer reads what there is, and drafts nothing.
    let vera = add_scoped_token(&p.srv, "vera", "viewer", &[]).await;
    assert_eq!(get_auth(base, "/api/candidates", &vera).await.0, 200);
    assert_eq!(draft(&p, &vera, &candidate, json!({})).await.0, 403);
    for limit in ["0", "51"] {
        let path = format!("/api/candidates?limit={limit}");
        assert_eq!(get_auth(base, &path, &vera).await.0, 400, "{limit}");
    }
}

#[tokio::test]
async fn a_draft_of_an_agent_names_the_client_as_it_named_itself() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let ask = json!({"name": "agent of olga", "user_id": "u-olga", "kind": "mcp"});
    let (_, token) = post_auth(base, "/api/tokens", &p.root, ask).await;

    let answer = reqwest::Client::new()
        .post(format!("{base}/api/drafts"))
        .bearer_auth(token["token"].as_str().unwrap())
        .header("tumult-agent-client", "claude-code\u{202e}".as_bytes())
        .json(&json!({ "candidate": candidate }))
        .send()
        .await
        .unwrap();

    let made: Value = answer.json().await.unwrap();
    assert_eq!(made["drafted_by"], "olga", "{made}");
    assert_eq!(made["client"], "claude-code", "{made}");
}

#[tokio::test]
async fn a_user_who_made_the_most_drafts_of_a_day_is_told_so() {
    let p = lab().await;
    let candidate = hang(&p, &p.olga, "staging").await;
    exec_write(&p.srv, |writer| {
        let sql = format!(
            "INSERT INTO experiment_drafts SELECT 'draft-old', n, 'experiment', 'reg-x', 'dev', \
             'cand-x', 'olga', 'u-olga', NULL, '{{}}', epoch_ns(now()) \
             FROM generate_series(1, {MAX_DRAFTS}) AS t (n)"
        );
        writer.execute(&sql, []).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await;

    let (status, body) = draft(&p, &p.olga, &candidate, json!({})).await;

    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("24 hours"),
        "{body}"
    );
}

/// The text of a hidden draft, given as a file by one who does not see it: a
/// file of their own, as when there were no draft. The draft stays one.
#[tokio::test]
async fn one_who_does_not_see_a_draft_registers_its_text_as_their_own_file() {
    let p = lab().await;
    let base = &p.srv.base;
    let pia = add_scoped_token(&p.srv, "pia", "operator", &["prod"]).await;
    let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    let toon = made["definition_toon"].as_str().unwrap();
    let of_draft = format!("/api/registry/{}", made["registry_id"].as_str().unwrap());
    let seen_by_sam = get_auth(base, &of_draft, &sam).await;
    assert_eq!(seen_by_sam.0, 200);

    let validate = || post_auth(base, "/api/runs/validate", &pia, json!({ "toon": toon }));
    let (_, first) = validate().await;
    let (_, second) = validate().await;

    assert_eq!(
        (&first["registered"], &second["registered"]),
        (&json!(true), &json!(false))
    );
    let own = format!("/api/registry/{}", first["registry_id"].as_str().unwrap());
    let (status, file) = get_auth(base, &own, &pia).await;
    assert_eq!(
        (status, &file["definition"]["registered_by"]),
        (200, &json!("pia"))
    );
    let ask = |id: &Value| json!({"registry_id": id, "env": "prod", "target": "cache"});
    let (status, dry) =
        post_auth(base, "/api/runs/dry-run", &pia, ask(&first["registry_id"])).await;
    assert_eq!((status, &dry["valid"]), (200, &json!(true)), "{dry}");

    // The draft is as it was: hidden from pia, in staging only.
    let unknown = get_auth(base, &of_draft, &pia).await;
    assert_eq!(unknown.0, 404, "{unknown:?}");
    assert_eq!(get_auth(base, &of_draft, &sam).await, seen_by_sam);
    let elsewhere = post_auth(
        base,
        "/api/runs/dry-run",
        &p.olga,
        ask(&made["registry_id"]),
    )
    .await;
    assert_eq!(elsewhere.0, 422, "{elsewhere:?}");
}

/// The same for a `GameDay` whose step has the text of a hidden draft.
#[tokio::test]
async fn a_gameday_of_one_who_does_not_see_a_draft_leaves_it_a_draft() {
    let p = lab().await;
    let base = &p.srv.base;
    let pia = add_scoped_token(&p.srv, "pia", "operator", &["prod"]).await;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    let day = "title: day\nexperiments[1]:\n  - path: \"a.toon\"\n    compliance_maps[0]:\n\
               scoring:\n  pass_threshold: 0.75\n  mttr_target_s: 30\n  recovery_required: true\n";
    let body = json!({ "toon": day, "experiments": { "a.toon": made["definition_toon"] } });

    let (status, valid) = post_auth(base, "/api/gamedays/validate", &pia, body).await;

    assert_eq!(status, 200, "{valid}");
    let of_draft = format!("/api/registry/{}", made["registry_id"].as_str().unwrap());
    assert_eq!(get_auth(base, &of_draft, &pia).await.0, 404);
    let step = valid["experiments"][0]["registry_id"].as_str().unwrap();
    let (_, step) = get_auth(base, &format!("/api/registry/{step}"), &pia).await;
    assert_eq!(step["definition"]["registered_by"], "pia", "{step}");
}

/// The declared topology names no environment, so the Star Map hides it from
/// a user with environments. The generator does too, also in the draft that a
/// user who sees everything makes for one of these environments.
#[tokio::test]
async fn a_declared_service_that_the_map_hides_is_named_nowhere() {
    let p = lab().await;
    let base = &p.srv.base;
    let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;
    let declared = "[[service]]\nname = \"cache\"\n\n[[service]]\n\
                    name = \"ledger-of-prod\"\ndepends_on = [\"cache\"]\n";
    let answer = reqwest::Client::new()
        .post(format!("{base}/api/topology"))
        .bearer_auth(&p.root)
        .header("content-type", "application/toml")
        .body(declared)
        .send()
        .await
        .unwrap();
    assert!(answer.status().is_success());
    let named = |body: &Value| body.to_string().contains("ledger-of-prod");
    let (_, map) = get_auth(base, "/api/starmap", &sam).await;
    assert!(!named(&map), "the rule of the map: {map}");
    let (_, all) = get_auth(base, "/api/candidates?limit=50", &p.olga).await;
    assert!(named(&all), "one who sees everything reads it: {all}");

    let of_olga = draft(&p, &p.olga, &hang(&p, &p.olga, "staging").await, json!({}))
        .await
        .1;
    let of_sam = draft(&p, &sam, &hang(&p, &sam, "staging").await, json!({}))
        .await
        .1;
    assert!(!named(&of_sam), "{of_sam}");
    let mut paths = vec![
        "/api/candidates?limit=50".to_string(),
        "/api/backlog".to_string(),
    ];
    for made in [of_olga, of_sam] {
        paths.push(format!("/api/drafts/{}", made["id"].as_str().unwrap()));
    }
    for path in paths {
        let (status, body) = get_auth(base, &path, &sam).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert!(!named(&body), "{path}: {body}");
    }
}

/// The text of `made`, its version and its id in the registry.
fn what_runs(made: &Value) -> [&Value; 3] {
    [
        &made["version"],
        &made["registry_id"],
        &made["definition_toon"],
    ]
}

#[tokio::test]
async fn a_draft_is_the_version_that_was_asked_for_last() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let mut answers = Vec::new();
    for (duration, version) in [("4", 1), ("20", 2), ("4", 1), ("4", 1), ("20", 2), ("4", 1)] {
        let (_, made) = draft(&p, &p.olga, &candidate, json!({ "duration": duration })).await;
        assert_eq!(made["version"], version, "{made}");
        let toon = made["definition_toon"].as_str().unwrap();
        assert!(toon.contains(&format!("duration: {duration}\n")), "{toon}");
        let path = format!("/api/drafts/{}", made["id"].as_str().unwrap());
        let (_, read) = get_auth(base, &path, &p.olga).await;
        assert_eq!(what_runs(&read), what_runs(&made), "asked for {duration}");
        let (_, backlog) = get_auth(base, "/api/backlog", &p.olga).await;
        assert_eq!(backlog["drafts"][0]["version"], version, "{backlog}");
        answers.push(made);
    }
    assert_eq!(answers[5]["versions"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_draft_is_read_by_the_number_of_its_version() {
    let p = lab().await;
    let base = &p.srv.base;
    let pia = add_scoped_token(&p.srv, "pia", "operator", &["prod"]).await;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, first) = draft(&p, &p.olga, &candidate, json!({ "duration": "4" })).await;
    let (_, second) = draft(&p, &p.olga, &candidate, json!({ "duration": "6" })).await;
    let id = first["id"].as_str().unwrap();
    for made in [&first, &second] {
        let path = format!("/api/drafts/{id}?version={}", made["version"]);
        let (status, read) = get_auth(base, &path, &p.olga).await;
        assert_eq!((status, what_runs(&read)), (200, what_runs(made)));
        assert_eq!(read["newest_version"], 2, "{read}");
    }
    for unknown in ["0", "3"] {
        let path = format!("/api/drafts/{id}?version={unknown}");
        let (status, body) = get_auth(base, &path, &p.olga).await;
        assert_eq!(status, 404, "{body}");
        assert!(
            body["error"].as_str().unwrap().contains("version"),
            "{body}"
        );
        let hidden = get_auth(base, &path, &pia).await;
        let invented = get_auth(base, "/api/drafts/draft-0?version=1", &pia).await;
        assert_eq!(hidden, invented);
    }
}

#[tokio::test]
async fn drafts_and_gamedays_take_no_place_of_a_file_in_the_registry() {
    let p = lab().await;
    let base = &p.srv.base;
    let sam = add_scoped_token(&p.srv, "sam", "operator", &["staging"]).await;
    draft(&p, &sam, &hang(&p, &sam, "staging").await, json!({})).await;
    exec_write(&p.srv, |writer| {
        for statement in [
            "INSERT INTO run_registry (id, name, definition_toon, content_hash, \
             registered_at_ns, registered_by, kind) \
             SELECT concat('reg-', kind, n), 'x', 'title: x', concat(kind, n), \
             9000000000000000000 + n, 'x', kind \
             FROM generate_series(1, 600) AS t (n), (VALUES ('draft'), ('gameday')) AS k (kind)",
            "INSERT INTO experiment_drafts SELECT concat('draft-', n), 1, 'experiment', \
             concat('reg-draft', n), 'prod', 'c', 'x', 'u-x', NULL, '{}', n \
             FROM generate_series(1, 600) AS t (n)",
        ] {
            writer.execute(statement, []).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
    for (who, drafts) in [(&sam, 1), (&p.olga, 500)] {
        let (_, body) = get_auth(base, "/api/registry", who).await;
        let rows = body["definitions"].as_array().unwrap();
        let of_drafts = rows.iter().filter(|row| !row["draft"].is_null()).count();
        assert_eq!((rows.len() - of_drafts, of_drafts), (2, drafts));
        let newest_first = rows.is_sorted_by_key(|r| -r["registered_at_ns"].as_i64().unwrap());
        assert!(newest_first);
    }
}

/// The text of a draft for staging, which someone also gave as a file and ran
/// in prod and in staging. The run in prod says nothing of staging, and one
/// who does not see prod learns nothing of it.
#[tokio::test]
async fn only_a_run_in_the_environment_of_a_draft_decides_what_came_of_it() {
    let p = lab().await;
    let base = &p.srv.base;
    let sam = add_scoped_token(&p.srv, "sam", "viewer", &["staging"]).await;
    let (_, made) = draft(&p, &p.olga, &hang(&p, &p.olga, "staging").await, json!({})).await;
    let file = register(base, &p.olga, made["definition_toon"].as_str().unwrap()).await;
    let page = format!("/api/drafts/{}", made["id"].as_str().unwrap());
    let mut ran = Vec::new();
    for (env, state, evidence, runs, says) in [
        (
            "prod",
            "deviated",
            "exp-prod",
            0,
            "No run was asked for yet",
        ),
        ("staging", "passed", "exp-staging", 1, "Tested: it held"),
        ("prod", "deviated", "exp-prod-2", 1, "Tested: it held"),
    ] {
        let ask = json!({ "registry_id": file, "env": env, "target": "cache" });
        let (status, run) = post_auth(base, "/api/runs", &p.olga, ask).await;
        assert_eq!(status, 202, "{run}");
        let run = run["run_id"].as_str().unwrap().to_string();
        end_run(&p, &run, state, evidence).await;
        ran.push((env, run));
        for who in [&p.olga, &sam] {
            let (_, backlog) = get_auth(base, "/api/backlog", who).await;
            let (_, page) = get_auth(base, &page, who).await;
            for came in [&backlog["drafts"][0]["came_of_it"], &page["came_of_it"]] {
                assert_eq!(came["runs"].as_array().unwrap().len(), runs, "{came}");
                assert_eq!(came["retest"], Value::Null, "{came}");
                let said = came["says"].as_str().unwrap();
                assert!(said.starts_with(says), "{env}: {said}");
            }
            let (_, all) = get_auth(base, "/api/candidates?env=staging&limit=50", who).await;
            let told = format!("{backlog}{page}{all}");
            for (_, hidden) in ran.iter().filter(|(env, _)| *env == "prod") {
                assert!(!told.contains(hidden), "{told}");
            }
        }
    }
}

/// Olga and Otto have a draft each with one text: a run is of the draft of
/// the one who asked for it.
#[tokio::test]
async fn a_run_names_the_draft_of_the_one_who_asked() {
    let p = lab().await;
    let base = &p.srv.base;
    let otto = add_scoped_token(&p.srv, "otto", "operator", &[]).await;
    let nora = add_scoped_token(&p.srv, "nora", "operator", &[]).await;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, of_olga) = draft(&p, &p.olga, &candidate, json!({ "duration": "7" })).await;
    draft(&p, &otto, &candidate, json!({ "duration": "5" })).await;
    let (_, of_otto) = draft(&p, &otto, &candidate, json!({ "duration": "7" })).await;
    let ask = json!({
        "registry_id": of_otto["registry_id"], "env": "staging", "target": "cache",
    });
    let run = async |who: &str, evidence: &str| {
        let (status, run) = post_auth(base, "/api/runs", who, ask.clone()).await;
        assert_eq!(status, 202, "{run}");
        let run = run["run_id"].as_str().unwrap().to_string();
        end_run(&p, &run, "passed", evidence).await;
        detail(base, &p.root, &run).await["run"]["draft"].clone()
    };
    let named = |of_it: &Value| json!({ "id": of_it["id"], "version": of_it["version"] });
    // The lake of the test server has the evidence of these two.
    for (who, evidence, of_it) in [
        (&otto, "exp-pass", &of_otto),
        (&p.olga, "exp-fail", &of_olga),
    ] {
        assert_eq!(run(who, evidence).await, named(of_it), "{evidence}");
        let path = format!("/api/experiments/{evidence}");
        let (_, seen) = get_auth(base, &path, &p.root).await;
        assert_eq!(seen["draft"], named(of_it), "{evidence}");
    }
    // One with no draft of that text: the oldest.
    assert_eq!(run(&nora, "exp-nora").await, named(&of_olga));
}

/// A draft that never ran is no test that a person planned.
#[tokio::test]
async fn a_draft_is_no_risk_and_no_candidate() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, risks) = get_auth(base, "/api/risks", &p.olga).await;
    let candidates = || async {
        let (_, mut found) = get_auth(base, "/api/candidates?limit=50", &p.olga).await;
        for candidate in found["candidates"].as_array_mut().unwrap() {
            // The one thing that changes: it names the drafts made of it.
            candidate.as_object_mut().unwrap().remove("drafts");
        }
        found
    };
    let before = candidates().await;
    draft(&p, &p.olga, &candidate, json!({})).await;

    let (_, after) = get_auth(base, "/api/risks", &p.olga).await;
    assert_eq!(after["summary"], risks["summary"]);
    assert_eq!(candidates().await, before);
}

/// End the run `run` as `state`, as the queue does, with evidence of the id
/// `evidence`.
async fn end_run(p: &People, run: &str, state: &'static str, evidence: &str) {
    let (run, evidence) = (run.to_string(), evidence.to_string());
    exec_write(&p.srv, move |writer| {
        writer
            .execute(
                "UPDATE runs SET state = ?, experiment_id = ?, ended_at_ns = queued_at_ns + 1 \
                 WHERE id = ?",
                [state, &evidence, &run],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await;
}

/// "Did we test this, and what came of it?" from each end of the chain.
#[tokio::test]
async fn a_candidate_its_draft_its_runs_and_the_retest_lead_to_each_other() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let token = p.olga.as_str();
    let backlog = |query: String| async move {
        let path = format!("/api/backlog?{query}");
        let (status, body) = get_auth(base, &path, token).await;
        assert_eq!(status, 200, "{body}");
        body
    };
    assert_eq!(backlog(String::new()).await["drafts"], json!([]));
    let (_, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    let id = made["id"].as_str().unwrap();
    let ask = |key: &str| {
        json!({
            "registry_id": made["registry_id"], "env": "staging", "target": "cache",
            "request_key": key,
        })
    };
    let row = backlog(format!("draft={id}")).await["drafts"][0].clone();
    assert_eq!(row["came_of_it"]["runs"], json!([]), "{row}");
    assert!(row["came_of_it"]["says"]
        .as_str()
        .unwrap()
        .contains("not tested"));

    let (_, first) = post_auth(base, "/api/runs", &p.olga, ask("k-1")).await;
    let first = first["run_id"].as_str().unwrap().to_string();
    end_run(&p, &first, "deviated", "exp-fail").await;
    let row = backlog(format!("candidate={candidate}")).await["drafts"][0].clone();
    assert_eq!(row["draft"], id, "{row}");
    let retest = &row["came_of_it"]["retest"];
    assert_eq!(
        (&retest["of_run"], &retest["state"]),
        (&json!(first), &json!("due"))
    );
    // The risk that rests on the run leads to the draft, and back.
    let risk = &row["came_of_it"]["risks"][0];
    assert_eq!(risk["rule"], "latest_run_failed", "{row}");
    let by_risk = backlog(format!("risk={}", risk["id"].as_str().unwrap())).await;
    assert_eq!(by_risk["drafts"][0]["draft"], id, "{by_risk}");

    let (_, second) = post_auth(base, "/api/runs", &p.olga, ask("k-2")).await;
    let second = second["run_id"].as_str().unwrap().to_string();
    end_run(&p, &second, "passed", "exp-pass").await;
    for query in [
        format!("run={second}"),
        "run=exp-pass".into(),
        "target=cache".into(),
    ] {
        let body = backlog(query.clone()).await;
        assert_eq!(body["total"], 1, "{query}: {body}");
        let came = &body["drafts"][0]["came_of_it"];
        assert_eq!(came["retest"]["by_run"], json!(second), "{query}: {came}");
        assert!(
            came["says"].as_str().unwrap().contains("held again"),
            "{came}"
        );
    }
    for none in [
        "run=x",
        "target=x",
        "draft=x",
        "candidate=x",
        "risk=x",
        "env=prod",
    ] {
        assert_eq!(backlog(none.to_string()).await["total"], 0, "{none}");
    }

    // Each end names the draft: the run, its evidence, the candidate.
    let named = json!({"id": id, "version": 1});
    let run = detail(base, &p.olga, &second).await;
    assert_eq!(run["run"]["draft"], named, "{run}");
    let (_, evidence) = get_auth(base, "/api/experiments/exp-pass", &p.olga).await;
    assert_eq!(evidence["draft"], named, "{evidence}");
    let (_, page) = get_auth(base, &format!("/api/drafts/{id}"), &p.olga).await;
    assert_eq!(
        page["came_of_it"]["runs"].as_array().unwrap().len(),
        2,
        "{page}"
    );
    let path = "/api/candidates?env=staging&limit=50";
    let (_, found) = get_auth(base, path, &p.olga).await;
    let of_it = found["candidates"].as_array().unwrap();
    let of_it = of_it.iter().find(|c| c["id"] == json!(candidate)).unwrap();
    assert_eq!(of_it["drafts"][0]["id"], id, "{of_it}");
}

/// Two versions of a draft are one row with the runs of both, and another
/// draft is a row of its own.
#[tokio::test]
async fn a_draft_is_one_row_with_the_runs_of_each_version() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let mut id = Value::Null;
    for (duration, evidence) in [("4", "exp-1"), ("6", "exp-2")] {
        let (_, made) = draft(&p, &p.olga, &candidate, json!({ "duration": duration })).await;
        let ask = json!({
            "registry_id": made["registry_id"], "env": "staging", "target": "cache",
        });
        let (status, run) = post_auth(base, "/api/runs", &p.olga, ask).await;
        assert_eq!(status, 202, "{run}");
        end_run(&p, run["run_id"].as_str().unwrap(), "passed", evidence).await;
        id = made["id"].clone();
    }
    let of_prod = hang(&p, &p.olga, "prod").await;
    let (_, other) = draft(&p, &p.olga, &of_prod, json!({})).await;

    let (_, body) = get_auth(base, "/api/backlog", &p.olga).await;

    let rows = body["drafts"].as_array().unwrap();
    let seen: Vec<_> = rows.iter().map(|r| (&r["draft"], &r["version"])).collect();
    assert_eq!(seen, [(&other["id"], &json!(1)), (&id, &json!(2))]);
    let runs = rows[1]["came_of_it"]["runs"].as_array().unwrap();
    let runs: Vec<_> = runs
        .iter()
        .map(|run| (&run["version"], &run["experiment_id"]))
        .collect();
    let expected = [(&json!(1), &json!("exp-1")), (&json!(2), &json!("exp-2"))];
    assert_eq!(runs, expected);
}

#[tokio::test]
async fn a_name_that_is_too_long_is_refused_before_the_lake_is_read() {
    let p = lab().await;
    for (path, most, there) in [
        ("/api/backlog?draft=", 200, 200),
        ("/api/drafts/", 100, 404),
    ] {
        for (length, expected) in [(most, there), (most + 1, 400)] {
            let asked = format!("{path}{}", "x".repeat(length));
            let (status, body) = get_auth(&p.srv.base, &asked, &p.olga).await;
            assert_eq!(status, expected, "{path} {length}: {body}");
        }
    }
}

#[tokio::test]
async fn the_backlog_tells_a_user_nothing_of_another_environment() {
    let p = lab().await;
    let base = &p.srv.base;
    let sam = add_scoped_token(&p.srv, "sam", "viewer", &["staging"]).await;
    let (_, of_prod) = draft(&p, &p.olga, &hang(&p, &p.olga, "prod").await, json!({})).await;
    draft(&p, &p.olga, &hang(&p, &p.olga, "staging").await, json!({})).await;

    let (_, seen) = get_auth(base, "/api/backlog", &sam).await;
    assert_eq!(seen["total"], 1, "{seen}");
    assert!(!seen.to_string().contains("prod"), "{seen}");
    let path = format!("/api/backlog?draft={}", of_prod["id"].as_str().unwrap());
    let hidden = get_auth(base, &path, &sam).await;
    assert_eq!(
        hidden,
        get_auth(base, "/api/backlog?draft=draft-0", &sam).await
    );
    assert_eq!(get_auth(base, "/api/backlog?env=prod", &sam).await.0, 403);
    assert_eq!(get_auth(base, "/api/backlog?limit=0", &sam).await.0, 400);
    assert_eq!(get_auth(base, "/api/backlog?limit=101", &sam).await.0, 400);
}

/// The approver reads the reasons of a draft, and they are of its target.
#[tokio::test]
async fn a_draft_runs_on_its_own_target_only() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    let ask = |target: Value| {
        json!({
            "registry_id": made["registry_id"], "env": "staging", "target": target,
        })
    };
    for path in ["/api/runs", "/api/runs/dry-run"] {
        let (status, body) = post_auth(base, path, &p.olga, ask(json!("orders"))).await;
        assert_eq!(status, 422, "{path}: {body}");
        assert!(body.to_string().contains("target cache"), "{path}: {body}");
    }
    let schedule = |target: &str| {
        let mut ask = ask(json!(target));
        ask["name"] = json!("nightly");
        ask["interval_s"] = json!(86_400);
        ask
    };
    let (status, body) = post_auth(base, "/api/schedules", &p.olga, schedule("orders")).await;
    assert_eq!(status, 422, "{body}");
    assert!(body.to_string().contains("target cache"), "{body}");
    let (status, body) = post_auth(base, "/api/schedules", &p.olga, schedule("cache")).await;
    assert!(
        !body.to_string().contains("draft for the target"),
        "{status}: {body}"
    );
    let (status, body) = post_auth(base, "/api/runs", &p.olga, ask(json!("cache"))).await;
    assert_eq!(status, 202, "{body}");
}

/// The daemon keeps a run that a guard ended as `aborted`. Its evidence says
/// `halted`: the target was not back in time, which is a finding.
#[tokio::test]
async fn a_run_that_a_guard_ended_tested_the_draft() {
    let p = lab().await;
    let base = &p.srv.base;
    let candidate = hang(&p, &p.olga, "staging").await;
    let (_, made) = draft(&p, &p.olga, &candidate, json!({})).await;
    let ask = json!({ "registry_id": made["registry_id"], "env": "staging", "target": "cache" });
    let (_, run) = post_auth(base, "/api/runs", &p.olga, ask).await;
    let run = run["run_id"].as_str().unwrap().to_string();
    end_run(&p, &run, "aborted", "exp-of-a-halt").await;
    let page = format!("/api/drafts/{}", made["id"].as_str().unwrap());
    let says = async || {
        let (_, page) = get_auth(base, &page, &p.olga).await;
        page["came_of_it"].clone()
    };
    let stopped = says().await;
    assert!(
        stopped["says"]
            .as_str()
            .unwrap()
            .starts_with("It is not tested"),
        "{stopped}"
    );
    exec_write(&p.srv, |writer| {
        writer
            .execute(
                "INSERT INTO experiments (experiment_id, title, status, started_at_ns, \
                 ended_at_ns, duration_ms, method_step_count, rollback_count, test_kind) \
                 VALUES ('exp-of-a-halt', 'x', 'halted', 1, 2, 1, 1, 0, 'chaos')",
                (),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    let halted = says().await;
    let said = halted["says"].as_str().unwrap();
    assert!(said.contains("which ended halted"), "{halted}");
    assert_eq!(halted["retest"]["state"], "due", "{halted}");
}

/// An address can hold a secret, and so can a header: the answer of a dry run
/// shows the host and the path, and no more.
#[tokio::test]
async fn a_dry_run_shows_no_secret_of_an_address() {
    let p = lab().await;
    let toon = r#"title: a check with a key
target:
  system: shop
  technology: http
  environment: staging
steady_state_hypothesis:
  title: up
  probes[1]:
    - name: health
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "http://shop.lab/health?token=s3cr3t"
guards[1]:
  - name: g
    probe:
      name: look
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "http://shop.lab/health?token=s3cr3t"
      tolerance:
        type: regex
        pattern: status
method[1]:
  - name: send
    activity_type: action
    provider:
      type: native
      plugin: tumult-http
      function: send
      arguments:
        url: "http://shop.lab/order?token=s3cr3t"
        headers:
          authorization: "Bearer s3cr3t"
load:
  tool: oha
  script: "http://shop.lab/buy?token=s3cr3t"
  vus: 1
  duration_s: 1
"#;
    let id = register(&p.srv.base, &p.root, toon).await;
    let ask = json!({ "registry_id": id, "env": "staging" });
    let (status, seen) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.root, ask).await;
    assert_eq!(status, 200, "{seen}");
    let plan = seen["plan"].to_string();
    assert!(plan.contains("http://shop.lab/buy?***"), "{seen}");
    assert!(plan.contains("http://shop.lab/order?***"), "{seen}");
    assert!(plan.contains("authorization"), "{seen}");
    assert!(!seen.to_string().contains("s3cr3t"), "{seen}");
}
