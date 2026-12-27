//! Why a run did not complete, and what to do next: the last lines that
//! `tumult run` prints. The reasons are those of the journal, so what the
//! journal hides stays hidden here.

use std::path::Path;

use tumult_core::types::{
    Activity, ActivityResult, ActivityStatus, Experiment, ExperimentStatus, Journal, Tolerance,
};

/// How many failed steps are told; the rest are counted.
const MOST_STEPS: usize = 3;

/// How many characters of one reason are told.
const MOST_CHARACTERS: usize = 300;

/// The lines about the run of `journal`, whose file is at `journal_path`. A
/// run that completed has none. `experiment` is the file as written, so what
/// a check expects shows a placeholder and never the secret that filled it.
pub(super) fn of_run(experiment: &Experiment, journal: &Journal, journal_path: &Path) -> String {
    let see = format!("tumult analyze {}", journal_path.display());
    match journal.status {
        ExperimentStatus::Completed => String::new(),
        ExperimentStatus::Aborted => aborted(experiment, journal, &see),
        ExperimentStatus::Halted => halted(journal, &see),
        ExperimentStatus::Interrupted => format!(
            "\nWhy: the run was stopped before its end.\nNext: see what it did until then: {see}\n"
        ),
        ExperimentStatus::Failed | ExperimentStatus::Deviated => failed(experiment, journal, &see),
    }
}

/// The system was not healthy before the fault.
fn aborted(experiment: &Experiment, journal: &Journal, see: &str) -> String {
    let checks: Vec<&ActivityResult> = journal
        .steady_state_before
        .iter()
        .flat_map(|hypothesis| &hypothesis.probe_results)
        .filter(|result| did_not_succeed(result))
        .collect();
    let untouched = if nothing_started(experiment, journal) {
        " Tumult broke nothing."
    } else {
        ""
    };
    format!(
        "\nWhy: your system was not healthy before the test, so Tumult did not start the \
         method.{untouched}\n{}Next: start your system, or correct the check, then run it again. \
         Each step: {see}\n",
        reasons(experiment, &checks, "check")
    )
}

/// Whether no step, no control and no load ran beside the first check.
fn nothing_started(experiment: &Experiment, journal: &Journal) -> bool {
    journal.method_results.is_empty()
        && journal.rollback_results.is_empty()
        && journal.load_result.is_none()
        && experiment.controls.is_empty()
}

fn halted(journal: &Journal, see: &str) -> String {
    let guard = journal.halt.as_ref().map_or_else(
        || "a guard stopped the run".to_string(),
        |halt| {
            let read = halt.observed.as_deref().map_or_else(String::new, |read| {
                format!(": it read '{}'", one_line(read))
            });
            format!(
                "the guard '{}' stopped the run{read}, and it allows only {}",
                one_line(&halt.guard_name),
                one_line(&halt.safe_condition)
            )
        },
    );
    format!("\nWhy: {guard}.\nNext: see what the fault did until then: {see}\n")
}

fn failed(experiment: &Experiment, journal: &Journal, see: &str) -> String {
    let after = journal
        .steady_state_after
        .iter()
        .flat_map(|hypothesis| &hypothesis.probe_results);
    let steps: Vec<&ActivityResult> = journal
        .method_results
        .iter()
        .chain(after)
        .chain(&journal.rollback_results)
        .filter(|result| did_not_succeed(result))
        .collect();
    let no_load_result = experiment.load.is_some() && journal.load_result.is_none();
    let why = if steps.is_empty() && no_load_result {
        "\nWhy: the load test gave no result, so Tumult could not judge it. The error line above says why.\n"
            .to_string()
    } else if steps.is_empty() {
        "\nWhy: the run did not end as the experiment expects. The lines above say what it \
         measured.\n"
            .to_string()
    } else {
        format!(
            "\nWhy: {} did not go as the experiment expects.\n{}",
            counted(steps.len()),
            reasons(experiment, &steps, "step")
        )
    };
    format!("{why}Next: see each step of the run: {see}\n")
}

fn counted(steps: usize) -> String {
    if steps == 1 {
        return "1 step".to_string();
    }
    format!("{steps} steps")
}

fn did_not_succeed(result: &ActivityResult) -> bool {
    result.status != ActivityStatus::Succeeded
}

/// A line for each of the first `results`, named as a `kind`, and how many
/// more there are.
fn reasons(experiment: &Experiment, results: &[&ActivityResult], kind: &str) -> String {
    let mut lines: Vec<String> = results
        .iter()
        .take(MOST_STEPS)
        .map(|result| {
            format!(
                "  {kind} '{}': {}{}\n",
                one_line(&result.name),
                reason(result),
                expected(experiment, result)
            )
        })
        .collect();
    if results.len() > MOST_STEPS {
        lines.push(format!("  and {} more\n", results.len() - MOST_STEPS));
    }
    lines.concat()
}

/// What the step of `result` should have given, to read after what it gave;
/// nothing for a step that failed for another reason.
fn expected(experiment: &Experiment, result: &ActivityResult) -> String {
    if !reason(result).contains("tolerance") {
        return String::new();
    }
    let probes = experiment.steady_state_hypothesis.iter();
    probes
        .flat_map(|hypothesis| &hypothesis.probes)
        .chain(&experiment.method)
        .chain(&experiment.rollbacks)
        .find(|step| step.name == result.name)
        .and_then(tolerance_in_words)
        .map_or_else(String::new, |want| format!(". It should be {want}"))
}

fn tolerance_in_words(step: &Activity) -> Option<String> {
    Some(match step.tolerance.as_ref()? {
        Tolerance::Exact { value } => match value.as_str() {
            Some(text) => format!("'{}'", one_line(text)),
            None => value.to_string(),
        },
        Tolerance::Range { from, to } => format!("a number from {from} to {to}"),
        Tolerance::Regex { pattern } => format!("a text that matches {}", one_line(pattern)),
        Tolerance::Number => "one number".to_string(),
    })
}

/// Why `result` failed: its error, else the value that its tolerance does
/// not take.
pub(super) fn reason(result: &ActivityResult) -> String {
    said(result.error.as_deref(), result.output.as_deref())
}

/// The reason of a failed step with the error `error` and the output
/// `output`.
pub(super) fn said(error: Option<&str>, output: Option<&str>) -> String {
    let text = |text: Option<&str>| text.map(one_line).filter(|text| !text.is_empty());
    let (error, output) = (text(error), text(output));
    if let Some(error) = error {
        return match output {
            Some(read) if error.contains("tolerance") => format!("{error}: it gave '{read}'"),
            _ => error,
        };
    }
    match output {
        Some(read) => format!("it gave '{read}', and its tolerance does not allow that"),
        None => "it gave no reason".to_string(),
    }
}

/// `text` on one line, with no character that steers a terminal, cut at
/// [`MOST_CHARACTERS`].
fn one_line(text: &str) -> String {
    let joined = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let plain: String = joined
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MOST_CHARACTERS)
        .collect();
    if joined.chars().count() > MOST_CHARACTERS {
        return format!("{plain}…");
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines about a run that ended with `status` after the steps of
    /// `change`.
    fn told(status: ExperimentStatus, change: impl FnOnce(&mut Journal)) -> String {
        told_of(&Experiment::default(), status, change)
    }

    fn told_of(
        experiment: &Experiment,
        status: ExperimentStatus,
        change: impl FnOnce(&mut Journal),
    ) -> String {
        let mut journal = super::super::tests::helpers::journal_with_failure();
        journal.steady_state_before = None;
        journal.steady_state_after = None;
        journal.method_results = Vec::new();
        journal.rollback_results = Vec::new();
        journal.status = status;
        change(&mut journal);
        of_run(experiment, &journal, Path::new("j.toon"))
    }

    #[test]
    fn a_stopped_run_and_a_completed_one_name_no_failure() {
        assert_eq!(told(ExperimentStatus::Completed, |_| ()), "");
        assert_eq!(
            told(ExperimentStatus::Interrupted, |_| ()),
            "\nWhy: the run was stopped before its end.\nNext: see what it did until then: tumult \
             analyze j.toon\n"
        );
    }

    #[test]
    fn a_halted_run_names_the_guard_what_it_read_and_what_it_allows() {
        let said = told(ExperimentStatus::Halted, |journal| {
            journal.halt = Some(tumult_core::types::HaltRecord {
                guard_name: "error-rate".into(),
                observed: Some("0.4\n".into()),
                safe_condition: "range [0, 0.05]".into(),
                breach_count: 1,
                breached_at_ns: 1,
                time_to_halt_ms: 1,
                rollback_ms: 1,
            });
        });
        assert_eq!(
            said,
            "\nWhy: the guard 'error-rate' stopped the run: it read '0.4', and it allows only \
             range [0, 0.05].\nNext: see what the fault did until then: tumult analyze j.toon\n"
        );
        assert!(told(ExperimentStatus::Halted, |_| ()).contains("Why: a guard stopped the run.\n"));
    }

    #[test]
    fn a_run_that_deviates_with_no_failed_step_points_to_what_it_measured() {
        let said = told(ExperimentStatus::Deviated, |_| ());
        assert!(
            said.starts_with("\nWhy: the run did not end as the experiment expects. "),
            "{said}"
        );
        assert!(said.ends_with("run: tumult analyze j.toon\n"), "{said}");
    }

    #[test]
    fn a_load_test_with_no_result_is_named_as_the_reason() {
        let load = serde_json::json!({"tool": "k6", "script": "s.js", "vus": 1, "duration_s": 1.0});
        let experiment = Experiment {
            load: Some(serde_json::from_value(load).unwrap()),
            ..Default::default()
        };
        let no_load = |journal: &mut Journal| journal.load_result = None;

        let said = told_of(&experiment, ExperimentStatus::Failed, no_load);
        assert!(
            said.starts_with("\nWhy: the load test gave no result, so Tumult could not judge it. "),
            "{said}"
        );
        assert!(!told(ExperimentStatus::Failed, no_load).contains("load test"));
        let with_a_step = told_of(&experiment, ExperimentStatus::Failed, |journal| {
            no_load(journal);
            journal.method_results = vec![failed_step("a")];
        });
        assert!(with_a_step.contains("step 'a': no"), "{with_a_step}");
    }

    #[test]
    fn only_the_failed_steps_are_counted_and_named() {
        let said = told(ExperimentStatus::Failed, |journal| {
            let passed = ActivityResult {
                status: ActivityStatus::Succeeded,
                ..failed_step("fine")
            };
            journal.method_results = vec![failed_step("a"), passed, failed_step("b")];
        });
        assert!(
            said.starts_with(
                "\nWhy: 2 steps did not go as the experiment expects.\n  step 'a': no\n  step \
                 'b': no\nNext: "
            ),
            "{said}"
        );
    }

    #[test]
    fn a_run_whose_steps_ran_does_not_claim_that_nothing_was_broken() {
        assert!(told(ExperimentStatus::Aborted, |_| ()).contains("Tumult broke nothing."));
        for ran in ["method", "rollback"] {
            let said = told(ExperimentStatus::Aborted, |journal| {
                let steps = vec![failed_step("a")];
                if ran == "method" {
                    journal.method_results = steps;
                } else {
                    journal.rollback_results = steps;
                }
            });
            assert!(!said.contains("broke nothing"), "{ran}: {said}");
        }
    }

    fn failed_step(name: &str) -> ActivityResult {
        ActivityResult {
            name: name.into(),
            activity_type: tumult_core::types::ActivityType::Probe,
            status: ActivityStatus::Failed,
            started_at_ns: 0,
            duration_ms: 0,
            output: None,
            error: Some("no".into()),
            trace_id: tumult_core::types::TraceId::default(),
            span_id: tumult_core::types::SpanId::default(),
        }
    }

    #[test]
    fn a_reason_of_many_lines_is_one_line_that_steers_no_terminal() {
        assert_eq!(
            one_line("psql: error\n\n  no \u{1b}[31mpassword\r\n"),
            "psql: error / no  [31mpassword"
        );
    }

    #[test]
    fn a_long_reason_is_cut_with_a_mark() {
        let whole = "x".repeat(MOST_CHARACTERS);
        assert_eq!(one_line(&whole), whole);
        assert_eq!(one_line(&format!("{whole}y")), format!("{whole}…"));
    }

    #[test]
    fn at_most_three_steps_are_told_and_the_rest_counted() {
        let all = ["a", "b", "c", "d", "e"].map(failed_step);
        let failed: Vec<&ActivityResult> = all.iter().collect();
        assert_eq!(
            reasons(&Experiment::default(), &failed, "step"),
            "  step 'a': no\n  step 'b': no\n  step 'c': no\n  and 2 more\n"
        );
        assert!(!reasons(&Experiment::default(), &failed[..3], "step").contains("more"));
    }

    #[test]
    fn a_failed_check_says_what_it_should_have_given() {
        let outside = "the output is outside the tolerance";
        for (tolerance, error, want) in [
            (
                Tolerance::Exact {
                    value: "there".into(),
                },
                outside,
                "{outside}. It should be 'there'",
            ),
            (
                Tolerance::Exact { value: 3.into() },
                outside,
                "{outside}. It should be 3",
            ),
            (
                Tolerance::Range { from: 0.0, to: 1.5 },
                outside,
                "{outside}. It should be a number from 0 to 1.5",
            ),
            (
                Tolerance::Regex {
                    pattern: "^${want}$".into(),
                },
                outside,
                "{outside}. It should be a text that matches ^${want}$",
            ),
            (
                Tolerance::Number,
                outside,
                "{outside}. It should be one number",
            ),
            (Tolerance::Number, "refused", "refused"),
        ] {
            let step = Activity {
                name: "a".into(),
                tolerance: Some(tolerance),
                ..Activity::default()
            };
            let experiment = Experiment {
                method: vec![Activity::default(), step],
                ..Experiment::default()
            };
            let failed = ActivityResult {
                error: Some(error.into()),
                ..failed_step("a")
            };
            assert_eq!(
                reasons(&experiment, &[&failed], "step"),
                format!("  step 'a': {}\n", want.replace("{outside}", outside))
            );
        }
    }

    #[test]
    fn a_step_with_no_error_tells_the_value_it_gave() {
        assert_eq!(
            said(Some(" "), Some("down")),
            "it gave 'down', and its tolerance does not allow that"
        );
        assert_eq!(said(None, None), "it gave no reason");
        assert_eq!(said(Some("refused"), Some("down")), "refused");
        assert_eq!(
            said(Some("the output is outside the tolerance"), Some("down")),
            "the output is outside the tolerance: it gave 'down'"
        );
    }
}
