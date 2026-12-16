//! `slo` subcommand: check an SLO against the events of one run, ask the
//! daemon to propose SLIs, or write an SLO as `OpenSLO` and read one back.
//!
//! `check` reads an SLO file and a journal, and judges the target of the
//! SLO on the probe samples of the run, with the test advice of those
//! events. It opens no lake and needs no daemon. A run lasts minutes and an
//! SLO weeks, so the check says what the run did to the SLO; it does not
//! say the SLO is met over its window.
//!
//! `at_start.rs` reads the test advice of the SLOs a run names when the
//! run starts, for its journal: from the daemon of `TUMULT_DAEMON_URL`,
//! else from the lake.
//!
//! `suggest` asks the daemon for the SLIs it proposes, in `suggest.rs`.
//! `export` and `import` convert files, in `openslo.rs`.

use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use tumult_core::journal::read_journal;
use tumult_core::slo::{
    advice_json, evaluate, metrics_naming, probes_to_read, run_events, window_advice, AlertReading,
    Burn, SliKind, SloDefinition, SloEvaluation, TestAdvice,
};

mod at_start;
mod openslo;
mod suggest;

pub(crate) use at_start::advice_at_start;
pub use openslo::{cmd_slo_export, cmd_slo_import};
pub use suggest::cmd_slo_suggest;

/// The exit code of a run whose events miss the target.
pub const EXIT_MISSED: i32 = 1;
/// The exit code of a run with no event to judge.
pub const EXIT_NOTHING_TO_JUDGE: i32 = 4;

/// The check did not pass: the events of the run missed the target, or
/// there was no event to judge. The output of the command already says
/// which.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("SLO {slo_id}: {reason}")]
pub struct SloCheckFailed {
    pub slo_id: String,
    pub reason: &'static str,
    /// What the process exits with.
    pub code: i32,
}

/// `slo check`: judge the SLO in the file `slo_path` on the probe samples
/// of the journal `journal_path`, read by the rule of a run that names the
/// SLO (`probes_to_read`). With `probes`, the samples of those probes are
/// read; without, those the objectives of the run that name the SLO
/// measure; without those, those of the probes the operations of the SLO
/// name, or every sample when it names none.
///
/// # Errors
///
/// Returns an error when a file cannot be read or is not valid, and a
/// [`SloCheckFailed`] when the events miss the target or there are none.
pub fn cmd_slo_check(
    slo_path: &Path,
    journal_path: &Path,
    probes: &[String],
    json: bool,
) -> Result<()> {
    let text = std::fs::read_to_string(slo_path)
        .with_context(|| format!("cannot read the SLO file {}", slo_path.display()))?;
    let slo = SloDefinition::from_yaml(&text)
        .map_err(|e| anyhow!("{} is not valid: {e}", slo_path.display()))?;
    let journal = read_journal(journal_path)
        .with_context(|| format!("cannot read the journal {}", journal_path.display()))?;
    let read = probes_to_read(probes, metrics_naming(&journal, slo.id()));
    let events = run_events(&journal, slo.sli(), &read);
    let found = evaluate(&slo, &events.series, events.end_ns);
    let advice = window_advice(&found, &slo.policy());
    if json {
        let check = check_json(&slo, &events.probes, &found, advice.as_ref());
        crate::outln!("{}", serde_json::to_string_pretty(&check)?);
        return verdict(&slo, found.met);
    }
    crate::outln!("{}", slo_line(&slo));
    let Some(attained) = found.attainment else {
        let asked = if read.is_empty() {
            slo.sli().operations()
        } else {
            &read
        };
        crate::outln!("{}", nothing_to_judge(asked, &journal));
        return verdict(&slo, None);
    };
    crate::outln!(
        "Read {} samples of the probes {}",
        found.counts.valid(),
        events.probes.join(", ")
    );
    crate::outln!(
        "Attainment: {} ({} good of {})",
        percent(attained),
        found.counts.good(),
        found.counts.valid()
    );
    crate::outln!(
        "Error budget left: {}",
        percent(found.budget_left.unwrap_or_default())
    );
    crate::outln!("Burn rate: {}", burn_text(found.burn));
    if let Some(advice) = &advice {
        crate::outln!("Test advice: {}. {}", advice.band.as_str(), advice.reason);
    }
    for alert in &found.alerts {
        crate::outln!("{}", alert_line(alert));
    }
    if found.met == Some(true) {
        crate::outln!(
            "Target met by this run: {} is at or above {}",
            percent(attained),
            percent(slo.target())
        );
        return Ok(());
    }
    crate::outln!(
        "Target missed by this run: {} is below {}",
        percent(attained),
        percent(slo.target())
    );
    verdict(&slo, found.met)
}

/// Whether the check passed, by whether the events met the target: `None`
/// when there was no event to judge.
fn verdict(slo: &SloDefinition, met: Option<bool>) -> Result<()> {
    match met {
        Some(true) => Ok(()),
        Some(false) => Err(failed(slo, "the run missed the target", EXIT_MISSED)),
        None => Err(failed(
            slo,
            "the run has no sample of the probes the SLO reads",
            EXIT_NOTHING_TO_JUDGE,
        )),
    }
}

/// The check as one JSON object: the events read, how they stand against
/// the SLO, each alert and the test advice.
fn check_json(
    slo: &SloDefinition,
    probes: &[String],
    found: &SloEvaluation,
    advice: Option<&TestAdvice>,
) -> serde_json::Value {
    let alerts: Vec<serde_json::Value> = found
        .alerts
        .iter()
        .map(|alert| {
            serde_json::json!({
                "name": alert.name,
                "burn_rate": alert.burn_rate,
                "firing": alert.firing,
            })
        })
        .collect();
    serde_json::json!({
        "slo_id": slo.id(),
        "target": slo.target(),
        "window_days": slo.window_days(),
        "probes": probes,
        "good": found.counts.good(),
        "valid": found.counts.valid(),
        "attainment": found.attainment,
        "budget_left": found.budget_left,
        "burn_rate": match found.burn {
            Burn::Rate(rate) => Some(rate),
            Burn::NoEvents | Burn::TooShort => None,
        },
        "met": found.met,
        "alerts": alerts,
        "test_advice": advice_json(advice),
    })
}

fn failed(slo: &SloDefinition, reason: &'static str, code: i32) -> anyhow::Error {
    SloCheckFailed {
        slo_id: slo.id().to_string(),
        reason,
        code,
    }
    .into()
}

fn slo_line(slo: &SloDefinition) -> String {
    let kind = match slo.sli().kind() {
        SliKind::Availability => "availability",
        SliKind::Latency => "latency",
    };
    format!(
        "SLO {}: {kind}, target {} over {} days",
        slo.id(),
        percent(slo.target()),
        slo.window_days()
    )
}

/// The probes of the samples of `journal`, each once.
fn probe_names(journal: &tumult_core::types::Journal) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for sample in &journal.probe_samples {
        if !names.contains(&sample.probe) {
            names.push(sample.probe.clone());
        }
    }
    names
}

/// Why the run has nothing to judge: it has no probe sample at all, or no
/// sample of the probes `asked`.
fn nothing_to_judge(asked: &[String], journal: &tumult_core::types::Journal) -> String {
    let names = probe_names(journal);
    if names.is_empty() {
        return "The run has no probe sample.".to_string();
    }
    format!(
        "No sample of the probes {} in the run. Its probes: {}. Name the probes to read with --probe.",
        asked.join(", "),
        names.join(", ")
    )
}

/// A number of at least 0, with at most two decimals and no trailing
/// zeros.
fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A share from 0 to 1 as a percentage.
fn percent(share: f64) -> String {
    format!("{} %", number(share * 100.0))
}

fn burn_text(burn: Burn) -> String {
    match burn {
        Burn::Rate(rate) => number(rate),
        Burn::NoEvents => "no events".to_string(),
        Burn::TooShort => "not readable".to_string(),
    }
}

/// A window in its largest whole unit, as an SLO file writes it.
fn window_text(window: Duration) -> String {
    let minutes = window.as_secs() / 60;
    if minutes.is_multiple_of(1_440) {
        return format!("{}d", minutes / 1_440);
    }
    if minutes.is_multiple_of(60) {
        return format!("{}h", minutes / 60);
    }
    format!("{minutes}m")
}

fn alert_line(alert: &AlertReading) -> String {
    let state = match alert.firing {
        Some(true) => "firing",
        Some(false) => "not firing",
        None => "not readable",
    };
    format!(
        "Alert {}: burn rate {} over the last {} and {} over the last {}, fires at {}: {state}",
        alert.name,
        burn_text(alert.long),
        window_text(alert.long_window),
        burn_text(alert.short),
        window_text(alert.short_window),
        number(alert.burn_rate)
    )
}
