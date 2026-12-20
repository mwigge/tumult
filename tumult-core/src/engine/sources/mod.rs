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
    HostRead, Seat, SourceRule, ToolPolicy, HOW_TO_ALLOW_ENV, HOW_TO_ALLOW_SECRET_FOLDER,
};
use crate::types::{
    Activity, ConfigValue, Control, Experiment, Guard, Hypothesis, Provider, SecretValue,
};

use super::config::{resolve_config, resolve_secrets, without_last_line_ending};
use super::EngineError;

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
    /// The experiment as the run fills it can not be read, so where a
    /// value of the host would go is not known.
    Unchecked,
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
            Self::Unchecked => f.write_str(
                "the experiment can not be checked for where a value of the server would go, so \
                 none is read",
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
            RefusedSource::Field { .. } | RefusedSource::Unchecked => None,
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

/// Read the values of the host that `experiment` names, as the seat of
/// `policy` may: the CLI reads the environment and the files of the user
/// who runs it; a service reads only what the operator lists in `policy`.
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
    policy: &ToolPolicy,
) -> Result<Sources, SourcesError> {
    if policy.seat() == Seat::Cli {
        return read_as_user(experiment);
    }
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

/// Each placeholder of a value of the host that the fill of a run puts in
/// a field of `experiment` that is not the value of a step argument or of
/// a step env entry. The check fills the experiment by the code and on the
/// text a run fills it, with a mark in place of each value of the host,
/// and looks where the marks are. A placeholder that a template value of
/// `vars` fills holds no value of the host.
fn misplaced<S: std::hash::BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Vec<RefusedSource> {
    let (mut filled, placeholders) = match crate::engine::template::fill_marked(experiment, vars) {
        Ok(marked) => marked,
        Err(error) => return refused_fill(&error).into_iter().collect(),
    };
    each_provider(&mut filled, &mut without_marks_in_values);
    let Ok(tree) = serde_json::to_value(&filled) else {
        return vec![RefusedSource::Unchecked];
    };
    let mut refused = Vec::new();
    walk(&tree, &mut Vec::new(), &mut |path, text, is_value| {
        let marks = marks_in(text);
        if marks.is_empty() {
            return;
        }
        let field = unmarked(&field_name(path, is_value), &placeholders);
        for at in marks {
            let placeholder = placeholders.get(at).cloned().unwrap_or_default();
            let found = RefusedSource::Field {
                field: field.clone(),
                placeholder,
            };
            if !refused.contains(&found) {
                refused.push(found);
            }
        }
    });
    refused
}

/// The refusal for a check whose fill stopped with `error`: none when a
/// placeholder has no value, as the fill of the run then stops on the same
/// placeholder before any value goes anywhere; else the experiment can not
/// be checked, and so is refused.
fn refused_fill(error: &EngineError) -> Option<RefusedSource> {
    match error {
        EngineError::UndefinedVars { .. } => None,
        _ => Some(RefusedSource::Unchecked),
    }
}

/// The number of each mark of a value of the host in `text`, in order.
fn marks_in(text: &str) -> Vec<usize> {
    use crate::engine::template::{HOST_MARK_END, HOST_MARK_START};
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(HOST_MARK_START) {
        rest = &rest[start + HOST_MARK_START.len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if rest[digits.len()..].starts_with(HOST_MARK_END) {
            if let Ok(at) = digits.parse() {
                found.push(at);
            }
        }
    }
    found
}

/// `text` with each mark of a value of the host written as its
/// placeholder.
fn unmarked(text: &str, placeholders: &[String]) -> String {
    use crate::engine::template::{HOST_MARK_END, HOST_MARK_START};
    let mut text = text.to_string();
    for (at, placeholder) in placeholders.iter().enumerate() {
        text = text.replace(
            &format!("{HOST_MARK_START}{at}{HOST_MARK_END}"),
            placeholder,
        );
    }
    text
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

/// Call `visit` with the provider of each step of `experiment`: the
/// controls, the probes of the hypothesis, the probes of the guards, the
/// method and the rollbacks. Each struct is taken apart field by field, so
/// a new field of one of them does not compile until it is placed here.
fn each_provider(experiment: &mut Experiment, visit: &mut dyn FnMut(&mut Provider)) {
    let Experiment {
        version: _,
        title: _,
        description: _,
        tags: _,
        kind: _,
        target: _,
        nfr: _,
        rto_target_s: _,
        rpo_target_s: _,
        recovery: _,
        configuration: _,
        secrets: _,
        controls,
        steady_state_hypothesis,
        guards,
        blast_radius: _,
        max_concurrent_faults: _,
        method,
        rollbacks,
        estimate: _,
        baseline: _,
        load: _,
        regulatory: _,
    } = experiment;
    for Control { name: _, provider } in controls {
        visit(provider);
    }
    if let Some(Hypothesis { title: _, probes }) = steady_state_hypothesis {
        for probe in probes {
            visit(own_provider(probe));
        }
    }
    for Guard {
        name: _,
        probe,
        min_breaches: _,
    } in guards
    {
        visit(own_provider(probe));
    }
    for step in method.iter_mut().chain(rollbacks.iter_mut()) {
        visit(own_provider(step));
    }
}

/// The provider of `step`. Its tolerance and label selector hold no value
/// of a step.
fn own_provider(step: &mut Activity) -> &mut Provider {
    let Activity {
        name: _,
        activity_type: _,
        provider,
        tolerance: _,
        pause_before_s: _,
        pause_after_s: _,
        background: _,
        label_selector: _,
    } = step;
    provider
}

/// Take each mark out of the values of the arguments and of the env of
/// `provider`, which a value of the host may fill. The plugin, the
/// function, the path and every name or key keep theirs.
fn without_marks_in_values(provider: &mut Provider) {
    match provider {
        Provider::Native {
            plugin: _,
            function: _,
            arguments,
        }
        | Provider::Script {
            plugin: _,
            function: _,
            arguments,
            timeout_s: _,
        } => arguments.values_mut().for_each(without_marks_in_json),
        Provider::Process {
            path: _,
            arguments,
            env,
            timeout_s: _,
        } => {
            arguments.iter_mut().for_each(without_marks);
            env.values_mut().for_each(without_marks);
        }
    }
}

/// Take each mark out of each text of `value` that is a value: the keys of
/// an object keep theirs.
fn without_marks_in_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => without_marks(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(without_marks_in_json),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(without_marks_in_json),
        _ => {}
    }
}

/// Take each mark of a value of the host out of `text`.
fn without_marks(text: &mut String) {
    use crate::engine::template::{HOST_MARK_END, HOST_MARK_START};
    while let Some(start) = text.find(HOST_MARK_START) {
        let after = start + HOST_MARK_START.len();
        let Some(end) = text[after..].find(HOST_MARK_END) else {
            return;
        };
        text.replace_range(start..after + end + HOST_MARK_END.len(), "");
    }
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

#[cfg(all(test, unix))]
mod tests;

#[cfg(all(test, unix))]
mod fill_tests;
