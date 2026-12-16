//! Service level objectives: a target for a service that a team defines
//! once, and that runs, labs and the DORA rows can share.
//!
//! An SLO names a service, an SLI and a target over a rolling window. The
//! SLI is a ratio: the good events over the valid events of the service. An
//! availability SLI counts an event good when it did not fail; a latency SLI
//! counts it good when it took at most a threshold. The error budget is the
//! share of events that may be bad: 1 minus the target.
//!
//! The file a team writes:
//!
//! ```yaml
//! id: orders-availability     # lower-case groups joined by '-', at most 63 characters
//! name: Orders answer
//! service: demo-app           # the service.name of the telemetry
//! environment: demo           # optional
//! function: cif-0042          # optional: the ict.entity.id of the function it serves
//! journey: place an order     # optional: the user journey it stands for
//! sli:
//!   kind: availability        # availability | latency
//!   source: spans             # spans | metric
//!   metric: http.server.request.duration  # with source: metric only
//!   operations: [GET /orders] # http.route, else the span name; none means every one
//!   good:
//!     http_status_below: 500  # availability: 101 to 599; required over a metric
//!     threshold_ms: 300       # latency only, and required there: at least 1
//! objective:
//!   target: 0.995             # above 0 and below 1
//!   window_days: 28           # 1 to 90
//! criticality: major          # blocking | major (default) | minor
//! alerting:                   # optional burn-rate alerts
//!   - name: page
//!     long: 1h                # whole minutes (m), hours (h) or days (d)
//!     short: 5m               # shorter than long; long fits in the window
//!     burn_rate: 14.4         # above 0, at most 1 / (1 - target)
//! policy:                     # optional: where the bands of the test advice start
//!   room_budget_left: 0.5     # room from this budget left, at most care_burn_rate
//!   protect_budget_left: 0.2  # protect under this budget left; below room_budget_left
//!   care_burn_rate: 1         # care over this burn rate
//!   freeze_burn_rate: 14.4    # freeze from this burn rate; above care_burn_rate
//!   freeze_holds: false       # the daemon holds a scheduled or autopilot run in freeze
//! ```
//!
//! [`SloSpec`](crate::slo::SloSpec) is the file as written.
//! [`SloDefinition`](crate::slo::SloDefinition) is the checked form: it is
//! made only from a spec that keeps every rule, so a value of it is always a
//! valid SLO. An unknown key is refused when the file is read.
//! `SloDefinition::to_openslo` and `SloDefinition::from_openslo` convert the
//! part of `OpenSLO` v1 that Tumult supports.
//!
//! [`evaluate`](crate::slo::evaluate()) tells how an SLO stands from counts
//! of its good and valid events: the attainment, the error budget left and
//! the burn rates. The counts come from the days the lake keeps, or from
//! the probe samples of a run ([`run_events`](crate::slo::run_events)).
//!
//! An objective of an experiment names an SLO with `slo: <id>`.
//! [`run_impacts`](crate::slo::run_impacts) says what a run did to each SLO
//! named: the error budget it burned and the outage it saw, read against
//! the RTS 2024/1772 preset ([`RTS_2024_1772`](crate::slo::RTS_2024_1772)).
//!
//! [`propose_slis`](crate::slo::propose_slis) proposes SLIs from the
//! traffic of the entry operations of each service, each as an SLO for a
//! person to review.
//!
//! [`test_advice`](crate::slo::test_advice) reads the budget left and the
//! burn rate of an SLO as test advice: room, care, protect or freeze, with
//! the thresholds of its `policy` block.

mod advice;
mod evaluate;
mod events;
mod impact;
mod openslo;
mod rts;
mod rules;
mod suggest;

pub use self::suggest::{
    propose_slis, DataNote, OperationTraffic, ProposedSli, SliQuery, TrafficDay,
    HTTP_SERVER_DURATION, SERVER_ERROR_STATUS, SPAN_THRESHOLDS_MS,
};

pub use self::advice::{
    advice_json, no_advice_json, test_advice, window_advice, TestAdvice, TestBand, TestPolicy,
    NO_ADVICE, RETIRED_NO_ADVICE,
};
pub use self::evaluate::{
    attainment, budget_left, burn_rate, evaluate, AlertReading, Burn, CountSeries, EventCounts,
    Slice, SloEvaluation, Window,
};
pub use self::events::{metrics_naming, probes_to_read, run_events, HistogramPoint, RunEvents};
pub use self::impact::{
    check_named, named_slos, note_advice_at_start, run_impacts, SloImpact, UnknownSlo,
};
pub use self::rts::{
    read_rts, supports_critical_functions, IncidentTime, Limb, LimbReading, Outage, RtsReading,
    RTS_2024_1772, TIME_TO_ACT_S,
};

use std::num::NonZeroU32;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use self::rules::{
    build_alerts, build_sli, check_function, check_id, check_objective, check_optional_text,
    check_policy, check_text, window_text,
};
use crate::types::NfrCriticality;

/// Longest accepted SLO id, in bytes. An id is also a valid `OpenSLO` name.
pub const SLO_ID_MAX_LEN: usize = 63;

/// Longest accepted SLO window, in days.
pub const WINDOW_DAYS_MAX: u32 = 90;

/// Why an SLO file was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SloError {
    /// The text is not an SLO file: not YAML, an unknown or missing key, or
    /// a value of the wrong type.
    #[error("cannot read the SLO file: {0}")]
    Yaml(String),
    /// The SLO breaks a rule. The message starts with the field.
    #[error("invalid SLO: {0}")]
    Invalid(String),
    /// An `OpenSLO` file uses a part that Tumult does not support.
    #[error("unsupported OpenSLO: {0}")]
    Unsupported(String),
}

// ── The file as written ──────────────────────────────────────

/// An SLO as written in its file. Turn it into a [`SloDefinition`] to check it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SloSpec {
    pub id: String,
    pub name: String,
    pub service: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey: Option<String>,
    pub sli: SliSpec,
    pub objective: ObjectiveSpec,
    #[serde(default)]
    pub criticality: NfrCriticality,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerting: Vec<AlertSpec>,
    /// The thresholds of the test advice. Without it, the defaults; it is
    /// written only when the file sets it, so a stored SLO keeps its text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<TestPolicy>,
}

/// What an SLI measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SliKind {
    /// Good events did not fail.
    Availability,
    /// Good events took at most a threshold.
    Latency,
}

/// Where the events of an SLI come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SliSource {
    /// The entry spans of the service.
    Spans,
    /// A request-duration histogram, named by `metric`.
    Metric,
}

/// The `sli` block of an SLO file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SliSpec {
    pub kind: SliKind,
    pub source: SliSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<String>,
    #[serde(default, skip_serializing_if = "GoodSpec::is_empty")]
    pub good: GoodSpec,
}

/// The `sli.good` block: the rule that makes an event good.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status_below: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_ms: Option<u32>,
}

impl GoodSpec {
    fn is_empty(&self) -> bool {
        self.http_status_below.is_none() && self.threshold_ms.is_none()
    }
}

/// The `objective` block of an SLO file.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectiveSpec {
    /// Share of valid events that must be good.
    pub target: f64,
    /// Length of the rolling window, in days.
    pub window_days: u32,
}

/// One burn-rate alert of an SLO file. The windows are text such as `5m`,
/// `1h` or `3d`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertSpec {
    pub name: String,
    pub long: String,
    pub short: String,
    pub burn_rate: f64,
}

// ── The checked form ─────────────────────────────────────────

/// Where the events of a checked SLI come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventSource {
    /// The entry spans of the service.
    Spans,
    /// A request-duration histogram.
    Metric { name: String },
}

/// The rule that makes an event of a checked SLI good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoodEvents {
    /// Availability: the span status is not an error and, when a bound is
    /// set and the event has an HTTP status code, the code is below it.
    Available { http_status_below: Option<u16> },
    /// Latency: the event took at most this many milliseconds.
    FastEnough { threshold_ms: NonZeroU32 },
}

/// A checked SLI: good events over valid events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sli {
    source: EventSource,
    operations: Vec<String>,
    good: GoodEvents,
}

impl Sli {
    /// What the SLI measures, from its rule.
    #[must_use]
    pub fn kind(&self) -> SliKind {
        match self.good {
            GoodEvents::Available { .. } => SliKind::Availability,
            GoodEvents::FastEnough { .. } => SliKind::Latency,
        }
    }

    #[must_use]
    pub fn source(&self) -> &EventSource {
        &self.source
    }

    /// The operations the SLI reads: `http.route`, else the span name.
    /// Empty means every entry operation of the service.
    #[must_use]
    pub fn operations(&self) -> &[String] {
        &self.operations
    }

    #[must_use]
    pub fn good(&self) -> &GoodEvents {
        &self.good
    }
}

/// A checked burn-rate alert: it fires when the budget burns `burn_rate`
/// times as fast as the target allows, over both windows.
#[derive(Debug, Clone, PartialEq)]
pub struct BurnRateAlert {
    name: String,
    long: Duration,
    short: Duration,
    burn_rate: f64,
}

impl BurnRateAlert {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn long(&self) -> Duration {
        self.long
    }

    #[must_use]
    pub fn short(&self) -> Duration {
        self.short
    }

    #[must_use]
    pub fn burn_rate(&self) -> f64 {
        self.burn_rate
    }
}

/// A checked SLO. It is made only from a [`SloSpec`] that keeps every rule,
/// in serde too, so a value of it is always valid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SloSpec", into = "SloSpec")]
pub struct SloDefinition {
    id: String,
    name: String,
    service: String,
    environment: Option<String>,
    function: Option<String>,
    journey: Option<String>,
    sli: Sli,
    target: f64,
    window_days: u32,
    criticality: NfrCriticality,
    alerting: Vec<BurnRateAlert>,
    policy: Option<TestPolicy>,
}

impl SloDefinition {
    /// Read and check an SLO file.
    ///
    /// # Errors
    /// `Yaml` when the text is not an SLO file, with the unknown or missing
    /// key; `Invalid` on the first rule it breaks.
    pub fn from_yaml(text: &str) -> Result<Self, SloError> {
        let spec: SloSpec =
            serde_yaml::from_str(text).map_err(|e| SloError::Yaml(e.to_string()))?;
        Self::try_from(spec)
    }

    /// The SLO as a file that [`SloDefinition::from_yaml`] reads back.
    ///
    /// # Errors
    /// `Yaml` when the YAML writer fails.
    pub fn to_yaml(&self) -> Result<String, SloError> {
        serde_yaml::to_string(&SloSpec::from(self)).map_err(|e| SloError::Yaml(e.to_string()))
    }

    /// Stable id; the Star Map node is `slo:<id>`.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The `service.name` of the telemetry the SLI reads.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    #[must_use]
    pub fn environment(&self) -> Option<&str> {
        self.environment.as_deref()
    }

    /// The `ict.entity.id` of the function the service supports.
    #[must_use]
    pub fn function(&self) -> Option<&str> {
        self.function.as_deref()
    }

    #[must_use]
    pub fn journey(&self) -> Option<&str> {
        self.journey.as_deref()
    }

    #[must_use]
    pub fn sli(&self) -> &Sli {
        &self.sli
    }

    /// Share of valid events that must be good: above 0 and below 1.
    #[must_use]
    pub fn target(&self) -> f64 {
        self.target
    }

    /// Length of the rolling window: 1 to 90 days.
    #[must_use]
    pub fn window_days(&self) -> u32 {
        self.window_days
    }

    #[must_use]
    pub fn criticality(&self) -> NfrCriticality {
        self.criticality
    }

    #[must_use]
    pub fn alerting(&self) -> &[BurnRateAlert] {
        &self.alerting
    }

    /// The thresholds of the test advice: those of the file, else the
    /// defaults.
    #[must_use]
    pub fn policy(&self) -> TestPolicy {
        self.policy.unwrap_or_default()
    }
}

impl TryFrom<SloSpec> for SloDefinition {
    type Error = SloError;

    fn try_from(spec: SloSpec) -> Result<Self, SloError> {
        check_id(&spec.id)?;
        check_text("name", &spec.name)?;
        check_text("service", &spec.service)?;
        check_optional_text("environment", spec.environment.as_deref())?;
        check_optional_text("journey", spec.journey.as_deref())?;
        check_function(spec.function.as_deref())?;
        let sli = build_sli(spec.sli)?;
        check_objective(spec.objective)?;
        let alerting = build_alerts(spec.alerting, spec.objective)?;
        if let Some(policy) = &spec.policy {
            check_policy(policy)?;
        }
        Ok(Self {
            id: spec.id,
            name: spec.name,
            service: spec.service,
            environment: spec.environment,
            function: spec.function,
            journey: spec.journey,
            sli,
            target: spec.objective.target,
            window_days: spec.objective.window_days,
            criticality: spec.criticality,
            alerting,
            policy: spec.policy,
        })
    }
}

impl From<&SloDefinition> for SloSpec {
    fn from(slo: &SloDefinition) -> Self {
        Self {
            id: slo.id.clone(),
            name: slo.name.clone(),
            service: slo.service.clone(),
            environment: slo.environment.clone(),
            function: slo.function.clone(),
            journey: slo.journey.clone(),
            sli: SliSpec::from(&slo.sli),
            objective: ObjectiveSpec {
                target: slo.target,
                window_days: slo.window_days,
            },
            criticality: slo.criticality,
            alerting: slo.alerting.iter().map(AlertSpec::from).collect(),
            policy: slo.policy,
        }
    }
}

impl From<SloDefinition> for SloSpec {
    fn from(slo: SloDefinition) -> Self {
        Self::from(&slo)
    }
}

impl From<&Sli> for SliSpec {
    fn from(sli: &Sli) -> Self {
        let (source, metric) = match &sli.source {
            EventSource::Spans => (SliSource::Spans, None),
            EventSource::Metric { name } => (SliSource::Metric, Some(name.clone())),
        };
        let good = match sli.good {
            GoodEvents::Available { http_status_below } => GoodSpec {
                http_status_below,
                threshold_ms: None,
            },
            GoodEvents::FastEnough { threshold_ms } => GoodSpec {
                http_status_below: None,
                threshold_ms: Some(threshold_ms.get()),
            },
        };
        Self {
            kind: sli.kind(),
            source,
            metric,
            operations: sli.operations.clone(),
            good,
        }
    }
}

impl From<&BurnRateAlert> for AlertSpec {
    fn from(alert: &BurnRateAlert) -> Self {
        Self {
            name: alert.name.clone(),
            long: window_text(alert.long),
            short: window_text(alert.short),
            burn_rate: alert.burn_rate,
        }
    }
}
