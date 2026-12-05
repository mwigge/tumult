//! Activity execution: hypothesis evaluation, single/parallel activity
//! execution, and rollback handling.

use crate::controls::{panic_message, ControlRegistry, LifecycleEvent};
use crate::engine::evaluate_tolerance;
use crate::execution::{
    make_result, partition_background, should_rollback, ResultParams, RollbackStrategy,
};
use crate::types::{
    Activity, ActivityResult, ActivityStatus, ActivityType, Experiment, Hypothesis,
    HypothesisResult, SpanId, TraceId,
};

use opentelemetry::trace::{TraceContextExt, Tracer};
use opentelemetry::KeyValue;
use tokio_util::sync::CancellationToken;

use super::telemetry::{
    current_span_id, current_trace_id, epoch_nanos_now, fault_attributes, plugin_name, probe_end,
    set_span_status_from_outcome, target_attributes,
};
use super::{ActivityExecutor, ActivityOutcome, TRACER_NAME};

/// The error of a probe that ran and read a value outside its tolerance.
pub(crate) const OUTSIDE_TOLERANCE: &str = "the output is outside the tolerance";

/// Evaluate a steady-state hypothesis by running its probes. A probe that
/// panics is a failed probe: the hypothesis is not met, and the run goes
/// on to its rollbacks and its journal.
pub(crate) fn evaluate_hypothesis(
    hypothesis: &Hypothesis,
    executor: &dyn ActivityExecutor,
    controls: &ControlRegistry,
) -> HypothesisResult {
    let mut probe_results = Vec::with_capacity(hypothesis.probes.len());
    let mut all_met = true;

    for probe in &hypothesis.probes {
        // The step is judged against its tolerance where it runs.
        let result = contained(probe, "hypothesis probe", || {
            execute_single_activity(probe, executor, controls, None)
        });

        if result.status != ActivityStatus::Succeeded {
            all_met = false;
        }

        probe_results.push(result);
    }

    HypothesisResult {
        title: hypothesis.title.clone(),
        met: all_met,
        probe_results,
    }
}

/// Check whether a probe outcome satisfies the probe's tolerance.
///
/// Execution must succeed first. When a tolerance is defined, output is parsed as JSON (falling back
/// to a raw string) and evaluated against it; a missing output cannot be
/// evaluated and counts as a failure. When no tolerance is defined, plain
/// execution success counts.
pub(crate) fn probe_outcome_ok(probe: &Activity, success: bool, output: Option<&str>) -> bool {
    if !success {
        return false;
    }
    let Some(ref tolerance) = probe.tolerance else {
        return success;
    };
    let Some(output) = output else {
        return false;
    };
    // If output isn't valid JSON, evaluate it as a plain string.
    let value = serde_json::from_str::<serde_json::Value>(output)
        .unwrap_or_else(|_| serde_json::Value::String(output.to_string()));
    evaluate_tolerance(&value, tolerance)
}

/// Judge the outcome of a step. A probe that ran and read a value outside
/// its tolerance did not succeed: its span, its metric and its result all
/// say so. The output is kept, so a reader sees what the probe read.
fn judged(activity: &Activity, outcome: ActivityOutcome) -> ActivityOutcome {
    if activity.activity_type != ActivityType::Probe || !outcome.success {
        return outcome;
    }
    if probe_outcome_ok(activity, true, outcome.output.as_deref()) {
        return outcome;
    }
    ActivityOutcome {
        success: false,
        error: Some(OUTSIDE_TOLERANCE.into()),
        ..outcome
    }
}

/// Hand a step to the executor. A step that runs under a token can be ended
/// by it: a halt or a stop does not wait for the step. Rollbacks and the
/// probes of the steady state run without one.
fn dispatch(
    activity: &Activity,
    executor: &dyn ActivityExecutor,
    stop: Option<&CancellationToken>,
) -> ActivityOutcome {
    match stop {
        Some(stop) => executor.execute_until(activity, stop),
        None => executor.execute(activity),
    }
}

/// Execute a single activity with `OTel` instrumentation.
///
/// Extracted so both foreground and background paths share the same logic.
fn execute_single_activity(
    activity: &Activity,
    executor: &dyn ActivityExecutor,
    controls: &ControlRegistry,
    cancellation: Option<&CancellationToken>,
) -> ActivityResult {
    controls.emit(&LifecycleEvent::BeforeActivity {
        name: activity.name.clone(),
    });

    let _span = enter_step_span(activity);

    let started_at_ns = epoch_nanos_now();
    let start = std::time::Instant::now();
    // Controls can block or request stop themselves. Recheck at the provider
    // dispatch boundary, after BeforeActivity has returned.
    if is_cancelled(cancellation) {
        return ActivityResult {
            name: activity.name.clone(),
            activity_type: activity.activity_type.clone(),
            status: ActivityStatus::Skipped,
            started_at_ns,
            duration_ms: 0,
            output: None,
            error: Some("cancelled before provider dispatch".into()),
            trace_id: current_trace_id(),
            span_id: current_span_id(),
        };
    }
    let outcome = run_judged(activity, executor, cancellation, start);

    let result = make_result(ResultParams {
        activity,
        started_at_ns,
        duration_ms: outcome.duration_ms,
        success: outcome.success,
        output: outcome.output,
        error: outcome.error,
        trace_id: current_trace_id(),
        span_id: current_span_id(),
    });

    controls.emit(&LifecycleEvent::AfterActivity {
        name: activity.name.clone(),
    });

    result
}

/// Take one sample of a hypothesis probe, while the method runs or after
/// it. The sample is judged, traced and counted as a step is, and a probe
/// that panics is a failed sample. A sample fires no control event, and a
/// stop of the run does not end it.
pub(crate) fn sample_probe(probe: &Activity, executor: &dyn ActivityExecutor) -> ActivityResult {
    contained(probe, "probe sample", || {
        let span = enter_step_span(probe);
        let start = std::time::Instant::now();
        let started_at_ns = epoch_nanos_now();
        let outcome = run_judged(probe, executor, None, start);
        let trace_id = current_trace_id();
        let span_id = current_span_id();
        drop(span);
        // Probe durations never exceed u64::MAX milliseconds (~585M years).
        #[allow(clippy::cast_possible_truncation)]
        let elapsed = start.elapsed().as_millis() as u64;
        make_result(ResultParams {
            activity: probe,
            started_at_ns,
            duration_ms: elapsed,
            success: outcome.success,
            output: outcome.output,
            error: outcome.error,
            trace_id,
            span_id,
        })
    })
}

/// Open the span of a step, and make it the current span of this thread
/// until the guard drops. Each run of a step, a sample too, is its own
/// span in the trace of the run.
fn enter_step_span(activity: &Activity) -> opentelemetry::ContextGuard {
    let tracer = opentelemetry::global::tracer(TRACER_NAME);
    let span_name = match activity.activity_type {
        ActivityType::Action => "resilience.action",
        ActivityType::Probe => "resilience.probe",
    };
    let mut attrs = vec![
        KeyValue::new("resilience.action.name", activity.name.clone()),
        KeyValue::new(
            "resilience.activity.type",
            activity.activity_type.to_string(),
        ),
    ];
    attrs.extend(target_attributes(activity));
    attrs.extend(fault_attributes(activity));
    let span = tracer
        .span_builder(span_name.to_string())
        .with_attributes(attrs)
        .start(&tracer);
    opentelemetry::Context::current_with_span(span).attach()
}

/// Hand a step to the executor and judge what it did. The current span and
/// the metric of the step say what the returned outcome says. `start` is
/// when the step started, for its metric.
fn run_judged(
    activity: &Activity,
    executor: &dyn ActivityExecutor,
    stop: Option<&CancellationToken>,
    start: std::time::Instant,
) -> ActivityOutcome {
    let ran = dispatch(activity, executor, stop);
    let plugin_ran = ran.success;
    let outcome = judged(activity, ran);
    set_span_status_from_outcome(outcome.success, outcome.error.as_deref());

    // Per-operation metrics: every action and probe is counted and timed,
    // tagged with the plugin serving it and the outcome.
    let metrics = tumult_otel::TumultMetrics::global();
    match activity.activity_type {
        ActivityType::Action => tumult_otel::instrument::record_action(
            metrics,
            &plugin_name(activity),
            &activity.name,
            start,
            outcome.success,
        ),
        ActivityType::Probe => tumult_otel::instrument::record_probe(
            metrics,
            &plugin_name(activity),
            &activity.name,
            start,
            probe_end(plugin_ran, outcome.success),
        ),
    }
    outcome
}

/// Execute a foreground activity, containing any provider panic.
///
/// Foreground activities run on the scoped-thread closure itself, so an
/// unwinding provider would escape `std::thread::scope` and abort the whole
/// run — no journal, no rollback, orphaned load processes. A panic is caught
/// here and recorded as a `Failed` result (with the panic message), so the
/// run proceeds to rollback per the configured strategy and ends with a
/// `Failed` status instead.
fn execute_foreground_activity(
    activity: &Activity,
    executor: &dyn ActivityExecutor,
    controls: &ControlRegistry,
    cancellation: Option<&CancellationToken>,
) -> ActivityResult {
    contained(activity, "foreground activity", || {
        execute_single_activity(activity, executor, controls, cancellation)
    })
}

/// Run `step` of `activity`, and turn a panic in it into a `Failed` result
/// with the panic message as its error. `what` names the step in the log
/// line.
fn contained(
    activity: &Activity,
    what: &str,
    step: impl FnOnce() -> ActivityResult,
) -> ActivityResult {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(step));
    outcome.unwrap_or_else(|panic| {
        let message = panic_message(&*panic);
        tracing::error!(
            activity = %activity.name,
            panic = %message,
            "{what} panicked"
        );
        ActivityResult {
            name: activity.name.clone(),
            activity_type: activity.activity_type.clone(),
            status: ActivityStatus::Failed,
            started_at_ns: epoch_nanos_now(),
            duration_ms: 0,
            output: None,
            error: Some(format!("activity panicked: {message}")),
            // The panic unwound past the activity span; record the run's trace
            // (still attached on this thread) so the journal keeps one trace.
            trace_id: current_trace_id(),
            span_id: SpanId::empty(),
        }
    })
}

/// A counting gate that caps how many background faults execute concurrently
/// and records the peak concurrency observed.
///
/// This is the enforceable, in-process half of the blast-radius knob: it
/// bounds the number of background method activities running at the same
/// instant on this host. It does **not** — and cannot — bound faults injected
/// by other processes, other Tumult runs, or the wider cluster; that boundary
/// is documented on [`crate::types::Experiment::max_concurrent_faults`].
struct FaultGate {
    cap: Option<usize>,
    state: std::sync::Mutex<GateState>,
    available: std::sync::Condvar,
}

#[derive(Default)]
struct GateState {
    active: usize,
    peak: u32,
}

impl FaultGate {
    fn new(cap: Option<u32>) -> Self {
        Self {
            cap: cap.map(|c| c as usize),
            state: std::sync::Mutex::new(GateState::default()),
            available: std::sync::Condvar::new(),
        }
    }

    /// Block until a slot is free (when a cap is set), then mark one fault
    /// active, updating the observed peak. The returned [`GatePermit`]
    /// releases the slot on drop, so a panic in the gated activity cannot
    /// leak the slot and deadlock threads waiting on the condvar.
    fn acquire(&self, cancellation: Option<&CancellationToken>) -> Option<GatePermit<'_>> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cap) = self.cap {
            while state.active >= cap {
                if is_cancelled(cancellation) {
                    return None;
                }
                state = self
                    .available
                    .wait_timeout(state, CANCEL_POLL_INTERVAL)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
        }
        if is_cancelled(cancellation) {
            return None;
        }
        state.active += 1;
        // Background fault counts never approach u32::MAX.
        #[allow(clippy::cast_possible_truncation)]
        let active = state.active as u32;
        state.peak = state.peak.max(active);
        Some(GatePermit { gate: self })
    }

    /// Release a slot, waking one waiter.
    fn release(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.active = state.active.saturating_sub(1);
        drop(state);
        self.available.notify_one();
    }

    fn peak(&self) -> u32 {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .peak
    }
}

/// RAII permit for a [`FaultGate`] slot: dropping it releases the slot.
struct GatePermit<'a> {
    gate: &'a FaultGate,
}

impl Drop for GatePermit<'_> {
    fn drop(&mut self) {
        self.gate.release();
    }
}

/// Execute a list of activities in list order. A foreground activity runs
/// to its end before the next activity starts. A background activity starts
/// at its place in the list, on a scoped thread, and the next activity
/// starts at once; `max_concurrent_faults` caps how many background
/// activities run at once (the enforceable blast-radius limit). Every
/// background activity is joined after the last foreground one ends.
///
/// If a cancellation token is provided and cancelled, no activity starts
/// after that, and the results collected so far are returned (background
/// activities already started are still joined).
///
/// Returns the foreground results, then the background ones, each in list
/// order, plus the peak number of background faults observed running
/// concurrently.
pub(crate) fn execute_activities(
    activities: &[Activity],
    executor: &(dyn ActivityExecutor + Sync),
    controls: &ControlRegistry,
    cancellation_token: Option<&CancellationToken>,
    max_concurrent_faults: Option<u32>,
) -> (Vec<ActivityResult>, u32) {
    let (foreground, background) = partition_background(activities);

    // Capacity: foreground results first, then background joined at end.
    let mut fg_results = Vec::with_capacity(foreground.len());

    let gate = FaultGate::new(max_concurrent_faults);
    let gate_ref = &gate;

    // Walk the list inside one scope: a background activity is spawned on a
    // scoped OS thread when the walk reaches it, and a foreground one runs on
    // this thread. `std::thread::scope` guarantees all background threads are
    // joined before the scope exits (i.e. after foreground completes), giving
    // us true concurrency without unsafe lifetime extension.
    let bg_results: Vec<std::result::Result<Option<ActivityResult>, _>> =
        std::thread::scope(|scope| {
            // Each background thread acquires a gate slot before executing, so
            // no more than `max_concurrent_faults` run at the same time. Scoped
            // OS threads don't inherit the thread-local OTel context, so
            // capture it here and attach it inside each thread — that way all
            // activities of a run share one trace.
            let parent_cx = opentelemetry::Context::current();
            let mut handles = Vec::with_capacity(background.len());

            // Foreground and background dispatch share cancellation-aware pauses.
            for activity in activities {
                if activity.background {
                    let parent_cx = parent_cx.clone();
                    handles.push(scope.spawn(move || {
                        // RAII permit: releases the gate slot even if the activity
                        // panics, so other gated threads can never deadlock.
                        let _permit = gate_ref.acquire(cancellation_token)?;
                        let _cx_guard = parent_cx.attach();
                        execute_pending_activity(activity, executor, controls, cancellation_token)
                    }));
                    continue;
                }
                let Some(result) =
                    execute_pending_activity(activity, executor, controls, cancellation_token)
                else {
                    break;
                };
                fg_results.push(result);
            }

            // Join background threads (scope exit would also do this, but collect
            // the results explicitly so we can handle panics below).
            handles
                .into_iter()
                .map(std::thread::ScopedJoinHandle::join)
                .collect()
        });

    // Foreground results first, then background -- preserving the expected ordering
    // (foreground is the "primary" execution path; background runs alongside it).
    let mut results = fg_results;
    results.reserve(background.len());

    for (activity, join_result) in background.iter().zip(bg_results) {
        match join_result {
            Ok(Some(activity_result)) => results.push(activity_result),
            Ok(None) => {}
            Err(_panic) => {
                tracing::error!(activity = %activity.name, "background activity panicked");
                results.push(ActivityResult {
                    name: activity.name.clone(),
                    activity_type: activity.activity_type.clone(),
                    status: ActivityStatus::Failed,
                    started_at_ns: epoch_nanos_now(),
                    duration_ms: 0,
                    output: None,
                    error: Some("background activity panicked".to_string()),
                    trace_id: TraceId::empty(),
                    span_id: SpanId::empty(),
                });
            }
        }
    }

    (results, gate.peak())
}

/// Bound stop latency while waiting on a synchronous pause or fault gate.
const CANCEL_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(10);

pub(super) fn is_cancelled(token: Option<&CancellationToken>) -> bool {
    token.is_some_and(CancellationToken::is_cancelled)
}

pub(super) fn wait_pause(seconds: Option<f64>, token: Option<&CancellationToken>) -> bool {
    let Some(seconds) = seconds.filter(|s| *s > 0.0 && s.is_finite()) else {
        return !is_cancelled(token);
    };
    // Validation refuses a pause longer than a duration can hold. For a
    // caller that does not validate, it is skipped, as an infinite one is.
    let duration = match std::time::Duration::try_from_secs_f64(seconds) {
        Ok(duration) => duration,
        Err(error) => {
            tracing::warn!(pause_s = seconds, error = %error, "pause skipped");
            return !is_cancelled(token);
        }
    };
    let started = std::time::Instant::now();
    while started.elapsed() < duration {
        if is_cancelled(token) {
            return false;
        }
        std::thread::sleep(CANCEL_POLL_INTERVAL.min(duration.saturating_sub(started.elapsed())));
    }
    !is_cancelled(token)
}

fn pause_activity(
    activity: &Activity,
    phase: &str,
    seconds: Option<f64>,
    token: Option<&CancellationToken>,
) -> bool {
    let Some(seconds) = seconds.filter(|s| *s > 0.0 && s.is_finite()) else {
        return !is_cancelled(token);
    };
    let cx = opentelemetry::Context::current();
    cx.span().add_event(
        format!("experiment.pause.{phase}"),
        vec![
            KeyValue::new("activity.name", activity.name.clone()),
            KeyValue::new("pause_seconds", seconds),
        ],
    );
    let continued = wait_pause(Some(seconds), token);
    cx.span().add_event(
        format!("experiment.resume.{phase}"),
        vec![KeyValue::new("activity.name", activity.name.clone())],
    );
    continued
}

fn execute_pending_activity(
    activity: &Activity,
    executor: &dyn ActivityExecutor,
    controls: &ControlRegistry,
    token: Option<&CancellationToken>,
) -> Option<ActivityResult> {
    if !pause_activity(activity, "before", activity.pause_before_s, token) {
        return None;
    }
    let result = execute_foreground_activity(activity, executor, controls, token);
    pause_activity(activity, "after", activity.pause_after_s, token);
    Some(result)
}

/// Run `experiment`'s rollback activities, if any, and if `strategy` calls
/// for rollbacks given `needs_rollback` (the run deviated, or it
/// failed/was interrupted after a fault-injecting activity started — see
/// [`RollbackStrategy::OnDeviation`]). Wraps execution in a
/// `resilience.rollback` span and the `BeforeRollback`/`AfterRollback`
/// lifecycle events. Returns an empty vec if rollbacks are skipped.
pub(crate) fn run_rollbacks(
    experiment: &Experiment,
    executor: &std::sync::Arc<dyn ActivityExecutor>,
    controls: &std::sync::Arc<ControlRegistry>,
    strategy: &RollbackStrategy,
    needs_rollback: bool,
) -> Vec<ActivityResult> {
    if experiment.rollbacks.is_empty() || !should_rollback(strategy, needs_rollback) {
        return vec![];
    }

    controls.emit(&LifecycleEvent::BeforeRollback);
    let rb_tracer = opentelemetry::global::tracer(TRACER_NAME);
    let rb_span = rb_tracer
        .span_builder("resilience.rollback")
        .start(&rb_tracer);
    let rb_cx = opentelemetry::Context::current_with_span(rb_span);
    let _rb_guard = rb_cx.attach();
    let results =
        execute_rollback_activities(&experiment.rollbacks, executor.as_ref(), controls.as_ref());
    let metrics = tumult_otel::TumultMetrics::global();
    for r in &results {
        tumult_otel::instrument::record_rollback(
            metrics,
            &r.name,
            r.status == ActivityStatus::Succeeded,
        );
    }
    controls.emit(&LifecycleEvent::AfterRollback);
    results
}

/// Execute rollback activities. Unlike `execute_activities`, this function
/// continues executing remaining rollbacks even if one fails, logging a
/// warning for each failure.
fn execute_rollback_activities(
    activities: &[Activity],
    executor: &dyn ActivityExecutor,
    controls: &ControlRegistry,
) -> Vec<ActivityResult> {
    activities
        .iter()
        .map(|activity| {
            let result = execute_foreground_activity(activity, executor, controls, None);
            if result.status == ActivityStatus::Failed {
                tracing::warn!(
                    activity = %activity.name,
                    error = ?result.error,
                    "rollback activity failed, continuing with remaining rollbacks"
                );
            }
            result
        })
        .collect()
}
