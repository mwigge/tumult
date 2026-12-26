//! The arguments that the manifest of a script plugin declares.
//!
//! Each action and probe of a script plugin names the arguments it takes,
//! with a type and an optional pattern, range, list of choices, required
//! flag and default. A step that gives an argument its function does not
//! declare is refused, before the run and again when the step starts. So is
//! a value that its declaration refuses.
//!
//! Some names pass without a declaration: `config_*` and `secret_*`, the
//! names under which a configuration value or a secret of the experiment
//! reaches a script, and `control_event` and `control_activity`, which a
//! run gives a control (the tool policy refuses them on any other step).

use std::collections::HashMap;
use std::hash::BuildHasher;

use crate::arguments::ArgumentRefused;
use crate::manifest::{ArgumentType, ScriptArgument};

/// The argument that Tumult gives each script step: the folder of the
/// run, for the files a script keeps between its steps.
pub const RUN_DIR: &str = "run_dir";

/// Name prefixes of the values that a configuration or a secret gives.
const INJECTED: [&str; 2] = ["config_", "secret_"];

/// The arguments that a run gives a control.
const OF_A_CONTROL: [&str; 2] = ["control_event", "control_activity"];

/// Check `arguments` of `plugin::function` against `declared`. A value
/// with a `${...}` in it is checked only when `filled` is true, as its
/// value is known only when the step starts.
///
/// # Errors
///
/// Returns [`ArgumentRefused`] for the first argument, by name, that is not
/// declared or whose value its declaration refuses, or for a required
/// argument that is missing.
pub fn check_declared<S: BuildHasher>(
    plugin: &str,
    function: &str,
    declared: &[ScriptArgument],
    arguments: &HashMap<String, String, S>,
    filled: bool,
) -> Result<(), ArgumentRefused> {
    let mut names: Vec<&String> = arguments.keys().collect();
    names.sort();
    for name in names {
        let refused = |reason: String| ArgumentRefused {
            argument: name.clone(),
            reason,
        };
        if name.eq_ignore_ascii_case(RUN_DIR) {
            return Err(refused(
                "only Tumult gives it, to each step of a run".to_string(),
            ));
        }
        let lower = name.to_ascii_lowercase();
        if INJECTED.iter().any(|prefix| lower.starts_with(prefix))
            || OF_A_CONTROL.contains(&lower.as_str())
        {
            continue;
        }
        let Some(declaration) = declared.iter().find(|d| d.name == *name) else {
            return Err(refused(undeclared(plugin, function, declared)));
        };
        let value = &arguments[name];
        // The scripts read an empty value as no value.
        if value.is_empty() || (!filled && value.contains("${")) {
            continue;
        }
        check_value(declaration, value).map_err(refused)?;
    }
    if let Some(missing) = declared
        .iter()
        .find(|d| d.required && arguments.get(&d.name).is_none_or(String::is_empty))
    {
        return Err(ArgumentRefused {
            argument: missing.name.clone(),
            reason: "it is missing. Add it under arguments".to_string(),
        });
    }
    Ok(())
}

/// The reason to refuse an argument that `declared` does not hold.
fn undeclared(plugin: &str, function: &str, declared: &[ScriptArgument]) -> String {
    if declared.is_empty() {
        return format!("{plugin}::{function} takes no arguments. Remove it");
    }
    let mut names: Vec<&str> = declared.iter().map(|d| d.name.as_str()).collect();
    names.sort_unstable();
    format!(
        "{plugin}::{function} has no such argument. It takes: {}",
        names.join(", ")
    )
}

/// Whether `value` is one that `declaration` takes, or the reason not.
///
/// # Errors
///
/// Returns the reason to refuse `value`.
#[allow(clippy::cast_precision_loss)]
pub fn check_value(declaration: &ScriptArgument, value: &str) -> Result<(), String> {
    match declaration.kind {
        ArgumentType::Integer => {
            let number = value
                .parse::<i64>()
                .ok()
                .filter(|_| is_whole(value))
                .ok_or_else(|| "it must be a whole number".to_string())?;
            in_range(declaration, number as f64, value)?;
        }
        ArgumentType::Number => {
            let number = value
                .parse::<f64>()
                .ok()
                .filter(|_| is_decimal(value))
                .ok_or_else(|| "it must be a number such as 5 or 0.5".to_string())?;
            in_range(declaration, number, value)?;
        }
        ArgumentType::Boolean => {
            if value != "true" && value != "false" {
                return Err("it must be true or false".to_string());
            }
        }
        ArgumentType::Duration => {
            let seconds = duration_seconds(value)
                .ok_or_else(|| "it must be a duration such as 30, 30s, 5m or 1h30m".to_string())?;
            in_range(declaration, seconds, value)?;
        }
        ArgumentType::Choice => {
            if !declaration.values.iter().any(|choice| choice == value) {
                return Err(format!(
                    "it must be one of: {}",
                    declaration.values.join(", ")
                ));
            }
        }
        // A path is bound to the folder for files by the caller.
        ArgumentType::Text | ArgumentType::Path => {}
    }
    matches_pattern(declaration, value)
}

/// Whether `value` reads as a whole number: an optional `-` and digits.
fn is_whole(value: &str) -> bool {
    let digits = value.strip_prefix('-').unwrap_or(value);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `value` reads as a number: an optional `-`, digits, and an
/// optional `.` with digits after it.
fn is_decimal(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "0"));
    is_whole(whole) && is_whole(fraction) && !whole.starts_with('-')
}

/// The seconds of `value` when it reads as a duration: numbers, each with
/// an optional fraction and unit, as `30`, `30s`, `1.5s`, `500ms` or
/// `1h30m`. A number without a unit is seconds.
fn duration_seconds(value: &str) -> Option<f64> {
    const UNITS: [(&str, f64); 6] = [
        ("ns", 1e-9),
        ("us", 1e-6),
        ("ms", 1e-3),
        ("s", 1.0),
        ("m", 60.0),
        ("h", 3600.0),
    ];
    if value.is_empty() {
        return None;
    }
    let mut rest = value;
    let mut seconds = 0.0;
    while !rest.is_empty() {
        let digits = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        let number = &rest[..digits];
        if !is_decimal(number) {
            return None;
        }
        let amount = number.parse::<f64>().ok()?;
        rest = &rest[digits..];
        let Some((unit, factor)) = UNITS.into_iter().find(|(unit, _)| rest.starts_with(unit))
        else {
            return rest.is_empty().then_some(seconds + amount);
        };
        seconds += amount * factor;
        rest = &rest[unit.len()..];
    }
    Some(seconds)
}

/// Whether `number` is inside the range of `declaration`. A refusal says
/// the bound and never the value: a filled value may be a secret.
#[allow(clippy::cast_precision_loss)]
fn in_range(declaration: &ScriptArgument, number: f64, value: &str) -> Result<(), String> {
    // A `-` before a zero is no number at a bound of zero or more.
    let below = |min: i64| number < min as f64 || (value.starts_with('-') && min >= 0);
    if let Some(min) = declaration.min.filter(|min| below(*min)) {
        return Err(format!("it must be at least {min}"));
    }
    if let Some(max) = declaration.max.filter(|max| number > *max as f64) {
        return Err(format!("it must be at most {max}"));
    }
    Ok(())
}

/// Whether the whole of `value` matches the pattern of `declaration`.
fn matches_pattern(declaration: &ScriptArgument, value: &str) -> Result<(), String> {
    let Some(pattern) = &declaration.pattern else {
        return Ok(());
    };
    let whole = regex_lite::Regex::new(&format!("^(?:{pattern})$"))
        .map_err(|_| format!("the manifest gives it a pattern that is not valid: {pattern}"))?;
    if whole.is_match(value) {
        return Ok(());
    }
    Err(format!("it must match {pattern}"))
}

#[cfg(test)]
mod tests;
