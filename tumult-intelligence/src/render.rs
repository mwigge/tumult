//! Human-readable rendering of recommendation output.

use std::fmt::Write as _;

use crate::types::RecommendationOutput;

pub(crate) fn render_text(output: &RecommendationOutput) -> String {
    let mut text = String::new();
    writeln!(text, "=== Recommendations ===").ok();
    writeln!(text, "Source: {}", output.source).ok();
    if let Some(model) = &output.model {
        writeln!(text, "Model: {model}").ok();
    }
    if let Some(goal) = &output.goal {
        writeln!(text, "Goal: {goal}").ok();
    }
    writeln!(text).ok();

    for recommendation in &output.recommendations {
        writeln!(text, "{}. {}", recommendation.rank, recommendation.title).ok();
        writeln!(text, "   Rationale: {}", recommendation.rationale).ok();
        if !recommendation.next_step.is_empty() {
            writeln!(text, "   Next step: {}", recommendation.next_step).ok();
        }
        if !recommendation.plugins.is_empty() {
            writeln!(text, "   Plugins: {}", recommendation.plugins.join(", ")).ok();
        }
        if !recommendation.actions.is_empty() {
            writeln!(text, "   Actions: {}", recommendation.actions.join(", ")).ok();
        }
        if !recommendation.preconditions.is_empty() {
            writeln!(
                text,
                "   Preconditions: {}",
                recommendation.preconditions.join("; ")
            )
            .ok();
        }
        if let Some(learning) = &recommendation.expected_learning {
            writeln!(text, "   Expected learning: {learning}").ok();
        }
        if let Some(draft) = &recommendation.draft_toon {
            writeln!(text, "   Draft: {}", draft_place(output, draft)).ok();
        }
        writeln!(text).ok();
    }

    if let Some(draft) = &output.draft_toon {
        writeln!(
            text,
            "Draft TOON experiment validation: {}",
            match output.draft_valid {
                Some(true) => "valid",
                Some(false) => "invalid",
                None => "not checked",
            }
        )
        .ok();
        if let Some(err) = &output.draft_validation_error {
            writeln!(text, "Draft validation error: {err}").ok();
        }
        writeln!(text).ok();
        writeln!(text, "{draft}").ok();
    }

    render_candidates(&mut text, output);

    if !output.notes.is_empty() {
        writeln!(text).ok();
        writeln!(text, "Notes:").ok();
        for note in &output.notes {
            writeln!(text, "  - {note}").ok();
        }
    }

    text
}

/// The candidates of the generator: what each does, its fault and target, why, what it
/// proves and its tier. The drafts are in the JSON output.
pub(crate) fn render_candidates(text: &mut String, output: &RecommendationOutput) {
    if output.candidates.is_empty() {
        return;
    }
    writeln!(text).ok();
    writeln!(text, "=== Suggested experiments ===").ok();
    for (rank, candidate) in (1..).zip(&output.candidates) {
        writeln!(
            text,
            "{rank}. {}\n   {}\n   Test: {} on {}",
            candidate.summary.does, candidate.summary.passes, candidate.function, candidate.target
        )
        .ok();
        for fired in &candidate.why {
            writeln!(text, "   Why ({}): {}", fired.rule, fired.says).ok();
        }
        writeln!(text, "   Proves: {}", candidate.proves.hypothesis).ok();
        writeln!(text, "   Blast radius: {}", candidate.blast_radius).ok();
        writeln!(text, "   Tier: {}", candidate.tier.says).ok();
    }
    if let Some(total) = output.candidates_total {
        writeln!(
            text,
            "{} shown of {total} faults a rule fired for.",
            output.candidates.len()
        )
        .ok();
    }
    writeln!(text, "The draft of each is in the JSON output.").ok();
}

/// Where the text output shows the draft of an item: the first draft is
/// printed below the items, the others are in the JSON output.
fn draft_place(output: &RecommendationOutput, draft: &str) -> &'static str {
    if output.draft_toon.as_deref() == Some(draft) {
        return "printed below";
    }
    "in the JSON output (--format json)"
}
