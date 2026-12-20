//! Curated starter templates.
//!
//! Each template is a parameterized TOON experiment (with `${param}`
//! placeholders) plus a set of documented parameters and their defaults.
//! Instantiation substitutes the parameters (defaults overlaid with caller
//! overrides) via the core [`apply_vars`]
//! machinery, then validates the result — so every template, with its
//! defaults or any override, produces an experiment that passes
//! `tumult validate`.

use std::collections::HashMap;

use indexmap::IndexMap;

use tumult_core::engine::{apply_vars, parse_experiment, validate_experiment};
use tumult_core::types::{Activity, ActivityType, Experiment, Provider};

use crate::builder::{encode_experiment, AuthoringError};
use crate::catalog::{ActionKind, CatalogAction, Domain, FaultCatalog};

/// A single template parameter with a documented default.
#[derive(Debug, Clone, Copy)]
pub struct TemplateParam {
    /// Parameter name, referenced as `${name}` in the template body.
    pub name: &'static str,
    /// Default value used when the caller does not override it.
    pub default: &'static str,
    /// One-line human description.
    pub description: &'static str,
}

/// A curated starter template.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    /// Stable identifier used with `tumult new --from <name>`.
    pub name: &'static str,
    /// One-line description.
    pub description: &'static str,
    /// Fault domain this template belongs to.
    pub domain: Domain,
    /// Fill-in parameters and their defaults.
    pub params: &'static [TemplateParam],
    /// Embedded TOON body with `${param}` placeholders.
    body: &'static str,
}

macro_rules! param {
    ($name:literal, $default:literal, $desc:literal) => {
        TemplateParam {
            name: $name,
            default: $default,
            description: $desc,
        }
    };
}

const NET_LATENCY_PARAMS: &[TemplateParam] = &[
    param!(
        "target",
        "127.0.0.1",
        "Host to ping for the steady-state probe"
    ),
    param!("iface", "lo", "Network interface to apply netem to"),
    param!("delay", "100ms", "Added latency, as tc netem reads it"),
];

const PG_KILL_PARAMS: &[TemplateParam] = &[
    param!(
        "container",
        "docker-postgres-1",
        "PostgreSQL container name"
    ),
    param!("pg_user", "tumult", "PostgreSQL user"),
    param!("pg_database", "tumult_test", "PostgreSQL database"),
];

const CPU_STRESS_PARAMS: &[TemplateParam] = &[
    param!("target", "localhost", "Logical target label"),
    param!("cpus", "2", "Number of CPU workers"),
    param!("seconds", "5", "Stress duration in seconds"),
];

const MEMORY_STRESS_PARAMS: &[TemplateParam] = &[
    param!("target", "localhost", "Logical target label"),
    param!("workers", "1", "Number of VM stress workers"),
    param!("bytes", "256M", "Memory per worker, e.g. 256M"),
    param!("seconds", "5", "Stress duration in seconds"),
];

const REDIS_FLUSH_PARAMS: &[TemplateParam] = &[
    param!("container", "docker-redis-1", "Redis container name"),
    param!(
        "scratch_db",
        "15",
        "Redis logical DB index to seed and flush"
    ),
];

const CONTAINER_PAUSE_PARAMS: &[TemplateParam] = &[param!(
    "container",
    "docker-redis-1",
    "Container to pause and unpause"
)];

/// The SSH steps of `ssh-stress` take any host key and keep none, as the
/// SSH examples do and as the old `ssh -o StrictHostKeyChecking=no -o
/// UserKnownHostsFile=/dev/null` did: no `known_hosts` file is read or
/// written. They wait 10 s for the connection and 10 s (30 s for the
/// stress) for the command, as the old steps did.
const SSH_STRESS_PARAMS: &[TemplateParam] = &[
    param!("ssh_host", "localhost", "SSH host"),
    param!("ssh_port", "12222", "SSH port"),
    param!("ssh_user", "tumult", "SSH user"),
    param!("ssh_key", "/tmp/tumult-test-key", "SSH private key path"),
    param!("cpus", "1", "Number of remote CPU workers"),
    param!("duration", "3s", "Remote stress duration, e.g. 3s"),
];

const K8S_POD_PARAMS: &[TemplateParam] = &[
    param!("namespace", "default", "Kubernetes namespace"),
    param!("deployment", "nginx-test", "Deployment name to scale"),
    param!(
        "label_selector",
        "app=nginx-test",
        "Pod label selector for readiness"
    ),
    param!("replicas", "2", "Steady-state replica count to restore"),
    param!(
        "scaled_replicas",
        "1",
        "Reduced replica count during the fault"
    ),
];

const CLOCK_SKEW_PARAMS: &[TemplateParam] = &[
    param!("target", "demo-app", "Logical target label"),
    param!(
        "health_url",
        "http://demo-app:8080/health",
        "Health endpoint URL"
    ),
    param!(
        "health_pattern",
        "ok",
        "Regex the health response must match"
    ),
    param!(
        "skew_seconds",
        "3600",
        "Seconds to skew the perceived clock forward"
    ),
];

const AGENTIC_SMOKE_PARAMS: &[TemplateParam] = &[
    param!(
        "scenario",
        "malformed-json-recovery",
        "Agentic scenario pack name"
    ),
    param!("adapter", "fake-http", "Deterministic local adapter"),
    param!(
        "contract",
        "recovers-from-malformed-output",
        "Contract asserted after the fault"
    ),
];

/// The name of the starter template: a first experiment that reads the
/// local system and injects no fault. `tumult init` writes it.
pub const STARTER: &str = "starter";

/// All curated templates, in a stable order.
#[must_use]
pub fn all_templates() -> Vec<Template> {
    vec![
        Template {
            name: STARTER,
            description: "A first experiment: read the local system, inject no fault",
            domain: Domain::Other,
            params: &[],
            body: include_str!("templates/starter.toon"),
        },
        Template {
            name: "net-latency",
            description: "Add network latency (tc netem) and verify connectivity survives",
            domain: Domain::Network,
            params: NET_LATENCY_PARAMS,
            body: include_str!("templates/net-latency.toon"),
        },
        Template {
            name: "pg-kill-connections",
            description: "Terminate idle PostgreSQL backends and verify recovery",
            domain: Domain::Database,
            params: PG_KILL_PARAMS,
            body: include_str!("templates/pg-kill-connections.toon"),
        },
        Template {
            name: "cpu-stress",
            description: "Inject CPU stress with stress-ng and verify responsiveness",
            domain: Domain::Resource,
            params: CPU_STRESS_PARAMS,
            body: include_str!("templates/cpu-stress.toon"),
        },
        Template {
            name: "memory-stress",
            description: "Inject memory pressure with stress-ng and verify responsiveness",
            domain: Domain::Resource,
            params: MEMORY_STRESS_PARAMS,
            body: include_str!("templates/memory-stress.toon"),
        },
        Template {
            name: "redis-flush",
            description: "Seed and flush a Redis scratch DB and verify Redis recovers",
            domain: Domain::State,
            params: REDIS_FLUSH_PARAMS,
            body: include_str!("templates/redis-flush.toon"),
        },
        Template {
            name: "container-pause",
            description: "Pause and unpause a container and verify it recovers",
            domain: Domain::Container,
            params: CONTAINER_PAUSE_PARAMS,
            body: include_str!("templates/container-pause.toon"),
        },
        Template {
            name: "ssh-stress",
            description: "Run stress-ng on a remote host over SSH and verify reachability",
            domain: Domain::Process,
            params: SSH_STRESS_PARAMS,
            body: include_str!("templates/ssh-stress.toon"),
        },
        Template {
            name: "k8s-pod-fault",
            description: "Scale a Kubernetes deployment down and back up via the native plugin",
            domain: Domain::Container,
            params: K8S_POD_PARAMS,
            body: include_str!("templates/k8s-pod-fault.toon"),
        },
        Template {
            name: "clock-skew",
            description: "Skew the perceived clock (timewarp) and verify the service stays healthy",
            domain: Domain::Time,
            params: CLOCK_SKEW_PARAMS,
            body: include_str!("templates/clock-skew.toon"),
        },
        Template {
            name: "agentic-smoke",
            description: "Deterministic local agentic AI malformed-output smoke test",
            domain: Domain::Agentic,
            params: AGENTIC_SMOKE_PARAMS,
            body: include_str!("templates/agentic-smoke.toon"),
        },
    ]
}

/// Look up a template by name.
#[must_use]
pub fn find_template(name: &str) -> Option<Template> {
    all_templates().into_iter().find(|t| t.name == name)
}

impl Template {
    /// The parameter with the given name, if any.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&TemplateParam> {
        self.params.iter().find(|p| p.name == name)
    }

    /// Why `key` cannot be set: the parameters this template has, or that
    /// it has none.
    fn not_a_parameter(&self, key: &str) -> String {
        if self.params.is_empty() {
            return format!(
                "'{key}' is not a parameter of template '{}', which takes none",
                self.name
            );
        }
        let valid: Vec<&str> = self.params.iter().map(|p| p.name).collect();
        format!(
            "'{key}' is not a parameter of template '{}' (valid: {})",
            self.name,
            valid.join(", ")
        )
    }

    /// Instantiate this template into a validated [`Experiment`].
    ///
    /// `overrides` supplies `key=value` parameter values that replace the
    /// defaults. Every override key must name a declared parameter.
    ///
    /// # Errors
    ///
    /// Returns [`AuthoringError::BadOverride`] if an override names an unknown
    /// parameter, [`AuthoringError::Instantiate`] if parsing or substitution
    /// fails, or [`AuthoringError::Validation`] if the result does not
    /// validate.
    pub fn instantiate<S: std::hash::BuildHasher>(
        &self,
        overrides: &HashMap<String, String, S>,
    ) -> Result<Experiment, AuthoringError> {
        // Reject unknown override keys so typos surface immediately.
        for key in overrides.keys() {
            if self.param(key).is_none() {
                return Err(AuthoringError::BadOverride(self.not_a_parameter(key)));
            }
        }

        // Defaults overlaid with overrides.
        let mut vars: HashMap<String, String> = self
            .params
            .iter()
            .map(|p| (p.name.to_string(), p.default.to_string()))
            .collect();
        for (k, v) in overrides {
            vars.insert(k.clone(), v.clone());
        }

        let experiment =
            parse_experiment(self.body).map_err(|e| AuthoringError::Instantiate(e.to_string()))?;
        let substituted = apply_vars(&experiment, &vars)
            .map_err(|e| AuthoringError::Instantiate(e.to_string()))?;
        validate_experiment(&substituted).map_err(|e| AuthoringError::Validation(e.to_string()))?;
        Ok(substituted)
    }

    /// Instantiate and serialize to TOON.
    ///
    /// # Errors
    ///
    /// Propagates errors from [`Template::instantiate`] and TOON encoding.
    pub fn instantiate_toon<S: std::hash::BuildHasher>(
        &self,
        overrides: &HashMap<String, String, S>,
    ) -> Result<String, AuthoringError> {
        let experiment = self.instantiate(overrides)?;
        encode_experiment(&experiment)
    }
}

/// The [`STARTER`] experiment.
///
/// # Errors
///
/// Returns the errors of [`Template::instantiate`].
pub fn starter() -> Result<Experiment, AuthoringError> {
    let template =
        find_template(STARTER).ok_or_else(|| AuthoringError::UnknownTemplate(STARTER.into()))?;
    template.instantiate(&HashMap::new())
}

/// The [`STARTER`] experiment whose first step reads the first probe of
/// the script plugin `plugin` in `catalog`. A native plugin is compiled in
/// and not in the catalog: it gets the plain [`starter`].
///
/// # Errors
///
/// Returns [`AuthoringError::PluginWithoutProbe`] when `plugin` is not
/// native and `catalog` has no probe of it, and otherwise the errors of
/// [`starter`].
pub fn starter_for(catalog: &FaultCatalog, plugin: &str) -> Result<Experiment, AuthoringError> {
    if crate::builder::NATIVE_PLUGINS.contains(&plugin) {
        return starter();
    }
    let probe = catalog
        .all_actions()
        .find(|a| a.plugin == plugin && a.kind == ActionKind::Probe)
        .ok_or_else(|| AuthoringError::PluginWithoutProbe {
            plugin: plugin.to_string(),
            installed: plugins_with_a_probe(catalog),
        })?;
    let mut experiment = starter()?;
    experiment.method.insert(0, reading(probe));
    validate_experiment(&experiment).map_err(|e| AuthoringError::Validation(e.to_string()))?;
    Ok(experiment)
}

/// A step that reads `probe` with no arguments.
fn reading(probe: &CatalogAction) -> Activity {
    Activity {
        name: probe.name.clone(),
        activity_type: ActivityType::Probe,
        provider: Provider::Script {
            plugin: probe.plugin.clone(),
            function: probe.name.clone(),
            arguments: HashMap::new(),
            timeout_s: None,
        },
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
    }
}

/// The plugins of `catalog` with a probe, sorted, or `none`.
fn plugins_with_a_probe(catalog: &FaultCatalog) -> String {
    let mut plugins: Vec<&str> = catalog
        .all_actions()
        .filter(|a| a.kind == ActionKind::Probe)
        .map(|a| a.plugin.as_str())
        .collect();
    plugins.sort_unstable();
    plugins.dedup();
    if plugins.is_empty() {
        return "none".to_string();
    }
    plugins.join(", ")
}

/// Parse `key=value` override strings into a map.
///
/// # Errors
///
/// Returns [`AuthoringError::BadOverride`] for any entry lacking a `=`.
pub fn parse_overrides(sets: &[String]) -> Result<IndexMap<String, String>, AuthoringError> {
    let mut map = IndexMap::new();
    for entry in sets {
        let (k, v) = entry
            .split_once('=')
            .ok_or_else(|| AuthoringError::BadOverride(entry.clone()))?;
        map.insert(k.trim().to_string(), v.to_string());
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn there_are_eleven_templates_with_unique_names() {
        let templates = all_templates();
        assert_eq!(templates.len(), 11);
        let mut names: Vec<&str> = templates.iter().map(|t| t.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 11, "template names must be unique");
    }

    /// A catalog with the plugin `lab-target`, one action and one probe.
    fn lab_catalog() -> FaultCatalog {
        let entry = |name: &str, kind: ActionKind| CatalogAction {
            takes_no_arguments: false,
            plugin: "lab-target".into(),
            name: name.into(),
            description: String::new(),
            kind,
            args: vec![],
        };
        FaultCatalog {
            plugins: Vec::new(),
            domains: vec![crate::catalog::CatalogDomain {
                domain: Domain::Other,
                label: "Other".into(),
                actions: vec![
                    entry("take-down", ActionKind::Action),
                    entry("read", ActionKind::Probe),
                    // A plugin with an action and no probe.
                    CatalogAction {
                        plugin: "lab-cache".into(),
                        ..entry("flush", ActionKind::Action)
                    },
                ],
            }],
        }
    }

    #[test]
    fn the_starter_reads_the_local_system_and_injects_no_fault() {
        let experiment = starter().unwrap();

        assert!(experiment.steady_state_hypothesis.is_some());
        assert_eq!(experiment.method.len(), 2);
        assert!(experiment
            .method
            .iter()
            .all(|step| step.activity_type == ActivityType::Probe
                && matches!(step.provider, Provider::Process { .. })));
        assert!(experiment.rollbacks.is_empty());
    }

    #[test]
    fn the_starter_for_a_plugin_first_reads_its_first_probe() {
        let experiment = starter_for(&lab_catalog(), "lab-target").unwrap();

        let first = &experiment.method[0];
        assert_eq!(first.name, "read");
        assert_eq!(first.activity_type, ActivityType::Probe);
        assert!(
            matches!(&first.provider, Provider::Script { plugin, function, .. }
                if plugin == "lab-target" && function == "read"),
            "{first:?}"
        );
        assert_eq!(experiment.method.len(), 3);
    }

    #[test]
    fn the_starter_for_a_native_plugin_is_the_plain_starter() {
        // Native plugins are compiled in, not in the script catalog: `tumult
        // init --plugin tumult-kubernetes` worked before and still works.
        let empty = FaultCatalog::default();

        let experiment = starter_for(&empty, "tumult-kubernetes").unwrap();

        assert_eq!(experiment, starter().unwrap());
    }

    #[test]
    fn the_starter_for_a_plugin_without_a_probe_names_the_ones_with_one() {
        let err = starter_for(&lab_catalog(), "lab-cache").unwrap_err();

        assert_eq!(
            err.to_string(),
            "no script plugin 'lab-cache' with a probe is installed \
             (plugins with a probe: lab-target)"
        );
        let empty = FaultCatalog::default();
        assert!(starter_for(&empty, "lab-target")
            .unwrap_err()
            .to_string()
            .ends_with("(plugins with a probe: none)"));
    }

    #[test]
    fn every_template_validates_with_defaults() {
        for template in all_templates() {
            let empty: HashMap<String, String> = HashMap::new();
            let exp = template.instantiate(&empty).unwrap_or_else(|e| {
                panic!("template '{}' failed to instantiate: {e}", template.name)
            });
            assert!(
                !exp.method.is_empty(),
                "template '{}' must have a method",
                template.name
            );
            assert!(
                exp.steady_state_hypothesis.is_some(),
                "template '{}' must declare a steady-state hypothesis",
                template.name
            );
        }
    }

    /// The steps of a template body that run a program, each with its
    /// program and its arguments.
    fn programs_of(body: &str) -> Vec<(String, Vec<String>)> {
        let experiment = parse_experiment(body).unwrap();
        let probes = experiment
            .steady_state_hypothesis
            .into_iter()
            .flat_map(|h| h.probes);
        experiment
            .method
            .into_iter()
            .chain(experiment.rollbacks)
            .chain(probes)
            .filter_map(|step| match step.provider {
                Provider::Process {
                    path, arguments, ..
                } => Some((path, arguments)),
                _ => None,
            })
            .collect()
    }

    /// A value of a template reaches a shell line only as one of the
    /// arguments after it, `$1` and on: never in the program or the line.
    #[test]
    fn no_template_pastes_a_value_into_a_shell_line() {
        let pasted: Vec<String> = all_templates()
            .iter()
            .flat_map(|template| {
                programs_of(template.body)
                    .into_iter()
                    .filter(|(path, arguments)| {
                        let line = match arguments.first().map(String::as_str) {
                            Some("-c") => arguments.get(1),
                            _ => None,
                        };
                        path.contains("${")
                            || line.is_some_and(|line| line.contains("${"))
                            || (line.is_none() && arguments.iter().any(|a| a.contains("${")))
                    })
                    .map(move |(path, arguments)| {
                        format!("{}: {path} {}", template.name, arguments.join(" "))
                    })
            })
            .collect();

        assert!(pasted.is_empty(), "{}", pasted.join("\n"));
    }

    #[test]
    fn the_latency_template_runs_tc_through_sudo_as_before_and_its_reset_fails_when_tc_fails() {
        let template = find_template("net-latency").unwrap();
        let experiment = template
            .instantiate(&HashMap::from([
                ("iface".to_string(), "eth1".to_string()),
                ("delay".to_string(), "250ms".to_string()),
            ]))
            .unwrap();
        let line = |name: &str| {
            experiment
                .method
                .iter()
                .chain(&experiment.rollbacks)
                .find(|step| step.name == name)
                .map(|step| match &step.provider {
                    Provider::Process {
                        path, arguments, ..
                    } => format!("{path} {}", arguments.join(" | ")),
                    other => panic!("{name}: {other:?}"),
                })
                .unwrap()
        };

        assert_eq!(
            line("add-latency"),
            "sh -c | sudo tc qdisc add dev \"$1\" root netem delay \"$2\" && echo added \
             | net-latency | eth1 | 250ms"
        );
        assert_eq!(
            line("reset-tc"),
            "sh -c | sudo tc qdisc del dev \"$1\" root && echo reset | net-latency | eth1"
        );
        assert_eq!(
            line("ensure-tc-reset"),
            "sh -c | sudo tc qdisc del dev \"$1\" root 2>/dev/null || true | net-latency | eth1"
        );
    }

    #[test]
    fn the_ssh_template_takes_any_host_key_keeps_none_and_waits_as_before() {
        let template = find_template("ssh-stress").unwrap();
        let experiment = template
            .instantiate(&HashMap::from([
                ("ssh_port".to_string(), "2222".to_string()),
                ("duration".to_string(), "7s".to_string()),
            ]))
            .unwrap();
        let probes = experiment
            .steady_state_hypothesis
            .iter()
            .flat_map(|hypothesis| hypothesis.probes.iter());
        let steps: Vec<_> = experiment.method.iter().chain(probes).collect();

        assert_eq!(steps.len(), 3);
        for step in steps {
            let Provider::Native {
                plugin,
                function,
                arguments,
            } = &step.provider
            else {
                panic!("{}: {:?}", step.name, step.provider);
            };
            let waits = if step.name == "ssh-cpu-stress" {
                30
            } else {
                10
            };
            assert_eq!(
                (plugin.as_str(), function.as_str()),
                ("tumult-ssh", "execute")
            );
            assert_eq!(arguments["host_key_policy"], "accept-any", "{}", step.name);
            assert_eq!(arguments["port"], "2222", "{}", step.name);
            assert_eq!(arguments["connect_timeout_s"], 10, "{}", step.name);
            assert_eq!(arguments["command_timeout_s"], waits, "{}", step.name);
        }
        let stress = &experiment.method[0].provider;
        let Provider::Native { arguments, .. } = stress else {
            panic!("{stress:?}");
        };
        assert_eq!(
            arguments["command"],
            "stress-ng --cpu 1 --timeout 7s --metrics-brief 2>&1 | tail -1"
        );
    }

    #[test]
    fn every_template_round_trips_through_toon() {
        for template in all_templates() {
            let empty: HashMap<String, String> = HashMap::new();
            let toon = template
                .instantiate_toon(&empty)
                .unwrap_or_else(|e| panic!("template '{}' encode failed: {e}", template.name));
            let parsed = parse_experiment(&toon)
                .unwrap_or_else(|e| panic!("template '{}' re-parse failed: {e}", template.name));
            assert!(validate_experiment(&parsed).is_ok());
        }
    }

    #[test]
    fn override_applies_and_unknown_key_is_rejected() {
        let template = find_template("net-latency").unwrap();
        let overrides = HashMap::from([("target".to_string(), "demo-app".to_string())]);
        let exp = template.instantiate(&overrides).unwrap();
        assert!(exp.title.contains("demo-app"));

        let bad = HashMap::from([("nope".to_string(), "x".to_string())]);
        assert!(matches!(
            template.instantiate(&bad),
            Err(AuthoringError::BadOverride(_))
        ));
    }

    #[test]
    fn an_unknown_parameter_names_the_parameters_or_says_there_are_none() {
        let bad = HashMap::from([("nope".to_string(), "x".to_string())]);
        let refused = |name: &str| match find_template(name).unwrap().instantiate(&bad) {
            Err(AuthoringError::BadOverride(reason)) => reason,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(
            refused("starter"),
            "'nope' is not a parameter of template 'starter', which takes none"
        );
        let with_params = refused("net-latency");
        assert!(
            with_params.starts_with("'nope' is not a parameter of template 'net-latency' (valid: "),
            "{with_params}"
        );
        assert!(!with_params.ends_with("(valid: )"), "{with_params}");
    }

    #[test]
    fn parse_overrides_splits_key_value() {
        let parsed = parse_overrides(&["target=demo".into(), "delay_ms=200".into()]).unwrap();
        assert_eq!(parsed["target"], "demo");
        assert_eq!(parsed["delay_ms"], "200");
        assert!(parse_overrides(&["novalue".into()]).is_err());
    }

    #[test]
    fn parse_overrides_trims_keys_and_reports_the_bad_entry() {
        let parsed = parse_overrides(&["  target  =demo".into()]).unwrap();
        assert_eq!(parsed["target"], "demo");

        let err = parse_overrides(&["ok=1".into(), "broken".into()]).unwrap_err();
        assert!(
            matches!(err, AuthoringError::BadOverride(ref entry) if entry == "broken"),
            "the malformed entry must be named: {err}"
        );
    }

    #[test]
    fn find_template_misses_and_param_lookup_are_exact() {
        assert!(find_template("no-such-template").is_none());

        let template = find_template("net-latency").unwrap();
        let target = template.param("target").unwrap();
        assert_eq!(target.default, "127.0.0.1");
        assert!(template.param("nope").is_none());
    }

    #[test]
    fn unknown_override_error_names_the_valid_parameters() {
        let template = find_template("container-pause").unwrap();
        let bad = HashMap::from([("contianer".to_string(), "x".to_string())]);
        let err = template.instantiate(&bad).unwrap_err();
        let AuthoringError::BadOverride(message) = err else {
            panic!("expected BadOverride, got {err:?}");
        };
        assert!(message.contains("'contianer'"), "{message}");
        assert!(message.contains("container-pause"), "{message}");
        assert!(message.contains("container"), "{message}");
    }
}
