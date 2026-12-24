//! What `recommend` advises over real lakes in a temp dir: one item for
//! each untested plugin, each experiment whose last judged run failed and
//! each experiment not run for more than 30 days.
//!
//! The catalog is the bundled plugins and the plugin folders a test
//! writes, which the listings of the process show while the test holds
//! the shared environment guard.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tumult_core::types::{Activity, ActivityType, Experiment, ExperimentStatus, Provider};
use tumult_intelligence::{recommend, OutputFormat, RecommendOptions};
use tumult_lake::AnalyticsStore;
use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest};
use tumult_test_utils::EnvGuard;

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// A plugin catalog of temp dirs, in place while it lives. The listings
/// show the bundled plugins only again when it drops.
struct Catalog {
    _home: tempfile::TempDir,
    _root: tempfile::TempDir,
    _env: EnvGuard,
}

impl Drop for Catalog {
    fn drop(&mut self) {
        tumult_plugin::discovery::set_listed_admin_folders(Vec::new());
    }
}

/// A catalog of `plugins`, each a name and its actions, in admin folders.
fn catalog(plugins: &[(&str, &[&str])]) -> Catalog {
    let home = tempfile::TempDir::new().unwrap();
    let root = tempfile::TempDir::new().unwrap();
    let mut env = EnvGuard::lock();
    env.set("HOME", home.path());
    let mut admin = Vec::new();
    for (name, actions) in plugins {
        write_plugin(root.path(), name, actions);
        let folder = root.path().join(name);
        let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
        admin.push((folder, digest));
    }
    tumult_plugin::discovery::set_listed_admin_folders(admin);
    Catalog {
        _home: home,
        _root: root,
        _env: env,
    }
}

fn write_plugin(root: &Path, name: &str, actions: &[&str]) {
    let manifest = ScriptPluginManifest {
        name: (*name).to_string(),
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
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.toon"),
        toon_format::encode_default(&manifest).unwrap(),
    )
    .unwrap();
    for action in actions {
        std::fs::write(dir.join(format!("{action}.sh")), "true\n").unwrap();
    }
}

fn now_ns() -> i64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since_epoch.as_nanos()).unwrap()
}

/// One stored run of the experiment `title`, `days` days old.
struct Run<'a> {
    id: &'a str,
    title: &'a str,
    status: ExperimentStatus,
    days: i64,
}

impl<'a> Run<'a> {
    fn new(id: &'a str, title: &'a str, status: ExperimentStatus, days: i64) -> Self {
        Self {
            id,
            title,
            status,
            days,
        }
    }
}

/// A lake in `dir` holding `runs`.
fn lake(dir: &Path, runs: &[Run<'_>]) -> PathBuf {
    let path = dir.join("lake.duckdb");
    let store = AnalyticsStore::open(&path).unwrap();
    for run in runs {
        let mut journal = tumult_lake::duckdb_store::sample_journal(run.id, run.status.clone());
        journal.experiment_title = run.title.to_string();
        journal.started_at_ns = now_ns() - run.days * DAY_NS;
        journal.ended_at_ns = journal.started_at_ns + 60_000_000_000;
        store.ingest_journal(&journal).unwrap();
    }
    path
}

/// Store one passed run, today, whose step injected `plugin::action`.
fn inject(lake: &Path, plugin: &str, action: &str) {
    let provider = Provider::Script {
        plugin: plugin.to_string(),
        function: action.to_string(),
        arguments: HashMap::new(),
        timeout_s: None,
    };
    inject_with(lake, "run-injects", provider);
}

/// Store one passed run, today, for each fault of the native plugins and
/// of the bundled script plugins.
fn inject_every_shipped_fault(lake: &Path) {
    for plugin in tumult_plugin::discovery::bundled().plugins {
        let name = &plugin.manifest.name;
        for action in &plugin.manifest.actions {
            let provider = Provider::Script {
                plugin: name.clone(),
                function: action.name.clone(),
                arguments: HashMap::new(),
                timeout_s: None,
            };
            inject_with(lake, &format!("run-{name}-{}", action.name), provider);
        }
    }
    let natives = tumult_exec::native_registry();
    for plugin in natives.plugin_names() {
        let executor = natives.get(plugin).unwrap();
        for function in executor.functions() {
            let provider = Provider::Native {
                plugin: plugin.to_string(),
                function: (*function).to_string(),
                arguments: HashMap::new(),
            };
            inject_with(lake, &format!("run-{plugin}-{function}"), provider);
        }
    }
}

/// Store one passed run `id`, today, whose step injected with `provider`.
fn inject_with(lake: &Path, id: &str, provider: Provider) {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, ExperimentStatus::Completed);
    journal.experiment_title = "Injects an action".to_string();
    journal.started_at_ns = now_ns() - DAY_NS;
    journal.ended_at_ns = journal.started_at_ns + 60_000_000_000;
    let step = journal.method_results[0].name.clone();
    let definition = Experiment {
        title: journal.experiment_title.clone(),
        method: vec![Activity {
            name: step,
            activity_type: ActivityType::Action,
            provider,
            ..Default::default()
        }],
        ..Default::default()
    };
    let store = AnalyticsStore::open(lake).unwrap();
    assert!(store
        .ingest_journal_with_experiment(&journal, Some(&definition))
        .unwrap());
}

/// The JSON advice over the lake at `path`.
fn advice(path: &Path, change: impl FnOnce(&mut RecommendOptions)) -> Value {
    let mut options = RecommendOptions::new(path);
    options.format = OutputFormat::Json;
    change(&mut options);
    let rendered = recommend(&options).expect("advice over a lake");
    serde_json::from_str(&rendered).expect("JSON advice")
}

/// The items of `advice`, but for those about a native or a bundled
/// plugin: the catalog always holds the native plugins of the runner and
/// the bundled script plugins.
fn items(advice: &Value) -> Vec<&Value> {
    let mut always: Vec<String> = tumult_exec::native_registry()
        .plugin_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    always.extend(
        tumult_plugin::discovery::bundled()
            .plugins
            .into_iter()
            .map(|plugin| plugin.manifest.name),
    );
    advice["recommendations"]
        .as_array()
        .expect("an item list")
        .iter()
        .filter(|item| !always.iter().any(|name| item["subject"] == name.as_str()))
        .collect()
}

fn kinds(advice: &Value) -> Vec<&str> {
    items(advice)
        .iter()
        .map(|item| item["kind"].as_str().unwrap_or("none"))
        .collect()
}

/// The draft parses and passes the checks of the engine.
fn assert_valid_draft(draft: &Value) -> Experiment {
    let toon = draft.as_str().expect("a draft");
    let experiment = tumult_core::engine::parse_experiment(toon)
        .unwrap_or_else(|e| panic!("the draft parses ({e}):\n{toon}"));
    tumult_core::engine::validate_experiment(&experiment)
        .unwrap_or_else(|e| panic!("the draft validates ({e}):\n{toon}"));
    experiment
}

#[test]
fn a_deviated_run_gives_an_item_about_its_experiment() {
    let _catalog = catalog(&[]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[Run::new(
            "run-1",
            "Payments deviates",
            ExperimentStatus::Deviated,
            1,
        )],
    );

    let advice = advice(&path, |_| {});

    assert_eq!(kinds(&advice), ["failing"], "{advice:#}");
    let item = &items(&advice)[0];
    assert_eq!(item["subject"], "Payments deviates", "{item:#}");
    let title = item["title"].as_str().unwrap();
    assert!(title.contains("Payments deviates"), "{title}");
    assert!(title.contains("deviated"), "{title}");
    let rationale = item["rationale"].as_str().unwrap();
    assert!(
        rationale.contains("1 of its 1 judged runs failed"),
        "{rationale}"
    );
    assert!(
        item["next_step"].as_str().unwrap().contains("tumult run"),
        "{item:#}"
    );
    assert!(item["draft_toon"].is_null(), "a run again needs no draft");
}

#[test]
fn an_experiment_not_run_for_more_than_30_days_gives_a_stale_item() {
    let _catalog = catalog(&[]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[Run::new(
            "run-1",
            "Checkout soak",
            ExperimentStatus::Completed,
            40,
        )],
    );

    let advice = advice(&path, |_| {});

    assert_eq!(kinds(&advice), ["stale"], "{advice:#}");
    let item = &items(&advice)[0];
    assert_eq!(item["subject"], "Checkout soak", "{item:#}");
    assert!(
        item["title"].as_str().unwrap().contains("40 days"),
        "{item:#}"
    );
    let rationale = item["rationale"].as_str().unwrap();
    assert!(rationale.contains("40 days ago"), "{rationale}");
    assert!(rationale.contains("more than 30 days"), "{rationale}");
    assert!(item["draft_toon"].is_null(), "a run again needs no draft");
}

#[test]
fn a_store_whose_runs_are_recent_and_passed_has_no_item() {
    let _catalog = catalog(&[]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[Run::new(
            "run-1",
            "Checkout soak",
            ExperimentStatus::Completed,
            29,
        )],
    );
    inject_every_shipped_fault(&path);

    let advice = advice(&path, |_| {});

    assert!(
        advice["recommendations"].as_array().unwrap().is_empty(),
        "{advice:#}"
    );
    assert!(advice["draft_toon"].is_null(), "{advice:#}");
    let notes = advice["notes"].to_string();
    assert!(
        notes.contains("no untested action, failing experiment or stale experiment"),
        "{notes}"
    );
}

#[test]
fn the_last_judged_run_decides_whether_an_experiment_fails() {
    let _catalog = catalog(&[]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[
            Run::new("fixed-1", "Fixed since", ExperimentStatus::Failed, 3),
            Run::new("fixed-2", "Fixed since", ExperimentStatus::Completed, 2),
            Run::new("open-1", "Still broken", ExperimentStatus::Completed, 3),
            Run::new("open-2", "Still broken", ExperimentStatus::Failed, 2),
            Run::new("open-3", "Still broken", ExperimentStatus::Aborted, 1),
        ],
    );

    let advice = advice(&path, |_| {});

    assert_eq!(kinds(&advice), ["failing"], "{advice:#}");
    let item = &items(&advice)[0];
    assert_eq!(item["subject"], "Still broken", "{item:#}");
    let rationale = item["rationale"].as_str().unwrap();
    assert!(
        rationale.contains("1 of its 2 judged runs failed"),
        "{rationale}"
    );
}

#[test]
fn a_missing_store_is_an_error_and_not_advice() {
    let _catalog = catalog(&[]);
    let dir = tempfile::TempDir::new().unwrap();
    let missing = dir.path().join("nosuch.duckdb");
    let mut options = RecommendOptions::new(&missing);
    options.format = OutputFormat::Json;

    let err = recommend(&options).expect_err("a missing store is an error");

    let message = err.to_string();
    assert!(message.contains("no analytics store at"), "{message}");
    assert!(message.contains("nosuch.duckdb"), "{message}");
}

#[test]
fn the_model_label_is_put_in_the_output() {
    let _catalog = catalog(&[]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(dir.path(), &[]);

    let advice = advice(&path, |options| options.model = Some("m1".to_string()));

    assert_eq!(advice["model"], "m1", "{advice:#}");
}

#[test]
fn an_empty_store_says_so_with_one_item_to_run_a_first_experiment() {
    let _catalog = catalog(&[("ztest-plugin", &["never-run"])]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(dir.path(), &[]);

    let advice = advice(&path, |_| {});

    assert_eq!(kinds(&advice), ["first_run"], "{advice:#}");
    let item = &items(&advice)[0];
    assert!(
        item["rationale"].as_str().unwrap().contains("no runs"),
        "{item:#}"
    );
    assert!(
        item["next_step"].as_str().unwrap().contains("tumult run"),
        "{item:#}"
    );
    assert_valid_draft(&item["draft_toon"]);
    assert_eq!(advice["draft_toon"], item["draft_toon"], "{advice:#}");
    assert_eq!(advice["draft_valid"], true, "{advice:#}");
}

#[test]
fn an_untested_action_gives_an_item_with_a_draft_that_injects_it() {
    let _catalog = catalog(&[("ztest-plugin", &["covered-action", "uncovered-action"])]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(dir.path(), &[]);
    inject_every_shipped_fault(&path);
    inject(&path, "ztest-plugin", "covered-action");

    let advice = advice(&path, |_| {});

    assert_eq!(kinds(&advice), ["coverage_gap"], "{advice:#}");
    let item = &items(&advice)[0];
    assert_eq!(item["subject"], "ztest-plugin", "{item:#}");
    assert_eq!(item["plugins"], serde_json::json!(["ztest-plugin"]));
    assert_eq!(item["actions"], serde_json::json!(["uncovered-action"]));
    assert!(
        item["rationale"]
            .as_str()
            .unwrap()
            .contains("uncovered-action"),
        "{item:#}"
    );
    let draft = assert_valid_draft(&item["draft_toon"]);
    let Provider::Script {
        plugin, function, ..
    } = &draft.method[0].provider
    else {
        panic!("the draft injects a script action: {draft:?}");
    };
    assert_eq!(
        (plugin.as_str(), function.as_str()),
        ("ztest-plugin", "uncovered-action")
    );
    assert_eq!(advice["draft_toon"], item["draft_toon"], "{advice:#}");
    assert_eq!(advice["draft_valid"], true, "{advice:#}");
}

#[test]
fn no_draft_leaves_every_draft_out() {
    let _catalog = catalog(&[("ztest-plugin", &["uncovered-action"])]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[Run::new(
            "run-1",
            "Checkout",
            ExperimentStatus::Completed,
            1,
        )],
    );

    let advice = advice(&path, |options| options.include_draft = false);

    assert_eq!(kinds(&advice), ["coverage_gap"], "{advice:#}");
    assert!(items(&advice)[0]["draft_toon"].is_null(), "{advice:#}");
    assert!(advice["draft_toon"].is_null(), "{advice:#}");
    assert!(advice["draft_valid"].is_null(), "{advice:#}");
}

#[test]
fn items_rank_untested_actions_then_failures_then_stale_experiments() {
    let _catalog = catalog(&[("ztest-plugin", &["uncovered-action"])]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[
            Run::new("old-1", "Old checkout", ExperimentStatus::Completed, 45),
            Run::new("bad-1", "Broken payments", ExperimentStatus::Deviated, 1),
        ],
    );

    let advice = advice(&path, |_| {});

    assert_eq!(
        kinds(&advice),
        ["coverage_gap", "failing", "stale"],
        "{advice:#}"
    );
    let ranks: Vec<u64> = advice["recommendations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["rank"].as_u64())
        .collect();
    let count = u64::try_from(ranks.len()).unwrap();
    assert_eq!(ranks, (1..=count).collect::<Vec<_>>(), "{advice:#}");
}

#[test]
fn items_of_one_kind_rank_the_biggest_finding_first() {
    let _catalog = catalog(&[("alpha-plugin", &["one"]), ("beta-plugin", &["one", "two"])]);
    let dir = tempfile::TempDir::new().unwrap();
    let path = lake(
        dir.path(),
        &[
            Run::new("a-1", "A fails once", ExperimentStatus::Failed, 2),
            Run::new("b-1", "B fails twice", ExperimentStatus::Failed, 3),
            Run::new("b-2", "B fails twice", ExperimentStatus::Failed, 2),
            Run::new("c-1", "C stale 40 days", ExperimentStatus::Completed, 40),
            Run::new("d-1", "D stale 60 days", ExperimentStatus::Completed, 60),
        ],
    );

    let advice = advice(&path, |_| {});

    let subjects: Vec<&str> = items(&advice)
        .iter()
        .map(|item| item["subject"].as_str().unwrap_or("none"))
        .collect();
    assert_eq!(
        subjects,
        [
            "beta-plugin",
            "alpha-plugin",
            "B fails twice",
            "A fails once",
            "D stale 60 days",
            "C stale 40 days",
        ],
        "{advice:#}"
    );
}

#[test]
fn two_different_lakes_give_different_advice() {
    let _catalog = catalog(&[]);
    let first = tempfile::TempDir::new().unwrap();
    let second = tempfile::TempDir::new().unwrap();
    let deviated = lake(
        first.path(),
        &[Run::new("run-1", "Payments", ExperimentStatus::Deviated, 1)],
    );
    let stale = lake(
        second.path(),
        &[Run::new(
            "run-1",
            "Checkout",
            ExperimentStatus::Completed,
            50,
        )],
    );

    let one = advice(&deviated, |_| {});
    let other = advice(&stale, |_| {});

    assert_ne!(
        one["recommendations"], other["recommendations"],
        "{one:#}\n{other:#}"
    );
}
