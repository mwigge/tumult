//! Assembly of the heuristic recommendation context and its output.

use std::path::Path;

use crate::advice::Advice;
use crate::report::{heuristic_report, plugin_catalog};
use crate::types::{
    RecommendOptions, RecommendationContext, RecommendationDocument, RecommendationOutput,
};

pub(crate) fn build_context(store_path: &Path) -> RecommendationContext {
    let heuristic_report = heuristic_report(store_path);
    let plugin_catalog = plugin_catalog();
    let documents = vec![
        RecommendationDocument {
            id: "tumult-heuristics".to_string(),
            title: Some("Tumult heuristic recommendation context".to_string()),
            path: None,
            content: heuristic_report.clone(),
        },
        RecommendationDocument {
            id: "tumult-plugins".to_string(),
            title: Some("Tumult plugin catalog".to_string()),
            path: None,
            content: plugin_catalog.clone(),
        },
    ];
    RecommendationContext {
        heuristic_report,
        plugin_catalog,
        documents,
    }
}

/// The output for `options`: the items of `advice`, the model label, and
/// the draft of the first item that has one.
pub(crate) fn heuristic_output(
    options: &RecommendOptions,
    context: &RecommendationContext,
    advice: Advice,
) -> RecommendationOutput {
    let draft_toon = advice.items.iter().find_map(|item| item.draft_toon.clone());
    let mut notes = vec![
        "Used deterministic Tumult coverage and failure heuristics.".to_string(),
        context.document_summary(),
    ];
    notes.extend(advice.notes);
    RecommendationOutput {
        source: "heuristic-fallback".to_string(),
        model: options.model.clone(),
        goal: options.goal.clone(),
        recommendations: advice.items,
        draft_toon,
        draft_valid: None,
        draft_validation_error: None,
        notes,
        heuristic_context: context.heuristic_report.clone(),
    }
}
