//! Authoring tools: fault catalog and experiment scaffolding.
//!
//! These wrap the shared [`tumult_authoring`] crate so the MCP surface, the
//! REST authoring endpoints and the CLI (`tumult new` / `tumult templates`)
//! build experiments through exactly the same code path. Both tools are
//! read-only with respect to the store — they generate content and never
//! mutate persistent state.

use tumult_authoring::scaffold::{ScaffoldError, ScaffoldInput};

use crate::error::ToolError;
use crate::tools::{cap_text, StructuredReport};

/// Return the live fault catalog (domains → actions → args) as structured
/// content.
///
/// # Errors
///
/// Returns [`ToolError::Execution`] if plugin discovery fails or the catalog
/// cannot be serialized.
pub fn fault_catalog() -> Result<StructuredReport, ToolError> {
    let mut catalog = tumult_authoring::build_catalog();
    tumult_authoring::catalog::add_native_functions(&mut catalog, tumult_exec::native_registry());

    let structured = tumult_authoring::catalog_summary(&catalog);
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(structured.clone()))
        .map_err(|e| ToolError::Execution(e.to_string()))?;
    Ok(StructuredReport {
        text: cap_text(text, "full catalog in structuredContent"),
        structured,
    })
}

/// Inputs for [`scaffold_experiment`], mirroring the tool's argument schema.
pub struct ScaffoldArgs<'a> {
    /// Owning plugin (e.g. `tumult-network`). Optional when `action` is
    /// fully-qualified as `plugin::action`.
    pub plugin: Option<&'a str>,
    /// Action name, or `plugin::action`.
    pub action: &'a str,
    /// Argument values as a JSON object (numbers/booleans are stringified,
    /// then re-coerced by the builder).
    pub args: &'a serde_json::Map<String, serde_json::Value>,
    /// Logical target of the fault.
    pub target: &'a str,
    /// A shell command for the steady-state probe: refused, since a step
    /// runs only the tools Tumult provides.
    pub probe_command: Option<&'a str>,
    /// HTTP URL for the steady-state probe, a check of `tumult-http`.
    /// Without it, the probe checks `http://<target>/health`.
    pub probe_url: Option<&'a str>,
    /// Regex the body of the answer must match.
    pub probe_expect: Option<&'a str>,
    /// Experiment title (defaults to `<action> — <target>`).
    pub title: Option<&'a str>,
}

/// Scaffold an experiment from a chosen catalog action and return the
/// generated TOON plus whether it validates, as structured content.
///
/// The structured object is `{action, toon, valid, validation_error?}`. The
/// text content is the generated TOON. Read-only w.r.t. the store.
///
/// The action is resolved against the live fault catalog through
/// [`tumult_authoring::scaffold_from_catalog`] — the same code path as the
/// REST authoring endpoint — so an action not in the catalog, including a
/// catalog *probe*, is rejected (a probe used as the method's action would
/// still validate and could register a semantically wrong experiment).
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] if neither `plugin` nor a
/// `plugin::action` form is provided or the action is not a fault action in
/// the catalog, or [`ToolError::Execution`] if plugin discovery or TOON
/// encoding fails.
pub fn scaffold_experiment(args: &ScaffoldArgs<'_>) -> Result<StructuredReport, ToolError> {
    let catalog = tumult_authoring::build_catalog();
    let outcome = tumult_authoring::scaffold_from_catalog(
        &catalog,
        &ScaffoldInput {
            plugin: args.plugin,
            action: args.action,
            args: args.args,
            target: args.target,
            probe_command: args.probe_command,
            probe_url: args.probe_url,
            probe_expect: args.probe_expect,
            title: args.title,
        },
    )
    .map_err(|e| match e {
        ScaffoldError::UnqualifiedAction
        | ScaffoldError::UnknownAction(_)
        | ScaffoldError::ProbeCommand => ToolError::InvalidInput(e.to_string()),
        ScaffoldError::Encode(inner) => ToolError::Execution(inner.to_string()),
    })?;

    Ok(StructuredReport {
        text: cap_text(
            outcome.toon.clone(),
            "generated experiment in structuredContent.toon",
        ),
        structured: outcome.to_json(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scaffolding resolves actions against the live catalog, so tests hold
    /// the listings at the bundled plugins for as long as the returned guard
    /// lives.
    fn point_discovery_at_workspace_plugins() -> crate::tools::test_support::PluginsGuard {
        crate::tools::test_support::bundled_only_guard()
    }

    #[test]
    fn the_fault_catalog_lists_the_native_functions_that_declare_their_arguments() {
        let _plugins = point_discovery_at_workspace_plugins();

        let report = fault_catalog().unwrap();

        let actions: Vec<&serde_json::Value> = report.structured["domains"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|domain| domain["actions"].as_array().unwrap())
            .collect();
        let check = actions
            .iter()
            .find(|a| a["plugin"] == "tumult-http" && a["name"] == "check")
            .expect("tumult-http check in the catalog");
        assert_eq!(check["kind"], "probe");
        assert_eq!(check["args"][0]["name"], "url");
        assert_eq!(check["args"][0]["required"], true);
        assert!(actions
            .iter()
            .any(|a| a["plugin"] == "tumult-hold" && a["name"] == "hold" && a["kind"] == "action"));
        // Every native function declares the arguments it reads, so it
        // joins the catalog with them, in the order it declares them.
        let delete_pod = actions
            .iter()
            .find(|a| a["plugin"] == "tumult-kubernetes" && a["name"] == "delete_pod")
            .expect("tumult-kubernetes delete_pod in the catalog");
        let names: Vec<&str> = delete_pod["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["namespace", "name", "grace_period_seconds"]);
    }

    #[test]
    fn scaffold_produces_valid_toon() {
        let _plugins = point_discovery_at_workspace_plugins();
        let mut args = serde_json::Map::new();
        args.insert("delay_ms".into(), serde_json::json!(100));
        let report = scaffold_experiment(&ScaffoldArgs {
            plugin: Some("tumult-network"),
            action: "add-latency",
            args: &args,
            target: "checkout",
            probe_command: None,
            probe_url: None,
            probe_expect: None,
            title: None,
        })
        .unwrap();
        assert_eq!(report.structured["valid"], serde_json::json!(true));
        assert!(report.structured["toon"]
            .as_str()
            .unwrap()
            .contains("checkout"));
        assert_eq!(
            report.structured["action"],
            serde_json::json!("tumult-network::add-latency")
        );
    }

    #[test]
    fn scaffold_accepts_qualified_action() {
        let _plugins = point_discovery_at_workspace_plugins();
        let args = serde_json::Map::new();
        let report = scaffold_experiment(&ScaffoldArgs {
            plugin: None,
            action: "tumult-db-redis::flush-all",
            args: &args,
            target: "cache",
            probe_command: None,
            probe_url: None,
            probe_expect: None,
            title: Some("redis flush"),
        })
        .unwrap();
        assert_eq!(report.structured["valid"], serde_json::json!(true));
    }

    #[test]
    fn scaffold_reports_invalid_regex_probe() {
        let _plugins = point_discovery_at_workspace_plugins();
        let args = serde_json::Map::new();
        let report = scaffold_experiment(&ScaffoldArgs {
            plugin: Some("tumult-network"),
            action: "add-latency",
            args: &args,
            target: "x",
            probe_command: None,
            probe_url: Some("http://x/health"),
            probe_expect: Some("(unclosed"),
            title: None,
        })
        .unwrap();
        assert_eq!(report.structured["valid"], serde_json::json!(false));
        assert!(report.structured.contains_key("validation_error"));
    }

    #[test]
    fn scaffold_rejects_probe_kind_catalog_entries() {
        let _plugins = point_discovery_at_workspace_plugins();
        let args = serde_json::Map::new();
        let err = scaffold_experiment(&ScaffoldArgs {
            plugin: Some("tumult-network"),
            action: "ping-latency",
            args: &args,
            target: "checkout",
            probe_command: None,
            probe_url: None,
            probe_expect: None,
            title: None,
        })
        .unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidInput(_)),
            "expected InvalidInput, got {err:?}"
        );
        assert!(err.to_string().contains("unknown action"), "{err}");
    }

    #[test]
    fn scaffold_requires_plugin_or_qualified_action() {
        let args = serde_json::Map::new();
        let err = scaffold_experiment(&ScaffoldArgs {
            plugin: None,
            action: "add-latency",
            args: &args,
            target: "x",
            probe_command: None,
            probe_url: None,
            probe_expect: None,
            title: None,
        });
        assert!(err.is_err());
    }
}
