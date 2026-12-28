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

    let warmed_up = watch(times.warmup, times.interval, stop, || {
        sample_probe_round(hypothesis, executor);
    });
    if !warmed_up {
        return None;
    }
    let started_at_ns = epoch_nanos_now();
    let mut samples = ProbeSampleMap::new();
    let measured = watch(times.window, times.interval, stop, || {
        append_round(&mut samples, sample_probe_round(hypothesis, executor).0);
    });
    if !measured {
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

/// Do `round` every `interval` for `window`. Returns false once the run is
/// stopped.
fn watch(
    window: Duration,
    interval: Duration,
    stop: Option<&CancellationToken>,
    mut round: impl FnMut(),
) -> bool {
    let end = Instant::now() + window;
    loop {
        if left_until(end).is_zero() {
            return true;
        }
        let next = Instant::now() + interval;
        round();
        if !wait_until(next.min(end), stop) {
            return false;
        }
    }
}

fn left_until(end: Instant) -> Duration {
    end.saturating_duration_since(Instant::now())
}

/// Wait until `end`. Returns false once the run is stopped.
fn wait_until(end: Instant, stop: Option<&CancellationToken>) -> bool {
    loop {
        if stop.is_some_and(CancellationToken::is_cancelled) {
            return false;
        }
        let left = left_until(end);
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(LOOK_FOR_STOP.min(left));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ActivityType, SpanId, TraceId};

    fn block(method: BaselineMethod, sigma: Option<f64>) -> BaselineConfig {
        BaselineConfig {
            duration_s: 60.0,
            warmup_s: None,
            interval_s: 1.0,
            method,
            sigma,
            confidence: None,
        }
    }

    fn look(output: &str, status: ActivityStatus) -> ActivityResult {
        ActivityResult {
            name: "depth".into(),
            activity_type: ActivityType::Probe,
            status,
            started_at_ns: 1,
            duration_ms: 42,
            output: Some(output.into()),
            error: None,
            trace_id: TraceId::default(),
            span_id: SpanId::default(),
        }
    }

    fn near(found: f64, want: f64) -> bool {
        (found - want).abs() < 1e-9
    }

    #[test]
    fn each_method_derives_its_own_bounds() {
        let values = [10.0, 20.0, 30.0, 40.0, 50.0];
        let of = |method, sigma| bounds(&values, &block(method, sigma));
        let is = |found: Option<(f64, f64)>, low: f64, high: f64| {
            found.is_some_and(|(a, b)| near(a, low) && near(b, high))
        };

        let reach = 250.0_f64.sqrt();
        let two = of(BaselineMethod::MeanStddev, None);
        assert!(is(two, 30.0 - 2.0 * reach, 30.0 + 2.0 * reach), "{two:?}");
        let three = of(BaselineMethod::MeanStddev, Some(3.0));
        assert!(is(three, 30.0 - 3.0 * reach, 30.0 + 3.0 * reach));
        // The 95th percentile is 48, and a fifth more is 57.6.
        let percentile = of(BaselineMethod::Percentile, None);
        assert!(is(percentile, 0.0, 57.6), "{percentile:?}");
        // The quartiles are 20 and 40.
        let iqr = of(BaselineMethod::Iqr, None);
        assert!(is(iqr, -10.0, 70.0), "{iqr:?}");
        assert_eq!(of(BaselineMethod::Static, None), None);
        assert_eq!(of(BaselineMethod::Learned, None), None);
        assert_eq!(bounds(&[], &block(BaselineMethod::Iqr, None)), None);
    }

    #[test]
    fn the_numbers_of_a_probe_come_from_its_looks() {
        let looks = [
            look("10", ActivityStatus::Succeeded),
            look("20", ActivityStatus::Failed),
            look("40", ActivityStatus::Succeeded),
            look("30", ActivityStatus::Succeeded),
        ];
        let found = statistics(
            "depth",
            &looks,
            &[10.0, 20.0, 30.0, 40.0],
            &block(BaselineMethod::Static, None),
        );

        assert!(near(found.error_rate, 0.25), "{found:?}");
        assert_eq!(found.samples, 4);
        assert!(near(found.mean, 25.0) && near(found.p50, 25.0));
        assert!(near(found.stddev, (500.0_f64 / 3.0).sqrt()));
        assert!(near(found.p95, 38.5) && near(found.p99, 39.7));
        assert!(near(found.min, 10.0) && near(found.max, 40.0));
    }

    #[test]
    fn a_sample_is_the_number_a_probe_reads_else_the_time_it_took() {
        let read = look("7.5", ActivityStatus::Succeeded);
        assert_eq!(value(&read, true), Some(7.5));
        assert_eq!(value(&read, false), Some(42.0));
        assert_eq!(value(&look("inf", ActivityStatus::Succeeded), true), None);
    }

    #[test]
    fn a_target_is_odd_when_it_jumps_about_and_when_little_is_known() {
        let why = |values: &[f64], reads| why_odd(values, reads).map(|(why, _)| why);

        assert_eq!(
            why(&[1.0; 4], true).as_deref(),
            Some("insufficient data: 4 samples, fewer than 5")
        );
        assert_eq!(why(&[1.0; 5], true), None);
        assert_eq!(why(&[0.0; 5], true), None);
        // The mean is 2 and the spread is 1: at the limit, and past it.
        assert_eq!(why(&[1.0, 1.0, 2.0, 3.0, 3.0], true), None);
        let past = why(&[1.0, 1.0, 1.0, 3.0, 4.0], true);
        assert_eq!(
            past.as_deref(),
            Some("high variance: coefficient of variation 0.71 exceeds 0.50")
        );
        // The sign of what a probe reads does not matter.
        assert!(why(&[-4.0, -3.0, -1.0, -1.0, -1.0], true).is_some());
        assert_eq!(why(&[-3.0, -3.0, -2.0, -1.0, -1.0], true), None);
    }

    #[test]
    fn one_far_value_among_many_is_a_range_and_a_few_milliseconds_are_none() {
        let with = |far: f64, reads| {
            let mut values = vec![10.0; 999];
            values.push(far);
            why_odd(&values, reads).map(|(why, _)| why)
        };
        assert_eq!(with(110.0, true), None, "ten medians are the limit");
        assert_eq!(
            with(111.0, true).as_deref(),
            Some("extreme range: 101.00 exceeds 10 x median 10.00")
        );
        // Times within ten milliseconds of each other say nothing.
        let times = |last: f64| why_odd(&[1.0, 1.0, 1.0, 1.0, last], false).is_some();
        assert!(!times(11.0));
        assert!(times(12.0));
        // A mean and a median of 0 have no share.
        assert!(why_odd(&[-5.0, -5.0, 0.0, 5.0, 5.0], true).is_none());
        assert!(near(stddev(&[5.0]), 0.0) && near(stddev(&[4.0, 6.0]), 2.0_f64.sqrt()));
    }

    #[test]
    fn a_run_watches_an_hour_at_most_with_the_warmup() {
        let fits = |warmup_s, duration_s, interval_s| {
            let block = BaselineConfig {
                duration_s,
                warmup_s,
                interval_s,
                ..block(BaselineMethod::Iqr, None)
            };
            Times::of(&block).is_some()
        };
        assert!(fits(None, 3600.0, 3600.0));
        assert!(fits(Some(0.0), 1.0, 1.0));
        assert!(fits(Some(600.0), 3000.0, 1.0));
        assert!(!fits(Some(601.0), 3000.0, 1.0));
        assert!(!fits(None, 3600.0, 3601.0));
        assert!(!fits(Some(-1.0), 10.0, 1.0));
        assert!(!fits(None, 0.0, 1.0));
        assert!(!fits(None, 1.0, 0.0));
    }
}
