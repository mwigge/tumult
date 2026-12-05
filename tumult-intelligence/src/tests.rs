//! Test suite for the intelligence recommendation pipeline.

use std::path::PathBuf;

use crate::advice::{advice, Advice};
use crate::context::{build_context, heuristic_output};
use crate::findings::{experiment_findings, Failing, Findings, Gap, Stale, StoredRun};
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
    assert!(output
        .notes
        .iter()
        .any(|note| note.contains("deterministic Tumult coverage")));
    assert_eq!(
        output.notes.last().map(String::as_str),
        Some("A note of the advice")
    );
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

#[test]
fn the_next_step_of_a_gap_names_the_arguments_its_action_needs() {
    let findings = Findings {
        runs: 1,
        gaps: vec![
            Gap {
                plugin: "tumult-network".to_string(),
                actions: vec!["add-latency".to_string()],
            },
            Gap {
                plugin: "ztest-plugin".to_string(),
                actions: vec!["one".to_string(), "two".to_string()],
            },
        ],
        ..Findings::default()
    };

    let advice = advice(&findings, true);

    let steps: Vec<&str> = advice
        .items
        .iter()
        .map(|item| item.next_step.as_str())
        .collect();
    assert_eq!(
        steps,
        [
            "Write an experiment that injects tumult-network add-latency, set its target and \
             delay_ms, check it with `tumult validate`, then run it with `tumult run`.",
            "Write an experiment that injects ztest-plugin one, set its target, check it with \
             `tumult validate`, then run it with `tumult run`.",
        ]
    );
    let draft = advice.items[0].draft_toon.as_deref().expect("a draft");
    let experiment = tumult_core::engine::parse_experiment(draft).expect("the draft parses");
    tumult_core::engine::validate_experiment(&experiment).expect("the draft validates");
    assert_eq!(experiment.method[0].name, "add-latency");
    assert_eq!(experiment.rollbacks[0].name, "reset-tc");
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
