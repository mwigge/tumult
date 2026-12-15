//! The rules an SLO keeps. Each check names the field it refuses.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::ops::RangeInclusive;
use std::time::Duration;

use super::{
    AlertSpec, BurnRateAlert, EventSource, GoodEvents, GoodSpec, ObjectiveSpec, Sli, SliKind,
    SliSource, SliSpec, SloError, TestPolicy, SLO_ID_MAX_LEN, WINDOW_DAYS_MAX,
};
use crate::compliance::check_entity_id;

/// The accepted `http_status_below`: some status codes are good, some bad.
const HTTP_STATUS_BELOW: RangeInclusive<u16> = 101..=599;

/// Relative room for float error when a burn rate is compared with the
/// highest one a target allows: `1 / (1 - 0.99)` is not exactly 100.
const REACH_TOLERANCE: f64 = 1e-9;

const MINUTE_S: u64 = 60;
const HOUR_S: u64 = 3600;
const DAY_S: u64 = 86_400;

fn invalid<T>(message: String) -> Result<T, SloError> {
    Err(SloError::Invalid(message))
}

fn group_is_valid(group: &str) -> bool {
    !group.is_empty()
        && group
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn id_fault(id: &str) -> Option<&'static str> {
    if id.is_empty() {
        return Some("is empty");
    }
    if id.len() > SLO_ID_MAX_LEN {
        return Some("is longer than 63 characters");
    }
    if !id.as_bytes()[0].is_ascii_lowercase() {
        return Some("must start with a lower-case letter");
    }
    if !id.split('-').all(group_is_valid) {
        return Some("may hold only lower-case letters, digits and single hyphens");
    }
    None
}

pub(super) fn check_id(id: &str) -> Result<(), SloError> {
    let Some(reason) = id_fault(id) else {
        return Ok(());
    };
    invalid(format!(
        "id '{id}' {reason} (lower-case groups joined by '-', such as orders-availability)"
    ))
}

pub(super) fn check_text(field: &str, value: &str) -> Result<(), SloError> {
    if value.trim().is_empty() {
        return invalid(format!("{field} must not be empty"));
    }
    if value.trim() != value {
        return invalid(format!(
            "{field} '{value}' must not start or end with a space"
        ));
    }
    Ok(())
}

pub(super) fn check_optional_text(field: &str, value: Option<&str>) -> Result<(), SloError> {
    value.map_or(Ok(()), |value| check_text(field, value))
}

pub(super) fn check_function(function: Option<&str>) -> Result<(), SloError> {
    let Some(id) = function else {
        return Ok(());
    };
    check_entity_id(id).map_err(|e| SloError::Invalid(format!("function: {e}")))
}

pub(super) fn build_sli(spec: SliSpec) -> Result<Sli, SloError> {
    let source = build_source(spec.source, spec.metric)?;
    check_operations(&spec.operations)?;
    let good = match spec.kind {
        SliKind::Availability => availability_rule(spec.good, &source)?,
        SliKind::Latency => latency_rule(spec.good)?,
    };
    Ok(Sli {
        source,
        operations: spec.operations,
        good,
    })
}

fn build_source(source: SliSource, metric: Option<String>) -> Result<EventSource, SloError> {
    match (source, metric) {
        (SliSource::Spans, None) => Ok(EventSource::Spans),
        (SliSource::Spans, Some(name)) => invalid(format!(
            "sli.metric '{name}' names a histogram, so it needs source: metric"
        )),
        (SliSource::Metric, None) => {
            invalid("sli.metric is required with source: metric".to_string())
        }
        (SliSource::Metric, Some(name)) => {
            check_text("sli.metric", &name)?;
            Ok(EventSource::Metric { name })
        }
    }
}

fn check_operations(operations: &[String]) -> Result<(), SloError> {
    let mut seen = BTreeSet::new();
    for operation in operations {
        check_text("sli.operations", operation)?;
        if !seen.insert(operation.as_str()) {
            return invalid(format!("sli.operations names '{operation}' twice"));
        }
    }
    Ok(())
}

fn availability_rule(good: GoodSpec, source: &EventSource) -> Result<GoodEvents, SloError> {
    if good.threshold_ms.is_some() {
        return invalid(
            "sli.good.threshold_ms belongs to a latency SLI: an availability SLI counts \
             an event good by its status"
                .to_string(),
        );
    }
    let Some(status) = good.http_status_below else {
        if matches!(source, EventSource::Metric { .. }) {
            return invalid(
                "sli.good.http_status_below is required over a metric: a metric has no \
                 span status"
                    .to_string(),
            );
        }
        return Ok(GoodEvents::Available {
            http_status_below: None,
        });
    };
    if !HTTP_STATUS_BELOW.contains(&status) {
        return invalid(format!(
            "sli.good.http_status_below must be from 101 to 599, got {status}"
        ));
    }
    Ok(GoodEvents::Available {
        http_status_below: Some(status),
    })
}

fn latency_rule(good: GoodSpec) -> Result<GoodEvents, SloError> {
    if good.http_status_below.is_some() {
        return invalid(
            "sli.good.http_status_below belongs to an availability SLI: a latency SLI \
             counts an event good by its duration"
                .to_string(),
        );
    }
    let Some(ms) = good.threshold_ms else {
        return invalid("sli.good.threshold_ms is required for a latency SLI".to_string());
    };
    let Some(threshold_ms) = NonZeroU32::new(ms) else {
        return invalid("sli.good.threshold_ms must be at least 1".to_string());
    };
    Ok(GoodEvents::FastEnough { threshold_ms })
}

pub(super) fn check_objective(objective: ObjectiveSpec) -> Result<(), SloError> {
    let target = objective.target;
    let target_in_range = target > 0.0 && target < 1.0;
    if !target_in_range {
        return invalid(format!(
            "objective.target must be above 0 and below 1, got {target}"
        ));
    }
    let days = objective.window_days;
    if !(1..=WINDOW_DAYS_MAX).contains(&days) {
        return invalid(format!(
            "objective.window_days must be from 1 to {WINDOW_DAYS_MAX}, got {days}"
        ));
    }
    Ok(())
}

pub(super) fn build_alerts(
    specs: Vec<AlertSpec>,
    objective: ObjectiveSpec,
) -> Result<Vec<BurnRateAlert>, SloError> {
    let mut names = BTreeSet::new();
    let mut alerts = Vec::with_capacity(specs.len());
    for (index, spec) in specs.into_iter().enumerate() {
        check_text(&format!("alerting[{index}].name"), &spec.name)?;
        if !names.insert(spec.name.clone()) {
            return invalid(format!("alerting names '{}' twice", spec.name));
        }
        alerts.push(build_alert(spec, objective)?);
    }
    Ok(alerts)
}

fn build_alert(spec: AlertSpec, objective: ObjectiveSpec) -> Result<BurnRateAlert, SloError> {
    let at = format!("alerting '{}'", spec.name);
    let long = parse_window(&at, "long", &spec.long)?;
    let short = parse_window(&at, "short", &spec.short)?;
    if short >= long {
        return invalid(format!(
            "{at}: short ({}) must be shorter than long ({})",
            spec.short, spec.long
        ));
    }
    let window = Duration::from_secs(u64::from(objective.window_days) * DAY_S);
    if long > window {
        return invalid(format!(
            "{at}: long ({}) must fit in the window of {} days",
            spec.long, objective.window_days
        ));
    }
    check_burn_rate(&at, spec.burn_rate, objective.target)?;
    Ok(BurnRateAlert {
        name: spec.name,
        long,
        short,
        burn_rate: spec.burn_rate,
    })
}

/// A burn rate is above 0 and at most the rate of every event bad.
fn check_burn_rate(at: &str, rate: f64, target: f64) -> Result<(), SloError> {
    let positive = rate > 0.0 && rate.is_finite();
    if !positive {
        return invalid(format!("{at}: burn_rate must be above 0, got {rate}"));
    }
    let highest = 1.0 / (1.0 - target);
    if rate > highest * (1.0 + REACH_TOLERANCE) {
        return invalid(format!(
            "{at}: burn_rate {rate} can never be reached: with a target of {target}, \
             every event bad burns the budget {highest:.2} times as fast as allowed"
        ));
    }
    Ok(())
}

/// The thresholds of a `policy` block are in range and in order: each
/// budget a share above 0 and at most 1, each burn rate above 0, protect
/// below room and care below freeze.
pub(super) fn check_policy(policy: &TestPolicy) -> Result<(), SloError> {
    let room = policy.room_budget_left;
    let protect = policy.protect_budget_left;
    check_share("policy.room_budget_left", room)?;
    check_share("policy.protect_budget_left", protect)?;
    if protect >= room {
        return invalid(format!(
            "policy.protect_budget_left ({protect}) must be below policy.room_budget_left ({room})"
        ));
    }
    let care = policy.care_burn_rate;
    let freeze = policy.freeze_burn_rate;
    check_rate("policy.care_burn_rate", care)?;
    check_rate("policy.freeze_burn_rate", freeze)?;
    if care >= freeze {
        return invalid(format!(
            "policy.care_burn_rate ({care}) must be below policy.freeze_burn_rate ({freeze})"
        ));
    }
    Ok(())
}

fn check_share(field: &str, share: f64) -> Result<(), SloError> {
    if share > 0.0 && share <= 1.0 {
        return Ok(());
    }
    invalid(format!(
        "{field} must be above 0 and at most 1, got {share}"
    ))
}

fn check_rate(field: &str, rate: f64) -> Result<(), SloError> {
    if rate > 0.0 && rate.is_finite() {
        return Ok(());
    }
    invalid(format!("{field} must be above 0, got {rate}"))
}

/// A whole number in digits only: no sign, no space, no point.
pub(super) fn digits(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Seconds of a window such as `90m`, `1h` or `3d`, above 0.
fn window_seconds(text: &str) -> Option<u64> {
    let (number, unit) = if let Some(number) = text.strip_suffix('m') {
        (number, MINUTE_S)
    } else if let Some(number) = text.strip_suffix('h') {
        (number, HOUR_S)
    } else {
        (text.strip_suffix('d')?, DAY_S)
    };
    let count = digits(number)?;
    if count == 0 {
        return None;
    }
    count.checked_mul(unit)
}

fn parse_window(at: &str, field: &str, text: &str) -> Result<Duration, SloError> {
    window_seconds(text)
        .map(Duration::from_secs)
        .ok_or_else(|| {
            SloError::Invalid(format!(
                "{at}: {field} '{text}' must be whole minutes, hours or days above 0, \
             such as 5m, 1h or 3d"
            ))
        })
}

/// A window in its largest whole unit, as `parse_window` reads it.
pub(super) fn window_text(window: Duration) -> String {
    let seconds = window.as_secs();
    if seconds.is_multiple_of(DAY_S) {
        return format!("{}d", seconds / DAY_S);
    }
    if seconds.is_multiple_of(HOUR_S) {
        return format!("{}h", seconds / HOUR_S);
    }
    format!("{}m", seconds / MINUTE_S)
}
