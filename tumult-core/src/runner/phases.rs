//! Phase computation: analysis (Phase 4), probe sampling, and during/post
//! result construction.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use tokio_util::sync::CancellationToken;

use crate::types::{
    ActivityResult, ActivityStatus, AnalysisResult, DuringResult, Estimate, ExpectedOutcome,
    Experiment, ExperimentStatus, Hypothesis, ObjectiveOutcome, PostResult, ProbeDuring, ProbePost,
    ProbeSample, SamplePhase, Tolerance,
};

use super::activity::sample_probe;
use super::ActivityExecutor;

/// Probe samples grouped by probe name, in the order of the probes of the
/// hypothesis, each group in time order.
pub(crate) type ProbeSamples = Vec<(String, Vec<ActivityResult>)>;

/// Mutable per-probe sample sink used while sampling is in progress. It
/// keeps the probes in the order their first sample came, which is the
/// order of the hypothesis: a round samples its probes in that order.
pub(crate) type ProbeSampleMap = IndexMap<String, Vec<ActivityResult>>;

/// Compute Phase 4 analysis: the estimate of the run against what the run
/// measured. `None` without an estimate.
///
/// - `estimate_accuracy` is 1.0 when the expected outcome is the outcome
///   the run measured ([`measured_outcome`]), else 0.0. `None` when the
///   run has no such outcome.
/// - `estimate_recovery_delta_s` is the measured recovery time
///   (`post.mttr_s`, which `objectives.rto_measured_s` holds) minus
///   `expected_recovery_s`: positive means slower than expected.
/// - `estimate_data_loss_correct` says whether `expected_data_loss` is
///   what the run measured: data was lost when the measured RPO is above 0.
/// - `trend` is reserved: it needs the journals of earlier runs, so it is
///   `None`.
/// - `resilience_score` is 1.0 when the run completed, else 0.0.
pub(crate) fn compute_analysis(
    experiment: &Experiment,
    status: &ExperimentStatus,
    post: Option<&PostResult>,
    objectives: Option<&ObjectiveOutcome>,
) -> Option<AnalysisResult> {
    let estimate = experiment.estimate.as_ref()?;
    let estimate_accuracy = measured_outcome(status, post).map(|actual| {
        if actual == estimate.expected_outcome {
            1.0
        } else {
            0.0
        }
    });
    let completed = *status == ExperimentStatus::Completed;

    Some(AnalysisResult {
        estimate_accuracy,
        estimate_recovery_delta_s: recovery_delta_s(estimate, post),
        estimate_data_loss_correct: data_loss_correct(estimate, objectives),
        // Reserved: not populated in this version (see fn docs).
        trend: None,
        resilience_score: if completed { Some(1.0) } else { Some(0.0) },
    })
}

/// The outcome a run measured, in the terms of an estimate. A run that
/// deviated deviated. A completed run whose probes saw no outage was
/// unaffected; one that saw an outage recovered when its post phase ended
/// recovered, and deviated when it did not. `None` for a run whose method
/// failed or that was stopped, and for a completed run with no post phase
/// that says whether it saw an outage. Pure.
fn measured_outcome(
    status: &ExperimentStatus,
    post: Option<&PostResult>,
) -> Option<ExpectedOutcome> {
    match status {
        ExperimentStatus::Deviated => return Some(ExpectedOutcome::Deviated),
        ExperimentStatus::Completed => {}
        _ => return None,
    }
    let post = post?;
    if !post.impact_observed? {
        return Some(ExpectedOutcome::Unaffected);
    }
    if post.full_recovery {
        return Some(ExpectedOutcome::Recovered);
    }
    Some(ExpectedOutcome::Deviated)
}

/// The measured recovery time minus the expected one, in seconds. `None`
/// unless the run measured a recovery time and the estimate has one. Pure.
fn recovery_delta_s(estimate: &Estimate, post: Option<&PostResult>) -> Option<f64> {
    let measured_s = post?.mttr_s?;
    Some(measured_s - estimate.expected_recovery_s?)
}

/// Whether the estimate said whether data is lost as the run measured it:
/// lost when the measured RPO is above 0. `None` unless the estimate says
/// and the run measured an RPO. Pure.
fn data_loss_correct(estimate: &Estimate, objectives: Option<&ObjectiveOutcome>) -> Option<bool> {
    let lost_s = objectives?.rpo_measured_s?;
    Some(estimate.expected_data_loss? == (lost_s > 0.0))
}

/// Run every hypothesis probe once, returning the sample results and
/// whether all probes passed their tolerance in this round.
pub(super) fn sample_probe_round(
    hypothesis: &Hypothesis,
    executor: &dyn ActivityExecutor,
) -> (Vec<ActivityResult>, bool) {
    let round: Vec<ActivityResult> = hypothesis
        .probes
        .iter()
        .map(|probe| sample_probe(probe, executor))
        .collect();
    let all_within_tolerance = round
        .iter()
        .all(|sample| sample.status == ActivityStatus::Succeeded);
    (round, all_within_tolerance)
}

/// Flatten per-probe samples into journal [`ProbeSample`]s tagged with
/// `phase`, in collection order per probe. A sample of a probe of
/// `hypothesis` whose tolerance reads a number keeps the number it read.
pub(crate) fn samples_for_journal(
    phase: SamplePhase,
    samples: &ProbeSamples,
    hypothesis: &Hypothesis,
) -> Vec<ProbeSample> {
    // Sized up front: a long run has thousands of samples, and growing the
    // vector would copy them over and over.
    let mut journal = Vec::with_capacity(samples.iter().map(|(_, results)| results.len()).sum());
    for (name, results) in samples {
        let reads_number = reads_number(hypothesis, name);
        journal.extend(results.iter().map(|r| ProbeSample {
            probe: name.clone(),
            phase,
            ts_ns: r.started_at_ns,
            duration_ms: r.duration_ms,
            ok: r.status == ActivityStatus::Succeeded,
            reading: reading_of(r, reads_number),
        }));
    }
    journal
}

/// The number a sample read, when its probe reads one.
pub(super) fn reading_of(sample: &ActivityResult, reads_number: bool) -> Option<f64> {
    if !reads_number {
        return None;
    }
    sample.output.as_deref().and_then(crate::engine::reading)
}

/// Whether the probe `name` of `hypothesis` has a tolerance that reads a
/// number.
pub(super) fn reads_number(hypothesis: &Hypothesis, name: &str) -> bool {
    hypothesis
        .probes
        .iter()
        .filter(|probe| probe.name == name)
        .any(|probe| {
            probe
                .tolerance
                .as_ref()
                .is_some_and(Tolerance::reads_number)
        })
}

/// Append one round of samples to the per-probe map.
pub(super) fn append_round(per_probe: &mut ProbeSampleMap, round: Vec<ActivityResult>) {
    for sample in round {
        per_probe
            .entry(sample.name.clone())
            .or_default()
            .push(sample);
    }
}

/// Collect during-phase probe samples into `per_probe`, one round every
/// `interval`, until the method finishes (signalled by `stop_rx`
/// disconnecting) or `max_samples` rounds have been taken.
///
/// Samples are written to the shared map incrementally so the caller can
/// still use whatever was collected if the sampling thread panics mid-run.
pub(crate) fn collect_during_samples(
    hypothesis: &Hypothesis,
    executor: &dyn ActivityExecutor,
    interval: Duration,
    max_samples: u32,
    stop_rx: &Receiver<()>,
    per_probe: &Mutex<ProbeSampleMap>,
) {
    for round in 0..max_samples {
        let (samples, _) = sample_probe_round(hypothesis, executor);
        {
            let mut guard = per_probe
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            append_round(&mut guard, samples);
        }
        if round + 1 == max_samples {
            break;
        }
        // The receive timeout doubles as the inter-sample pause: it returns
        // early (`Disconnected`) as soon as the runner drops the stop sender,
        // so a fast method incurs no sampling latency.
        match stop_rx.recv_timeout(interval) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Collect post-phase probe samples, one round every `interval`, until every
/// probe passes its tolerance (recovery detected), `timeout` elapses, or the
/// run is cancelled. Always takes at least one round, so a system that has
/// already recovered is observed without any added latency. When `timeout`
/// ends before the next round is due, the pause is cut short and the last
/// round starts when `timeout` ends: a system back by then is seen back.
pub(crate) fn collect_post_samples(
    hypothesis: &Hypothesis,
    executor: &dyn ActivityExecutor,
    interval: Duration,
    timeout: Duration,
    cancellation_token: Option<&CancellationToken>,
) -> ProbeSamples {
    let mut per_probe = ProbeSampleMap::new();
    let deadline = Instant::now() + timeout;

    loop {
        let (samples, recovered) = sample_probe_round(hypothesis, executor);
        append_round(&mut per_probe, samples);

        let cancelled = cancellation_token.is_some_and(CancellationToken::is_cancelled);
        if recovered || cancelled {
            break;
        }
        // Once the window has ended, the round just taken was the last.
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(interval.min(left));
    }

    per_probe.into_iter().collect()
}

/// Build a `DuringResult` from probe samples collected while fault injection
/// was active. `sample_interval_s` is the actual interval the sampler ran
/// with. Returns `None` if no samples were collected.
pub(crate) fn build_during_result(
    started_at_ns: i64,
    ended_at_ns: i64,
    sample_interval_s: f64,
    probe_samples: &[(String, Vec<ActivityResult>)],
) -> Option<DuringResult> {
    if probe_samples.is_empty() {
        return None;
    }

    // Nanosecond delta converted to seconds; i64 → f64 precision loss is
    // acceptable for human-readable fault duration display.
    #[allow(clippy::cast_precision_loss)]
    let fault_active_s = (ended_at_ns - started_at_ns) as f64 / 1_000_000_000.0;

    let probes: Vec<ProbeDuring> = probe_samples
        .iter()
        .map(|(name, samples)| {
            // Sample counts in chaos experiments are always << u32::MAX.
            #[allow(clippy::cast_possible_truncation)]
            let total = samples.len() as u32;
            // Sample counts in chaos experiments are always << u32::MAX.
            #[allow(clippy::cast_possible_truncation)]
            let failed = samples
                .iter()
                .filter(|s| s.status == ActivityStatus::Failed)
                .count() as u32;
            // u64 → f64 precision loss is acceptable for millisecond statistics display.
            #[allow(clippy::cast_precision_loss)]
            let durations: Vec<f64> = samples.iter().map(|s| s.duration_ms as f64).collect();
            // usize → f64 precision loss is acceptable for mean calculation with small N.
            #[allow(clippy::cast_precision_loss)]
            let mean = if durations.is_empty() {
                0.0
            } else {
                durations.iter().sum::<f64>() / durations.len() as f64
            };
            let max = durations.iter().copied().fold(f64::NAN, f64::max);
            let min = durations.iter().copied().fold(f64::NAN, f64::min);
            let breached_at_ns = samples
                .iter()
                .find(|s| s.status == ActivityStatus::Failed)
                .map(|s| s.started_at_ns);

            ProbeDuring {
                name: name.clone(),
                samples: total,
                mean,
                max,
                min,
                error_rate: if total > 0 {
                    f64::from(failed) / f64::from(total)
                } else {
                    0.0
                },
                breached_at_ns,
                breach_count: failed,
            }
        })
        .collect();

    Some(DuringResult {
        started_at_ns,
        ended_at_ns,
        fault_active_s,
        sample_interval_s,
        probes,
    })
}

/// What the steady-state probes saw of an outage after the method started.
struct OutageSeen {
    /// The start of the first failing sample.
    started_at_ns: i64,
    /// For each probe that failed, the start of its first passing sample
    /// after its last failure, or of that failure when none passed after
    /// it: the latest over the probes.
    back_at_ns: i64,
}

/// The outage that `samples` saw, or `None` when no sample failed. Two
/// passes over the samples, the failures first. Pure.
fn outage_seen(samples: &[ProbeSample]) -> Option<OutageSeen> {
    let mut probes: Vec<ProbeOutage<'_>> = Vec::new();
    for sample in samples.iter().filter(|sample| !sample.ok) {
        match probes.iter_mut().find(|seen| seen.probe == sample.probe) {
            Some(seen) => seen.failed(sample.ts_ns),
            None => probes.push(ProbeOutage::new(&sample.probe, sample.ts_ns)),
        }
    }
    for sample in samples.iter().filter(|sample| sample.ok) {
        if let Some(seen) = probes.iter_mut().find(|seen| seen.probe == sample.probe) {
            seen.passed(sample.ts_ns);
        }
    }
    Some(OutageSeen {
        started_at_ns: probes.iter().map(|seen| seen.first_failed_at_ns).min()?,
        back_at_ns: probes.iter().map(ProbeOutage::back_at_ns).max()?,
    })
}

/// What one probe saw of an outage.
struct ProbeOutage<'a> {
    probe: &'a str,
    first_failed_at_ns: i64,
    last_failed_at_ns: i64,
    /// The first passing sample after the last failure, once one is seen.
    passed_at_ns: Option<i64>,
}

impl<'a> ProbeOutage<'a> {
    fn new(probe: &'a str, failed_at_ns: i64) -> Self {
        Self {
            probe,
            first_failed_at_ns: failed_at_ns,
            last_failed_at_ns: failed_at_ns,
            passed_at_ns: None,
        }
    }

    fn failed(&mut self, at_ns: i64) {
        self.first_failed_at_ns = self.first_failed_at_ns.min(at_ns);
        self.last_failed_at_ns = self.last_failed_at_ns.max(at_ns);
    }

    /// Count a passing sample. Call it once every failure is counted. The
    /// samples may come in any order, so the earliest pass is kept.
    fn passed(&mut self, at_ns: i64) {
        if at_ns > self.last_failed_at_ns {
            self.passed_at_ns = Some(self.passed_at_ns.map_or(at_ns, |first| first.min(at_ns)));
        }
    }

    /// The first passing sample after the last failure, or that failure
    /// when none passed after it.
    fn back_at_ns(&self) -> i64 {
        self.passed_at_ns.unwrap_or(self.last_failed_at_ns)
    }
}

/// `post` timed from the outage that `run_samples` saw: the samples of the
/// steady-state probes from the start of the method, those of the during
/// phase and those of `post`. The time to recovery runs from the first
/// failing sample to the first passing sample after the last failure,
/// when the post phase ended recovered. A run whose samples never failed
/// saw no outage, so it has no time to recovery: it is no evidence of
/// recovery, and any clock `post` held (as a stored journal read again
/// may) is cleared. Pure.
pub(crate) fn timed_from_outage(post: PostResult, run_samples: &[ProbeSample]) -> PostResult {
    let Some(outage) = outage_seen(run_samples) else {
        return PostResult {
            mttr_s: None,
            impact_observed: Some(false),
            outage_started_at_ns: None,
            recovered_at_ns: None,
            ..post
        };
    };
    let recovered_at_ns = post.full_recovery.then_some(outage.back_at_ns);
    // Nanosecond delta to seconds; i64 → f64 precision loss acceptable
    // for human-readable recovery time display.
    #[allow(clippy::cast_precision_loss)]
    let mttr_s = recovered_at_ns.map(|at| (at - outage.started_at_ns) as f64 / 1_000_000_000.0);
    PostResult {
        mttr_s,
        impact_observed: Some(true),
        outage_started_at_ns: Some(outage.started_at_ns),
        recovered_at_ns,
        ..post
    }
}

/// Build a `PostResult` from probe samples collected after method completion
/// to measure system recovery. Its time to recovery is timed from the
/// outage `run_samples` saw ([`timed_from_outage`]): the samples of the run
/// from the start of the method, those in `probe_samples` among them.
/// Returns `None` if no samples were collected.
pub(crate) fn build_post_result(
    started_at_ns: i64,
    ended_at_ns: i64,
    probe_samples: &[(String, Vec<ActivityResult>)],
    run_samples: &[ProbeSample],
) -> Option<PostResult> {
    if probe_samples.is_empty() {
        return None;
    }

    // Nanosecond delta converted to seconds; i64 → f64 precision loss is
    // acceptable for human-readable post-phase duration display.
    #[allow(clippy::cast_precision_loss)]
    let duration_s = (ended_at_ns - started_at_ns) as f64 / 1_000_000_000.0;
    // Total sample counts in chaos experiments are always << u32::MAX.
    #[allow(clippy::cast_possible_truncation)]
    let total_samples = probe_samples.iter().map(|(_, s)| s.len()).sum::<usize>() as u32;

    let probes: Vec<ProbePost> = probe_samples
        .iter()
        .map(|(name, samples)| {
            // u64 → f64 precision loss is acceptable for millisecond statistics display.
            #[allow(clippy::cast_precision_loss)]
            let sample_ms: Vec<f64> = samples.iter().map(|s| s.duration_ms as f64).collect();
            // usize → f64 precision loss is acceptable for mean calculation with small N.
            #[allow(clippy::cast_precision_loss)]
            let mean = if sample_ms.is_empty() {
                0.0
            } else {
                sample_ms.iter().sum::<f64>() / sample_ms.len() as f64
            };
            let mut sorted = sample_ms.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let p95 = if sorted.is_empty() {
                0.0
            } else {
                // Percentile index computation: usize → f64 and f64 → usize casts
                // are acceptable for small sample sizes used in chaos probe sampling.
                #[allow(
                    clippy::cast_precision_loss,
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss
                )]
                let idx = ((sorted.len() as f64 * 0.95) as usize).min(sorted.len() - 1);
                sorted[idx]
            };
            let failed = samples
                .iter()
                .filter(|s| s.status == ActivityStatus::Failed)
                .count();
            // usize → f64 precision loss is acceptable for error rate display.
            #[allow(clippy::cast_precision_loss)]
            let error_rate = if samples.is_empty() {
                0.0
            } else {
                failed as f64 / samples.len() as f64
            };
            // A probe has returned to baseline when its most recent sample
            // passed -- earlier failures are fine as long as the probe
            // recovered by the end of the post-phase sampling window.
            let returned_to_baseline = samples
                .last()
                .is_some_and(|s| s.status == ActivityStatus::Succeeded);
            let recovery_time_s = if failed == 0 {
                0.0
            } else {
                // Recovery point: the first succeeding sample after the last
                // failure, or the last (failing) sample when the probe never
                // recovered within the sampling window.
                let last_failure_idx = samples
                    .iter()
                    .rposition(|s| s.status == ActivityStatus::Failed)
                    .unwrap_or(0);
                let recovery_marker_ns = samples
                    .get(last_failure_idx + 1)
                    .map_or(samples[last_failure_idx].started_at_ns, |s| s.started_at_ns);
                // Nanosecond delta to seconds; i64 → f64 precision loss acceptable
                // for human-readable recovery time display.
                #[allow(clippy::cast_precision_loss)]
                let secs = (recovery_marker_ns - started_at_ns) as f64 / 1_000_000_000.0;
                secs
            };

            ProbePost {
                name: name.clone(),
                mean,
                p95,
                error_rate,
                returned_to_baseline,
                recovery_time_s,
            }
        })
        .collect();

    let full_recovery = probes.iter().all(|p| p.returned_to_baseline);
    let recovery_time_s = probes
        .iter()
        .map(|p| p.recovery_time_s)
        .fold(0.0_f64, f64::max);

    let post = PostResult {
        started_at_ns,
        ended_at_ns,
        duration_s,
        samples: total_samples,
        probes,
        recovery_time_s,
        full_recovery,
        mttr_s: None,
        impact_observed: None,
        outage_started_at_ns: None,
        recovered_at_ns: None,
    };
    Some(timed_from_outage(post, run_samples))
}
