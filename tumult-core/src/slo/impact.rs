//! What a run did to the SLOs its objectives name: the `slo_impacts`
//! block of its journal.
//!
//! An objective names an SLO with `slo: <id>`. A run of it needs the SLO,
//! and refuses to start without it ([`check_named`]). When the run ends,
//! [`run_impacts`] reads the probe samples of the run as the events of each
//! SLO named, one [`SloImpact`] for each SLO:
//!
//! | Field | How |
//! |---|---|
//! | `bad_events`, `valid_events` | One event for each sample read, good or bad by the SLI |
//! | `burn_rate` | (bad / valid) / (1 - target) over the run |
//! | `budget_burned` | The share of the error budget of one window the run spent: the burn rate times the time the events cover, over the window |
//! | `downtime_seen_s` | From the outage seen to the recovery seen (Art. 3(2) of RTS 2024/1772). An outage is the first bad event to the first good one after the last bad one, when its share of bad events is above what the target allows |
//! | `rts` | The outage read against the RTS 2024/1772 preset ([`read_rts`](super::read_rts)) |
//!
//! The samples read are those of the probes the metrics of the objectives
//! name (`probe.<name>.*`); without any, those the SLO names; without
//! those either, every sample. `tumult slo check` reads a journal by the
//! same rule ([`probes_to_read`](super::probes_to_read)). A run lasts
//! minutes and an SLO weeks, so a run never says an SLO is met: it says
//! what the run cost.

// Event counts are far below 2^53 in practice; above it a share is still
// a share, only less precise.
#![allow(clippy::cast_precision_loss)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::advice::TestAdvice;
use super::evaluate::{evaluate, Burn, Slice};
use super::events::{probes_to_read, run_events};
use super::rts::{read_rts, supports_critical_functions, Outage, RtsReading, TIME_TO_ACT_S};
use super::SloDefinition;
use crate::types::{Journal, NfrObjective};

/// Nanoseconds in a second.
const SECOND_NS: f64 = 1_000_000_000.0;

/// What a run did to one SLO its objectives name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SloImpact {
    pub slo_id: String,
    /// The objectives of the run that name the SLO, in the order of the
    /// definition.
    pub objectives: Vec<String>,
    /// The target of the SLO the run was read against.
    pub target: f64,
    /// The window of the SLO, in days.
    pub window_days: u32,
    /// The probes whose samples were read, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<String>,
    pub valid_events: u64,
    pub bad_events: u64,
    /// How many times as fast as the target allows the run spent the error
    /// budget. `None` without an event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burn_rate: Option<f64>,
    /// The share of the error budget of one window the run spent, from 0.
    /// Above 1 when the run alone spent more than a window allows. `None`
    /// without an event, and when the events cover no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_burned: Option<f64>,
    /// How long the service was down, as the events saw it: 0 when they saw
    /// no outage. `None` without an event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downtime_seen_s: Option<f64>,
    /// Whether the events saw the service back after the outage. `None`
    /// when they saw no outage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovered: Option<bool>,
    /// The outage read against the RTS 2024/1772 preset. `None` when the
    /// events saw no outage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rts: Option<RtsReading>,
    /// The test advice of the SLO when the run started, read from its
    /// window: why the test ran then. `None` when the run could not read
    /// the budget of the SLO, and in a journal written before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice_at_start: Option<TestAdvice>,
}

/// Note on each impact of `impacts` the advice its SLO had when the run
/// started, from `advice` by SLO id. An SLO without advice keeps none.
pub fn note_advice_at_start(impacts: &mut [SloImpact], advice: &BTreeMap<String, TestAdvice>) {
    for impact in impacts {
        impact.advice_at_start = advice.get(&impact.slo_id).cloned();
    }
}

/// An objective names an SLO the run was not given.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("objective {objective} names the SLO {slo}, and the run has no SLO of that id")]
pub struct UnknownSlo {
    /// The place of the objective in the `nfr` list.
    pub index: usize,
    pub objective: String,
    pub slo: String,
}

impl UnknownSlo {
    /// The same refusal with the objective and the SLO as `experiment`
    /// writes them at the same place: given the experiment as written, it
    /// holds no value that was filled in.
    #[must_use]
    pub fn as_in(&self, experiment: &crate::types::Experiment) -> Self {
        let written = experiment.nfr.get(self.index);
        Self {
            index: self.index,
            objective: written.map_or_else(
                || format!("{}", self.index + 1),
                |objective| objective.id.clone(),
            ),
            slo: written
                .and_then(|objective| objective.slo.clone())
                .unwrap_or_default(),
        }
    }
}

/// Check that every SLO the `objectives` name is one of `slos`.
///
/// # Errors
/// [`UnknownSlo`] for the first objective that names an SLO not in `slos`.
pub fn check_named(objectives: &[NfrObjective], slos: &[SloDefinition]) -> Result<(), UnknownSlo> {
    for (index, objective) in objectives.iter().enumerate() {
        let Some(slo) = &objective.slo else {
            continue;
        };
        if !slos.iter().any(|known| known.id() == slo) {
            return Err(UnknownSlo {
                index,
                objective: objective.id.clone(),
                slo: slo.clone(),
            });
        }
    }
    Ok(())
}

/// What the run of `journal` did to each SLO of `slos` that its
/// `objectives` name, in the order they are first named. An SLO that is not
/// in `slos` is left out: [`check_named`] refuses such a run before it
/// starts.
#[must_use]
pub fn run_impacts(
    journal: &Journal,
    objectives: &[NfrObjective],
    slos: &[SloDefinition],
) -> Vec<SloImpact> {
    named_slos(objectives)
        .into_iter()
        .filter_map(|id| slos.iter().find(|slo| slo.id() == id))
        .map(|slo| impact(journal, objectives, slo))
        .collect()
}

/// The SLOs that `objectives` name, each once, in the order they are first
/// named.
#[must_use]
pub fn named_slos(objectives: &[NfrObjective]) -> Vec<&str> {
    let mut named: Vec<&str> = Vec::new();
    for slo in objectives.iter().filter_map(|o| o.slo.as_deref()) {
        if !named.contains(&slo) {
            named.push(slo);
        }
    }
    named
}

fn impact(journal: &Journal, objectives: &[NfrObjective], slo: &SloDefinition) -> SloImpact {
    let naming: Vec<&NfrObjective> = objectives
        .iter()
        .filter(|o| o.slo.as_deref() == Some(slo.id()))
        .collect();
    let probes = probes_to_read(&[], naming.iter().map(|o| o.metric.as_str()));
    let events = run_events(journal, slo.sli(), &probes);
    let found = evaluate(slo, &events.series, events.end_ns);
    let valid = found.counts.valid();
    let burn_rate = match found.burn {
        Burn::Rate(rate) => Some(rate),
        Burn::NoEvents | Burn::TooShort => None,
    };
    let window_s = f64::from(slo.window_days()) * 86_400.0;
    let covered_s = found.covered.as_secs_f64();
    let budget_burned = burn_rate
        .filter(|_| covered_s > 0.0)
        .map(|rate| rate * covered_s / window_s);
    let outage = outage(events.series.slices(), events.end_ns, slo.target());
    let downtime_seen_s = (valid > 0).then(|| outage.as_ref().map_or(0.0, Seen::downtime_s));
    SloImpact {
        slo_id: slo.id().to_string(),
        objectives: naming.iter().map(|o| o.id.clone()).collect(),
        target: slo.target(),
        window_days: slo.window_days(),
        probes: events.probes,
        valid_events: valid,
        bad_events: found.counts.bad(),
        burn_rate,
        budget_burned,
        downtime_seen_s,
        recovered: outage.as_ref().map(|seen| seen.recovered),
        rts: outage.map(|seen| rts_reading(journal, slo, &seen)),
        advice_at_start: None,
    }
}

/// An outage the events saw.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    started_ns: i64,
    /// The first good event after the last bad one, or the end of the
    /// events when none came.
    ended_ns: i64,
    recovered: bool,
    /// The share of bad events from the start of the outage to the
    /// recovery.
    bad_share: f64,
}

impl Seen {
    fn downtime_s(&self) -> f64 {
        (self.ended_ns - self.started_ns) as f64 / SECOND_NS
    }
}

/// The outage the events `slices` saw, read in time order: from the first
/// bad event to the first good one after the last bad one, or to `end_ns`
/// when none came. `None` when no event was bad, or when the share of bad
/// events of that time is no more than the target allows: a partial outage
/// is one above the error budget.
fn outage(slices: &[Slice], end_ns: i64, target: f64) -> Option<Seen> {
    let mut events: Vec<&Slice> = slices.iter().collect();
    events.sort_by_key(|slice| slice.start_ns);
    let is_bad = |slice: &&Slice| slice.counts.bad() > 0;
    let first = events.iter().position(is_bad)?;
    let last = events.iter().rposition(is_bad)?;
    let during = &events[first..=last];
    let valid: u64 = during.iter().map(|slice| slice.counts.valid()).sum();
    let bad: u64 = during.iter().map(|slice| slice.counts.bad()).sum();
    let bad_share = bad as f64 / valid as f64;
    if bad_share <= 1.0 - target {
        return None;
    }
    let back = events.get(last + 1);
    Some(Seen {
        started_ns: events[first].start_ns,
        ended_ns: back.map_or(end_ns, |slice| slice.start_ns),
        recovered: back.is_some(),
        bad_share,
    })
}

/// When the first alert of `slo` would fire on an outage that spends its
/// budget at `burn_rate` from its start, and its name. An alert fires when
/// both of its windows burn at its rate: the long window gets there after
/// its rate times its length over `burn_rate`, and the short one sooner.
/// `None` when no alert has a rate at or below `burn_rate`.
fn time_to_detect(slo: &SloDefinition, burn_rate: f64) -> Option<(f64, String)> {
    slo.alerting()
        .iter()
        .filter(|alert| burn_rate >= alert.burn_rate())
        .map(|alert| {
            let seconds = alert.burn_rate() * alert.long().as_secs_f64() / burn_rate;
            (seconds, alert.name().to_string())
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn rts_reading(journal: &Journal, slo: &SloDefinition, seen: &Seen) -> RtsReading {
    let criticality = journal
        .target
        .as_ref()
        .and_then(|target| target.criticality.as_deref());
    read_rts(&Outage {
        critical_service: supports_critical_functions(criticality),
        detected: time_to_detect(slo, seen.bad_share / (1.0 - slo.target())),
        time_to_act_s: TIME_TO_ACT_S,
        time_to_recover_s: seen.downtime_s(),
    })
}
