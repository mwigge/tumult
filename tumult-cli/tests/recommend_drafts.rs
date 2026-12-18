//! The drafts and the catalog of `tumult recommend`, driven through the real
//! binary over lakes in a temp dir. A draft sets only the arguments its
//! script reads, and every draft over the shipped plugins passes `tumult
//! validate`. The catalog holds the native faults too, and the text says
//! where script plugins are looked for when it finds none.
//!
//! The tests read the shipped manifests and scripts. They never run a
//! script: `recommend` and `validate` only read files.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tumult_core::types::{Activity, ActivityType, Experiment, ExperimentStatus, Provider};
use tumult_lake::AnalyticsStore;
use tumult_plugin::discovery::{discover_all_plugins_with_config, PluginDiscoveryConfig};
use tumult_plugin::ScriptPluginManifest;

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// The plugins folder of the repository.
fn shipped_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate is in the workspace")
        .join("plugins")
}

/// The shipped manifests, by plugin name.
fn shipped_manifests() -> Vec<ScriptPluginManifest> {
    discover_all_plugins_with_config(&PluginDiscoveryConfig {
        plugin_paths: vec![shipped_plugins()],
    })
    .expect("the shipped manifests read")
}

/// `tumult` with `args` in `dir`: a home of its own, script plugins only
/// from `plugins`, and no variable of the machine that changes the run.
fn tumult(dir: &Path, plugins: &Path, args: &[&str]) -> Output {
    // The admin of the test allows the process steps of a draft it checks.
    tumult_test_utils::allow_steps_named_by(dir, dir, args);
    Command::new(env!("CARGO_BIN_EXE_tumult"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("default-lake.duckdb"))
        .env("TUMULT_PLUGIN_PATH", plugins)
        .env_remove("TUMULT_ANALYTICS_PATH")
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .env_remove("CLAUDE_CODE_BIN")
        .env_remove("CODEX_BIN")
        .output()
        .expect("run tumult")
}

/// The stdout of a `tumult` command that must succeed.
fn stdout_of(dir: &Path, plugins: &Path, args: &[&str]) -> String {
    let output = tumult(dir, plugins, args);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "tumult {args:?} exit {:?}\nstdout: {stdout}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// The JSON advice of `tumult recommend` over `lake`.
fn advice(dir: &Path, plugins: &Path, lake: &Path) -> Value {
    let lake = lake.to_str().expect("a UTF-8 path");
    let args = ["recommend", "--store-path", lake, "--format", "json"];
    let stdout = stdout_of(dir, plugins, &args);
    serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("JSON advice ({e}): {stdout}"))
}

/// The text advice of `tumult recommend` over `lake`.
fn text_advice(dir: &Path, plugins: &Path, lake: &Path) -> String {
    let lake = lake.to_str().expect("a UTF-8 path");
    stdout_of(dir, plugins, &["recommend", "--store-path", lake])
}

fn items(advice: &Value) -> &Vec<Value> {
    advice["recommendations"].as_array().expect("an item list")
}

/// The item about `subject`.
fn item_about<'a>(advice: &'a Value, subject: &str) -> &'a Value {
    items(advice)
        .iter()
        .find(|item| item["subject"] == subject)
        .unwrap_or_else(|| panic!("an item about {subject}: {advice:#}"))
}

fn now_ns() -> i64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since_epoch.as_nanos()).unwrap()
}

/// A lake at `dir/name` with one passed run of today for each fault of
/// `injected`, a run whose step called that action of that plugin.
fn lake(dir: &Path, name: &str, injected: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(name);
    let store = AnalyticsStore::open(&path).expect("a new lake");
    for (n, (plugin, action)) in injected.iter().enumerate() {
        let mut journal = tumult_lake::duckdb_store::sample_journal(
            &format!("run-{n}"),
            ExperimentStatus::Completed,
        );
        journal.experiment_title = format!("Injects {plugin} {action}");
        journal.started_at_ns = now_ns() - DAY_NS;
        journal.ended_at_ns = journal.started_at_ns + 60_000_000_000;
        let definition = Experiment {
            title: journal.experiment_title.clone(),
            method: vec![Activity {
                name: journal.method_results[0].name.clone(),
                activity_type: ActivityType::Action,
                provider: Provider::Script {
                    plugin: (*plugin).to_string(),
                    function: (*action).to_string(),
                    arguments: HashMap::new(),
                    timeout_s: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(store
            .ingest_journal_with_experiment(&journal, Some(&definition))
            .expect("a stored run"));
    }
    path
}

/// The text of the script that `plugin` names for `function`.
fn script_text(manifests: &[ScriptPluginManifest], plugin: &str, function: &str) -> String {
    let manifest = manifests
        .iter()
        .find(|m| m.name == plugin)
        .unwrap_or_else(|| panic!("a shipped plugin {plugin}"));
    let action = manifest
        .actions
        .iter()
        .find(|a| a.name == function)
        .unwrap_or_else(|| panic!("{plugin} has the action {function}"));
    std::fs::read_to_string(shipped_plugins().join(plugin).join(&action.script)).expect("a script")
}

/// Every script step of `draft` sets only arguments its script reads: an
/// argument `name` is the variable `TUMULT_NAME` of the script.
fn assert_arguments_are_read(manifests: &[ScriptPluginManifest], draft: &Experiment) {
    for step in draft.method.iter().chain(&draft.rollbacks) {
        let Provider::Script {
            plugin,
            function,
            arguments,
            ..
        } = &step.provider
        else {
            panic!("a draft step is a script step: {step:?}");
        };
        let script = script_text(manifests, plugin, function);
        for name in arguments.keys() {
            let variable = format!("TUMULT_{}", name.to_uppercase());
            assert!(
                script.contains(&variable),
                "{plugin}::{function} sets {name}, which its script does not read"
            );
        }
    }
}

#[test]
fn every_draft_over_the_shipped_plugins_passes_validate_and_sets_only_arguments_its_script_reads() {
    let dir = tempfile::tempdir().unwrap();
    let plugins = shipped_plugins();
    let manifests = shipped_manifests();
    let longest = manifests.iter().map(|m| m.actions.len()).max().unwrap();
    let mut drafted: BTreeSet<(String, String)> = BTreeSet::new();

    // Round `k` stores runs of the first `k` actions of each plugin, so the
    // draft of each plugin injects its action `k`.
    for k in 0..longest {
        // One run of no shipped fault, so the lake is not empty.
        let mut injected: Vec<(&str, &str)> = vec![("ztest", "none")];
        injected.extend(manifests.iter().flat_map(|m| {
            m.actions
                .iter()
                .take(k)
                .map(|a| (m.name.as_str(), a.name.as_str()))
        }));
        let path = lake(dir.path(), &format!("round-{k}.duckdb"), &injected);
        let advice = advice(dir.path(), &plugins, &path);
        for item in items(&advice) {
            let Some(toon) = item["draft_toon"].as_str() else {
                continue;
            };
            let file = format!("draft-{k}-{}.toon", item["rank"]);
            std::fs::write(dir.path().join(&file), toon).unwrap();
            let checked = stdout_of(dir.path(), &plugins, &["validate", &file]);
            assert!(
                checked.contains("Validation passed."),
                "{file}:\n{toon}\n{checked}"
            );
            let draft = tumult_core::engine::parse_experiment(toon).expect("a draft parses");
            assert_arguments_are_read(&manifests, &draft);
            let Provider::Script {
                plugin, function, ..
            } = &draft.method[0].provider
            else {
                panic!("a draft injects a script action: {toon}");
            };
            drafted.insert((plugin.clone(), function.clone()));
        }
    }

    let every: BTreeSet<(String, String)> = manifests
        .iter()
        .flat_map(|m| m.actions.iter().map(|a| (m.name.clone(), a.name.clone())))
        .collect();
    let missing: Vec<_> = every.difference(&drafted).collect();
    assert!(missing.is_empty(), "no draft for {missing:?}");
}

#[test]
fn the_next_step_of_a_gap_names_the_arguments_its_script_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = lake(dir.path(), "lake.duckdb", &[("ztest", "none")]);

    let advice = advice(dir.path(), &shipped_plugins(), &path);

    let latency = item_about(&advice, "tumult-network")["next_step"]
        .as_str()
        .unwrap();
    assert!(
        latency.contains("reads interface, delay_ms, jitter_ms, target_ip"),
        "{latency}"
    );
    assert!(!latency.contains("set its target"), "{latency}");
    let pumba = item_about(&advice, "tumult-pumba")["next_step"]
        .as_str()
        .unwrap();
    assert!(pumba.contains("Set container"), "{pumba}");
    assert!(!pumba.contains("container_id"), "{pumba}");
    let draft = item_about(&advice, "tumult-pumba")["draft_toon"]
        .as_str()
        .unwrap();
    assert!(draft.contains("container: \"demo-target\""), "{draft}");
    assert!(!draft.contains("target: "), "{draft}");
}

#[test]
fn the_catalog_of_recommend_holds_the_native_faults_and_not_the_native_probes() {
    let dir = tempfile::tempdir().unwrap();
    let no_plugins = dir.path().join("plugins");
    std::fs::create_dir_all(&no_plugins).unwrap();
    let path = lake(dir.path(), "lake.duckdb", &[("ztest", "none")]);

    let advice = advice(dir.path(), &no_plugins, &path);

    let kubernetes = item_about(&advice, "tumult-kubernetes");
    assert_eq!(kubernetes["kind"], "coverage_gap", "{kubernetes:#}");
    let actions: Vec<&str> = kubernetes["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(actions.contains(&"delete_pod"), "{actions:?}");
    assert!(
        !actions.contains(&"pod_is_ready"),
        "a probe is no fault: {actions:?}"
    );
    assert!(kubernetes["draft_toon"].is_null(), "{kubernetes:#}");
    let notes = advice["notes"].to_string();
    assert!(
        notes.contains("No draft for tumult-kubernetes: a native plugin lists no arguments"),
        "{notes}"
    );
}

#[test]
fn recommend_with_no_script_plugin_says_where_plugins_are_looked_for() {
    let dir = tempfile::tempdir().unwrap();
    let no_plugins = dir.path().join("plugins");
    std::fs::create_dir_all(&no_plugins).unwrap();
    let path = lake(dir.path(), "lake.duckdb", &[]);

    let text = text_advice(dir.path(), &no_plugins, &path);

    assert!(text.contains("hint: no script plugin found in "), "{text}");
    assert!(text.contains(no_plugins.to_str().unwrap()), "{text}");
}

#[test]
fn the_text_of_recommend_has_a_plain_header_and_says_it_comes_from_rules() {
    let dir = tempfile::tempdir().unwrap();
    let path = lake(dir.path(), "lake.duckdb", &[]);

    let text = text_advice(dir.path(), &shipped_plugins(), &path);

    assert!(text.starts_with("=== Recommendations ===\n"), "{text}");
    assert!(!text.contains("AI-Powered"), "{text}");
    assert!(
        text.contains("These items come from rules over the store, not from a model."),
        "{text}"
    );
    assert!(!text.contains("local context documents"), "{text}");
}
