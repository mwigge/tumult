//! Shared SLO files and helpers of the SLO tests.

use tumult_core::slo::{SloDefinition, SloError};

/// An availability SLO with every optional part set.
pub const FULL: &str = "\
id: orders-availability
name: Orders answer
service: demo-app
environment: demo
function: cif-0042
journey: place an order
sli:
  kind: availability
  source: spans
  operations: [GET /orders, POST /orders]
  good:
    http_status_below: 500
objective:
  target: 0.995
  window_days: 28
criticality: blocking
alerting:
  - name: page
    long: 1h
    short: 5m
    burn_rate: 14.4
  - name: ticket
    long: 3d
    short: 6h
    burn_rate: 1
";

/// A latency SLO over a histogram metric, with only the required parts.
pub const LATENCY: &str = "\
id: orders-latency
name: Orders are fast
service: demo-app
sli:
  kind: latency
  source: metric
  metric: http.server.request.duration
  good:
    threshold_ms: 300
objective:
  target: 0.99
  window_days: 28
";

pub fn parsed(yaml: &str) -> SloDefinition {
    SloDefinition::from_yaml(yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

pub fn refused(yaml: &str) -> SloError {
    match SloDefinition::from_yaml(yaml) {
        Ok(slo) => panic!("accepted '{}':\n{yaml}", slo.id()),
        Err(e) => e,
    }
}

/// The message of a refusal that names a broken rule.
pub fn invalid(yaml: &str) -> String {
    match refused(yaml) {
        SloError::Invalid(message) => message,
        other => panic!("expected a broken rule, got: {other}"),
    }
}

/// `text` with `old`, which must occur exactly once, replaced by `new`.
pub fn edited(text: &str, old: &str, new: &str) -> String {
    assert_eq!(text.matches(old).count(), 1, "'{old}' must occur once");
    text.replacen(old, new, 1)
}
