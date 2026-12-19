//! The values a run reads of the host it runs on: the variables that its
//! `configuration` and `secrets` of type env name, and the files its
//! secrets of type file name.
//!
//! The CLI reads the environment and the files of the user who runs it. A
//! service, the daemon or MCP, reads only what the operator lists in the
//! tool policy: the variables under `env_names` and the files in a folder
//! under `secret_sources`. By default it reads none. On a service a value
//! it reads may fill only the value of a step argument or of a step env
//! entry, never a title, a name, an id or another field of the plan.

use std::collections::HashMap;

use crate::tool_policy::{
    HostRead, SourceRule, ToolPolicy, HOW_TO_ALLOW_ENV, HOW_TO_ALLOW_SECRET_FOLDER,
};
use crate::types::{ConfigValue, Experiment, SecretValue};

use super::config::{resolve_config, resolve_secrets, without_last_line_ending};
use super::EngineError;

/// Who reads the values of the host for a run.
#[derive(Debug, Clone, Copy)]
pub enum Seat<'a> {
    /// The CLI: the environment and the files of the user who runs it.
    User,
    /// A service: only what the operator lists in this tool policy.
    Service(&'a ToolPolicy),
}

/// The values a run read of its host, and the names it read them from.
#[derive(Debug, Default)]
pub struct Sources {
    /// Each configuration value, by its key.
    pub config: HashMap<String, String>,
    /// Each secret value, by its group and its key.
    pub secrets: HashMap<String, HashMap<String, String>>,
    /// The name of each variable of the host the run read, in the order of
    /// the file. Never a value.
    pub variables: Vec<String>,
    /// Each secret file the run read, as the experiment names it. Never
    /// its text.
    pub files: Vec<String>,
}

impl Sources {
    /// The names of what the run read of its host, for its journal.
    #[must_use]
    pub fn host_read(&self) -> HostRead {
        HostRead {
            variables: self.variables.clone(),
            files: self.files.clone(),
        }
    }
}

/// The names of what a run of `experiment` reads of its host: each
/// variable and each secret file it names, in the order of the file.
#[must_use]
pub fn host_read_of(experiment: &Experiment) -> HostRead {
    HostRead {
        variables: variables_named(experiment),
        files: files_named(experiment),
    }
}

/// Why the values of the host were not read.
#[derive(Debug)]
pub enum SourcesError {
    /// The seat refuses values the experiment names.
    Refused(SourcesRefusal),
    /// A configuration value could not be read.
    Config(EngineError),
    /// A secret could not be read.
    Secrets(EngineError),
}

impl std::fmt::Display for SourcesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(refusal) => refusal.fmt(f),
            Self::Config(error) | Self::Secrets(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SourcesError {}

/// Where an experiment names a value of the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueName {
    /// The configuration value of this key.
    Config(String),
    /// The secret of this group and key.
    Secret(String, String),
}

impl std::fmt::Display for ValueName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(key) => write!(f, "configuration '{key}'"),
            Self::Secret(group, key) => write!(f, "secret '{group}.{key}'"),
        }
    }
}

/// One value of the host a service does not read or place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusedSource {
    /// The variable `variable`, as written, that `name` reads.
    Variable {
        name: ValueName,
        variable: String,
        rule: SourceRule,
    },
    /// The file that `name` reads.
    File { name: ValueName, rule: SourceRule },
    /// The placeholder `placeholder`, as written, of a value of the host in
    /// a field that is not the value of a step argument or env entry.
    Field { field: String, placeholder: String },
}

impl std::fmt::Display for RefusedSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Variable {
                name,
                variable,
                rule,
            } => write!(f, "{name} (variable {variable}): {rule}"),
            Self::File { name, rule } => write!(f, "{name} (its file): {rule}"),
            Self::Field { field, placeholder } => write!(
                f,
                "{field} ({placeholder}): on this server a value of the server may fill only the \
                 value of a step argument or of a step env entry"
            ),
        }
    }
}

/// The values of the host that a service refuses for a run, in the order
/// of the file. Every part comes from the experiment as written and from
/// fixed words: never a value of the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcesRefusal {
    pub refused: Vec<RefusedSource>,
}

impl std::fmt::Display for SourcesRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let head = if self.refused.len() == 1 {
            "1 value of this server is refused for the run".to_string()
        } else {
            format!(
                "{} values of this server are refused for the run",
                self.refused.len()
            )
        };
        write!(f, "{head}:")?;
        for refused in &self.refused {
            write!(f, "\n  {refused}")?;
        }
        let rule_of = |refused: &RefusedSource| match refused {
            RefusedSource::Variable { rule, .. } | RefusedSource::File { rule, .. } => Some(*rule),
            RefusedSource::Field { .. } => None,
        };
        let rules: Vec<SourceRule> = self.refused.iter().filter_map(rule_of).collect();
        if rules.contains(&SourceRule::VariableNotListed) {
            write!(f, "\n{HOW_TO_ALLOW_ENV}")?;
        }
        if rules.contains(&SourceRule::FileNotInFolder) {
            write!(f, "\n{HOW_TO_ALLOW_SECRET_FOLDER}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SourcesRefusal {}

/// Read the values of the host that `experiment` names, as `seat` may.
/// `vars` are the template values of the run, which the caller gives.
///
/// # Errors
///
/// [`SourcesError::Refused`] with every value a service may not read or
/// place, before any is read; [`SourcesError::Config`] or
/// [`SourcesError::Secrets`] when a value it may read is not there.
pub fn read_sources<S: std::hash::BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    seat: Seat<'_>,
) -> Result<Sources, SourcesError> {
    let policy = match seat {
        Seat::User => return read_as_user(experiment),
        Seat::Service(policy) => policy,
    };
    let mut refused = refused_reads(experiment, policy);
    refused.extend(misplaced(experiment, vars));
    if !refused.is_empty() {
        return Err(SourcesError::Refused(SourcesRefusal { refused }));
    }
    read_as_service(experiment, policy)
}

/// The values of the host as the user of the CLI reads them.
fn read_as_user(experiment: &Experiment) -> Result<Sources, SourcesError> {
    Ok(Sources {
        config: resolve_config(&experiment.configuration).map_err(SourcesError::Config)?,
        secrets: resolve_secrets(&experiment.secrets).map_err(SourcesError::Secrets)?,
        variables: variables_named(experiment),
        files: files_named(experiment),
    })
}

/// Each variable `experiment` names, in the order of the file.
fn variables_named(experiment: &Experiment) -> Vec<String> {
    let config = experiment
        .configuration
        .values()
        .filter_map(|value| match value {
            ConfigValue::Env { key } => Some(key.clone()),
            ConfigValue::Inline { .. } => None,
        });
    let secrets = experiment
        .secrets
        .values()
        .flat_map(indexmap::IndexMap::values)
        .filter_map(|value| match value {
            SecretValue::Env { key } => Some(key.clone()),
            SecretValue::File { .. } => None,
        });
    config.chain(secrets).collect()
}

/// Each secret file `experiment` names, as written, in the order of the
/// file.
fn files_named(experiment: &Experiment) -> Vec<String> {
    experiment
        .secrets
        .values()
        .flat_map(indexmap::IndexMap::values)
        .filter_map(|value| match value {
            SecretValue::File { path } => Some(path.display().to_string()),
            SecretValue::Env { .. } => None,
        })
        .collect()
}

/// Each variable and file `experiment` names that `policy` does not let a
/// service read. A file outside the listed folders is refused without a
/// look at the host.
fn refused_reads(experiment: &Experiment, policy: &ToolPolicy) -> Vec<RefusedSource> {
    let mut refused = Vec::new();
    for (key, value) in &experiment.configuration {
        if let ConfigValue::Env { key: variable } = value {
            if let Err(rule) = policy.reads_variable(variable) {
                refused.push(RefusedSource::Variable {
                    name: ValueName::Config(key.clone()),
                    variable: variable.clone(),
                    rule,
                });
            }
        }
    }
    for (group, entries) in &experiment.secrets {
        for (key, value) in entries {
            let name = ValueName::Secret(group.clone(), key.clone());
            match value {
                SecretValue::Env { key: variable } => {
                    if let Err(rule) = policy.reads_variable(variable) {
                        refused.push(RefusedSource::Variable {
                            name,
                            variable: variable.clone(),
                            rule,
                        });
                    }
                }
                SecretValue::File { path } => {
                    if let Err(rule) = policy.read_secret_file(path) {
                        refused.push(RefusedSource::File { name, rule });
                    }
                }
            }
        }
    }
    refused
}

/// The values of the host `experiment` names, read by a service under
/// `policy`, which lets it read each of them.
fn read_as_service(experiment: &Experiment, policy: &ToolPolicy) -> Result<Sources, SourcesError> {
    let mut sources = Sources {
        variables: variables_named(experiment),
        files: files_named(experiment),
        ..Sources::default()
    };
    for (key, value) in &experiment.configuration {
        let value = match value {
            ConfigValue::Inline { value } => value.clone(),
            ConfigValue::Env { key: variable } => std::env::var(variable).map_err(|_| {
                SourcesError::Config(EngineError::ConfigResolutionFailed {
                    key: key.clone(),
                    env_key: variable.clone(),
                })
            })?,
        };
        sources.config.insert(key.clone(), value);
    }
    for (group, entries) in &experiment.secrets {
        let mut read = HashMap::new();
        for (key, value) in entries {
            let value = match value {
                SecretValue::Env { key: variable } => std::env::var(variable).map_err(|_| {
                    SourcesError::Secrets(EngineError::SecretResolutionFailed {
                        group: group.clone(),
                        key: key.clone(),
                        env_key: variable.clone(),
                    })
                })?,
                SecretValue::File { path } => {
                    let text = policy.read_secret_file(path).map_err(|rule| {
                        SourcesError::Refused(SourcesRefusal {
                            refused: vec![RefusedSource::File {
                                name: ValueName::Secret(group.clone(), key.clone()),
                                rule,
                            }],
                        })
                    })?;
                    without_last_line_ending(&text).to_string()
                }
            };
            read.insert(key.clone(), value);
        }
        sources.secrets.insert(group.clone(), read);
    }
    Ok(sources)
}

/// Each placeholder of a value of the host in a field of `experiment` that
/// is not the value of a step argument or of a step env entry, judged on
/// the written form. A placeholder that a template value of `vars` fills
/// holds no value of the host.
fn misplaced<S: std::hash::BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Vec<RefusedSource> {
    let Ok(tree) = serde_json::to_value(experiment) else {
        return Vec::new();
    };
    let of_the_host = |name: &str| !vars.contains_key(name) && names_the_host(experiment, name);
    let mut refused = Vec::new();
    walk(&tree, &mut Vec::new(), &mut |path, text, is_value| {
        if is_value && is_a_step_value(path) {
            return;
        }
        for name in placeholders(text) {
            if of_the_host(&name) {
                refused.push(RefusedSource::Field {
                    field: field_name(path, is_value),
                    placeholder: format!("${{{name}}}"),
                });
            }
        }
    });
    refused
}

/// Whether the placeholder `name` names a value of the host in
/// `experiment`: a configuration value of type env, or any secret.
fn names_the_host(experiment: &Experiment, name: &str) -> bool {
    if let Some(key) = name.strip_prefix("config.") {
        return matches!(
            experiment.configuration.get(key),
            Some(ConfigValue::Env { .. })
        );
    }
    let Some(flat) = name.strip_prefix("secrets.") else {
        return false;
    };
    experiment.secrets.iter().any(|(group, entries)| {
        flat.strip_prefix(group.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .is_some_and(|key| entries.contains_key(key))
    })
}

/// Call `visit` with each text of `value`: each key of an object, with
/// `false`, and each string, with `true`, and the path to it.
fn walk(
    value: &serde_json::Value,
    path: &mut Vec<String>,
    visit: &mut dyn FnMut(&[String], &str, bool),
) {
    match value {
        serde_json::Value::String(text) => visit(path, text, true),
        serde_json::Value::Array(items) => {
            for (at, item) in items.iter().enumerate() {
                path.push(at.to_string());
                walk(item, path, visit);
                path.pop();
            }
        }
        serde_json::Value::Object(fields) => {
            for (key, item) in fields {
                path.push(key.clone());
                visit(path, key, false);
                walk(item, path, visit);
                path.pop();
            }
        }
        _ => {}
    }
}

/// Whether `path` leads to the value of an argument or of an env entry of
/// a step: below `provider.arguments` or `provider.env`.
fn is_a_step_value(path: &[String]) -> bool {
    path.iter().enumerate().any(|(at, part)| {
        part == "provider"
            && path
                .get(at + 1)
                .is_some_and(|next| next == "arguments" || next == "env")
            && path.len() > at + 2
    })
}

/// The field at `path`, for a caller: `the title`, or `the field
/// method[0].name`, and `the key` for the key of an object.
fn field_name(path: &[String], is_value: bool) -> String {
    if path.len() == 1 && is_value {
        return format!("the {}", path[0]);
    }
    let mut dotted = String::new();
    for part in path {
        if part.parse::<usize>().is_ok() {
            dotted.push('[');
            dotted.push_str(part);
            dotted.push(']');
            continue;
        }
        if !dotted.is_empty() {
            dotted.push('.');
        }
        dotted.push_str(part);
    }
    if is_value {
        format!("the field {dotted}")
    } else {
        format!("the key {dotted}")
    }
}

/// The names of the `${name}` placeholders in `text`, as the fill reads
/// them: `$${name}` is not a placeholder.
fn placeholders(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '$' {
            continue;
        }
        if chars.peek() == Some(&'$') {
            chars.next();
            if chars.peek() == Some(&'{') {
                for inner in chars.by_ref() {
                    if inner == '}' {
                        break;
                    }
                }
            }
            continue;
        }
        if chars.peek() != Some(&'{') {
            continue;
        }
        chars.next();
        let mut name = String::new();
        for inner in chars.by_ref() {
            if inner == '}' {
                break;
            }
            name.push(inner);
        }
        names.push(name);
    }
    names
}

#[cfg(all(test, unix))]
mod tests;
