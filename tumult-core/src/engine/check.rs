//! The checks of an experiment that read the file only.

use std::collections::HashMap;
use std::hash::BuildHasher;

use super::validation::validate_load;
use super::{
    validate_experiment, validate_gameday_requirements, validate_placeholders, validate_regulatory,
    EngineError,
};
use crate::types::{Experiment, GameDay};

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

/// Every check of `gameday` that reads its own file only: it has an
/// experiment, each requirement it names is a known one, the load its
/// experiments share holds as the load of an experiment does, and the plan of
/// its day holds. `tumult gameday run` and the daemon make it before they
/// read a file the day names; each experiment then gets the checks of a
/// run.
///
/// # Errors
///
/// Returns the error of the first check that fails, in words.
pub fn check_gameday(gameday: &GameDay) -> Result<(), String> {
    if gameday.experiments.is_empty() {
        return Err("gameday has no experiments".into());
    }
    validate_gameday_requirements(gameday).map_err(|error| error.to_string())?;
    if let Some(load) = &gameday.load {
        validate_load(load).map_err(|error| error.to_string())?;
    }
    match &gameday.plan {
        Some(plan) => plan.check(),
        None => Ok(()),
    }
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
            error
                .to_string()
                .starts_with("nothing gives a value to ${MISSING}. "),
            "{error}"
        );
    }

    fn day(rest: &str) -> Result<(), String> {
        let text = format!("title: a day\n{rest}");
        check_gameday(&toon_format::decode_default(&text).expect("a gameday"))
    }

    #[test]
    fn a_gameday_is_checked_for_its_experiments_its_requirements_and_its_plan() {
        let steps = "experiments[1]:\n  - path: one.toon\n";
        let named = |id: &str| {
            format!(
                "regulatory:\n  frameworks[1]: DORA\n  requirements[0]:\n\
                 experiments[1]:\n  - path: one.toon\n    compliance_maps[1]: {id}\n"
            )
        };

        assert_eq!(day(steps), Ok(()));
        assert_eq!(
            day("experiments[0]:\n"),
            Err("gameday has no experiments".into())
        );
        assert_eq!(day(&named("DORA-Art25")), Ok(()));
        let unknown = day(&named("DORA-Art99")).unwrap_err();
        assert!(unknown.contains("one.toon"), "{unknown}");
        let plan = format!("{steps}plan:\n  aim: tin\n");
        assert_eq!(
            day(&plan),
            Err("plan.aim: 'tin' is not a medal; use gold, silver or bronze".into())
        );
    }
}
