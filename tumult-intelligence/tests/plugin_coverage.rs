//! Coverage-math test for the heuristic report with a controlled plugin
//! catalog.
//!
//! The catalog is the bundled plugins and the one admin plugin folder a
//! test writes, which the listings of the process show while the test
//! holds the shared environment guard.

use std::collections::HashMap;

use tumult_core::types::{
    Activity, ActivityResult, ActivityStatus, ActivityType, Experiment, ExperimentStatus, Journal,
    Provider, SpanId, TraceId,
};
use tumult_intelligence::heuristic_report;
use tumult_lake::AnalyticsStore;
use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest};

/// The listings show the plugin folders in a temp dir while it lives, and
/// the bundled plugins only again when it drops.
struct Listed {
    _env: tumult_test_utils::EnvGuard,
}

impl Drop for Listed {
    fn drop(&mut self) {
        tumult_plugin::discovery::set_listed_admin_folders(Vec::new());
    }
}

/// Let the listings show each plugin folder in `root` as it is now.
fn list_the_plugins_in(root: &std::path::Path, env: tumult_test_utils::EnvGuard) -> Listed {
    let admin = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|folder| {
            let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
            (folder, digest)
        })
        .collect();
    tumult_plugin::discovery::set_listed_admin_folders(admin);
    Listed { _env: env }
}

/// How many actions the bundled plugins have.
fn bundled_actions() -> usize {
    tumult_plugin::discovery::bundled()
        .plugins
        .iter()
        .map(|plugin| plugin.manifest.actions.len())
        .sum()
}

#[test]
fn coverage_counts_tested_actions_and_lists_only_untested_ones() {
    let plugin_root = tempfile::TempDir::new().unwrap();
    let env = tumult_test_utils::EnvGuard::lock();

    let manifest = ScriptPluginManifest {
        name: "ztest-plugin".to_string(),
        version: "0.0.1".to_string(),
        description: "synthetic plugin for coverage tests".to_string(),
        actions: vec![
            ScriptAction {
                name: "covered-action".to_string(),
                script: "covered.sh".into(),
                description: "already exercised".to_string(),
                arguments: Vec::new(),
                programs: Vec::new(),
                on_a_service: tumult_plugin::manifest::OnAService::default(),
                entry_names: None,
                docker_socket: false,
            },
            ScriptAction {
                name: "uncovered-action".to_string(),
                script: "uncovered.sh".into(),
                description: "never exercised".to_string(),
                arguments: Vec::new(),
                programs: Vec::new(),
                on_a_service: tumult_plugin::manifest::OnAService::default(),
                entry_names: None,
                docker_socket: false,
            },
        ],
        probes: vec![],
    };
    let plugin_dir = plugin_root.path().join("ztest-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toon"),
        tumult_core::toon::write(&manifest).expect("encode manifest"),
    )
    .unwrap();
    let _listed = list_the_plugins_in(plugin_root.path(), env);

    // History exercising exactly one of the two actions, through a step
    // whose name is not the name of the action: the plugin function counts.
    let definition = Experiment {
        title: "exercise covered action".into(),
        method: vec![Activity {
            name: "exercise-covered".into(),
            activity_type: ActivityType::Action,
            provider: Provider::Script {
                plugin: "ztest-plugin".into(),
                function: "covered-action".into(),
                arguments: HashMap::new(),
                timeout_s: None,
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let store_dir = tempfile::TempDir::new().unwrap();
    let store_path = store_dir.path().join("analytics.duckdb");
    {
        let store = AnalyticsStore::open(&store_path).expect("create store");
        let journal = Journal {
            target_version: None,
            target: None,
            experiment_title: "exercise covered action".into(),
            experiment_id: "exp-1".into(),
            status: ExperimentStatus::Completed,
            started_at_ns: 1_700_000_000_000_000_000,
            ended_at_ns: 1_700_000_060_000_000_000,
            duration_ms: 60_000,
            steady_state_before: None,
            steady_state_after: None,
            method_results: vec![ActivityResult {
                name: "exercise-covered".into(),
                activity_type: ActivityType::Action,
                status: ActivityStatus::Succeeded,
                started_at_ns: 1_700_000_000_000_000_000,
                duration_ms: 10,
                output: None,
                error: None,
                trace_id: TraceId("00000000000000000000000000000000".into()),
                span_id: SpanId("0000000000000000".into()),
            }],
            rollback_results: vec![],
            rollback_failures: 0,
            kind: tumult_core::types::TestKind::default(),
            objectives: None,
            probe_samples: vec![],
            estimate: None,
            baseline_result: None,
            during_result: None,
            post_result: None,
            load_result: None,
            analysis: None,
            regulatory: None,
            halt: None,
            blast_radius: None,
            slo_impacts: vec![],
            tool_policy: None,
            people: None,
            planned_outages: vec![],
            looks: None,
        };
        assert!(store
            .ingest_journal_with_experiment(&journal, Some(&definition))
            .expect("ingest"));
    }

    let report = heuristic_report(&store_path);

    let all = bundled_actions() + 2;
    #[allow(
        clippy::cast_precision_loss,
        reason = "the report rounds a small count the same way"
    )]
    let percent = 100.0 / all as f64;
    assert!(
        report.contains(&format!("Coverage: 1/{all} actions tested ({percent:.0}%)")),
        "tested action must count against the catalog: {report}"
    );
    assert!(
        report.contains(&format!("Untested actions ({}):", all - 1)),
        "every other action is untested: {report}"
    );
    // The list shows the first 15 untested actions, those of the bundled
    // plugins; the plugin of the test comes after them.
    assert!(
        !report.contains("- ztest-plugin::covered-action"),
        "tested actions must not be listed as untested: {report}"
    );
}

/// The report over an empty store and a catalog of one plugin with
/// `actions` actions, none of them tested.
fn report_of_untested_catalog(actions: usize) -> String {
    let plugin_root = tempfile::TempDir::new().unwrap();
    let env = tumult_test_utils::EnvGuard::lock();

    let manifest = ScriptPluginManifest {
        name: "ztest-plugin".to_string(),
        version: "0.0.1".to_string(),
        description: "synthetic plugin for coverage tests".to_string(),
        actions: (1..=actions)
            .map(|n| ScriptAction {
                name: format!("action-{n:02}"),
                script: format!("action-{n:02}.sh").into(),
                description: "never exercised".to_string(),
                arguments: Vec::new(),
                programs: Vec::new(),
                on_a_service: tumult_plugin::manifest::OnAService::default(),
                entry_names: None,
                docker_socket: false,
            })
            .collect(),
        probes: vec![],
    };
    let plugin_dir = plugin_root.path().join("ztest-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toon"),
        tumult_core::toon::write(&manifest).expect("encode manifest"),
    )
    .unwrap();
    let _listed = list_the_plugins_in(plugin_root.path(), env);

    let store_dir = tempfile::TempDir::new().unwrap();
    let store_path = store_dir.path().join("analytics.duckdb");
    drop(AnalyticsStore::open(&store_path).expect("create store"));
    heuristic_report(&store_path)
}

#[test]
fn the_report_lists_fifteen_untested_actions_and_counts_the_rest() {
    let bundled = bundled_actions();
    assert!(
        bundled > 15,
        "the bundled plugins have more than 15 actions"
    );
    let report = report_of_untested_catalog(2);
    let all = bundled + 2;

    assert!(
        report.contains(&format!("Untested actions ({all}):")),
        "{report}"
    );
    let listed = report
        .lines()
        .skip_while(|line| !line.starts_with("Untested actions"))
        .skip(1)
        .take_while(|line| line.trim_start().starts_with("- "))
        .count();
    assert_eq!(listed, 15, "{report}");
    assert!(
        report.contains(&format!("... and {} more", all - 15)),
        "{report}"
    );
}
