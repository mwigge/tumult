//! `run_experiment` — the five-phase experiment orchestrator.

use std::sync::Arc;
use std::time::Instant;

use tokio_util::sync::CancellationToken;

use crate::controls::{ControlRegistry, LifecycleEvent};
use crate::engine::{conclude, Conclusion, RunFacts};
use crate::execution::{actions_succeeded as method_actions_succeeded, probes_held};
use crate::tool_policy::ToolPolicyRecord;
use crate::types::{
    ActivityStatus, ActivityType, BlastRadiusRecord, Experiment, ExperimentStatus,
    HypothesisResult, Journal, ObjectiveOutcome, PostResult, SamplePhase, TargetVersion,
};

use opentelemetry::trace::{TraceContextExt, Tracer};
use opentelemetry::KeyValue;

use super::activity::{evaluate_hypothesis, execute_activities, run_rollbacks};
use super::guard::{finish_guard_monitor, spawn_guard_monitor, Watched};
use super::load::{self, LoadEnd};
use super::looks;
use super::nfr;
use super::phases::{
    build_post_result, collect_post_samples, compute_analysis, samples_for_journal,
};
use super::sampler::{finish_during_sampler, spawn_during_sampler};
use super::settle::{settle_run, Due};
use super::telemetry::{epoch_nanos_now, make_interrupted_journal};
use super::{ActivityExecutor, RunConfig, RunnerError, SamplingConfig, TRACER_NAME};

/// Execute only the rollback phase of `experiment` — orphan recovery for a
/// run whose owning process died mid-fault (e.g. tumultd killed with
/// `SIGKILL`). Always rolls back (`RollbackStrategy::Always`,
/// `needs_rollback = true`), since an orphaned `running`/`stopping` run may
/// have a fault active. Rollback failures are recorded on the returned
/// results, not raised — the caller audits them per activity.
pub fn run_orphan_rollback(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<ControlRegistry>,
) -> Vec<crate::types::ActivityResult> {
    run_rollbacks(
        experiment,
        executor,
        controls,
        &crate::execution::RollbackStrategy::Always,
        true,
    )
}

/// Whether `experiment` rolls back only once its method started, and no
/// step of its method started: the target is as the run found it. It goes
/// by the steps, not by what stopped the run: a step that started and was
/// ended at once may have left its fault, so it is undone. A skipped step
/// was stopped before its provider got it.
#[must_use]
pub fn injected_nothing(
    experiment: &Experiment,
    method_results: &[crate::types::ActivityResult],
) -> bool {
    experiment.rollbacks_only_after_method
        && method_results
            .iter()
            .all(|result| result.status == ActivityStatus::Skipped)
}

/// Fail the first step of the method, whose outage `guard` waited for and no
/// look saw.
fn outage_not_seen(method_results: &mut [crate::types::ActivityResult], guard: &str) {
    let Some(fault) = method_results
        .first_mut()
        .filter(|step| step.status == ActivityStatus::Succeeded)
    else {
        return;
    };
    fault.status = ActivityStatus::Failed;
    fault.error = Some(format!(
        "the outage was not seen: the step says that it ran, and each look of the guard '{guard}' \
         found the target healthy. So this run shows nothing. The step did nothing, or the target \
         was back before the next look. Check what the step does there, then run it again"
    ));
}

/// Run an experiment through the five-phase lifecycle with the
/// probe-sampling cadence of its `recovery` block (see
/// [`SamplingConfig::for_experiment`]).
///
/// This is the main entry point for experiment execution. It takes an
/// experiment definition, an executor for running activities, a controls
/// registry for lifecycle hooks, and a run configuration.
///
/// Returns a Journal containing the complete experiment results.
///
/// # Errors
///
/// Returns [`RunnerError::EmptyMethod`] if the experiment has no method steps,
/// [`RunnerError::InvalidRecovery`] if its recovery window cannot be watched,
/// and [`RunnerError::LoadStart`] if the declared load has no adapter or does
/// not start; no fault runs then.
pub fn run_experiment(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<ControlRegistry>,
    config: &RunConfig,
) -> Result<Journal, RunnerError> {
    let sampling = SamplingConfig::for_experiment(experiment)?;
    run_experiment_with_sampling(experiment, executor, controls, config, &sampling)
}

/// Run an experiment through the five-phase lifecycle with an explicit
/// probe-sampling cadence.
///
/// Like [`run_experiment`], but `sampling` controls the during-phase probe
/// sampling interval and the post-phase recovery window. The `recovery`
/// block of the experiment is not read.
///
/// # Errors
///
/// Returns [`RunnerError::EmptyMethod`] if the experiment has no method steps,
/// [`RunnerError::LoadStart`] if the declared load has no adapter or does
/// not start, and [`RunnerError::UnknownSlo`] if an objective names an SLO
/// the config does not hold; no fault runs then.
#[allow(clippy::too_many_lines)]
// run_experiment_with_sampling is a top-level orchestrator; splitting it
// further would harm readability.
pub fn run_experiment_with_sampling(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<ControlRegistry>,
    config: &RunConfig,
    sampling: &SamplingConfig,
) -> Result<Journal, RunnerError> {
    crate::slo::check_named(&experiment.nfr, &config.slos)?;
    // The tool policy judges the whole plan before anything runs: a run
    // with a refused step, a refused rollback among them, does not start.
    let tool_policy = executor
        .clear_plan(experiment)
        .map_err(RunnerError::ToolPolicy)?;
    // Every entry point read each value of the host the plan names before
    // the run: the journal names them.
    let tool_policy =
        ToolPolicyRecord::with_host_read(tool_policy, &crate::engine::host_read_of(experiment));
    let had = executor.installed().len();
    match executor.prepare(experiment, config.cancellation_token.as_ref()) {
        Ok(()) => {}
        // A stop while the run was made ready: the run below ends as an
        // interrupted one before its first step.
        Err(_) if super::activity::is_cancelled(config.cancellation_token.as_ref()) => {}
        Err(refusal) => return Err(RunnerError::ToolPolicy(refusal)),
    }
    let tool_policy =
        ToolPolicyRecord::with_packages(tool_policy, executor.installed().split_off(had));
    let journal = run_cleared(experiment, executor, controls, config, sampling)?;
    Ok(Journal {
        tool_policy,
        ..journal
    })
}

/// [`run_experiment_with_sampling`] once the tool policy cleared the plan.
#[allow(clippy::too_many_lines)]
fn run_cleared(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    controls: &Arc<ControlRegistry>,
    config: &RunConfig,
    sampling: &SamplingConfig,
) -> Result<Journal, RunnerError> {
    if config.baseline_mode == super::BaselineMode::Only {
        return run_probe_only(experiment, executor, config);
    }
    let load_executor = experiment
        .load
        .as_ref()
        .map(|declared| load::executor_for(declared, config, Some(executor.as_ref())))
        .transpose()?;
    if experiment.method.is_empty() {
        return Err(RunnerError::EmptyMethod);
    }

    // Check cancellation before starting
    if let Some(ref token) = config.cancellation_token {
        if token.is_cancelled() {
            let now = epoch_nanos_now();
            return Ok(make_interrupted_journal(
                experiment,
                config.id_of_the_run(),
                now,
            ));
        }
    }

    let run = RunStart {
        experiment,
        executor,
        controls,
        config,
        experiment_id: config.id_of_the_run(),
        started: Instant::now(),
        started_at_ns: epoch_nanos_now(),
    };

    // -- Root span: resilience.experiment wraps the entire lifecycle.
    let tracer = opentelemetry::global::tracer(TRACER_NAME);
    let exp_span = {
        let mut root_attrs = vec![
            KeyValue::new("resilience.experiment.title", experiment.title.clone()),
            KeyValue::new("resilience.experiment.id", run.experiment_id.clone()),
            KeyValue::new("resilience.test.kind", experiment.kind.to_string()),
        ];
        root_attrs.extend(super::telemetry::experiment_target_attributes(
            experiment,
            config.environment_of(experiment),
        ));
        let builder = tracer
            .span_builder("resilience.experiment")
            .with_attributes(root_attrs);
        // If a parent context was provided (e.g. from an MCP tool span), use it
        // so the experiment span is linked into the caller's trace.
        if let Some(ref parent_cx) = config.parent_context {
            builder.start_with_context(&tracer, parent_cx)
        } else {
            builder.start(&tracer)
        }
    };
    let exp_cx = opentelemetry::Context::current_with_span(exp_span);
    let _exp_guard = exp_cx.attach();

    // Structured audit log: experiment start.  Fields are consumed by SIEM
    // pipelines and audit tooling for compliance / change traceability.
    // Logged under the root span, so the line carries the trace of its run.
    let audit_user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "unknown".to_string());
    tracing::info!(
        experiment_id = %run.experiment_id,
        experiment_title = %experiment.title,
        user = %audit_user,
        started_at_ns = run.started_at_ns,
        "experiment.started"
    );

    // -- Phase 0: Record Estimate
    controls.emit(&LifecycleEvent::BeforeExperiment);

    // -- Hypothesis BEFORE
    let hypothesis_before = run_hypothesis_phase(
        experiment,
        executor.as_ref(),
        controls.as_ref(),
        "resilience.hypothesis.before",
    );

    let hypothesis_before_met = hypothesis_before.as_ref().map(|h| h.met);

    // If hypothesis before failed, abort -- skip method, go to rollbacks
    if hypothesis_before_met == Some(false) {
        let ended = run.ended(ExperimentStatus::Aborted);

        // Run rollbacks if strategy says so and there are rollbacks to run,
        // unless the experiment runs them only once its method started.
        let rollback_results = run.settle(!experiment.rollbacks_only_after_method, true);

        return Ok(run.finish(Journal {
            steady_state_before: hypothesis_before,
            rollback_results,
            ..ended
        }));
    }

    // -- Phase 1: Baseline -- what is normal, measured once the hypothesis
    // held, so a target that is down ends the run at once. It is evidence:
    // the probes are judged by the tolerances they declare.
    let baseline_result = (config.baseline_mode == super::BaselineMode::Full)
        .then(|| {
            super::baseline::measure(
                experiment,
                executor.as_ref(),
                config.cancellation_token.as_ref(),
            )
        })
        .flatten();

    // -- Check cancellation before method
    if let Some(ref token) = config.cancellation_token {
        if token.is_cancelled() {
            return Ok(run.finish(Journal {
                steady_state_before: hypothesis_before,
                rollback_results: run.settle(false, false),
                ..run.ended(ExperimentStatus::Interrupted)
            }));
        }
    }

    // -- Start load test (background, if configured). A load that does not
    // start ends the run before the method, as a failed run: the controls
    // hear the end, and the root span, the log and the metric get the
    // outcome. The caller gets the error.
    let (load_span_guard, load_handle) = match load::start_load(experiment, load_executor.as_ref())
    {
        Ok(running) => running,
        Err(error) => {
            // A probe of the hypothesis may have left something: it is ended
            // and said here too.
            let ended = run.finish(Journal {
                rollback_results: run.settle(false, false),
                ..run.ended(ExperimentStatus::Failed)
            });
            return Err(match super::settle::left_of(&ended.rollback_results) {
                Some(left) => RunnerError::Left {
                    left: left.to_string(),
                    error: Box::new(error),
                },
                None => error,
            });
        }
    };

    // -- Phase 2: Execute Method (DURING)
    controls.emit(&LifecycleEvent::BeforeMethod);

    // The method executes under a child of the caller's cancellation token so
    // that (a) the caller can still cancel the whole run, and (b) a breached
    // auto-halt guard can cancel the method mid-flight without disturbing the
    // caller's own token.
    let method_token = match &config.cancellation_token {
        Some(token) => token.child_token(),
        None => CancellationToken::new(),
    };

    // Sample probes concurrently with method execution, on a separate
    // thread, so `during_result` reflects probe behavior while the fault
    // is actually active (rather than after the method, hypothesis-after,
    // and rollbacks have already completed).
    let during_sampler = spawn_during_sampler(experiment, executor, sampling);

    // Auto-halt guards: a monitor thread evaluates each guard on the sampling
    // interval and cancels `method_token` the moment a guard breaches its
    // safe-condition tolerance `min_breaches` times in a row.
    let method_started = Instant::now();
    let method_started_ns = epoch_nanos_now();
    let guard_monitor = spawn_guard_monitor(
        experiment,
        executor,
        sampling,
        &method_token,
        method_started,
    );

    let effective_max_faults = experiment.max_concurrent_faults;

    let (mut method_results, peak_concurrent_faults) = execute_activities(
        &experiment.method,
        executor.as_ref(),
        controls.as_ref(),
        Some(&method_token),
        effective_max_faults,
    );
    controls.emit(&LifecycleEvent::AfterMethod);

    let (during_result, mut probe_samples) = during_sampler
        .map(|sampler| finish_during_sampler(sampler, sampling.interval.as_secs_f64()))
        .unwrap_or_default();

    // Stop the guard monitor and learn whether a guard pulled the plug.
    let Watched {
        halt,
        not_seen,
        outages: planned_outages,
        looks: guard_looks,
    } = guard_monitor.map(finish_guard_monitor).unwrap_or_default();

    // A planned outage that no look saw is no evidence of anything: the step
    // that was to make it did not do what it says. The samples of the steady
    // state are looks too, those in the time of the outage.
    if let Some(not_seen) = not_seen {
        let until = i64::try_from(not_seen.until.as_nanos()).unwrap_or(i64::MAX);
        let until = method_started_ns.saturating_add(until);
        if !probe_samples
            .iter()
            .any(|look| !look.ok && look.ts_ns < until)
        {
            outage_not_seen(&mut method_results, &not_seen.guard);
        }
    }

    // An action that failed means the fault was not applied as written. A
    // probe that did not hold is a finding about the target under the fault.
    let actions_succeeded = method_actions_succeeded(&method_results);
    let method_probes_held = probes_held(&method_results);

    let blast_radius = build_blast_radius(
        experiment.blast_radius.clone(),
        effective_max_faults,
        peak_concurrent_faults,
    );

    // -- Auto-halt path: a guard breached mid-experiment. Skip post-phase and
    // hypothesis-after (we pulled the plug), end the load at once, run rollbacks
    // (treating the halt as needing rollback), and mark the run `Halted`.
    if let Some(mut halt) = halt {
        let load_result = load::stop_load(load_handle, load_executor.as_ref(), LoadEnd::Abort);
        drop(load_span_guard);

        let rollback_started = Instant::now();
        let rollback_results = run.settle(!injected_nothing(experiment, &method_results), true);
        halt.rollback_ms = elapsed_ms(&rollback_started);

        let status = ExperimentStatus::Halted;
        let analysis = compute_analysis(experiment, &status, None, None);
        let ended = run.ended(status);
        run.tell_controls_it_ended();

        tracing::warn!(
            experiment_id = %run.experiment_id,
            experiment_title = %experiment.title,
            guard = %halt.guard_name,
            observed = ?halt.observed,
            safe_condition = %halt.safe_condition,
            time_to_halt_ms = halt.time_to_halt_ms,
            rollback_ms = halt.rollback_ms,
            "experiment.halted"
        );

        return Ok(run.seal(Journal {
            steady_state_before: hypothesis_before,
            baseline_result,
            method_results,
            rollback_results,
            during_result,
            load_result,
            analysis,
            halt: Some(halt),
            blast_radius,
            probe_samples,
            planned_outages,
            looks: Some(guard_looks),
            ..ended
        }));
    }

    // -- Mid-method cancellation: the caller's token fired while the method
    // ran (SIGINT broke the foreground loop). The run must never be reported
    // `Completed` from here on — end the load at once, run rollbacks (a fault may still
    // be injected), and mark it `Interrupted`.
    if method_token.is_cancelled() {
        let load_result = load::stop_load(load_handle, load_executor.as_ref(), LoadEnd::Abort);
        drop(load_span_guard);

        let rollback_results = run.settle(!injected_nothing(experiment, &method_results), true);

        let status = ExperimentStatus::Interrupted;
        let analysis = compute_analysis(experiment, &status, None, None);
        let ended = run.ended(status);
        run.tell_controls_it_ended();

        tracing::warn!(
            experiment_id = %run.experiment_id,
            experiment_title = %experiment.title,
            duration_ms = ended.duration_ms,
            "experiment.interrupted"
        );

        return Ok(run.seal(Journal {
            steady_state_before: hypothesis_before,
            baseline_result,
            method_results,
            rollback_results,
            during_result,
            load_result,
            analysis,
            blast_radius,
            probe_samples,
            looks: Some(guard_looks),
            ..ended
        }));
    }

    // -- Phase 3: POST -- recovery measurement, taken immediately after the
    // method completes (and before hypothesis-after / rollback run), so
    // `post_result.recovery_time_s` reflects recovery from the fault itself
    // rather than from rollback actions. Probes are sampled on the
    // recovery interval until they pass their tolerance (recovery) or the
    // recovery window ends. The time to recovery (`mttr_s`) runs from the
    // outage the samples of both phases saw, so an outage inside the
    // method counts.
    let post_result = experiment
        .steady_state_hypothesis
        .as_ref()
        .filter(|hypothesis| !hypothesis.probes.is_empty())
        .and_then(|hypothesis| {
            let started_at_ns = epoch_nanos_now();
            let samples = collect_post_samples(
                hypothesis,
                executor.as_ref(),
                sampling.recovery_interval,
                sampling.recovery_timeout,
                config.cancellation_token.as_ref(),
            );
            let ended_at_ns = epoch_nanos_now();
            probe_samples.extend(samples_for_journal(SamplePhase::Post, &samples, hypothesis));
            build_post_result(started_at_ns, ended_at_ns, &samples, &probe_samples)
        })
        .map(|post| recovery_measured(post, actions_succeeded));

    // -- Stop load test, collect results, and enrich the span
    let load_result = load::stop_load(load_handle, load_executor.as_ref(), LoadEnd::Stop);

    // -- Objectives: every declared NFR and recovery target gets a verdict
    // from the measurements above. A breached *blocking* objective turns a
    // completed run into a deviation below.
    let objectives = nfr::evaluate(
        experiment,
        &nfr::Measurements {
            during: during_result.as_ref(),
            post: post_result.as_ref(),
            load: load_result.as_ref(),
            samples: &probe_samples,
            watched_in_full: actions_succeeded
                && !super::activity::is_cancelled(config.cancellation_token.as_ref()),
        },
    );
    let blocking_breach = objectives
        .as_ref()
        .is_some_and(ObjectiveOutcome::has_blocking_breach);

    // Drop the load span guard so the span is exported
    drop(load_span_guard);

    // -- Hypothesis AFTER
    let hypothesis_after = if super::activity::is_cancelled(config.cancellation_token.as_ref()) {
        None
    } else {
        run_hypothesis_phase(
            experiment,
            executor.as_ref(),
            controls.as_ref(),
            "resilience.hypothesis.after",
        )
    };

    let hypothesis_after_met = hypothesis_after.as_ref().map(|h| h.met);

    // -- Determine status and whether the rollbacks run. The precedence
    // lives in `conclude`: a failed status never hides the cleanup a
    // deviation calls for, and a failure or interrupt after a
    // fault-injecting (Action) activity started rolls that fault back.
    let Conclusion {
        status,
        needs_rollback,
    } = conclude(&RunFacts {
        cancelled: super::activity::is_cancelled(config.cancellation_token.as_ref()),
        hypothesis_before_met,
        hypothesis_after_met,
        actions_succeeded,
        method_probes_held,
        load_has_evidence: load::load_has_evidence(experiment, load_result.as_ref()),
        blocking_breach,
        load_missed_thresholds: load::load_missed_thresholds(load_result.as_ref()),
        fault_started: method_results
            .iter()
            .any(|r| r.activity_type == ActivityType::Action),
    });

    // -- Rollbacks
    let mut rollback_results = run.settle(true, needs_rollback);

    // The look at what the run left takes a while. A stop that was accepted
    // in that time gets the rollback it asks for.
    let status = if run.is_stopped() {
        run.roll_back_if_it_did_not(&mut rollback_results, &method_results);
        ExperimentStatus::Interrupted
    } else {
        status
    };

    // -- Phase 4: Analysis
    let analysis = compute_analysis(
        experiment,
        &status,
        post_result.as_ref(),
        objectives.as_ref(),
    );

    Ok(run.finish(Journal {
        steady_state_before: hypothesis_before,
        steady_state_after: hypothesis_after,
        baseline_result,
        method_results,
        rollback_results,
        during_result,
        post_result,
        load_result,
        analysis,
        blast_radius,
        objectives,
        probe_samples,
        planned_outages,
        looks: Some(guard_looks),
        ..run.ended(status)
    }))
}

/// A run that has a root span: what every way it ends needs.
struct RunStart<'a> {
    experiment: &'a Experiment,
    executor: &'a Arc<dyn ActivityExecutor>,
    controls: &'a Arc<ControlRegistry>,
    config: &'a RunConfig,
    experiment_id: String,
    started: Instant,
    started_at_ns: i64,
}

impl RunStart<'_> {
    /// The journal of the run with `status`, ended now: the times are set,
    /// the results are still empty.
    fn ended(&self, status: ExperimentStatus) -> Journal {
        Journal {
            ended_at_ns: epoch_nanos_now(),
            duration_ms: elapsed_ms(&self.started),
            ..Journal::for_experiment(
                self.experiment,
                self.experiment_id.clone(),
                status,
                self.started_at_ns,
            )
        }
    }

    /// End the run with `journal`: tell the controls, then [`seal`](Self::seal).
    fn finish(&self, journal: Journal) -> Journal {
        self.tell_controls_it_ended();
        self.seal(journal)
    }

    /// Roll the run back, when that is `due` and its strategy says so for
    /// an end that calls for it (`needed`), and settle it: the results of
    /// its rollbacks, and an entry for what is left.
    fn settle(&self, due: bool, needed: bool) -> Vec<crate::types::ActivityResult> {
        let due = if due {
            Due::ByStrategy { needed }
        } else {
            Due::Never
        };
        settle_run(
            self.experiment,
            self.executor,
            self.controls,
            &self.config.rollback_strategy,
            due,
        )
    }

    fn tell_controls_it_ended(&self) {
        self.controls.emit(&LifecycleEvent::AfterExperiment);
    }

    /// Whether a stop was asked for by now.
    fn is_stopped(&self) -> bool {
        super::activity::is_cancelled(self.config.cancellation_token.as_ref())
    }

    /// Undo the fault for a stop that came after `results` were settled,
    /// unless a rollback ran, there is none, or the run injected nothing.
    fn roll_back_if_it_did_not(
        &self,
        results: &mut Vec<crate::types::ActivityResult>,
        method_results: &[crate::types::ActivityResult],
    ) {
        if super::settle::rolled_back(results)
            || self.experiment.rollbacks.is_empty()
            || injected_nothing(self.experiment, method_results)
        {
            return;
        }
        *results = self.settle(true, true);
    }

    /// Count the failed rollbacks of `journal`, say where its probes looked
    /// from ([`looks::of_run`]), and close the run with it
    /// ([`seal`]). A control may have run a step after the run was settled:
    /// what it left counts too.
    fn seal(&self, mut journal: Journal) -> Journal {
        if !self.experiment.controls.is_empty()
            && super::settle::left_of(&journal.rollback_results).is_none()
        {
            journal.rollback_results.extend(self.settle(false, false));
        }
        self.stopped_after_the_verdict(&mut journal);
        let failed = journal
            .rollback_results
            .iter()
            .filter(|r| r.status == ActivityStatus::Failed)
            .count();
        let journal = Journal {
            rollback_failures: u32::try_from(failed).unwrap_or(u32::MAX),
            looks: Some(looks::of_run(
                self.experiment,
                self.executor.as_ref(),
                &journal,
            )),
            ..journal
        };
        seal(journal, self.experiment, self.config, &self.started)
    }
}

impl RunStart<'_> {
    /// A stop that came after the verdict, while the controls heard the end or
    /// in the last look: it gets its rollback, and the run is interrupted.
    fn stopped_after_the_verdict(&self, journal: &mut Journal) {
        let judged = matches!(
            journal.status,
            ExperimentStatus::Completed | ExperimentStatus::Deviated | ExperimentStatus::Failed
        );
        if !judged || !self.is_stopped() || journal.method_results.is_empty() {
            return;
        }
        let Journal {
            rollback_results,
            method_results,
            ..
        } = journal;
        self.roll_back_if_it_did_not(rollback_results, method_results);
        journal.status = ExperimentStatus::Interrupted;
        journal.analysis = compute_analysis(
            self.experiment,
            &journal.status,
            journal.post_result.as_ref(),
            journal.objectives.as_ref(),
        );
    }
}

/// Milliseconds since `started`.
fn elapsed_ms(started: &Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Evaluate the steady-state hypothesis (when present) inside a dedicated
/// span, bracketed by the `BeforeHypothesis`/`AfterHypothesis` lifecycle
/// events. `span_name` distinguishes the before/after phases.
fn run_hypothesis_phase(
    experiment: &Experiment,
    executor: &dyn ActivityExecutor,
    controls: &ControlRegistry,
    span_name: &'static str,
) -> Option<HypothesisResult> {
    let hypothesis = experiment.steady_state_hypothesis.as_ref()?;
    controls.emit(&LifecycleEvent::BeforeHypothesis);
    let hyp_tracer = opentelemetry::global::tracer(TRACER_NAME);
    let hyp_span = hyp_tracer
        .span_builder(span_name)
        .with_attributes(vec![KeyValue::new(
            "resilience.hypothesis.title",
            hypothesis.title.clone(),
        )])
        .start(&hyp_tracer);
    let hyp_cx = opentelemetry::Context::current_with_span(hyp_span);
    let _hyp_guard = hyp_cx.attach();
    let result = evaluate_hypothesis(hypothesis, executor, controls);
    controls.emit(&LifecycleEvent::AfterHypothesis);
    Some(result)
}

/// Build the blast-radius journal record, or `None` when there is nothing to
/// report (no note, no cap, and no background faults ran).
fn build_blast_radius(
    note: Option<String>,
    max_concurrent_faults: Option<u32>,
    peak_concurrent_faults: u32,
) -> Option<BlastRadiusRecord> {
    if note.is_none() && max_concurrent_faults.is_none() && peak_concurrent_faults == 0 {
        return None;
    }
    Some(BlastRadiusRecord {
        note,
        max_concurrent_faults,
        peak_concurrent_faults,
    })
}

/// A run whose method failed did not apply its fault as written, so what the
/// probes did afterwards is not a recovery from it. The samples stay in the
/// journal; the run reports no time to recovery.
fn recovery_measured(post: PostResult, method_succeeded: bool) -> PostResult {
    if method_succeeded {
        return post;
    }
    PostResult {
        mttr_s: None,
        ..post
    }
}

/// Close a run that had a root span, whichever way it ended: say what it
/// did to each SLO its objectives name, freeze the version of the target it
/// measured, write the outcome on the root span, log
/// `experiment.completed`, and record the per-experiment metrics: the
/// outcome counter, the lifecycle duration, and a deviation count tagged
/// with the experiment title when the steady state was breached. Each one
/// names the environment of the target when the definition names one.
/// Must run while the root span is still current.
fn seal(
    mut journal: Journal,
    experiment: &Experiment,
    config: &RunConfig,
    started: &Instant,
) -> Journal {
    journal.slo_impacts = crate::slo::run_impacts(&journal, &experiment.nfr, &config.slos);
    if journal.target_version.is_none() {
        journal.target_version = observed_target_version(experiment, config, &journal);
        record_observed_version(journal.target_version.as_ref());
    }
    record_outcome_on_root_span(&journal);
    log_completed(&journal);
    let environment = config.environment_of(experiment);
    record_experiment_outcome(
        started,
        journal.status == ExperimentStatus::Completed,
        environment,
    );
    if journal.status == ExperimentStatus::Deviated {
        tumult_otel::instrument::record_deviation(
            tumult_otel::TumultMetrics::global(),
            &experiment.title,
            environment,
        );
    }
    journal
}

/// The requests the run's load sent, as far as its tool counted them;
/// 0 for a run without a load.
fn load_sent(journal: &Journal) -> u64 {
    let Some(load) = journal.load_result.as_ref() else {
        return 0;
    };
    let counted = load.execution.requests.as_ref().map(|counts| counts.sent);
    counted.unwrap_or(load.total_requests)
}

/// What the target's telemetry says of the run's own window, each answer
/// settled ([`super::settled_versions`]); when it names no version there,
/// what it says of the window padded for clock skew. The padding is the
/// fallback and not the rule: read always, it lets one request of the
/// build before, a second ahead of the run, share the run's window.
fn seen_in_window(
    resolver: &dyn super::TargetVersionResolver,
    target: &crate::types::ExperimentTarget,
    journal: &Journal,
    cancelled: Option<&CancellationToken>,
) -> Result<Vec<crate::types::VersionShare>, String> {
    let window = |pad_ns: i64| super::RunWindow {
        system: target.system.clone(),
        environment: target.environment.clone(),
        namespace: target.namespace.clone(),
        started_at_ns: journal.started_at_ns.saturating_sub(pad_ns),
        ended_at_ns: journal.ended_at_ns.saturating_add(pad_ns),
    };
    let own = super::settled_versions_unless(resolver, &window(0), cancelled)?;
    if TargetVersion::versioned_requests(&own) > 0 {
        return Ok(own);
    }
    let skew_ns = i64::try_from(super::VERSION_WINDOW_SKEW.as_nanos()).unwrap_or(i64::MAX);
    super::settled_versions_unless(resolver, &window(skew_ns), cancelled)
}

/// Ask the target's telemetry which version served the run
/// ([`seen_in_window`]). `None` when the definition names no target, no
/// resolver is configured, the telemetry does not say, or it counted too
/// few requests beside what the run's load sent
/// ([`TargetVersion::observed_under_load`]); a resolver that fails costs
/// the version, never the run. A window no one version served nearly
/// alone is recorded as mixed.
fn observed_target_version(
    experiment: &Experiment,
    config: &RunConfig,
    journal: &Journal,
) -> Option<TargetVersion> {
    let target = experiment.target.as_ref()?;
    let resolver = config.version_resolver.as_ref()?;
    let cancelled = config.cancellation_token.as_ref();
    let seen = match seen_in_window(resolver.as_ref(), target, journal, cancelled) {
        Ok(seen) => seen,
        Err(error) => {
            tracing::warn!(
                experiment_id = %journal.experiment_id,
                target = %target.system,
                error = %error,
                "experiment.target_version_unresolved"
            );
            return None;
        }
    };
    let counted = TargetVersion::versioned_requests(&seen);
    let sent = load_sent(journal);
    let observed = TargetVersion::observed_under_load(seen, sent);
    if observed.is_none() && counted > 0 {
        tracing::warn!(
            experiment_id = %journal.experiment_id,
            target = %target.system,
            requests_seen = counted,
            requests_sent = sent,
            "experiment.target_version_thin"
        );
    }
    observed
}

/// Put an observed version on the current (root) span. A declared one is
/// there from the start.
fn record_observed_version(version: Option<&TargetVersion>) {
    let Some(version) = version else {
        return;
    };
    let cx = opentelemetry::Context::current();
    for attribute in super::telemetry::target_version_attributes(version) {
        cx.span().set_attribute(attribute);
    }
}

/// Put how the run ended on the current (root) span, where reports and the
/// recovery numbers read it.
/// Structured audit log: the run ended. Written once for every run that
/// had a root span, with the status in the spelling of the journal.
fn log_completed(journal: &Journal) {
    let deviations = u32::from(journal.status == ExperimentStatus::Deviated);
    tracing::info!(
        experiment_id = %journal.experiment_id,
        experiment_title = %journal.experiment_title,
        status = %journal.status,
        duration_ms = journal.duration_ms,
        deviations = deviations,
        "experiment.completed"
    );
}

fn record_outcome_on_root_span(journal: &Journal) {
    let cx = opentelemetry::Context::current();
    for attribute in super::telemetry::outcome_attributes(journal) {
        cx.span().set_attribute(attribute);
    }
    cx.span()
        .set_status(super::telemetry::outcome_span_status(&journal.status));
}

/// Record the outcome of a finished experiment: the `tumult.experiments.total`
/// counter and the `tumult.experiment.duration` histogram, both tagged with
/// the outcome and with the environment of the target, when the run has
/// one. No-op when no meter provider is installed.
fn record_experiment_outcome(started: &Instant, success: bool, environment: Option<&str>) {
    let metrics = tumult_otel::TumultMetrics::global();
    tumult_otel::instrument::record_experiment(metrics, success, environment);
    tumult_otel::instrument::record_experiment_duration(
        metrics,
        started.elapsed().as_secs_f64(),
        success,
        environment,
    );
}

/// Probe-only observations deliberately have no experiment root span or fault
/// completion event: they must not count as fault-execution evidence.
fn run_probe_only(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    config: &RunConfig,
) -> Result<Journal, RunnerError> {
    let hypothesis = experiment
        .steady_state_hypothesis
        .as_ref()
        .filter(|h| {
            !h.probes.is_empty()
                && h.probes
                    .iter()
                    .all(|p| p.activity_type == ActivityType::Probe)
        })
        .ok_or(RunnerError::MissingBaselineProbes)?;
    let started = Instant::now();
    let now = epoch_nanos_now();
    if super::activity::is_cancelled(config.cancellation_token.as_ref()) {
        return Ok(make_interrupted_journal(
            experiment,
            config.id_of_the_run(),
            now,
        ));
    }
    // Definition controls may execute actions; only a fresh empty registry is
    // appropriate for a promised fault-free observation.
    let result = evaluate_hypothesis(hypothesis, executor.as_ref(), &ControlRegistry::new());
    let status = if super::activity::is_cancelled(config.cancellation_token.as_ref()) {
        ExperimentStatus::Interrupted
    } else if result.met {
        ExperimentStatus::Completed
    } else {
        ExperimentStatus::Aborted
    };
    let mut journal = Journal::for_experiment(experiment, config.id_of_the_run(), status, now);
    journal
        .experiment_title
        .push_str(" [baseline-only observation]");
    journal.ended_at_ns = epoch_nanos_now();
    journal.duration_ms = elapsed_ms(&started);
    journal.steady_state_before = Some(result);
    journal.looks = Some(looks::of_run(experiment, executor.as_ref(), &journal));
    Ok(journal)
}
