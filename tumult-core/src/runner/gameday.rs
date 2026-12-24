//! `run_gameday` — coordinated multi-experiment campaign runner and scoring.

use crate::controls::ControlRegistry;
use crate::tool_policy::{PackageRecord, PlanRefusal, ToolPolicyRecord};
use crate::types::{
    Experiment, ExperimentStatus, GameDay, GameDayExperiment, GameDayJournal, GameDayStop, Journal,
    LoadConfig, LoadResult, ResilienceScore, RunTally, ScoringConfig,
};

use opentelemetry::trace::{Status, TraceContextExt, Tracer};
use opentelemetry::KeyValue;

use super::telemetry::epoch_nanos_now;
use super::{
    load, load_profile, run_experiment, ActivityExecutor, LoadExecutor, LoadHandle, RunConfig,
    RunnerError, TRACER_NAME,
};

/// Stops the shared load process when dropped, so no exit path from
/// [`run_gameday`] — early return, campaign-stopping error, or unwind — can
/// leak the load-generator child (e.g. k6).
struct LoadGuard<'a> {
    handle: Option<LoadHandle>,
    executor: Option<&'a std::sync::Arc<dyn LoadExecutor>>,
}

impl LoadGuard<'_> {
    /// Take the handle out for an explicit, result-collecting stop on the
    /// normal path; the guard then has nothing left to do on drop.
    fn take(&mut self) -> Option<LoadHandle> {
        self.handle.take()
    }
}

impl Drop for LoadGuard<'_> {
    fn drop(&mut self) {
        if let (Some(handle), Some(executor)) = (self.handle.take(), self.executor) {
            // Reached only on an early exit: nothing is left to measure.
            if let Err(e) = executor.abort(handle) {
                tracing::error!(error = %e, "failed to stop gameday load on exit");
            }
        }
    }
}

/// Wait until the shared load, started at `started`, has run its whole plan.
///
/// The load is evidence for the whole campaign, and k6 gives its numbers
/// only when it ends by itself. A cancelled campaign does not wait.
fn await_load_plan(load: &LoadConfig, started: std::time::Instant, config: &RunConfig) {
    // A plan that is no number of seconds has nothing to wait for.
    let plan = std::time::Duration::try_from_secs_f64(load_profile::plan(load).total_duration_s())
        .unwrap_or_default();
    let left = plan.saturating_sub(started.elapsed());
    if left.is_zero() {
        return;
    }
    let left_s = left.as_secs_f64();
    tracing::info!(left_s, "gameday waits for its load to end");
    super::activity::wait_pause(Some(left_s), config.cancellation_token.as_ref());
}

/// Start the shared load on the current (game day) span. A load that does
/// not start ends the game day before any experiment runs, with the error
/// on the span.
fn start_shared_load(
    load: &LoadConfig,
    executor: &dyn LoadExecutor,
) -> Result<LoadHandle, RunnerError> {
    match executor.start(load) {
        Ok(handle) => {
            tracing::info!(tool = %load.tool, "gameday load started");
            Ok(handle)
        }
        Err(e) => {
            tracing::error!(error = %e, tool = %load.tool, "failed to start gameday load");
            opentelemetry::Context::current()
                .span()
                .set_status(Status::error(e.clone()));
            Err(RunnerError::LoadStart(e))
        }
    }
}

/// End the shared load and give what it measured.
///
/// A campaign that was cancelled, or that an error stopped, cuts its load:
/// the tool is not left to finish what it is doing, and the result says it
/// was cut. Any other campaign has waited for the plan and stops the load.
fn end_shared_load(
    handle: Option<LoadHandle>,
    executor: Option<&std::sync::Arc<dyn LoadExecutor>>,
    cut: bool,
) -> Option<LoadResult> {
    let (Some(handle), Some(executor)) = (handle, executor) else {
        return None;
    };
    let ended = if cut {
        executor.abort(handle)
    } else {
        executor.stop(handle)
    };
    match ended {
        Ok(result) => {
            tracing::info!(
                throughput_rps = result.throughput_rps,
                cut,
                "gameday load completed"
            );
            Some(result)
        }
        Err(e) => {
            tracing::error!(error = %e, cut, "failed to collect gameday load results");
            None
        }
    }
}

/// Executor + controls for one experiment in a [`run_gameday_with_wiring`]
/// campaign.
///
/// Experiments can declare their own `configuration:`/`secrets:` (injected
/// into provider subprocess env) and `controls:` (lifecycle hooks), so each
/// experiment in a campaign may need its own pair rather than sharing one
/// executor and one registry across the whole `GameDay`.
pub struct ExperimentWiring {
    /// Executor used for the experiment's activities.
    pub executor: std::sync::Arc<dyn ActivityExecutor>,
    /// Controls fired at the experiment's lifecycle events.
    pub controls: std::sync::Arc<ControlRegistry>,
}

impl Clone for ExperimentWiring {
    fn clone(&self) -> Self {
        Self {
            executor: self.executor.clone(),
            controls: self.controls.clone(),
        }
    }
}

/// Runs a `GameDay` — a coordinated campaign of experiments under shared load.
///
/// Iterates the provided experiments in sequence, optionally running a
/// shared load generator across all of them. Computes an aggregate
/// `ResilienceScore` and returns a `GameDayJournal`.
///
/// An experiment that fails to *execute* (as opposed to deviate — deviation
/// is a valid outcome captured in its journal) stops the campaign: the
/// journals of the experiments that already completed are retained in the
/// returned `GameDayJournal` rather than discarded, and the shared load
/// process is stopped on every exit path. A cancel stops it too. The
/// journal of a stopped campaign names the first experiment that did not
/// run and why (`stopped`), and the campaign does not pass.
///
/// # Errors
///
/// Returns [`RunnerError::ExperimentCountMismatch`] if `experiments` does
/// not line up one-to-one with `gameday.experiments`, and
/// [`RunnerError::LoadStart`] if the declared load does not start; no
/// experiment runs then.
#[must_use = "the GameDayJournal contains the aggregate results"]
pub fn run_gameday(
    gameday: &GameDay,
    experiments: &[Experiment],
    executor: &std::sync::Arc<dyn ActivityExecutor>,
    controls: &std::sync::Arc<ControlRegistry>,
    config: &RunConfig,
) -> Result<GameDayJournal, RunnerError> {
    run_gameday_with_wiring(
        gameday,
        experiments,
        &|_, _| ExperimentWiring {
            executor: executor.clone(),
            controls: controls.clone(),
        },
        config,
    )
}

/// The plan that has the shared load of `gameday` and no step. Its target is
/// the one in production, when an experiment of the day has one: the load
/// follows the rules of what it runs against.
fn plan_of_the_load(load: &LoadConfig, experiments: &[Experiment]) -> Experiment {
    let production = |experiment: &&Experiment| experiment.targets_production();
    Experiment {
        load: Some(load.clone()),
        target: experiments
            .iter()
            .find(production)
            .and_then(|experiment| experiment.target.clone()),
        ..Experiment::default()
    }
}

/// `reason`, and the packages that were installed for runs that have no
/// journal to name them.
fn and_installed<'a>(
    reason: &str,
    packages: impl IntoIterator<Item = &'a PackageRecord>,
) -> String {
    match PackageRecord::all_in_words(packages) {
        Some(named) => format!("{reason}. Installed before that: {named}"),
        None => reason.to_string(),
    }
}

/// Make each experiment of the day ready, and its shared load, before the
/// load starts and the first experiment runs. Gives the packages that were
/// installed for each experiment, by its position; those of the shared load
/// are with the first. A stop ends it early, with what was installed by
/// then.
///
/// # Errors
///
/// Why an experiment can not be made ready, with every package that was
/// installed for the day.
fn make_the_day_ready(
    gameday: &GameDay,
    experiments: &[Experiment],
    wiring: &dyn Fn(usize, &Experiment) -> ExperimentWiring,
    config: &RunConfig,
) -> Result<Vec<Vec<PackageRecord>>, RunnerError> {
    let stop = config.cancellation_token.as_ref();
    let mut packages = vec![Vec::new(); experiments.len()];
    for (index, experiment) in experiments.iter().enumerate() {
        let executor = wiring(index, experiment).executor;
        let had = executor.installed().len();
        let load = gameday.load.as_ref().filter(|_| index == 0);
        let load = load.map(|load| plan_of_the_load(load, experiments));
        let ready = load
            .iter()
            .chain([experiment])
            .try_for_each(|plan| executor.prepare(plan, stop));
        packages[index] = executor.installed().split_off(had);
        if super::activity::is_cancelled(stop) {
            break;
        }
        if let Err(refusal) = ready {
            let said = and_installed(&refusal.to_string(), packages.iter().flatten());
            return Err(RunnerError::ToolPolicy(PlanRefusal::NotTaken(said)));
        }
    }
    Ok(packages)
}

/// Let `executor` judge the shared load `load` as the load of a plan. On a
/// service it makes the private copy of the folder of a k6 script, which
/// the load starts from.
fn clear_the_load(
    load: &LoadConfig,
    experiments: &[Experiment],
    executor: &dyn ActivityExecutor,
) -> Result<(), RunnerError> {
    executor
        .clear_plan(&plan_of_the_load(load, experiments))
        .map(|_| ())
        .map_err(RunnerError::ToolPolicy)
}

/// Like [`run_gameday`], but resolves the executor and controls per
/// experiment through `wiring` (called with the experiment's index and
/// definition, in campaign order).
///
/// Frontends that honour per-experiment `configuration:`/`secrets:` env
/// injection and declared `controls:` build one [`ExperimentWiring`] per
/// experiment and pass a closure selecting it; frontends that share a
/// single executor/registry keep using [`run_gameday`].
///
/// # Errors
///
/// Returns [`RunnerError::ExperimentCountMismatch`] if `experiments` does
/// not line up one-to-one with `gameday.experiments`, and
/// [`RunnerError::LoadStart`] if the declared load does not start; no
/// experiment runs then.
#[must_use = "the GameDayJournal contains the aggregate results"]
#[allow(clippy::too_many_lines)] // Orchestration function with OTel setup, load management, and scoring
pub fn run_gameday_with_wiring(
    gameday: &GameDay,
    experiments: &[Experiment],
    wiring: &dyn Fn(usize, &Experiment) -> ExperimentWiring,
    config: &RunConfig,
) -> Result<GameDayJournal, RunnerError> {
    // Journals are attributed to `gameday.experiments` entries by position
    // (e.g. for compliance coverage), so reject misaligned input up front
    // instead of trusting callers to keep the two lists in sync — a release
    // build would otherwise silently attribute coverage to the wrong
    // articles.
    if gameday.experiments.len() != experiments.len() {
        return Err(RunnerError::ExperimentCountMismatch {
            declared: gameday.experiments.len(),
            provided: experiments.len(),
        });
    }

    // The shared load finds its k6 script where the executor of the first
    // experiment looks.
    let first = experiments
        .first()
        .map(|experiment| wiring(0, experiment).executor);
    if let (Some(load), Some(first)) = (&gameday.load, &first) {
        clear_the_load(load, experiments, first.as_ref())?;
    }
    let cancelled = || super::activity::is_cancelled(config.cancellation_token.as_ref());
    let cancelled_before = cancelled();
    let mut packages = make_the_day_ready(gameday, experiments, wiring, config)?;
    let load_executor = gameday
        .load
        .as_ref()
        .map(|declared| load::executor_for(declared, config, first.as_deref()))
        .transpose()?;

    let gameday_id = uuid::Uuid::new_v4().to_string();
    let started = std::time::Instant::now();
    let started_at_ns = epoch_nanos_now();

    // Create root GameDay OTel span
    let tracer = opentelemetry::global::tracer(TRACER_NAME);
    let gd_span = tracer
        .span_builder("resilience.gameday")
        .with_attributes(vec![
            KeyValue::new("resilience.gameday.id", gameday_id.clone()),
            KeyValue::new("resilience.gameday.title", gameday.title.clone()),
            KeyValue::new(
                "resilience.gameday.experiment_count",
                i64::try_from(experiments.len()).unwrap_or(0),
            ),
        ])
        .start(&tracer);
    let gd_cx = opentelemetry::Context::current_with_span(gd_span);
    let _gd_guard = gd_cx.attach();

    // Start shared load (if configured)
    let stopped_in_between = cancelled() && !cancelled_before;
    let load_handle = match (&gameday.load, &load_executor) {
        // A day that was stopped while it was made ready starts no load: its
        // program may not be there.
        (Some(load_config), Some(load_exec)) if !stopped_in_between => {
            Some(start_shared_load(load_config, load_exec.as_ref())?)
        }
        _ => None,
    };

    let load_started = load_handle.as_ref().map(|_| std::time::Instant::now());

    // Guard so the shared load process is stopped on *every* exit path —
    // including a campaign-stopping experiment error or an unwind — not just
    // the happy path below.
    let mut load_guard = LoadGuard {
        handle: load_handle,
        executor: load_executor.as_ref(),
    };

    // Run each experiment with the GameDay span as parent context
    let mut journals = Vec::with_capacity(experiments.len());
    let mut stopped = None;
    for (index, experiment) in experiments.iter().enumerate() {
        // A cancelled token (SIGINT) ends the campaign: remaining experiments
        // are skipped rather than started-and-immediately-interrupted.
        if config
            .cancellation_token
            .as_ref()
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            tracing::warn!("gameday cancelled; skipping remaining experiments");
            let left = packages.iter().skip(index).flatten();
            let reason = and_installed("the game day was cancelled", left);
            stopped = Some(stop_at(gameday, index, reason));
            break;
        }
        let exp_config = RunConfig {
            baseline_mode: super::BaselineMode::default(),
            rollback_strategy: config.rollback_strategy.clone(),
            cancellation_token: config.cancellation_token.clone(),
            parent_context: Some(opentelemetry::Context::current()),
            // The shared load is the game day's; a load the experiment
            // declares itself runs with the tool it names.
            load_executor: None,
            version_resolver: config.version_resolver.clone(),
            slos: config.slos.clone(),
            tool_policy: config.tool_policy.clone(),
            // Each experiment of the day is a run of its own.
            experiment_id: None,
            asked_environment: config.asked_environment.clone(),
        };
        let wiring = wiring(index, experiment);
        match run_experiment(experiment, &wiring.executor, &wiring.controls, &exp_config) {
            Ok(mut journal) => {
                journal.tool_policy = ToolPolicyRecord::with_packages(
                    journal.tool_policy,
                    std::mem::take(&mut packages[index]),
                );
                journals.push(journal);
            }
            Err(e) => {
                // Stop the campaign but keep the journals already collected —
                // they are valid results that belong in the gameday output.
                // The title and the full text can hold a filled value: they
                // stay in the log of the service. The day stores the words
                // a caller may read.
                tracing::error!(
                    target: crate::tool_policy::SERVICE_ONLY,
                    error = %e.with_values(experiment),
                    title = %experiment.title,
                    "gameday experiment failed; stopping campaign"
                );
                let left = packages.iter().skip(index).flatten();
                let reason = and_installed(&e.for_caller(None), left);
                stopped = Some(stop_at(gameday, index, reason));
                break;
            }
        }
    }

    // A campaign that ran every experiment lets its load run to the end.
    let ran_all = stopped.is_none();
    if let (Some(load), Some(started), true) = (&gameday.load, load_started, ran_all) {
        await_load_plan(load, started, config);
    }

    // End the load and collect results (the guard covers every other path)
    let cut = !ran_all || super::activity::is_cancelled(config.cancellation_token.as_ref());
    let load_result = end_shared_load(load_guard.take(), load_executor.as_ref(), cut);

    // Compute the GameDay score. A run that proves nothing is left out of
    // the pass rate.
    let pass_rate = journals
        .iter()
        .map(|journal| journal.status.verdict())
        .collect::<RunTally>()
        .pass_rate();

    // Recovery compliance: each run against its RTO, or the game day target
    let recovery = compute_recovery_compliance(&journals, &gameday.scoring);

    let load_impact = load_impact_tolerance(gameday.load.as_ref(), load_result.as_ref());

    // Compliance coverage: pair each declared experiment with its journal by
    // construction (same index, lengths validated above) and count mapped
    // articles that have passing experiments. An experiment that did not
    // run has no journal, and its articles stay in the count.
    let compliance_pairs: Vec<(&GameDayExperiment, Option<&Journal>)> = gameday
        .experiments
        .iter()
        .enumerate()
        .map(|(index, declared)| (declared, journals.get(index)))
        .collect();
    let compliance = compute_compliance_coverage(&compliance_pairs);

    let score = ResilienceScore::compute(pass_rate, recovery, Some(load_impact), compliance);

    let ended_at_ns = epoch_nanos_now();
    #[allow(clippy::cast_precision_loss)]
    let duration_s = started.elapsed().as_secs_f64();

    Ok(GameDayJournal {
        gameday_id,
        title: gameday.title.clone(),
        started_at_ns,
        ended_at_ns,
        duration_s,
        experiment_journals: journals,
        load_result,
        resilience_score: score,
        // A new journal gives the score and no verdict word.
        compliance_status: None,
        regulatory: gameday.regulatory.clone(),
        stopped,
    })
}

/// The stop of `gameday` at the experiment at `index`, which has no run
/// for `reason`.
fn stop_at(gameday: &GameDay, index: usize, reason: String) -> GameDayStop {
    GameDayStop {
        experiment: gameday.experiments[index].path.clone(),
        position: index + 1,
        reason,
    }
}

/// Load impact tolerance from the error rate of the shared load: 1.0 when
/// the game day declares no load, and 0.0 when the declared load left no
/// result, which is no evidence that the target held under it.
fn load_impact_tolerance(declared: Option<&LoadConfig>, result: Option<&LoadResult>) -> f64 {
    if declared.is_none() {
        return 1.0;
    }
    result.map_or(0.0, |lr| (1.0 - lr.error_rate).max(0.0))
}

/// Computes recovery compliance score from MTTR data in journals: of the
/// runs that measured a recovery, the share that came back within the RTO
/// of the run, or within `scoring.mttr_target_s` for a run that declares
/// none. A run that watched to the end and did not see its target come back
/// is not within it. A run that watched and measured no recovery (no outage
/// seen, method failed, watch cut short) is left out, or counts as a
/// recovery that failed when `scoring.recovery_required` is set. `None`
/// when no run is left to score: the recovery was not measured. The rule is
/// the one of [`ComplianceSignals`](crate::compliance::ComplianceSignals).
fn compute_recovery_compliance(journals: &[Journal], scoring: &ScoringConfig) -> Option<f64> {
    let mut signals = crate::compliance::ComplianceSignals::default();
    for journal in journals {
        signals.accumulate(journal);
    }
    if scoring.recovery_required {
        return signals.required_recovery_compliance(scoring.mttr_target_s);
    }
    signals.recovery_compliance(scoring.mttr_target_s)
}

/// Computes compliance coverage from article mappings.
///
/// Each pair holds a declared `GameDay` experiment and the journal produced
/// by running it, so coverage is attributed to the right articles by
/// construction rather than by positional trust across two parallel lists.
/// An experiment that did not run has no journal: its articles count, and
/// it meets none of them.
fn compute_compliance_coverage(pairs: &[(&GameDayExperiment, Option<&Journal>)]) -> f64 {
    // Collect all unique mapped articles
    let all_articles: std::collections::HashSet<&str> = pairs
        .iter()
        .flat_map(|(exp, _)| exp.compliance_maps.iter().map(String::as_str))
        .collect();

    if all_articles.is_empty() {
        return 1.0; // No articles mapped → full coverage by default
    }

    // An article is "met" if at least one experiment mapped to it completed
    let mut met = 0;
    for article in &all_articles {
        let has_passing = pairs.iter().any(|(exp, journal)| {
            exp.compliance_maps.iter().any(|a| a == article)
                && journal.is_some_and(|journal| journal.status == ExperimentStatus::Completed)
        });
        if has_passing {
            met += 1;
        }
    }

    #[allow(clippy::cast_precision_loss)]
    {
        f64::from(met) / all_articles.len() as f64
    }
}
