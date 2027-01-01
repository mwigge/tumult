//! The steady state of a run and its steps.

use tumult_core::types::{
    ActivityResult, ActivityStatus, ActivityType, HypothesisResult, Journal, Look,
};

use super::charts;
use super::fmt::{badge, millis, offset, section, table, text, tr};
use super::looks;

/// The steady state before and after the method, with what each probe
/// read.
pub(super) fn steady_state(journal: &Journal, trace_ui_base: Option<&str>) -> String {
    let checks = [
        ("Before the method", &journal.steady_state_before),
        ("After the method", &journal.steady_state_after),
    ];
    let body: String = checks
        .iter()
        .filter_map(|(when, check)| {
            let looks = journal.looks.as_deref();
            Some(hypothesis(when, check.as_ref()?, looks, trace_ui_base))
        })
        .collect();
    section("steady-state", "Steady state", &body)
}

fn hypothesis(
    when: &str,
    check: &HypothesisResult,
    looks: Option<&[Look]>,
    trace_ui_base: Option<&str>,
) -> String {
    let met = if check.met {
        badge("ok", "met")
    } else {
        badge("fail", "not met")
    };
    let rows: String = check
        .probe_results
        .iter()
        .map(|probe| {
            // The looks of the steady state come first.
            let looked = looks.map(|all| all.iter().find(|look| look.step == probe.name));
            probe_row(probe, looked.map(looks::cell), trace_ui_base)
        })
        .collect();
    let mut head = vec!["Probe", "Status", "Duration", "Trace", "Output"];
    if looks.is_some() {
        head.insert(1, looks::COLUMN);
    }
    let probes = table(&head, &rows);
    format!("<h3>{when}: {} {met}</h3>\n{probes}", text(&check.title))
}

/// The row of one probe. `looked` is its cell in the column of where it looked
/// from, for a run that kept it.
fn probe_row(
    probe: &ActivityResult,
    looked: Option<String>,
    trace_ui_base: Option<&str>,
) -> String {
    let mut cells = vec![
        text(&probe.name),
        status(&probe.status),
        millis(probe.duration_ms),
        trace(probe, trace_ui_base),
        detail(probe),
    ];
    if let Some(looked) = looked {
        cells.insert(1, looked);
    }
    tr(failed(probe), &cells)
}

/// The steps of the method and the rollbacks, in the order they ran.
pub(super) fn steps(journal: &Journal, trace_ui_base: Option<&str>) -> String {
    let phases = [
        ("method", &journal.method_results),
        ("rollback", &journal.rollback_results),
    ];
    let rows: String = phases
        .iter()
        .flat_map(|(phase, results)| results.iter().map(move |step| (phase, step)))
        .map(|(phase, step)| {
            let looked = journal.looks.as_deref().map(|all| {
                // The looks of the method come last. A rollback does not look.
                let looks = *phase == "method" && step.activity_type == ActivityType::Probe;
                let ran = looks && step.status != ActivityStatus::Skipped;
                looks::cell(all.iter().rfind(|look| ran && look.step == step.name))
            });
            step_row(phase, step, journal.started_at_ns, looked, trace_ui_base)
        })
        .collect();
    let mut head = vec![
        "Phase", "Step", "Type", "Status", "Start", "Duration", "Trace", "Detail",
    ];
    if journal.looks.is_some() {
        head.insert(3, looks::COLUMN);
    }
    let body = [charts::timeline(journal), table(&head, &rows)].concat();
    section("steps", "Steps", &body)
}

/// The row of one step. Its start is given from the start of the run.
/// `looked` is its cell in the column of where it looked from, for a run that
/// kept it.
pub(crate) fn step_row(
    phase: &str,
    step: &ActivityResult,
    run_started_ns: i64,
    looked: Option<String>,
    trace_ui_base: Option<&str>,
) -> String {
    let mut cells = vec![
        phase.to_string(),
        text(&step.name),
        step.activity_type.to_string(),
        status(&step.status),
        offset(step.started_at_ns, run_started_ns),
        millis(step.duration_ms),
        trace(step, trace_ui_base),
        detail(step),
    ];
    if let Some(looked) = looked {
        cells.insert(3, looked);
    }
    tr(failed(step), &cells)
}

fn failed(result: &ActivityResult) -> bool {
    result.status == ActivityStatus::Failed
}

fn status(status: &ActivityStatus) -> String {
    let class = match status {
        ActivityStatus::Succeeded => "ok",
        ActivityStatus::Failed => "fail",
        ActivityStatus::Skipped => "muted",
    };
    badge(class, &status.to_string())
}

/// The trace of a step: the first 16 characters of its id, as a link to
/// the whole trace when the report was given a trace UI.
fn trace(result: &ActivityResult, trace_ui_base: Option<&str>) -> String {
    let id = result.trace_id.as_str();
    if id.is_empty() {
        return String::new();
    }
    let short = text(&id.chars().take(16).collect::<String>());
    let Some(base) = trace_ui_base else {
        return format!(r#"<span class="trace-link">{short}</span>"#);
    };
    format!(
        r#"<a class="trace-link" href="{}/trace/{}">{short}</a>"#,
        text(base.trim_end_matches('/')),
        text(id)
    )
}

/// What a step printed and the error it ended with. A step that failed and
/// left neither says so.
fn detail(result: &ActivityResult) -> String {
    let parts: Vec<String> = [
        ("detail-output", &result.output),
        ("detail-error", &result.error),
    ]
    .iter()
    .filter_map(|(class, said)| {
        let said = said.as_deref().filter(|said| !said.is_empty())?;
        Some(format!(r#"<span class="{class}">{}</span>"#, text(said)))
    })
    .collect();
    if parts.is_empty() && failed(result) {
        return r#"<span class="detail-error">(no detail captured)</span>"#.to_string();
    }
    parts.join(" ")
}
