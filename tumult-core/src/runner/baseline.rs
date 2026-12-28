//! Phase 1: what is normal, measured before the fault.
//!
//! An experiment with a `baseline:` block has its steady-state probes read
//! again and again before the method. The result says how the target
//! behaved, the bounds the chosen method derives from that, and whether
//! the target looked normal at all. It is evidence: the probes are still
//! judged by the tolerances of the file, and a target that does not look
//! normal is marked, not refused.

use std::time::{Duration, Instant};

use opentelemetry::trace::{TraceContextExt, Tracer};
use opentelemetry::KeyValue;
use tokio_util::sync::CancellationToken;

use crate::types::{
    ActivityResult, ActivityStatus, BaselineConfig, BaselineMethod, BaselineResult, BaselineSource,
    Experiment, Hypothesis, ProbeBaseline,
};

use super::phases::{append_round, reading_of, reads_number, sample_probe_round, ProbeSampleMap};
use super::telemetry::epoch_nanos_now;
use super::{ActivityExecutor, TRACER_NAME};

/// The longest a run measures, warmup included, in seconds: one hour.
const MAX_S: f64 = 3600.0;

/// Fewer samples than this say nothing of what is normal.
const MIN_SAMPLES: usize = 5;

/// The spread, as a share of the mean, above which a probe jumps about.
const MAX_VARIATION: f64 = 0.5;

/// How many medians may lie between the lowest and the highest value.
const MAX_RANGE: f64 = 10.0;

/// Times that lie within this many milliseconds of each other differ by
/// the load of the machine that reads them.
const JITTER_MS: f64 = 10.0;

/// The sigma of a block that names none.
const DEFAULT_SIGMA: f64 = 2.0;

/// The method `percentile` allows a fifth above the 95th percentile.
const PERCENTILE: f64 = 95.0;
const HEADROOM: f64 = 1.2;

/// How often a wait looks whether the run was stopped.
const LOOK_FOR_STOP: Duration = Duration::from_millis(100);

/// The checked times of a `baseline:` block.
#[derive(Clone, Copy)]
struct Times {
    warmup: Duration,
    window: Duration,
    interval: Duration,
}

impl Times {
    /// `None` when no run can watch them: each is a number, the window and
    /// the pause are above 0, and the whole takes an hour at most.
    fn of(block: &BaselineConfig) -> Option<Self> {
        let warmup_s = block.warmup_s.unwrap_or(0.0);
        let fits = warmup_s >= 0.0
            && block.duration_s > 0.0
            && block.interval_s > 0.0
            && block.interval_s <= MAX_S
            && warmup_s + block.duration_s <= MAX_S;
        fits.then(|| Self {
            warmup: Duration::from_secs_f64(warmup_s),
            window: Duration::from_secs_f64(block.duration_s),
            interval: Duration::from_secs_f64(block.interval_s),
        })
    }
}

/// Read the steady-state probes of `experiment` as its `baseline:` block
/// says. `None` when it has no such block or no probe, when no run can
/// watch its times, and when the run was stopped before the end.
pub(super) fn measure(
    experiment: &Experiment,
    executor: &dyn ActivityExecutor,
    stop: Option<&CancellationToken>,
) -> Option<BaselineResult> {
    let block = experiment.baseline.as_ref()?;
    let hypothesis = experiment.steady_state_hypothesis.as_ref()?;
    if hypothesis.probes.is_empty() {
        return None;
    }
    let Some(times) = Times::of(block) else {
        tracing::warn!(
            duration_s = block.duration_s,
            interval_s = block.interval_s,
            warmup_s = block.warmup_s,
            "no baseline is taken: duration_s and interval_s must be above 0, and the warmup \
             and the duration together at most an hour"
        );
        return None;
    };
    let tracer = opentelemetry::global::tracer(TRACER_NAME);
    let span = tracer
        .span_builder("resilience.baseline")
        .with_attributes([KeyValue::new(
            "resilience.baseline.method",
            block.method.to_string(),
        )])
        .start(&tracer);
    let context = opentelemetry::Context::current_with_span(span);
    let _guard = context.clone().attach();

    if !wait(times.warmup, stop, || {
        sample_probe_round(hypothesis, executor);
        times.interval
    }) {
        return None;
    }
    let started_at_ns = epoch_nanos_now();
    let mut samples = ProbeSampleMap::new();
    if !wait(times.window, stop, || {
        append_round(&mut samples, sample_probe_round(hypothesis, executor).0);
        times.interval
    }) {
        return None;
    }
    let result = result_of(block, hypothesis, &samples, started_at_ns);
    for (reason, variation) in &result.1 {
        context.span().add_event(
            "anomaly.detected",
            vec![
                KeyValue::new("baseline.anomaly.reason", reason.clone()),
                KeyValue::new("baseline.anomaly.cv", *variation),
            ],
        );
        tracing::warn!(%reason, "the target does not look normal before the fault");
    }
    Some(result.0)
}

/// Do `round` again and again for `window`, with the pause it answers
/// between two of them. Returns false once the run is stopped.
fn wait(
    window: Duration,
    stop: Option<&CancellationToken>,
    mut round: impl FnMut() -> Duration,
) -> bool {
    let stopped = || stop.is_some_and(CancellationToken::is_cancelled);
    let end = Instant::now() + window;
    while Instant::now() < end {
        let next = (Instant::now() + round()).min(end);
        while Instant::now() < next {
            if stopped() {
                return false;
            }
            std::thread::sleep(LOOK_FOR_STOP.min(next.saturating_duration_since(Instant::now())));
        }
    }
    !stopped()
}

/// The result of `samples`, and each reason why the target does not look
/// normal with the spread of its probe.
fn result_of(
    block: &BaselineConfig,
    hypothesis: &Hypothesis,
    samples: &ProbeSampleMap,
    started_at_ns: i64,
) -> (BaselineResult, Vec<(String, f64)>) {
    let mut probes = Vec::with_capacity(samples.len());
    let mut found = Vec::new();
    for (name, looks) in samples {
        let reads = reads_number(hypothesis, name);
        let mut values: Vec<f64> = looks.iter().filter_map(|look| value(look, reads)).collect();
        values.sort_by(f64::total_cmp);
        let odd = why_odd(&values, reads);
        found.extend(odd.map(|(why, variation)| (format!("probe '{name}': {why}"), variation)));
        probes.push(statistics(name, looks, &values, block));
    }
    let result = BaselineResult {
        started_at_ns,
        ended_at_ns: epoch_nanos_now(),
        duration_s: block.duration_s,
        warmup_s: block.warmup_s.unwrap_or(0.0),
        samples: probes.iter().map(|probe| probe.samples).sum(),
        interval_s: block.interval_s,
        method: block.method.clone(),
        sigma: (block.method == BaselineMethod::MeanStddev).then_some(sigma(block)),
        source: BaselineSource::Live,
        anomaly_detected: !found.is_empty(),
        anomalies: found.iter().map(|(why, _)| why.clone()).collect(),
        probes,
        tolerance_lower: None,
        tolerance_upper: None,
    };
    (result, found)
}

/// What a sample measured: the number its probe read, or how many
/// milliseconds the probe took when it reads none.
fn value(look: &ActivityResult, reads: bool) -> Option<f64> {
    if reads {
        return reading_of(look, true).filter(|value| value.is_finite());
    }
    #[allow(clippy::cast_precision_loss)] // a probe takes far less than 2^52 ms
    Some(look.duration_ms as f64)
}

fn sigma(block: &BaselineConfig) -> f64 {
    block.sigma.unwrap_or(DEFAULT_SIGMA)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The numbers of the probe `name` from the `sorted` values of its `looks`.
fn statistics(
    name: &str,
    looks: &[ActivityResult],
    sorted: &[f64],
    block: &BaselineConfig,
) -> ProbeBaseline {
    let failed = looks
        .iter()
        .filter(|look| look.status == ActivityStatus::Failed)
        .count();
    let bounds = bounds(sorted, block);
    ProbeBaseline {
        name: name.to_string(),
        mean: mean(sorted),
        stddev: stddev(sorted),
        p50: percentile(sorted, 50.0),
        p95: percentile(sorted, PERCENTILE),
        p99: percentile(sorted, 99.0),
        min: percentile(sorted, 0.0),
        max: percentile(sorted, 100.0),
        error_rate: f64::from(count(failed)) / f64::from(count(looks.len()).max(1)),
        samples: count(looks.len()),
        derived_lower: bounds.map(|(lower, _)| lower),
        derived_upper: bounds.map(|(_, upper)| upper),
    }
}

/// The bounds that the method of `block` derives from the `sorted` values.
fn bounds(sorted: &[f64], block: &BaselineConfig) -> Option<(f64, f64)> {
    if sorted.is_empty() {
        return None;
    }
    match block.method {
        BaselineMethod::MeanStddev => {
            let (middle, reach) = (mean(sorted), sigma(block) * stddev(sorted));
            Some((middle - reach, middle + reach))
        }
        BaselineMethod::Percentile => Some((0.0, percentile(sorted, PERCENTILE) * HEADROOM)),
        BaselineMethod::Iqr => {
            let (q1, q3) = (percentile(sorted, 25.0), percentile(sorted, 75.0));
            let reach = 1.5 * (q3 - q1);
            Some((q1 - reach, q3 + reach))
        }
        BaselineMethod::Static | BaselineMethod::Learned => None,
    }
}

/// Why the `sorted` values are not those of a target in its normal state,
/// with their spread as a share of the mean. `reads` says that they are
/// numbers a probe read, not times.
fn why_odd(sorted: &[f64], reads: bool) -> Option<(String, f64)> {
    let middle = mean(sorted).abs();
    let variation = if middle > 0.0 {
        stddev(sorted) / middle
    } else {
        0.0
    };
    if sorted.len() < MIN_SAMPLES {
        let why = format!(
            "insufficient data: {} samples, fewer than {MIN_SAMPLES}",
            sorted.len()
        );
        return Some((why, variation));
    }
    let range = percentile(sorted, 100.0) - percentile(sorted, 0.0);
    if !reads && range <= JITTER_MS {
        return None;
    }
    if variation > MAX_VARIATION {
        let why = format!(
            "high variance: coefficient of variation {variation:.2} exceeds {MAX_VARIATION:.2}"
        );
        return Some((why, variation));
    }
    let median = percentile(sorted, 50.0).abs();
    (median > 0.0 && range > MAX_RANGE * median).then(|| {
        let why = format!("extreme range: {range:.2} exceeds {MAX_RANGE:.0} x median {median:.2}");
        (why, variation)
    })
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / f64::from(count(values.len()).max(1))
}

/// The standard deviation of a sample, 0 with fewer than two values.
fn stddev(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let middle = mean(values);
    let squares: f64 = values.iter().map(|value| (value - middle).powi(2)).sum();
    (squares / f64::from(count(values.len() - 1))).sqrt()
}

/// The value that `percent` of the `sorted` ones are below, between two of
/// them when it falls there; 0 without a value.
fn percentile(sorted: &[f64], percent: f64) -> f64 {
    let Some(last) = sorted.len().checked_sub(1) else {
        return 0.0;
    };
    let place = percent / 100.0 * f64::from(count(last));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to `last`
    let below = place.floor() as usize;
    let above = (below + 1).min(last);
    sorted[below] + place.fract() * (sorted[above] - sorted[below])
}
