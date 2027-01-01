//! Experiment builder — turn a chosen fault action into a validated
//! [`Experiment`] and its TOON serialization.
//!
//! The builder is the single source of truth shared by the CLI `tumult new`
//! picker and the `tumult_scaffold_experiment` MCP tool. It constructs a
//! minimal, valid experiment: a steady-state hypothesis with one probe, a
//! method with the chosen action, and a rollback when the plugin has a
//! complementary undo action. A step sets only the arguments it is given,
//! and a rollback takes those of them its script reads.

use std::collections::HashMap;

use indexmap::IndexMap;

use tumult_core::engine::validate_experiment;
use tumult_core::types::{Activity, ActivityType, Experiment, Hypothesis, Provider};

use crate::catalog::{domain_for, FaultCatalog};

/// Errors raised while building or serializing an experiment.
#[derive(thiserror::Error, Debug)]
pub enum AuthoringError {
    /// The requested curated template does not exist.
    #[error("unknown template: {0}")]
    UnknownTemplate(String),
    /// A required argument was not supplied.
    #[error("missing required argument: {0}")]
    MissingArg(String),
    /// The core engine rejected the generated experiment.
    #[error("generated experiment failed validation: {0}")]
    Validation(String),
    /// TOON encoding failed.
    #[error("failed to encode experiment as TOON: {0}")]
    Encode(String),
    /// Template variable substitution failed.
    #[error("template instantiation failed: {0}")]
    Instantiate(String),
    /// A `--set key=value` override was malformed.
    #[error("invalid override (expected key=value): {0}")]
    BadOverride(String),
    /// The starter was asked for a plugin with no probe in the catalog.
    #[error(
        "no script plugin '{plugin}' with a probe is installed (plugins with a probe: {installed})"
    )]
    PluginWithoutProbe {
        /// The plugin that was asked for.
        plugin: String,
        /// The plugins that have a probe, or `none`.
        installed: String,
    },
}

/// A steady-state probe specification. It compiles to a `check` of
/// `tumult-http`, Tumult's own HTTP tool, so no shell runs it and the tool
/// policy clears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeSpec {
    /// An HTTP check: it passes on a 2xx answer whose body matches `expect`.
    Http {
        /// URL to GET.
        url: String,
        /// Regex the body must match. Empty or `.`: any body.
        expect: String,
    },
}

/// The seconds a probe of the builder waits for its answer.
const PROBE_TIMEOUT_S: u64 = 10;

impl ProbeSpec {
    /// A default probe for `target`: a check of its health URL,
    /// `http://<target>/health`. Callers that know the real health endpoint
    /// give it as [`ProbeSpec::Http`].
    #[must_use]
    pub fn default_for(target: &str) -> Self {
        Self::Http {
            url: format!("http://{target}/health"),
            expect: String::new(),
        }
    }

    fn to_activity(&self, name: &str) -> Activity {
        let Self::Http { url, expect } = self;
        let mut arguments = HashMap::from([
            ("url".to_string(), serde_json::json!(url)),
            ("timeout_s".to_string(), serde_json::json!(PROBE_TIMEOUT_S)),
        ]);
        if !expect.is_empty() && expect != "." {
            arguments.insert("body_regex".to_string(), serde_json::json!(expect));
        }
        Activity {
            name: name.to_string(),
            activity_type: ActivityType::Probe,
            provider: Provider::Native {
                plugin: tumult_core::tool_policy::HTTP_PLUGIN.to_string(),
                function: "check".to_string(),
                arguments,
            },
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        }
    }
}

/// A request to scaffold a validated experiment from a catalog action.
#[derive(Debug, Clone)]
pub struct ScaffoldRequest {
    /// Experiment title.
    pub title: String,
    /// Owning plugin, e.g. `tumult-network`.
    pub plugin: String,
    /// Action/probe name, e.g. `add-latency`.
    pub action: String,
    /// Argument values (name → value). Numeric/boolean strings are coerced.
    pub args: IndexMap<String, String>,
    /// Logical target of the fault (host, container, service, …). It names
    /// the experiment and its steady state. It is no step argument: a script
    /// that reads a target lists it among its arguments.
    pub target: String,
    /// Steady-state probe.
    pub probe: ProbeSpec,
}

/// Native (compiled-in Rust) plugin names: the plugins of the shared
/// composition root, `tumult_exec::native_registry` (a test in `tumult-mcp`,
/// which sees both, fails when they differ). Every other plugin name is a
/// script plugin, dispatched through the discovery search paths at runtime.
pub const NATIVE_PLUGINS: [&str; 8] = [
    "tumult-kubernetes",
    "tumult-ssh",
    "tumult-net",
    "tumult-cloud",
    "tumult-windows",
    "tumult-http",
    "tumult-hold",
    "tumult-agentic",
];

/// The provider for a scaffolded step: `native` for the compiled-in plugins,
/// `script` for everything else. Emitting `native` for a script plugin
/// produces an experiment that passes validation but fails at runtime with
/// `unknown native plugin` — the native registry holds no script plugins.
fn provider_for(
    plugin: &str,
    function: &str,
    arguments: HashMap<String, serde_json::Value>,
) -> Provider {
    if NATIVE_PLUGINS.contains(&plugin) {
        Provider::Native {
            plugin: plugin.to_string(),
            function: function.to_string(),
            arguments,
        }
    } else {
        Provider::Script {
            plugin: plugin.to_string(),
            function: function.to_string(),
            arguments,
            timeout_s: None,
        }
    }
}

/// Build a validated [`Experiment`] from a scaffold request.
///
/// The result always contains a steady-state hypothesis with one probe, a
/// single method step referencing `plugin::action` through the matching
/// provider (native or script), and a rollback step when [`rollback_action`]
/// knows the plugin's undo action and `catalog` lists it.
///
/// # Errors
///
/// Returns [`AuthoringError::Validation`] if the generated experiment does not
/// pass `validate_experiment` (e.g. a probe with a malformed regex).
pub fn build_experiment(
    request: &ScaffoldRequest,
    catalog: &FaultCatalog,
) -> Result<Experiment, AuthoringError> {
    let experiment = build_experiment_unvalidated(request, catalog);
    validate_built(&experiment)?;
    Ok(experiment)
}

/// What `tumult validate` checks of a built experiment, and the
/// `body_regex` of its HTTP probe, which the tool policy judges before a
/// run.
///
/// # Errors
///
/// Returns [`AuthoringError::Validation`] when the experiment does not
/// validate or a `body_regex` is not one the tool policy takes.
pub fn validate_built(experiment: &Experiment) -> Result<(), AuthoringError> {
    validate_experiment(experiment).map_err(|e| AuthoringError::Validation(e.to_string()))?;
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| hypothesis.probes.iter());
    for probe in probes {
        let Provider::Native { arguments, .. } = &probe.provider else {
            continue;
        };
        let Some(pattern) = arguments.get("body_regex").and_then(|value| value.as_str()) else {
            continue;
        };
        tumult_core::tool_policy::body_regex(pattern)
            .map_err(|rule| AuthoringError::Validation(format!("probe {}: {rule}", probe.name)))?;
    }
    Ok(())
}

/// Build an [`Experiment`] from a scaffold request without validating it.
///
/// The method step references `plugin::action` through the provider matching
/// the plugin: `native` for the compiled-in plugins, `script` for the
/// discovered script plugins (and any custom plugin on the search paths).
/// The method step sets the arguments of `request` and nothing else. The
/// rollback is the undo action of [`rollback_action`] when `catalog` lists
/// it, and it sets those arguments of the method step that its script reads.
///
/// Callers that want to report validity themselves (e.g. the
/// `tumult_scaffold_experiment` MCP tool, which returns the TOON alongside a
/// `valid` flag) use this and run [`validate_experiment`] separately.
#[must_use]
pub fn build_experiment_unvalidated(
    request: &ScaffoldRequest,
    catalog: &FaultCatalog,
) -> Experiment {
    let domain = domain_for(&request.plugin);

    let arguments: HashMap<String, serde_json::Value> = request
        .args
        .iter()
        .map(|(k, v)| (k.clone(), coerce_value(v)))
        .collect();
    let rollbacks = rollback_step(request, catalog, &arguments)
        .into_iter()
        .collect();

    let method_step = Activity {
        name: request.action.clone(),
        activity_type: ActivityType::Action,
        provider: provider_for(&request.plugin, &request.action, arguments),
        tolerance: None,
        pause_before_s: None,
        pause_after_s: Some(3.0),
        background: false,
        label_selector: None,
        layer: None,
    };

    Experiment {
        version: "v1".to_string(),
        title: request.title.clone(),
        description: Some(format!(
            "Scaffolded from {}::{} against {}",
            request.plugin, request.action, request.target
        )),
        tags: vec![domain.tag().to_string(), "resilience".to_string()],
        steady_state_hypothesis: Some(Hypothesis {
            title: format!("{} is healthy", request.target),
            probes: vec![request.probe.to_activity("steady-state-check")],
        }),
        method: vec![method_step],
        rollbacks,
        ..Default::default()
    }
}

/// The rollback step of `request`: the undo action of [`rollback_action`]
/// when `catalog` lists it, with each argument of `set` its script reads.
fn rollback_step(
    request: &ScaffoldRequest,
    catalog: &FaultCatalog,
    set: &HashMap<String, serde_json::Value>,
) -> Option<Activity> {
    let undo = rollback_action(&request.plugin, &request.action)?;
    let reads = &catalog.find(&request.plugin, undo)?.args;
    let arguments = set
        .iter()
        .filter(|(name, _)| reads.iter().any(|arg| arg.name == **name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    Some(Activity {
        name: undo.to_string(),
        activity_type: ActivityType::Action,
        provider: provider_for(&request.plugin, undo, arguments),
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
        layer: None,
    })
}

/// Build a validated experiment and serialize it to TOON.
///
/// # Errors
///
/// Returns [`AuthoringError::Validation`] if validation fails or
/// [`AuthoringError::Encode`] if TOON encoding fails.
pub fn build_experiment_toon(
    request: &ScaffoldRequest,
    catalog: &FaultCatalog,
) -> Result<String, AuthoringError> {
    let experiment = build_experiment(request, catalog)?;
    encode_experiment(&experiment)
}

/// Serialize an already-built experiment to TOON.
///
/// # Errors
///
/// Returns [`AuthoringError::Encode`] if TOON encoding fails.
pub fn encode_experiment(experiment: &Experiment) -> Result<String, AuthoringError> {
    let mut value =
        serde_json::to_value(experiment).map_err(|e| AuthoringError::Encode(e.to_string()))?;
    sort_arguments(&mut value);
    tumult_core::toon::write(&value).map_err(|e| AuthoringError::Encode(e.to_string()))
}

/// Sort the keys of each `arguments` map of `value`. A provider keeps its
/// arguments in a hash map, so without this the same experiment could be
/// encoded in another order each time, and the registry would see another
/// definition.
fn sort_arguments(value: &mut serde_json::Value) {
    let Some(map) = value.as_object_mut() else {
        if let Some(items) = value.as_array_mut() {
            items.iter_mut().for_each(sort_arguments);
        }
        return;
    };
    for (key, child) in map.iter_mut() {
        if key == "arguments" {
            if let Some(arguments) = child.as_object_mut() {
                arguments.sort_keys();
            }
        }
        sort_arguments(child);
    }
}

/// The complementary undo action for a `plugin::action`, if one exists. Used
/// to auto-populate the rollback step of a scaffolded experiment.
#[must_use]
pub fn rollback_action(plugin: &str, action: &str) -> Option<&'static str> {
    match (plugin, action) {
        ("tumult-network", "add-latency" | "add-packet-loss" | "add-corruption") => {
            Some("reset-tc")
        }
        ("tumult-network", "block-dns") => Some("block-dns-rollback"),
        ("tumult-network", "redirect-dns") => Some("redirect-dns-rollback"),
        ("tumult-containers", "pause-container") => Some("unpause-container"),
        ("tumult-containers", "stop-container") => Some("start-container"),
        ("tumult-timewarp", "skew-clock" | "advance-clock-past-cert-expiry") => {
            Some("restore-clock")
        }
        ("tumult-timewarp", "entropy-drain") => Some("stop-entropy-drain"),
        ("tumult-network", "partition-host") => Some("partition-host-rollback"),
        ("tumult-kafka", "partition-broker") => Some("partition-broker-rollback"),
        ("tumult-db-postgres", "stop-primary") => Some("start-primary"),
        _ => None,
    }
}

/// Coerce a string argument to a JSON value: integers and floats become
/// numbers, `true`/`false` become booleans, everything else stays a string.
fn coerce_value(raw: &str) -> serde_json::Value {
    if let Ok(i) = raw.parse::<i64>() {
        return serde_json::Value::Number(i.into());
    }
    if let Ok(f) = raw.parse::<f64>() {
        if let Some(n) = serde_json::Number::from_f64(f) {
            return serde_json::Value::Number(n);
        }
    }
    match raw {
        "true" => serde_json::Value::Bool(true),
        "false" => serde_json::Value::Bool(false),
        other => serde_json::Value::String(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ActionKind, CatalogAction, CatalogArg, CatalogDomain, Domain};

    /// A catalog entry of `tumult-network` whose script reads `args`.
    fn entry(name: &str, args: &[&str]) -> CatalogAction {
        CatalogAction {
            takes_no_arguments: false,
            on_a_service: None,
            plugin: "tumult-network".into(),
            name: name.into(),
            description: String::new(),
            kind: ActionKind::Action,
            layer: None,
            layer_note: None,
            args: args
                .iter()
                .map(|arg| CatalogArg {
                    name: (*arg).into(),
                    kind: String::new(),
                    required: false,
                    description: String::new(),
                })
                .collect(),
        }
    }

    /// The network actions of the tests: `add-latency` and its undo.
    fn catalog() -> FaultCatalog {
        FaultCatalog {
            plugins: Vec::new(),
            domains: vec![CatalogDomain {
                domain: Domain::Network,
                label: "Network".into(),
                actions: vec![
                    entry("add-latency", &["interface", "delay_ms"]),
                    entry("reset-tc", &["interface"]),
                ],
            }],
        }
    }

    fn sample_request() -> ScaffoldRequest {
        let mut args = IndexMap::new();
        args.insert("delay_ms".to_string(), "100".to_string());
        ScaffoldRequest {
            title: "Net latency scaffold".to_string(),
            plugin: "tumult-network".to_string(),
            action: "add-latency".to_string(),
            args,
            target: "checkout-api".to_string(),
            probe: ProbeSpec::default_for("checkout-api"),
        }
    }

    #[test]
    fn build_experiment_is_valid() {
        let exp = build_experiment(&sample_request(), &catalog()).unwrap();
        assert_eq!(exp.version, "v1");
        assert_eq!(exp.method.len(), 1);
        assert!(exp.steady_state_hypothesis.is_some());
        // add-latency has a curated rollback.
        assert_eq!(exp.rollbacks.len(), 1);
        assert_eq!(exp.rollbacks[0].name, "reset-tc");
    }

    #[test]
    fn numeric_args_are_coerced() {
        let exp = build_experiment(&sample_request(), &catalog()).unwrap();
        let Provider::Script { arguments, .. } = &exp.method[0].provider else {
            panic!("expected script provider");
        };
        assert_eq!(arguments["delay_ms"], serde_json::json!(100));
    }

    #[test]
    fn a_step_sets_only_the_arguments_it_is_given() {
        let exp = build_experiment(&sample_request(), &catalog()).unwrap();

        let Provider::Script { arguments, .. } = &exp.method[0].provider else {
            panic!("expected script provider");
        };
        let names: Vec<&String> = arguments.keys().collect();
        assert_eq!(names, ["delay_ms"]);
        assert!(exp.description.unwrap().contains("checkout-api"));
    }

    #[test]
    fn the_rollback_sets_the_method_arguments_its_script_reads() {
        let mut req = sample_request();
        req.args.insert("interface".to_string(), "lo".to_string());

        let exp = build_experiment(&req, &catalog()).unwrap();

        let Provider::Script { arguments, .. } = &exp.rollbacks[0].provider else {
            panic!("expected script rollback");
        };
        assert_eq!(arguments.len(), 1, "{arguments:?}");
        assert_eq!(arguments["interface"], serde_json::json!("lo"));
    }

    #[test]
    fn an_undo_action_the_catalog_does_not_list_gets_no_rollback() {
        let exp = build_experiment(&sample_request(), &FaultCatalog::default()).unwrap();

        assert!(exp.rollbacks.is_empty(), "{:?}", exp.rollbacks);
    }

    #[test]
    fn script_plugins_get_script_providers() {
        let exp = build_experiment(&sample_request(), &catalog()).unwrap();
        let Provider::Script {
            plugin, function, ..
        } = &exp.method[0].provider
        else {
            panic!("expected script provider, got {:?}", exp.method[0].provider);
        };
        assert_eq!(plugin, "tumult-network");
        assert_eq!(function, "add-latency");
        // The curated rollback dispatches through the same provider kind.
        let Provider::Script { function, .. } = &exp.rollbacks[0].provider else {
            panic!(
                "expected script rollback, got {:?}",
                exp.rollbacks[0].provider
            );
        };
        assert_eq!(function, "reset-tc");
    }

    #[test]
    fn native_plugins_keep_native_providers() {
        let mut req = sample_request();
        req.plugin = "tumult-kubernetes".to_string();
        req.action = "delete_pod".to_string();
        let exp = build_experiment(&req, &catalog()).unwrap();
        let Provider::Native {
            plugin, function, ..
        } = &exp.method[0].provider
        else {
            panic!("expected native provider, got {:?}", exp.method[0].provider);
        };
        assert_eq!(plugin, "tumult-kubernetes");
        assert_eq!(function, "delete_pod");
    }

    #[test]
    fn scaffolded_toon_uses_script_provider_tag() {
        let toon = build_experiment_toon(&sample_request(), &catalog()).unwrap();
        assert!(toon.contains("type: script"), "{toon}");
        let parsed = tumult_core::engine::parse_experiment(&toon).unwrap();
        assert!(matches!(parsed.method[0].provider, Provider::Script { .. }));
    }

    #[test]
    fn toon_round_trips_through_parse_and_validate() {
        let toon = build_experiment_toon(&sample_request(), &catalog()).unwrap();
        let parsed = tumult_core::engine::parse_experiment(&toon).unwrap();
        assert!(validate_experiment(&parsed).is_ok());
        assert_eq!(parsed.title, "Net latency scaffold");
    }

    #[test]
    fn action_without_rollback_has_none() {
        let mut req = sample_request();
        req.plugin = "tumult-db-redis".to_string();
        req.action = "flush-all".to_string();
        let exp = build_experiment(&req, &catalog()).unwrap();
        assert!(exp.rollbacks.is_empty());
    }

    /// The arguments of the `tumult-http` check of `probe`.
    fn check_arguments(probe: &Activity) -> &HashMap<String, serde_json::Value> {
        let Provider::Native {
            plugin,
            function,
            arguments,
        } = &probe.provider
        else {
            panic!("expected a native step, got {:?}", probe.provider);
        };
        assert_eq!(
            (plugin.as_str(), function.as_str()),
            ("tumult-http", "check")
        );
        arguments
    }

    #[test]
    fn an_http_probe_is_a_check_of_tumult_http() {
        let mut req = sample_request();
        req.probe = ProbeSpec::Http {
            url: "http://localhost:8080/health".to_string(),
            expect: "ok".to_string(),
        };
        let exp = build_experiment(&req, &catalog()).unwrap();
        let probe = &exp.steady_state_hypothesis.unwrap().probes[0];
        let arguments = check_arguments(probe);
        assert_eq!(arguments["url"], "http://localhost:8080/health");
        assert_eq!(arguments["body_regex"], "ok");
        assert_eq!(arguments["timeout_s"], 10);
        assert!(probe.tolerance.is_none(), "{:?}", probe.tolerance);
    }

    #[test]
    fn a_probe_url_stays_an_argument_and_is_never_shell_text() {
        let mut req = sample_request();
        req.probe = ProbeSpec::Http {
            url: "http://x/'; rm -rf / #".to_string(),
            expect: "ok".to_string(),
        };
        let exp = build_experiment(&req, &catalog()).unwrap();
        let probe = &exp.steady_state_hypothesis.unwrap().probes[0];
        assert_eq!(check_arguments(probe)["url"], "http://x/'; rm -rf / #");
    }

    #[test]
    fn the_default_probe_checks_the_health_url_of_the_target() {
        let probe = ProbeSpec::default_for("checkout-api");
        assert_eq!(
            probe,
            ProbeSpec::Http {
                url: "http://checkout-api/health".to_string(),
                expect: String::new(),
            }
        );
        let exp = build_experiment(&sample_request(), &catalog()).unwrap();
        let probe = &exp.steady_state_hypothesis.unwrap().probes[0];
        assert_eq!(check_arguments(probe)["url"], "http://checkout-api/health");
    }

    #[test]
    fn float_bool_and_string_args_are_coerced() {
        let mut req = sample_request();
        req.args.insert("ratio".to_string(), "1.5".to_string());
        req.args.insert("dry_run".to_string(), "true".to_string());
        req.args.insert("mode".to_string(), "careful".to_string());
        let exp = build_experiment(&req, &catalog()).unwrap();
        let Provider::Script { arguments, .. } = &exp.method[0].provider else {
            panic!("expected script provider");
        };
        assert_eq!(arguments["ratio"], serde_json::json!(1.5));
        assert_eq!(arguments["dry_run"], serde_json::json!(true));
        assert_eq!(arguments["mode"], serde_json::json!("careful"));
    }

    #[test]
    fn the_same_request_is_encoded_the_same_every_time() {
        let mut req = sample_request();
        req.probe = ProbeSpec::Http {
            url: "http://localhost:8080/health".to_string(),
            expect: "ok".to_string(),
        };
        let first = build_experiment_toon(&req, &catalog()).unwrap();
        for _ in 0..20 {
            assert_eq!(build_experiment_toon(&req, &catalog()).unwrap(), first);
        }
        assert!(first.starts_with("version: v1\ntitle: "), "{first}");
        let url = first.find("url:").unwrap();
        let regex = first.find("body_regex:").unwrap();
        let timeout = first.find("timeout_s: 10").unwrap();
        assert!(regex < timeout && timeout < url, "{first}");
    }

    #[test]
    fn an_http_probe_with_an_empty_expect_has_no_body_rule() {
        let mut req = sample_request();
        req.probe = ProbeSpec::Http {
            url: "http://localhost:8080/health".to_string(),
            expect: String::new(),
        };
        let exp = build_experiment(&req, &catalog()).unwrap();
        let probe = &exp.steady_state_hypothesis.unwrap().probes[0];
        let arguments = check_arguments(probe);
        let mut names: Vec<&String> = arguments.keys().collect();
        names.sort();
        assert_eq!(names, ["timeout_s", "url"]);
    }

    #[test]
    fn malformed_probe_regex_fails_validation() {
        let mut req = sample_request();
        req.probe = ProbeSpec::Http {
            url: "http://localhost:8080/health".to_string(),
            expect: "([invalid".to_string(),
        };
        let err = build_experiment(&req, &catalog()).unwrap_err();
        assert!(
            matches!(err, AuthoringError::Validation(_)),
            "expected Validation, got {err:?}"
        );
        assert!(
            err.to_string().contains("failed validation"),
            "unexpected message: {err}"
        );
    }

    #[test]
    fn rollback_action_knows_every_curated_undo_pair() {
        for (plugin, action) in [
            ("tumult-network", "add-latency"),
            ("tumult-network", "add-packet-loss"),
            ("tumult-network", "add-corruption"),
        ] {
            assert_eq!(rollback_action(plugin, action), Some("reset-tc"));
        }
        assert_eq!(
            rollback_action("tumult-network", "block-dns"),
            Some("block-dns-rollback")
        );
        assert_eq!(
            rollback_action("tumult-network", "redirect-dns"),
            Some("redirect-dns-rollback"),
            "a redirect is undone by its own rollback, as the shipped example does"
        );
        assert_eq!(
            rollback_action("tumult-containers", "pause-container"),
            Some("unpause-container")
        );
        assert_eq!(
            rollback_action("tumult-containers", "stop-container"),
            Some("start-container")
        );
        for action in ["skew-clock", "advance-clock-past-cert-expiry"] {
            assert_eq!(
                rollback_action("tumult-timewarp", action),
                Some("restore-clock")
            );
        }
        assert_eq!(
            rollback_action("tumult-timewarp", "entropy-drain"),
            Some("stop-entropy-drain")
        );
        assert_eq!(rollback_action("tumult-network", "unknown"), None);
        assert_eq!(rollback_action("unknown-plugin", "add-latency"), None);
    }

    #[test]
    fn rollback_action_names_the_undo_of_a_partition_and_of_a_stopped_primary() {
        for (plugin, action, undo) in [
            (
                "tumult-network",
                "partition-host",
                "partition-host-rollback",
            ),
            (
                "tumult-kafka",
                "partition-broker",
                "partition-broker-rollback",
            ),
            ("tumult-db-postgres", "stop-primary", "start-primary"),
        ] {
            assert_eq!(
                rollback_action(plugin, action),
                Some(undo),
                "{plugin}::{action}"
            );
        }
    }
}
