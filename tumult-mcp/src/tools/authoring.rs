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
    as_a_service_offers(&mut catalog);

    let structured = tumult_authoring::catalog_summary(&catalog);
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(structured.clone()))
        .map_err(|e| ToolError::Execution(e.to_string()))?;
    Ok(StructuredReport {
        text: cap_text(text, "full catalog in structuredContent"),
        structured,
    })
}

/// A value of a target of `kind`, as a step names one.
fn sample_target(kind: tumult_plugin::manifest::TargetKind) -> &'static str {
    use tumult_plugin::manifest::TargetKind;
    match kind {
        TargetKind::Host => "db.lab.test",
        TargetKind::HostPort => "db.lab.test:9092",
        TargetKind::Address | TargetKind::AddressList => "10.0.0.5",
        TargetKind::Container => "app",
        TargetKind::Url => "http://db.lab.test:8080/",
        TargetKind::Namespace => "shop",
    }
}

/// A step of `function` of `plugin` that names a sample target in each of
/// its required target arguments and gives no other argument, as the judge
/// sees a step that runs it.
pub(crate) fn sample_step(
    plugins: &tumult_plugin::discovery::DiscoveryReport,
    plugin: &str,
    function: &str,
) -> tumult_core::types::Provider {
    use tumult_core::types::Provider;
    let mut arguments = std::collections::HashMap::new();
    if let Some(native) = tumult_exec::native_registry().get(plugin) {
        for (name, kind) in native.targets(function) {
            let required = native
                .arguments(function)
                .iter()
                .any(|argument| argument.name == *name && argument.required);
            if required {
                arguments.insert((*name).to_string(), sample_target(*kind).into());
            }
        }
        return Provider::Native {
            plugin: plugin.to_string(),
            function: function.to_string(),
            arguments,
        };
    }
    let declared = plugins
        .find(plugin)
        .and_then(|found| found.manifest.function(function))
        .map(|found| found.arguments.to_vec())
        .unwrap_or_default();
    for argument in declared {
        if let (Some(kind), true) = (argument.target, argument.required) {
            arguments.insert(argument.name, sample_target(kind).into());
        }
    }
    Provider::Script {
        plugin: plugin.to_string(),
        function: function.to_string(),
        arguments,
        timeout_s: None,
    }
}

/// Keep in `catalog` what a service may run, by the judge of a service with
/// an empty tool policy on the [`sample_step`] of each function: a function
/// it always refuses, such as one on a Kubernetes node, is left out, and one
/// it runs only under an entry of the operator says so, with why.
fn as_a_service_offers(catalog: &mut tumult_authoring::FaultCatalog) {
    use tumult_core::tool_policy::{Rule, Seat, ToolPolicy, Verdict};
    let policy = ToolPolicy::without_file().on_seat(Seat::Service);
    let plugins = tumult_exec::policy::plugins_of(&policy);
    for domain in &mut catalog.domains {
        domain.actions.retain_mut(|action| {
            let step = sample_step(&plugins, &action.plugin, &action.name);
            match tumult_exec::policy::judge(&policy, &plugins, &step) {
                Verdict::Cleared { .. } => true,
                Verdict::Refused {
                    rule: Rule::ClusterWide,
                } => false,
                Verdict::Refused { rule } => {
                    action.on_a_service = Some(operator_note(&rule));
                    true
                }
            }
        });
    }
    catalog.domains.retain(|domain| !domain.actions.is_empty());
}

/// What a service needs before a step of `action` runs: the `rule` its
/// sample step meets first. The judge meets the `service_functions` entry
/// of a function its manifest marks before any other list, so the note of
/// such a function names the exact form of its entry.
fn operator_note(rule: &tumult_core::tool_policy::Rule) -> String {
    format!("needs an operator entry: {rule}")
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
    use tumult_core::tool_policy::{Rule, Seat, ToolPolicy, Verdict};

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
        assert!(check.get("layer").is_none(), "its path decides: {check}");
        assert!(check["layer_note"]
            .as_str()
            .unwrap()
            .starts_with("Outside, or Told when the path ends in health"));
        let redis_info = actions.iter().find(|a| a["name"] == "redis-info").unwrap();
        assert_eq!(redis_info["layer"], "grey");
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
    fn a_sample_step_names_each_target_the_function_requires_and_nothing_else() {
        use tumult_core::types::Provider;
        let _plugins = point_discovery_at_workspace_plugins();
        let plugins = tumult_exec::policy::plugins_of(&ToolPolicy::without_file());
        let registry = tumult_exec::native_registry();
        for plugin in registry.plugin_names() {
            let native = registry.get(plugin).unwrap();
            for function in native.functions() {
                let is_required = |name: &str| {
                    let mut arguments = native.arguments(function).iter();
                    arguments.any(|argument| argument.required && argument.name == name)
                };
                let targets = native.targets(function).iter().map(|(name, _)| *name);
                let mut wanted: Vec<&str> = targets.filter(|name| is_required(name)).collect();
                wanted.sort_unstable();
                let step = sample_step(&plugins, plugin, function);
                let Provider::Native { arguments, .. } = step else {
                    panic!("{plugin}::{function} is native");
                };
                let mut named: Vec<&str> = arguments.keys().map(String::as_str).collect();
                named.sort_unstable();
                assert_eq!(named, wanted, "{plugin}::{function}");
            }
        }
        let step = sample_step(&plugins, "tumult-kubernetes", "delete_pod");
        let Provider::Native { arguments, .. } = step else {
            panic!("delete_pod is native");
        };
        assert_eq!(arguments["namespace"], "shop");
    }

    /// The verdict of a service with an empty tool policy on the sample
    /// step of `action`.
    fn on_an_empty_service(action: &serde_json::Value) -> Verdict {
        let policy = ToolPolicy::without_file().on_seat(Seat::Service);
        let plugins = tumult_exec::policy::plugins_of(&policy);
        let step = sample_step(
            &plugins,
            action["plugin"].as_str().unwrap(),
            action["name"].as_str().unwrap(),
        );
        tumult_exec::policy::judge(&policy, &plugins, &step)
    }

    #[test]
    fn the_fault_catalog_offers_what_a_service_runs_and_marks_what_needs_an_operator_entry() {
        let _plugins = point_discovery_at_workspace_plugins();

        let report = fault_catalog().unwrap();

        let actions: Vec<&serde_json::Value> = report.structured["domains"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|domain| domain["actions"].as_array().unwrap())
            .collect();
        let find = |plugin: &str, name: &str| {
            actions
                .iter()
                .find(|a| a["plugin"] == plugin && a["name"] == name)
                .copied()
        };
        for node in ["cordon_node", "uncordon_node", "drain_node", "node_status"] {
            assert!(find("tumult-kubernetes", node).is_none(), "{node}");
        }
        // The mark names the rule a step of the function meets first: the
        // entry of a marked function, in the form its step needs, else a
        // target it must name.
        for (plugin, name, rule) in [
            (
                "tumult-net",
                "inject_latency",
                "uses tumult-net/inject_latency, which this server runs only when it is listed. An admin \
                 lists each function that can do much harm. Ask an admin, who can list it with: \
                 tumult tools allow-function tumult-net/inject_latency",
            ),
            (
                "tumult-db-postgres",
                "drop-database",
                "uses tumult-db-postgres/drop-database, which this server runs only when it is listed. An admin \
                 lists each function that can do much harm. Ask an admin, who can list it with: \
                 tumult tools allow-function tumult-db-postgres/drop-database --for <the pg_database of the \
                 step>",
            ),
            (
                "tumult-containers",
                "kill-container",
                "names a target in container_id that is not listed",
            ),
            (
                "tumult-windows",
                "network_blackhole",
                "uses tumult-windows/network_blackhole, which this server runs only when it is listed. An admin \
                 lists each function that can do much harm. Ask an admin, who can list it with: \
                 tumult tools allow-function tumult-windows/network_blackhole --for every-address",
            ),
            (
                "tumult-process",
                "kill-process",
                "uses tumult-process/kill-process, which this server runs only when it is listed",
            ),
        ] {
            let action = find(plugin, name).expect("in the catalog");
            let note = action["on_a_service"].as_str().unwrap_or_default();
            assert!(
                note.starts_with(&format!("needs an operator entry: the step {rule}")),
                "{action}"
            );
        }
        // A step that names a target runs on a service only under an entry.
        for (plugin, name) in [
            ("tumult-containers", "kill-container"),
            ("tumult-net", "inject_latency"),
            ("tumult-kubernetes", "delete_pod"),
            ("tumult-http", "check"),
            ("tumult-cloud", "aws_ec2_stop_instance"),
        ] {
            let action = find(plugin, name).expect("in the catalog");
            assert!(action.get("on_a_service").is_some(), "{action}");
        }
        let hold = find("tumult-hold", "hold").expect("hold");
        assert!(hold.get("on_a_service").is_none(), "{hold}");
        for action in &actions {
            match on_an_empty_service(action) {
                Verdict::Cleared { .. } => {
                    assert!(action.get("on_a_service").is_none(), "{action}");
                }
                Verdict::Refused { rule } => {
                    assert_ne!(rule, Rule::ClusterWide, "{action}");
                    let note = format!("needs an operator entry: {rule}");
                    // A function its manifest marks meets its own entry
                    // first, in the exact form its sample step needs.
                    let plugin = action["plugin"].as_str().unwrap();
                    let name = action["name"].as_str().unwrap();
                    let plugins = tumult_exec::policy::plugins_of(&ToolPolicy::without_file());
                    if tumult_exec::policy::listed_on_a_service(&plugins, plugin, name) {
                        assert!(
                            matches!(&rule, Rule::FunctionNotListed { function, .. } if *function == format!("{plugin}/{name}")),
                            "{action}: {rule:?}"
                        );
                    }
                    assert_eq!(action["on_a_service"], note, "{action}");
                }
            }
        }
        assert_eq!(
            report.structured["action_count"],
            serde_json::json!(actions.len())
        );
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
