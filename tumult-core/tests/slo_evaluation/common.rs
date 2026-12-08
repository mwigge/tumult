//! Shared SLOs and helpers of the evaluation tests.

use std::fmt::Write;

use tumult_core::slo::{EventCounts, SloDefinition};

pub const MINUTE_NS: i64 = 60 * 1_000_000_000;
pub const DAY_NS: i64 = 1_440 * MINUTE_NS;

/// The day 2027-01-15, as days since the Unix epoch.
pub const DAY: i64 = 20_833;

/// An availability SLO over spans with `target` over `window_days` days and
/// the burn-rate alerts `alerts`: name, long, short and burn rate.
pub fn availability(
    target: f64,
    window_days: u32,
    alerts: &[(&str, &str, &str, f64)],
) -> SloDefinition {
    let mut yaml = format!(
        "id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
objective:
  target: {target}
  window_days: {window_days}
"
    );
    if !alerts.is_empty() {
        yaml.push_str("alerting:\n");
    }
    for (name, long, short, rate) in alerts {
        writeln!(
            yaml,
            "  - {{name: {name}, long: {long}, short: {short}, burn_rate: {rate}}}"
        )
        .expect("a String takes any text");
    }
    parsed(&yaml)
}

/// A latency SLO over spans: at most `threshold_ms`, for `target` of the
/// events, over 28 days. With `operations`, only those count.
pub fn latency(threshold_ms: u32, target: f64, operations: &[&str]) -> SloDefinition {
    let operations = if operations.is_empty() {
        String::new()
    } else {
        format!("  operations: [{}]\n", operations.join(", "))
    };
    parsed(&format!(
        "id: orders-latency
name: Orders are fast
service: demo-app
sli:
  kind: latency
  source: spans
{operations}  good:
    threshold_ms: {threshold_ms}
objective:
  target: {target}
  window_days: 28
"
    ))
}

/// An availability SLO that reads only `operations`.
pub fn availability_of(operations: &[&str]) -> SloDefinition {
    parsed(&format!(
        "id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
  operations: [{}]
objective:
  target: 0.99
  window_days: 28
",
        operations.join(", ")
    ))
}

pub fn parsed(yaml: &str) -> SloDefinition {
    SloDefinition::from_yaml(yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

/// Counts that keep the rule: `good` is at most `valid`.
pub fn counts(good: u64, valid: u64) -> EventCounts {
    EventCounts::new(good, valid).unwrap_or_else(|| panic!("{good} good of {valid} valid"))
}

/// Whether `found` is `want`, give or take the error of float sums.
pub fn close(found: f64, want: f64) -> bool {
    (found - want).abs() <= 1e-9 * want.abs().max(1.0)
}

/// Assert that `found` holds a value close to `want`.
#[track_caller]
pub fn assert_close(found: Option<f64>, want: f64, what: &str) {
    let value = found.unwrap_or_else(|| panic!("{what}: no value, want {want}"));
    assert!(close(value, want), "{what}: {value}, want {want}");
}
