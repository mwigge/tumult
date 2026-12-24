//! `tumult recommend` over real lakes in a temp dir: its items come from the
//! untested actions, failing runs and stale runs of the store it reads, a
//! store that does not exist is an error, `--model` is in the output, and
//! the draft passes `tumult validate` unless `--no-draft` leaves it out.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tumult_core::types::ExperimentStatus;
use tumult_lake::AnalyticsStore;
use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest};

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// `tumult` with `args` in `dir`: a home of its own, the bundled plugins
/// and the plugin folders in `dir/plugins`, which the admin allows as they
/// are now, and no variable of the machine that changes the run.
fn tumult(dir: &Path, args: &[&str]) -> Output {
    // The admin of the test allows the process steps of a draft it checks.
    tumult_test_utils::allow_steps_named_by(dir, dir, args);
    if dir.join("plugins").is_dir() {
        let folders = tumult_test_utils::plugin_folders_in(&dir.join("plugins"));
        let folders: Vec<&Path> = folders.iter().map(std::path::PathBuf::as_path).collect();
        tumult_test_utils::allow_plugin_folders(dir, &folders);
    }
    Command::new(env!("CARGO_BIN_EXE_tumult"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("default-lake.duckdb"))
        .env_remove("TUMULT_PLUGIN_PATH")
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
fn stdout_of(dir: &Path, args: &[&str]) -> String {
    let output = tumult(dir, args);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "tumult {args:?} exit {:?}\nstdout: {stdout}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// The JSON advice of `tumult recommend` over the lake `lake`, with `more`
/// flags.
fn advice(dir: &Path, lake: &Path, more: &[&str]) -> Value {
    let lake = lake.to_str().expect("a UTF-8 path");
    let mut args = vec!["recommend", "--store-path", lake, "--format", "json"];
    args.extend_from_slice(more);
    let stdout = stdout_of(dir, &args);
    serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("JSON advice ({e}): {stdout}"))
}

fn now_ns() -> i64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since_epoch.as_nanos()).unwrap()
}

/// A lake at `dir/name` with one run per `(title, status, days old)`.
fn lake(dir: &Path, name: &str, runs: &[(&str, ExperimentStatus, i64)]) -> PathBuf {
    let path = dir.join(name);
    let store = AnalyticsStore::open(&path).expect("a new lake");
    for (n, (title, status, days)) in runs.iter().enumerate() {
        let id = format!("run-{n}");
        let mut journal = tumult_lake::duckdb_store::sample_journal(&id, status.clone());
        journal.experiment_title = (*title).to_string();
        journal.started_at_ns = now_ns() - days * DAY_NS;
        journal.ended_at_ns = journal.started_at_ns + 60_000_000_000;
        store.ingest_journal(&journal).expect("a stored run");
    }
    path
}

/// A script plugin `name` with the actions `actions` in `dir/plugins`, each
/// with the script its manifest names.
fn plugin(dir: &Path, name: &str, actions: &[&str]) {
    let manifest = ScriptPluginManifest {
        name: name.to_string(),
        version: "0.0.1".to_string(),
        description: "a plugin of the test".to_string(),
        actions: actions
            .iter()
            .map(|action| ScriptAction {
                name: (*action).to_string(),
                script: format!("{action}.sh").into(),
                description: format!("{action} of the test"),
                arguments: Vec::new(),
                programs: Vec::new(),
                on_a_service: tumult_plugin::manifest::OnAService::default(),
                entry_names: None,
                docker_socket: false,
            })
            .collect(),
        probes: vec![],
    };
    let root = dir.join("plugins").join(name);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("plugin.toon"),
        toon_format::encode_default(&manifest).unwrap(),
    )
    .unwrap();
    for action in actions {
        std::fs::write(root.join(format!("{action}.sh")), "true\n").unwrap();
    }
}

fn items(advice: &Value) -> &Vec<Value> {
    advice["recommendations"].as_array().expect("an item list")
}

/// `tumult validate` accepts `draft` written to `dir/name`.
fn assert_validates(dir: &Path, name: &str, draft: &Value) {
    let toon = draft.as_str().unwrap_or_else(|| panic!("a draft: {draft}"));
    std::fs::write(dir.join(name), toon).unwrap();
    let stdout = stdout_of(dir, &["validate", name]);
    assert!(stdout.contains("Validation passed."), "{stdout}");
}

#[test]
fn recommend_with_a_store_that_does_not_exist_exits_1_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nosuch.duckdb");

    let output = tumult(
        dir.path(),
        &["recommend", "--store-path", missing.to_str().unwrap()],
    );

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "no advice: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no analytics store at"), "{stderr}");
    assert!(stderr.contains("nosuch.duckdb"), "{stderr}");
    assert!(!missing.exists(), "reading advice creates no store");
}

#[test]
fn recommend_reads_a_deviated_run_and_a_stale_run_from_the_lake() {
    let dir = tempfile::tempdir().unwrap();
    let lake = lake(
        dir.path(),
        "lake.duckdb",
        &[
            ("Payments deviates", ExperimentStatus::Deviated, 1),
            ("Checkout soak", ExperimentStatus::Completed, 40),
        ],
    );

    let advice = advice(dir.path(), &lake, &[]);

    // The untested faults of the native plugins come first.
    let found: Vec<(&str, &str)> = items(&advice)
        .iter()
        .filter(|item| item["kind"] != "coverage_gap")
        .map(|item| {
            (
                item["kind"].as_str().unwrap_or("none"),
                item["subject"].as_str().unwrap_or("none"),
            )
        })
        .collect();
    assert_eq!(
        found,
        [("failing", "Payments deviates"), ("stale", "Checkout soak")],
        "{advice:#}"
    );

    let text = stdout_of(
        dir.path(),
        &["recommend", "--store-path", lake.to_str().unwrap()],
    );
    let deviated = text
        .find(". Last run deviated: Payments deviates\n")
        .unwrap_or_else(|| panic!("{text}"));
    let stale = text
        .find(". No run for 40 days: Checkout soak\n")
        .unwrap_or_else(|| panic!("{text}"));
    assert!(deviated < stale, "{text}");
    assert!(text.contains("   Next step: "), "{text}");
}

#[test]
fn recommend_puts_the_model_label_in_the_text_and_the_json() {
    let dir = tempfile::tempdir().unwrap();
    let lake = lake(dir.path(), "lake.duckdb", &[]);

    let advice = advice(dir.path(), &lake, &["--model", "m1"]);
    let text = stdout_of(
        dir.path(),
        &[
            "recommend",
            "--store-path",
            lake.to_str().unwrap(),
            "--model",
            "m1",
        ],
    );

    assert_eq!(advice["model"], "m1", "{advice:#}");
    assert!(text.contains("\nModel: m1\n"), "{text}");
}

#[test]
fn the_drafts_of_recommend_pass_tumult_validate() {
    let dir = tempfile::tempdir().unwrap();
    plugin(dir.path(), "ztest-plugin", &["uncovered-action"]);
    let empty = lake(dir.path(), "empty.duckdb", &[]);
    let used = lake(
        dir.path(),
        "used.duckdb",
        &[("Checkout", ExperimentStatus::Completed, 1)],
    );

    let first_run = advice(dir.path(), &empty, &[]);
    let gap = advice(dir.path(), &used, &[]);

    assert_eq!(items(&first_run)[0]["kind"], "first_run", "{first_run:#}");
    assert_validates(
        dir.path(),
        "first.toon",
        &items(&first_run)[0]["draft_toon"],
    );
    let script_gap = items(&gap)
        .iter()
        .find(|item| item["subject"] == "ztest-plugin")
        .unwrap_or_else(|| panic!("an item about ztest-plugin: {gap:#}"));
    assert_eq!(script_gap["kind"], "coverage_gap", "{gap:#}");
    assert_validates(dir.path(), "gap.toon", &script_gap["draft_toon"]);
    let draft = script_gap["draft_toon"].as_str().unwrap();
    assert!(draft.contains("plugin: \"ztest-plugin\""), "{draft}");
    assert!(draft.contains("function: \"uncovered-action\""), "{draft}");
}

#[test]
fn recommend_with_no_draft_has_no_draft() {
    let dir = tempfile::tempdir().unwrap();
    plugin(dir.path(), "ztest-plugin", &["uncovered-action"]);
    let lake = lake(dir.path(), "lake.duckdb", &[]);

    let advice = advice(dir.path(), &lake, &["--no-draft"]);
    let text = stdout_of(
        dir.path(),
        &[
            "recommend",
            "--store-path",
            lake.to_str().unwrap(),
            "--no-draft",
        ],
    );

    assert!(!items(&advice).is_empty(), "{advice:#}");
    for item in items(&advice) {
        assert!(item["draft_toon"].is_null(), "{item:#}");
    }
    assert!(advice["draft_toon"].is_null(), "{advice:#}");
    assert!(!text.contains("Draft"), "{text}");
}

#[test]
fn two_lakes_give_different_recommendations() {
    let dir = tempfile::tempdir().unwrap();
    let deviated = lake(
        dir.path(),
        "deviated.duckdb",
        &[("Payments", ExperimentStatus::Deviated, 1)],
    );
    let stale = lake(
        dir.path(),
        "stale.duckdb",
        &[("Checkout", ExperimentStatus::Completed, 50)],
    );

    let one = stdout_of(
        dir.path(),
        &["recommend", "--store-path", deviated.to_str().unwrap()],
    );
    let other = stdout_of(
        dir.path(),
        &["recommend", "--store-path", stale.to_str().unwrap()],
    );

    assert!(one.contains("Payments"), "{one}");
    assert!(!one.contains("Checkout"), "{one}");
    assert!(other.contains("Checkout"), "{other}");
    assert!(!other.contains("Payments"), "{other}");
}
