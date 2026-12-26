//! The forms of a `service_functions` entry. Each one says exactly what it
//! allows a run on a service to start:
//!
//! - `plugin/function`: every step of the function, and for a function
//!   whose target may be left out, only a step that names its target;
//! - `plugin/function:every-address`: also a step that leaves out a target
//!   whose absence reaches every address of the host;
//! - `plugin/function:<value>`: a step of a function whose manifest binds
//!   its entries to one argument, with that exact value, such as the one
//!   database that `tumult-db-postgres/drop-database` drops.

/// The word of an entry that lets a step leave out a target whose absence
/// reaches every address.
pub const EVERY_ADDRESS: &str = "every-address";

/// The functions whose entry names the value of one argument, with that
/// argument and the pattern its manifest declares for it. The file reader
/// refuses a plain entry of these and a value outside the pattern; the
/// judge reads the manifest.
pub const VALUE_ENTRIES: [(&str, &str, &str); 2] = [
    (
        "tumult-db-postgres/drop-database",
        "pg_database",
        "[a-z_][a-z0-9_]{0,62}",
    ),
    (
        "tumult-db-postgres/restore",
        "pg_database",
        "[a-zA-Z_][a-zA-Z0-9_.]*",
    ),
];

/// The functions a step may give no target whose absence reaches every
/// address, as their manifests and native plugins declare: only their
/// entry may say every-address.
pub const EVERY_ADDRESS_ENTRIES: [&str; 3] = [
    "tumult-network/add-latency",
    "tumult-network/block-dns",
    "tumult-windows/network_blackhole",
];

/// The longest value an entry may name.
const LONGEST_VALUE: usize = 63;

/// What a step needs in `service_functions` to run on a service. Its words
/// name no value of the step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceEntry {
    /// The plain `plugin/function`.
    Plain,
    /// `plugin/function:every-address`: the step leaves out `argument`,
    /// whose absence reaches every address.
    EveryAddress { argument: String },
    /// `plugin/function:<value>`, with the value of `argument` in the step.
    Value { argument: String },
}

impl ServiceEntry {
    /// The words after `tumult tools allow-function` that add this entry
    /// for `function`. A value of the step is named in words, never
    /// echoed.
    #[must_use]
    pub fn command(&self, function: &str) -> String {
        match self {
            Self::Plain => function.to_string(),
            Self::EveryAddress { .. } => format!("{function} --for {EVERY_ADDRESS}"),
            Self::Value { argument } => {
                format!("{function} --for <the {argument} of the step>")
            }
        }
    }
}

/// An entry of `service_functions` split into its function and the value
/// after the colon, or the reason it is no entry.
///
/// # Errors
///
/// Returns the reason, with the form that works, when the entry is not
/// `plugin/function`, `plugin/function:every-address` or
/// `plugin/function:<value>`, or when it can never match a step: a
/// function of [`VALUE_ENTRIES`] with no value or a value outside the
/// pattern of its argument, a value on another function, or
/// `every-address` on a function not in [`EVERY_ADDRESS_ENTRIES`].
pub fn split_entry(entry: &str) -> Result<(&str, Option<&str>), String> {
    let (function, value) = match entry.split_once(':') {
        Some((function, value)) => (function, Some(value)),
        None => (entry, None),
    };
    if !super::is_a_function_name(function) {
        return Err(format!(
            "the service_functions entry {entry:?} is not one plugin/function, such as \
             tumult-db-postgres/exhaust-connections"
        ));
    }
    if let Some((_, argument, pattern)) = VALUE_ENTRIES
        .iter()
        .find(|(bound, _, _)| *bound == function)
    {
        return bound_value(entry, function, argument, pattern, value);
    }
    let takes_every = EVERY_ADDRESS_ENTRIES.contains(&function);
    let works = if takes_every {
        format!("{function} or {function}:{EVERY_ADDRESS}")
    } else {
        function.to_string()
    };
    match value {
        None => Ok((function, None)),
        Some(EVERY_ADDRESS) if takes_every => Ok((function, value)),
        Some(EVERY_ADDRESS) => Err(format!(
            "the service_functions entry {entry:?} can never match: no step of {function} \
             leaves out a target whose absence reaches every address. List it as {works}"
        )),
        Some(_) => Err(format!(
            "the service_functions entry {entry:?} can never match: {function} binds no \
             argument to its entries, so an entry names no value. List it as {works}"
        )),
    }
}

/// The entry `entry` of the function `function`, whose entries name the
/// value of `argument`, which matches `pattern`.
fn bound_value<'a>(
    entry: &str,
    function: &'a str,
    argument: &str,
    pattern: &str,
    value: Option<&'a str>,
) -> Result<(&'a str, Option<&'a str>), String> {
    let works = format!("{function}:<{argument}>");
    let Some(value) = value.filter(|value| *value != EVERY_ADDRESS) else {
        return Err(format!(
            "the service_functions entry {entry:?} names no {argument}: an entry of {function} \
             allows one, as {works}"
        ));
    };
    if !is_a_value(value) || !matches_whole(pattern, value) {
        return Err(format!(
            "the service_functions entry {entry:?} can never match: a step of {function} gives \
             a {argument} that matches {pattern}, at most {LONGEST_VALUE} long. List it as \
             {works}, with the {argument} as the step gives it"
        ));
    }
    Ok((function, Some(value)))
}

/// Whether the whole of `value` matches `pattern`, as the manifest checks
/// the argument of a step.
fn matches_whole(pattern: &str, value: &str) -> bool {
    regex_lite::Regex::new(&format!("^(?:{pattern})$")).is_ok_and(|whole| whole.is_match(value))
}

/// Whether `value` is one value an entry may name: a letter or `_`, then
/// letters, digits, `_` and `.`, as the names of a database.
fn is_a_value(value: &str) -> bool {
    value.len() <= LONGEST_VALUE
        && value
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_names_one_plain_value() {
        let longest = "a".repeat(LONGEST_VALUE);
        for value in ["shop", "_shop_1.old", "S", &longest] {
            assert!(is_a_value(value), "{value}");
        }
        let longer = "a".repeat(LONGEST_VALUE + 1);
        for value in ["", "1shop", ".shop", "shop-1", "shop;x", "é", &longer] {
            assert!(!is_a_value(value), "{value}");
        }
    }
}
