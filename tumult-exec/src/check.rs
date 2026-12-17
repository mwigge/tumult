//! The one check of an experiment before its first step. `tumult validate`,
//! `tumult run`, `tumult gameday run`, the MCP tools and the run queue of
//! the daemon all make it, so they refuse the same files with the same
//! words. It reads files only and runs nothing.

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use tumult_core::engine::{
    build_config_env, build_secret_env, check_definition, flatten_secrets, EngineError,
};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::arguments::{check_arguments, refuse_operator_settings};
use tumult_plugin::discovery::DiscoveredPlugin;
use tumult_plugin::executor::{build_env_vars, check_script_path, validate_arguments};
use tumult_plugin::native::{NativeArgs, NativeExecutorRegistry};

use crate::ProviderExecutor;

#[cfg(test)]
mod tests;

/// Why an experiment may not start.
#[derive(Debug)]
pub enum CheckError {
    /// The file fails a check that needs no plugin.
    Definition(EngineError),
    /// Steps name something this binary cannot run: one line per step.
    CannotRun(Vec<String>),
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let faults = match self {
            Self::Definition(error) => return error.fmt(f),
            Self::CannotRun(faults) => faults,
        };
        if let [fault] = faults.as_slice() {
            return write!(
                f,
                "1 step names something this binary cannot run:\n  {fault}"
            );
        }
        write!(
            f,
            "{} steps name something this binary cannot run:\n  {}",
            faults.len(),
            faults.join("\n  ")
        )
    }
}

impl std::error::Error for CheckError {}

impl From<EngineError> for CheckError {
    fn from(error: EngineError) -> Self {
        Self::Definition(error)
    }
}

/// Every check of `experiment` before its first step: the checks of the
/// file with the template values `vars`, then what its steps, guards and
/// controls call, with `scripts` as the script plugins there are.
///
/// # Errors
///
/// Returns the error of the first check that fails.
pub fn check_experiment<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    scripts: &[DiscoveredPlugin],
) -> Result<(), CheckError> {
    check_definition(experiment, vars)?;
    refuse_steps_that_cannot_run(experiment, scripts)
}

/// Refuse an experiment that names a plugin, function or action this
/// binary cannot run, or a script step that the executor would refuse when
/// it starts. Such a step fails only when the run reaches it, which can be
/// after a fault is in place. `scripts` are the script plugins there are.
///
/// # Errors
///
/// Returns [`CheckError::CannotRun`] with one line per such step.
pub fn refuse_steps_that_cannot_run(
    experiment: &Experiment,
    scripts: &[DiscoveredPlugin],
) -> Result<(), CheckError> {
    let faults = steps_that_cannot_run(experiment, crate::native_registry(), scripts);
    if faults.is_empty() {
        return Ok(());
    }
    Err(CheckError::CannotRun(faults))
}

/// Every provider of the experiment, with the words it is reported under:
/// method, rollbacks and hypothesis probes as activities, then the probes of
/// the guards and the providers of the controls.
fn named_providers(experiment: &Experiment) -> Vec<(String, &Provider)> {
    let hypothesis_probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|h| &h.probes);
    let activities = experiment
        .method
        .iter()
        .chain(&experiment.rollbacks)
        .chain(hypothesis_probes)
        .map(|a| (format!("activity '{}'", a.name), &a.provider));
    let guards = experiment
        .guards
        .iter()
        .map(|g| (format!("guard '{}'", g.name), &g.probe.provider));
    let controls = experiment
        .controls
        .iter()
        .map(|c| (format!("control '{}'", c.name), &c.provider));
    activities.chain(guards).chain(controls).collect()
}

/// One line per provider that names an unknown plugin, function or action,
/// or a script step that the executor would refuse when it starts.
fn steps_that_cannot_run(
    experiment: &Experiment,
    native: &NativeExecutorRegistry,
    scripts: &[DiscoveredPlugin],
) -> Vec<String> {
    let executor = executor_of(experiment);
    named_providers(experiment)
        .into_iter()
        .filter_map(|(owner, provider)| {
            let fault = match provider {
                Provider::Native {
                    plugin,
                    function,
                    arguments,
                } => native_fault(native, plugin, function, arguments),
                Provider::Script {
                    plugin,
                    function,
                    arguments,
                    ..
                } => {
                    let arguments = executor.script_arguments(arguments);
                    script_fault(scripts, plugin, function, arguments)
                }
                Provider::Process { .. } => None,
            };
            fault.map(|fault| format!("{owner} uses {fault}"))
        })
        .collect()
}

/// The executor a run of `experiment` gives its steps, as far as a check
/// needs it: a script step gets the names of the configuration and the
/// secrets of the file as arguments. A check reads the names only, so every
/// value is empty.
fn executor_of(experiment: &Experiment) -> ProviderExecutor {
    let config: HashMap<String, String> = experiment
        .configuration
        .keys()
        .map(|name| (name.clone(), String::new()))
        .collect();
    let secrets: HashMap<String, HashMap<String, String>> = experiment
        .secrets
        .iter()
        .map(|(group, entries)| {
            let names = entries.keys().map(|key| (key.clone(), String::new()));
            (group.clone(), names.collect())
        })
        .collect();
    let (mut env, _) = build_config_env(&config);
    env.extend(build_secret_env(&flatten_secrets(&secrets)).0);
    ProviderExecutor::with_injected_env(env)
}

/// What stops a native step from starting: its plugin or function is
/// unknown, or one of its arguments is a setting of the operator.
fn native_fault(
    native: &NativeExecutorRegistry,
    plugin: &str,
    function: &str,
    arguments: &NativeArgs,
) -> Option<String> {
    let Some(executor) = native.get(plugin) else {
        return Some(format!(
            "unknown native plugin '{plugin}' (available: {})",
            native.plugin_names().join(", ")
        ));
    };
    if !executor.functions().contains(&function) {
        return Some(format!(
            "unknown function '{plugin}::{function}' (available: {})",
            executor.functions().join(", ")
        ));
    }
    refuse_operator_settings(plugin, arguments.keys())
        .err()
        .map(|refused| format!("{plugin}::{function}: {refused}"))
}

/// What stops a script step from starting: its plugin or function is
/// unknown, its script is missing or outside the plugin folder, or the
/// executor refuses one of `arguments`, the arguments it gets.
fn script_fault(
    scripts: &[DiscoveredPlugin],
    plugin: &str,
    function: &str,
    arguments: HashMap<String, String>,
) -> Option<String> {
    let Some(found) = scripts.iter().find(|p| p.manifest.name == plugin) else {
        let available: Vec<&str> = scripts.iter().map(|p| p.manifest.name.as_str()).collect();
        return Some(format!(
            "unknown script plugin '{plugin}' (available: {})",
            available.join(", ")
        ));
    };
    // Actions first, then probes, as the run looks them up.
    let actions = found.manifest.actions.iter().map(|a| (&a.name, &a.script));
    let probes = found.manifest.probes.iter().map(|p| (&p.name, &p.script));
    let known: Vec<(&String, &std::path::PathBuf)> = actions.chain(probes).collect();
    let Some((_, script)) = known.iter().find(|(name, _)| *name == function) else {
        let names: Vec<&str> = known.iter().map(|(name, _)| name.as_str()).collect();
        return Some(format!(
            "unknown action '{plugin}::{function}' (available: {})",
            names.join(", ")
        ));
    };
    check_script_path(&found.root.join(script), &found.root)
        .and_then(|()| check_argument_names(&arguments))
        .map_err(|refused| refused.to_string())
        .and_then(|()| check_arguments(plugin, &arguments).map_err(|refused| refused.to_string()))
        .err()
        .map(|refused| format!("{plugin}::{function}: {refused}"))
}

/// The checks the script executor makes of the arguments of a step when it
/// starts. The names go into a map of one fixed order first, so a refusal
/// names the same two arguments every time.
fn check_argument_names(
    arguments: &HashMap<String, String>,
) -> Result<(), tumult_plugin::executor::ExecutorError> {
    let mut sorted: Vec<(String, String)> = arguments.clone().into_iter().collect();
    sorted.sort();
    let ordered: HashMap<String, String, BuildHasherDefault<DefaultHasher>> =
        sorted.into_iter().collect();
    validate_arguments(&ordered)?;
    build_env_vars(&ordered).map(drop)
}
