//! MCP tool schema definitions and their default-value helpers.

use rmcp::model::JsonObject;
use schemars::generate::SchemaSettings;
use schemars::transform::RecursiveTransform;
use schemars::{JsonSchema, Schema};

/// Gives the arguments `$tool` of a tool the function `tool()`: the tool as
/// `tools/list` shows it, with its name, what it does and its hints.
macro_rules! tool {
    ($tool:ty, name = $name:literal, description = $description:literal, $($hint:ident = $value:literal),+ $(,)?) => {
        impl $tool {
            /// The tool as `tools/list` shows it.
            #[must_use]
            pub fn tool() -> rmcp::model::Tool {
                let mut hints = rmcp::model::ToolAnnotations::default();
                $(hints.$hint = Some($value);)+
                rmcp::model::Tool::new($name, $description, $crate::handler::schema::input_schema::<Self>())
                    .with_annotations(hints)
            }
        }
    };
}

mod agentic;
mod authoring;
mod autopilot;
mod chaosgraph;
mod core_tools;
mod drafts;
mod facts;
mod gameday;
mod intelligence;
mod manual;
mod requests;
mod topology;

pub use agentic::*;
pub use authoring::*;
pub use autopilot::*;
pub use chaosgraph::*;
pub use core_tools::*;
pub use drafts::*;
pub use facts::*;
pub use gameday::*;
pub use intelligence::*;
pub use manual::*;
pub use requests::*;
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

/// The JSON Schema (2020-12) of the arguments `T` of a tool: each argument
/// with its type and what it is for, and the ones a call can not leave out.
///
/// The details in [`UNLISTED`] stay out. The default of a store path is a
/// path of this host, which a client has no need to know.
pub(crate) fn input_schema<T: JsonSchema>() -> JsonObject {
    let settings = SchemaSettings::draft2020_12().with(|settings| {
        settings.meta_schema = None;
        settings.inline_subschemas = true;
    });
    let mut schema = settings
        .with_transform(RecursiveTransform(leave_out_unlisted))
        .into_generator()
        .into_root_schema_for::<T>();
    let schema = schema.ensure_object();
    // The name and the doc comment of the Rust type.
    schema.remove("title");
    schema.remove("description");
    // Some clients take no object without its properties.
    schema
        .entry("properties")
        .or_insert_with(|| JsonObject::new().into());
    std::mem::take(schema)
}

/// What the Rust types say about an argument and the list does not. An
/// unsigned type gives `minimum: 0`; a bound a field sets itself stays.
const UNLISTED: [&str; 3] = ["additionalProperties", "default", "format"];

fn leave_out_unlisted(schema: &mut Schema) {
    for key in UNLISTED {
        schema.remove(key);
    }
    if schema.get("minimum").and_then(serde_json::Value::as_f64) == Some(0.0) {
        schema.remove("minimum");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Arguments with a field of each JSON type, with and without a default.
    #[derive(serde::Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)] // only its schema is read
    struct SampleTool {
        /// What the sample is called.
        name: String,
        items: Vec<String>,
        part: SamplePart,
        #[serde(default = "default_store_path")]
        store_path: String,
        #[serde(default)]
        count: u64,
        #[serde(default)]
        labels: std::collections::HashMap<String, String>,
        note: Option<String>,
    }

    #[derive(serde::Deserialize, JsonSchema)]
    #[allow(dead_code)] // only its schema is read
    struct SamplePart {
        format: String,
    }

    tool!(
        SampleTool,
        name = "sample_tool",
        description = "A sample.",
        read_only_hint = true,
        open_world_hint = false
    );

    /// A tool without arguments.
    #[derive(JsonSchema)]
    struct EmptyTool {}

    #[test]
    fn a_tool_without_arguments_says_so() {
        assert_eq!(
            serde_json::Value::Object(input_schema::<EmptyTool>()),
            serde_json::json!({ "type": "object", "properties": {} })
        );
    }

    #[test]
    fn a_tool_is_listed_with_its_arguments_and_without_the_details_of_the_host() {
        let listed = serde_json::to_value(SampleTool::tool()).unwrap();
        assert_eq!(
            listed,
            serde_json::json!({
                "name": "sample_tool",
                "description": "A sample.",
                "annotations": { "readOnlyHint": true, "openWorldHint": false },
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "What the sample is called." },
                        "items": { "type": "array", "items": { "type": "string" } },
                        "part": {
                            "type": "object",
                            "properties": { "format": { "type": "string" } },
                            "required": ["format"],
                        },
                        "store_path": { "type": "string" },
                        "count": { "type": "integer" },
                        "labels": { "type": "object" },
                        "note": { "type": ["string", "null"] },
                    },
                    "required": ["name", "items", "part"],
                },
            })
        );
    }

    #[test]
    fn default_store_path_returns_non_empty_string() {
        // Verifies default_store_path() never silently produces an empty string.
        let path = default_store_path();
        assert!(!path.is_empty(), "default_store_path must not be empty");
    }

    #[test]
    fn the_limit_of_recommend_is_listed_with_its_bounds() {
        let schema = serde_json::Value::Object(input_schema::<RecommendTool>());

        let limit = &schema["properties"]["limit"];

        assert_eq!(limit["minimum"], 1, "{limit}");
        assert_eq!(limit["maximum"], 50, "{limit}");
        assert!(schema["properties"]["agent_timeout_secs"]
            .get("minimum")
            .is_none());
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
