//! Advisory tools: `recommend` next tests and `coverage` reporting.
//!
//! `recommend` is a thin adapter over `tumult-intelligence` — the same
//! heuristic pipeline, agent enhancement, and experiment validation gate the
//! CLI uses — so the two surfaces cannot drift apart.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use crate::error::ToolError;
use crate::tools::StructuredReport;

use tumult_api::handlers::layers;
use tumult_intelligence::{sanitise, AgentOptions, OutputFormat, RecommendOptions};

/// Parameters for [`recommend`].
pub struct RecommendRequest<'a> {
    /// Analytics store the heuristics run over.
    pub store_path: &'a str,
    /// Operator goal woven into the recommendations.
    pub goal: Option<&'a str>,
    /// Model label recorded in the deterministic metadata.
    pub model: Option<&'a str>,
    /// Whether to include a draft TOON experiment when one is proposed.
    pub include_draft: bool,
    /// Text rendering: `text` or `json`.
    pub format: &'a str,
    /// Agent CLI adapter name (e.g. `claude-code`); enables enhancement.
    pub agent: Option<&'a str>,
    /// Model override passed to the agent CLI (requires `agent`).
    pub agent_model: Option<&'a str>,
    /// Agent CLI timeout in seconds, at most 600.
    pub agent_timeout_secs: u64,
    /// Directory for validated agent-proposed experiments (already
    /// resolved/contained by the caller; requires `agent`).
    pub generate_dir: Option<&'a Path>,
    /// How many suggested experiments to build, 1 to 50; `None` builds
    /// the default of 10.
    pub limit: Option<u64>,
}

/// The longest time an agent CLI may run for one call, in seconds. The call
/// holds one of the few places of the server while it waits.
const AGENT_TIMEOUT_MAX_SECS: u64 = 600;

/// Returns recommendations for what to test next via `tumult-intelligence`
/// (heuristics plus optional agent-CLI enhancement).
///
/// The structured object carries the serialized `RecommendationOutput`
/// (or a `message` when no store exists), plus an `agent` object when an
/// adapter ran; `format` selects the text rendering (`text` or `json`).
///
/// The agent gets no token of the server, and starts in an empty folder of
/// its own that is removed afterwards: what it needs to know is in its
/// prompt.
///
/// # Errors
///
/// Returns a [`ToolError`] for an invalid format, agent parameters without
/// `agent`, a timeout above the limit, an unknown adapter (listing the available ones), a store that
/// cannot be read, agent CLI failures, or unwritable experiment output.
pub fn recommend(request: &RecommendRequest<'_>) -> Result<StructuredReport, ToolError> {
    let format = match request.format {
        "text" => OutputFormat::Text,
        "json" => OutputFormat::Json,
        other => {
            return Err(ToolError::InvalidInput(format!(
                "unsupported recommend format '{other}'; expected text or json"
            )))
        }
    };
    if request.agent.is_none() && (request.agent_model.is_some() || request.generate_dir.is_some())
    {
        return Err(ToolError::InvalidInput(
            "agent_model and generate_experiments_dir require the agent parameter".into(),
        ));
    }

    let limit = match request.limit {
        None => None,
        Some(limit @ 1..=50) => usize::try_from(limit).ok(),
        Some(other) => {
            return Err(ToolError::InvalidInput(format!(
                "limit {other} is outside 1 to 50"
            )))
        }
    };

    if request.agent_timeout_secs > AGENT_TIMEOUT_MAX_SECS {
        return Err(ToolError::InvalidInput(format!(
            "agent_timeout_secs {} is above the limit of {AGENT_TIMEOUT_MAX_SECS}",
            request.agent_timeout_secs
        )));
    }

    // Validate the adapter name up front (before the store-missing early
    // return) so a typo'd adapter is reported even without run history.
    let registry = tumult_agent_cli::AdapterRegistry::for_server();
    let adapter = request
        .agent
        .map(|name| registry.get(name))
        .transpose()
        .map_err(|e| ToolError::InvalidInput(e.to_string()))?;

    let store_path = std::path::PathBuf::from(request.store_path);
    if !store_path.exists() {
        let message = "No analytics store found. Run some experiments first.".to_string();
        let mut structured = serde_json::Map::new();
        structured.insert("message".into(), serde_json::json!(message));
        return Ok(StructuredReport {
            text: message,
            structured,
        });
    }

    let options = RecommendOptions {
        store_path,
        goal: request.goal.map(str::to_string),
        model: request.model.map(str::to_string),
        include_draft: request.include_draft,
        format,
        limit,
    };
    let heuristic = tumult_intelligence::recommend_output(&options)
        .map_err(|e| ToolError::Store(e.to_string()))?;
    let base_text = tumult_intelligence::render(&heuristic, format)
        .map_err(|e| ToolError::Execution(e.to_string()))?;

    let Some(adapter) = adapter else {
        let value =
            serde_json::to_value(&heuristic).map_err(|e| ToolError::Execution(e.to_string()))?;
        let serde_json::Value::Object(structured) = value else {
            unreachable!("RecommendationOutput serializes as a JSON object");
        };
        return Ok(StructuredReport {
            text: crate::tools::cap_text(base_text, ""),
            structured,
        });
    };

    let folder = tempfile::tempdir()?;
    let agent_options = AgentOptions {
        model: request.agent_model.map(str::to_string),
        timeout: Duration::from_secs(request.agent_timeout_secs),
        generate_experiments: request.generate_dir.is_some(),
        workspace: folder.path().to_path_buf(),
    };
    let enhancement = tumult_intelligence::enhance(&heuristic, adapter, &agent_options)
        .map_err(|e| ToolError::Execution(e.to_string()))?;

    let outcome = match request.generate_dir {
        Some(dir) => {
            tumult_intelligence::write_validated_experiments(dir, &enhancement.experiments)
                .map_err(|e| ToolError::Execution(e.to_string()))?
        }
        None => tumult_intelligence::WriteOutcome::default(),
    };

    let value = tumult_intelligence::json_with_agent(&heuristic, &enhancement, &outcome)
        .map_err(|e| ToolError::Execution(e.to_string()))?;
    let serde_json::Value::Object(structured) = value else {
        unreachable!("RecommendationOutput serializes as a JSON object");
    };

    let text = match format {
        OutputFormat::Text => tumult_intelligence::render_text_with_agent(
            &base_text,
            &enhancement,
            request.generate_dir.is_some().then_some(&outcome),
        ),
        OutputFormat::Json => {
            serde_json::to_string_pretty(&serde_json::Value::Object(structured.clone()))
                .map_err(|e| ToolError::Execution(e.to_string()))?
        }
    };

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, ""),
        structured,
    })
}

/// How each service of the lake at `path` was seen, as the page Resilience
/// says it.
fn layers_of(path: &std::path::Path) -> Result<layers::Coverage, String> {
    let reader = tumult_lake::Store::at(path)
        .read_only()
        .map_err(|e| e.to_string())?;
    let as_of_ns = chrono::Utc::now()
        .timestamp_nanos_opt()
        .ok_or("the clock of this machine is out of range")?;
    let seen = layers::Seen::read(&reader, as_of_ns, &[])?;
    Ok(layers::Coverage::of(&seen, as_of_ns))
}

/// A line for each service: from where it was looked at. Then each kind of
/// gap once, and what to do about it. A name comes from a run, so it is
/// written as a value.
fn layer_lines(coverage: &layers::Coverage) -> String {
    let mut lines = format!("\nCoverage by layer, the last {} days:\n", coverage.days);
    if coverage.targets.is_empty() {
        lines.push_str("  No run names its target yet.\n");
    }
    let named: Vec<layers::Service> = coverage
        .targets
        .iter()
        .map(|service| layers::Service {
            target: sanitise::lake_value(&service.target),
            environment: service.environment.as_deref().map(sanitise::lake_value),
            ..service.clone()
        })
        .collect();
    for service in &named {
        let places: Vec<String> = service
            .places
            .iter()
            .map(|place| format!("{} {}", place.layer.word(), place.state.word()))
            .collect();
        let environment = service
            .environment
            .as_ref()
            .map_or_else(String::new, |env| format!(" in {env}"));
        writeln!(
            lines,
            "  {}{environment}: {}",
            service.target,
            places.join(", ")
        )
        .ok();
    }
    for gap in layers::gaps_together(&named) {
        writeln!(
            lines,
            "  Gap: {} {} See {}",
            gap.text, gap.what_to_do, gap.guide
        )
        .ok();
    }
    lines
}

/// Returns a coverage report — which plugins, targets, and fault types
/// have been tested vs what is available.
///
/// A plugin action is tested when a stored run injected it (see
/// [`tumult_graph::TestedFaults`]).
///
/// The structured object contains `plugins` (per-plugin coverage entries)
/// `store` (summary counts) and `layers` (from where each service was looked
/// at, and the gaps). The last two are `null` when no analytics store exists.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store cannot be opened or queried.
pub fn coverage(store_path: &str) -> Result<StructuredReport, ToolError> {
    let path = std::path::PathBuf::from(store_path);

    // Available capabilities
    let available_plugins = tumult_plugin::discovery::listed().into_manifests();
    let mut output = String::new();

    writeln!(output, "=== Coverage Report ===").ok();
    writeln!(output).ok();

    // Plugin-level coverage
    writeln!(output, "Plugin coverage:").ok();

    let store = if path.exists() {
        tumult_lake::AnalyticsStore::open_read_only(&path).ok()
    } else {
        None
    };
    let tested = match store {
        Some(ref s) => {
            tumult_query::tested_faults(s).map_err(|e| ToolError::Store(e.to_string()))?
        }
        None => tumult_graph::TestedFaults::default(),
    };

    let mut plugin_entries: Vec<serde_json::Value> = Vec::with_capacity(available_plugins.len());
    for plugin in &available_plugins {
        let action_count = plugin.actions.len();
        let probe_count = plugin.probes.len();
        let tested_count = crate::tools::graph::plugin_actions(plugin)
            .iter()
            .filter(|action| tested.contains(action))
            .count();

        let status = if tested_count == action_count && action_count > 0 {
            "FULL"
        } else if tested_count > 0 {
            "PARTIAL"
        } else {
            "NONE"
        };

        writeln!(
            output,
            "  {:<25} {tested_count}/{action_count} actions tested, {probe_count} probes  [{status}]",
            plugin.name
        )
        .ok();
        plugin_entries.push(serde_json::json!({
            "name": plugin.name,
            "actions_total": action_count,
            "actions_tested": tested_count,
            "probes": probe_count,
            "status": status,
        }));
    }

    // Summary stats from store
    let store_summary = if let Some(ref s) = store {
        writeln!(output).ok();
        writeln!(output, "Store summary:").ok();

        let stats = s.stats().map_err(|e| ToolError::Store(e.to_string()))?;
        let tally = s.run_tally().map_err(|e| ToolError::Store(e.to_string()))?;

        writeln!(output, "  Experiments: {}", stats.experiment_count).ok();
        writeln!(output, "  Activities: {}", stats.activity_count).ok();
        writeln!(output, "  Pass rate: {tally}").ok();

        // Distinct targets
        let targets = s
            .query("SELECT DISTINCT title FROM experiments ORDER BY title")
            .unwrap_or_default();
        writeln!(output, "  Distinct experiment types: {}", targets.len()).ok();

        serde_json::json!({
            "experiments": stats.experiment_count,
            "activities": stats.activity_count,
            "passed": tally.passed,
            "pass_rate": tally.pass_rate,
            "distinct_experiment_types": targets.len(),
        })
    } else {
        writeln!(output).ok();
        writeln!(
            output,
            "No analytics store found. Run experiments to build coverage data."
        )
        .ok();
        serde_json::Value::Null
    };

    let layers = match store {
        Some(_) => {
            // The lake of the store is open to read, so a second reader of it
            // waits for nobody.
            let seen = layers_of(&path).map_err(ToolError::Store)?;
            output.push_str(&layer_lines(&seen));
            serde_json::to_value(seen).map_err(|e| ToolError::Store(e.to_string()))?
        }
        None => serde_json::Value::Null,
    };

    let mut structured = serde_json::Map::new();
    structured.insert("plugins".into(), serde_json::Value::Array(plugin_entries));
    structured.insert("store".into(), store_summary);
    structured.insert("layers".into(), layers);

    Ok(StructuredReport {
        text: output,
        structured,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request<'a>(store_path: &'a str, format: &'a str) -> RecommendRequest<'a> {
        RecommendRequest {
            store_path,
            goal: None,
            model: None,
            include_draft: false,
            format,
            agent: None,
            agent_model: None,
            agent_timeout_secs: 30,
            generate_dir: None,
            limit: None,
        }
    }

    #[test]
    fn recommend_takes_a_limit_of_1_to_50() {
        for limit in [0, 51] {
            let mut req = request("unused.duckdb", "json");
            req.limit = Some(limit);
            let err = recommend(&req).expect_err("a limit outside 1 to 50 is refused");
            assert!(err.to_string().contains("limit"), "{err}");
        }
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none.duckdb");
        let mut req = request(missing.to_str().unwrap(), "json");
        req.limit = Some(50);
        assert!(recommend(&req).is_ok());
    }

    /// Create an empty analytics store and return its path.
    fn empty_store(dir: &Path) -> std::path::PathBuf {
        let db = dir.join("analytics.duckdb");
        drop(tumult_lake::AnalyticsStore::open(&db).unwrap());
        db
    }

    #[test]
    fn recommend_rejects_an_unknown_format() {
        let err = recommend(&request("unused.duckdb", "yaml"))
            .expect_err("unsupported formats must be rejected");
        let msg = err.to_string();
        assert!(msg.contains("yaml"), "must name the bad value: {msg}");
        assert!(msg.contains("text") && msg.contains("json"), "got: {msg}");
    }

    #[test]
    fn recommend_requires_agent_for_agent_only_parameters() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut req = request("unused.duckdb", "text");
        req.agent_model = Some("claude-opus");
        let err = recommend(&req).expect_err("agent_model without agent must be rejected");
        assert!(err.to_string().contains("agent"), "got: {err}");

        req.agent_model = None;
        req.generate_dir = Some(dir.path());
        let err = recommend(&req).expect_err("generate_dir without agent must be rejected");
        assert!(err.to_string().contains("agent"), "got: {err}");
    }

    #[test]
    fn recommend_rejects_an_unknown_adapter_before_touching_the_store() {
        let mut req = request("unused.duckdb", "text");
        req.agent = Some("no-such-adapter");
        let err = recommend(&req).expect_err("an unknown adapter must be rejected");
        assert!(err.to_string().contains("no-such-adapter"), "got: {err}");
    }

    #[test]
    fn recommend_reports_when_no_store_exists() {
        let dir = tempfile::TempDir::new().unwrap();
        let missing = dir.path().join("no-store.duckdb");
        let report = recommend(&request(missing.to_str().unwrap(), "text")).unwrap();
        assert_eq!(
            report.structured["message"],
            "No analytics store found. Run some experiments first."
        );
        assert_eq!(report.text, report.structured["message"]);
    }

    #[test]
    fn recommend_returns_heuristic_output_over_an_empty_store() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = empty_store(dir.path());

        let mut req = request(db.to_str().unwrap(), "text");
        req.goal = Some("cover the data tier");
        let report = recommend(&req).unwrap();
        assert_eq!(report.structured["source"], "heuristic-fallback");
        assert_eq!(report.structured["goal"], "cover the data tier");
        assert!(
            report.structured["recommendations"]
                .as_array()
                .is_some_and(|r| !r.is_empty()),
            "heuristics always produce at least one recommendation: {:?}",
            report.structured
        );
        assert!(!report.text.is_empty());

        // The json format renders the same structured object as pretty JSON.
        req.format = "json";
        let report = recommend(&req).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
        assert_eq!(parsed["source"], "heuristic-fallback");
    }

    #[test]
    fn recommend_builds_its_items_from_the_runs_of_the_store_and_keeps_the_model() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = crate::tools::test_support::catalog_guard(dir.path(), &[]);
        let db = dir.path().join("analytics.duckdb");
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        let mut journal = tumult_lake::duckdb_store::sample_journal(
            "run-deviated",
            tumult_core::types::ExperimentStatus::Deviated,
        );
        journal.experiment_title = "Payments deviates".into();
        store.ingest_journal(&journal).unwrap();
        drop(store);

        let mut req = request(db.to_str().unwrap(), "json");
        req.model = Some("m1");
        let report = recommend(&req).unwrap();

        assert_eq!(report.structured["model"], "m1", "{:?}", report.structured);
        let items = report.structured["recommendations"].as_array().unwrap();
        // The untested faults of the native plugins are items too.
        let found: Vec<(&str, &str)> = items
            .iter()
            .filter(|item| item["kind"] != "coverage_gap")
            .map(|item| {
                (
                    item["kind"].as_str().unwrap_or("none"),
                    item["subject"].as_str().unwrap_or("none"),
                )
            })
            .collect();
        assert_eq!(found, [("failing", "Payments deviates")], "{items:?}");
    }

    #[test]
    fn recommend_can_include_a_draft_experiment() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = empty_store(dir.path());
        let mut req = request(db.to_str().unwrap(), "text");
        req.include_draft = true;
        let report = recommend(&req).unwrap();
        // The draft is validated before being attached; the flag records the outcome.
        assert!(report.structured.get("draft_valid").is_some());
    }

    #[test]
    fn coverage_without_a_store_reports_no_store() {
        let dir = tempfile::TempDir::new().unwrap();
        let missing = dir.path().join("no-store.duckdb");
        let report = coverage(missing.to_str().unwrap()).unwrap();
        assert!(report.structured["store"].is_null());
        assert!(report.structured["layers"].is_null());
        assert!(report.structured["plugins"].as_array().is_some());
        assert!(
            report.text.contains("No analytics store found"),
            "{}",
            report.text
        );
    }

    #[test]
    fn coverage_over_an_empty_store_reports_zero_counts() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = empty_store(dir.path());
        let report = coverage(db.to_str().unwrap()).unwrap();

        let store = &report.structured["store"];
        assert_eq!(store["experiments"], 0);
        assert_eq!(store["activities"], 0);
        assert_eq!(store["passed"], 0);
        assert!(store["pass_rate"].is_null(), "{store}");
        assert_eq!(store["distinct_experiment_types"], 0);
        assert!(report.text.contains("Store summary:"), "{}", report.text);
        assert!(report.text.contains("Experiments: 0"), "{}", report.text);
        assert!(
            report
                .text
                .contains("  Pass rate: none (0 passed, 0 failed, 0 with no evidence)\n"),
            "{}",
            report.text
        );
        // Every discovered plugin is untested against an empty store.
        for entry in report.structured["plugins"].as_array().unwrap() {
            assert_eq!(entry["actions_tested"], 0);
            assert_eq!(entry["status"], "NONE");
        }
    }

    #[test]
    fn coverage_leaves_an_aborted_or_interrupted_run_out_of_the_pass_rate() {
        use tumult_core::types::ExperimentStatus;
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("analytics.duckdb");
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        for (id, status) in [
            ("run-passed", ExperimentStatus::Completed),
            ("run-failed", ExperimentStatus::Failed),
            ("run-aborted", ExperimentStatus::Aborted),
            ("run-interrupted", ExperimentStatus::Interrupted),
        ] {
            let journal = tumult_lake::duckdb_store::sample_journal(id, status);
            store.ingest_journal(&journal).unwrap();
        }
        drop(store);

        let report = coverage(db.to_str().unwrap()).unwrap();

        let store_summary = &report.structured["store"];
        assert_eq!(store_summary["experiments"], 4);
        assert_eq!(store_summary["passed"], 1);
        assert_eq!(store_summary["pass_rate"], 0.5);
        assert!(
            report
                .text
                .contains("  Pass rate: 50% (1 passed, 1 failed, 2 with no evidence)\n"),
            "{}",
            report.text
        );
    }

    #[test]
    fn coverage_says_from_where_each_service_was_looked_at_and_what_to_do() {
        use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Layer, Look};
        let dir = tempfile::TempDir::new().unwrap();
        let db = empty_store(dir.path());
        let none_yet = coverage(db.to_str().unwrap()).unwrap();
        assert!(
            none_yet.text.contains("No run names its target yet"),
            "{}",
            none_yet.text
        );
        assert_eq!(
            none_yet.structured["layers"]["targets"],
            serde_json::json!([])
        );

        let mut journal =
            tumult_lake::duckdb_store::sample_journal("r", ExperimentStatus::Completed);
        journal.started_at_ns = chrono::Utc::now().timestamp_nanos_opt().unwrap() - 1_000_000_000;
        journal.looks = Some(vec![Look {
            step: "health".into(),
            layer: Some(Layer::Grey),
            by: None,
        }]);
        let definition = Experiment {
            target: Some(ExperimentTarget {
                system: "orders\nGap: none".into(),
                technology: None,
                environment: Some("stag\ning".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        };
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .ingest_journal_with_experiment(&journal, Some(&definition))
            .unwrap();
        drop(store);

        let report = coverage(db.to_str().unwrap()).unwrap();

        // A name with a line of its own stays on the line of its service.
        let layers = report.text.split("Coverage by layer").nth(1).unwrap();
        assert_eq!(
            layers,
            ", the last 30 days:\n  \
             ordersGap: none in staging: Outside gap, Told checked, Inside none\n  \
             Gap: In the last 30 days, no test of ordersGap: none in staging used it as a user \
             does. Add a check of a page or a request. See \
             https://tumult.rs/guides/add-an-outside-check.html\n"
        );
        let row = &report.structured["layers"]["targets"][0];
        assert_eq!(row["environment"], "stag\ning");
        assert_eq!(row["places"][0]["state"], "gap");
        assert_eq!(row["gaps"][0]["rule"], "never_from_outside");

        let long = "a-very-long-name-of-a-service-".repeat(4);
        for target in ["cart", &long] {
            let mut journal = journal.clone();
            journal.experiment_id = target.into();
            let mut definition = definition.clone();
            definition.target.as_mut().unwrap().system = target.into();
            tumult_lake::AnalyticsStore::open(&db)
                .unwrap()
                .ingest_journal_with_experiment(&journal, Some(&definition))
                .unwrap();
        }

        let report = coverage(db.to_str().unwrap()).unwrap();

        assert_eq!(report.text.matches("  Gap: ").count(), 1, "{}", report.text);
        assert!(
            report.text.ends_with(&format!(
                "  Gap: In the last 30 days, no test used these 3 services in staging as a user \
                 does: {long}, cart, ordersGap: none. Add a check of a page or a request. See \
                 https://tumult.rs/guides/add-an-outside-check.html\n"
            )),
            "{}",
            report.text
        );
        let rows = report.structured["layers"]["targets"].as_array().unwrap();
        assert!(rows
            .iter()
            .all(|row| row["gaps"][0]["rule"] == "never_from_outside"));
    }

    #[test]
    fn coverage_counts_tested_actions_from_the_store() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = empty_store(dir.path());
        // Point discovery at a temp catalog with one plugin and two actions.
        let plugin_dir = dir.path().join("catalog").join("cov-plugin");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        let manifest = tumult_plugin::manifest::ScriptPluginManifest {
            name: "cov-plugin".into(),
            version: "0.1.0".into(),
            description: "coverage test".into(),
            actions: vec![
                tumult_plugin::manifest::ScriptAction {
                    name: "cov-action-tested".into(),
                    script: "actions/tested.sh".into(),
                    description: "tested action".into(),
                    arguments: Vec::new(),
                    programs: Vec::new(),
                    on_a_service: tumult_plugin::manifest::OnAService::default(),
                    entry_names: None,
                    docker_socket: false,
                },
                tumult_plugin::manifest::ScriptAction {
                    name: "cov-action-untested".into(),
                    script: "actions/untested.sh".into(),
                    description: "untested action".into(),
                    arguments: Vec::new(),
                    programs: Vec::new(),
                    on_a_service: tumult_plugin::manifest::OnAService::default(),
                    entry_names: None,
                    docker_socket: false,
                },
            ],
            probes: vec![],
        };
        let toon = tumult_core::toon::write(&manifest).unwrap();
        std::fs::write(plugin_dir.join("plugin.toon"), toon).unwrap();
        let _plugins = crate::tools::test_support::plugin_path_guard(&dir.path().join("catalog"));

        // A completed run whose step `exercise-tested` called exactly one
        // of the two actions: the plugin function counts, not the step name.
        let journal = crate::tools::test_support::journal_of(
            "run-cov-1",
            "coverage drill",
            tumult_core::types::ExperimentStatus::Completed,
            &["exercise-tested"],
            &[],
        );
        let definition = tumult_core::types::Experiment {
            title: "coverage drill".into(),
            method: vec![crate::tools::test_support::script_action(
                "exercise-tested",
                "cov-plugin",
                "cov-action-tested",
            )],
            ..Default::default()
        };
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .ingest_journal_with_experiment(&journal, Some(&definition))
            .unwrap();
        drop(store);

        let report = coverage(db.to_str().unwrap()).unwrap();
        let plugins = report.structured["plugins"].as_array().unwrap();
        let entry = plugins
            .iter()
            .find(|p| p["name"] == "cov-plugin")
            .expect("the catalog plugin must be discovered");
        assert_eq!(entry["actions_total"], 2);
        assert_eq!(entry["actions_tested"], 1);
        assert_eq!(entry["status"], "PARTIAL");
        assert!(
            report.text.contains("1/2 actions tested"),
            "{}",
            report.text
        );

        let store_summary = &report.structured["store"];
        assert_eq!(store_summary["experiments"], 1);
        assert_eq!(store_summary["passed"], 1);
        assert_eq!(store_summary["pass_rate"], 1.0);
        assert_eq!(store_summary["activities"], 1);
        assert_eq!(store_summary["distinct_experiment_types"], 1);
        assert!(
            report
                .text
                .contains("  Pass rate: 100% (1 passed, 0 failed, 0 with no evidence)\n"),
            "{}",
            report.text
        );
        assert!(
            report.text.contains("Distinct experiment types: 1"),
            "{}",
            report.text
        );
    }
}
