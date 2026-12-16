//! Proposed SLIs: where a team starts when it does not know where to
//! start. The proposer reads the traffic of the entry operations of each
//! service and proposes, for each busy operation, an availability SLI and
//! a latency SLI with a target the service meets today. A proposal is a
//! draft for a person to review; nothing here saves it.
//!
//! The rules:
//!
//! | Step | Rule |
//! |---|---|
//! | Operations | Each service and environment apart. Health checks and names an SLO file cannot hold are left out. The busiest operations are kept until they carry 90 % of the traffic |
//! | Availability | Good: the status is not an error and the HTTP status, when set, is below 500 |
//! | Latency | Good: the event took at most the lowest threshold that 95 % of the events keep under, the 95th percentile rounded up |
//! | Target | The SLI of the day at the 10th percentile, rounded down to 99.9, 99.5 or 99 %, else to a whole percent. No SLI below 1 % |
//! | Notes | Fewer than 7 days or fewer than 1,000 valid events |

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{
    EventSource, GoodSpec, ObjectiveSpec, SliKind, SliSource, SliSpec, SloDefinition, SloError,
    SloSpec, SLO_ID_MAX_LEN,
};
use crate::types::NfrCriticality;

/// The request-duration histogram of `OpenTelemetry` HTTP servers.
pub const HTTP_SERVER_DURATION: &str = "http.server.request.duration";

/// The HTTP status from which a request failed: a server error.
pub const SERVER_ERROR_STATUS: u16 = 500;

/// The thresholds the latency of spans rounds up to, in milliseconds.
pub const SPAN_THRESHOLDS_MS: [u32; 15] = [
    100, 200, 250, 300, 500, 1_000, 2_000, 2_500, 3_000, 5_000, 10_000, 20_000, 25_000, 30_000,
    50_000,
];

/// The share of the traffic of a service the proposed operations carry, in
/// percent.
const TRAFFIC_PERCENT: u64 = 90;

/// The share of the events a latency threshold keeps under it, in percent.
const LATENCY_PERCENT: u64 = 95;

/// Under this many days of traffic, a proposal says so.
const FEW_DAYS: usize = 7;

/// Under this many valid events, a proposal says so.
const FEW_EVENTS: u64 = 1_000;

/// The window of a proposed SLO, in days.
const WINDOW_DAYS: u32 = 28;

/// The targets a proposal rounds down to, highest first, as exact
/// fractions: parts of a whole.
const STEPS: [(u32, u32); 3] = [(999, 1_000), (995, 1_000), (99, 100)];

/// The words of an operation that name a health check.
const HEALTH_WORDS: [&str; 8] = [
    "health",
    "healthz",
    "healthcheck",
    "livez",
    "readyz",
    "liveness",
    "readiness",
    "ping",
];

/// The traffic of one entry operation of a service, as the lake counts it:
/// what [`propose_slis`] reads.
#[derive(Debug, Clone, PartialEq)]
pub struct OperationTraffic {
    /// The `service.name` of the telemetry.
    pub service: String,
    pub environment: Option<String>,
    /// The `http.route` of the events, else the span name.
    pub operation: String,
    pub source: EventSource,
    /// Whether any event of the operation carried an HTTP status code.
    pub has_http_status: bool,
    /// The events of each UTC day.
    pub days: Vec<TrafficDay>,
}

/// The events of one operation on one UTC day.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrafficDay {
    /// Days since the Unix epoch.
    pub day: i64,
    /// Every event: the valid events of an availability SLI.
    pub events: u64,
    /// The events that did not fail: the status is not an error, and the
    /// HTTP status, when set, is below 500.
    pub available: u64,
    /// The events with a known duration: the valid events of a latency SLI.
    pub timed: u64,
    /// Each threshold the day can tell, in milliseconds, lowest first, with
    /// the timed events that took at most that long. At a threshold the day
    /// does not list, the events of the highest listed one below it count.
    pub within: Vec<(u32, u64)>,
}

/// Why a proposed target rests on thin data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataNote {
    /// The events cover fewer than 7 days.
    FewDays,
    /// Fewer than 1,000 valid events.
    FewEvents,
}

/// The events an SLI counts, in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SliQuery {
    pub good: String,
    pub valid: String,
}

/// A proposed SLI with a suggested target, and the SLO it makes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposedSli {
    pub service: String,
    pub environment: Option<String>,
    pub operation: String,
    pub kind: SliKind,
    /// The latency threshold of a latency SLI.
    pub threshold_ms: Option<u32>,
    pub query: SliQuery,
    pub good_events: u64,
    pub valid_events: u64,
    /// The days with valid events.
    pub days: usize,
    /// The suggested target: a share the service meets today.
    pub target: f64,
    pub notes: Vec<DataNote>,
    /// The proposal as an SLO, for a person to review and save.
    pub slo: SloDefinition,
}

/// Propose SLIs from the traffic of the entry operations of services: for
/// each service and environment, in name order, the busiest operations, and
/// for each an availability SLI and, when a threshold keeps 95 % of the
/// events, a latency SLI. Every proposal has an SLO id of its own.
///
/// # Errors
/// `Invalid` when a proposal breaks a rule of an SLO. The proposer leaves
/// out what an SLO file cannot hold, so this is a fault of the proposer.
pub fn propose_slis(traffic: &[OperationTraffic]) -> Result<Vec<ProposedSli>, SloError> {
    let mut services: BTreeMap<(&str, Option<&str>), Vec<&OperationTraffic>> = BTreeMap::new();
    for operation in traffic.iter().filter(|t| can_propose(t)) {
        services
            .entry((&operation.service, operation.environment.as_deref()))
            .or_default()
            .push(operation);
    }
    let mut ids = BTreeSet::new();
    let mut proposals = Vec::new();
    for operations in services.into_values() {
        for operation in busiest(operations) {
            proposals.extend(availability(operation, &mut ids)?);
            proposals.extend(latency(operation, &mut ids)?);
        }
    }
    Ok(proposals)
}

/// Whether an SLO file can name `text`: not blank, no space at either end.
fn writable(text: &str) -> bool {
    !text.trim().is_empty() && text.trim() == text
}

/// Whether `operation` names a health check: one of its words is a word
/// of [`HEALTH_WORDS`], in any case.
fn is_health_check(operation: &str) -> bool {
    operation
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| HEALTH_WORDS.iter().any(|h| word.eq_ignore_ascii_case(h)))
}

fn can_propose(traffic: &OperationTraffic) -> bool {
    writable(&traffic.service)
        && traffic.environment.as_deref().is_none_or(writable)
        && writable(&traffic.operation)
        && !is_health_check(&traffic.operation)
}

/// Whether `part` is at least `percent` % of `whole`.
fn share_reaches(part: u64, whole: u64, percent: u64) -> bool {
    u128::from(part) * 100 >= u128::from(whole) * u128::from(percent)
}

fn events(traffic: &OperationTraffic) -> u64 {
    traffic.days.iter().map(|d| d.events).sum()
}

/// The busiest operations, until they carry [`TRAFFIC_PERCENT`] of the
/// events; equal ones in name order.
fn busiest(mut operations: Vec<&OperationTraffic>) -> Vec<&OperationTraffic> {
    operations.sort_by(|a, b| {
        events(b)
            .cmp(&events(a))
            .then_with(|| a.operation.cmp(&b.operation))
    });
    let total: u64 = operations.iter().map(|t| events(t)).sum();
    let mut carried = 0;
    let mut kept = Vec::new();
    for operation in operations {
        if share_reaches(carried, total, TRAFFIC_PERCENT) {
            break;
        }
        carried += events(operation);
        kept.push(operation);
    }
    kept
}

/// The ratio `good / valid` of two days, compared exactly.
fn by_ratio((good_a, valid_a): (u64, u64), (good_b, valid_b): (u64, u64)) -> std::cmp::Ordering {
    (u128::from(good_a) * u128::from(valid_b)).cmp(&(u128::from(good_b) * u128::from(valid_a)))
}

/// The target of an SLI whose days are `days`, as `(good, valid)`: the SLI
/// of the day at the 10th percentile (nearest rank), rounded down to a
/// step, else to a whole percent. `None` with no valid event, or below 1 %.
fn suggested_target(days: &[(u64, u64)]) -> Option<f64> {
    let mut daily: Vec<(u64, u64)> = days.iter().copied().filter(|d| d.1 > 0).collect();
    daily.sort_by(|a, b| by_ratio(*a, *b));
    let (good, valid) = *daily.get(daily.len().div_ceil(10).checked_sub(1)?)?;
    let reaches = |(parts, of): (u32, u32)| {
        u128::from(good) * u128::from(of) >= u128::from(valid) * u128::from(parts)
    };
    if let Some((parts, of)) = STEPS.into_iter().find(|step| reaches(*step)) {
        return Some(f64::from(parts) / f64::from(of));
    }
    let percent = u32::try_from(u128::from(good) * 100 / u128::from(valid)).ok()?;
    (percent >= 1).then(|| f64::from(percent) / 100.0)
}

/// The notes of an SLI of `valid` events over `days` days.
fn notes(days: usize, valid: u64) -> Vec<DataNote> {
    let mut notes = Vec::new();
    if days < FEW_DAYS {
        notes.push(DataNote::FewDays);
    }
    if valid < FEW_EVENTS {
        notes.push(DataNote::FewEvents);
    }
    notes
}

/// The availability SLI of `traffic`, unless it fails nearly every event.
fn availability(
    traffic: &OperationTraffic,
    ids: &mut BTreeSet<String>,
) -> Result<Option<ProposedSli>, SloError> {
    let days: Vec<(u64, u64)> = traffic
        .days
        .iter()
        .map(|d| (d.available, d.events))
        .collect();
    let Some(target) = suggested_target(&days) else {
        return Ok(None);
    };
    let metric = matches!(traffic.source, EventSource::Metric { .. });
    let http_status_below = (metric || traffic.has_http_status).then_some(SERVER_ERROR_STATUS);
    let good = GoodSpec {
        http_status_below,
        threshold_ms: None,
    };
    let rule = match (metric, http_status_below) {
        (true, _) => " whose HTTP status is below 500",
        (false, Some(_)) => {
            " whose status is not Error and whose HTTP status, when set, is below 500"
        }
        (false, None) => " whose status is not Error",
    };
    let proposal = Draft {
        traffic,
        kind: SliKind::Availability,
        good,
        rule: rule.to_string(),
        name: format!("{} availability", traffic.operation),
        days,
        target,
    };
    proposal.into_proposal(ids).map(Some)
}

/// The lowest threshold of `traffic` that [`LATENCY_PERCENT`] of its timed
/// events keep under, with the events within it on each day.
fn latency_threshold(traffic: &OperationTraffic) -> Option<(u32, Vec<(u64, u64)>)> {
    let timed: u64 = traffic.days.iter().map(|d| d.timed).sum();
    let thresholds: BTreeSet<u32> = traffic
        .days
        .iter()
        .flat_map(|d| d.within.iter().map(|(ms, _)| *ms))
        .collect();
    thresholds.into_iter().find_map(|ms| {
        let days: Vec<(u64, u64)> = traffic
            .days
            .iter()
            .map(|d| (within(d, ms), d.timed))
            .collect();
        let good = days.iter().map(|d| d.0).sum();
        share_reaches(good, timed, LATENCY_PERCENT).then_some((ms, days))
    })
}

/// The timed events of `day` that took at most `ms`: those of the highest
/// threshold it lists at or below `ms`.
fn within(day: &TrafficDay, ms: u32) -> u64 {
    day.within
        .iter()
        .take_while(|(listed, _)| *listed <= ms)
        .last()
        .map_or(0, |(_, events)| *events)
}

/// The latency SLI of `traffic`, when a threshold keeps 95 % of its
/// events.
fn latency(
    traffic: &OperationTraffic,
    ids: &mut BTreeSet<String>,
) -> Result<Option<ProposedSli>, SloError> {
    let Some((ms, days)) = latency_threshold(traffic) else {
        return Ok(None);
    };
    let Some(target) = suggested_target(&days) else {
        return Ok(None);
    };
    let rule = match traffic.source {
        EventSource::Spans => format!(" that took at most {ms} ms"),
        EventSource::Metric { .. } => format!(" in the buckets up to {ms} ms"),
    };
    let proposal = Draft {
        traffic,
        kind: SliKind::Latency,
        good: GoodSpec {
            http_status_below: None,
            threshold_ms: Some(ms),
        },
        rule,
        name: format!("{} latency at most {ms} ms", traffic.operation),
        days,
        target,
    };
    proposal.into_proposal(ids).map(Some)
}

/// What a proposal is made from.
struct Draft<'a> {
    traffic: &'a OperationTraffic,
    kind: SliKind,
    good: GoodSpec,
    /// What makes an event good, in words, after the valid events.
    rule: String,
    name: String,
    /// `(good, valid)` of each day.
    days: Vec<(u64, u64)>,
    target: f64,
}

impl Draft<'_> {
    fn into_proposal(self, ids: &mut BTreeSet<String>) -> Result<ProposedSli, SloError> {
        let traffic = self.traffic;
        let (source, metric) = match &traffic.source {
            EventSource::Spans => (SliSource::Spans, None),
            EventSource::Metric { name } => (SliSource::Metric, Some(name.clone())),
        };
        let slo = SloDefinition::try_from(SloSpec {
            id: unique_id(traffic, self.kind, ids),
            name: self.name,
            service: traffic.service.clone(),
            environment: traffic.environment.clone(),
            function: None,
            journey: None,
            sli: SliSpec {
                kind: self.kind,
                source,
                metric,
                operations: vec![traffic.operation.clone()],
                good: self.good,
            },
            objective: ObjectiveSpec {
                target: self.target,
                window_days: WINDOW_DAYS,
            },
            criticality: NfrCriticality::default(),
            alerting: Vec::new(),
            policy: None,
        })?;
        let valid_query = valid_events(traffic);
        let good_events = self.days.iter().map(|d| d.0).sum();
        let valid_events = self.days.iter().map(|d| d.1).sum();
        let days = self.days.iter().filter(|d| d.1 > 0).count();
        Ok(ProposedSli {
            service: traffic.service.clone(),
            environment: traffic.environment.clone(),
            operation: traffic.operation.clone(),
            kind: self.kind,
            threshold_ms: self.good.threshold_ms,
            query: SliQuery {
                good: format!("{valid_query}{}", self.rule),
                valid: valid_query,
            },
            good_events,
            valid_events,
            days,
            target: self.target,
            notes: notes(days, valid_events),
            slo,
        })
    }
}

/// The valid events of `traffic`, in words.
fn valid_events(traffic: &OperationTraffic) -> String {
    let service = &traffic.service;
    let environment = traffic
        .environment
        .as_ref()
        .map_or_else(String::new, |e| format!(" in environment \"{e}\""));
    let operation = &traffic.operation;
    match &traffic.source {
        EventSource::Spans => format!(
            "entry spans of service \"{service}\"{environment} with operation \"{operation}\""
        ),
        EventSource::Metric { name } => format!(
            "requests of histogram \"{name}\" of service \"{service}\"{environment} \
             with http.route \"{operation}\""
        ),
    }
}

/// The words of `text` in lower case, joined by `-`: letters and digits of
/// ASCII only.
fn slug(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

/// `slug` cut to at most `max` bytes, with no `-` at its end.
fn cut(slug: &str, max: usize) -> &str {
    slug.get(..max).unwrap_or(slug).trim_end_matches('-')
}

/// An SLO id for the SLI of `kind` of `traffic` that `ids` does not hold
/// yet, kept in `ids`: the service, the environment and the operation,
/// cut to fit, then a number when another proposal has the id, then the
/// kind.
fn unique_id(traffic: &OperationTraffic, kind: SliKind, ids: &mut BTreeSet<String>) -> String {
    let words = [
        traffic.service.as_str(),
        traffic.environment.as_deref().unwrap_or_default(),
        traffic.operation.as_str(),
    ];
    let mut base = slug(&words.join(" "));
    if !base.starts_with(|c: char| c.is_ascii_lowercase()) {
        base = format!("slo-{base}");
    }
    let kind = match kind {
        SliKind::Availability => "availability",
        SliKind::Latency => "latency",
    };
    // Each number gives another id, so one of these is free.
    let id = (1..=ids.len() + 1)
        .map(|number| numbered(&base, kind, number))
        .find(|id| !ids.contains(id))
        .unwrap_or_default();
    ids.insert(id.clone());
    id
}

/// `base` cut to fit, then `-<number>` from the second on, then `-<kind>`.
fn numbered(base: &str, kind: &str, number: usize) -> String {
    let tag = if number == 1 {
        format!("-{kind}")
    } else {
        format!("-{number}-{kind}")
    };
    format!("{}{tag}", cut(base, SLO_ID_MAX_LEN - tag.len()))
}
