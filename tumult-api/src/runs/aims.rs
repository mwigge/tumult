//! What the steps of a plan aim at: the arguments that name a target, and
//! how many different targets a plan names.

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};
use tumult_core::types::{Activity, ActivityType, Experiment, Provider};

/// The arguments that name what a step aims at, the closest first: a step
/// on a container that also names the server in it aims at the container.
const AIMS: &[&str] = &[
    "container_id",
    "container",
    "target_container",
    "target",
    "pg_host",
    "mysql_host",
    "redis_host",
    "kafka_bootstrap",
    "upstream",
    "remote_host",
    "target_host",
    "host",
    "ping_host",
    "target_ip",
    "broker_ip",
    "cluster_ips",
    "dns_domain",
    "dns_server",
    "url",
    "pod",
    "name",
    "label_selector",
    "selector",
    "namespace",
    "instance_id",
    "instance",
    "experiment_id",
    "experiment_template_id",
    "process",
    "pattern",
    "image",
    "pid",
    "interface",
    "iface",
];

/// The arguments that say more of a target and are none of their own.
const BESIDE: &[&str] = &["listen", "dns_redirect"];

/// The aims that hold an address with a port, or a URL.
const WITH_A_PORT: &[&str] = &["kafka_bootstrap", "upstream", "url"];

/// The steps that reach nothing outside the run, or only end a fault of
/// their own plugin without naming it. `None` is every function.
const REACH_NOTHING: &[(&str, Option<&str>)] = &[
    ("tumult-hold", None),
    ("tumult-agentic", None),
    ("tumult-net", Some("stop_proxy")),
    ("tumult-loadtest", Some("k6-stop")),
    ("tumult-network", Some("block-dns-rollback")),
    ("tumult-network", Some("redirect-dns-rollback")),
    ("tumult-network", Some("reset-tc")),
    ("tumult-timewarp", Some("restore-clock")),
    ("tumult-timewarp", Some("stop-entropy-drain")),
];

/// Whether the argument `name` of a function of `plugin` names a target.
/// The names of `tumult-rehearsal` are files in the folder of the run.
fn names_a_target(plugin: &str, name: &str) -> bool {
    plugin != "tumult-rehearsal" && (AIMS.contains(&name) || BESIDE.contains(&name))
}

/// The arguments of a step that name its target. A tool that `run_tool`
/// starts on another host has its own in `arguments`.
pub(super) fn target_arguments(provider: &Provider) -> Map<String, Value> {
    let (Provider::Native {
        plugin, arguments, ..
    }
    | Provider::Script {
        plugin, arguments, ..
    }) = provider
    else {
        return Map::new();
    };
    let mut named: Map<String, Value> = arguments
        .iter()
        .filter(|(name, _)| names_a_target(plugin, name))
        .map(|(name, value)| (name.clone(), shown(value)))
        .collect();
    let tool = arguments.get("plugin").and_then(Value::as_str);
    let inner = arguments.get("arguments").and_then(Value::as_object);
    if let (Some(tool), Some(inner)) = (tool, inner) {
        let of_tool = inner.iter().filter(|(name, _)| names_a_target(tool, name));
        named.extend(of_tool.map(|(name, value)| (name.clone(), shown(value))));
    }
    named
}

/// `value`, an address without what can be a secret in it.
fn shown(value: &Value) -> Value {
    value.as_str().map_or_else(
        || value.clone(),
        |text| tumult_core::types::shown_address(text).into(),
    )
}

/// One target: its name, and the namespace it is in.
type Target = (String, Option<String>);

/// The target that the arguments `named` of a step aim at.
fn aim_of(named: &Map<String, Value>) -> Option<Target> {
    let (key, name) = AIMS
        .iter()
        .find_map(|key| Some((*key, plain(named.get(*key)?)?)))?;
    let name = if WITH_A_PORT.contains(&key) {
        host_of(&name).to_string()
    } else {
        name
    };
    let namespace = named.get("namespace").and_then(plain);
    Some((name, namespace.filter(|_| key != "namespace")))
}

/// `value` as a name: a text that is not empty, or a number.
fn plain(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.trim().to_string()).filter(|text| !text.is_empty()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// The host of a URL or of `host:port`; any other text as it is.
fn host_of(text: &str) -> &str {
    let after = text.split_once("://").map_or(text, |(_, rest)| rest);
    let place = after.split(['/', '?', '#']).next().unwrap_or(after);
    let place = place.rsplit_once('@').map_or(place, |(_, host)| host);
    match place.split_once(':') {
        Some((host, port)) if !host.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => place,
    }
}

fn reaches_nothing(provider: &Provider) -> bool {
    let (Provider::Native {
        plugin, function, ..
    }
    | Provider::Script {
        plugin, function, ..
    }) = provider
    else {
        return false;
    };
    REACH_NOTHING
        .iter()
        .any(|(owner, only)| owner == plugin && only.is_none_or(|only| only == function))
}

/// What the action steps of `experiment` aim at: each target once, in the
/// order of the steps, and how many steps act and name none.
pub(super) fn affects(experiment: &Experiment) -> Value {
    let acts = |step: &&Activity| {
        step.activity_type == ActivityType::Action && !reaches_nothing(&step.provider)
    };
    let aims: Vec<Option<Target>> = experiment
        .method
        .iter()
        .filter(acts)
        .map(|step| aim_of(&target_arguments(&step.provider)))
        .collect();
    let mut seen = BTreeSet::new();
    let targets: Vec<Value> = aims
        .iter()
        .flatten()
        .filter(|target| seen.insert(*target))
        .map(|(name, namespace)| json!({"name": name, "namespace": namespace}))
        .collect();
    json!({
        "targets": targets,
        "steps_without_target": aims.iter().filter(|aim| aim.is_none()).count(),
    })
}

/// The target the definition declares, or `null`.
pub(super) fn declared(experiment: &Experiment) -> Value {
    let target = experiment.target.as_ref();
    target.map_or(
        Value::Null,
        |target| json!({"system": target.system, "environment": target.environment}),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tumult_plugin::manifest::ScriptArgument;

    use super::*;

    fn step(plugin: &str, function: &str, arguments: Value) -> Activity {
        serde_json::from_value(json!({
            "name": function,
            "activity_type": "action",
            "provider": {
                "type": "native",
                "plugin": plugin,
                "function": function,
                "arguments": arguments,
            },
        }))
        .expect("a step")
    }

    fn plan(method: Vec<Activity>) -> Experiment {
        Experiment {
            method,
            ..Experiment::default()
        }
    }

    /// The names of the targets of a plan with the one step.
    fn aims(plugin: &str, function: &str, arguments: Value) -> Vec<String> {
        let found = affects(&plan(vec![step(plugin, function, arguments)]));
        let targets = found["targets"].as_array().expect("targets").iter();
        targets
            .map(|one| one["name"].as_str().expect("a name").to_string())
            .collect()
    }

    /// The arguments with a kind of target that a fault does not aim at.
    const NO_AIM: &[(&str, &str)] = &[("otel_endpoint", "where a load test sends its telemetry")];

    /// Each argument of each action and probe of the bundled plugins.
    fn script_arguments() -> Vec<(String, String, ScriptArgument)> {
        let mut found = Vec::new();
        for plugin in tumult_plugin::discovery::bundled().plugins {
            let manifest = &plugin.manifest;
            let actions = manifest.actions.iter().map(|a| (&a.name, &a.arguments));
            let probes = manifest.probes.iter().map(|p| (&p.name, &p.arguments));
            for (function, declared) in actions.chain(probes) {
                for argument in declared {
                    found.push((manifest.name.clone(), function.clone(), argument.clone()));
                }
            }
        }
        found
    }

    #[test]
    fn every_argument_that_a_manifest_calls_a_target_is_known() {
        let all = script_arguments();
        let targets = all.iter().filter(|(_, _, a)| a.target.is_some());
        assert!(targets.clone().count() > 90, "{}", targets.count());
        let unknown: Vec<String> = targets
            .filter(|(plugin, _, a)| {
                !names_a_target(plugin, &a.name) && !NO_AIM.iter().any(|(n, _)| *n == a.name)
            })
            .map(|(plugin, function, a)| format!("{plugin}::{function} {}", a.name))
            .collect();
        assert!(unknown.is_empty(), "add to AIMS or NO_AIM: {unknown:#?}");
    }

    /// The arguments of the native plugins that name no target.
    const NATIVE_REST: &[&str] = &[
        "arguments",
        "body",
        "body_contains",
        "body_regex",
        "command",
        "command_timeout_s",
        "connect_timeout_s",
        "corrupt_prob",
        "count",
        "cpu_workers",
        "deadline_s",
        "delay_ms",
        "duration_s",
        "duration_secs",
        "expect_status",
        "follow_redirects",
        "function",
        "gap_ms",
        "grace_period_seconds",
        "greeting",
        "headers",
        "host_key_policy",
        "interval_s",
        "jitter_ms",
        "json",
        "json_equals",
        "json_pointer",
        "key_file",
        "mem_bytes",
        "method",
        "pack",
        "pad_path",
        "phase",
        "plugin",
        "policy",
        "port",
        "probability",
        "project",
        "rate_bps",
        "region",
        "replicas",
        "resource_group",
        "response_headers",
        "seconds",
        "seed",
        "slice_bytes",
        "subscription",
        "terminate_prob",
        "text",
        "timeout_s",
        "user",
        "wait_s",
        "workers",
        "zone",
    ];

    #[test]
    fn every_argument_of_a_native_plugin_is_a_target_or_known_to_be_none() {
        let registry = tumult_exec::native_registry();
        let mut unknown = BTreeSet::new();
        for plugin in registry.plugin_names() {
            let native = registry.get(plugin).expect("a plugin");
            for function in native.functions() {
                for (name, _) in native.targets(function) {
                    assert!(names_a_target(plugin, name), "{plugin}::{function} {name}");
                }
                for argument in native.arguments(function) {
                    let known = names_a_target(plugin, argument.name);
                    if !known && !NATIVE_REST.contains(&argument.name) {
                        unknown.insert(argument.name);
                    }
                }
            }
        }
        assert!(unknown.is_empty(), "AIMS or NATIVE_REST: {unknown:?}");
    }

    /// The actions that name no target: they act on the machine they run
    /// on, or on what an earlier step left there.
    const NAMELESS: &[(&str, &str)] = &[
        ("tumult-kafka", "kill-broker"),
        ("tumult-loadtest", "k6-start"),
        ("tumult-loadtest", "k6-stop"),
        ("tumult-network", "block-dns-rollback"),
        ("tumult-network", "redirect-dns-rollback"),
        ("tumult-stress", "combined-stress"),
        ("tumult-stress", "cpu-stress"),
        ("tumult-stress", "io-stress"),
        ("tumult-stress", "memory-stress"),
        ("tumult-timewarp", "advance-clock-past-cert-expiry"),
        ("tumult-timewarp", "entropy-drain"),
        ("tumult-timewarp", "restore-clock"),
        ("tumult-timewarp", "rng-pressure"),
        ("tumult-timewarp", "stop-entropy-drain"),
        ("tumult-timewarp", "token-ttl"),
    ];

    #[test]
    fn every_action_names_a_target_or_is_known_to_name_none() {
        let mut nameless = BTreeSet::new();
        for plugin in tumult_plugin::discovery::bundled().plugins {
            let name = plugin.manifest.name.as_str();
            // Its names are files in the folder of the run.
            if name == "tumult-rehearsal" {
                continue;
            }
            for action in &plugin.manifest.actions {
                let has_one = action
                    .arguments
                    .iter()
                    .any(|a| names_a_target(name, &a.name) && AIMS.contains(&a.name.as_str()));
                if !has_one {
                    nameless.insert((name.to_string(), action.name.clone()));
                }
            }
        }
        let known: BTreeSet<(String, String)> = NAMELESS
            .iter()
            .map(|(plugin, action)| ((*plugin).to_string(), (*action).to_string()))
            .collect();
        assert_eq!(nameless, known);
    }

    #[test]
    fn each_step_that_reaches_nothing_is_a_function_that_is_there() {
        let bundled = tumult_plugin::discovery::bundled();
        let registry = tumult_exec::native_registry();
        for (plugin, function) in REACH_NOTHING {
            let native = registry.get(plugin);
            let script = bundled.find(plugin);
            assert!(native.is_some() || script.is_some(), "{plugin}");
            let Some(function) = function else {
                continue;
            };
            let there = native.is_some_and(|n| n.functions().contains(function))
                || script.is_some_and(|s| s.manifest.function(function).is_some());
            assert!(there, "{plugin}::{function}");
        }
    }

    #[test]
    fn a_step_aims_at_its_container_and_not_at_the_server_in_it() {
        let arguments = json!({"container_id": "db-1", "pg_host": "localhost"});
        assert_eq!(
            aims("tumult-db-postgres", "kill-connections", arguments),
            ["db-1"]
        );
    }

    #[test]
    fn a_target_in_a_url_or_with_a_port_is_its_host() {
        for (plugin, function, arguments, host) in [
            (
                "tumult-http",
                "send",
                json!({"url": "https://shop.lab:8443/a?b#c"}),
                "shop.lab",
            ),
            (
                "tumult-http",
                "send",
                json!({"url": "http://u:p@shop.lab/a"}),
                "shop.lab",
            ),
            (
                "tumult-net",
                "inject_latency",
                json!({"listen": "127.0.0.1:1", "upstream": "redis:6379"}),
                "redis",
            ),
            (
                "tumult-kafka",
                "create-topic",
                json!({"kafka_bootstrap": "k1:9092,k2:9092"}),
                "k1:9092,k2:9092",
            ),
            (
                "tumult-net",
                "inject_latency",
                json!({"upstream": "[fd00::1]:80"}),
                "[fd00::1]:80",
            ),
            (
                "tumult-net",
                "inject_latency",
                json!({"upstream": ":80"}),
                ":80",
            ),
            ("tumult-ssh", "execute", json!({"host": "a:22"}), "a:22"),
        ] {
            assert_eq!(aims(plugin, function, arguments), [host]);
        }
    }

    #[test]
    fn a_tool_on_another_host_aims_at_the_target_of_the_tool() {
        let arguments = |plugin: &str, inner: Value| json!({"host": "node-1", "plugin": plugin, "function": "x", "arguments": inner});
        let paused = arguments("tumult-containers", json!({"container_id": "db-1"}));
        assert_eq!(aims("tumult-ssh", "run_tool", paused), ["db-1"]);
        let wrote = arguments("tumult-rehearsal", json!({"name": "a-file"}));
        assert_eq!(aims("tumult-ssh", "run_tool", wrote), ["node-1"]);
    }

    #[test]
    fn a_file_of_a_rehearsal_is_no_target() {
        let wrote = json!({"area": "a", "name": "ledger"});
        let found = affects(&plan(vec![step("tumult-rehearsal", "write-file", wrote)]));
        assert_eq!(found, json!({"targets": [], "steps_without_target": 1}));
    }

    #[test]
    fn one_name_in_two_namespaces_is_two_targets() {
        let pod = |namespace: &str| {
            let arguments = json!({"namespace": namespace, "name": "web"});
            step("tumult-kubernetes", "delete_pod", arguments)
        };
        let found = affects(&plan(vec![pod("shop"), pod("bank"), pod("shop")]));
        assert_eq!(
            found["targets"],
            json!([
                {"name": "web", "namespace": "shop"},
                {"name": "web", "namespace": "bank"},
            ])
        );
        let policy = json!({"namespace": "shop", "policy": {}});
        let found = affects(&plan(vec![step(
            "tumult-kubernetes",
            "apply_network_policy",
            policy,
        )]));
        assert_eq!(
            found["targets"],
            json!([{"name": "shop", "namespace": null}])
        );
    }

    #[test]
    fn a_wait_and_the_end_of_a_fault_are_no_step_without_a_target() {
        let stop = json!({"listen": "127.0.0.1:1"});
        let found = affects(&plan(vec![
            step("tumult-hold", "hold", json!({"duration_s": 1})),
            step("tumult-net", "stop_proxy", stop),
            step("tumult-net", "inject_latency", json!({})),
        ]));
        assert_eq!(found, json!({"targets": [], "steps_without_target": 1}));
    }

    #[test]
    fn a_process_id_is_a_name_and_an_empty_text_is_none() {
        assert_eq!(
            aims("tumult-process", "kill-process", json!({"pid": 42})),
            ["42"]
        );
        assert!(aims("tumult-process", "kill-process", json!({"name": " "})).is_empty());
    }

    #[test]
    fn a_command_names_no_target() {
        let provider = Provider::Process {
            path: "sh".into(),
            arguments: vec![],
            env: HashMap::new(),
            timeout_s: None,
        };
        assert!(target_arguments(&provider).is_empty());
    }
}
