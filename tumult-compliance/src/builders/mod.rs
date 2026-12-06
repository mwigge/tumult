//! Report builders: store queries → [`ReportDoc`](crate::model::ReportDoc) for each template.
//!
//! All SQL values that flow from parameters go through `q` (single-quote
//! doubling). Numbers (`i64` timestamps) are formatted directly.

mod dr;
mod dr_exercise;
mod dr_test;
mod evidence_pack;
mod executive;
mod game_day;
mod testing_year;

#[cfg(test)]
mod tests;

use sha2::{Digest, Sha256};
use tumult_lake::bind::Binds;
use tumult_lake::{scope, Reader, RunVerdict};

use crate::dora::model::Workload;
use crate::dora::params::HouseParams;
use crate::html::fmt_date;
use crate::model::{Cell, DocMeta, TemplateKind};
use crate::scoring::{self, RunState, Scorecard};

pub use dr_exercise::build_dr_exercise;
pub use dr_test::{build_dr_test, DrTestRequest};
pub use evidence_pack::{build_evidence_pack, CLAUSE_VERIFY_FOOTNOTE, FRAMEWORK_CLAUSES};
pub use executive::build_executive;
pub use game_day::build_game_day;
pub use testing_year::{build_testing_year, TestingYearRequest};

/// What a report reads of the house besides the lake: the house
/// parameters, the workloads of the deployment manifests and the proof
/// opt-in, as the score runtime of the daemon holds them for
/// `GET /api/dora`. The DR reports read the DR types and the sign-offs of
/// the house from it, the evidence pack the DORA score.
#[derive(Debug, Clone, Copy)]
pub struct House<'a> {
    pub params: &'a HouseParams,
    pub workloads: &'a [Workload],
    pub proof_days: bool,
}

impl<'a> House<'a> {
    /// The house of `params`, with no workloads and no proof days.
    #[must_use]
    pub fn of(params: &'a HouseParams) -> Self {
        Self {
            params,
            workloads: &[],
            proof_days: false,
        }
    }
}

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// Document ID: `KRK-<code>-<yyyymmdd>-<hash6>` where hash6 is the first 6
/// hex chars of SHA-256 over template + params + timestamp.
fn doc_id(code: &str, seed: &str, generated_at_ns: i64) -> String {
    let ymd = fmt_date(generated_at_ns).replace('-', "");
    let digest = Sha256::digest(seed.as_bytes());
    let hash6: String = digest[..3].iter().map(|b| format!("{b:02x}")).collect();
    format!("KRK-{code}-{ymd}-{hash6}")
}

fn base_meta(
    template: TemplateKind,
    title: String,
    generated_at_ns: i64,
    data_as_of_ns: i64,
    seed: &str,
) -> DocMeta {
    DocMeta {
        doc_id: doc_id(template.code(), seed, generated_at_ns),
        title,
        template,
        version: env!("CARGO_PKG_VERSION").to_string(),
        classification: "Internal".into(),
        generated_at_ns,
        data_as_of_ns,
        period: None,
        framework: None,
        experiment_id: None,
        subject: Vec::new(),
    }
}

fn cell<'a>(row: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    row.get(key).and_then(serde_json::Value::as_str)
}

/// Round to one decimal for display.
fn f1(v: f64) -> String {
    format!("{v:.1}")
}

/// `n` of a thing, by its name for one and its name for more: "1 run",
/// "3 runs".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Where the portfolio score went against the period before, as the end
/// of the sentence that gives the score.
fn direction(delta: Option<f64>) -> String {
    let Some(d) = delta else {
        return ". There is no earlier period to compare it with.".into();
    };
    let word = if d > 0.5 {
        "improving"
    } else if d < -0.5 {
        "declining"
    } else {
        "flat"
    };
    format!(" and {word} ({d:+.1} vs the previous period).")
}

/// The three lowest targets, of those below a full score.
fn weakest_targets(card: &Scorecard) -> String {
    let weakest: Vec<String> = card
        .targets
        .iter()
        .filter(|t| t.score < 100.0)
        .take(3)
        .map(|t| format!("{} ({})", t.target, f1(t.score)))
        .collect();
    if weakest.is_empty() {
        return "Every target scores 100.".into();
    }
    format!("Weakest targets: {}.", weakest.join(", "))
}

/// What the open weaknesses ask of the reader.
fn decisions(open: usize) -> String {
    match open {
        0 => "No open weaknesses; keep the current experiment cadence.".into(),
        1 => "1 open weakness needs a decision: re-run, remediate, or accept.".into(),
        n => format!("{n} open weaknesses need a decision: re-run, remediate, or accept."),
    }
}

fn bluf(card: &Scorecard, open: &[&scoring::ExperimentScore]) -> String {
    let Some(portfolio) = card.portfolio else {
        return "No experiment is on record, so there is no compliance score yet.".into();
    };
    format!(
        "Portfolio compliance score is {} ({}/100){} {} {}",
        card.band,
        f1(portfolio),
        direction(card.delta),
        weakest_targets(card),
        decisions(open.len()),
    )
}

fn outlook(card: &Scorecard) -> String {
    if card.experiments.is_empty() {
        return "Next period priorities: run a first experiment to put a score on record.".into();
    }
    let untested = card
        .experiments
        .iter()
        .filter(|e| e.state == RunState::NeverRun)
        .count();
    let stale = card
        .experiments
        .iter()
        .filter(|e| e.state == RunState::Stale)
        .count();
    let mut pts = Vec::new();
    if untested > 0 {
        pts.push(format!(
            "schedule first runs for {}",
            counted(untested, "untested experiment", "untested experiments")
        ));
    }
    if stale > 0 {
        pts.push(format!(
            "re-run {} whose last pass is over 30 days old",
            counted(stale, "experiment", "experiments")
        ));
    }
    if let Some(w) = card.targets.first().filter(|w| w.score < 100.0) {
        pts.push(format!(
            "focus next game-day on {}, the weakest target",
            w.target
        ));
    }
    if pts.is_empty() {
        "Coverage is green across the board; maintain cadence and consider widening fault scenarios.".into()
    } else {
        format!("Next period priorities: {}.", pts.join("; "))
    }
}

/// The cell of a fault severity: the word with its mark, or `not recorded`
/// in plain text when the run or the record has none.
fn severity_cell(severity: Option<&str>) -> Cell {
    severity.map_or(Cell::text("not recorded"), Cell::status)
}

/// The decision an open weakness asks of the reader, by run state.
fn decision_for(state: RunState) -> String {
    match state {
        RunState::Failed => "Re-run, remediate, or accept".into(),
        RunState::Partial => "Re-run to a full pass, or accept".into(),
        RunState::Stale => "Re-run to refresh evidence".into(),
        RunState::NeverRun => "Schedule first run".into(),
        RunState::Passed => "—".into(),
    }
}

/// Experiment names with at least one run in `[from_ns, to_ns)` — automated
/// runs, with or without a trace, plus verified manual executions in the
/// window. Scoped to `envs` (empty = unscoped).
fn runs_in_window(
    reader: &Reader,
    from_ns: i64,
    to_ns: i64,
    envs: &[String],
) -> Result<std::collections::BTreeSet<String>, String> {
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list("target_environment", envs, &mut binds));
    let rows = reader
        .query_json_rows_bound(
            &format!(
                "SELECT DISTINCT experiment_name AS name FROM run_roots \
                 WHERE experiment_name IS NOT NULL \
                   AND ts_ns >= {from_ns} AND ts_ns < {to_ns}{scope} \
                 UNION \
                 SELECT DISTINCT experiment_name FROM manual_experiments \
                 WHERE status = 'verified' \
                   AND executed_at_ns >= {from_ns} AND executed_at_ns < {to_ns}{scope}"
            ),
            binds.params(),
        )
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .filter_map(|r| cell(r, "name").map(str::to_owned))
        .collect())
}

/// Count the runs in `[from, to)` that did not pass and how many later ran
/// green, with or without a trace; plus the mean time to recover of the
/// runs that report a recovery time ([`tumult_lake::mean_recovery_time_sql`]).
/// A run that proves nothing is neither ([`tumult_lake::run_verdict`]).
fn issue_stats(
    reader: &Reader,
    from_ns: i64,
    to_ns: i64,
    envs: &[String],
) -> Result<(u64, u64, Option<f64>), String> {
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list("s.target_environment", envs, &mut binds));
    let rows = reader
        .query_json_rows_bound(
            &format!(
                "SELECT s.experiment_name AS name, s.ts_ns AS ts, {} AS status \
                 FROM run_roots s {} \
                 WHERE s.experiment_name IS NOT NULL \
                   AND s.ts_ns >= {from_ns} AND s.ts_ns < {to_ns}{scope} ORDER BY s.ts_ns",
                tumult_lake::run_outcome_sql("s", "l"),
                tumult_lake::run_completion_join_sql("s", "l", None),
            ),
            binds.params(),
        )
        .map_err(|e| e.to_string())?;

    let mut by_name: std::collections::BTreeMap<String, Vec<(i64, bool)>> =
        std::collections::BTreeMap::new();
    for row in &rows {
        let (Some(name), Some(ts)) = (
            cell(row, "name"),
            row.get("ts").and_then(serde_json::Value::as_i64),
        ) else {
            continue;
        };
        let verdict = cell(row, "status").and_then(tumult_lake::run_verdict);
        if verdict == Some(RunVerdict::NoEvidence) {
            continue;
        }
        let ok = verdict == Some(RunVerdict::Pass);
        by_name.entry(name.to_string()).or_default().push((ts, ok));
    }
    let mut discovered = 0u64;
    let mut fixed = 0u64;
    for runs in by_name.values() {
        for (i, (_, ok)) in runs.iter().enumerate() {
            if !ok {
                discovered += 1;
                // Fixed = a completed run of the same experiment exists after
                // this failure (later in the period or up to now).
                if runs[i + 1..].iter().any(|(_, ok)| *ok) {
                    fixed += 1;
                }
            }
        }
    }

    let mttr = reader
        .query_json_rows_bound(
            &format!(
                "SELECT {} AS v FROM run_roots s \
                 WHERE s.ts_ns >= {from_ns} AND s.ts_ns < {to_ns}{scope}",
                tumult_lake::mean_recovery_time_sql("s"),
            ),
            binds.params(),
        )
        .map_err(|e| e.to_string())?
        .first()
        .and_then(|r| r.get("v").and_then(serde_json::Value::as_f64));
    Ok((discovered, fixed, mttr))
}
