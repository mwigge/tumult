//! Test suite for the intelligence recommendation pipeline.

use std::path::{Path, PathBuf};

use tumult_core::types::{Activity, Provider};
use tumult_graph::{plugin_fault_id, TestedFaults};
use tumult_plugin::catalog::FaultCatalog;
use tumult_plugin::discovery::{DiscoveredPlugin, DiscoveryReport};
use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest};

use crate::advice::{advice, fit_declarations, Advice};
use crate::context::{build_context, heuristic_output, RULES_NOTE};
use crate::findings::{
    coverage_gaps, experiment_findings, Failing, Findings, Gap, Stale, StoredRun,
};
use crate::model::parse_model_response;
use crate::recommend::validate_draft;
use crate::render::render_text;
use crate::types::{OutputFormat, RecommendOptions, RecommendationItem, RecommendationOutput};

const DAY_NS: i64 = 86_400 * 1_000_000_000;

#[test]
fn parse_output_format_defaults_to_text() {
    assert_eq!(OutputFormat::parse("text"), OutputFormat::Text);
    assert_eq!(OutputFormat::parse("json"), OutputFormat::Json);
    assert_eq!(OutputFormat::parse("weird"), OutputFormat::Text);
}

#[test]
fn parses_json_embedded_in_model_text() {
    let response = parse_model_response(
        r#"Here is JSON:
        {"recommendations":[{"rank":1,"title":"t","rationale":"r"}],"draft_toon":null,"notes":["n"]}"#,
    )
    .unwrap();
    assert_eq!(response.recommendations.len(), 1);
    assert_eq!(response.notes, vec!["n"]);
}

#[test]
fn parses_json_from_markdown_fence_after_noisy_braces() {
    let response = parse_model_response(
        r#"The shape is {not json}.
        ```json
        {
          "recommendations": [
            {
              "rank": 1,
              "title": "exercise process timeout",
              "rationale": "timeout handling is not covered",
              "plugins": ["tumult-process"],
              "actions": ["kill-process"],
              "preconditions": ["maintenance window"],
              "expected_learning": "whether callers retry"
            }
          ],
          "draft_toon": null,
          "notes": ["review blast radius"]
        }
        ```"#,
    )
    .unwrap();

    assert_eq!(response.recommendations[0].rank, 1);
    assert_eq!(response.recommendations[0].plugins, vec!["tumult-process"]);
    assert_eq!(
        response.recommendations[0].expected_learning.as_deref(),
        Some("whether callers retry")
    );
}

#[test]
fn rejects_model_json_without_recommendations() {
    let err = parse_model_response(r#"{"draft_toon":null,"notes":["empty"]}"#).unwrap_err();
    assert!(
        err.to_string().contains("recommendations"),
        "unexpected error: {err}"
    );
}

#[test]
fn heuristic_output_carries_the_goal_the_model_the_items_and_the_first_draft() {
    let options = RecommendOptions {
        store_path: PathBuf::from("/definitely/not/a/tumult/store.duckdb"),
        goal: Some("cover database failover".to_string()),
        model: Some("m1".to_string()),
        include_draft: true,
        format: OutputFormat::Json,
        limit: None,
    };
    let context = build_context(&options.store_path);
    let mut first = sample_item(1, None);
    first.title = "Without a draft".to_string();
    let second = sample_item(2, Some("title: second".to_string()));
    let advice = Advice {
        items: vec![first, second],
        notes: vec!["A note of the advice".to_string()],
    };

    let output = heuristic_output(&options, &context, advice);

    assert_eq!(output.source, "heuristic-fallback");
    assert_eq!(output.goal.as_deref(), Some("cover database failover"));
    assert_eq!(output.model.as_deref(), Some("m1"));
    assert_eq!(output.recommendations.len(), 2);
    assert_eq!(output.recommendations[0].title, "Without a draft");
    assert_eq!(output.draft_toon.as_deref(), Some("title: second"));
    assert_eq!(output.draft_valid, None);
    assert_eq!(output.notes, [RULES_NOTE, "A note of the advice"]);
}

#[test]
fn render_text_includes_recommendation_details_notes_and_valid_draft() {
    let draft = valid_process_draft();
    let mut output = sample_output(Some(draft.clone()));
    output.recommendations[0].draft_toon = Some(draft);
    validate_draft(&mut output);

    let text = render_text(&output);

    assert!(text.contains("Source: deterministic-recommender"));
    assert!(text.contains("Model: qwen"));
    assert!(text.contains("Goal: test retries"));
    assert!(text.contains("1. Kill a worker process"));
    assert!(text.contains("\n   Next step: Run it in a test window\n"));
    assert!(text.contains("Plugins: tumult-process"));
    assert!(text.contains("Actions: kill-process"));
    assert!(text.contains("Preconditions: maintenance window"));
    assert!(text.contains("Expected learning: retry behavior"));
    assert!(text.contains("\n   Draft: printed below\n"));
    assert!(text.contains("Draft TOON experiment validation: valid"));
    assert!(text.contains("Notes:"));
    assert!(text.contains("Keep scope narrow"));
}

#[test]
fn render_text_points_to_the_json_for_a_draft_it_does_not_print() {
    let mut output = sample_output(Some("title: first".to_string()));
    output.recommendations[0].draft_toon = Some("title: first".to_string());
    output.recommendations[0].next_step = String::new();
    output
        .recommendations
        .push(sample_item(2, Some("title: second".to_string())));

    let text = render_text(&output);

    assert!(text.contains("\n   Draft: printed below\n"), "{text}");
    assert!(
        text.contains("\n   Draft: in the JSON output (--format json)\n"),
        "{text}"
    );
    assert_eq!(text.matches("Next step:").count(), 1, "{text}");
}

#[test]
fn an_experiment_is_stale_only_after_more_than_30_days_without_a_run() {
    let now = 100 * DAY_NS;
    let runs = [
        stored_run("Exactly 30 days", "completed", now - 30 * DAY_NS),
        stored_run("A moment older", "completed", now - 30 * DAY_NS - 1),
        stored_run("Run again later", "completed", now - 90 * DAY_NS),
        stored_run("Run again later", "aborted", now - DAY_NS),
    ];

    let (failing, stale) = experiment_findings(&runs, now);

    assert!(failing.is_empty(), "{failing:?}");
    assert_eq!(
        stale,
        [Stale {
            title: "A moment older".to_string(),
            days: 30,
        }]
    );
}

#[test]
fn two_titles_that_clean_to_one_stay_two_items_and_the_raw_status_is_judged() {
    let now = 10 * DAY_NS;
    let runs = [
        stored_run("orders", "failed", now - 3 * DAY_NS),
        stored_run("orders\u{1b}[2J", "failed", now - 2 * DAY_NS),
        stored_run("ledger", "fail\u{7}ed", now - DAY_NS),
    ];

    let (failing, stale) = experiment_findings(&runs, now);

    assert_eq!(failing.len(), 2, "{failing:?}");
    assert!(failing.iter().all(|f| f.title == "orders"), "{failing:?}");
    assert!(stale.is_empty(), "{stale:?}");
}

#[test]
fn an_unknown_ending_neither_passes_nor_fails_an_experiment() {
    let now = 10 * DAY_NS;
    let runs = [
        stored_run("Broken", "Deviated", now - 3 * DAY_NS),
        stored_run("Broken", "no-such-ending", now - 2 * DAY_NS),
        stored_run("Broken", "interrupted", now - DAY_NS),
    ];

    let (failing, stale) = experiment_findings(&runs, now);

    assert_eq!(
        failing,
        [Failing {
            title: "Broken".to_string(),
            status: "deviated".to_string(),
            failed: 1,
            judged: 1,
        }]
    );
    assert!(stale.is_empty(), "{stale:?}");
}

/// A script plugin `name` in `root`: one script per `(action, text)`,
/// read as an admin plugin is read.
fn script_plugin(root: &Path, name: &str, actions: &[(&str, &str)]) -> DiscoveredPlugin {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    for (action, text) in actions {
        std::fs::write(folder.join(format!("{action}.sh")), text).unwrap();
    }
    let tree = tumult_plugin::tree::PluginTree::read(&folder).unwrap();
    DiscoveredPlugin {
        origin: tumult_plugin::discovery::PluginOrigin::Admin { folder },
        digest: tree.digest(),
        tree: std::sync::Arc::new(tree),
        manifest: ScriptPluginManifest {
            name: name.to_string(),
            version: "0.0.1".to_string(),
            description: "a plugin of the test".to_string(),
            actions: actions
                .iter()
                .map(|(action, _)| ScriptAction {
                    name: (*action).to_string(),
                    script: PathBuf::from(format!("{action}.sh")),
                    description: "an action of the test".to_string(),
                    arguments: Vec::new(),
                    programs: Vec::new(),
                    on_a_service: tumult_plugin::manifest::OnAService::default(),
                    entry_names: None,
                    docker_socket: false,
                })
                .collect(),
            probes: vec![],
        },
    }
}

/// `plugin` with no file `file` in its tree.
fn without(plugin: DiscoveredPlugin, file: &str) -> DiscoveredPlugin {
    let files = plugin
        .tree
        .files()
        .iter()
        .filter(|kept| kept.path != file)
        .cloned()
        .collect();
    let tree = tumult_plugin::tree::PluginTree::from_files(files, "");
    DiscoveredPlugin {
        digest: tree.digest(),
        tree: std::sync::Arc::new(tree),
        ..plugin
    }
}

/// The gap of the first action of `script`.
fn gap_of(script: &DiscoveredPlugin) -> Gap {
    Gap {
        plugin: script.manifest.name.clone(),
        actions: vec![script.manifest.actions[0].name.clone()],
        script: Some(script.clone()),
    }
}

/// The advice over one run and `gaps`, drafts on.
fn advice_of(gaps: Vec<Gap>) -> Advice {
    advice(
        &Findings {
            runs: 1,
            gaps,
            ..Findings::default()
        },
        true,
    )
}

/// The arguments of a script step, by name.
fn arguments_of(step: &Activity) -> Vec<(String, serde_json::Value)> {
    let Provider::Script { arguments, .. } = &step.provider else {
        panic!("a script step: {step:?}");
    };
    let mut pairs: Vec<(String, serde_json::Value)> = arguments
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs
}

#[test]
fn the_next_step_of_a_gap_names_the_arguments_its_script_reads() {
    let root = tempfile::tempdir().unwrap();
    let needs = script_plugin(
        root.path(),
        "needs",
        &[(
            "go",
            "#   TUMULT_PORT - port\nX=\"${TUMULT_HOST:?}\" Y=\"${TUMULT_KEY:?}\"\n",
        )],
    );
    let defaults = script_plugin(
        root.path(),
        "defaults",
        &[(
            "go",
            "X=\"${TUMULT_IFACE:-eth0}\" Y=\"${TUMULT_DELAY_MS:-1}\"\n",
        )],
    );
    let nothing = script_plugin(root.path(), "nothing", &[("go", "true\n")]);
    let unreadable = without(
        script_plugin(root.path(), "unreadable", &[("go", "true\n")]),
        "go.sh",
    );
    let native = Gap {
        plugin: "tumult-kubernetes".to_string(),
        actions: vec!["delete_pod".to_string()],
        script: None,
    };

    let advice = advice_of(vec![
        gap_of(&needs),
        gap_of(&defaults),
        gap_of(&nothing),
        gap_of(&unreadable),
        native,
    ]);

    let steps: Vec<&str> = advice
        .items
        .iter()
        .map(|item| item.next_step.as_str())
        .collect();
    assert_eq!(
        steps,
        [
            "Write an experiment that injects needs go. Its script runs on the host that runs \
             tumult and reads port, host, key. Set host, key: the draft gives each the value \
             demo-target. Check it with `tumult validate`, then run it with `tumult run`.",
            "Write an experiment that injects defaults go. Its script runs on the host that runs \
             tumult and reads iface, delay_ms. With none set, it uses the defaults of the \
             script. Check it with `tumult validate`, then run it with `tumult run`.",
            "Write an experiment that injects nothing go. Its script runs on the host that runs \
             tumult and reads no argument. Check it with `tumult validate`, then run it with \
             `tumult run`.",
            "Write an experiment that injects unreadable go. Its script could not be read, so \
             this names no argument. Check it with `tumult validate`, then run it with \
             `tumult run`.",
            "Write an experiment that injects tumult-kubernetes delete_pod with a native step. \
             A native plugin lists no arguments: its page in the plugin docs names them. Check \
             it with `tumult validate`, then run it with `tumult run`.",
        ]
    );
}

#[test]
fn a_draft_sets_the_arguments_its_script_needs_and_no_target() {
    let root = tempfile::tempdir().unwrap();
    let needs = script_plugin(
        root.path(),
        "needs",
        &[(
            "go",
            "X=\"${TUMULT_HOST:?}\" Y=\"${TUMULT_PORT:-1}\" Z=\"${TUMULT_TARGET:-}\"\n",
        )],
    );

    let advice = advice_of(vec![gap_of(&needs)]);

    let draft = advice.items[0].draft_toon.as_deref().expect("a draft");
    let experiment = tumult_core::engine::parse_experiment(draft).expect("the draft parses");
    tumult_core::engine::validate_experiment(&experiment).expect("the draft validates");
    assert_eq!(experiment.method[0].name, "go");
    assert_eq!(
        arguments_of(&experiment.method[0]),
        [("host".to_string(), serde_json::json!("demo-target"))]
    );
    assert!(experiment.rollbacks.is_empty(), "{experiment:?}");
}

#[test]
fn a_draft_rollback_sets_what_its_script_needs_and_what_the_method_set() {
    let root = tempfile::tempdir().unwrap();
    let network = script_plugin(
        root.path(),
        "tumult-network",
        &[
            (
                "add-latency",
                "X=\"${TUMULT_IFACE:?}\" Y=\"${TUMULT_DELAY_MS:-1}\"\n",
            ),
            (
                "reset-tc",
                "X=\"${TUMULT_IFACE:-eth0}\" Y=\"${TUMULT_TOKEN:?}\" Z=\"${TUMULT_OTHER:-x}\"\n",
            ),
        ],
    );

    let advice = advice_of(vec![gap_of(&network)]);

    let draft = advice.items[0].draft_toon.as_deref().expect("a draft");
    let experiment = tumult_core::engine::parse_experiment(draft).expect("the draft parses");
    assert_eq!(experiment.rollbacks.len(), 1, "{experiment:?}");
    assert_eq!(experiment.rollbacks[0].name, "reset-tc");
    assert_eq!(
        arguments_of(&experiment.rollbacks[0]),
        [
            ("iface".to_string(), serde_json::json!("demo-target")),
            ("token".to_string(), serde_json::json!("demo-target")),
        ]
    );
}

#[test]
fn a_draft_leaves_out_a_rollback_its_plugin_does_not_list() {
    let root = tempfile::tempdir().unwrap();
    let containers = script_plugin(
        root.path(),
        "tumult-containers",
        &[("stop-container", "X=\"${TUMULT_CONTAINER_ID:?}\"\n")],
    );

    let advice = advice_of(vec![gap_of(&containers)]);

    let draft = advice.items[0].draft_toon.as_deref().expect("a draft");
    let experiment = tumult_core::engine::parse_experiment(draft).expect("the draft parses");
    assert_eq!(experiment.method[0].name, "stop-container");
    assert!(experiment.rollbacks.is_empty(), "{experiment:?}");
}

#[test]
fn a_rollback_whose_script_cannot_be_read_leaves_the_draft_out_and_says_why() {
    let root = tempfile::tempdir().unwrap();
    let network = without(
        script_plugin(
            root.path(),
            "tumult-network",
            &[("add-latency", "true\n"), ("reset-tc", "true\n")],
        ),
        "reset-tc.sh",
    );

    let advice = advice_of(vec![gap_of(&network)]);

    assert!(advice.items[0].draft_toon.is_none(), "{advice:?}");
    assert!(
        advice.notes[0].starts_with("No draft for tumult-network: its script ")
            && advice.notes[0].contains("reset-tc.sh could not be read"),
        "{:?}",
        advice.notes
    );
}

#[test]
fn a_native_gap_has_no_draft_and_a_note_says_why() {
    let native = Gap {
        plugin: "tumult-kubernetes".to_string(),
        actions: vec!["delete_pod".to_string()],
        script: None,
    };

    let advice = advice_of(vec![native]);

    assert!(advice.items[0].draft_toon.is_none(), "{advice:?}");
    assert_eq!(
        advice.notes,
        [
            "No draft for tumult-kubernetes: a native plugin lists no arguments, so a draft \
          could not name its target"
        ]
    );
}

#[test]
fn the_hint_of_the_catalog_is_a_note_of_the_advice() {
    let findings = Findings {
        catalog_hint: Some("hint: no script plugin found in here".to_string()),
        ..Findings::default()
    };

    let advice = advice(&findings, false);

    assert_eq!(advice.notes, ["hint: no script plugin found in here"]);
}

#[test]
fn the_gaps_hold_the_untested_faults_of_script_and_native_plugins() {
    let root = tempfile::tempdir().unwrap();
    let script = script_plugin(
        root.path(),
        "aaa-script",
        &[("one", "true\n"), ("two", "true\n"), ("three", "true\n")],
    );
    let catalog = FaultCatalog::new(
        DiscoveryReport {
            plugins: vec![script.clone()],
            ..DiscoveryReport::default()
        },
        tumult_exec::native_registry(),
    );
    let tested = TestedFaults::from_fault_ids([plugin_fault_id("aaa-script", "two")]);

    let gaps = coverage_gaps(&catalog, &[script], &tested);

    let script_gap = gaps.iter().find(|g| g.plugin == "aaa-script").unwrap();
    assert_eq!(script_gap.actions, ["one", "three"]);
    assert!(script_gap.script.is_some());
    let kubernetes = gaps
        .iter()
        .find(|g| g.plugin == "tumult-kubernetes")
        .unwrap();
    assert!(kubernetes.script.is_none());
    assert!(kubernetes.actions.contains(&"delete_pod".to_string()));
    assert!(!kubernetes.actions.contains(&"pod_is_ready".to_string()));
    let sizes: Vec<usize> = gaps.iter().map(|g| g.actions.len()).collect();
    let mut sorted = sizes.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(sizes, sorted, "the most untested first");
}

fn stored_run(title: &str, status: &str, started_at_ns: i64) -> StoredRun {
    StoredRun {
        title: title.to_string(),
        status: status.to_string(),
        started_at_ns,
    }
}

fn sample_item(rank: usize, draft_toon: Option<String>) -> RecommendationItem {
    RecommendationItem {
        rank,
        title: "Kill a worker process".to_string(),
        rationale: "Process failure is not covered".to_string(),
        plugins: vec!["tumult-process".to_string()],
        actions: vec!["kill-process".to_string()],
        preconditions: vec!["maintenance window".to_string()],
        expected_learning: Some("retry behavior".to_string()),
        kind: "coverage_gap".to_string(),
        subject: Some("tumult-process".to_string()),
        next_step: "Run it in a test window".to_string(),
        draft_toon,
    }
}

#[test]
fn json_rendering_preserves_output_shape() {
    let output = sample_output(None);

    let rendered = serde_json::to_string_pretty(&output).unwrap();
    let value: serde_json::Value = serde_json::from_str(&rendered).unwrap();

    assert_eq!(value["source"], "deterministic-recommender");
    assert_eq!(value["model"], "qwen");
    assert_eq!(value["goal"], "test retries");
    assert_eq!(value["recommendations"][0]["rank"], 1);
    assert_eq!(
        value["recommendations"][0]["expected_learning"],
        "retry behavior"
    );
    assert!(value["draft_toon"].is_null());
    assert!(value["draft_valid"].is_null());
    assert_eq!(value["notes"][0], "Keep scope narrow");
    assert_eq!(value["heuristic_context"], "coverage summary");
}

#[test]
fn validate_draft_marks_decode_failures_invalid() {
    let mut output = sample_output(Some("this is not toon".to_string()));

    validate_draft(&mut output);

    assert_eq!(output.draft_valid, Some(false));
    assert!(output.draft_validation_error.is_some());
}

#[test]
fn validate_draft_marks_engine_validation_failures_invalid() {
    let mut output = sample_output(Some(
        "title: missing method\nmethod[0]:\nrollbacks[0]:\n".to_string(),
    ));

    validate_draft(&mut output);

    assert_eq!(output.draft_valid, Some(false));
    let err = output.draft_validation_error.unwrap_or_default();
    assert!(
        err.contains("method") || err.contains("Method"),
        "unexpected error: {err}"
    );
}

#[test]
fn validate_draft_clears_stale_state_when_draft_absent() {
    let mut output = sample_output(None);
    output.draft_valid = Some(false);
    output.draft_validation_error = Some("old error".to_string());

    validate_draft(&mut output);

    assert_eq!(output.draft_valid, None);
    assert_eq!(output.draft_validation_error, None);
}

fn sample_output(draft_toon: Option<String>) -> RecommendationOutput {
    RecommendationOutput {
        source: "deterministic-recommender".to_string(),
        model: Some("qwen".to_string()),
        goal: Some("test retries".to_string()),
        recommendations: vec![sample_item(1, None)],
        draft_toon,
        draft_valid: None,
        draft_validation_error: None,
        notes: vec!["Keep scope narrow".to_string()],
        heuristic_context: "coverage summary".to_string(),
        candidates: Vec::new(),
        not_offered: Vec::new(),
        candidates_total: None,
    }
}

fn valid_process_draft() -> String {
    r#"title: Process retry validation
description: Verify process execution path stays healthy

steady_state_hypothesis:
  title: Process provider works
  probes[1]:
    - name: echo-ready
      activity_type: probe
      provider:
        type: process
        path: echo
        arguments[1]: "ready"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "ready"

method[1]:
  - name: exercise-process-provider
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: "chaos"
      timeout_s: 5.0

rollbacks[1]:
  - name: verify-ready-after-action
    activity_type: probe
    provider:
      type: process
      path: echo
      arguments[1]: "ready"
      timeout_s: 5.0
    tolerance:
      type: regex
      pattern: "ready"
"#
    .to_string()
}

#[test]
fn the_plugin_catalog_of_the_agent_names_each_bundled_plugin_with_its_steps() {
    let catalog = crate::report::plugin_catalog();

    for plugin in tumult_plugin::discovery::bundled().plugins {
        let manifest = &plugin.manifest;
        assert!(
            catalog.contains(&format!("plugin: {}\n", manifest.name)),
            "{catalog}"
        );
        for action in &manifest.actions {
            assert!(
                catalog.contains(&format!("    - {}: {}\n", action.name, action.description)),
                "{catalog}"
            );
        }
    }
    assert!(catalog.contains("  actions:\n"), "{catalog}");
    assert!(catalog.contains("  probes:\n"), "{catalog}");
}

#[test]
fn a_draft_value_its_declaration_refuses_becomes_a_name_it_takes() {
    let postgres = tumult_plugin::discovery::bundled()
        .find("tumult-db-postgres")
        .cloned()
        .expect("the bundled plugin");
    let mut step = Activity {
        provider: Provider::Script {
            plugin: "tumult-db-postgres".into(),
            function: "kill-connections".into(),
            arguments: [
                ("pg_database".to_string(), serde_json::json!("demo-target")),
                ("pg_host".to_string(), serde_json::json!("demo-target")),
            ]
            .into_iter()
            .collect(),
            timeout_s: None,
        },
        ..Activity::default()
    };

    fit_declarations(&postgres, &mut step);

    let Provider::Script { arguments, .. } = &step.provider else {
        panic!("a script step");
    };
    assert_eq!(arguments["pg_database"], "demo_target");
    assert_eq!(arguments["pg_host"], "demo-target");
}

#[test]
fn a_draft_address_its_declaration_takes_is_a_documentation_address() {
    let kafka = tumult_plugin::discovery::bundled()
        .find("tumult-kafka")
        .cloned()
        .expect("the bundled plugin");
    let mut step = Activity {
        provider: Provider::Script {
            plugin: "tumult-kafka".into(),
            function: "partition-broker".into(),
            arguments: [("broker_ip".to_string(), serde_json::json!("demo-target"))]
                .into_iter()
                .collect(),
            timeout_s: None,
        },
        ..Activity::default()
    };

    fit_declarations(&kafka, &mut step);

    let Provider::Script { arguments, .. } = &step.provider else {
        panic!("a script step");
    };
    assert_eq!(arguments["broker_ip"], "192.0.2.10");
}

/// The draft step of `function` of the bundled plugin `plugin`, with
/// `demo-target` in each of `names`, after [`fit_declarations`].
fn fitted(
    plugin: &str,
    function: &str,
    names: &[&str],
) -> std::collections::HashMap<String, serde_json::Value> {
    let found = tumult_plugin::discovery::bundled()
        .find(plugin)
        .cloned()
        .expect("the bundled plugin");
    let mut step = Activity {
        provider: Provider::Script {
            plugin: plugin.into(),
            function: function.into(),
            arguments: names
                .iter()
                .map(|name| ((*name).to_string(), serde_json::json!("demo-target")))
                .collect(),
            timeout_s: None,
        },
        ..Activity::default()
    };
    fit_declarations(&found, &mut step);
    let Provider::Script { arguments, .. } = step.provider else {
        panic!("a script step");
    };
    arguments
}

#[test]
fn a_draft_value_fits_a_prefix_a_whole_number_a_choice_and_a_switch() {
    let key = fitted("tumult-db-redis", "set-key", &["key"]);
    let flush = fitted("tumult-db-redis", "flush-db", &["confirm", "redis_db"]);
    let topic = fitted("tumult-kafka", "create-topic", &["topic"]);
    let question = fitted("tumult-db-postgres", "query-scalar", &["question"]);

    assert_eq!(key["key"], "tumult:demo-target");
    // A switch is left off: the step does nothing until the operator
    // turns it on.
    assert_eq!(flush["confirm"], "false");
    assert_eq!(flush["redis_db"], "1");
    assert_eq!(topic["topic"], "tumult-demo-target");
    assert_eq!(question["question"], "select-one");
}

/// `plugin` with `declared` as the arguments its manifest declares for
/// `action`.
fn declaring(
    mut plugin: DiscoveredPlugin,
    action: &str,
    declared: &[tumult_plugin::manifest::ScriptArgument],
) -> DiscoveredPlugin {
    for candidate in &mut plugin.manifest.actions {
        if candidate.name == action {
            candidate.arguments = declared.to_vec();
        }
    }
    plugin
}

fn declared(
    name: &str,
    kind: tumult_plugin::manifest::ArgumentType,
    values: &[&str],
) -> tumult_plugin::manifest::ScriptArgument {
    tumult_plugin::manifest::ScriptArgument {
        name: name.to_string(),
        kind,
        required: true,
        default: None,
        pattern: None,
        min: None,
        max: None,
        values: values.iter().map(|value| (*value).to_string()).collect(),
        description: String::new(),
        target: None,
        reached_from: None,
        port_of: None,
        absent: None,
    }
}

#[test]
fn a_draft_rollback_sets_what_its_manifest_says_it_needs() {
    let root = tempfile::tempdir().unwrap();
    let network = script_plugin(
        root.path(),
        "tumult-network",
        &[
            ("add-latency", "X=\"${TUMULT_IFACE:?}\"\n"),
            (
                "reset-tc",
                "X=\"${TUMULT_IFACE:-eth0}\" Y=\"${TUMULT_TOKEN:-x}\"\n",
            ),
        ],
    );
    let text = tumult_plugin::manifest::ArgumentType::Text;
    let network = declaring(network, "reset-tc", &[declared("token", text, &[])]);

    let advice = advice_of(vec![gap_of(&network)]);

    let draft = advice.items[0].draft_toon.as_deref().expect("a draft");
    let experiment = tumult_core::engine::parse_experiment(draft).expect("the draft parses");
    assert_eq!(
        arguments_of(&experiment.rollbacks[0]),
        [
            ("iface".to_string(), serde_json::json!("demo-target")),
            ("token".to_string(), serde_json::json!("demo-target")),
        ]
    );
}

#[test]
fn a_rollback_a_person_must_fill_leaves_the_draft_out_and_says_why() {
    let root = tempfile::tempdir().unwrap();
    let network = script_plugin(
        root.path(),
        "tumult-network",
        &[
            ("add-latency", "X=\"${TUMULT_IFACE:?}\"\n"),
            ("reset-tc", "X=\"${TUMULT_CONFIRM:?}\"\n"),
        ],
    );
    let choice = tumult_plugin::manifest::ArgumentType::Choice;
    let network = declaring(
        network,
        "reset-tc",
        &[declared("confirm", choice, &["yes"])],
    );

    let advice = advice_of(vec![gap_of(&network)]);

    assert!(advice.items[0].draft_toon.is_none(), "{advice:?}");
    assert!(
        advice
            .notes
            .iter()
            .any(|note| note.contains("reset-tc needs confirm")),
        "{:?}",
        advice.notes
    );
}

#[test]
fn a_draft_number_its_declaration_bounds_is_the_least_it_takes() {
    let rehearsal = tumult_plugin::discovery::bundled()
        .find("tumult-rehearsal")
        .cloned()
        .expect("the bundled plugin");
    let mut step = Activity {
        provider: Provider::Script {
            plugin: "tumult-rehearsal".into(),
            function: "fill".into(),
            arguments: [
                ("area".to_string(), serde_json::json!("demo-target")),
                ("mebibytes".to_string(), serde_json::json!("demo-target")),
                ("name".to_string(), serde_json::json!("demo-target")),
            ]
            .into_iter()
            .collect(),
            timeout_s: None,
        },
        ..Activity::default()
    };

    fit_declarations(&rehearsal, &mut step);

    let Provider::Script { arguments, .. } = &step.provider else {
        panic!("a script step");
    };
    assert_eq!(arguments["mebibytes"], "1");
    assert_eq!(arguments["area"], "demo-target");
}

#[test]
fn an_action_a_person_must_confirm_gets_no_draft_and_a_note_why() {
    let postgres = tumult_plugin::discovery::bundled()
        .find("tumult-db-postgres")
        .cloned()
        .expect("the bundled plugin");
    let drop = Gap {
        plugin: "tumult-db-postgres".to_string(),
        actions: vec!["drop-database".to_string()],
        script: Some(postgres),
    };

    let advice = advice_of(vec![drop]);

    assert!(advice.items[0].draft_toon.is_none(), "{advice:?}");
    assert!(
        advice
            .notes
            .iter()
            .any(|note| note.contains("drop-database needs confirm")),
        "{:?}",
        advice.notes
    );
}
