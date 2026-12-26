//! The arguments a plugin script reads. A step argument `name` reaches the
//! script as the variable `TUMULT_NAME`, so the script text says which
//! arguments there are: the variables its header documents, then the
//! variables its code reads. An argument is required when the script stops
//! without it, the `${TUMULT_NAME:?...}` form.
//!
//! This reads the file only. It never runs the script.

use std::path::Path;

/// The prefix of every variable a step argument becomes.
const PREFIX: &str = "TUMULT_";

/// The variables Tumult gives each step of a run, which no step sets: the
/// folder of the run.
const GIVEN_BY_TUMULT: [&str; 1] = ["run_dir"];

/// One argument a script reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptArgument {
    /// The name a step sets: the variable without `TUMULT_`, in lower case.
    pub name: String,
    /// Whether the script stops when the argument is not set.
    pub required: bool,
    /// What the header of the script says about it, or empty when the
    /// header does not name it.
    pub description: String,
}

/// The arguments of the script at `path`.
///
/// # Errors
///
/// The error of the read when the file cannot be read.
pub fn read_script_arguments(path: &Path) -> std::io::Result<Vec<ScriptArgument>> {
    Ok(script_arguments(&std::fs::read_to_string(path)?))
}

/// The arguments `text` reads: the documented ones in the order of the
/// header, then the others in the order the code first reads them.
#[must_use]
pub fn script_arguments(text: &str) -> Vec<ScriptArgument> {
    let mut names: Vec<String> = Vec::new();
    let mut required: Vec<String> = Vec::new();
    let mut descriptions: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        if let Some(comment) = line.strip_prefix('#') {
            if let Some((name, description)) = documented(comment) {
                descriptions.push((name.clone(), description));
                names.push(name);
            }
            continue;
        }
        for (name, stops) in reads(line) {
            if stops {
                required.push(name.clone());
            }
            names.push(name);
        }
    }
    let mut arguments: Vec<ScriptArgument> = Vec::new();
    for name in names {
        if GIVEN_BY_TUMULT.contains(&name.as_str())
            || arguments.iter().any(|argument| argument.name == name)
        {
            continue;
        }
        let required = required.contains(&name);
        let description = descriptions
            .iter()
            .find(|(documented, _)| *documented == name)
            .map(|(_, description)| description.clone())
            .unwrap_or_default();
        arguments.push(ScriptArgument {
            name,
            required,
            description,
        });
    }
    arguments
}

/// The argument a header line documents, and what the line says about it:
/// `#   TUMULT_NAME  - what it is`.
fn documented(comment: &str) -> Option<(String, String)> {
    let mut words = comment.split_whitespace();
    let variable = words.next()?.strip_prefix(PREFIX)?;
    if !matches!(words.next(), Some("-" | "—")) {
        return None;
    }
    let name = argument_name(variable)?;
    Some((name, words.collect::<Vec<_>>().join(" ")))
}

/// Each variable a line of code reads, and whether the line stops without
/// it: `$TUMULT_NAME`, `${TUMULT_NAME}` and `${TUMULT_NAME:?...}`.
fn reads(line: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for (at, _) in line.match_indices('$') {
        let rest = &line[at + 1..];
        let rest = rest.strip_prefix('{').unwrap_or(rest);
        let Some(variable) = rest.strip_prefix(PREFIX) else {
            continue;
        };
        let length = variable
            .find(|c: char| !is_name_char(c))
            .unwrap_or(variable.len());
        let Some(name) = argument_name(&variable[..length]) else {
            continue;
        };
        found.push((name, variable[length..].starts_with(":?")));
    }
    found
}

/// The argument name of the variable `TUMULT_<variable>`, when it is one.
fn argument_name(variable: &str) -> Option<String> {
    if variable.is_empty() || !variable.chars().all(is_name_char) {
        return None;
    }
    Some(variable.to_lowercase())
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<(String, bool)> {
        script_arguments(text)
            .into_iter()
            .map(|argument| (argument.name, argument.required))
            .collect()
    }

    fn pairs(expected: &[(&str, bool)]) -> Vec<(String, bool)> {
        expected
            .iter()
            .map(|(name, required)| ((*name).to_string(), *required))
            .collect()
    }

    #[test]
    fn the_folder_of_the_run_is_no_argument_a_step_sets() {
        let text = "RUN_DIR=\"${TUMULT_RUN_DIR:?Tumult gives it}\"\nX=\"${TUMULT_TARGET:?}\"\n";

        assert_eq!(names(text), pairs(&[("target", true)]));
    }

    #[test]
    fn the_header_gives_the_order_and_the_code_says_what_is_required() {
        let text = "#!/bin/sh\n\
                    # Environment variables:\n\
                    #   TUMULT_INTERFACE  - Network interface (default: eth0)\n\
                    #   TUMULT_CONTAINER  — target container (required)\n\
                    set -eu\n\
                    C=\"${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}\"\n\
                    I=\"${TUMULT_INTERFACE:-eth0}\"\n";

        assert_eq!(
            names(text),
            pairs(&[("interface", false), ("container", true)])
        );
    }

    #[test]
    fn a_variable_the_header_leaves_out_follows_in_the_order_the_code_reads_it() {
        let text = "#   TUMULT_PG_HOST - host\n\
                    D=\"${TUMULT_PG_DATABASE:?required}\"\n\
                    if [ -n \"$TUMULT_PG_PASSWORD\" ]; then :; fi\n\
                    H=\"${TUMULT_PG_HOST:-localhost}\"\n";

        assert_eq!(
            names(text),
            pairs(&[
                ("pg_host", false),
                ("pg_database", true),
                ("pg_password", false),
            ])
        );
    }

    #[test]
    fn a_name_without_a_dollar_or_in_prose_is_no_read() {
        let text = "# Uses TUMULT_DNS_DOMAIN when it is set.\n\
                    #   TUMULT_ - nothing\n\
                    #   TUMULT_lower - not a variable\n\
                    #   TUMULT_PORT  port without a dash\n\
                    validate_number \"TUMULT_DELAY_MS\" \"${DELAY}\"\n\
                    unset TUMULT_SECRET\n\
                    echo \"${OTHER_TUMULT_X:-}\" \"$TUMULT_\"\n";

        assert!(names(text).is_empty(), "{:?}", names(text));
    }

    #[test]
    fn a_read_without_a_default_is_not_required() {
        let text = "echo \"${TUMULT_A}\" \"${TUMULT_B:-}\" \"${TUMULT_C:?}\"\n";

        assert_eq!(
            names(text),
            pairs(&[("a", false), ("b", false), ("c", true)])
        );
    }

    #[test]
    fn a_script_that_cannot_be_read_is_an_error() {
        let dir = tempfile::tempdir().unwrap();

        let error = read_script_arguments(&dir.path().join("missing.sh")).unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn a_script_file_gives_its_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("action.sh");
        std::fs::write(&path, "X=\"${TUMULT_TARGET_IP:?}\"\n").unwrap();

        let arguments = read_script_arguments(&path).unwrap();

        assert_eq!(
            arguments,
            [ScriptArgument {
                name: "target_ip".to_string(),
                required: true,
                description: String::new(),
            }]
        );
    }

    #[test]
    fn the_header_gives_each_argument_its_description() {
        let text = "#   TUMULT_INTERFACE  - Network interface (default: eth0)\n\
                    #   TUMULT_EMPTY -\n\
                    X=\"${TUMULT_DELAY_MS:-100}\"\n";

        let described: Vec<(String, String)> = script_arguments(text)
            .into_iter()
            .map(|argument| (argument.name, argument.description))
            .collect();

        assert_eq!(
            described,
            [
                (
                    "interface".to_string(),
                    "Network interface (default: eth0)".to_string()
                ),
                ("empty".to_string(), String::new()),
                ("delay_ms".to_string(), String::new()),
            ]
        );
    }
}
