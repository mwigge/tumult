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
    /// What a value of it takes, checked before the fill.
    pub kind: ParamKind,
}

/// What a value of a template parameter takes. A value outside it is
/// refused before it fills the template, so no value of a template reaches
/// a command line unless its kind bounds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// A host name or an address in the plain form the tool policy reads.
    Host,
    /// A TCP port: 1 to 65535, with no leading zero.
    Port,
    /// A whole number from `min` to `max`.
    Whole { min: i64, max: i64 },
    /// A duration from `min_ms` to `max_ms` milliseconds: 1 to 6 digits
    /// with no leading zero and a unit of `s`, `m` or `h`.
    Duration {
        /// The shortest duration, in milliseconds.
        min_ms: u64,
        /// The longest duration, in milliseconds.
        max_ms: u64,
    },
    /// A size: 1 to 6 digits and an optional `K`, `M` or `G`.
    Size,
    /// A name: 1 to 63 letters, digits, `_`, `.` and `-`, starting with a
    /// letter or a digit.
    Name,
    /// A Kubernetes namespace: 1 to 63 lower case letters, digits and `-`.
    Namespace,
    /// A Kubernetes label selector: 1 to 200 letters, digits, `_`, `.`,
    /// `/`, `=`, `,`, `!` and `-`.
    Selector,
    /// An absolute path of letters, digits, `_`, `.`, `/` and `-`, with no
    /// `..` part.
    Path,
    /// An `http` or `https` URL of at most 200 characters, with no space,
    /// quote, backtick or backslash.
    Url,
    /// A regular expression of 1 to 200 printable characters, with no
    /// quote or backtick. It reaches no command line.
    Pattern,
}

impl ParamKind {
    /// Whether `value` is a value of this kind.
    #[must_use]
    pub fn takes(self, value: &str) -> bool {
        let digits = |text: &str, most: usize| {
            (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
        };
        let chars = |text: &str, most: usize, ok: &dyn Fn(u8) -> bool| {
            (1..=most).contains(&text.len()) && text.bytes().all(ok)
        };
        match self {
            Self::Host => tumult_core::tool_policy::canonical_host(value).is_some(),
            Self::Port => {
                !value.starts_with('0') && digits(value, 5) && value.parse::<u16>().is_ok()
            }
            Self::Whole { min, max } => {
                let unsigned = value.strip_prefix('-').unwrap_or(value);
                digits(unsigned, 18)
                    && (unsigned == "0" || !unsigned.starts_with('0'))
                    && value.parse::<i64>().is_ok_and(|n| (min..=max).contains(&n))
            }
            Self::Duration { min_ms, max_ms } => {
                duration_ms(value).is_some_and(|ms| (min_ms..=max_ms).contains(&ms))
            }
            Self::Size => {
                let number = value.strip_suffix(['K', 'M', 'G']).unwrap_or(value);
                digits(number, 6)
            }
            Self::Name => {
                value
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                    && chars(value, 63, &|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
                    })
            }
            Self::Namespace => {
                !value.starts_with('-')
                    && !value.ends_with('-')
                    && chars(value, 63, &|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
                    })
            }
            Self::Selector => chars(value, 200, &|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'_' | b'.' | b'/' | b'=' | b',' | b'!' | b'-')
            }),
            Self::Path => {
                value.starts_with('/')
                    && !value.split('/').any(|part| part == "..")
                    && chars(value, 200, &|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-')
                    })
            }
            Self::Url => {
                let rest = value
                    .strip_prefix("https://")
                    .or_else(|| value.strip_prefix("http://"));
                rest.is_some_and(|rest| {
                    !rest.starts_with('/')
                        && chars(rest, 192, &|b| {
                            b.is_ascii_graphic() && !matches!(b, b'"' | b'`' | b'\\' | b'\'')
                        })
                })
            }
            Self::Pattern => chars(value, 200, &|b| {
                (b.is_ascii_graphic() || b == b' ') && !matches!(b, b'"' | b'`')
            }),
        }
    }

    /// What a value of this kind is, in words.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::Host => "a host name or an address in its plain form".into(),
            Self::Port => "a port from 1 to 65535".into(),
            Self::Whole { min, max } => format!("a whole number from {min} to {max}"),
            Self::Duration { min_ms, max_ms } => format!(
                "a duration from {} to {}, such as 30s or 5m",
                shown_ms(min_ms),
                shown_ms(max_ms)
            ),
            Self::Size => "a size such as 256M".into(),
            Self::Name => "a name of letters, digits, '_', '.' and '-'".into(),
            Self::Namespace => "a Kubernetes namespace".into(),
            Self::Selector => "a Kubernetes label selector".into(),
            Self::Path => "an absolute path of letters, digits, '_', '.', '/' and '-'".into(),
            Self::Url => "an http or https URL".into(),
            Self::Pattern => "a regular expression of printable characters".into(),
        }
    }
}

/// The milliseconds of the duration `value`: 1 to 6 digits with no leading
/// zero and a unit of `s`, `m` or `h`.
fn duration_ms(value: &str) -> Option<u64> {
    let units: [(&str, u64); 3] = [("s", 1_000), ("m", 60_000), ("h", 3_600_000)];
    units.iter().find_map(|(unit, factor)| {
        let number = value.strip_suffix(unit)?;
        let plain = (1..=6).contains(&number.len())
            && number.bytes().all(|b| b.is_ascii_digit())
            && !(number.len() > 1 && number.starts_with('0'));
        plain.then(|| number.parse::<u64>().ok().map(|n| n * factor))?
    })
}

/// `ms` milliseconds in the largest unit that holds it whole.
fn shown_ms(ms: u64) -> String {
    match ms {
        _ if ms.is_multiple_of(3_600_000) => format!("{}h", ms / 3_600_000),
        _ if ms.is_multiple_of(60_000) => format!("{}m", ms / 60_000),
        _ if ms.is_multiple_of(1_000) => format!("{}s", ms / 1_000),
        _ => format!("{ms}ms"),
    }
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
    ($name:literal, $default:literal, $desc:literal, $kind:expr) => {
        TemplateParam {
            name: $name,
            default: $default,
            description: $desc,
            kind: $kind,
        }
    };
}

/// Seconds of a stress or a wait in a template.
const SECONDS: ParamKind = ParamKind::Whole { min: 1, max: 3600 };

/// Workers of a stress in a template.
const WORKERS: ParamKind = ParamKind::Whole { min: 1, max: 64 };

const NET_LATENCY_PARAMS: &[TemplateParam] = &[
    param!(
        "target",
        "127.0.0.1",
        "Host to ping for the steady-state probe",
        ParamKind::Host
    ),
    param!(
        "iface",
        "lo",
        "Network interface to apply netem to",
        ParamKind::Name
    ),
    param!(
        "delay_ms",
        "100",
        "Added latency in milliseconds",
        ParamKind::Whole {
            min: 1,
            max: 60_000
        }
    ),
];

const PG_KILL_PARAMS: &[TemplateParam] = &[
    param!(
        "container",
        "docker-postgres-1",
        "PostgreSQL container name",
        ParamKind::Name
    ),
    param!("pg_user", "tumult", "PostgreSQL user", ParamKind::Name),
    param!(
        "pg_database",
        "tumult_test",
        "PostgreSQL database",
        ParamKind::Name
    ),
];

const CPU_STRESS_PARAMS: &[TemplateParam] = &[
    param!(
        "target",
        "localhost",
        "Logical target label",
        ParamKind::Name
    ),
    param!("cpus", "2", "Number of CPU workers", WORKERS),
    param!("seconds", "5", "Stress duration in seconds", SECONDS),
];

const MEMORY_STRESS_PARAMS: &[TemplateParam] = &[
    param!(
        "target",
        "localhost",
        "Logical target label",
        ParamKind::Name
    ),
    param!("workers", "1", "Number of VM stress workers", WORKERS),
    param!(
        "bytes",
        "256M",
        "Memory per worker, e.g. 256M",
        ParamKind::Size
    ),
    param!("seconds", "5", "Stress duration in seconds", SECONDS),
];

const REDIS_FLUSH_PARAMS: &[TemplateParam] = &[
    param!(
        "container",
        "docker-redis-1",
        "Redis container name",
        ParamKind::Name
    ),
    param!(
        "scratch_db",
        "15",
        "Redis logical DB index to seed and flush",
        ParamKind::Whole { min: 1, max: 15 }
    ),
];

const CONTAINER_PAUSE_PARAMS: &[TemplateParam] = &[param!(
    "container",
    "docker-redis-1",
    "Container to pause and unpause",
    ParamKind::Name
)];

/// The SSH steps of `ssh-stress` take any host key and keep none, as the
/// SSH examples do and as the old `ssh -o StrictHostKeyChecking=no -o
/// UserKnownHostsFile=/dev/null` did: no `known_hosts` file is read or
/// written. They wait 10 s for the connection and 10 s (30 s for the
/// stress) for the command, as the old steps did.
const SSH_STRESS_PARAMS: &[TemplateParam] = &[
    param!("ssh_host", "localhost", "SSH host", ParamKind::Host),
    param!("ssh_port", "12222", "SSH port", ParamKind::Port),
    param!("ssh_user", "tumult", "SSH user", ParamKind::Name),
    param!(
        "ssh_key",
        "/tmp/tumult-test-key",
        "SSH private key path",
        ParamKind::Path
    ),
    param!("cpus", "1", "Number of remote CPU workers", WORKERS),
    param!(
        "duration",
        "3s",
        "Remote stress duration, e.g. 3s",
        ParamKind::Duration {
            min_ms: 1_000,
            max_ms: 3_600_000,
        }
    ),
];

const K8S_POD_PARAMS: &[TemplateParam] = &[
    param!(
        "namespace",
        "default",
        "Kubernetes namespace",
        ParamKind::Namespace
    ),
    param!(
        "deployment",
        "nginx-test",
        "Deployment name to scale",
        ParamKind::Name
    ),
    param!(
        "label_selector",
        "app=nginx-test",
        "Pod label selector for readiness",
        ParamKind::Selector
    ),
    param!(
        "replicas",
        "2",
        "Steady-state replica count to restore",
        ParamKind::Whole { min: 1, max: 100 }
    ),
    param!(
        "scaled_replicas",
        "1",
        "Reduced replica count during the fault",
        ParamKind::Whole { min: 0, max: 100 }
    ),
];

const CLOCK_SKEW_PARAMS: &[TemplateParam] = &[
    param!(
        "target",
        "demo-app",
        "Logical target label",
        ParamKind::Name
    ),
    param!(
        "health_url",
        "http://demo-app:8080/health",
        "Health endpoint URL",
        ParamKind::Url
    ),
    param!(
        "health_pattern",
        "ok",
        "Regex the health response must match",
        ParamKind::Pattern
    ),
    param!(
        "skew_seconds",
        "3600",
        "Seconds to skew the perceived clock forward",
        ParamKind::Whole {
            min: -86_400,
            max: 86_400
        }
    ),
];

const AGENTIC_SMOKE_PARAMS: &[TemplateParam] = &[
    param!(
        "scenario",
        "malformed-json-recovery",
        "Agentic scenario pack name",
        ParamKind::Name
    ),
    param!(
        "adapter",
        "fake-http",
        "Deterministic local adapter",
        ParamKind::Name
    ),
    param!(
        "contract",
        "recovers-from-malformed-output",
        "Contract asserted after the fault",
        ParamKind::Name
    ),
];

const DR_STARTER_PARAMS: &[TemplateParam] = &[param!(
    "down_s",
    "4",
    "Seconds the service stays down. The target is 30",
    ParamKind::Whole { min: 2, max: 55 }
)];

/// The name of the starter template: a first experiment that takes a file of
/// its own run away and puts it back, so it runs on any machine. `tumult
/// init` writes it.
pub const STARTER: &str = "starter";

/// All curated templates, in a stable order.
#[must_use]
pub fn all_templates() -> Vec<Template> {
    vec![
        Template {
            name: STARTER,
            description: "A first experiment: take a file away, see it gone, put it back. Needs nothing but Tumult",
            domain: Domain::Other,
            params: &[],
            body: include_str!("templates/starter.toon"),
        },
        Template {
            name: "dr-starter",
            description: "A first disaster recovery test: measure how long a service is away, against a target. Needs nothing but Tumult",
            domain: Domain::Other,
            params: DR_STARTER_PARAMS,
            body: include_str!("templates/dr-starter.toon"),
        },
        Template {
            name: "net-latency",
            description: "Add network latency (tc netem, Linux with root) and verify connectivity survives",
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
        for param in self.params {
            if !vars
                .get(param.name)
                .is_some_and(|value| param.kind.takes(value))
            {
                return Err(AuthoringError::BadOverride(format!(
                    "the value of '{}' of template '{}' is not {}",
                    param.name,
                    self.name,
                    param.kind.describe()
                )));
            }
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
        layer: None,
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
    fn there_are_twelve_templates_with_unique_names() {
        let templates = all_templates();
        assert_eq!(templates.len(), 12);
        let mut names: Vec<&str> = templates.iter().map(|t| t.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 12, "template names must be unique");
    }

    /// A catalog with the plugin `lab-target`, one action and one probe.
    fn lab_catalog() -> FaultCatalog {
        let entry = |name: &str, kind: ActionKind| CatalogAction {
            takes_no_arguments: false,
            on_a_service: None,
            plugin: "lab-target".into(),
            name: name.into(),
            description: String::new(),
            kind,
            layer: None,
            layer_note: None,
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
    fn the_starter_shows_each_part_of_an_experiment_with_the_rehearsal_plugin_only() {
        let experiment = starter().unwrap();

        let steady = experiment.steady_state_hypothesis.as_ref().unwrap();
        assert_eq!(steady.probes.len(), 1);
        let kinds: Vec<_> = experiment.method.iter().map(|s| &s.activity_type).collect();
        assert_eq!(
            kinds,
            [
                &ActivityType::Action,
                &ActivityType::Probe,
                &ActivityType::Action
            ],
            "a fault, a probe during it and the repair"
        );
        assert_eq!(experiment.rollbacks.len(), 1);
        let providers = steady
            .probes
            .iter()
            .chain(&experiment.method)
            .chain(&experiment.rollbacks)
            .map(|step| &step.provider)
            .chain(experiment.controls.iter().map(|control| &control.provider));
        for provider in providers {
            assert!(
                matches!(provider, Provider::Script { plugin, .. } if plugin == "tumult-rehearsal"),
                "{provider:?}"
            );
        }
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
        assert_eq!(experiment.method.len(), 1 + starter().unwrap().method.len());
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
    fn every_parameter_has_a_kind_its_default_fits() {
        for template in all_templates() {
            for param in template.params {
                assert!(
                    param.kind.takes(param.default),
                    "{} {} {}",
                    template.name,
                    param.name,
                    param.default
                );
            }
        }
    }

    #[test]
    fn a_value_outside_the_kind_of_its_parameter_is_refused_before_the_fill() {
        let ssh = find_template("ssh-stress").unwrap();
        for (name, value) in [
            ("cpus", "1; reboot"),
            ("cpus", "0"),
            ("cpus", "65"),
            ("duration", "3s && id"),
            ("duration", "3"),
            ("ssh_port", "022"),
            ("ssh_host", "a b"),
            ("ssh_host", "0x7f.1"),
            ("ssh_user", "-oProxyCommand=x"),
            ("ssh_key", "../key"),
        ] {
            let error = ssh
                .instantiate(&HashMap::from([(name.to_string(), value.to_string())]))
                .unwrap_err();
            let AuthoringError::BadOverride(error) = error else {
                panic!("{name}={value}: {error}");
            };
            let kind = ssh.param(name).unwrap().kind.describe();
            assert_eq!(
                error,
                format!("the value of '{name}' of template 'ssh-stress' is not {kind}"),
                "{name}={value}"
            );
        }
        assert_eq!(
            WORKERS.describe(),
            "a whole number from 1 to 64",
            "the words of a kind"
        );
        let filled = ssh
            .instantiate(&HashMap::from([
                ("cpus".to_string(), "4".to_string()),
                ("duration".to_string(), "10s".to_string()),
            ]))
            .unwrap();
        let Provider::Native { arguments, .. } = &filled.method[0].provider else {
            panic!("a native step");
        };
        assert_eq!(
            arguments["command"],
            "stress-ng --cpu 4 --timeout 10s --metrics-brief 2>&1 | tail -1"
        );
        for (kind, good, bad) in [
            (ParamKind::Size, "256M", "256MB"),
            (ParamKind::Namespace, "shop-1", "Shop"),
            (ParamKind::Selector, "app=web,tier!=db", "app=web; x"),
            (ParamKind::Url, "http://demo-app:8080/health", "http://a b"),
            (ParamKind::Pattern, "ok|all good", "a\"b"),
            (ParamKind::Path, "/keys/lab", "/keys/../lab"),
            (ParamKind::Path, "/keys/lab", "keys/lab"),
            (ParamKind::Whole { min: -5, max: 5 }, "-5", "-05"),
            (ParamKind::Name, "docker-redis-1", "-x"),
            (ParamKind::Host, "Demo-Redis", "1.2.3"),
        ] {
            assert!(kind.takes(good), "{kind:?} {good}");
            assert!(!kind.takes(bad), "{kind:?} {bad}");
        }
    }

    /// Each value a template pastes into a command of a native step, such
    /// as the remote command of `tumult-ssh`, comes from a parameter whose
    /// kind bounds it to digits, a name or a duration.
    #[test]
    fn a_value_pasted_into_a_command_of_a_native_step_is_bounded_by_its_kind() {
        let mut free = Vec::new();
        for template in all_templates() {
            let experiment = parse_experiment(template.body).unwrap();
            for step in experiment.method.iter().chain(&experiment.rollbacks) {
                let Provider::Native { arguments, .. } = &step.provider else {
                    continue;
                };
                for (name, value) in arguments {
                    let a_command = name == "command" || name.ends_with("_cmd");
                    let Some(text) = value.as_str().filter(|_| a_command) else {
                        continue;
                    };
                    for pasted in text.split("${").skip(1) {
                        let param = pasted.split('}').next().unwrap_or_default();
                        let bounded = template.param(param).is_some_and(|p| {
                            matches!(
                                p.kind,
                                ParamKind::Whole { .. }
                                    | ParamKind::Duration { .. }
                                    | ParamKind::Size
                                    | ParamKind::Port
                                    | ParamKind::Name
                            )
                        });
                        if !bounded {
                            free.push(format!("{} {} {param}", template.name, step.name));
                        }
                    }
                }
            }
        }

        assert!(free.is_empty(), "{free:#?}");
    }

    #[test]
    fn the_latency_template_delays_and_resets_the_interface_with_the_network_plugin() {
        let template = find_template("net-latency").unwrap();
        let experiment = template
            .instantiate(&HashMap::from([
                ("iface".to_string(), "eth1".to_string()),
                ("delay_ms".to_string(), "250".to_string()),
            ]))
            .unwrap();
        let step = |name: &str| {
            experiment
                .method
                .iter()
                .chain(&experiment.rollbacks)
                .find(|step| step.name == name)
                .map(|step| match &step.provider {
                    Provider::Script {
                        plugin,
                        function,
                        arguments,
                        ..
                    } => {
                        assert_eq!(plugin, "tumult-network");
                        (function.clone(), arguments.clone())
                    }
                    other => panic!("{name}: {other:?}"),
                })
                .unwrap()
        };

        let (function, arguments) = step("add-latency");
        assert_eq!(function, "add-latency");
        assert_eq!(arguments["interface"], "eth1");
        assert_eq!(arguments["delay_ms"].to_string().trim_matches('"'), "250");
        for reset in ["reset-tc", "ensure-tc-reset"] {
            let (function, arguments) = step(reset);
            assert_eq!(function, "reset-tc");
            assert_eq!(arguments["interface"], "eth1");
        }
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
    fn a_duration_of_a_template_is_bounded_by_the_template() {
        let takes = |template: &str, param: &str, value: &str| {
            find_template(template)
                .and_then(|t| t.param(param).map(|p| p.kind))
                .expect("the parameter")
                .takes(value)
        };
        for value in ["1s", "60m", "1h", "3600s"] {
            assert!(takes("ssh-stress", "duration", value), "{value}");
        }
        // stress-ng reads no `ms`, and a timeout of 0 runs for ever.
        for value in [
            "0s", "0ms", "999ms", "1000ms", "61m", "2h", "3601s", "0001s", "1234567s",
        ] {
            assert!(!takes("ssh-stress", "duration", value), "{value}");
        }
        for value in ["1", "100", "60000"] {
            assert!(takes("net-latency", "delay_ms", value), "{value}");
        }
        for value in ["0", "60001", "100ms", "1s"] {
            assert!(!takes("net-latency", "delay_ms", value), "{value}");
        }
        let describe = |template: &str, param: &str| {
            find_template(template)
                .and_then(|t| t.param(param).map(|p| p.kind))
                .expect("the parameter")
                .describe()
        };
        assert_eq!(
            describe("ssh-stress", "duration"),
            "a duration from 1s to 1h, such as 30s or 5m"
        );
        let from_none = ParamKind::Duration {
            min_ms: 0,
            max_ms: 90_000,
        };
        let minutes = ParamKind::Duration {
            min_ms: 60_000,
            max_ms: 120_000,
        };
        assert_eq!(
            minutes.describe(),
            "a duration from 1m to 2m, such as 30s or 5m"
        );
        assert!(from_none.takes("0s"));
        assert!(!from_none.takes("00s"));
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

    #[test]
    fn a_limit_is_shown_in_the_largest_unit_that_holds_it_whole() {
        for (ms, shown) in [
            (7_200_000, "2h"),
            (5_400_000, "90m"),
            (90_000, "90s"),
            (1_500, "1500ms"),
        ] {
            assert_eq!(super::shown_ms(ms), shown);
        }
    }
}
