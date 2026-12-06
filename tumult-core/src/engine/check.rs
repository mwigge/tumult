//! The checks of an experiment that read the file only.

use std::collections::HashMap;
use std::hash::BuildHasher;

use super::{validate_experiment, validate_placeholders, validate_regulatory, EngineError};
use crate::types::Experiment;

/// The checks of `experiment` that need no plugin: its structure, its
/// regulatory block, and that each `${...}` placeholder has a value, with
/// the template values `vars`. Every way to run an experiment makes them
/// before its first step, then checks what the steps call.
///
/// # Errors
///
/// Returns the error of the first check that fails.
pub fn check_definition<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Result<(), EngineError> {
    validate_experiment(experiment)?;
    validate_regulatory(experiment)?;
    validate_placeholders(experiment, vars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::parse_experiment;

    const STEP: &str = "method[1]:
  - name: step
    activity_type: action
    provider:
      type: process
      path: \"true\"
";

    fn checked(head: &str) -> Result<(), EngineError> {
        let experiment = parse_experiment(&format!("{head}{STEP}")).expect("parse");
        check_definition(&experiment, &HashMap::new())
    }

    #[test]
    fn a_file_that_passes_every_check_is_accepted() {
        assert!(checked("title: fine\n").is_ok());
    }

    #[test]
    fn a_file_of_an_unknown_version_is_refused() {
        let error = checked("title: v2\nversion: v2\n").unwrap_err();
        assert!(
            matches!(error, EngineError::UnsupportedVersion { .. }),
            "{error}"
        );
    }

    #[test]
    fn a_dora_requirement_the_registry_does_not_know_is_refused() {
        let regulatory =
            "title: dora\nregulatory:\n  frameworks[1]: DORA\n  requirements[1]:\n    \
                          - id: dora.art12.9\n      description: d\n      evidence: e\n";
        let error = checked(regulatory).unwrap_err();
        assert!(error.to_string().contains("'dora.art12.9'"), "{error}");
    }

    #[test]
    fn a_placeholder_that_nothing_fills_is_refused() {
        let error = checked("title: ${MISSING}\n").unwrap_err();
        assert!(
            error.to_string().starts_with("nothing fills ${MISSING}"),
            "{error}"
        );
    }
}
