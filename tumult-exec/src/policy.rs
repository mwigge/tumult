//! The tool policy at the executor: the script plugins a step may run,
//! which images a step starts, and the verdict on a step.

use tumult_core::tool_policy::{
    Image, PluginSource, PortArgument, StepFacts, TargetArgument, TargetKind, ToolPolicy, Verdict,
};
use tumult_core::types::Provider;
use tumult_plugin::arguments::{K8S_NETEM_IMAGE, K8S_STRESS_IMAGE};
use tumult_plugin::discovery::{plugin_path_warning, with_admin, DiscoveryReport, PluginOrigin};
use tumult_plugin::manifest::OnAService;

/// The variables in which the operator names the images of `tumult-pumba`.
/// Its scripts hold the defaults.
const PUMBA_IMAGES: [&str; 2] = ["TUMULT_PUMBA_IMAGE", "TUMULT_STRESS_IMAGE"];

/// The script plugins that `policy` lets a step run: the bundled ones in
/// the binary, then those of the `allow_plugins` folders whose tree has the
/// listed digest, each read once. A bundled name wins. No other folder is
/// searched: not `./plugins`, not a folder of the home folder, not
/// `TUMULT_PLUGIN_PATH`, which gives a warning when it is set.
#[must_use]
pub fn plugins_of(policy: &ToolPolicy) -> DiscoveryReport {
    let mut report = with_admin(&policy.admin_plugin_folders());
    report.warnings.extend(plugin_path_warning());
    report
}

/// What the executor knows of a step, for the judge.
pub(crate) struct Facts<'a> {
    pub(crate) plugins: &'a DiscoveryReport,
}

impl StepFacts for Facts<'_> {
    fn plugin_source(&self, plugin: &str) -> Option<PluginSource> {
        let found = self.plugins.find(plugin)?;
        Some(match &found.origin {
            PluginOrigin::Bundled => PluginSource::Bundled,
            PluginOrigin::Admin { folder } => PluginSource::Admin(folder.clone()),
        })
    }

    fn images(&self, plugin: &str, function: &str) -> Vec<Image> {
        images_of(plugin, function, |name| std::env::var(name).ok())
    }

    fn listed_on_a_service(&self, plugin: &str, function: &str) -> bool {
        listed_on_a_service(self.plugins, plugin, function)
    }

    fn entry_names(&self, plugin: &str, function: &str) -> Option<String> {
        entry_names(self.plugins, plugin, function)
    }

    fn malformed_argument(
        &self,
        plugin: &str,
        function: &str,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Option<String> {
        crate::native::registry()
            .get(plugin)?
            .malformed_argument(function, arguments)
            .map(str::to_string)
    }

    fn reads_only_declared(&self, plugin: &str, function: &str) -> bool {
        crate::native::registry()
            .get(plugin)
            .is_some_and(|native| native.functions().contains(&function))
    }

    fn argument_names(&self, plugin: &str, function: &str) -> Vec<String> {
        if let Some(native) = crate::native::registry().get(plugin) {
            let declared = native
                .arguments(function)
                .iter()
                .map(|argument| argument.name);
            let targets = native.targets(function).iter().map(|(name, _)| *name);
            let ports = native.target_ports(function).iter().map(|(_, port)| *port);
            // A name only the operator sets is refused before the run with
            // the settings to use instead.
            let operator = tumult_plugin::arguments::operator_setting_names(plugin);
            return declared
                .chain(targets)
                .chain(ports)
                .chain(operator)
                .map(str::to_string)
                .collect();
        }
        self.plugins
            .find(plugin)
            .and_then(|found| found.manifest.function(function))
            .map(|declared| {
                declared
                    .arguments
                    .iter()
                    .map(|argument| argument.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn targets(&self, plugin: &str, function: &str) -> Vec<TargetArgument> {
        if let Some(native) = crate::native::registry().get(plugin) {
            let ports = native.target_ports(function);
            let all = native.absent_means_all(function);
            return native
                .targets(function)
                .iter()
                .map(|(name, kind)| TargetArgument {
                    name: (*name).to_string(),
                    kind: kind_of(*kind),
                    default: None,
                    inside_container: false,
                    port: ports
                        .iter()
                        .find(|(host, _)| host == name)
                        .map(|(_, port)| PortArgument {
                            name: (*port).to_string(),
                            default: None,
                        }),
                    absent_all: all.contains(name),
                })
                .collect();
        }
        let Some(found) = self.plugins.find(plugin) else {
            return Vec::new();
        };
        let Some(declared) = found.manifest.function(function) else {
            return Vec::new();
        };
        let port_of = |host: &str| {
            declared
                .arguments
                .iter()
                .find(|argument| argument.port_of.as_deref() == Some(host))
                .map(|argument| PortArgument {
                    name: argument.name.clone(),
                    default: argument.default.clone(),
                })
        };
        declared
            .arguments
            .iter()
            .filter_map(|argument| {
                Some(TargetArgument {
                    name: argument.name.clone(),
                    kind: kind_of(argument.target?),
                    default: argument.default.clone(),
                    inside_container: argument.reached_from
                        == Some(tumult_plugin::manifest::ReachedFrom::Container),
                    port: port_of(&argument.name),
                    absent_all: argument.absent == Some(tumult_plugin::manifest::Absent::All),
                })
            })
            .collect()
    }
}

/// Whether a service starts `plugin::function` only under a
/// `service_functions` entry: the manifest of a script plugin of `plugins`
/// marks it, or a native plugin lists it.
#[must_use]
pub fn listed_on_a_service(plugins: &DiscoveryReport, plugin: &str, function: &str) -> bool {
    let script = plugins
        .find(plugin)
        .and_then(|found| found.manifest.function(function))
        .is_some_and(|function| function.on_a_service == OnAService::Listed);
    let native = crate::native::registry()
        .get(plugin)
        .is_some_and(|native| native.listed_on_a_service().contains(&function));
    script || native
}

/// Whether a step of `plugin::function` that leaves out one of its targets
/// reaches every address, so its `service_functions` entry may say
/// `every-address`.
#[must_use]
pub fn reaches_every_address(plugins: &DiscoveryReport, plugin: &str, function: &str) -> bool {
    Facts { plugins }
        .targets(plugin, function)
        .iter()
        .any(|target| target.absent_all)
}

/// The argument of `plugin::function` whose value its `service_functions`
/// entry names, by its manifest or its native plugin.
#[must_use]
pub fn entry_names(plugins: &DiscoveryReport, plugin: &str, function: &str) -> Option<String> {
    let script = plugins
        .find(plugin)
        .and_then(|found| found.manifest.function(function))
        .and_then(|function| function.entry_names.map(str::to_string));
    script.or_else(|| {
        crate::native::registry()
            .get(plugin)?
            .entry_names(function)
            .map(str::to_string)
    })
}

/// `arguments` with each host or address of `targets` in its plain form,
/// as the judge read it; any other value as it is.
pub(crate) fn in_plain_form(
    targets: &[TargetArgument],
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> std::collections::HashMap<String, serde_json::Value> {
    arguments
        .iter()
        .map(|(name, value)| {
            let plain = targets
                .iter()
                .find(|target| target.name == *name)
                .zip(value.as_str())
                .and_then(|(target, text)| {
                    tumult_core::tool_policy::plain_target(target.kind, text)
                });
            (
                name.clone(),
                plain.map_or_else(|| value.clone(), serde_json::Value::String),
            )
        })
        .collect()
}

/// The arguments a native step of `plugin::function` is sent: those of a
/// `run_tool` step with each host of the tool it runs in the plain form
/// the judge read, and the others as they are.
pub(crate) fn native_in_plain_form<'a>(
    facts: &Facts<'_>,
    plugin: &str,
    function: &str,
    arguments: &'a std::collections::HashMap<String, serde_json::Value>,
) -> std::borrow::Cow<'a, std::collections::HashMap<String, serde_json::Value>> {
    if plugin == "tumult-ssh" && function == tumult_ssh::RUN_TOOL {
        return std::borrow::Cow::Owned(remote_tool_in_plain_form(facts, arguments));
    }
    std::borrow::Cow::Borrowed(arguments)
}

/// The arguments of a `run_tool` step with each host of the tool it runs
/// in the plain form the judge read; any other value as it is.
fn remote_tool_in_plain_form(
    facts: &Facts<'_>,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> std::collections::HashMap<String, serde_json::Value> {
    let text = |name: &str| {
        arguments
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    };
    let Some(inner) = arguments
        .get("arguments")
        .and_then(serde_json::Value::as_object)
    else {
        return arguments.clone();
    };
    let inner: std::collections::HashMap<String, serde_json::Value> =
        inner.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let plain = in_plain_form(
        &tumult_core::tool_policy::StepFacts::targets(facts, text("plugin"), text("function")),
        &inner,
    );
    let mut sent = arguments.clone();
    sent.insert(
        "arguments".to_string(),
        serde_json::Value::Object(plain.into_iter().collect()),
    );
    sent
}

/// The kind of target of the tool policy for the kind a manifest or a
/// native plugin declares.
fn kind_of(kind: tumult_plugin::manifest::TargetKind) -> TargetKind {
    use tumult_plugin::manifest::TargetKind as Declared;
    match kind {
        Declared::Host => TargetKind::Host,
        Declared::HostPort => TargetKind::HostPort,
        Declared::Address => TargetKind::Address,
        Declared::AddressList => TargetKind::AddressList,
        Declared::Container => TargetKind::Container,
        Declared::Url => TargetKind::Url,
        Declared::Namespace => TargetKind::Namespace,
    }
}

/// The images `plugin::function` starts, with the variables of the
/// operator read through `setting`.
fn images_of(plugin: &str, function: &str, setting: impl Fn(&str) -> Option<String>) -> Vec<Image> {
    let set = |name: &str| setting(name).filter(|value| !value.is_empty());
    let kubernetes = |variable: &str, default: &str| {
        let name = set(variable).unwrap_or_else(|| default.to_string());
        vec![Image {
            default: name == default,
            name,
        }]
    };
    match (plugin, function) {
        ("tumult-kubernetes", "pod_network_latency") => kubernetes(
            K8S_NETEM_IMAGE,
            tumult_kubernetes::inject::DEFAULT_NETEM_IMAGE,
        ),
        ("tumult-kubernetes", "pod_stress") => kubernetes(
            K8S_STRESS_IMAGE,
            tumult_kubernetes::inject::DEFAULT_STRESS_IMAGE,
        ),
        ("tumult-pumba", _) => PUMBA_IMAGES
            .iter()
            .filter_map(|variable| set(variable))
            .map(|name| Image {
                name,
                default: false,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The verdict of `policy` on `provider`, with the script plugins of
/// `plugins`.
#[must_use]
pub fn judge(policy: &ToolPolicy, plugins: &DiscoveryReport, provider: &Provider) -> Verdict {
    policy.judge(provider, &Facts { plugins })
}

/// [`judge`] on the day `today`.
#[must_use]
pub fn judge_on(
    policy: &ToolPolicy,
    plugins: &DiscoveryReport,
    provider: &Provider,
    today: chrono::NaiveDate,
) -> Verdict {
    policy.judge_on(provider, &Facts { plugins }, today)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_core::tool_policy::{PolicyFile, Rule, Seat};

    fn facts() -> Facts<'static> {
        static PLUGINS: std::sync::OnceLock<DiscoveryReport> = std::sync::OnceLock::new();
        Facts {
            plugins: PLUGINS.get_or_init(tumult_plugin::discovery::bundled),
        }
    }

    fn target(name: &str, kind: TargetKind, default: Option<&str>) -> TargetArgument {
        TargetArgument {
            name: name.into(),
            kind,
            default: default.map(str::to_string),
            inside_container: false,
            port: None,
            absent_all: false,
        }
    }

    #[test]
    fn a_host_reached_inside_the_named_container_says_so_and_one_reached_here_does_not() {
        let ping = facts().targets("tumult-db-redis", "redis-ping");
        let stop = facts().targets("tumult-db-postgres", "stop-primary");

        assert_eq!(
            ping[1],
            TargetArgument {
                inside_container: true,
                port: Some(PortArgument {
                    name: "redis_port".into(),
                    default: Some("6379".into()),
                }),
                ..target("redis_host", TargetKind::Host, Some("localhost"))
            }
        );
        assert_eq!(
            stop.iter()
                .find(|t| t.name == "pg_host")
                .map(|t| t.inside_container),
            Some(false)
        );
    }

    #[test]
    fn a_host_names_the_argument_of_its_port_and_a_fault_on_every_address_says_so() {
        let probe = facts().targets("tumult-net", "reachable");
        let stop = facts().targets("tumult-db-postgres", "stop-primary");
        let blackhole = facts().targets("tumult-windows", "network_blackhole");
        let latency = facts().targets("tumult-network", "add-latency");

        assert_eq!(
            probe,
            [TargetArgument {
                port: Some(PortArgument {
                    name: "port".into(),
                    default: None,
                }),
                ..target("host", TargetKind::Host, None)
            }]
        );
        let pg_host = stop.iter().find(|t| t.name == "pg_host").unwrap();
        assert_eq!(
            pg_host.port,
            Some(PortArgument {
                name: "pg_port".into(),
                default: Some("5432".into()),
            })
        );
        assert!(blackhole[0].absent_all);
        assert!(latency[0].absent_all);
        assert!(!facts().targets("tumult-network", "dns-latency")[0].absent_all);
        assert!(!facts().targets("tumult-windows", "network_blackhole_rollback")[0].absent_all);
    }

    #[test]
    fn the_cloud_functions_of_the_policy_are_those_of_the_plugin() {
        let plugin = crate::native::registry()
            .get(tumult_core::tool_policy::CLOUD_PLUGIN)
            .expect("tumult-cloud is registered");
        assert_eq!(
            plugin.functions(),
            tumult_core::tool_policy::CLOUD_FUNCTIONS
        );
        assert!(tumult_core::tool_policy::CLOUD_DESTROYS
            .iter()
            .all(|function| plugin.functions().contains(function)));
    }

    #[test]
    fn a_kubernetes_function_names_its_namespace_and_one_of_a_node_none() {
        assert_eq!(
            facts().targets("tumult-kubernetes", "delete_pod"),
            [target("namespace", TargetKind::Namespace, None)]
        );
        assert!(facts()
            .targets("tumult-kubernetes", "drain_node")
            .is_empty());
    }

    #[test]
    fn a_bundled_script_names_the_kind_and_the_default_of_each_target() {
        let ping = facts().targets("tumult-db-redis", "redis-ping");
        let lookup = facts().targets("tumult-network", "host-lookup");

        assert_eq!(
            ping,
            [
                target("container_id", TargetKind::Container, None),
                TargetArgument {
                    inside_container: true,
                    port: Some(PortArgument {
                        name: "redis_port".into(),
                        default: Some("6379".into()),
                    }),
                    ..target("redis_host", TargetKind::Host, Some("localhost"))
                },
            ]
        );
        assert_eq!(lookup, [target("target_host", TargetKind::Host, None)]);
        assert!(facts().targets("tumult-db-redis", "no-such").is_empty());
        assert!(facts().targets("no-such", "redis-ping").is_empty());
    }

    #[test]
    fn a_script_gets_each_host_in_the_plain_form_the_judge_read() {
        let targets = facts().targets("tumult-kafka", "topic-exists");
        let arguments: std::collections::HashMap<String, serde_json::Value> = [
            (
                "kafka_bootstrap".to_string(),
                serde_json::json!("Kafka-1.Lab:9092,[::FFFF:10.0.0.1]:9093"),
            ),
            ("topic".to_string(), serde_json::json!("Tumult-A")),
        ]
        .into();
        let plain = in_plain_form(&targets, &arguments);
        assert_eq!(plain["kafka_bootstrap"], "kafka-1.lab:9092,10.0.0.1:9093");
        assert_eq!(plain["topic"], "Tumult-A");

        let redis = facts().targets("tumult-db-redis", "redis-ping");
        for (given, sent) in [
            ("Demo-Redis", "demo-redis"),
            ("[fd00::1]", "fd00::1"),
            ("::ffff:10.0.0.2", "10.0.0.2"),
            ("0x7f.1", "0x7f.1"),
        ] {
            let arguments = [("redis_host".to_string(), serde_json::json!(given))].into();
            assert_eq!(
                in_plain_form(&redis, &arguments)["redis_host"],
                sent,
                "{given}"
            );
        }
    }

    #[test]
    fn a_tool_on_a_remote_host_gets_each_host_in_the_plain_form_the_judge_read() {
        let step: std::collections::HashMap<String, serde_json::Value> = [
            ("host".to_string(), serde_json::json!("10.0.0.5")),
            ("plugin".to_string(), serde_json::json!("tumult-db-redis")),
            ("function".to_string(), serde_json::json!("redis-ping")),
            (
                "arguments".to_string(),
                serde_json::json!({"redis_host": "[fd00::1]", "redis_port": 6379}),
            ),
        ]
        .into();
        let sent = native_in_plain_form(&facts(), "tumult-ssh", "run_tool", &step);
        assert_eq!(sent["arguments"]["redis_host"], "fd00::1");
        assert_eq!(sent["arguments"]["redis_port"], 6379);
        assert_eq!(sent["host"], "10.0.0.5");
        for (plugin, function) in [("tumult-ssh", "execute"), ("tumult-net", "run_tool")] {
            let kept = native_in_plain_form(&facts(), plugin, function, &step);
            assert_eq!(
                kept["arguments"]["redis_host"], "[fd00::1]",
                "{plugin}/{function}"
            );
        }
    }

    #[test]
    fn the_old_name_of_a_hang_is_judged_at_the_host_of_the_hang() {
        let plugins = tumult_plugin::discovery::bundled();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, "targets[1]: \"demo-redis:6379\"\n").unwrap();
        let service = ToolPolicy::load_first(&[path])
            .unwrap()
            .on_seat(Seat::Service);
        let failover = |arguments: serde_json::Value| {
            step("script", "tumult-db-redis", "simulate-failover", arguments)
        };
        assert!(matches!(
            judge(
                &service,
                &plugins,
                &failover(serde_json::json!({"redis_host": "demo-redis"}))
            ),
            Verdict::Cleared { .. }
        ));
        for arguments in [
            serde_json::json!({}),
            serde_json::json!({"redis_host": "other-redis"}),
            serde_json::json!({"redis_host": "demo-redis", "redis_port": 6380}),
        ] {
            assert!(
                matches!(
                    judge(&service, &plugins, &failover(arguments.clone())),
                    Verdict::Refused {
                        rule: Rule::TargetNotListed { .. }
                    }
                ),
                "{arguments}"
            );
        }
    }

    #[test]
    fn each_function_whose_target_left_out_means_every_address_needs_an_operator_entry() {
        let plugins = tumult_plugin::discovery::bundled();
        let mut found = std::collections::BTreeSet::new();
        for plugin in &plugins.plugins {
            let manifest = &plugin.manifest;
            let actions = manifest.actions.iter().map(|action| &action.name);
            for function in actions.chain(manifest.probes.iter().map(|probe| &probe.name)) {
                if facts()
                    .targets(&manifest.name, function)
                    .iter()
                    .any(|target| target.absent_all)
                {
                    found.insert(format!("{}/{function}", manifest.name));
                }
            }
        }
        let registry = crate::native::registry();
        for name in registry.plugin_names() {
            let native = registry.get(name).expect("a registered plugin");
            for function in native.functions() {
                if !native.absent_means_all(function).is_empty() {
                    found.insert(format!("{name}/{function}"));
                }
            }
        }
        // Its `service_functions` entry is what lets a step on a service
        // leave the target out.
        assert!(!found.is_empty());
        let unmarked: Vec<&String> = found
            .iter()
            .filter(|call| {
                let (plugin, function) = call.split_once('/').expect("plugin/function");
                !listed_on_a_service(&plugins, plugin, function)
            })
            .collect();
        assert!(unmarked.is_empty(), "{unmarked:?}");
    }

    #[test]
    fn a_function_reaches_every_address_only_when_a_target_left_out_does() {
        let plugins = tumult_plugin::discovery::bundled();

        assert!(reaches_every_address(
            &plugins,
            "tumult-network",
            "add-latency"
        ));
        assert!(reaches_every_address(
            &plugins,
            "tumult-windows",
            "network_blackhole"
        ));
        assert!(!reaches_every_address(
            &plugins,
            "tumult-db-redis",
            "flush-all"
        ));
        assert!(!reaches_every_address(
            &plugins,
            "tumult-network",
            "dns-latency"
        ));
    }

    #[test]
    fn the_functions_whose_entry_names_a_value_are_those_the_file_reader_knows() {
        let plugins = tumult_plugin::discovery::bundled();
        let mut bound = std::collections::BTreeSet::new();
        for plugin in &plugins.plugins {
            let manifest = &plugin.manifest;
            let actions = manifest.actions.iter().map(|action| &action.name);
            for function in actions.chain(manifest.probes.iter().map(|probe| &probe.name)) {
                if let Some(argument) = facts().entry_names(&manifest.name, function) {
                    bound.insert((format!("{}/{function}", manifest.name), argument));
                }
            }
        }
        let registry = crate::native::registry();
        for name in registry.plugin_names() {
            let native = registry.get(name).expect("a registered plugin");
            for function in native.functions() {
                if let Some(argument) = facts().entry_names(name, function) {
                    bound.insert((format!("{name}/{function}"), argument));
                }
            }
        }
        let known: std::collections::BTreeSet<(String, String)> =
            tumult_core::tool_policy::VALUE_ENTRIES
                .iter()
                .map(|(function, argument, _)| ((*function).to_string(), (*argument).to_string()))
                .collect();
        assert_eq!(bound, known);
        for (function, argument, pattern) in tumult_core::tool_policy::VALUE_ENTRIES {
            let (plugin, name) = function.split_once('/').expect("plugin/function");
            let declared = plugins
                .find(plugin)
                .and_then(|found| found.manifest.function(name))
                .and_then(|function| {
                    function
                        .arguments
                        .iter()
                        .find(|declared| declared.name == argument)
                        .and_then(|declared| declared.pattern.clone())
                });
            assert_eq!(declared.as_deref(), Some(pattern), "{function}");
        }
    }

    #[test]
    fn the_functions_whose_entry_may_say_every_address_are_those_the_file_reader_knows() {
        let plugins = tumult_plugin::discovery::bundled();
        let mut every = std::collections::BTreeSet::new();
        for plugin in &plugins.plugins {
            let manifest = &plugin.manifest;
            let actions = manifest.actions.iter().map(|action| &action.name);
            for function in actions.chain(manifest.probes.iter().map(|probe| &probe.name)) {
                if reaches_every_address(&plugins, &manifest.name, function) {
                    every.insert(format!("{}/{function}", manifest.name));
                }
            }
        }
        let registry = crate::native::registry();
        for name in registry.plugin_names() {
            let native = registry.get(name).expect("a registered plugin");
            for function in native.functions() {
                if reaches_every_address(&plugins, name, function) {
                    every.insert(format!("{name}/{function}"));
                }
            }
        }
        let known: std::collections::BTreeSet<String> =
            tumult_core::tool_policy::EVERY_ADDRESS_ENTRIES
                .iter()
                .map(|function| (*function).to_string())
                .collect();
        assert_eq!(every, known);
    }

    #[test]
    fn a_service_drops_only_the_database_its_entry_names() {
        let plugins = tumult_plugin::discovery::bundled();
        let step = |database: &str| Provider::Script {
            plugin: "tumult-db-postgres".into(),
            function: "drop-database".into(),
            arguments: [
                ("pg_host".to_string(), serde_json::json!("db.example")),
                ("pg_database".to_string(), serde_json::json!(database)),
                ("confirm".to_string(), serde_json::json!("true")),
            ]
            .into(),
            timeout_s: None,
        };
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("tools.toon");
        std::fs::write(
            &path,
            "targets[1]: db.example\nservice_functions[1]: \"tumult-db-postgres/drop-database:orders\"\n",
        )
        .expect("the policy");
        let policy = ToolPolicy::load_first(&[path])
            .expect("the policy")
            .on_seat(Seat::Service);

        assert!(matches!(
            judge(&policy, &plugins, &step("orders")),
            Verdict::Cleared { .. }
        ));
        assert!(matches!(
            judge(&policy, &plugins, &step("billing")),
            Verdict::Refused {
                rule: tumult_core::tool_policy::Rule::FunctionNotListed { .. }
            }
        ));
    }

    #[test]
    fn a_native_function_names_its_targets() {
        assert_eq!(
            facts().targets("tumult-net", "start_proxy"),
            [
                target("listen", TargetKind::HostPort, None),
                target("upstream", TargetKind::HostPort, None),
            ]
        );
        assert_eq!(
            facts().targets("tumult-windows", "network_blackhole_rollback"),
            [target("remote_host", TargetKind::Host, None)]
        );
        assert!(facts().targets("tumult-hold", "hold").is_empty());
    }

    #[test]
    fn a_service_runs_a_bundled_step_only_at_a_listed_target() {
        let step = Provider::Script {
            plugin: "tumult-db-redis".into(),
            function: "redis-ping".into(),
            arguments: [("redis_host".to_string(), serde_json::json!("demo-redis"))].into(),
            timeout_s: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let open = |text: &str| {
            PolicyFile::from_bytes(text.as_bytes()).unwrap();
            let path = dir.path().join("tools.toon");
            std::fs::write(&path, text).unwrap();
            ToolPolicy::load_first(&[path])
                .unwrap()
                .on_seat(Seat::Service)
        };
        let plugins = tumult_plugin::discovery::bundled();

        assert_eq!(
            judge(&open(""), &plugins, &step),
            Verdict::Refused {
                rule: Rule::TargetNotListed {
                    argument: "redis_host".into()
                }
            }
        );
        assert!(matches!(
            judge(&open("targets[1]: demo-redis\n"), &plugins, &step),
            Verdict::Cleared { .. }
        ));
        assert!(matches!(
            judge(&open("").on_seat(Seat::Cli), &plugins, &step),
            Verdict::Cleared { .. }
        ));
    }

    #[test]
    fn a_cloud_id_out_of_its_form_is_refused_on_every_seat_by_its_name_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, "cloud[1]: \"azure/chaos_cancel\"\n").unwrap();
        let service = ToolPolicy::load_first(&[path])
            .unwrap()
            .on_seat(Seat::Service);
        let plugins = tumult_plugin::discovery::bundled();
        let cancel = |group: &str| Provider::Native {
            plugin: "tumult-cloud".into(),
            function: "azure_chaos_cancel".into(),
            arguments: [
                ("subscription", "00000000-0000-0000-0000-000000000000"),
                ("resource_group", group),
                ("experiment_id", "exp-1"),
            ]
            .into_iter()
            .map(|(name, value)| (name.to_string(), serde_json::json!(value)))
            .collect(),
        };
        for policy in [service.clone(), service.clone().on_seat(Seat::Cli)] {
            assert!(matches!(
                judge(&policy, &plugins, &cancel("rg-chaos")),
                Verdict::Cleared { .. }
            ));
            for group in ["rg-chaos/../../other", "rg?x=1", "..", "secret-group#"] {
                let verdict = judge(&policy, &plugins, &cancel(group));
                let Verdict::Refused { rule } = verdict else {
                    panic!("{group}: {verdict:?}");
                };
                assert_eq!(
                    rule,
                    Rule::ArgumentForm {
                        argument: "resource_group".into(),
                        function: "tumult-cloud/azure_chaos_cancel".into(),
                    }
                );
                assert!(!rule.to_string().contains(group), "{rule}");
            }
        }
    }

    /// A step of `plugin::function` with `arguments`.
    fn step(kind: &str, plugin: &str, function: &str, arguments: serde_json::Value) -> Provider {
        let serde_json::Value::Object(map) = arguments else {
            panic!("arguments are an object");
        };
        let arguments = map.into_iter().collect();
        if kind == "script" {
            return Provider::Script {
                plugin: plugin.into(),
                function: function.into(),
                arguments,
                timeout_s: None,
            };
        }
        Provider::Native {
            plugin: plugin.into(),
            function: function.into(),
            arguments,
        }
    }

    #[test]
    fn the_names_of_the_arguments_of_a_step_are_exact_on_every_seat() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, "targets[2]: \"10.0.0.0/8\", \"namespace:shop\"\n").unwrap();
        let service = ToolPolicy::load_first(&[path])
            .unwrap()
            .on_seat(Seat::Service);
        let plugins = tumult_plugin::discovery::bundled();
        let remote = |inner: serde_json::Value| {
            json!({
                "host": "10.0.0.5",
                "user": "lab",
                "plugin": "tumult-db-redis",
                "function": "redis-ping",
                "arguments": inner,
            })
        };
        // Each step: a declared name, and the step with the name twice in
        // two cases, and with the name in another case only.
        let cases: Vec<(&str, &str, &str, &str, serde_json::Value, serde_json::Value)> = vec![
            (
                "native",
                "tumult-net",
                "reachable",
                "host",
                json!({"host": "10.0.0.1", "HOST": "169.254.169.254", "port": 80}),
                json!({"Host": "169.254.169.254", "port": 80}),
            ),
            (
                "native",
                "tumult-windows",
                "network_blackhole",
                "remote_host",
                json!({"remote_host": "10.0.0.1", "Remote_Host": "8.8.8.8", "port": 80}),
                json!({"REMOTE_HOST": "10.0.0.1", "port": 80}),
            ),
            (
                "native",
                "tumult-http",
                "check",
                "url",
                json!({"url": "http://10.0.0.1/", "URL": "http://169.254.169.254/"}),
                json!({"Url": "http://10.0.0.1/"}),
            ),
            (
                "native",
                "tumult-hold",
                "noop",
                "text",
                json!({"text": "ready", "Text": "other"}),
                json!({"TEXT": "ready"}),
            ),
            (
                "native",
                "tumult-kubernetes",
                "delete_pod",
                "namespace",
                json!({"namespace": "shop", "Namespace": "kube-system", "name": "web-1"}),
                json!({"NameSpace": "shop", "name": "web-1"}),
            ),
            (
                "native",
                "tumult-ssh",
                "run_tool",
                "redis_host",
                remote(json!({"redis_host": "10.0.0.2", "REDIS_HOST": "169.254.169.254"})),
                remote(json!({"Redis_Host": "10.0.0.2"})),
            ),
            (
                "script",
                "tumult-db-redis",
                "redis-ping",
                "redis_host",
                json!({"redis_host": "10.0.0.2", "Redis_Host": "169.254.169.254"}),
                json!({"REDIS_HOST": "10.0.0.2"}),
            ),
        ];
        for policy in [service.clone(), service.clone().on_seat(Seat::Cli)] {
            for (kind, plugin, function, name, twice, other_case) in &cases {
                let verdict = judge(
                    &policy,
                    &plugins,
                    &step(kind, plugin, function, twice.clone()),
                );
                assert!(
                    matches!(&verdict, Verdict::Refused { rule: Rule::ArgumentNameTwice { argument } }
                        if argument.eq_ignore_ascii_case(name)),
                    "{plugin}/{function} twice: {verdict:?}"
                );
                let verdict = judge(
                    &policy,
                    &plugins,
                    &step(kind, plugin, function, other_case.clone()),
                );
                assert_eq!(
                    verdict,
                    Verdict::Refused {
                        rule: Rule::ArgumentNameCase {
                            argument: (*name).to_string()
                        }
                    },
                    "{plugin}/{function} in another case"
                );
            }
        }
    }

    /// One step of each native plugin, with the arguments its function
    /// reads.
    fn one_step_of_each_native_plugin() -> Vec<(&'static str, &'static str, serde_json::Value)> {
        use serde_json::json;
        vec![
            (
                "tumult-cloud",
                "gcp_compute_stop_instance",
                json!({"project": "lab-project-1", "zone": "europe-north1-a", "instance": "web-1"}),
            ),
            (
                "tumult-ssh",
                "execute",
                json!({"host": "10.0.0.5", "user": "lab", "command": "uptime"}),
            ),
            (
                "tumult-kubernetes",
                "delete_pod",
                json!({"namespace": "shop", "name": "web-1", "grace_period_seconds": 5}),
            ),
            (
                "tumult-net",
                "reachable",
                json!({"host": "10.0.0.1", "port": 80}),
            ),
            (
                "tumult-windows",
                "cpu_stress",
                json!({"workers": 2, "duration_secs": 5}),
            ),
        ]
    }

    #[test]
    fn a_name_a_native_function_does_not_declare_is_refused_on_every_seat() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        std::fs::write(
            &path,
            "targets[2]: \"10.0.0.0/8\", \"namespace:shop\"\ncloud[1]: gcp/compute_stop_instance\n",
        )
        .unwrap();
        let service = ToolPolicy::load_first(&[path])
            .unwrap()
            .on_seat(Seat::Service);
        let plugins = tumult_plugin::discovery::bundled();
        for policy in [service.clone(), service.clone().on_seat(Seat::Cli)] {
            for (plugin, function, arguments) in one_step_of_each_native_plugin() {
                let mut more = arguments.clone();
                more["imgae"] = serde_json::json!("x");
                let verdict = judge(&policy, &plugins, &step("native", plugin, function, more));
                assert_eq!(
                    verdict,
                    Verdict::Refused {
                        rule: Rule::ArgumentNotDeclared {
                            argument: "imgae".into(),
                            function: format!("{plugin}/{function}"),
                        }
                    },
                    "{plugin}/{function}"
                );
                let verdict = judge(
                    &policy,
                    &plugins,
                    &step("native", plugin, function, arguments),
                );
                assert!(
                    !matches!(
                        verdict,
                        Verdict::Refused {
                            rule: Rule::ArgumentNotDeclared { .. }
                        }
                    ),
                    "{plugin}/{function}: {verdict:?}"
                );
            }
            // A function the plugin does not have declares nothing to judge
            // by: the executor names the functions the plugin has.
            for (plugin, function) in [("tumult-net", "no_such_function"), ("tumult-nope", "act")] {
                let verdict = judge(
                    &policy,
                    &plugins,
                    &step(
                        "native",
                        plugin,
                        function,
                        serde_json::json!({"imgae": "x"}),
                    ),
                );
                assert!(
                    !matches!(
                        verdict,
                        Verdict::Refused {
                            rule: Rule::ArgumentNotDeclared { .. }
                        }
                    ),
                    "{plugin}/{function}: {verdict:?}"
                );
            }
        }
    }
}
