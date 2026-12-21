//! Data types shared across the recommendation pipeline.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
}

impl OutputFormat {
    #[must_use]
    pub fn parse(value: &str) -> Self {
        if value.eq_ignore_ascii_case("json") {
            Self::Json
        } else {
            Self::Text
        }
    }
}

#[derive(Debug, Clone)]
pub struct RecommendOptions {
    pub store_path: std::path::PathBuf,
    pub goal: Option<String>,
    pub model: Option<String>,
    pub include_draft: bool,
    pub format: OutputFormat,
    /// How many suggested experiments to build, 1 to 50. `None` builds
    /// the default of 10.
    pub limit: Option<usize>,
}

impl RecommendOptions {
    #[must_use]
    pub fn new(store_path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            store_path: store_path.into(),
            goal: None,
            model: None,
            include_draft: true,
            format: OutputFormat::Text,
            limit: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecommendationItem {
    pub rank: usize,
    pub title: String,
    pub rationale: String,
    #[serde(default)]
    pub plugins: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub preconditions: Vec<String>,
    #[serde(default)]
    pub expected_learning: Option<String>,
    /// The finding the item comes from: `first_run`, `coverage_gap`,
    /// `failing` or `stale`.
    #[serde(default)]
    pub kind: String,
    /// The plugin or the experiment the item is about. None for a first
    /// run.
    #[serde(default)]
    pub subject: Option<String>,
    /// What to do next.
    #[serde(default)]
    pub next_step: String,
    /// A draft experiment in TOON, for an item that suggests a new
    /// experiment while drafts are on.
    #[serde(default)]
    pub draft_toon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecommendationOutput {
    pub source: String,
    pub model: Option<String>,
    pub goal: Option<String>,
    pub recommendations: Vec<RecommendationItem>,
    pub draft_toon: Option<String>,
    pub draft_valid: Option<bool>,
    pub draft_validation_error: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub heuristic_context: String,
    /// The experiments the generator suggests for the registered
    /// definitions of the store, each with why and a checked draft. Left
    /// out when there are none.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<crate::generator::Candidate>,
    /// The faults that fit a target and that the generator does not offer,
    /// each with the reason. Left out when there are none.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub not_offered: Vec<crate::generator::NotOffered>,
    /// How many faults a rule fired for, before the limit cut the list of
    /// candidates. Left out with the candidates.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub candidates_total: Option<usize>,
    /// How many faults are not offered, before the list was cut to 50.
    /// Left out with the candidates.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub not_offered_total: Option<usize>,
}

#[cfg(test)]
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ModelResponse {
    #[serde(default)]
    pub(crate) recommendations: Vec<RecommendationItem>,
    #[serde(default)]
    pub(crate) draft_toon: Option<String>,
    #[serde(default)]
    pub(crate) notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RecommendationContext {
    pub(crate) heuristic_report: String,
}
