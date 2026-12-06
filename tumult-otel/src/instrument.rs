//! Instrumentation wrappers for chaos actions and probes.
//!
//! Every action and probe execution is wrapped in an `OTel` span
//! with `resilience.*` attributes. This is the always-on observability layer.

use std::time::Instant;

use opentelemetry::trace::{SpanKind, TraceContextExt, Tracer};
use opentelemetry::{global, KeyValue};

use crate::attributes;
use crate::metrics::TumultMetrics;

/// RAII guard that holds an OpenTelemetry context attachment.
///
/// Keeps the span active for the lifetime of the guard. Drop the guard
/// to detach the context and end the span's "active" window.
pub struct SpanGuard {
    /// Dropping this detaches the associated `Context` from the current thread.
    // Held solely for its `Drop` side-effect; never read directly.
    #[allow(dead_code)]
    guard: opentelemetry::ContextGuard,
}

impl SpanGuard {
    /// Creates a new guard from an `OTel` context guard.
    #[must_use]
    pub fn new(guard: opentelemetry::ContextGuard) -> Self {
        Self { guard }
    }
}

/// Start a `Client`-kind span on the named global tracer, attach it to the
/// current context, and return a [`SpanGuard`] that ends the span's active
/// window on drop.
///
/// Shared by the plugin crates (`tumult-net`, `tumult-kubernetes`,
/// `tumult-ssh`) for their `<domain>.*` client spans. Both names are
/// `&'static str` so the `Into<Cow<'static, str>>` conversions are zero-cost.
#[must_use]
pub fn client_span(
    tracer_name: &'static str,
    span_name: &'static str,
    attrs: Vec<KeyValue>,
) -> SpanGuard {
    let tracer = global::tracer(tracer_name);
    let span = tracer
        .span_builder(span_name)
        .with_kind(SpanKind::Client)
        .with_attributes(attrs)
        .start(&tracer);
    let cx = opentelemetry::Context::current_with_span(span);
    SpanGuard::new(cx.attach())
}

/// Result of an instrumented operation.
#[derive(Debug, Clone)]
pub struct InstrumentedResult {
    pub duration_ms: u64,
    pub success: bool,
    pub output: Option<String>,
    pub error: Option<String>,
}

/// Record the execution of an action in `OTel` spans and metrics.
pub fn record_action(
    metrics: &TumultMetrics,
    plugin_name: &str,
    action_name: &str,
    start: Instant,
    success: bool,
) {
    let duration = start.elapsed();
    let duration_s = duration.as_secs_f64();
    let outcome = if success { "success" } else { "failure" };

    let attrs = &[
        KeyValue::new(attributes::PLUGIN_NAME, plugin_name.to_string()),
        KeyValue::new(attributes::ACTION_NAME, action_name.to_string()),
        KeyValue::new(attributes::OUTCOME, outcome),
    ];

    metrics.actions_total.add(1, attrs);
    metrics.action_duration_seconds.record(duration_s, attrs);

    if !success {
        metrics.plugin_errors_total.add(1, attrs);
    }
}

/// How a probe ended.
///
/// A probe that ran and read a value outside its tolerance did its work:
/// the target failed the check, the plugin did not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeEnd {
    /// The probe ran and read what it expects.
    Passed,
    /// The probe ran and read a value outside its tolerance.
    OutsideTolerance,
    /// The plugin could not run the probe.
    PluginFailed,
}

/// Record the execution of a probe in `OTel` metrics.
///
/// The probe is counted and timed as a success only when it passed. Only a
/// probe its plugin could not run adds to the plugin errors.
pub fn record_probe(
    metrics: &TumultMetrics,
    plugin_name: &str,
    probe_name: &str,
    start: Instant,
    end: ProbeEnd,
) {
    let duration = start.elapsed();
    let duration_s = duration.as_secs_f64();
    let outcome = if end == ProbeEnd::Passed {
        "success"
    } else {
        "failure"
    };

    let attrs = &[
        KeyValue::new(attributes::PLUGIN_NAME, plugin_name.to_string()),
        KeyValue::new(attributes::PROBE_NAME, probe_name.to_string()),
        KeyValue::new(attributes::OUTCOME, outcome),
    ];

    metrics.probes_total.add(1, attrs);
    metrics.probe_duration_seconds.record(duration_s, attrs);

    if end == ProbeEnd::PluginFailed {
        metrics.plugin_errors_total.add(1, attrs);
    }
}

/// The attributes of a point of a run counter: `first`, then the
/// environment of the target of the run when the run has one.
fn run_attributes(first: KeyValue, environment: Option<&str>) -> Vec<KeyValue> {
    let mut attrs = vec![first];
    attrs.extend(
        environment.map(|env| KeyValue::new(attributes::TARGET_ENVIRONMENT, env.to_string())),
    );
    attrs
}

/// Record a hypothesis deviation, tagged by experiment name and by the
/// environment of the target of the run, when it has one.
///
/// The `experiment_name` attribute allows downstream dashboards and
/// alerts to break down deviation counts per experiment.
pub fn record_deviation(metrics: &TumultMetrics, experiment_name: &str, environment: Option<&str>) {
    let name = KeyValue::new(attributes::EXPERIMENT_NAME, experiment_name.to_string());
    metrics
        .hypothesis_deviations_total
        .add(1, &run_attributes(name, environment));
}

/// Record experiment completion, tagged by the outcome and by the
/// environment of the target of the run, when it has one.
pub fn record_experiment(metrics: &TumultMetrics, success: bool, environment: Option<&str>) {
    let outcome = if success { "success" } else { "failure" };
    metrics.experiments_total.add(
        1,
        &run_attributes(KeyValue::new(attributes::OUTCOME, outcome), environment),
    );
}

/// Record the end-to-end duration of a completed experiment lifecycle,
/// tagged as [`record_experiment`] tags the count.
pub fn record_experiment_duration(
    metrics: &TumultMetrics,
    duration_s: f64,
    success: bool,
    environment: Option<&str>,
) {
    let outcome = if success { "success" } else { "failure" };
    metrics.experiment_duration_seconds.record(
        duration_s,
        &run_attributes(KeyValue::new(attributes::OUTCOME, outcome), environment),
    );
}

/// Record the execution of a rollback activity.
pub fn record_rollback(metrics: &TumultMetrics, rollback_name: &str, success: bool) {
    let outcome = if success { "success" } else { "failure" };
    metrics.rollbacks_total.add(
        1,
        &[
            KeyValue::new(attributes::ACTION_NAME, rollback_name.to_string()),
            KeyValue::new(attributes::OUTCOME, outcome),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Helpers ──────────────────────────────────────────────────────────────

    /// Build an isolated SDK `MeterProvider` backed by an `InMemoryMetricExporter`
    /// so that metric data points can be inspected in tests without touching the
    /// global provider (TEST-01).
    #[cfg(test)]
    fn sdk_harness() -> (
        opentelemetry::metrics::Meter,
        opentelemetry_sdk::metrics::InMemoryMetricExporter,
        opentelemetry_sdk::metrics::SdkMeterProvider,
    ) {
        use opentelemetry_sdk::metrics::{InMemoryMetricExporter, SdkMeterProvider};
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_periodic_exporter(exporter.clone())
            .build();
        let meter = opentelemetry::metrics::MeterProvider::meter(&provider, "test");
        (meter, exporter, provider)
    }

    /// Collect all exported metric names after a `force_flush`.
    fn flush_and_names(
        provider: &opentelemetry_sdk::metrics::SdkMeterProvider,
        exporter: &opentelemetry_sdk::metrics::InMemoryMetricExporter,
    ) -> Vec<String> {
        provider.force_flush().unwrap();
        exporter
            .get_finished_metrics()
            .unwrap_or_default()
            .into_iter()
            .flat_map(|rm| {
                rm.scope_metrics()
                    .flat_map(|sm| sm.metrics().map(|m| m.name().to_owned()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    // ── Behavioral assertions (TEST-01) ──────────────────────────────────────

    #[test]
    fn record_action_success_increments_actions_total() {
        let (meter, exporter, provider) = sdk_harness();
        let metrics = TumultMetrics::new(&meter);
        let start = Instant::now();
        record_action(&metrics, "tumult-db", "kill-connections", start, true);
        let names = flush_and_names(&provider, &exporter);
        assert!(
            names.iter().any(|n| n == "tumult.actions.total"),
            "expected tumult.actions.total in {names:?}"
        );
        // On success, plugin_errors_total must NOT be reported (no data points recorded).
        assert!(
            !names.iter().any(|n| n == "tumult.plugin.errors.total"),
            "plugin_errors_total must not be emitted on success; found in {names:?}"
        );
    }

    #[test]
    fn record_action_failure_increments_actions_total_and_plugin_errors_total() {
        let (meter, exporter, provider) = sdk_harness();
        let metrics = TumultMetrics::new(&meter);
        let start = Instant::now();
        record_action(&metrics, "tumult-db", "kill-connections", start, false);
        let names = flush_and_names(&provider, &exporter);
        assert!(
            names.iter().any(|n| n == "tumult.actions.total"),
            "expected tumult.actions.total in {names:?}"
        );
        assert!(
            names.iter().any(|n| n == "tumult.plugin.errors.total"),
            "expected tumult.plugin.errors.total on failure in {names:?}"
        );
    }

    #[test]
    fn record_action_records_duration_histogram() {
        let (meter, exporter, provider) = sdk_harness();
        let metrics = TumultMetrics::new(&meter);
        let start = Instant::now();
        record_action(&metrics, "tumult-db", "kill-connections", start, true);
        let names = flush_and_names(&provider, &exporter);
        assert!(
            names.iter().any(|n| n == "tumult.action.duration"),
            "expected tumult.action.duration histogram in {names:?}"
        );
    }

    #[test]
    fn a_probe_is_counted_by_how_it_ended_and_only_a_plugin_that_failed_is_a_plugin_error() {
        use tumult_test_utils::{attribute, MetricCapture};

        for (end, outcome, plugin_errors) in [
            (ProbeEnd::Passed, "success", 0.0),
            (ProbeEnd::OutsideTolerance, "failure", 0.0),
            (ProbeEnd::PluginFailed, "failure", 1.0),
        ] {
            let capture = MetricCapture::new();
            let metrics = TumultMetrics::new(&capture.meter("test"));

            record_probe(&metrics, "tumult-http", "health-check", Instant::now(), end);

            let of_the_probe = [
                (attributes::PLUGIN_NAME, "tumult-http"),
                (attributes::PROBE_NAME, "health-check"),
                (attributes::OUTCOME, outcome),
            ];
            assert_eq!(
                (
                    capture.total("tumult.probes.total", &[]),
                    capture.total("tumult.probes.total", &of_the_probe),
                    capture.total("tumult.plugin.errors.total", &[]),
                    capture.total("tumult.plugin.errors.total", &of_the_probe),
                ),
                (1.0, 1.0, plugin_errors, plugin_errors),
                "{end:?}"
            );
            let timed = capture.histogram_points("tumult.probe.duration");
            assert_eq!(timed.len(), 1, "{end:?}");
            assert_eq!(timed[0].count, 1, "{end:?}");
            assert_eq!(
                attribute(&timed[0].attributes, attributes::OUTCOME)
                    .map(|found| found.as_str().into_owned()),
                Some(outcome.to_string()),
                "{end:?}"
            );
        }
    }

    #[test]
    fn record_deviation_increments_hypothesis_deviations_total() {
        let (meter, exporter, provider) = sdk_harness();
        let metrics = TumultMetrics::new(&meter);
        record_deviation(&metrics, "db-connection-pool-exhaustion", None);
        let names = flush_and_names(&provider, &exporter);
        assert!(
            names
                .iter()
                .any(|n| n == "tumult.hypothesis.deviations.total"),
            "expected tumult.hypothesis.deviations.total in {names:?}"
        );
    }

    #[test]
    fn record_experiment_increments_experiments_total() {
        let (meter, exporter, provider) = sdk_harness();
        let metrics = TumultMetrics::new(&meter);
        record_experiment(&metrics, true, None);
        record_experiment(&metrics, false, None);
        let names = flush_and_names(&provider, &exporter);
        assert!(
            names.iter().any(|n| n == "tumult.experiments.total"),
            "expected tumult.experiments.total in {names:?}"
        );
    }

    #[test]
    fn the_run_counters_name_the_environment_of_the_target_when_the_run_has_one() {
        use tumult_test_utils::{attribute, MetricCapture};

        let capture = MetricCapture::new();
        let metrics = TumultMetrics::new(&capture.meter("test"));

        record_experiment(&metrics, false, Some("prod"));
        record_experiment_duration(&metrics, 2.0, false, Some("prod"));
        record_deviation(&metrics, "db-failover", Some("prod"));

        let failed_in_prod = [
            (attributes::OUTCOME, "failure"),
            (attributes::TARGET_ENVIRONMENT, "prod"),
        ];
        let deviated_in_prod = [
            (attributes::EXPERIMENT_NAME, "db-failover"),
            (attributes::TARGET_ENVIRONMENT, "prod"),
        ];
        assert_eq!(
            (
                capture.total("tumult.experiments.total", &failed_in_prod),
                capture.total("tumult.hypothesis.deviations.total", &deviated_in_prod),
            ),
            (1.0, 1.0)
        );
        let timed = capture.histogram_points("tumult.experiment.duration");
        assert_eq!(timed.len(), 1);
        let text = |key: &str| {
            attribute(&timed[0].attributes, key).map(|found| found.as_str().into_owned())
        };
        assert_eq!(
            (
                text(attributes::OUTCOME),
                text(attributes::TARGET_ENVIRONMENT)
            ),
            (Some("failure".to_string()), Some("prod".to_string()))
        );
    }

    #[test]
    fn a_run_with_no_target_environment_sends_the_run_counters_without_one() {
        use tumult_test_utils::MetricCapture;

        let capture = MetricCapture::new();
        let metrics = TumultMetrics::new(&capture.meter("test"));

        record_experiment(&metrics, true, None);
        record_experiment_duration(&metrics, 2.0, true, None);
        record_deviation(&metrics, "db-failover", None);

        let keys = |attributes: &[KeyValue]| {
            attributes
                .iter()
                .map(|kv| kv.key.as_str().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(&capture.points("tumult.experiments.total")[0].attributes),
            [attributes::OUTCOME]
        );
        assert_eq!(
            keys(&capture.points("tumult.hypothesis.deviations.total")[0].attributes),
            [attributes::EXPERIMENT_NAME]
        );
        assert_eq!(
            keys(&capture.histogram_points("tumult.experiment.duration")[0].attributes),
            [attributes::OUTCOME]
        );
    }

    // ── Attribute key correctness ─────────────────────────────────────────────

    /// Regression: `record_deviation` must tag with the canonical
    /// `resilience.experiment.name` attribute, not the legacy `.title` key.
    #[test]
    fn record_deviation_uses_canonical_experiment_name_attribute() {
        // The attribute key constant must match the canonical value.
        assert_eq!(attributes::EXPERIMENT_NAME, "resilience.experiment.name");
    }

    // ── InstrumentedResult ────────────────────────────────────────────────────

    #[test]
    fn instrumented_result_captures_all_fields() {
        let result = InstrumentedResult {
            duration_ms: 342,
            success: true,
            output: Some("pod deleted".into()),
            error: None,
        };
        assert!(result.success);
        assert_eq!(result.duration_ms, 342);
        assert_eq!(result.output.unwrap(), "pod deleted");
        assert!(result.error.is_none());
    }
}
