//! What an experiment may give for the arguments of a plugin.
//!
//! An argument reaches the scripts of a plugin as a `TUMULT_*` variable and
//! a native plugin as a value. Some arguments name a program or an image
//! that the plugin starts, and some name a file that it writes or removes.
//! [`ARGUMENT_RULES`] lists them, and the rule of each one. An argument
//! with no rule goes to the plugin as it is.
//!
//! The check before a run and the start of a step read the same table, for
//! script plugins and for native plugins. A script plugin also declares the
//! arguments of each function in its manifest ([`crate::declared`]): an
//! argument it does not declare is refused, and an argument it declares as
//! a path is a file inside the folder for files.

use std::collections::HashMap;
use std::ffi::OsString;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::declared::check_declared;
use crate::manifest::{ArgumentType, ScriptArgument};

/// The variable that names the folder for files. Without it the folder is
/// `.tumult/files` in the home folder.
pub const FILES_DIR: &str = tumult_spawn::environment::FILES_DIR;

/// What an experiment may give for one argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// Nothing. The argument names a program, a command, an image or a
    /// folder of programs. Only the operator names it, in one of these
    /// variables of the environment of Tumult.
    Operator(&'static [&'static str]),
    /// A file or a folder that the plugin reads, writes or removes. It stays
    /// inside the folder for files.
    File,
    /// An output: a word of `files` and then a file inside the folder for
    /// files, a name of `addresses` alone or with `=` and an address, or
    /// a name of `others` alone, which write no file and name no address.
    /// The tool policy judges the host of an address before the run. The
    /// operator may name any output in `setting`.
    Output {
        files: &'static [&'static str],
        addresses: &'static [&'static str],
        others: &'static [&'static str],
        setting: &'static str,
    },
}

/// The rule of one argument of one plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArgumentRule {
    pub plugin: &'static str,
    pub argument: &'static str,
    pub bound: Bound,
}

const fn rule(plugin: &'static str, argument: &'static str, bound: Bound) -> ArgumentRule {
    ArgumentRule {
        plugin,
        argument,
        bound,
    }
}

/// The variable for the image that `pod_network_latency` starts.
pub const K8S_NETEM_IMAGE: &str = tumult_spawn::environment::K8S_NETEM_IMAGE;

/// The variable for the image that `pod_stress` starts.
pub const K8S_STRESS_IMAGE: &str = tumult_spawn::environment::K8S_STRESS_IMAGE;

/// Every argument that has a rule. The variables a rule leaves to the
/// operator are on the one list of the settings of the operator,
/// [`tumult_spawn::environment::OPERATOR_SETTINGS`]: a step gets them from
/// the environment of Tumult, and a step of a service never sets them.
pub const ARGUMENT_RULES: &[ArgumentRule] = &[
    rule("tumult-loadtest", "k6_results", Bound::File),
    rule(
        "tumult-loadtest",
        "k6_out",
        Bound::Output {
            files: &["json=", "csv="],
            addresses: &["influxdb"],
            others: &[
                "cloud",
                "experimental-opentelemetry",
                "experimental-prometheus-rw",
                "json",
                "opentelemetry",
            ],
            setting: tumult_spawn::environment::K6_OUT,
        },
    ),
    rule(
        "tumult-pumba",
        "pumba_image",
        Bound::Operator(&[tumult_spawn::environment::PUMBA_IMAGE]),
    ),
    rule(
        "tumult-pumba",
        "stress_image",
        Bound::Operator(&[tumult_spawn::environment::STRESS_IMAGE]),
    ),
    rule(
        "tumult-kubernetes",
        "image",
        Bound::Operator(&[K8S_NETEM_IMAGE, K8S_STRESS_IMAGE]),
    ),
    rule("tumult-db-postgres", "backup_path", Bound::File),
    rule("tumult-db-postgres", "ledger_path", Bound::File),
];

/// An argument that its rule refuses. It never holds the value.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
#[error("invalid argument `{argument}`: {reason}")]
pub struct ArgumentRefused {
    /// The name of the argument, as the experiment writes it.
    pub argument: String,
    pub reason: String,
}

/// Refuse the arguments that only the operator sets for `plugin`. A name is
/// compared in capitals, as the script gets it.
///
/// # Errors
///
/// Returns [`ArgumentRefused`] for the first such argument. It names the
/// variables that the operator sets.
pub fn refuse_operator_settings<V, S: BuildHasher>(
    plugin: &str,
    arguments: &HashMap<String, V, S>,
) -> Result<(), ArgumentRefused> {
    for rule in rules_of(plugin) {
        let Bound::Operator(settings) = rule.bound else {
            continue;
        };
        if let Some(name) = given(rule.argument, arguments.keys()) {
            return Err(ArgumentRefused {
                argument: name.clone(),
                reason: format!(
                    "only the operator names what this plugin starts. Remove it from the \
                     experiment, and set {} in the environment of Tumult",
                    settings.join(" or ")
                ),
            });
        }
    }
    Ok(())
}

/// The names of the arguments of `plugin` that only the operator sets, which
/// [`refuse_operator_settings`] refuses with the settings to use instead.
#[must_use]
pub fn operator_setting_names(plugin: &str) -> Vec<&'static str> {
    rules_of(plugin)
        .filter(|rule| matches!(rule.bound, Bound::Operator(_)))
        .map(|rule| rule.argument)
        .collect()
}

/// Check the arguments of `plugin::function`, a script step, before the
/// run, against its rules and the arguments it `declared`. A value with a
/// `${...}` in it is checked when the step starts.
///
/// # Errors
///
/// Returns [`ArgumentRefused`] for the first argument that its rule or its
/// declaration refuses.
pub fn check_arguments<S: BuildHasher>(
    plugin: &str,
    function: &str,
    declared: &[ScriptArgument],
    arguments: &HashMap<String, String, S>,
) -> Result<(), ArgumentRefused> {
    refuse_operator_settings(plugin, arguments)?;
    check_declared(plugin, function, declared, arguments, false)?;
    let filled = arguments
        .iter()
        .filter(|(_, value)| !value.contains("${"))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let folder = files_folder();
    settled_arguments(plugin, declared, filled, &|file| {
        settled_file(file, folder.as_deref())
    })
    .map(drop)
}

/// The arguments the step `plugin::function` gets: each file as a full
/// path inside the folder for files, and every other argument as it is.
/// Makes the folder when an argument names a file in it.
///
/// # Errors
///
/// Returns [`ArgumentRefused`] for the first argument that its rule or its
/// declaration refuses, or that names a file when the folder cannot be
/// made.
pub fn arguments_of_a_step<S: BuildHasher>(
    plugin: &str,
    function: &str,
    declared: &[ScriptArgument],
    arguments: &HashMap<String, String, S>,
) -> Result<HashMap<String, String>, ArgumentRefused> {
    refuse_operator_settings(plugin, arguments)?;
    check_declared(plugin, function, declared, arguments, true)?;
    let given = arguments
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let folder = files_folder();
    settled_arguments(plugin, declared, given, &|file| {
        let path = settled_file(file, folder.as_deref())?;
        if let Some(folder) = &folder {
            make_private_folder(folder).map_err(|error| {
                format!("the folder for files ({FILES_DIR}) cannot be made: {error}")
            })?;
        }
        Ok(path)
    })
}

/// Gives a file that an argument names as the path the plugin gets, or the
/// reason to refuse it.
type Settle<'a> = &'a dyn Fn(&str) -> Result<String, String>;

/// `arguments` with each file that one of them names as `settle` gives it:
/// the files of the rules of `plugin` and the paths it `declared`.
fn settled_arguments(
    plugin: &str,
    declared: &[ScriptArgument],
    mut arguments: HashMap<String, String>,
    settle: Settle,
) -> Result<HashMap<String, String>, ArgumentRefused> {
    let rules = rules_of(plugin).map(|rule| (rule.argument, rule.bound));
    let paths = declared
        .iter()
        .filter(|d| d.kind == ArgumentType::Path)
        .filter(|d| !rules_of(plugin).any(|rule| rule.argument == d.name))
        .map(|d| (d.name.as_str(), Bound::File));
    let bounds: Vec<(&str, Bound)> = rules.chain(paths).collect();
    for (name, bound) in bounds {
        let Some(argument) = given(name, arguments.keys()).cloned() else {
            continue;
        };
        let value = &arguments[&argument];
        // The scripts read an empty value as no value.
        if value.is_empty() {
            continue;
        }
        let settled = match bound {
            Bound::Operator(_) => continue,
            Bound::File => settle(value),
            Bound::Output {
                files,
                addresses,
                others,
                setting,
            } => settled_output(value, settle, files, addresses, others, setting),
        };
        match settled {
            Ok(value) => arguments.insert(argument, value),
            Err(reason) => return Err(ArgumentRefused { argument, reason }),
        };
    }
    Ok(arguments)
}

fn rules_of(plugin: &str) -> impl Iterator<Item = &'static ArgumentRule> + '_ {
    ARGUMENT_RULES
        .iter()
        .filter(move |rule| rule.plugin == plugin)
}

/// The name in `names` that is `argument` in capitals. The script executor
/// refuses a step with two such names, as they become one variable.
fn given<'a>(argument: &str, names: impl Iterator<Item = &'a String>) -> Option<&'a String> {
    names
        .filter(|name| name.to_uppercase() == argument.to_uppercase())
        .min()
}

/// The output `value`, with its file as `settle` gives it.
fn settled_output(
    value: &str,
    settle: Settle,
    files: &[&str],
    addresses: &[&str],
    others: &[&str],
    setting: &str,
) -> Result<String, String> {
    let of_a_file = files
        .iter()
        .find_map(|word| Some((word, value.strip_prefix(word)?)));
    // An output can read `=` and `,` in a file name as options of its own,
    // and one of them can name another file.
    if let Some((word, file)) =
        of_a_file.filter(|(_, file)| !file.is_empty() && !file.contains(['=', ',']))
    {
        return settle(file).map(|path| format!("{word}{path}"));
    }
    let to_an_address = addresses.iter().any(|name| {
        value == *name
            || value
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
                .is_some_and(|address| !address.is_empty())
    });
    if of_a_file.is_none() && (to_an_address || others.contains(&value)) {
        return Ok(value.to_string());
    }
    Err(format!(
        "it must be {} and a plain file name, {} alone or with = and an address, or one of {}. \
         The operator can name another output in {setting}",
        files.join(" or "),
        addresses.join(" or "),
        others.join(", ")
    ))
}

/// The full path of the file `value` names, inside `folder`.
fn settled_file(value: &str, folder: Option<&Path>) -> Result<String, String> {
    let Some(folder) = folder else {
        return Err(format!(
            "there is no folder for files: the operator must set {FILES_DIR} or HOME"
        ));
    };
    inside(folder, value).ok_or_else(|| {
        format!(
            "it must name a file inside the folder for files. The operator sets that folder in \
             {FILES_DIR} (default: ~/.tumult/files)"
        )
    })
}

/// The folder for files, or `None` when no variable names one.
fn files_folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value: &OsString| !value.is_empty());
    let folder = set(FILES_DIR)
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| Path::new(&home).join(".tumult/files")))?;
    std::path::absolute(folder).ok()
}

/// The full path of `value` read from `folder`, with every link followed,
/// when it is inside `folder`.
fn inside(folder: &Path, value: &str) -> Option<String> {
    let root = settled_path(folder)?;
    let path = settled_path(&root.join(value))?;
    if path == root || !path.starts_with(&root) {
        return None;
    }
    path.into_os_string().into_string().ok()
}

/// `path` with every link followed. The last parts of it may not exist yet.
/// `None` for a link that leads nowhere and for a `..` after a part that
/// does not exist: where they lead is not known before they are there.
fn settled_path(path: &Path) -> Option<PathBuf> {
    let mut there = path;
    let mut missing = Vec::new();
    while there.symlink_metadata().is_err() {
        missing.push(there.file_name()?);
        there = there.parent()?;
    }
    let mut settled = there.canonicalize().ok()?;
    settled.extend(missing.into_iter().rev());
    Some(settled)
}

/// Make `folder` and its parents. Only the user of Tumult can read what it
/// makes: a file in it can be a backup of a database.
fn make_private_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

#[cfg(test)]
mod tests;
