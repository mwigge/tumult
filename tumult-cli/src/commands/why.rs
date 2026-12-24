//! Why a run did not complete, and what to do next: the last lines that
//! `tumult run` prints. The reasons are those of the journal, so what the
//! journal hides stays hidden here.

use std::path::Path;

use tumult_core::types::{ActivityResult, ActivityStatus, Experiment, ExperimentStatus, Journal};

/// How many failed steps are told; the rest are counted.
const MOST_STEPS: usize = 3;

/// How many characters of one reason are told.
const MOST_CHARACTERS: usize = 300;

/// The lines about the run of `journal`, whose file is at `journal_path`. A
/// run that completed has none.
pub(super) fn of_run(experiment: &Experiment, journal: &Journal, journal_path: &Path) -> String {
    let see = format!("tumult analyze {}", journal_path.display());
    match journal.status {
        ExperimentStatus::Completed => String::new(),
        ExperimentStatus::Aborted => aborted(experiment, journal, &see),
        ExperimentStatus::Halted => halted(journal, &see),
        ExperimentStatus::Interrupted => format!(
            "\nWhy: the run was stopped before its end.\nNext: see what it did until then: {see}\n"
        ),
        ExperimentStatus::Failed | ExperimentStatus::Deviated => failed(journal, &see),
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
        reasons(&checks, "check")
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

fn failed(journal: &Journal, see: &str) -> String {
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
    let why = if steps.is_empty() {
        "\nWhy: the run did not end as the experiment expects. The lines above say what it \
         measured.\n"
            .to_string()
    } else {
        format!(
            "\nWhy: {} did not go as the experiment expects.\n{}",
            counted(steps.len()),
            reasons(&steps, "step")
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
fn reasons(results: &[&ActivityResult], kind: &str) -> String {
    let mut lines: Vec<String> = results
        .iter()
        .take(MOST_STEPS)
        .map(|result| {
            format!(
                "  {kind} '{}': {}\n",
                one_line(&result.name),
                reason(result)
            )
        })
        .collect();
    if results.len() > MOST_STEPS {
        lines.push(format!("  and {} more\n", results.len() - MOST_STEPS));
    }
    lines.concat()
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
        let step = |name: &str| ActivityResult {
            name: name.into(),
            activity_type: tumult_core::types::ActivityType::Probe,
            status: ActivityStatus::Failed,
            started_at_ns: 0,
            duration_ms: 0,
            output: None,
            error: Some("no".into()),
            trace_id: tumult_core::types::TraceId::default(),
            span_id: tumult_core::types::SpanId::default(),
        };
        let all = ["a", "b", "c", "d", "e"].map(step);
        let failed: Vec<&ActivityResult> = all.iter().collect();
        assert_eq!(
            reasons(&failed, "step"),
            "  step 'a': no\n  step 'b': no\n  step 'c': no\n  and 2 more\n"
        );
        assert!(!reasons(&failed[..3], "step").contains("more"));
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
