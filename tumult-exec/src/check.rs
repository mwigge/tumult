//! The one check of an experiment before its first step. `tumult validate`,
//! `tumult run`, `tumult gameday run`, the MCP tools and the run queue of
//! the daemon all make it, so they refuse the same files with the same
//! words. It reads files only and runs nothing.

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use tumult_core::engine::{
    build_config_env, build_secret_env, check_definition, flatten_secrets, EngineError,
};
use tumult_core::near::did_you_mean;
use tumult_core::tool_policy::{AdminStep, Place, PlanRefusal, RefusedStep, ToolPolicy, Verdict};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::arguments::{check_arguments, refuse_operator_settings};
use tumult_plugin::discovery::DiscoveryReport;
use tumult_plugin::executor::{build_env_vars, validate_arguments, ExecutorError};
use tumult_plugin::native::{NativeArgs, NativeExecutorRegistry};

use crate::install::{Lack, Tool};

#[cfg(test)]
mod tests;

/// Why an experiment may not start.
#[derive(Debug)]
pub enum CheckError {
    /// The file fails a check that needs no plugin.
    Definition(EngineError),
    /// Steps name something this binary cannot run: one line per step.
    CannotRun(Vec<String>),
    /// The tool policy refuses steps. `full` names each step as the filled
    /// plan names it, for the user of the CLI and the log of a service; a
    /// remote caller gets `refusal` named as the experiment is written.
    Refused { full: String, refusal: PlanRefusal },
}

pub use tumult_core::tool_policy::HOW_TO_ALLOW;

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let faults = match self {
            Self::Definition(error) => return error.fmt(f),
            Self::Refused { full, .. } => return f.write_str(full),
            Self::CannotRun(faults) => faults,
        };
        if let [fault] = faults.as_slice() {
            return write!(
                f,
                "Tumult starts nothing, because 1 step has a mistake:\n  {fault}"
            );
        }
        write!(
            f,
            "Tumult starts nothing, because {} steps have a mistake:\n  {}",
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
/// controls call, with `scripts` as the script plugins that may run.
///
/// # Errors
///
/// Returns the error of the first check that fails.
pub fn check_experiment<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    scripts: &DiscoveryReport,
) -> Result<(), CheckError> {
    check_definition(experiment, vars)?;
    refuse_steps_that_cannot_run(experiment, vars, scripts)
}

/// [`check_experiment`] with the script plugins `policy` lets a step run:
/// the check of the CLI and of the daemon. Each plugin folder that was
/// left out goes to `warn`, so it does not silently shrink the plugins
/// there are.
///
/// # Errors
///
/// As [`check_experiment`].
pub fn check_under<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    policy: &ToolPolicy,
    warn: impl FnMut(&str),
) -> Result<(), CheckError> {
    check_definition(experiment, vars)?;
    let scripts = crate::policy::plugins_of(policy);
    scripts.warnings.iter().map(String::as_str).for_each(warn);
    refuse_steps_that_cannot_run(experiment, vars, &scripts)
}

/// Refuse an experiment that names a plugin, function or action this
/// binary cannot run, or a script step that the executor would refuse when
/// it starts. Such a step fails only when the run reaches it, which can be
/// after a fault is in place. `vars` are the template values, filled in
/// before an argument of a tool of Tumult is judged. `scripts` are the
/// script plugins that may run, and those of an admin folder that were
/// refused.
///
/// # Errors
///
/// Returns [`CheckError::CannotRun`] with one line per such step.
pub fn refuse_steps_that_cannot_run<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    scripts: &DiscoveryReport,
) -> Result<(), CheckError> {
    let faults = steps_that_cannot_run(experiment, vars, crate::native_registry(), scripts);
    if faults.is_empty() {
        return Ok(());
    }
    Err(CheckError::CannotRun(faults))
}

/// One line per provider that names an unknown plugin, function or action,
/// or a script step that the executor would refuse when it starts.
fn steps_that_cannot_run<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    native: &NativeExecutorRegistry,
    scripts: &DiscoveryReport,
) -> Vec<String> {
    let injected = injected_names(experiment);
    Place::providers_of(experiment)
        .into_iter()
        .filter_map(|(place, provider)| {
            let fault = match provider {
                Provider::Native {
                    plugin,
                    function,
                    arguments,
                } => native_fault((native, scripts), plugin, function, arguments)
                    .or_else(|| tool_argument_fault(plugin, function, &filled(arguments, vars))),
                Provider::Script {
                    plugin,
                    function,
                    arguments,
                    ..
                } => {
                    let arguments = crate::script_arguments(&injected, arguments);
                    script_fault((native, scripts), plugin, function, &arguments)
                }
                Provider::Process { .. } => None,
            };
            fault.map(|fault| format!("{} {fault}", place.owner_in(experiment)))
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
    (native, scripts): (&NativeExecutorRegistry, &DiscoveryReport),
    plugin: &str,
    function: &str,
    arguments: &NativeArgs,
) -> Option<String> {
    let Some(executor) = native.get(plugin) else {
        if scripts.find(plugin).is_some() {
            return Some(other_type(plugin, "script"));
        }
        let names = native.plugin_names();
        return Some(format!(
            "names the plugin '{plugin}', and Tumult has no native plugin of that name. {}The \
             native plugins: {}",
            did_you_mean(plugin, names.iter().copied()),
            names.join(", ")
        ));
    };
    if !executor.functions().contains(&function) {
        return Some(no_function(plugin, function, executor.functions()));
    }
    if plugin == "tumult-ssh" && function == tumult_ssh::RUN_TOOL {
        if let Err(refused) = tumult_ssh::check_run_tool(arguments, false) {
            return Some(format!("uses {plugin}::{function}: {refused}"));
        }
    }
    refuse_operator_settings(plugin, arguments)
        .err()
        .map(|refused| format!("uses {plugin}::{function}: {refused}"))
}

/// What stops a step of `tumult-http` or `tumult-hold` from starting: an
/// argument the function does not take, a required one that is missing,
/// or a value of the wrong type or outside its limits. The names come from
/// the listing of the tool and the values are judged by the code the run
/// uses. A value that still holds a placeholder after the fill of the
/// template values is judged when the run fills it.
///
/// `None` for a step of another plugin.
#[must_use]
pub fn tool_argument_fault(plugin: &str, function: &str, arguments: &NativeArgs) -> Option<String> {
    let parse: fn(&str, &NativeArgs) -> Result<(), tumult_plugin::native::NativeError> =
        match plugin {
            tumult_http::PLUGIN => tumult_http::check_arguments,
            crate::hold::PLUGIN => crate::hold::check_arguments,
            _ => return None,
        };
    let declared = crate::native_registry().get(plugin)?.arguments(function);
    let fault = argument_names_fault(function, declared, arguments).or_else(|| {
        let known: NativeArgs = arguments
            .iter()
            .filter(|(name, value)| !name.contains("${") && !value.to_string().contains("${"))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let unfilled = declared
            .iter()
            .any(|argument| argument.required && !known.contains_key(argument.name));
        if unfilled {
            return None;
        }
        parse(function, &known).err().map(|error| error.to_string())
    })?;
    Some(format!("uses {plugin}::{function}: {fault}"))
}

/// The first argument of `arguments` that `declared` does not list, or the
/// first one it lists as required that is missing.
fn argument_names_fault(
    function: &str,
    declared: &[tumult_plugin::native::NativeArgument],
    arguments: &NativeArgs,
) -> Option<String> {
    let mut given: Vec<&String> = arguments.keys().collect();
    given.sort();
    // A name a value fills is refused by the tool policy, with its own rule.
    let unknown = given.into_iter().find(|name| {
        !name.contains("${")
            && !declared
                .iter()
                .any(|argument| argument.name == name.as_str())
            && !tumult_core::tool_policy::is_a_control_argument(name)
            && name.as_str() != tumult_core::tool_policy::CARRIES_SERVER_VALUE
    });
    if let Some(name) = unknown {
        let names: Vec<&str> = declared.iter().map(|argument| argument.name).collect();
        return Some(format!(
            "argument `{name}`: {function} has no such argument. {}It takes: {}",
            did_you_mean(name, names.iter().copied()),
            names.join(", ")
        ));
    }
    declared
        .iter()
        .find(|argument| argument.required && !arguments.contains_key(argument.name))
        .map(|argument| {
            format!(
                "argument `{}`: it is missing. Add it under arguments",
                argument.name
            )
        })
}

/// `arguments` with each `${name}` of `vars` filled in a text value.
fn filled<S: BuildHasher>(arguments: &NativeArgs, vars: &HashMap<String, String, S>) -> NativeArgs {
    arguments
        .iter()
        .map(|(name, value)| {
            let value = match value {
                serde_json::Value::String(text) => {
                    let text = vars.iter().fold(text.clone(), |text, (var, filling)| {
                        text.replace(&format!("${{{var}}}"), filling)
                    });
                    serde_json::Value::String(text)
                }
                other => other.clone(),
            };
            (name.clone(), value)
        })
        .collect()
}

/// What stops a script step from starting: its plugin was refused or is
/// unknown, its function is unknown, its script is not in the tree of the
/// plugin, or the executor refuses one of `arguments`, the arguments it
/// gets.
fn script_fault(
    (native, scripts): (&NativeExecutorRegistry, &DiscoveryReport),
    plugin: &str,
    function: &str,
    arguments: &HashMap<String, String>,
) -> Option<String> {
    if let Some(refused) = scripts.refusal_of(plugin) {
        return Some(format!("uses {}", refused.reason));
    }
    let Some(found) = scripts.find(plugin) else {
        if native.get(plugin).is_some() {
            return Some(other_type(plugin, "native"));
        }
        let available: Vec<&str> = scripts
            .plugins
            .iter()
            .map(|p| p.manifest.name.as_str())
            .collect();
        return Some(format!(
            "names the plugin '{plugin}', and Tumult has no script plugin of that name. {}The \
             script plugins: {}. Is it a plugin of your own? An admin allows its folder with: {} \
             <folder>",
            did_you_mean(plugin, available.iter().copied()),
            available.join(", "),
            tumult_plugin::discovery::ALLOW_PLUGIN
        ));
    };
    // Actions first, then probes, as the run looks them up.
    let Some(declared) = found.manifest.function(function) else {
        let names: Vec<&str> = found
            .manifest
            .actions
            .iter()
            .map(|a| a.name.as_str())
            .chain(found.manifest.probes.iter().map(|p| p.name.as_str()))
            .collect();
        return Some(no_function(plugin, function, &names));
    };
    script_in_tree(found, declared.script)
        .and_then(|()| check_argument_names(arguments))
        .map_err(|refused| refused.to_string())
        .and_then(|()| {
            check_arguments(plugin, function, declared.arguments, arguments)
                .map_err(|refused| refused.to_string())
        })
        .err()
        .map(|refused| format!("uses {plugin}::{function}: {refused}"))
}

/// A step whose plugin is there under the other type of provider.
fn other_type(plugin: &str, is: &str) -> String {
    format!("names the plugin {plugin} with the wrong type. It is a {is} plugin: write type: {is}")
}

/// A step whose plugin is there and has no function `function`.
fn no_function(plugin: &str, function: &str, there: &[&str]) -> String {
    format!(
        "names the function '{function}', and {plugin} has no function of that name. {}Its \
         functions: {}",
        did_you_mean(function, there.iter().copied()),
        there.join(", ")
    )
}

/// Whether the tree of `found` holds `script`. A path that climbs out of the
/// folder of the plugin, or starts at the root, is outside it.
fn script_in_tree(
    found: &tumult_plugin::discovery::DiscoveredPlugin,
    script: &std::path::Path,
) -> Result<(), ExecutorError> {
    let shown = script.display().to_string();
    let climbs = script.components().any(|part| {
        !matches!(
            part,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    });
    if climbs {
        return Err(ExecutorError::ScriptOutsidePlugin(shown));
    }
    match found.tree.file(script) {
        Some(_) => Ok(()),
        None => Err(ExecutorError::ScriptNotFound(shown)),
    }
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
/// the guards, the controls and the load, on the day of the clock. A run
/// whose rollback is refused does not start either: its fault could not be
/// undone.
///
/// The `Ok` holds one line for each step that runs under an entry of the
/// admin, not as a tool Tumult provides.
///
/// # Errors
///
/// Returns [`CheckError::Refused`] with each refused step and its rule.
pub fn clear_plan(experiment: &Experiment, policy: &ToolPolicy) -> Result<Vec<String>, CheckError> {
    clear_plan_on(experiment, policy, chrono::Utc::now().date_naive())
}

/// [`clear_plan`] on the day `today`: an `allow_steps` entry that expired
/// before it refuses its step.
///
/// # Errors
///
/// As [`clear_plan`].
pub fn clear_plan_on(
    experiment: &Experiment,
    policy: &ToolPolicy,
    today: chrono::NaiveDate,
) -> Result<Vec<String>, CheckError> {
    clear_plan_with(
        experiment,
        policy,
        &crate::policy::plugins_of(policy),
        today,
    )
}

/// [`clear_plan`] of a run that is to start on this machine, or of its dry
/// run: a program that a step or the load needs and that is not here
/// refuses the plan too, before the first fault. The caller asks for every
/// experiment of a `GameDay` before the first one starts.
///
/// # Errors
///
/// As [`clear_plan`], and [`CheckError::Refused`] for a missing program or
/// a function that needs the Docker socket where the steps have none.
pub fn clear_to_start(
    experiment: &Experiment,
    policy: &ToolPolicy,
) -> Result<Vec<String>, CheckError> {
    let admin = clear_plan(experiment, policy)?;
    let plugins = crate::policy::plugins_of(policy);
    let path = path_of_the_programs(policy);
    if let Some(refusal) = crate::docker_socket::refusal(experiment, &plugins, policy, &path) {
        return Err(CheckError::Refused {
            full: refusal.named_in(experiment),
            refusal,
        });
    }
    match missing_programs(experiment, policy) {
        None => Ok(admin),
        Some(reason) => Err(CheckError::Refused {
            full: reason.clone(),
            refusal: PlanRefusal::NotTaken(reason),
        }),
    }
}

/// Which programs of the steps and the load of `experiment` are not on this
/// machine, in words, or `None` when they all are, or the run installs them
/// (`install_in` of the tool policy). For `tumult validate` it is a
/// warning: the machine that checks a file may not be the one that runs it.
/// On a service the text names no folder. A step that needs the Docker
/// socket where the steps have none is named too, by its place: the text may
/// go to a caller who may not read a name that a value filled in.
#[must_use]
pub fn missing_programs(experiment: &Experiment, policy: &ToolPolicy) -> Option<String> {
    let path = path_of_the_programs(policy);
    let plugins = crate::policy::plugins_of(policy);
    let socket = crate::docker_socket::refusal(experiment, &plugins, policy, &path);
    let lacks = crate::install::lacks_of(experiment, &plugins, &path);
    let programs = crate::install::refusal(experiment, &lacks, policy, &path);
    let reasons: Vec<String> = socket
        .map(|r| r.to_string())
        .into_iter()
        .chain(programs)
        .collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// The packages a run of `experiment` installs before its first step under
/// `policy`, one line each: none when nothing is missing or the operator
/// does not let a run install.
#[must_use]
pub fn packages_to_install(experiment: &Experiment, policy: &ToolPolicy) -> Vec<String> {
    let lacks = lacks_under(experiment, policy, &path_of_the_programs(policy));
    let planned = crate::install::planned(experiment, &lacks, policy).unwrap_or_default();
    crate::install::named(planned)
        .into_iter()
        .map(|(name, how)| format!("{name}: {how}"))
        .collect()
}

fn lacks_under(experiment: &Experiment, policy: &ToolPolicy, path: &std::ffi::OsStr) -> Vec<Lack> {
    crate::install::lacks_of(experiment, &crate::policy::plugins_of(policy), path)
}

/// What the load tool of `load` lacks: its program, or the one the operator
/// names for it, is not on `path`, the path of the programs of the steps,
/// where the driver looks for it.
pub(crate) fn load_lack(
    load: &tumult_core::types::LoadConfig,
    path: &std::ffi::OsStr,
) -> Option<Lack> {
    use tumult_core::types::LoadTool;
    let (tool, variable) = match load.tool {
        LoadTool::K6 => ("k6", "TUMULT_K6_BINARY"),
        LoadTool::Oha => ("oha", "TUMULT_OHA_BINARY"),
        // The tool policy refuses it by its own rule.
        LoadTool::Jmeter => return None,
    };
    let program = std::env::var(variable).unwrap_or_else(|_| tool.to_string());
    let found = if program.contains('/') {
        std::path::Path::new(&program).is_file()
    } else {
        tumult_plugin::programs::found_on(&program, path).is_some()
    };
    (!found).then(|| Lack {
        tool: Tool::Load {
            variable,
            set: program != tool,
        },
        missing: vec![tool.to_string()],
    })
}

/// Why the shared load of a `GameDay` can not start on this machine: its
/// program is not here, and the day does not install it. It is `None` for a
/// day without a load.
#[must_use]
pub fn missing_program_of_the_day(
    day: &tumult_core::types::GameDay,
    policy: &ToolPolicy,
) -> Option<String> {
    let plan = Experiment {
        load: day.load.clone(),
        ..Experiment::default()
    };
    missing_programs(&plan, policy)
}

/// The path the programs of the steps are looked up on under `policy`.
pub(crate) fn path_of_the_programs(policy: &ToolPolicy) -> std::ffi::OsString {
    let folders = Some(policy.step_path()).filter(|folders| !folders.is_empty());
    tumult_plugin::programs::path_of_the_steps(folders.as_deref())
}

/// The verdict on the load: a tool Tumult provides, and an `oha` URL the
/// host rules let it reach.
fn judge_load(policy: &ToolPolicy, load: &tumult_core::types::LoadConfig) -> Verdict {
    match policy.judge_load(&load.tool) {
        Verdict::Cleared { .. } => policy.judge_load_target(load),
        refused @ Verdict::Refused { .. } => refused,
    }
}

/// [`clear_plan_on`] with `plugins`, the script plugins the policy lets a
/// step run, as the run read them.
///
/// # Errors
///
/// As [`clear_plan`].
pub fn clear_plan_with(
    experiment: &Experiment,
    policy: &ToolPolicy,
    plugins: &DiscoveryReport,
    today: chrono::NaiveDate,
) -> Result<Vec<String>, CheckError> {
    let admin = admin_steps_with(experiment, policy, plugins, today)?;
    Ok(admin.iter().map(|step| step.line_in(experiment)).collect())
}

/// [`clear_plan_with`], with each step under an entry of the admin by its
/// place.
pub(crate) fn admin_steps_with(
    experiment: &Experiment,
    policy: &ToolPolicy,
    plugins: &DiscoveryReport,
    today: chrono::NaiveDate,
) -> Result<Vec<AdminStep>, CheckError> {
    let steps = Place::providers_of(experiment)
        .into_iter()
        .map(|(place, provider)| {
            (
                place,
                crate::policy::judge_on(policy, plugins, provider, today),
            )
        });
    let load = experiment
        .load
        .as_ref()
        .map(|load| (Place::Load, judge_load(policy, load)));
    let mut refused = Vec::new();
    let mut admin = Vec::new();
    for (place, verdict) in steps.chain(load) {
        match verdict {
            Verdict::Refused { rule } => refused.push(RefusedStep { place, rule }),
            Verdict::Cleared { admin: Some(entry) } => admin.push(AdminStep { place, entry }),
            Verdict::Cleared { admin: None } => {}
        }
    }
    if refused.is_empty() {
        return Ok(admin);
    }
    let refusal = PlanRefusal::Steps(refused);
    Err(CheckError::Refused {
        full: refusal.named_in(experiment),
        refusal,
    })
}
