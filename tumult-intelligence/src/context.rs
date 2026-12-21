//! Assembly of the heuristic recommendation context and its output.

use std::path::Path;

use crate::advice::Advice;
use crate::report::heuristic_report;
use crate::types::{RecommendOptions, RecommendationContext, RecommendationOutput};

/// The first note of the output: what the items come from.
pub(crate) const RULES_NOTE: &str = "These items come from rules over the store, not from a model.";

pub(crate) fn build_context(store_path: &Path) -> RecommendationContext {
    RecommendationContext {
        heuristic_report: heuristic_report(store_path),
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
    let mut notes = vec![RULES_NOTE.to_string()];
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
        candidates: Vec::new(),
        not_offered: Vec::new(),
        candidates_total: None,
        not_offered_total: None,
    }
}
