//! The tool policy at the executor: the script plugins a step may run,
//! which images a step starts, and the verdict on a step.

use tumult_core::tool_policy::{
    Image, PluginSource, StepFacts, TargetArgument, TargetKind, ToolPolicy, Verdict,
};
use tumult_core::types::Provider;
use tumult_plugin::arguments::{K8S_NETEM_IMAGE, K8S_STRESS_IMAGE};
use tumult_plugin::discovery::{plugin_path_warning, with_admin, DiscoveryReport, PluginOrigin};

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

    fn targets(&self, plugin: &str, function: &str) -> Vec<TargetArgument> {
        if let Some(native) = crate::native::registry().get(plugin) {
            return native
                .targets(function)
                .iter()
                .map(|(name, kind)| TargetArgument {
                    name: (*name).to_string(),
                    kind: kind_of(*kind),
                    default: None,
                })
                .collect();
        }
        let Some(found) = self.plugins.find(plugin) else {
            return Vec::new();
        };
        let Some(declared) = found.manifest.function(function) else {
            return Vec::new();
        };
        declared
            .arguments
            .iter()
            .filter_map(|argument| {
                Some(TargetArgument {
                    name: argument.name.clone(),
                    kind: kind_of(argument.target?),
                    default: argument.default.clone(),
                })
            })
            .collect()
    }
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
        }
    }

    #[test]
    fn a_bundled_script_names_the_kind_and_the_default_of_each_target() {
        let ping = facts().targets("tumult-db-redis", "redis-ping");
        let lookup = facts().targets("tumult-network", "host-lookup");

        assert_eq!(
            ping,
            [
                target("container_id", TargetKind::Container, None),
                target("redis_host", TargetKind::Host, Some("localhost")),
            ]
        );
        assert_eq!(lookup, [target("target_host", TargetKind::Host, None)]);
        assert!(facts().targets("tumult-db-redis", "no-such").is_empty());
        assert!(facts().targets("no-such", "redis-ping").is_empty());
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
            facts().targets("tumult-net", "reachable"),
            [target("host", TargetKind::Host, None)]
        );
        assert_eq!(
            facts().targets("tumult-windows", "network_blackhole"),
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
}
