//! Top-level recommendation entry point and draft validation.

use std::time::{SystemTime, UNIX_EPOCH};

use tumult_core::engine::validate_experiment;

use crate::advice::advice;
use crate::context::{build_context, heuristic_output};
use crate::error::RecommendError;
use crate::findings::read_findings;
use crate::render::render_text;
use crate::types::{OutputFormat, RecommendOptions, RecommendationOutput};

/// Build the recommendations for the store of `options` and render them.
///
/// # Errors
///
/// Returns an error when the store does not exist or cannot be read, or
/// when JSON output serialization fails.
pub fn recommend(options: &RecommendOptions) -> Result<String, RecommendError> {
    render(&recommend_output(options)?, options.format)
}

/// Build the structured heuristic recommendation output (draft validated):
/// one item for each untested plugin, failing experiment and stale
/// experiment of the store, or one item to run a first experiment when the
/// store holds no runs.
///
/// This is the same pipeline as [`recommend`] without rendering, for callers
/// that post-process the output — e.g. the CLI's agent enhancement flow.
///
/// # Errors
///
/// Returns [`RecommendError::StoreNotFound`] when no store is at
/// `options.store_path`, and [`RecommendError::StoreRead`] when the store
/// cannot be opened or read.
pub fn recommend_output(
    options: &RecommendOptions,
) -> Result<RecommendationOutput, RecommendError> {
    let findings = read_findings(&options.store_path, now_ns())?;
    let advice = advice(&findings, options.include_draft);
    let context = build_context(&options.store_path);
    let mut result = heuristic_output(options, &context, advice);
    validate_draft(&mut result);
    with_candidates(&mut result, &options.store_path, options.limit);
    Ok(result)
}

/// Add the candidates of the generator for the registered definitions of
/// the store: at most `limit`, 10 when none is asked. A definition that
/// does not parse, or a lake the generator can not read, is named in the
/// notes. With no candidate and no limit asked, the output keeps the shape
/// it had before the generator: no list of faults not offered, no totals.
fn with_candidates(
    output: &mut RecommendationOutput,
    store_path: &std::path::Path,
    limit: Option<usize>,
) {
    let wanted = limit.unwrap_or(crate::generator::DEFAULT_LIMIT);
    match crate::generator::suggest(store_path, wanted) {
        Ok((generated, unreadable)) => {
            for definition in unreadable {
                output.notes.push(format!(
                    "The generator could not read the definition {definition}"
                ));
            }
            if generated.candidates.is_empty() && limit.is_none() {
                return;
            }
            output.candidates = generated.candidates;
            output.not_offered = generated.not_offered;
            output.candidates_total = Some(generated.candidates_total);
            output.not_offered_total = Some(generated.not_offered_total);
        }
        Err(e) => output
            .notes
            .push(format!("The generator gave no candidates: {e}")),
    }
}

/// Nanoseconds since the Unix epoch. A clock set before the epoch reads as
/// the epoch.
fn now_ns() -> i64 {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since_epoch.as_nanos()).unwrap_or(i64::MAX)
}

/// Render a recommendation output as text or pretty JSON.
///
/// # Errors
///
/// Returns an error only when JSON output serialization fails.
pub fn render(
    output: &RecommendationOutput,
    format: OutputFormat,
) -> Result<String, RecommendError> {
    match format {
        OutputFormat::Text => Ok(render_text(output)),
        OutputFormat::Json => Ok(serde_json::to_string_pretty(output)?),
    }
}

pub(crate) fn validate_draft(output: &mut RecommendationOutput) {
    let Some(draft) = output.draft_toon.as_ref() else {
        output.draft_valid = None;
        output.draft_validation_error = None;
        return;
    };
    match tumult_core::engine::parse_experiment(draft) {
        Ok(experiment) => match validate_experiment(&experiment) {
            Ok(()) => {
                output.draft_valid = Some(true);
                output.draft_validation_error = None;
            }
            Err(err) => {
                output.draft_valid = Some(false);
                output.draft_validation_error = Some(err.to_string());
            }
        },
        Err(err) => {
            output.draft_valid = Some(false);
            output.draft_validation_error = Some(err.to_string());
        }
    }
}
