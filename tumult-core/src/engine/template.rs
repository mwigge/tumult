//! Experiment parsing and template variable substitution.

use std::collections::HashMap;

use crate::types::{Experiment, Provider};

use super::parse_words::plain_words;
use super::validation::validate_experiment;
use super::EngineError;

/// Parse an experiment from a TOON string.
///
/// # Errors
///
/// Returns [`EngineError::ParseError`] if the TOON string is malformed or cannot be decoded,
/// if one object holds a key twice, or if Tumult 3.1.1 read a value of it otherwise
/// (see [`crate::toon::read_plan`]).
pub fn parse_experiment(toon: &str) -> Result<Experiment, EngineError> {
    let experiment: Experiment = crate::toon::read_plan(toon)
        .map_err(|error| EngineError::ParseError(in_words(toon, error)))?;
    if let Some(odd) = first_odd_name(&experiment) {
        return Err(EngineError::ParseError(format!(
            "the {} {} on line {} is not a name that Tumult takes. A name starts with a letter \
             or `_` and holds only letters, digits, `_` and `-`",
            odd.what,
            serde_json::to_string(odd.name).unwrap_or_default(),
            line_of(toon, odd.name)
        )));
    }
    Ok(experiment)
}

/// The experiment `toon` for what is left to do of a run of it that was cut
/// off. An experiment that [`parse_experiment`] refuses, because Tumult 3.1.1
/// read it otherwise, is read as that version ran it: the rollback has to undo
/// what the method did, and a refusal would leave the fault in place.
/// `has_vars` is whether the run was given values for its placeholders.
///
/// # Errors
///
/// Returns the error of [`parse_experiment`] when 3.1.1 could not read `toon`
/// either.
pub fn parse_for_recovery(toon: &str, has_vars: bool) -> Result<Experiment, EngineError> {
    parse_experiment(toon).or_else(|refused| {
        crate::toon::read_as_it_ran(toon, |plan| is_filled(plan, has_vars)).map_err(|_| refused)
    })
}

/// Whether a run of `experiment` fills in values: those it was given
/// (`has_vars`), or those of its configuration or its secrets.
#[must_use]
pub fn is_filled(experiment: &Experiment, has_vars: bool) -> bool {
    has_vars || !experiment.configuration.is_empty() || !experiment.secrets.is_empty()
}

/// Why the experiment `toon` is not read, for the person who wrote it.
fn in_words(toon: &str, error: crate::toon::Error) -> String {
    match error {
        crate::toon::Error::Library(said) => plain_words(toon, &said),
        crate::toon::Error::Refused(said) => said,
    }
}

/// Whether `name` is plain: a letter or `_`, then letters, digits, `_`
/// and `-`, all ASCII. A placeholder reads a name the same way in every
/// written form of the experiment only when the name is plain.
#[must_use]
pub fn is_a_plain_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Whether `name` is plain names joined by dots, as a `--var` names a
/// placeholder such as `config.zone`.
#[must_use]
pub fn is_a_var_name(name: &str) -> bool {
    name.split('.').all(is_a_plain_name)
}

/// A name of a configuration value, a secret group or a secret that is not
/// plain.
pub(crate) struct OddName<'a> {
    pub(crate) what: &'static str,
    pub(crate) name: &'a str,
}

/// The first name of a configuration value, a secret group or a secret in
/// `experiment` that is not plain.
pub(crate) fn first_odd_name(experiment: &Experiment) -> Option<OddName<'_>> {
    let config = experiment
        .configuration
        .keys()
        .map(|name| ("configuration value", name));
    let secrets = experiment.secrets.iter().flat_map(|(group, entries)| {
        std::iter::once(("secret group", group)).chain(entries.keys().map(|key| ("secret", key)))
    });
    config
        .chain(secrets)
        .find(|(_, name)| !is_a_plain_name(name))
        .map(|(what, name)| OddName { what, name })
}

/// The number of the first line of `toon` that holds `name` as written, or
/// as a quoted key; else of the line that opens the configuration or the
/// secrets; else 1.
fn line_of(toon: &str, name: &str) -> usize {
    let quoted = format!("{}:", serde_json::to_string(name).unwrap_or_default());
    let bare = format!("{name}:");
    toon.lines()
        .position(|line| line.contains(&quoted) || (!name.is_empty() && line.contains(&bare)))
        .or_else(|| {
            toon.lines().position(|line| {
                let line = line.trim_start();
                line.starts_with("configuration:") || line.starts_with("secrets:")
            })
        })
        .map_or(1, |at| at + 1)
}

/// Apply template variable substitution to an experiment.
///
/// Replaces all `${key}` occurrences in every string field of the experiment
/// with the corresponding value from `vars`.  The substitution is performed
/// on the serialized TOON representation so that all nested string values are
/// covered without visiting individual fields.
///
/// A `$${key}` sequence is an escape hatch: it renders as a literal `${key}`
/// with no substitution, so shell-style text (e.g. `${HOME}` inside a
/// `sh -c` argument) survives templating untouched.
///
/// # Errors
///
/// Returns [`EngineError::UndefinedVars`] naming every `${key}` placeholder
/// (deduplicated, in order of first appearance) that is not present in `vars`.
/// Returns [`EngineError::ParseError`] if the substituted document cannot be
/// decoded back into an `Experiment`.
pub fn apply_vars<S: ::std::hash::BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Result<Experiment, EngineError> {
    apply_template_vars(experiment, vars, &HashMap::new(), &HashMap::new())
}

/// Like [`apply_vars`], additionally resolving namespaced placeholders from
/// the experiment's resolved `configuration:` and `secrets:` sections:
///
/// * `${config.<name>}` resolves from `config` (the resolved configuration
///   values keyed by configuration name),
/// * `${secrets.<group>.<key>}` resolves from `secrets`, flattened as
///   `"group.key" -> value` (see
///   [`crate::engine::flatten_secrets`]).
///
/// `vars` (`--var` entries) take precedence: a `vars` key that exactly
/// matches the placeholder name (e.g. `config.env`) wins over the resolved
/// configuration or secret value.
///
/// # Errors
///
/// Same as [`apply_vars`].
pub fn apply_template_vars<S, S1, S2>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    config: &HashMap<String, String, S1>,
    secrets: &HashMap<String, String, S2>,
) -> Result<Experiment, EngineError>
where
    S: ::std::hash::BuildHasher,
    S1: ::std::hash::BuildHasher,
    S2: ::std::hash::BuildHasher,
{
    let mut filled = fill_text(experiment, vars, config, secrets)?;
    keep_native_names(experiment, &mut filled)?;
    mark_server_values(experiment, &mut filled, vars, config, secrets);
    Ok(filled)
}

/// Fill `experiment`: write it out as TOON, fill each placeholder of that
/// text, and read it back. The fill of a run and the check of where a
/// value of the host may go both fill this way, with one scanner on one
/// text, so the two read every placeholder alike.
fn fill_text<S, S1, S2>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    config: &HashMap<String, String, S1>,
    secrets: &HashMap<String, String, S2>,
) -> Result<Experiment, EngineError>
where
    S: ::std::hash::BuildHasher,
    S1: ::std::hash::BuildHasher,
    S2: ::std::hash::BuildHasher,
{
    if let Some(odd) = vars.keys().find(|name| !is_a_var_name(name)) {
        return Err(EngineError::ParseError(format!(
            "the var {} is not a plain name: plain names joined by dots, each a letter or `_` \
             then letters, digits, `_` and `-`",
            serde_json::to_string(odd).unwrap_or_default()
        )));
    }
    if let Some(odd) = first_odd_name(experiment) {
        return Err(EngineError::ParseError(format!(
            "the {} {} is not a plain name",
            odd.what,
            serde_json::to_string(odd.name).unwrap_or_default()
        )));
    }
    let toon =
        crate::toon::write(experiment).map_err(|e| EngineError::ParseError(e.to_string()))?;
    let substituted = substitute_vars(&toon, vars, config, secrets)?;
    // A value could come back in the error of the decoder: its words are
    // fixed, and the reason is kept for the CLI and the log.
    crate::toon::read_filled(&substituted)
        .map_err(|e| EngineError::filled_in(EngineError::ParseError(e.to_string())))
}

/// Keep each native step of `filled` that has a placeholder in its
/// function or in the name of an argument as `written` has it, found by
/// its place: a name is structure, so the judge refuses the step on the
/// written name, and no filled value stays in it.
///
/// # Errors
///
/// Returns an error when the steps of the two do not line up: no step
/// could then be told from another.
fn keep_native_names(written: &Experiment, filled: &mut Experiment) -> Result<(), EngineError> {
    let written_steps = crate::tool_policy::Place::providers_of(written);
    let filled_steps = providers_mut(filled);
    if written_steps.len() != filled_steps.len() {
        return Err(EngineError::filled_in(EngineError::ParseError(
            "the filled experiment does not line up with the written one".into(),
        )));
    }
    for ((_, step), provider) in written_steps.into_iter().zip(filled_steps) {
        let Provider::Native {
            function,
            arguments,
            ..
        } = step
        else {
            continue;
        };
        let placeholder = |text: &str| text.contains("${");
        if placeholder(function) || arguments.keys().any(|key| placeholder(key)) {
            provider.clone_from(step);
        }
    }
    Ok(())
}

/// The text that stands for a server value in [`mark_server_values`].
const SERVER_VALUE_MARK: &str = "@@tumult-server-value@@";

/// Set [`CARRIES_SERVER_VALUE`] on each HTTP step and each `noop` step of
/// `filled` whose step, as `written`, takes a value from a secret or from a
/// configuration value that is not inline (of type env): the fill runs
/// again on the written experiment, by the same code on the same text as
/// the run, with a mark for each such value, and the step carries one when
/// its filled form then holds a mark. A value the experiment writes for the
/// argument is removed first. When the steps of the two do not line up, or
/// the experiment can not be filled again, each such step carries one.
///
/// [`CARRIES_SERVER_VALUE`]: crate::tool_policy::CARRIES_SERVER_VALUE
fn mark_server_values<S, S1, S2>(
    written: &Experiment,
    filled: &mut Experiment,
    vars: &HashMap<String, String, S>,
    config: &HashMap<String, String, S1>,
    secrets: &HashMap<String, String, S2>,
) where
    S: ::std::hash::BuildHasher,
    S1: ::std::hash::BuildHasher,
    S2: ::std::hash::BuildHasher,
{
    use crate::tool_policy::{CARRIES_SERVER_VALUE, HTTP_PLUGIN};
    use crate::types::ConfigValue;

    let marked_config: HashMap<String, String> = config
        .iter()
        .map(|(key, value)| {
            let inline = matches!(
                written.configuration.get(key),
                Some(ConfigValue::Inline { .. })
            );
            let value = if inline {
                value.clone()
            } else {
                SERVER_VALUE_MARK.to_string()
            };
            (key.clone(), value)
        })
        .collect();
    let marked_secrets: HashMap<String, String> = secrets
        .keys()
        .map(|key| (key.clone(), SERVER_VALUE_MARK.to_string()))
        .collect();
    let mut marked = fill_text(written, vars, &marked_config, &marked_secrets).ok();
    let marked_steps: Vec<bool> = marked
        .as_mut()
        .map(|marked| {
            providers_mut(marked)
                .into_iter()
                .map(|step| holds_a_mark(step))
                .collect()
        })
        .unwrap_or_default();
    let filled_steps = providers_mut(filled);
    let lined_up = marked_steps.len() == filled_steps.len();
    for (at, provider) in filled_steps.into_iter().enumerate() {
        let Provider::Native {
            plugin,
            function,
            arguments,
        } = provider
        else {
            continue;
        };
        // An HTTP step, and a noop step whose text a placeholder may fill.
        let noop = plugin == "tumult-hold" && function == "noop";
        if plugin != HTTP_PLUGIN && !noop {
            continue;
        }
        arguments.remove(CARRIES_SERVER_VALUE);
        let carries = !lined_up || marked_steps.get(at).is_none_or(|holds| *holds);
        if carries {
            arguments.insert(
                CARRIES_SERVER_VALUE.to_string(),
                serde_json::Value::Bool(true),
            );
        }
    }
}

/// Whether `step`, filled with the marked values, holds a mark. A step
/// that can not be written out holds one.
fn holds_a_mark(step: &Provider) -> bool {
    serde_json::to_string(step).map_or(true, |text| text.contains(SERVER_VALUE_MARK))
}

/// Every provider of `experiment`, in the order of
/// [`crate::tool_policy::Place::providers_of`].
fn providers_mut(experiment: &mut Experiment) -> Vec<&mut Provider> {
    let probes = experiment
        .steady_state_hypothesis
        .iter_mut()
        .flat_map(|hypothesis| &mut hypothesis.probes);
    experiment
        .method
        .iter_mut()
        .chain(experiment.rollbacks.iter_mut())
        .chain(probes)
        .map(|step| &mut step.provider)
        .chain(
            experiment
                .guards
                .iter_mut()
                .map(|guard| &mut guard.probe.provider),
        )
        .chain(
            experiment
                .controls
                .iter_mut()
                .map(|control| &mut control.provider),
        )
        .collect()
}

/// The start of the text that stands for a value of the host in
/// [`fill_marked`]; the number of the placeholder and [`HOST_MARK_END`]
/// follow it.
pub(crate) const HOST_MARK_START: &str = "@@tumult-host-value-";
/// The end of the text that stands for a value of the host.
pub(crate) const HOST_MARK_END: &str = "@@";

/// `experiment` filled as a run fills it, by the same code on the same
/// text, with a mark in place of each value of the host: a configuration
/// value of type env and every secret. A placeholder that `vars` fills
/// takes the value of `vars`, as in a run. Also returns the placeholder of
/// each mark, by the number in the mark.
///
/// # Errors
///
/// As [`apply_template_vars`].
pub(crate) fn fill_marked<S: ::std::hash::BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Result<(Experiment, Vec<String>), EngineError> {
    use crate::types::ConfigValue;
    let mut placeholders = Vec::new();
    let mut mark = |placeholder: String| {
        let mark = format!("{HOST_MARK_START}{}{HOST_MARK_END}", placeholders.len());
        placeholders.push(placeholder);
        mark
    };
    let config: HashMap<String, String> = experiment
        .configuration
        .iter()
        .map(|(key, value)| {
            let value = match value {
                ConfigValue::Inline { value } => value.clone(),
                ConfigValue::Env { .. } => mark(format!("${{config.{key}}}")),
            };
            (key.clone(), value)
        })
        .collect();
    let secrets: HashMap<String, String> = experiment
        .secrets
        .iter()
        .flat_map(|(group, entries)| entries.keys().map(move |key| format!("{group}.{key}")))
        .map(|flat| {
            let value = mark(format!("${{secrets.{flat}}}"));
            (flat, value)
        })
        .collect();
    let mut filled = fill_text(experiment, vars, &config, &secrets)?;
    keep_native_names(experiment, &mut filled)?;
    Ok((filled, placeholders))
}

/// Fill in `experiment` as a run does: with [`apply_template_vars`] when
/// there is a source of values, and not at all when `vars`, `config` and
/// `secrets` are all empty. Without a source, a placeholder in a `process`
/// step goes to the program as written, where a shell can expand it.
///
/// # Errors
///
/// Same as [`apply_template_vars`].
pub fn fill_in<S, S1, S2>(
    experiment: Experiment,
    vars: &HashMap<String, String, S>,
    config: &HashMap<String, String, S1>,
    secrets: &HashMap<String, String, S2>,
) -> Result<Experiment, EngineError>
where
    S: ::std::hash::BuildHasher,
    S1: ::std::hash::BuildHasher,
    S2: ::std::hash::BuildHasher,
{
    if vars.is_empty() && config.is_empty() && secrets.is_empty() {
        return Ok(experiment);
    }
    apply_template_vars(&experiment, vars, config, secrets)
}

/// Check the filled `experiment` as [`validate_experiment`] does. Its
/// values were filled in, so an error can hold one of them: the words of
/// the error are fixed, see [`EngineError::FilledIn`].
///
/// # Errors
///
/// [`EngineError::FilledIn`] with the error of the checks.
pub fn validate_filled(experiment: &Experiment) -> Result<(), EngineError> {
    validate_experiment(experiment).map_err(EngineError::filled_in)
}

/// Substitute `${key}` placeholders in `text` using `vars` plus the
/// namespaced `config`/`secrets` maps. `$${key}` renders as a literal
/// `${key}`.
///
/// # Errors
///
/// Returns [`EngineError::UndefinedVars`] listing every placeholder whose key
/// is present in none of the maps.
fn substitute_vars<S, S1, S2>(
    text: &str,
    vars: &HashMap<String, String, S>,
    config: &HashMap<String, String, S1>,
    secrets: &HashMap<String, String, S2>,
) -> Result<String, EngineError>
where
    S: ::std::hash::BuildHasher,
    S1: ::std::hash::BuildHasher,
    S2: ::std::hash::BuildHasher,
{
    let mut result = String::with_capacity(text.len());
    let mut missing: Vec<String> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '$' {
            result.push(ch);
            continue;
        }
        if chars.peek() == Some(&'$') {
            // Consume the second '$'. `$${name}` is the escape hatch: copy
            // `${name}` through verbatim, with no substitution and no
            // missing-variable error.
            chars.next();
            if chars.peek() == Some(&'{') {
                result.push_str("${");
                chars.next();
                for inner in chars.by_ref() {
                    result.push(inner);
                    if inner == '}' {
                        break;
                    }
                }
            } else {
                result.push_str("$$");
            }
            continue;
        }
        if chars.peek() == Some(&'{') {
            // Consume '{'
            chars.next();
            let mut name = String::new();
            for inner in chars.by_ref() {
                if inner == '}' {
                    break;
                }
                name.push(inner);
            }
            match lookup_var(&name, vars, config, secrets) {
                Some(value) => {
                    // Escape the value for TOON string context (quotes,
                    // backslashes, newlines) so it can't break parsing or
                    // inject structure into the surrounding document.
                    result.push_str(&crate::toon::escape(value));
                }
                None => {
                    if !missing.contains(&name) {
                        missing.push(name);
                    }
                }
            }
        } else {
            result.push(ch);
        }
    }
    if missing.is_empty() {
        Ok(result)
    } else {
        let names = missing
            .iter()
            .map(|n| format!("${{{n}}}"))
            .collect::<Vec<_>>()
            .join(", ");
        Err(EngineError::UndefinedVars { names })
    }
}

/// Refuse a `${...}` placeholder that nothing fills, before a run takes it
/// to a step as it stands. `vars` are the `--var` values of the run.
///
/// The sources are those of the run: `vars`, and the entries the file
/// declares under `configuration` and `secrets`. Their values are not read:
/// the run reads them when it starts, so a variable or a file that is
/// missing now is no reason to refuse the file.
///
/// With a source, the run fills every placeholder and stops on one it
/// cannot fill, so each one needs a value. With none, the run fills nothing
/// and leaves the text as written. A placeholder in the arguments of a
/// process step then goes to the program, where a shell can expand it, so
/// only a placeholder anywhere else is refused.
///
/// # Errors
///
/// Returns [`EngineError::PlaceholderUndefined`] naming every placeholder
/// that nothing fills (deduplicated, in order of first appearance).
/// Returns [`EngineError::ParseError`] if the experiment cannot be encoded.
pub fn validate_placeholders<S: ::std::hash::BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Result<(), EngineError> {
    let config: HashMap<String, String> = experiment
        .configuration
        .keys()
        .map(|key| (key.clone(), String::new()))
        .collect();
    let secrets: HashMap<String, String> = experiment
        .secrets
        .iter()
        .flat_map(|(group, entries)| {
            entries
                .keys()
                .map(move |key| (format!("{group}.{key}"), String::new()))
        })
        .collect();
    let fills = !(vars.is_empty() && config.is_empty() && secrets.is_empty());
    let encoded = if fills {
        crate::toon::write(experiment)
    } else {
        crate::toon::write(&without_process_arguments(experiment))
    };
    let toon = encoded.map_err(|e| EngineError::ParseError(e.to_string()))?;
    substitute_vars(&toon, vars, &config, &secrets)
        .map(drop)
        .map_err(|e| match e {
            EngineError::UndefinedVars { names } => EngineError::PlaceholderUndefined { names },
            other => other,
        })
}

/// `experiment` without the arguments of its process steps, which go to
/// the program as written when the run fills nothing.
fn without_process_arguments(experiment: &Experiment) -> Experiment {
    let mut copy = experiment.clone();
    let probes = copy
        .steady_state_hypothesis
        .iter_mut()
        .flat_map(|hypothesis| hypothesis.probes.iter_mut());
    let steps = copy
        .method
        .iter_mut()
        .chain(copy.rollbacks.iter_mut())
        .chain(probes)
        .map(|step| &mut step.provider);
    let guards = copy
        .guards
        .iter_mut()
        .map(|guard| &mut guard.probe.provider);
    let controls = copy
        .controls
        .iter_mut()
        .map(|control| &mut control.provider);
    for provider in steps.chain(guards).chain(controls) {
        if let Provider::Process { arguments, .. } = provider {
            arguments.clear();
        }
    }
    copy
}

/// Resolve a placeholder name: bare names come from `vars` (`--var`);
/// `config.<name>` and `secrets.<group>.<key>` come from the namespaced maps.
/// `vars` wins even for namespaced names, so a `--var` can override a
/// resolved configuration or secret value.
fn lookup_var<'a, S, S1, S2>(
    name: &str,
    vars: &'a HashMap<String, String, S>,
    config: &'a HashMap<String, String, S1>,
    secrets: &'a HashMap<String, String, S2>,
) -> Option<&'a String>
where
    S: ::std::hash::BuildHasher,
    S1: ::std::hash::BuildHasher,
    S2: ::std::hash::BuildHasher,
{
    if let Some(value) = vars.get(name) {
        return Some(value);
    }
    if let Some(key) = name.strip_prefix("config.") {
        return config.get(key);
    }
    if let Some(key) = name.strip_prefix("secrets.") {
        return secrets.get(key);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;
    use std::collections::HashMap;

    // ── parse_experiment ───────────────────────────────────────

    #[test]
    fn parse_invalid_toon_returns_error() {
        let result = parse_experiment("not valid toon {{{");
        assert!(result.is_err());
    }

    // ── apply_vars ────────────────────────────────────────────

    fn template_experiment(title: &str) -> Experiment {
        Experiment {
            version: "v1".into(),
            title: title.into(),
            method: vec![Activity {
                name: "action".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn apply_vars_substitutes_title() {
        let exp = template_experiment("Deploy ${env} canary");
        let vars = HashMap::from([("env".into(), "production".into())]);
        let result = apply_vars(&exp, &vars).unwrap();
        assert_eq!(result.title, "Deploy production canary");
    }

    #[test]
    fn apply_vars_substitutes_activity_name() {
        let exp = Experiment {
            version: "v1".into(),
            title: "test".into(),
            method: vec![Activity {
                name: "kill-pod-${namespace}".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let vars = HashMap::from([("namespace".into(), "payments".into())]);
        let result = apply_vars(&exp, &vars).unwrap();
        assert_eq!(result.method[0].name, "kill-pod-payments");
    }

    #[test]
    fn apply_vars_multiple_substitutions() {
        let exp = template_experiment("${cluster} ${env} experiment");
        let vars = HashMap::from([
            ("cluster".into(), "eu-west-1".into()),
            ("env".into(), "staging".into()),
        ]);
        let result = apply_vars(&exp, &vars).unwrap();
        assert_eq!(result.title, "eu-west-1 staging experiment");
    }

    #[test]
    fn apply_vars_empty_vars_passes_through() {
        let exp = template_experiment("no variables here");
        let result = apply_vars(&exp, &HashMap::new()).unwrap();
        assert_eq!(result.title, "no variables here");
    }

    #[test]
    fn apply_vars_undefined_var_returns_error() {
        let exp = template_experiment("${undefined_key} title");
        let err = apply_vars(&exp, &HashMap::new()).unwrap_err();
        assert!(
            err.to_string().contains("undefined_key"),
            "error should name the undefined variable; got: {err}"
        );
    }

    #[test]
    fn apply_vars_repeated_same_var() {
        let exp = template_experiment("${env}-${env}");
        let vars = HashMap::from([("env".into(), "prod".into())]);
        let result = apply_vars(&exp, &vars).unwrap();
        assert_eq!(result.title, "prod-prod");
    }

    #[test]
    fn apply_vars_escapes_quotes_and_newlines() {
        let exp = template_experiment("Deploy ${env} canary");
        let vars = HashMap::from([("env".into(), "prod\"; injected: true\nmore".into())]);
        let result = apply_vars(&exp, &vars).unwrap();
        assert_eq!(result.title, "Deploy prod\"; injected: true\nmore canary");
        // Only the title was substituted; no extra fields were injected.
        assert!(result.description.is_none());
        assert_eq!(result.method.len(), 1);
    }

    // ── escape hatch ($${...}) ────────────────────────────────

    #[test]
    fn escaped_placeholder_renders_literal() {
        let exp = template_experiment("home is $${HOME}");
        let result = apply_vars(&exp, &HashMap::new()).unwrap();
        assert_eq!(result.title, "home is ${HOME}");
    }

    #[test]
    fn escaped_placeholder_needs_no_variable_even_when_vars_present() {
        let exp = template_experiment("run $${HOME} on ${env}");
        let vars = HashMap::from([("env".into(), "prod".into())]);
        let result = apply_vars(&exp, &vars).unwrap();
        assert_eq!(result.title, "run ${HOME} on prod");
    }

    #[test]
    fn double_dollar_without_brace_passes_through() {
        let exp = template_experiment("costs $$5 today");
        let result = apply_vars(&exp, &HashMap::new()).unwrap();
        assert_eq!(result.title, "costs $$5 today");
    }

    // ── missing-variable aggregation ──────────────────────────

    #[test]
    fn missing_vars_error_lists_all_missing_names() {
        let mut exp = template_experiment("${alpha} and ${beta}");
        exp.method[0].name = "step-${gamma}".into();
        let err = apply_vars(&exp, &HashMap::new()).unwrap_err();
        let msg = err.to_string();
        for name in ["${alpha}", "${beta}", "${gamma}"] {
            assert!(msg.contains(name), "error should name {name}; got: {msg}");
        }
    }

    #[test]
    fn missing_vars_error_deduplicates_repeated_names() {
        let exp = template_experiment("${env}-${env}");
        let err = apply_vars(&exp, &HashMap::new()).unwrap_err();
        let msg = err.to_string();
        assert_eq!(msg.matches("${env}").count(), 1, "got: {msg}");
    }

    // ── config/secrets namespaces ─────────────────────────────

    #[test]
    fn template_vars_resolve_config_and_secrets_namespaces() {
        let exp = template_experiment("db=${config.db_host} pw=${secrets.db.password}");
        let config = HashMap::from([("db_host".into(), "db.internal".into())]);
        let secrets = HashMap::from([("db.password".into(), "s3cret".into())]);
        let result = apply_template_vars(&exp, &HashMap::new(), &config, &secrets).unwrap();
        assert_eq!(result.title, "db=db.internal pw=s3cret");
    }

    #[test]
    fn vars_take_precedence_over_config_and_secrets() {
        let exp = template_experiment("${config.env} ${secrets.db.password} ${plain}");
        let vars = HashMap::from([
            ("config.env".into(), "override".into()),
            ("plain".into(), "value".into()),
        ]);
        let config = HashMap::from([("env".into(), "resolved".into())]);
        let secrets = HashMap::from([("db.password".into(), "s3cret".into())]);
        let result = apply_template_vars(&exp, &vars, &config, &secrets).unwrap();
        assert_eq!(result.title, "override s3cret value");
    }

    // ── placeholders at validation ────────────────────────────

    /// An experiment whose one method step runs `provider`.
    fn with_provider(provider: Provider) -> Experiment {
        let mut exp = template_experiment("placeholders");
        exp.method[0].provider = provider;
        exp
    }

    /// A native step with the argument `name`, the way a node is named.
    fn native_with_name(name: &str) -> Experiment {
        with_provider(Provider::Native {
            plugin: "tumult-kubernetes".into(),
            function: "cordon_node".into(),
            arguments: HashMap::from([("name".into(), serde_json::json!(name))]),
        })
    }

    /// A process step that runs `command` in a shell.
    fn shell(command: &str) -> Experiment {
        with_provider(Provider::Process {
            path: "sh".into(),
            arguments: vec!["-c".into(), command.into()],
            env: HashMap::new(),
            timeout_s: None,
        })
    }

    fn no_vars() -> HashMap<String, String> {
        HashMap::new()
    }

    fn refused_names(exp: &Experiment, vars: &HashMap<String, String>) -> String {
        match validate_placeholders(exp, vars) {
            Err(EngineError::PlaceholderUndefined { names }) => names,
            other => panic!("expected PlaceholderUndefined, got {other:?}"),
        }
    }

    #[test]
    fn a_placeholder_that_nothing_fills_is_refused_and_named() {
        let exp = native_with_name("${zone_a_node}");
        assert_eq!(refused_names(&exp, &no_vars()), "${zone_a_node}");
        let err = validate_placeholders(&exp, &no_vars()).unwrap_err();
        assert!(err.to_string().contains("--var name=value"), "{err}");
    }

    #[test]
    fn a_placeholder_that_a_var_fills_passes() {
        let exp = native_with_name("${zone_a_node}");
        let vars = HashMap::from([("zone_a_node".into(), "node-1".into())]);
        let outcome = validate_placeholders(&exp, &vars);
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// A declared entry fills its placeholder: the run reads its value when
    /// it starts, so a variable or a file that is missing now is no reason
    /// to refuse the file. A name that is not declared fills nothing.
    #[test]
    fn a_declared_entry_fills_its_placeholder_even_when_its_value_is_missing_now() {
        let mut exp = native_with_name("${config.zone_a_node} ${secrets.kube.token}");
        exp.configuration.insert(
            "zone_a_node".into(),
            ConfigValue::Env {
                key: "TUMULT_TEST_ZONE_A_NODE_NEVER_SET".into(),
            },
        );
        exp.secrets.insert(
            "kube".into(),
            indexmap::IndexMap::from([(
                "token".into(),
                SecretValue::File {
                    path: "/nonexistent/kube-token".into(),
                },
            )]),
        );
        let outcome = validate_placeholders(&exp, &no_vars());
        assert!(outcome.is_ok(), "{outcome:?}");

        exp.method[0].name = "${config.zone_b_node} ${secrets.kube.ca}".into();
        assert_eq!(
            refused_names(&exp, &no_vars()),
            "${config.zone_b_node}, ${secrets.kube.ca}"
        );
    }

    /// With no `--var`, configuration or secrets the run fills nothing and
    /// leaves the text as written, so a shell can expand a placeholder in
    /// the arguments of a process step. With a source, the run fills every
    /// placeholder, and one it cannot fill stops the run.
    #[test]
    fn without_a_source_a_placeholder_in_the_arguments_of_a_process_step_is_left_to_the_shell() {
        let exp = shell("sleep \"${HOLD_S:-25}\"");
        let outcome = validate_placeholders(&exp, &no_vars());
        assert!(outcome.is_ok(), "{outcome:?}");

        let vars = HashMap::from([("zone".into(), "a".into())]);
        assert_eq!(refused_names(&exp, &vars), "${HOLD_S:-25}");

        let mut configured = exp.clone();
        configured
            .configuration
            .insert("zone".into(), ConfigValue::Inline { value: "a".into() });
        assert_eq!(refused_names(&configured, &no_vars()), "${HOLD_S:-25}");
    }

    #[test]
    fn an_escaped_placeholder_is_never_refused() {
        let mut exp = native_with_name("$${zone_a_node}");
        assert!(validate_placeholders(&exp, &no_vars()).is_ok());
        exp.configuration
            .insert("zone".into(), ConfigValue::Inline { value: "a".into() });
        assert!(validate_placeholders(&exp, &no_vars()).is_ok());
    }

    #[test]
    fn missing_config_placeholder_is_named_with_its_namespace() {
        let exp = template_experiment("${config.nope}");
        let err = apply_template_vars(&exp, &HashMap::new(), &HashMap::new(), &HashMap::new())
            .unwrap_err();
        assert!(
            err.to_string().contains("${config.nope}"),
            "error should keep the namespaced name; got: {err}"
        );
    }

    // ── fill_in ───────────────────────────────────────────────

    #[test]
    fn fill_in_with_no_values_keeps_a_placeholder_for_the_shell() {
        let none: HashMap<String, String> = HashMap::new();

        let kept = fill_in(template_experiment("Deploy ${env}"), &none, &none, &none).unwrap();

        assert_eq!(kept.title, "Deploy ${env}");
    }

    #[test]
    fn fill_in_with_values_from_any_one_source_fills_each_placeholder() {
        let none: HashMap<String, String> = HashMap::new();
        let env: HashMap<String, String> = HashMap::from([("env".into(), "prod".into())]);
        let region: HashMap<String, String> = HashMap::from([("region".into(), "eu".into())]);

        let by_var = fill_in(template_experiment("Deploy ${env}"), &env, &none, &none).unwrap();
        let by_config = fill_in(
            template_experiment("Deploy ${config.region}"),
            &none,
            &region,
            &none,
        )
        .unwrap();
        let by_secret = fill_in(
            template_experiment("Deploy ${env} ${secrets.region}"),
            &none,
            &none,
            &region,
        );

        assert_eq!(by_var.title, "Deploy prod");
        assert_eq!(by_config.title, "Deploy eu");
        assert!(by_secret.is_err(), "{by_secret:?}");
    }

    // ── a filled value in an error ────────────────────────────

    /// An experiment with one step; `field` is one of its lines, put in
    /// place of the line of the same name.
    fn one_step_with(line: &str) -> String {
        let lines = [
            "title: t",
            "version: v1",
            "method[1]:",
            "  - name: step",
            "    activity_type: action",
            "    pause_before_s: 1",
            "    provider:",
            "      type: native",
            "      plugin: tumult-http",
            "      function: get",
            "    tolerance:",
            "      type: regex",
            "      pattern: ok",
            "rollbacks[0]:",
        ];
        let key = line.trim_start().split(':').next().unwrap_or_default();
        lines
            .iter()
            .map(|written| {
                if written.trim_start().split(':').next() == Some(key) {
                    let indent = &written[..written.len() - written.trim_start().len()];
                    format!("{indent}{}", line.trim_start())
                } else {
                    (*written).to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    /// A value that comes from a secret or from the environment never
    /// comes back in an error: not of the parse, not of the fill, not of
    /// the checks of the filled experiment. A field of a fixed set
    /// (`activity_type`, a number) takes no placeholder at all; a text
    /// field whose value is then checked (`version`, a regex) is named
    /// by its placeholder.
    #[test]
    fn a_filled_value_comes_back_in_no_error() {
        const VALUE: &str = "([value-of-the-operator";
        let secrets = HashMap::from([("vault.token".to_string(), VALUE.to_string())]);
        let config = HashMap::from([("zone".to_string(), VALUE.to_string())]);
        let none: HashMap<String, String> = HashMap::new();
        for placeholder in ["${secrets.vault.token}", "${config.zone}"] {
            for line in [
                format!("    activity_type: \"{placeholder}\""),
                format!("    pause_before_s: \"{placeholder}\""),
                format!("version: \"{placeholder}\""),
                format!("      pattern: \"{placeholder}\""),
            ] {
                let error = parse_experiment(&one_step_with(&line))
                    .and_then(|written| apply_template_vars(&written, &none, &config, &secrets))
                    .and_then(|filled| validate_filled(&filled).map(|()| filled))
                    .expect_err(&line);

                let said = error.to_string();
                assert!(!said.contains(VALUE), "{line}: {said}");
                assert!(!format!("{error:?}").contains(VALUE), "{line}: {error:?}");
            }
        }
    }

    /// Every part of `value` of two characters or more that `said` holds
    /// and the caller did not write in `written`.
    fn parts_beyond(value: &str, said: &str, written: &str) -> Vec<String> {
        let chars: Vec<char> = value.chars().collect();
        let mut parts = Vec::new();
        for from in 0..chars.len() {
            for to in from + 2..=chars.len() {
                let part: String = chars[from..to].iter().collect();
                if said.contains(&part) && !written.contains(&part) {
                    parts.push(part);
                }
            }
        }
        parts
    }

    /// The text a caller gets when the filled `written` is not valid, with
    /// the configuration `config`.
    fn said_for(written: &str, config: &HashMap<String, String>) -> String {
        let none: HashMap<String, String> = HashMap::new();
        let experiment = parse_experiment(written).unwrap();
        apply_template_vars(&experiment, &none, config, &none)
            .and_then(|filled| validate_filled(&filled))
            .expect_err(written)
            .to_string()
    }

    /// A caller value that starts where a server value starts can not
    /// bring the rest of the server value back: the words are fixed.
    #[test]
    fn a_caller_value_that_overlaps_a_server_value_reads_no_part_of_it() {
        const SERVER: &str = "Q7J9VZK3W8";
        let prefix = "P".repeat(40);
        let mut config = HashMap::from([("tok".to_string(), SERVER.to_string())]);
        for letter in 'A'..='Z' {
            config.insert(format!("g{letter}"), format!("{prefix}{letter}"));
        }
        let written = one_step_with(&format!("version: \"{prefix}${{config.tok}}\""));

        let said = said_for(&written, &config);

        assert_eq!(
            parts_beyond(SERVER, &said, &written),
            Vec::<String>::new(),
            "{said}"
        );
        assert!(
            said.starts_with("the experiment, its values filled in, is not valid"),
            "{said}"
        );
    }

    /// A short server value the plan does not use does not change what the
    /// caller gets, byte for byte, also where the fixed words hold it.
    #[test]
    fn a_short_server_value_changes_nothing_the_caller_gets() {
        let written = one_step_with("      pattern: \"${config.pattern}\"");
        let with = |pin: &str| {
            let config = HashMap::from([
                ("pattern".to_string(), "([".to_string()),
                ("pin".to_string(), pin.to_string()),
            ]);
            said_for(&written, &config)
        };

        let unused = with("#~#~#~");

        for short in ["rt", "e", "1"] {
            assert_eq!(with(short), unused, "{short}");
        }
    }

    /// The CLI keeps the full text: its user owns the values.
    #[test]
    fn the_full_text_of_a_filled_experiment_is_kept_for_the_cli() {
        let config = HashMap::from([("pattern".to_string(), "([".to_string())]);
        let none: HashMap<String, String> = HashMap::new();
        let written =
            parse_experiment(&one_step_with("      pattern: \"${config.pattern}\"")).unwrap();
        let filled = apply_template_vars(&written, &none, &config, &none).unwrap();

        let error = validate_filled(&filled).unwrap_err();

        assert_eq!(
            error.with_values(),
            format!(
                "the experiment, its values filled in, is not valid: {}",
                validate_experiment(&filled).unwrap_err()
            )
        );
        assert!(!error.to_string().contains("(["), "{error}");
    }

    #[test]
    fn a_name_not_found_as_written_is_placed_on_the_line_of_its_list() {
        let config = "title: t\nconfiguration:\n  \"\\u0061 b\":\n";
        let secrets = "title: t\nmethod[0]:\n  secrets:\n";

        assert_eq!(line_of(config, "a b"), 2);
        assert_eq!(line_of(secrets, "a b"), 3);
        assert_eq!(line_of("title: t\n", "a b"), 1);
        assert_eq!(line_of("title: t\n\"a b\": x\n", "a b"), 2);
        assert_eq!(line_of("title: t\nx: 1\n\"\":\n", ""), 3);
    }

    // ── server values in an HTTP step ─────────────────────────

    /// An experiment with an HTTP step whose `arguments` are given, the
    /// config `tok` of type env, the inline config `site`, and the secret
    /// `api.key`.
    fn with_http_step(arguments: serde_json::Value) -> Experiment {
        use crate::types::{ConfigValue, SecretValue};
        let serde_json::Value::Object(arguments) = arguments else {
            panic!("arguments are an object");
        };
        let mut exp = with_provider(Provider::Native {
            plugin: crate::tool_policy::HTTP_PLUGIN.into(),
            function: "check".into(),
            arguments: arguments.into_iter().collect(),
        });
        exp.configuration = indexmap::IndexMap::from([
            (
                "tok".to_string(),
                ConfigValue::Env {
                    key: "TOK_VARIABLE".into(),
                },
            ),
            (
                "site".to_string(),
                ConfigValue::Inline {
                    value: "shop.test".into(),
                },
            ),
        ]);
        exp.secrets = indexmap::IndexMap::from([(
            "api".to_string(),
            indexmap::IndexMap::from([(
                "key".to_string(),
                SecretValue::Env {
                    key: "API_KEY_VARIABLE".into(),
                },
            )]),
        )]);
        exp
    }

    /// Whether the HTTP step of `exp`, filled with `vars` and the values of
    /// its configuration and secrets, carries a server value.
    fn carries(exp: &Experiment, vars: &[(&str, &str)]) -> bool {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        let config = HashMap::from([
            ("tok".to_string(), "server-token".to_string()),
            ("site".to_string(), "shop.test".to_string()),
        ]);
        let secrets = HashMap::from([("api.key".to_string(), "server-key".to_string())]);
        let filled = apply_template_vars(exp, &vars, &config, &secrets).unwrap();
        let Provider::Native { arguments, .. } = &filled.method[0].provider else {
            panic!("a native step");
        };
        crate::tool_policy::carries_server_value(arguments)
    }

    #[test]
    fn an_http_step_that_takes_a_secret_or_an_env_value_carries_a_server_value() {
        let secret_header = with_http_step(serde_json::json!({
            "url": "http://${config.site}/",
            "headers": {"authorization": "Bearer ${secrets.api.key}"},
        }));
        let env_in_url = with_http_step(serde_json::json!({
            "url": "http://shop.test/?t=${config.tok}",
        }));
        let env_in_body = with_http_step(serde_json::json!({
            "url": "http://shop.test/",
            "json": {"token": "${config.tok}"},
        }));
        assert!(carries(&secret_header, &[]));
        assert!(carries(&env_in_url, &[]));
        assert!(carries(&env_in_body, &[]));
    }

    #[test]
    fn an_http_step_with_inline_values_vars_or_escapes_carries_none() {
        let inline_and_var = with_http_step(serde_json::json!({
            "url": "http://${config.site}/${path}",
            "body": "$${secrets.api.key} stays as written",
        }));
        assert!(!carries(&inline_and_var, &[("path", "health")]));
        // A var of the caller wins over the server value of the same name.
        let overridden = with_http_step(serde_json::json!({
            "url": "http://shop.test/?t=${config.tok}",
        }));
        assert!(!carries(&overridden, &[("config.tok", "caller-token")]));
    }

    #[test]
    fn a_value_an_experiment_writes_for_the_mark_is_replaced_by_the_fill() {
        let written_true = with_http_step(serde_json::json!({
            "url": "http://shop.test/",
            "carries_server_value": true,
        }));
        let written_false = with_http_step(serde_json::json!({
            "url": "http://shop.test/${secrets.api.key}",
            "carries_server_value": false,
        }));
        assert!(!carries(&written_true, &[]));
        assert!(carries(&written_false, &[]));
    }

    #[test]
    fn a_noop_whose_text_takes_a_secret_carries_a_server_value() {
        let noop = |text: &str| {
            with_provider(Provider::Native {
                plugin: "tumult-hold".into(),
                function: "noop".into(),
                arguments: HashMap::from([("text".into(), serde_json::json!(text))]),
            })
        };
        let secrets = HashMap::from([("api.key".to_string(), "k".to_string())]);
        let marked = |exp: &Experiment| {
            let filled = apply_template_vars(exp, &no_vars(), &no_vars(), &secrets).unwrap();
            let Provider::Native { arguments, .. } = &filled.method[0].provider else {
                panic!("a native step");
            };
            arguments.contains_key(crate::tool_policy::CARRIES_SERVER_VALUE)
        };
        assert!(marked(&noop("key ${secrets.api.key}")));
        assert!(!marked(&noop("ready")));
    }

    #[test]
    fn another_native_step_gets_no_mark() {
        let secrets = HashMap::from([("api.key".to_string(), "k".to_string())]);
        for (plugin, function) in [
            ("tumult-net", "reachable"),
            ("tumult-hold", "sleep"),
            ("tumult-net", "noop"),
        ] {
            let exp = with_provider(Provider::Native {
                plugin: plugin.into(),
                function: function.into(),
                arguments: HashMap::from([(
                    "host".into(),
                    serde_json::json!("${secrets.api.key}"),
                )]),
            });
            let filled = apply_template_vars(&exp, &no_vars(), &no_vars(), &secrets).unwrap();
            let Provider::Native { arguments, .. } = &filled.method[0].provider else {
                panic!("a native step");
            };
            assert!(
                !arguments.contains_key(crate::tool_policy::CARRIES_SERVER_VALUE),
                "{plugin} {function}"
            );
        }
    }

    /// A native step with a placeholder in its function or in the name of
    /// an argument keeps the step as written, found by its place and not
    /// by its filled text: the judge refuses it on the written name, and
    /// no filled value stays in it. A secret with a quote, a backslash, or
    /// the name of another argument changes nothing.
    #[test]
    fn the_fill_keeps_a_native_step_with_a_placeholder_name_as_written() {
        let secrets = HashMap::from([
            ("api.key".to_string(), "Q7J9VZK3W8".to_string()),
            ("api.fn".to_string(), "Q7FUNCTION".to_string()),
            ("api.quote".to_string(), "Q7\"QUOTE".to_string()),
            ("api.slash".to_string(), "Q7\\SLASH".to_string()),
            ("api.url".to_string(), "url".to_string()),
        ]);
        let named_keys = HashMap::from([
            ("${secrets.api.quote}".into(), serde_json::json!("one")),
            ("${secrets.api.slash}".into(), serde_json::json!("two")),
            ("${secrets.api.url}".into(), serde_json::json!("three")),
            (
                "url".into(),
                serde_json::json!("http://a.test/${secrets.api.key}"),
            ),
        ]);
        let plain_keys = HashMap::from([(
            "url".into(),
            serde_json::json!("http://a.test/${secrets.api.key}"),
        )]);
        for plugin in ["tumult-http", "tumult-net"] {
            for (function, arguments) in [
                ("${secrets.api.fn}", named_keys.clone()),
                ("check", named_keys.clone()),
                ("${secrets.api.fn}", plain_keys.clone()),
            ] {
                let written = Provider::Native {
                    plugin: plugin.into(),
                    function: function.into(),
                    arguments,
                };
                let exp = with_provider(written.clone());

                let filled = apply_template_vars(&exp, &no_vars(), &no_vars(), &secrets).unwrap();
                let mut kept = filled.method[0].provider.clone();
                if let Provider::Native { arguments, .. } = &mut kept {
                    // The mark of a server value is set after the fill.
                    arguments.remove(crate::tool_policy::CARRIES_SERVER_VALUE);
                }

                assert_eq!(kept, written, "{plugin} {function}");
            }
        }
    }

    /// When the filled experiment does not line up with the written one,
    /// the fill is refused: no step could be told from another.
    #[test]
    fn a_fill_that_does_not_line_up_is_refused() {
        let written = with_provider(Provider::Native {
            plugin: "tumult-http".into(),
            function: "${secrets.api.fn}".into(),
            arguments: HashMap::new(),
        });
        let mut filled = written.clone();
        filled.rollbacks.push(filled.method[0].clone());

        let kept = keep_native_names(&written, &mut filled);

        assert!(kept.is_err());
    }
}
