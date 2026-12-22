//! The tools a plan uses, each with a digest: what an approval binds
//! besides the plan. It only reads.

use std::collections::BTreeMap;

use tumult_core::tool_policy::{LoadPlaces, Place, ToolPolicy};
use tumult_core::types::{Experiment, LoadTool, Provider};
use tumult_plugin::discovery::DiscoveryReport;

use crate::script::{LOAD_PLUGIN, LOAD_SCRIPT};

/// Each tool the plan of `experiment` uses, by its name:
///
/// - a script plugin, with the digest of its tree: the manifest and every
///   script. So is the plugin that a `run_tool` step runs on another host,
///   and the bundled load plugin when the load runs one of its scripts;
/// - a native plugin, with the version of the binary it is built in;
/// - a k6 script of a folder of the admin, with the digest of the file.
///
/// A plugin that `plugins` does not hold has no entry: the plan is refused
/// for it, and the entry it gets once it is there is a change. A `process`
/// step has none either: the policy file of the admin names its program.
pub(crate) fn tools_of(
    experiment: &Experiment,
    policy: &ToolPolicy,
    plugins: &DiscoveryReport,
) -> BTreeMap<String, String> {
    let mut tools = Tools {
        policy,
        plugins,
        named: BTreeMap::new(),
    };
    for (place, provider) in Place::providers_of(experiment) {
        tools.add(place, provider);
    }
    if let Some(load) = experiment.load.as_ref().filter(|l| l.tool == LoadTool::K6) {
        tools.add_load_script(Place::Load, &load.script);
    }
    tools.named
}

struct Tools<'a> {
    policy: &'a ToolPolicy,
    plugins: &'a DiscoveryReport,
    named: BTreeMap<String, String>,
}

impl Tools<'_> {
    fn add(&mut self, place: Place, provider: &Provider) {
        let text = |value: Option<&serde_json::Value>| {
            value.and_then(serde_json::Value::as_str).map(str::to_owned)
        };
        match provider {
            Provider::Script {
                plugin, arguments, ..
            } => {
                self.add_script_plugin(plugin);
                let script = text(arguments.get(LOAD_SCRIPT));
                if let Some(script) = script.filter(|_| plugin == LOAD_PLUGIN) {
                    self.add_load_script(place, script.as_ref());
                }
            }
            Provider::Native {
                plugin,
                function,
                arguments,
            } => {
                let built_in = format!("built in, version {}", env!("CARGO_PKG_VERSION"));
                self.named.insert(plugin.clone(), built_in);
                let remote = plugin == "tumult-ssh" && function == tumult_ssh::RUN_TOOL;
                if let Some(inner) = text(arguments.get("plugin")).filter(|_| remote) {
                    self.add_script_plugin(&inner);
                }
            }
            Provider::Process { .. } => {}
        }
    }

    fn add_script_plugin(&mut self, plugin: &str) {
        if let Some(found) = self.plugins.find(plugin) {
            self.named
                .insert(found.manifest.name.clone(), found.digest.clone());
        }
    }

    /// The k6 script `given` of the step at `place`: a file in a folder of
    /// the admin, else a file of the bundled load plugin. The entry names
    /// its place, as the script may hold a filled value.
    fn add_load_script(&mut self, place: Place, given: &std::path::Path) {
        let digest = self
            .policy
            .load_script_digest(given, &LoadPlaces::of_this_process());
        match digest {
            Ok(digest) => {
                self.named.insert(format!("k6 script of {place}"), digest);
            }
            Err(_) => self.add_script_plugin(LOAD_PLUGIN),
        }
    }
}

/// Whether the k6 load of `experiment`, when it has one, names a script a
/// run may start: one of the folders of the policy, or a bundled one.
pub(crate) fn load_script_is_there(
    experiment: &Experiment,
    policy: &ToolPolicy,
    plugins: &DiscoveryReport,
) -> bool {
    let Some(load) = experiment.load.as_ref().filter(|l| l.tool == LoadTool::K6) else {
        return true;
    };
    let bundled = plugins
        .find(LOAD_PLUGIN)
        .is_some_and(|plugin| plugin.tree.file(&load.script).is_some());
    bundled
        || policy
            .load_script(&load.script, &LoadPlaces::of_this_process())
            .is_ok()
}
