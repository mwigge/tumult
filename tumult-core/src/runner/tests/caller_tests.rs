//! What a runner error says to a remote caller, and what it keeps for
//! the log.

use super::*;
use crate::tool_policy::{Place, PlanRefusal, RefusedStep, Rule};

fn one_step(name: &str) -> Experiment {
    crate::engine::parse_experiment(&format!(
        "title: t\nmethod[1]:\n  - name: \"{name}\"\n    activity_type: action\n    provider:\n      \
         type: process\n      path: \"true\"\n"
    ))
    .unwrap()
}

fn refused() -> RunnerError {
    RunnerError::ToolPolicy(PlanRefusal::Steps(vec![RefusedStep {
        place: Place::Method(0),
        rule: Rule::EntryExpired {
            on: "2026-12-19".into(),
        },
    }]))
}

#[test]
fn a_refusal_names_the_step_as_the_caller_wrote_it() {
    let said = refused().for_caller(Some(&one_step("step-${config.tok}")));
    assert!(said.contains("step 'step-${config.tok}'"), "{said}");
    assert!(
        said.starts_with("Tumult starts nothing, because 1 step may not run:"),
        "{said}"
    );
}

#[test]
fn the_full_text_names_the_step_as_filled() {
    let said = refused().with_values(&one_step("step-Q7J9"));
    assert!(said.contains("step 'step-Q7J9'"), "{said}");
}

#[test]
fn an_error_that_could_hold_a_value_says_only_what_failed() {
    let error = RunnerError::LoadStart("Q7J9".into());
    assert_eq!(
        error.for_caller(None),
        "load startup failed; the log of the service says why"
    );
    assert!(error.with_values(&one_step("a")).contains("Q7J9"));
}
