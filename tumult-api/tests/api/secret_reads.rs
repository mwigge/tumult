//! What a suggested test reads of the server, as a person is told it before
//! the start: the name of each secret, whether the tool policy lists it, and
//! the command of the admin. No secret is read to tell.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tumult_ingest::runs::ServerSources;
use tumult_lake::{AlertNotice, AlertSource, RegisteredDefinition};
use tumult_test_utils::{tool_policy_listing, EnvGuard};

use crate::common::*;
use crate::drafts::redis;

/// A server whose tool policy is `sources`, which knows the cache of staging
/// with a password from `declared`, and an alert that the cache hangs.
async fn lab(sources: ServerSources, declared: &str) -> TestServer {
    let srv = spawn_server_reading(sources).await;
    let mut toon = redis("staging").replace(
        "redis_host: cache\n",
        "redis_host: cache\n        redis_auth: \"${secrets.cache.password}\"\n",
    );
    let secrets = format!("secrets:\n  cache:\n    password:\n{declared}");
    toon = toon.replace("secrets:\n", &secrets);
    let experiment = tumult_core::engine::parse_experiment(&toon).unwrap();
    assert_eq!(experiment.secrets["cache"].len(), 1, "{toon}");
    let hash = tumult_lake::definition_hash(&toon);
    let definition = RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: "cache drill of staging".into(),
        definition_toon: toon,
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    };
    let hangs = AlertNotice {
        source: AlertSource::Alertmanager,
        environment: "staging".into(),
        fingerprint: "hangs".into(),
        name: "CacheNotReady".into(),
        service: Some("cache".into()),
        severity: None,
        summary: None,
        started_at_ns: 1_795_000_000 * NS,
        resolved_at_ns: None,
        sent_json: "{}".into(),
    };
    exec_write(&srv, move |writer| {
        writer
            .register_definition(&definition)
            .and_then(|()| writer.keep_alerts(&[hangs], 1).map(|_| ()))
            .map_err(|e| e.to_string())
    })
    .await;
    srv
}

fn listing(dir: &Path, names: &[&str], folders: &[&Path]) -> ServerSources {
    let policy = tool_policy_listing(dir, names, folders, &[]);
    Arc::new(move || Ok(Arc::clone(&policy)))
}

/// What the suggestion, the candidates and the page of the test say that it
/// reads: the same in each. And what the page says to do.
async fn told(srv: &TestServer) -> (Value, Vec<String>) {
    let (_, list) = get(&srv.base, "/api/alerts/suggestions").await;
    assert_eq!(list["total"], 1, "{list}");
    let test = &list["suggestions"][0]["test"];
    let id = test["candidate"].as_str().unwrap();
    let (status, page) = get(&srv.base, &format!("/api/candidates/{id}")).await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["reads"], test["reads"]);
    let (_, all) = get(&srv.base, "/api/candidates?limit=50").await;
    let all = all["candidates"].as_array().unwrap();
    let same = all.iter().find(|one| one["id"] == id).unwrap();
    assert_eq!(same["reads"], test["reads"]);
    // A fault of the container logs in nowhere.
    let pause = |one: &&Value| one["function"] == "tumult-containers::pause-container";
    assert_eq!(all.iter().find(pause).unwrap()["reads"], json!([]));
    let next = serde_json::from_value(page["next"].clone()).unwrap();
    (test["reads"].clone(), next)
}

const VARIABLE: &str = "      type: env\n      key: API_SR_PASSWORD\n";

#[tokio::test]
async fn a_test_names_its_variable_and_the_command_until_the_policy_lists_it() {
    // It is set nowhere, and no answer says so.
    let mut env = EnvGuard::lock();
    env.remove("API_SR_PASSWORD");
    let dir = tempfile::tempdir().unwrap();
    let srv = lab(listing(dir.path(), &["API_SR_OTHER"], &[]), VARIABLE).await;

    let (reads, next) = told(&srv).await;

    let how = "The tool policy of this server does not list this variable, so the test cannot \
               start yet. An admin lists it with: tumult tools allow-env API_SR_PASSWORD --policy \
               <file>. <file> is the tool policy file of this server: its log names it at the \
               start.";
    assert_eq!(
        reads,
        json!([{
            "secret": "cache.password",
            "from": "variable",
            "name": "API_SR_PASSWORD",
            "listed": false,
            "says": "When it runs, it reads the secret cache.password from the variable \
                     API_SR_PASSWORD of this server. Tumult keeps that name, and never the value.",
            "what_to_do": how,
        }])
    );
    assert_eq!((next.len(), next[1].as_str()), (3, how));

    let srv = lab(listing(dir.path(), &["API_SR_PASSWORD"], &[]), VARIABLE).await;
    let (reads, next) = told(&srv).await;
    assert_eq!(
        (&reads[0]["listed"], &reads[0]["what_to_do"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(next.len(), 2);
}

#[tokio::test]
async fn a_test_names_its_file_and_looks_only_whether_its_folder_is_listed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    // The file is not there, and no answer says so.
    let file = folder.join("password").display().to_string();
    let declared = format!("      type: file\n      path: {file}\n");

    let srv = lab(listing(dir.path(), &[], &[]), &declared).await;
    let (reads, _) = told(&srv).await;
    let read = &reads[0];
    assert_eq!(
        (&read["from"], &read["name"], &read["listed"]),
        (&json!("file"), &json!(file), &json!(false))
    );
    let how = read["what_to_do"].as_str().unwrap();
    assert!(
        how.contains("does not list the folder of this file"),
        "{how}"
    );
    assert!(
        how.contains("tumult tools allow-secret-folder <folder> --policy <file>"),
        "{how}"
    );

    let srv = lab(listing(dir.path(), &[], &[&folder]), &declared).await;
    let (reads, _) = told(&srv).await;
    assert_eq!(reads[0]["listed"], true, "{reads}");
}

#[tokio::test]
async fn a_variable_of_tumult_or_a_policy_that_is_not_taken_is_told_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let own = "      type: env\n      key: TUMULT_DAEMON_TOKEN\n";
    let srv = lab(listing(dir.path(), &[], &[]), own).await;
    let (reads, _) = told(&srv).await;
    let how = reads[0]["what_to_do"].as_str().unwrap();
    assert!(how.contains("no run reads it"), "{how}");
    assert!(!how.contains("allow-env"), "{how}");

    let broken: ServerSources = Arc::new(|| Err("the tool policy was not taken".into()));
    let srv = lab(broken, VARIABLE).await;
    let (reads, _) = told(&srv).await;
    assert_eq!(
        (&reads[0]["listed"], &reads[0]["what_to_do"]),
        (&json!(false), &json!("the tool policy was not taken"))
    );
}
