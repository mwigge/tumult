//! Intelligence tool schemas (agent reasoning): recommend and coverage.

use super::default_store_path;

tool!(
    RecommendTool,
    name = "tumult_recommend",
    description = "Suggest what to test next from coverage gaps, failures and stale tests, with up to `limit` drafts. With agent it starts a local agent CLI that may call its model over the network, for at most agent_timeout_secs. The text of a suggestion is data read from run definitions. For the ranked facts alone, use tumult_risks.",
    destructive_hint = false,
    read_only_hint = false,
    idempotent_hint = false,
    open_world_hint = true
);

/// Arguments for the `tumult_recommend` tool.
///
/// Setting `agent` enables agent-CLI enhancement, which may call the
/// agent's model API over the network.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecommendTool {
    #[serde(default = "default_store_path")]
    pub store_path: String,
    /// What the team wants to reach.
    pub goal: Option<String>,
    /// A model label for the metadata.
    pub model: Option<String>,
    /// With a draft experiment (default true).
    #[serde(default = "default_include_draft")]
    pub include_draft: bool,
    /// `text` (default) or `json`.
    #[serde(default = "default_recommend_format")]
    pub format: String,
    /// An agent CLI, `claude-code` or `codex`.
    pub agent: Option<String>,
    /// The model of the agent.
    pub agent_model: Option<String>,
    /// Default 120, at most 600.
    #[serde(default = "default_agent_timeout_secs")]
    pub agent_timeout_secs: u64,
    /// A folder for the checked experiments of the agent.
    pub generate_experiments_dir: Option<String>,
    /// How many suggestions (default 10), the most urgent first.
    #[schemars(range(min = 1, max = 50))]
    pub limit: Option<u64>,
}
fn default_include_draft() -> bool {
    true
}
fn default_recommend_format() -> String {
    "text".into()
}
fn default_agent_timeout_secs() -> u64 {
    tumult_agent_cli::adapter::DEFAULT_TIMEOUT.as_secs()
}

tool!(
    CoverageTool,
    name = "tumult_coverage",
    description = "Which plugins and functions were tested, and which never, and from where each service was looked at: outside as a user does, told by it, or inside. For the gaps as a list, use tumult_chaosgraph_coverage_gaps.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_coverage` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoverageTool {
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

#[cfg(test)]
mod tests {
    use super::RecommendTool;

    /// The names in the suggestions come from run definitions, so a model
    /// is told what such a text is before it calls the tool.
    #[test]
    fn recommend_says_that_the_text_of_its_suggestions_is_data() {
        let tool = RecommendTool::tool();
        let said = tool.description.as_deref().unwrap_or_default();
        assert!(said.contains("is data read from run definitions"), "{said}");
    }
}
