//! The tool policy at the executor: where it finds the script plugins a
//! step may run, which images a step starts, and the verdict on a step.

use std::path::PathBuf;

use tumult_core::tool_policy::{Image, StepFacts, ToolPolicy, Verdict};
use tumult_core::types::Provider;
use tumult_plugin::arguments::{K8S_NETEM_IMAGE, K8S_STRESS_IMAGE};
use tumult_plugin::discovery::{discover_plugin_folder, discover_plugins_in_dir, DiscoveryReport};

/// The variables in which the operator names the images of `tumult-pumba`.
/// Its scripts hold the defaults.
const PUMBA_IMAGES: [&str; 2] = ["TUMULT_PUMBA_IMAGE", "TUMULT_STRESS_IMAGE"];

/// The script plugins that `policy` lets a step run: those of the bundled
/// folders, then those of the `allow_plugins` folders. The first plugin of
/// a name wins. No other folder is searched: not `./plugins`, not a folder
/// of the home folder.
#[must_use]
pub fn plugins_of(policy: &ToolPolicy) -> DiscoveryReport {
    let mut report = DiscoveryReport::default();
    for folder in policy.bundled_folders() {
        report.extend(discover_plugins_in_dir(folder));
    }
    for allowed in &policy.file().allow_plugins {
        report.extend(discover_plugin_folder(&allowed.folder));
    }
    report.keep_first_of_each_name();
    report
}

/// What the executor knows of a step, for the judge.
pub(crate) struct Facts<'a> {
    pub(crate) plugins: &'a DiscoveryReport,
}

impl StepFacts for Facts<'_> {
    fn plugin_folder(&self, plugin: &str) -> Option<PathBuf> {
        self.plugins
            .plugins
            .iter()
            .find(|found| found.manifest.name == plugin)
            .map(|found| found.root.clone())
    }

    fn images(&self, plugin: &str, function: &str) -> Vec<Image> {
        images_of(plugin, function, |name| std::env::var(name).ok())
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
