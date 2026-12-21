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
/// argument, as their manifests bind them. The file reader refuses a plain
/// entry of these; the judge reads the manifest.
pub const VALUE_ENTRIES: [(&str, &str); 2] = [
    ("tumult-db-postgres/drop-database", "pg_database"),
    ("tumult-db-postgres/restore", "pg_database"),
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

/// The argument whose value an entry of `function` names, by
/// [`VALUE_ENTRIES`].
#[must_use]
pub fn value_argument(function: &str) -> Option<&'static str> {
    VALUE_ENTRIES
        .iter()
        .find(|(bound, _)| *bound == function)
        .map(|(_, argument)| *argument)
}

/// An entry of `service_functions` split into its function and the value
/// after the colon, or the reason it is no entry.
///
/// # Errors
///
/// Returns the reason when the entry is not `plugin/function`,
/// `plugin/function:every-address` or `plugin/function:<value>`, or when a
/// function of [`VALUE_ENTRIES`] has no value.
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
    match (value_argument(function), value) {
        (Some(argument), None | Some(EVERY_ADDRESS)) => Err(format!(
            "the service_functions entry {entry:?} names no {argument}: an entry of {function} \
             allows one, as {function}:<{argument}>"
        )),
        (_, Some(value)) if value != EVERY_ADDRESS && !is_a_value(value) => Err(format!(
            "the service_functions entry {entry:?} ends in no value: after the colon comes \
             {EVERY_ADDRESS} or a name of a letter or _ and then letters, digits, _ and ., at \
             most {LONGEST_VALUE}"
        )),
        _ => Ok((function, value)),
    }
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
