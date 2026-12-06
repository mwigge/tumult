//! MCP tool schema definitions and their default-value helpers.

mod agentic;
mod authoring;
mod autopilot;
mod chaosgraph;
mod core_tools;
mod gameday;
mod intelligence;
mod manual;
mod topology;

pub use agentic::*;
pub use authoring::*;
pub use autopilot::*;
pub use chaosgraph::*;
pub use core_tools::*;
pub use gameday::*;
pub use intelligence::*;
pub use manual::*;
pub use topology::*;

/// Default page size for the paginating list tools (journals, experiments,
/// gamedays).
pub(crate) fn default_list_limit() -> u64 {
    100
}

/// Default persistent analytics store path, shared by every tool that reads
/// or writes the store.
pub(crate) fn default_store_path() -> String {
    let path = tumult_lake::AnalyticsStore::default_path()
        .unwrap_or_else(|_| std::path::PathBuf::from(".tumult/analytics.db"));
    path.to_str().map_or_else(
        || ".tumult/analytics.db".to_string(),
        std::string::ToString::to_string,
    )
}

/// `tool` with the `required` list of its input schema cut to the fields a
/// call to it cannot leave out.
///
/// The schema macro marks every field that is not an `Option` as required,
/// also a field with a serde default. So this asks serde: a field stays
/// required when the arguments `T` take fail to parse without it. When the
/// arguments do not parse even with every listed field, every field stays.
pub(crate) fn with_needed_fields<T: serde::de::DeserializeOwned>(
    mut tool: rust_mcp_sdk::schema::Tool,
) -> rust_mcp_sdk::schema::Tool {
    let listed = tool.input_schema.required.clone();
    let properties = tool.input_schema.properties.clone().unwrap_or_default();
    let parses_without = |left_out: &str| {
        let args: serde_json::Map<String, serde_json::Value> = listed
            .iter()
            .filter(|field| field.as_str() != left_out)
            .map(|field| {
                let kind = properties
                    .get(field)
                    .and_then(|property| property.get("type"))
                    .and_then(serde_json::Value::as_str);
                (field.clone(), sample_value(kind))
            })
            .collect();
        serde_json::from_value::<T>(serde_json::Value::Object(args)).is_ok()
    };
    tool.input_schema.required = listed
        .iter()
        .filter(|field| !parses_without(field))
        .cloned()
        .collect();
    tool
}

/// A value of the JSON Schema type `kind`, to fill a field with. The macro
/// types a map, such as the arguments of an action, as `unknown`.
fn sample_value(kind: Option<&str>) -> serde_json::Value {
    match kind {
        Some("integer" | "number") => serde_json::json!(0),
        Some("boolean") => serde_json::json!(false),
        Some("array") => serde_json::json!([]),
        Some("unknown") => serde_json::json!({}),
        _ => serde_json::json!("x"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Arguments with a field of each JSON type, with and without a default.
    #[rust_mcp_sdk::macros::mcp_tool(name = "sample_tool", description = "A sample.")]
    #[derive(Debug, serde::Deserialize, serde::Serialize, rust_mcp_sdk::macros::JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct SampleTool {
        name: String,
        items: Vec<String>,
        #[serde(default)]
        label: String,
        #[serde(default)]
        count: u64,
        #[serde(default)]
        ratio: f64,
        #[serde(default)]
        on: bool,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        labels: std::collections::HashMap<String, String>,
        note: Option<String>,
    }

    #[test]
    fn a_field_with_a_default_is_not_required() {
        let listed = SampleTool::tool();
        assert!(
            listed.input_schema.required.len() > 2,
            "the macro marks more"
        );

        let tool = with_needed_fields::<SampleTool>(listed);
        assert_eq!(tool.input_schema.required, ["name", "items"]);
    }

    /// Arguments that no filled-in value parses: a field of a closed set.
    #[rust_mcp_sdk::macros::mcp_tool(name = "closed_tool", description = "A closed set.")]
    #[derive(Debug, serde::Deserialize, serde::Serialize, rust_mcp_sdk::macros::JsonSchema)]
    struct ClosedTool {
        mode: Mode,
        #[serde(default)]
        count: u64,
    }

    #[derive(Debug, serde::Deserialize, serde::Serialize, rust_mcp_sdk::macros::JsonSchema)]
    enum Mode {
        On,
    }

    #[test]
    fn every_field_stays_required_when_no_filled_in_value_parses() {
        let tool = with_needed_fields::<ClosedTool>(ClosedTool::tool());
        assert_eq!(tool.input_schema.required, ["mode", "count"]);
    }

    #[test]
    fn default_store_path_returns_non_empty_string() {
        // Verifies default_store_path() never silently produces an empty string.
        let path = default_store_path();
        assert!(!path.is_empty(), "default_store_path must not be empty");
    }

    #[test]
    fn recommend_tool_preserves_legacy_store_path_only_args() {
        let args: RecommendTool = serde_json::from_value(serde_json::json!({
            "store_path": "/tmp/tumult.db"
        }))
        .unwrap();

        assert_eq!(args.store_path, "/tmp/tumult.db");
        assert_eq!(args.goal, None);
        assert_eq!(args.model, None);
        assert!(args.include_draft);
        assert_eq!(args.format, "text");
    }

    #[test]
    fn recommend_tool_accepts_expanded_args() {
        let args: RecommendTool = serde_json::from_value(serde_json::json!({
            "store_path": "/tmp/tumult.db",
            "goal": "prioritize payment-path resilience",
            "model": "qwen3",
            "include_draft": false,
            "format": "json"
        }))
        .unwrap();

        assert_eq!(
            args.goal.as_deref(),
            Some("prioritize payment-path resilience")
        );
        assert_eq!(args.model.as_deref(), Some("qwen3"));
        assert!(!args.include_draft);
        assert_eq!(args.format, "json");
    }

    #[test]
    fn recommend_tool_agent_params_default_to_off() {
        let args: RecommendTool = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(args.agent, None);
        assert_eq!(args.agent_model, None);
        assert_eq!(args.agent_timeout_secs, 120);
        assert_eq!(args.generate_experiments_dir, None);

        let args: RecommendTool = serde_json::from_value(serde_json::json!({
            "agent": "claude-code",
            "agent_model": "opus",
            "agent_timeout_secs": 30,
            "generate_experiments_dir": "generated",
        }))
        .unwrap();
        assert_eq!(args.agent.as_deref(), Some("claude-code"));
        assert_eq!(args.agent_model.as_deref(), Some("opus"));
        assert_eq!(args.agent_timeout_secs, 30);
        assert_eq!(args.generate_experiments_dir.as_deref(), Some("generated"));
    }

    #[test]
    fn report_tool_defaults_to_inline_json() {
        let args: ReportTool = serde_json::from_value(serde_json::json!({
            "journal_path": "journal.toon"
        }))
        .unwrap();
        assert_eq!(args.format, "json");
        assert_eq!(args.output_path, None);
    }

    #[test]
    fn trend_tool_defaults_to_resilience_score() {
        let args: TrendTool = serde_json::from_value(serde_json::json!({
            "journals_path": "journals"
        }))
        .unwrap();
        assert_eq!(args.metric, "resilience_score");
        assert_eq!(args.last, None);
        assert_eq!(args.target, None);
    }

    #[test]
    fn gameday_create_tool_requires_only_name_and_experiments() {
        let args: GameDayCreateTool = serde_json::from_value(serde_json::json!({
            "name": "drill",
            "experiments": ["a.toon", "b.toon"],
        }))
        .unwrap();
        assert_eq!(args.name, "drill");
        assert_eq!(args.experiments.len(), 2);
        assert_eq!(args.load_tool, None);
        assert_eq!(args.load_script, None);
        assert_eq!(args.load_vus, None);
        assert_eq!(args.framework, None);
    }

    #[test]
    fn run_experiment_tool_defaults_preserve_legacy_args() {
        // A 2.0.0-era call with only experiment_path must still deserialize,
        // defaulting to JSON output, ingestion enabled, and CLI journal naming.
        let args: RunExperimentTool = serde_json::from_value(serde_json::json!({
            "experiment_path": "exp.toon"
        }))
        .unwrap();
        assert_eq!(args.rollback_strategy, "on-deviation");
        assert_eq!(args.journal_path, None);
        assert!(!args.no_ingest);
        assert_eq!(args.format, "json");
        assert!(!args.store_path.is_empty());
    }

    #[test]
    fn read_journal_tool_defaults_to_full_json() {
        let args: ReadJournalTool = serde_json::from_value(serde_json::json!({
            "journal_path": "journal.toon"
        }))
        .unwrap();
        assert_eq!(args.format, "json");
        assert!(!args.summary);
    }

    #[test]
    fn list_journals_tool_accepts_path_and_legacy_directory_alias() {
        let args: ListJournalsTool =
            serde_json::from_value(serde_json::json!({ "path": "journals" })).unwrap();
        assert_eq!(args.path, "journals");

        // Old clients still send `directory`.
        let args: ListJournalsTool =
            serde_json::from_value(serde_json::json!({ "directory": "journals" })).unwrap();
        assert_eq!(args.path, "journals");
    }

    #[test]
    fn list_tools_pagination_defaults_to_first_hundred() {
        let args: ListJournalsTool =
            serde_json::from_value(serde_json::json!({ "path": "journals" })).unwrap();
        assert_eq!(args.limit, 100);
        assert_eq!(args.offset, 0);

        let args: ListExperimentsTool = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(args.limit, 100);
        assert_eq!(args.offset, 0);

        let args: GameDayListTool = serde_json::from_value(serde_json::json!({
            "limit": 7,
            "offset": 3,
        }))
        .unwrap();
        assert_eq!(args.limit, 7);
        assert_eq!(args.offset, 3);
    }

    #[test]
    fn agentic_smoke_tool_defaults_to_metadata_only_fixture() {
        let args: AgenticSmokeTool = serde_json::from_value(serde_json::json!({})).unwrap();

        assert_eq!(args.adapter, None);
        assert_eq!(args.scenario, "malformed-json-recovery");
        assert_eq!(args.fault, None);
        assert_eq!(args.contract, None);
    }

    #[test]
    fn agentic_smoke_tool_rejects_raw_payload_fields() {
        let err = serde_json::from_value::<AgenticSmokeTool>(serde_json::json!({
            "scenario": "malformed-json-recovery",
            "prompt": "customer secret"
        }))
        .expect_err("raw prompt fields must not be accepted");

        assert!(
            err.to_string().contains("unknown field"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn agentic_run_tool_defaults_and_rejects_raw_payload_fields() {
        let args: AgenticRunExperimentTool = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(args.adapter, None);
        assert_eq!(args.scenario, "malformed-json-recovery");

        let err = serde_json::from_value::<AgenticRunExperimentTool>(serde_json::json!({
            "scenario": "malformed-json-recovery",
            "completion": "raw model output"
        }))
        .expect_err("raw completion fields must not be accepted");

        assert!(
            err.to_string().contains("unknown field"),
            "unexpected error: {err}"
        );
    }
}
