//! What a check of a run through the API reads of the host of the daemon:
//! only the variables and the secret folders the operator lists in the tool
//! policy. A refusal names the value as the definition writes it and the
//! command of the admin, never the value.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tumult_test_utils::EnvGuard;

use crate::common::*;

/// The value of the host in these tests.
const VALUE: &str = "value-of-the-server";

/// A definition whose one native step gets `placeholder` as the value of
/// an argument, with `sources` as its configuration and secrets.
fn definition(sources: &str, placeholder: &str) -> String {
    format!(
        "title: sources\n{sources}method[1]:\n  - name: a\n    activity_type: action\n    \
         provider:\n      type: native\n      plugin: test\n      function: noop\n      \
         arguments:\n        value: \"{placeholder}\"\n"
    )
}

/// A definition that reads the variable `API_3C_ZONE`.
fn reading_a_variable() -> String {
    definition(
        "configuration:\n  zone:\n    type: env\n    key: API_3C_ZONE\n",
        "${config.zone}",
    )
}

/// A definition that reads the secret file `file`.
fn reading_a_file(file: &Path) -> String {
    definition(
        &format!(
            "secrets:\n  vault:\n    token:\n      type: file\n      path: {}\n",
            file.display()
        ),
        "${secrets.vault.token}",
    )
}

/// The sources of a daemon whose operator file in `dir` lists the
/// variables `env_names` and the secret folders `folders`.
fn listing(
    dir: &Path,
    env_names: &[&str],
    folders: &[&Path],
) -> tumult_ingest::runs::ServerSources {
    let policy = tumult_test_utils::tool_policy_listing(dir, env_names, folders, &[]);
    Arc::new(move || Ok(Arc::clone(&policy)))
}

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

/// The answer of `POST /api/runs/validate` for `toon`.
async fn validate(srv: &TestServer, toon: &str) -> Value {
    let (status, body) = post(&srv.base, "/api/runs/validate", json!({"toon": toon})).await;
    assert_eq!(status, 200, "{body}");
    body
}

/// The answer of `POST /api/runs/dry-run` for `toon`, stored as it was
/// registered before the operator changed the policy.
async fn dry_run(srv: &TestServer, toon: &str) -> Value {
    let registry = tumult_lake::RegisteredDefinition {
        id: "reg-sources".into(),
        name: "sources".into(),
        definition_toon: toon.to_string(),
        content_hash: "sources-hash".into(),
        registered_at_ns: 1,
        registered_by: None,
    };
    exec_write(srv, move |w| {
        w.register_definition(&registry).map_err(|e| e.to_string())
    })
    .await;
    let (status, body) = post(
        &srv.base,
        "/api/runs/dry-run",
        json!({"registry_id": "reg-sources"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    body
}

/// `answer` refuses the run for `name` and names `command`, without the
/// value.
fn refused(answer: &Value, name: &str, command: &str) {
    assert_eq!(answer["valid"], false, "{answer}");
    let error = answer["error"].as_str().unwrap_or_default();
    assert!(error.starts_with("sources:"), "{answer}");
    assert!(error.contains(name), "{answer}");
    assert!(error.contains(command), "{answer}");
    assert!(!answer.to_string().contains(VALUE), "{answer}");
}

#[tokio::test]
async fn the_api_reads_no_variable_of_the_server_that_the_operator_did_not_name() {
    let mut env = EnvGuard::lock();
    env.set("API_3C_ZONE", VALUE);
    let dir = tempfile::tempdir().unwrap();
    let unlisted = spawn_server_reading(listing(dir.path(), &["API_3C_OTHER"], &[])).await;
    let listed = spawn_server_reading(listing(dir.path(), &["API_3C_ZONE"], &[])).await;
    let toon = reading_a_variable();
    let command = "tumult tools allow-env <NAME>";

    refused(&validate(&unlisted, &toon).await, "API_3C_ZONE", command);
    refused(&dry_run(&unlisted, &toon).await, "API_3C_ZONE", command);
    assert_eq!(validate(&listed, &toon).await["valid"], true);
    assert_eq!(dry_run(&listed, &toon).await["valid"], true);
}

#[tokio::test]
async fn the_api_reads_no_secret_file_outside_a_folder_the_operator_listed() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("token");
    std::fs::write(&file, VALUE).unwrap();
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let unlisted = spawn_server_reading(listing(dir.path(), &[], &[&other])).await;
    let listed = spawn_server_reading(listing(dir.path(), &[], &[&folder])).await;
    let toon = reading_a_file(&file);
    let command = "tumult tools allow-secret-folder <folder>";

    refused(
        &validate(&unlisted, &toon).await,
        "secret 'vault.token'",
        command,
    );
    refused(
        &dry_run(&unlisted, &toon).await,
        "secret 'vault.token'",
        command,
    );
    assert_eq!(validate(&listed, &toon).await["valid"], true);
    assert_eq!(dry_run(&listed, &toon).await["valid"], true);
}
