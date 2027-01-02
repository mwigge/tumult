//! What a run says about itself on stdout when it has ended: whether its
//! steady state held, how long its target was down of the time its guard gave, whether it came back while the run watched, how its
//! objectives came out, what it cost the SLOs they name, what its load
//! measured, and where its checks looked from.

use tumult_core::slo::SloImpact;
use tumult_core::types::{
    HypothesisResult, Journal, LoadResult, NfrState, NfrVerdict, PlannedOutage, PostResult,
};

use super::report::html::fmt::{latency, number, percent, rate};
use super::report::html::measures::{must_be, observed, unmeasured};

/// The lines about the run of `journal`. A run without a steady state,
/// objectives, SLOs or a load has no line about it.
pub(super) fn of_run(journal: &Journal) -> String {
    let objectives = journal.objectives.as_ref();
    [
        hypothesis(
            journal.steady_state_before.as_ref(),
            journal.steady_state_after.as_ref(),
        ),
        journal.planned_outages.iter().map(planned_outage).collect(),
        journal
            .post_result
            .as_ref()
            .map_or_else(String::new, recovery),
        objectives.map_or_else(String::new, |outcome| verdicts(&outcome.verdicts)),
        journal.slo_impacts.iter().map(slo_budget).collect(),
        journal.load_result.as_ref().map_or_else(String::new, load),
        looked_from(journal),
    ]
    .concat()
}

/// Where the checks of the run looked from. A run from before 3.2.0 does not
/// say it, and has no line.
fn looked_from(journal: &Journal) -> String {
    let load = journal.load_result.is_some();
    let lines = journal.looks.iter();
    lines
        .flat_map(|looks| tumult_core::looks::looked_from(looks, load))
        .map(|line| line + "\n")
        .collect()
}

/// The line of an SLO the run named: how many of its events were bad, and
/// the share of the budget of its window the run burned.
fn slo_budget(impact: &SloImpact) -> String {
    if impact.valid_events == 0 {
        return format!("SLO {}: no events in the run\n", impact.slo_id);
    }
    let burned = impact.budget_burned.map_or_else(String::new, |share| {
        format!(", budget burned {}", percent(share))
    });
    format!(
        "SLO {}: {} of {} events bad{burned}\n",
        impact.slo_id, impact.bad_events, impact.valid_events
    )
}

/// The line of a guard that waited for its target: after how long it was back,
/// of how long it had.
fn planned_outage(outage: &PlannedOutage) -> String {
    let allowed = outage.allowed_s;
    let measured = outage.back_after_s.map_or_else(
        || format!("not seen back in the {allowed} s it had"),
        |back| format!("back after {back:.1} s, of {allowed} s allowed"),
    );
    format!("Guard {}: {measured}\n", outage.guard)
}

/// The line of a watch for recovery that ended without it, with how long
/// the run watched. A watch that saw the steady state come back has no
/// line.
fn recovery(post: &PostResult) -> String {
    if post.full_recovery {
        return String::new();
    }
    format!(
        "Recovery: the steady state did not come back in the {:.1} s the run watched\n",
        post.duration_s
    )
}

fn hypothesis(before: Option<&HypothesisResult>, after: Option<&HypothesisResult>) -> String {
    if before.is_none() && after.is_none() {
        return String::new();
    }
    format!(
        "Hypothesis: {} before, {} after\n",
        held(before),
        held(after)
    )
}

/// Whether the steady state held when the run checked it.
fn held(result: Option<&HypothesisResult>) -> &'static str {
    match result.map(|result| result.met) {
        Some(true) => "met",
        Some(false) => "not met",
        None => "not checked",
    }
}

/// How many objectives ended in each state, and a line for each one that
/// was not met.
fn verdicts(verdicts: &[NfrVerdict]) -> String {
    let count = |state| verdicts.iter().filter(|v| v.state == state).count();
    let counts = format!(
        "Objectives: {} met, {} breached, {} inconclusive\n",
        count(NfrState::Met),
        count(NfrState::Breached),
        count(NfrState::Inconclusive)
    );
    let open: String = verdicts
        .iter()
        .filter(|verdict| verdict.state != NfrState::Met)
        .map(not_met)
        .collect();
    let unseen = verdicts
        .iter()
        .any(|verdict| verdict.reason.as_deref() == Some(NfrVerdict::NO_OUTAGE_OBSERVED));
    if unseen {
        return counts + &open + NOTHING_WAS_DOWN;
    }
    counts + &open
}

/// What to change in a test that measured no recovery, for it saw no outage.
const NOTHING_WAS_DOWN: &str = "  No check failed, so there was no outage to time. Keep the \
     system down for longer than one read: recovery.interval_s, or 1 s. An example of a file: \
     tumult new --from dr-starter\n";

fn not_met(verdict: &NfrVerdict) -> String {
    let observed =
        observed(verdict).map_or_else(|| unmeasured(verdict), |value| format!("observed {value}"));
    format!(
        "  {}: {}: {} must be {} {}, {observed}\n",
        verdict.state,
        verdict.nfr_id,
        verdict.metric,
        must_be(verdict.operator),
        number(verdict.threshold)
    )
}

/// The line about a load: what it measured in all, and whether it was cut.
/// A load that measured no request has no rate, latency or error rate.
pub(super) fn load(load: &LoadResult) -> String {
    let thresholds = if load.thresholds_met {
        "met"
    } else {
        "not met"
    };
    let cut = if load.execution.aborted {
        ", cut before its planned end"
    } else {
        ""
    };
    format!(
        "Load ({}): {}, thresholds {thresholds}{cut}\n",
        load.tool,
        measured(load)
    )
}

/// What a load measured, or that it measured no request.
fn measured(load: &LoadResult) -> String {
    if load.total_requests == 0 {
        return "no requests measured".to_string();
    }
    format!(
        "{} requests, {}, p50 {}, p95 {}, p99 {}, error rate {}",
        load.total_requests,
        rate(load.throughput_rps),
        latency(load.latency_p50_ms),
        latency(load.latency_p95_ms),
        latency(load.latency_p99_ms),
        percent(load.error_rate)
    )
}
