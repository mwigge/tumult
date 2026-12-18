//! The one check of an experiment before its first step. `tumult validate`,
//! `tumult run`, `tumult gameday run`, the MCP tools and the run queue of
//! the daemon all make it, so they refuse the same files with the same
//! words. It reads files only and runs nothing.

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use tumult_core::engine::{
    build_config_env, build_secret_env, check_definition, flatten_secrets, EngineError,
};
use tumult_core::tool_policy::{Rule, ToolPolicy, Verdict};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::arguments::{check_arguments, refuse_operator_settings};
use tumult_plugin::discovery::DiscoveredPlugin;
use tumult_plugin::executor::{build_env_vars, check_script_path, validate_arguments};
use tumult_plugin::native::{NativeArgs, NativeExecutorRegistry};

#[cfg(test)]
mod tests;

/// Why an experiment may not start.
#[derive(Debug)]
pub enum CheckError {
    /// The file fails a check that needs no plugin.
    Definition(EngineError),
    /// Steps name something this binary cannot run: one line per step.
    CannotRun(Vec<String>),
    /// The tool policy refuses steps: one line per step.
    Refused(Vec<String>),
}

/// How an admin allows one exact `process` step.
pub const HOW_TO_ALLOW: &str =
    "An admin allows one exact process step with: tumult tools allow-step <experiment file> <activity name>";

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let faults = match self {
            Self::Definition(error) => return error.fmt(f),
            Self::Refused(refused) => return write_refused(f, refused),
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

/// The refusals of the tool policy, one line each, then how an admin
/// allows a `process` step when one is refused.
fn write_refused(f: &mut std::fmt::Formatter<'_>, refused: &[String]) -> std::fmt::Result {
    let steps = if refused.len() == 1 {
        "1 step is"
    } else {
        "steps are"
    };
    let count = if refused.len() == 1 {
        String::new()
    } else {
        format!("{} ", refused.len())
    };
    write!(
        f,
        "{count}{steps} refused by the tool policy:\n  {}",
        refused.join("\n  ")
    )?;
    let process = Rule::ProcessNotListed.to_string();
    if refused.iter().any(|line| line.ends_with(&process)) {
        write!(f, "\n{HOW_TO_ALLOW}")?;
    }
    Ok(())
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
    let injected = injected_names(experiment);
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
                    let arguments = crate::script_arguments(&injected, arguments);
                    script_fault(scripts, plugin, function, &arguments)
                }
                Provider::Process { .. } => None,
            };
            fault.map(|fault| format!("{owner} uses {fault}"))
        })
        .collect()
}

/// What a run of `experiment` injects into its steps, as far as a check
/// needs it: a script step gets the names of the configuration and the
/// secrets of the file as arguments. A check reads the names only, so every
/// value is empty.
fn injected_names(experiment: &Experiment) -> HashMap<String, String> {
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
    env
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
    refuse_operator_settings(plugin, arguments)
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
    arguments: &HashMap<String, String>,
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
        .and_then(|()| check_argument_names(arguments))
        .map_err(|refused| refused.to_string())
        .and_then(|()| check_arguments(plugin, arguments).map_err(|refused| refused.to_string()))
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

/// The verdict of `policy` on every step of `experiment`, its values
/// filled in: the method, the rollbacks, the probes of the steady state,
/// the guards, the controls and the load. A run whose rollback is refused
/// does not start either: its fault could not be undone.
///
/// The `Ok` holds one line for each step that runs under an entry of the
/// admin, not as a tool Tumult provides.
///
/// # Errors
///
/// Returns [`CheckError::Refused`] with one line for each refused step. A
/// line names the step and the rule, never a value of the step: a filled-in
/// value can hold a secret.
pub fn clear_plan(experiment: &Experiment, policy: &ToolPolicy) -> Result<Vec<String>, CheckError> {
    let plugins = crate::policy::plugins_of(policy);
    let steps = named_providers(experiment)
        .into_iter()
        .map(|(owner, provider)| {
            // The judge leaves out the variables Tumult gives a control, so
            // a step may not set them itself.
            if tumult_core::tool_policy::sets_a_control_variable(provider) {
                let rule = Rule::ControlVariableSet;
                return (owner, Verdict::Refused { rule });
            }
            (owner, crate::policy::judge(policy, &plugins, provider))
        });
    let load = experiment
        .load
        .as_ref()
        .map(|load| ("the load".to_string(), policy.judge_load(&load.tool)));
    let mut refused = Vec::new();
    let mut admin = Vec::new();
    for (owner, verdict) in steps.chain(load) {
        match verdict {
            Verdict::Refused { rule } => refused.push(format!("{owner}: {rule}")),
            Verdict::Cleared { admin: Some(entry) } => {
                admin.push(format!("{owner} runs under {entry}"));
            }
            Verdict::Cleared { admin: None } => {}
        }
    }
    if refused.is_empty() {
        return Ok(admin);
    }
    Err(CheckError::Refused(refused))
}
