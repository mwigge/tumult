//! The tools a plan uses, each with a digest: what an approval binds
//! besides the plan. It only reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tumult_core::tool_policy::{LoadPlaces, Place, ToolPolicy, Verdict};
use tumult_core::types::{Experiment, LoadTool, Provider};
use tumult_plugin::discovery::DiscoveryReport;

use crate::load_folder::LoadFolders;
use crate::script::{LOAD_PLUGIN, LOAD_SCRIPT};

/// Each tool the plan of `experiment` uses, by its name:
///
/// - a script plugin, with the digest of its tree: the manifest and every
///   script. So is the plugin that a `run_tool` step runs on another host,
///   and the bundled load plugin when the load runs one of its scripts;
/// - a native plugin, with the digest of the binary it is built in;
/// - the k6 scripts of a load or a `k6-start` step, with the digest of
///   every file of the listed folder;
/// - the program of a `process` step on `path`, the path of the programs of
///   the steps, and each argument that names a file that is there. Only of
///   a step that `policy` lets run on the day `today`: no file of another
///   step is opened, so no one learns of a file by a step that never runs;
/// - the parts of the tool policy that choose what a step starts.
///
/// A plugin that `plugins` does not hold has no entry: the plan is refused
/// for it, and the entry it gets once it is there is a change. An entry of
/// a step names its place and not its value, which may be a secret.
///
/// # Errors
///
/// Returns why a folder of k6 scripts may not be used, in words that name
/// no folder of the host.
pub(crate) fn tools_of(
    experiment: &Experiment,
    policy: &ToolPolicy,
    plugins: &DiscoveryReport,
    load_folders: &LoadFolders,
    path: &std::ffi::OsStr,
    today: chrono::NaiveDate,
) -> Result<BTreeMap<String, String>, String> {
    let mut tools = Tools {
        policy,
        today,
        plugins,
        path,
        named: settings_of(policy).into_iter().collect(),
    };
    for (place, provider) in Place::providers_of(experiment) {
        tools.add(place, provider);
    }
    for (place, script) in load_scripts_of(experiment) {
        match load_folders.digest_for(policy, &script)? {
            Some(digest) => {
                tools.named.insert(format!("k6 scripts of {place}"), digest);
            }
            None => tools.add_script_plugin(LOAD_PLUGIN),
        }
    }
    Ok(tools.named)
}

/// The k6 script of the load and of each `k6-start` step of `experiment`,
/// with its place.
pub(crate) fn load_scripts_of(experiment: &Experiment) -> Vec<(Place, PathBuf)> {
    let load = experiment
        .load
        .as_ref()
        .filter(|load| load.tool == LoadTool::K6)
        .map(|load| (Place::Load, load.script.clone()));
    let steps = Place::providers_of(experiment)
        .into_iter()
        .filter_map(|(place, provider)| match provider {
            Provider::Script {
                plugin, arguments, ..
            } if plugin == LOAD_PLUGIN => {
                let script = arguments.get(LOAD_SCRIPT)?.as_str()?;
                Some((place, PathBuf::from(script)))
            }
            _ => None,
        });
    load.into_iter().chain(steps).collect()
}

/// The lists of the tool policy that choose which program, variable or
/// image a step gets, under one digest. The other lists only allow a step,
/// and each step is judged again when the run starts. `None` when the
/// lists are empty.
fn settings_of(policy: &ToolPolicy) -> Option<(String, String)> {
    let file = policy.file();
    if file.step_path.is_empty() && file.step_env.is_empty() && file.images.is_empty() {
        return None;
    }
    let lists = serde_json::json!([file.step_path, file.step_env, file.images]);
    let digest = crate::digests::of_text(&lists.to_string());
    Some(("the settings of the tool policy".into(), digest))
}

struct Tools<'a> {
    policy: &'a ToolPolicy,
    today: chrono::NaiveDate,
    plugins: &'a DiscoveryReport,
    path: &'a std::ffi::OsStr,
    named: BTreeMap<String, String>,
}

impl Tools<'_> {
    fn add(&mut self, place: Place, provider: &Provider) {
        match provider {
            Provider::Script { plugin, .. } => self.add_script_plugin(plugin),
            Provider::Native {
                plugin,
                function,
                arguments,
            } => {
                let built_in = format!("built in, {}", crate::digests::of_this_build());
                self.named.insert(plugin.clone(), built_in);
                let remote = plugin == "tumult-ssh" && function == tumult_ssh::RUN_TOOL;
                let inner = arguments.get("plugin").and_then(serde_json::Value::as_str);
                if let Some(inner) = inner.filter(|_| remote) {
                    self.add_script_plugin(inner);
                }
            }
            Provider::Process {
                path, arguments, ..
            } if self.lets_run(provider) => self.add_process(place, path, arguments),
            Provider::Process { .. } => {}
        }
    }

    fn lets_run(&self, provider: &Provider) -> bool {
        let verdict = crate::policy::judge_on(self.policy, self.plugins, provider, self.today);
        matches!(verdict, Verdict::Cleared { .. })
    }

    fn add_script_plugin(&mut self, plugin: &str) {
        if let Some(found) = self.plugins.find(plugin) {
            self.named
                .insert(found.manifest.name.clone(), found.digest.clone());
        }
    }

    /// The program of the `process` step at `place`, and each of its
    /// arguments that names a regular file, alone or after a `=` as in
    /// `--file=x`. A file that those files open themselves is not known.
    fn add_process(&mut self, place: Place, program: &str, arguments: &[String]) {
        let digest = crate::digests::program(program, self.path)
            .and_then(|program| crate::digests::of_file(&program));
        if let Some(digest) = digest {
            self.named.insert(format!("the program of {place}"), digest);
        }
        for (at, argument) in arguments.iter().enumerate() {
            let named = std::iter::once(argument.as_str())
                .chain(argument.split_once('=').map(|(_, value)| value))
                .find_map(|name| crate::digests::of_file(Path::new(name)));
            if let Some(digest) = named {
                self.named.insert(place.file_argument(at), digest);
            }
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
            .find_load_script(&load.script, &LoadPlaces::of_this_process())
            .is_ok()
}
