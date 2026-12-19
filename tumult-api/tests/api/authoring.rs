use crate::common::*;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// /api/authoring* — catalog + scaffold over HTTP. The handlers read the
// bundled plugins, which hold every shipped action.

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let body: Value = resp.json().await.unwrap();
    (status, body)
}

#[tokio::test]
async fn catalog_serves_the_live_plugin_catalog() {
    let _env = point_discovery_at_workspace_plugins();
    let srv = spawn_server().await;
    let (status, body) = get(&srv.base, "/api/authoring/catalog").await;
    assert_eq!(status, 200);
    assert!(body["action_count"].as_u64().unwrap() > 0, "{body}");
    let pause = body["domains"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|d| d["actions"].as_array().unwrap())
        .find(|a| a["plugin"] == "tumult-containers" && a["name"] == "pause-container");
    let pause = pause.unwrap_or_else(|| panic!("pause-container missing from {body}"));
    assert_eq!(pause["kind"], "action");
    assert!(pause["args"]
        .as_array()
        .unwrap()
        .iter()
        .any(|arg| arg["name"] == "container_id" && arg["required"] == true));
}

#[tokio::test]
async fn scaffold_returns_validated_toon() {
    let _env = point_discovery_at_workspace_plugins();
    let srv = spawn_server().await;
    let (status, body) = post(
        &srv.base,
        "/api/authoring/scaffold",
        json!({
            "plugin": "tumult-containers",
            "action": "pause-container",
            "args": {"container_id": "demo-postgres"},
            "target": "demo-postgres",
            "probe_command": "pg_isready -h demo-postgres",
            "probe_expect": "accepting connections",
        }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["action"], "tumult-containers::pause-container");
    assert_eq!(body["valid"], true, "{body}");
    let toon = body["toon"].as_str().unwrap();
    assert!(toon.contains("pause-container"), "{toon}");
    assert!(toon.contains("demo-postgres"), "{toon}");

    // The scaffolded TOON must pass the platform's own validate pipeline —
    // this is the bridge into registration the web UI relies on.
    let (status, body) = post(&srv.base, "/api/runs/validate", json!({"toon": toon})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
    assert!(body["registry_id"].as_str().unwrap().starts_with("reg-"));
}

#[tokio::test]
async fn scaffold_reports_invalid_experiments_without_registering() {
    let _env = point_discovery_at_workspace_plugins();
    let srv = spawn_server().await;
    // An unclosed probe regex fails engine validation: the endpoint still
    // answers 200 with valid:false, and nothing reaches the registry.
    let (status, body) = post(
        &srv.base,
        "/api/authoring/scaffold",
        json!({
            "plugin": "tumult-containers",
            "action": "pause-container",
            "args": {"container_id": "demo-postgres"},
            "target": "demo-postgres",
            "probe_command": "echo hi",
            "probe_expect": "(unclosed",
        }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], false, "{body}");
    assert!(body["validation_error"].as_str().unwrap().len() > 1);

    let (status, body) = get(&srv.base, "/api/registry").await;
    assert_eq!(status, 200);
    assert_eq!(body["count"], 0, "scaffold must persist nothing: {body}");
}

#[tokio::test]
async fn scaffold_rejects_unknown_actions_and_missing_plugin() {
    let _env = point_discovery_at_workspace_plugins();
    let srv = spawn_server().await;
    let (status, body) = post(
        &srv.base,
        "/api/authoring/scaffold",
        json!({
            "plugin": "tumult-containers",
            "action": "nuke-everything",
            "target": "x",
        }),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("unknown action"));

    let (status, body) = post(
        &srv.base,
        "/api/authoring/scaffold",
        json!({"action": "pause-container", "target": "x"}),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("plugin::action"));
}

/// One argument of a catalog entry: its name, whether it is required, and
/// its kind.
type Declared = (String, bool, String);

/// Each `plugin::name` of the shipped plugins with the arguments its
/// manifest declares.
fn shipped_declarations() -> Vec<(String, Vec<Declared>)> {
    let found = tumult_plugin::discovery::bundled();
    assert!(!found.plugins.is_empty());
    let mut entries = Vec::new();
    for plugin in found.plugins {
        let manifest = &plugin.manifest;
        let names = manifest
            .actions
            .iter()
            .map(|action| &action.name)
            .chain(manifest.probes.iter().map(|probe| &probe.name));
        for name in names {
            let declared = manifest
                .function(name)
                .expect("a function of the manifest")
                .arguments
                .iter()
                .map(|argument| {
                    (
                        argument.name.clone(),
                        argument.required,
                        argument.kind.words().to_string(),
                    )
                })
                .collect();
            entries.push((format!("{}::{name}", manifest.name), declared));
        }
    }
    entries.sort();
    entries
}

#[tokio::test]
async fn the_catalog_names_the_arguments_each_function_declares_with_their_kind() {
    let home = tempfile::tempdir().unwrap();
    let mut env = point_discovery_at_workspace_plugins();
    env.set("HOME", home.path());
    let srv = spawn_server().await;

    let (status, body) = get(&srv.base, "/api/authoring/catalog").await;

    assert_eq!(status, 200);
    let mut answered: Vec<(String, Vec<Declared>)> = body["domains"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|domain| domain["actions"].as_array().unwrap().clone())
        .map(|action| {
            let args = action["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|arg| {
                    (
                        arg["name"].as_str().unwrap().to_string(),
                        arg["required"].as_bool().unwrap(),
                        arg["kind"].as_str().unwrap().to_string(),
                    )
                })
                .collect();
            let name = format!(
                "{}::{}",
                action["plugin"].as_str().unwrap(),
                action["name"].as_str().unwrap()
            );
            (name, args)
        })
        .collect();
    answered.sort();
    assert_eq!(answered, shipped_declarations());
}

#[tokio::test]
async fn a_scaffold_sets_only_the_arguments_the_scripts_read() {
    let home = tempfile::tempdir().unwrap();
    let mut env = point_discovery_at_workspace_plugins();
    env.set("HOME", home.path());
    let srv = spawn_server().await;

    let (status, body) = post(
        &srv.base,
        "/api/authoring/scaffold",
        json!({
            "plugin": "tumult-containers",
            "action": "pause-container",
            "args": {"container_id": "demo-postgres"},
            "target": "demo-postgres",
        }),
    )
    .await;

    assert_eq!(status, 200, "{body}");
    let experiment = tumult_core::engine::parse_experiment(body["toon"].as_str().unwrap()).unwrap();
    for step in experiment.method.iter().chain(&experiment.rollbacks) {
        let tumult_core::types::Provider::Script { arguments, .. } = &step.provider else {
            panic!("{} is not a script step", step.name);
        };
        let mut names: Vec<&str> = arguments.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["container_id"], "the {} step", step.name);
    }
    assert_eq!(experiment.rollbacks.len(), 1);
}

/// The catalog names a plugin of an admin folder by its name and the
/// digest of its tree, never by the folder on the host of the daemon.
#[tokio::test]
async fn the_catalog_names_no_folder_of_the_host_for_an_admin_plugin() {
    let _env = point_discovery_at_workspace_plugins();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("acme");
    std::fs::create_dir_all(folder.join("actions")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: acme-api\nversion: 0.1.0\ndescription: a plugin of the admin\nactions[1]:\n  \
         - name: act\n    script: actions/act.sh\n    description: act\nprobes[0]:\n",
    )
    .unwrap();
    std::fs::write(folder.join("actions/act.sh"), "echo acted\n").unwrap();
    let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
    tumult_plugin::discovery::set_listed_admin_folders(vec![(folder, digest.clone())]);
    let srv = spawn_server().await;

    let (status, body) = get(&srv.base, "/api/authoring/catalog").await;
    tumult_plugin::discovery::set_listed_admin_folders(Vec::new());

    assert_eq!(status, 200);
    let plugin = body["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|plugin| plugin["name"] == "acme-api")
        .unwrap_or_else(|| panic!("acme-api missing from {body}"));
    assert_eq!(plugin["origin"], "admin folder");
    assert_eq!(plugin["tree_sha256"], digest.as_str());
    assert!(
        !body.to_string().contains(&dir.path().display().to_string()),
        "{body}"
    );
}
