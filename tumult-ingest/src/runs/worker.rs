use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use tumult_core::runner::RunConfig;
use tumult_core::slo::{named_slos, note_advice_at_start, SloDefinition, TestAdvice};
use tumult_core::types::{Experiment, ExperimentStatus, Journal, RunPeople};
use tumult_lake::{rollback_status, run_state, AdviceAtStart, NewBinding, Store, StoreError};

use super::binding::{rebinding, Binding, SeenBy};
use super::places::keep_claims;
use super::queue::build_controls;
use super::recovery_plan::{preparation_error, RecoveryPlan};
use super::slos::slos_for_run;
use super::{exec_write, now_ns, read_run_state, store_write, ExecutorFactory, Shared, WorkItem};
use crate::execution_policy::RunToJudge;
use crate::{IngestError, IngestWriter};

/// Terminal-flip every gated run whose approval TTL has lapsed.
pub(super) async fn sweep_expired_approvals(shared: &Shared) {
    let ids = Store::at(&shared.db_path)
        .read_only()
        .and_then(|r| r.expired_pending_approvals(now_ns()));
    let ids = match ids {
        Ok(ids) => ids,
        Err(error) => {
            tracing::error!(%error, "approval expiry read failed");
            return;
        }
    };
    for id in ids {
        tracing::info!(run_id = %id, "approval expired before dispatch");
        if let Err(error) = exec_write(&shared.ingest, move |writer| {
            writer
                .finish_run(
                    &id,
                    run_state::EXPIRED,
                    None,
                    Some(rollback_status::NOT_NEEDED),
                    Some("approval TTL lapsed"),
                )
                .map_err(|e| e.to_string())
        })
        .await
        {
            tracing::error!(%error, "approval expiry persistence failed");
        }
    }
}

/// One worker pass over a dequeued run: validate, execute, record.
pub(super) async fn process(item: WorkItem, shared: &Shared, factory: &ExecutorFactory) {
    let WorkItem {
        run_id,
        request,
        mut approval,
        _permit: permit,
    } = item;
    // Dequeued: the waiting-queue slot frees now, not when the run ends.
    drop(permit);
    let ingest = &shared.ingest;

    // Register before any externally visible worker transition. A concurrent
    // stop either cancels this token or wins the queued-state compare-and-set.
    let token = CancellationToken::new();
    {
        let mut tokens = shared
            .tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let std::collections::hash_map::Entry::Vacant(slot) = tokens.entry(run_id.clone()) else {
            tracing::warn!(%run_id, "duplicate work item refused; active cancellation token preserved");
            return;
        };
        slot.insert(token.clone());
    }
    let _registration = TokenRegistration {
        shared,
        run_id: &run_id,
    };

    // The run may have been cancelled while waiting.
    if read_run_state(&shared.db_path, &run_id).as_deref() != Some(run_state::QUEUED) {
        return;
    }

    if let Err(reason) = verify_approval(shared, &run_id, approval.is_some()) {
        crate::daemon_metrics::run_failed();
        let id = run_id.clone();
        if let Err(error) = exec_write(ingest, move |writer| {
            writer
                .insert_run_audit(&id, "dispatch_refused", Some(&reason), None)
                .and_then(|()| writer.fail_run(&id, &reason))
                .map_err(|e| e.to_string())
        })
        .await
        {
            tracing::error!(run_id = %run_id, %error, "dispatch refusal persistence failed");
        }
        return;
    }

    if !claim(ingest, &run_id).await {
        return;
    }

    // A stored plan that fails its check may have changed after its
    // approval: that is told below, and the run waits for a new one.
    let refused = check_stored(shared, &request.definition_toon, &request.vars).err();
    if let Some(error) = refused.as_ref().filter(|_| approval.is_none()) {
        record_failure(ingest, &run_id, error).await;
        return;
    }

    // What the run may read of the host: the policy as it is now.
    let policy = match super::queue::taken(&shared.sources) {
        Ok(policy) => policy,
        Err(error) => {
            record_failure(ingest, &run_id, &error).await;
            return;
        }
    };
    let prepared = RecoveryPlan::capture(&request.definition_toon, &request.vars, &policy)
        .and_then(|plan| plan.prepare(&policy).map(|prepared| (plan, prepared)));
    let (plan, (experiment, injected_env)) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            record_failure(ingest, &run_id, &refused.unwrap_or(error)).await;
            return;
        }
    };

    // The checks of the filled plan, before the durable start: a refused
    // run ends failed, with nothing to roll back. The error of the run,
    // which the API gives back, is made from fixed words and the names of
    // the experiment as written; the full text goes to the log.
    let written = plan.written();
    let executor = super::executor_in(factory, Some(&request.env));
    // The approval is checked against the tools this executor will run.
    match changed_since_the_request(
        shared,
        &run_id,
        &request,
        (&experiment, &injected_env, written),
        &executor,
    ) {
        Ok(Bound::Same) => {}
        Ok(Bound::Changed(rebind)) => {
            keep_claims(ingest, &run_id, &executor).await;
            void_the_approval(ingest, &run_id, *rebind).await;
            return;
        }
        Ok(Bound::FilesUnderGlass(rebind)) => {
            approval = Some(rebind.bound());
            let written = store_write(ingest, move |writer| writer.bind_files_again(&rebind));
            if let Err(error) = written.await {
                fail(ingest, &run_id, &executor, &error.to_string()).await;
                return;
            }
        }
        Err(error) => {
            fail(ingest, &run_id, &executor, &refused.unwrap_or(error)).await;
            return;
        }
    }
    if let Some(error) = refused {
        fail(ingest, &run_id, &executor, &error).await;
        return;
    }
    let checked = (|| {
        validate_dispatch_context(
            shared,
            &run_id,
            &request,
            (&experiment, &injected_env),
            executor.as_ref(),
        )
        .map_err(Refused::fixed)?;
        // A run that names an SLO the lake does not keep in use fails here.
        let slos = slos_named(&shared.db_path, &experiment).map_err(|refused| Refused {
            caller: refused.for_caller(written),
            full: refused.to_string(),
        })?;
        // The tool policy judges the whole plan, its values filled in. The
        // runner judges it again and records the policy in the journal.
        executor
            .clear_plan(&experiment)
            .map_err(|refusal| Refused {
                caller: refusal.named_in(written),
                full: refusal.named_in(&experiment),
            })?;
        let people = people_of(shared, &run_id).map_err(|error| Refused {
            caller: "who asked for the run and who approved it can not be read".into(),
            full: error.to_string(),
        })?;
        Ok::<_, Refused>((slos, people))
    })();
    let (slos, people) = match checked {
        Ok(checked) => checked,
        Err(refused) => {
            tracing::info!(target: tumult_core::tool_policy::SERVICE_ONLY, %run_id, reason = %refused.full, "the filled plan is refused");
            fail(ingest, &run_id, &executor, &refused.caller).await;
            return;
        }
    };
    // The band of each SLO the run names, read before its first step: the
    // evidence says why the test ran then. A run is never held for it here.
    let advice = advice_at_start(&shared.db_path, &experiment, &run_id);

    // A run that nobody could find after a crash does not start.
    let traces = match executor.traces() {
        Ok(traces) => traces,
        Err(error) => {
            fail(ingest, &run_id, &executor, &error).await;
            return;
        }
    };
    let plan = plan.with_traces(traces);
    let written = plan.written();
    let plan_json = match serde_json::to_string(&plan) {
        Ok(json) => json,
        Err(error) => {
            fail(
                ingest,
                &run_id,
                &executor,
                &format!("recovery plan: {error}"),
            )
            .await;
            return;
        }
    };
    if token.is_cancelled() {
        return;
    }
    let id = run_id.clone();
    // The id of the evidence is stored before the first step, so no import
    // can bring a journal with it.
    let experiment_id = uuid::Uuid::new_v4().to_string();
    let evidence = experiment_id.clone();
    if let Err(error) = exec_write(ingest, move |writer| {
        writer
            .begin_run_execution(&id, &plan_json, approval.as_ref(), Some(&evidence))
            .map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(run_id = %run_id, %error, "durable start refused; no provider dispatched");
        fail(ingest, &run_id, &executor, &error).await;
        return;
    }
    crate::daemon_metrics::run_started();

    let controls = if experiment.rollbacks_only_after_method {
        marking_the_method(&experiment, &executor, ingest, &run_id, &token)
    } else {
        build_controls(&experiment, &executor)
    };
    let config = RunConfig {
        cancellation_token: Some(token.clone()),
        // A target that declares no version is given the one its own
        // telemetry carried while the run was executing.
        version_resolver: Some(std::sync::Arc::new(tumult_lake::StoredVersions::at(
            &shared.db_path,
        ))),
        slos,
        experiment_id: Some(experiment_id),
        asked_environment: Some(request.env.clone()),
        // The load block is judged by the policy the executor judges each
        // step with.
        ..RunConfig::new(executor.tool_policy())
    };
    let under_entries: Vec<String> = executor
        .admin_steps_of(&experiment)
        .iter()
        .map(|step| step.public_line_in(written))
        .collect();
    super::operator_steps::note(ingest, &run_id, &under_entries).await;
    let run_experiment = {
        let experiment = experiment.clone();
        let executor = executor.clone();
        let controls = controls.clone();
        move || tumult_core::runner::run_experiment(&experiment, &executor, &controls, &config)
    };
    let result = tokio::task::spawn_blocking(run_experiment).await;
    // Whatever the end of the run is, what was put on the host is told.
    let installed = executor.installed();
    super::packages::note(ingest, &run_id, &installed).await;
    let journal = match result {
        Ok(Ok(mut journal)) => {
            note_advice_at_start(&mut journal.slo_impacts, &advice);
            journal.people = Some(people);
            journal
        }
        Ok(Err(e)) => {
            // The runner judges the plan again before its first step.
            tracing::info!(target: tumult_core::tool_policy::SERVICE_ONLY, %run_id, reason = %e.with_values(&experiment), "the run did not start");
            let said = format!("runner: {}", e.for_caller(Some(written)));
            // Its plan was refused, or a package could not be installed: no
            // step ran, so there is nothing to roll back.
            if matches!(e, tumult_core::runner::RunnerError::ToolPolicy(_)) {
                let said = super::packages::and_installed(said, &installed);
                super::packages::fail_before_a_step(ingest, &run_id, said).await;
                return;
            }
            fail(ingest, &run_id, &executor, &said).await;
            return;
        }
        Err(e) => {
            look_after_a_panic(&executor).await;
            fail(ingest, &run_id, &executor, &format!("runner task: {e}")).await;
            return;
        }
    };

    complete_or_cleanup(
        ingest,
        &run_id,
        &experiment,
        executor,
        controls,
        &token,
        journal,
    )
    .await;
}

/// The SLOs a daemon run of `experiment` is given, from the lake at
/// `db_path` ([`slos_for_run`]). The lake is opened only when an objective
/// names an SLO.
fn slos_named(
    db_path: &Path,
    experiment: &Experiment,
) -> Result<Vec<SloDefinition>, super::SlosRefused> {
    if experiment
        .nfr
        .iter()
        .all(|objective| objective.slo.is_none())
    {
        return Ok(Vec::new());
    }
    let reader = Store::at(db_path).read_only()?;
    slos_for_run(&reader, experiment)
}

/// A refusal of a filled plan: the words for the caller, made from fixed
/// words and the experiment as written, and the full text for the log.
struct Refused {
    caller: String,
    full: String,
}

impl Refused {
    /// A refusal in fixed words, the same for the caller and the log.
    fn fixed(text: String) -> Self {
        Self {
            caller: text.clone(),
            full: text,
        }
    }
}

/// The test advice of each SLO the objectives of `experiment` name, read
/// from the lake at `db_path` when the run `run_id` starts. An SLO without
/// advice is logged with the reason, and the run starts all the same.
fn advice_at_start(
    db_path: &Path,
    experiment: &Experiment,
    run_id: &str,
) -> BTreeMap<String, TestAdvice> {
    let named = named_slos(&experiment.nfr);
    if named.is_empty() {
        return BTreeMap::new();
    }
    let found = match Store::at(db_path).read_only() {
        Ok(reader) => reader.advice_at_start(named, now_ns()),
        Err(error) => AdviceAtStart {
            advice: BTreeMap::new(),
            missing: named
                .iter()
                .map(|slo| (slo.to_string(), format!("the lake cannot be read: {error}")))
                .collect(),
        },
    };
    for (slo, why) in &found.missing {
        tracing::info!(
            name: "run.slo_advice.not_read",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { resilience.run.id = %run_id, slo.id = %slo, reason = %why },
            "the run keeps no band at its start for an SLO it names"
        );
    }
    found.advice
}

/// The check of a stored definition with the template values `vars`, as
/// `tumult run` makes it before its first step. It reads the definition as
/// stored, before any value is resolved, so its error quotes no credential.
pub(super) fn check_stored(
    shared: &Shared,
    definition_toon: &str,
    vars: &std::collections::HashMap<String, String>,
) -> Result<(), String> {
    let definition = tumult_core::engine::parse_experiment(definition_toon)
        .map_err(|_| preparation_error("parse"))?;
    (shared.check)(&definition, vars)
}

/// The check of the SLOs the objectives of a stored definition name, as a
/// run of it makes it when it starts.
pub(super) fn check_stored_slos(shared: &Shared, definition_toon: &str) -> Result<(), String> {
    let definition = tumult_core::engine::parse_experiment(definition_toon)
        .map_err(|_| preparation_error("parse"))?;
    slos_named(&shared.db_path, &definition)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// What the approval of a run binds, against what is about to run.
enum Bound {
    /// The same, or the run needed no approval.
    Same,
    /// Something changed: the run waits for a new approval of this binding.
    Changed(Box<NewBinding>),
    /// An admin broke the glass, and only files that `process` arguments
    /// name changed: the run binds them as they are now and goes on.
    FilesUnderGlass(Box<NewBinding>),
}

/// Whether the plan or a tool of a run that waited for an approval changed
/// since it was asked for, against what `executor` is about to run.
fn changed_since_the_request(
    shared: &Shared,
    run_id: &str,
    request: &super::RunRequest,
    (experiment, injected, written): (
        &Experiment,
        &std::collections::HashMap<String, String>,
        &Experiment,
    ),
    executor: &std::sync::Arc<dyn tumult_core::runner::ActivityExecutor>,
) -> Result<Bound, String> {
    let reader = Store::at(&shared.db_path)
        .read_only()
        .map_err(|e| e.to_string())?;
    let stored = reader.approval_request(run_id).map_err(|e| e.to_string())?;
    let Some(stored) = stored else {
        return Ok(Bound::Same);
    };
    let stored_hash = reader
        .run_execution_hash(run_id)
        .map_err(|e| e.to_string())?;
    let now = Binding::of(request, experiment, injected, executor.as_ref())
        .map_err(|refusal| refusal.to_string())?;
    let changed = now.changes(request, &stored, stored_hash.as_deref(), written);
    if changed.words.is_empty() {
        return Ok(Bound::Same);
    }
    let plan = (experiment, injected);
    let mut rebind = rebinding(
        shared,
        request,
        plan,
        &stored,
        now,
        &changed,
        SeenBy::Worker,
    )?;
    // A step that is refused now has no digests, which is no change of its
    // files: the trail gives the reason of the policy.
    let refusals: Vec<String> = executor
        .refusals_of(experiment)
        .iter()
        .map(|refusal| refusal.named_in(written))
        .collect();
    if !refusals.is_empty() {
        rebind.detail = rebind.voided_for(&refusals.join("\n"));
    }
    let glass = stored["break_glass"].as_bool().unwrap_or(false);
    Ok(if glass && changed.files_only {
        Bound::FilesUnderGlass(Box::new(rebind))
    } else {
        Bound::Changed(Box::new(rebind))
    })
}

/// Let the run `run_id` wait for a new approval, bound to `rebind`. A stop
/// that came first keeps the run as it is.
async fn void_the_approval(ingest: &IngestWriter, run_id: &str, rebind: NewBinding) {
    tracing::warn!(
        name: "run.approval.voided",
        { resilience.run.id = %run_id, reason = %rebind.detail },
        "a plan or a tool changed after the approval; the run waits for a new one"
    );
    let stored = store_write(ingest, move |writer| writer.bind_again(&rebind)).await;
    if let Err(error) = stored {
        // It changes nothing of a run that a stop ended.
        let error = format!("the void approval could not be stored: {error}");
        record_failure(ingest, run_id, &error).await;
    }
}

/// Who asked for the run `run_id` and who let it start, for its journal.
fn people_of(shared: &Shared, run_id: &str) -> Result<RunPeople, StoreError> {
    Store::at(&shared.db_path).read_only()?.run_people(run_id)
}

/// Check that the approval of a run can still be used before its execution
/// slot is claimed: it is there, unused and in time. What it binds is
/// checked with the executor of the run ([`changed_since_the_request`]).
fn verify_approval(shared: &Shared, run_id: &str, gated: bool) -> Result<(), String> {
    if !gated {
        return Ok(());
    }
    let req = Store::at(&shared.db_path)
        .read_only()
        .map_err(|e| e.to_string())?
        .approval_request(run_id)
        .map_err(|e| format!("approval re-read failed: {e}"))?
        .ok_or_else(|| "approval request missing".to_string())?;
    if req["consumed_at_ns"].is_number() {
        return Err("approval already consumed — single-use".into());
    }
    if !req["break_glass"].as_bool().unwrap_or(false)
        && now_ns() > req["expires_at_ns"].as_i64().unwrap_or(0)
    {
        return Err("approval expired before dispatch".into());
    }
    Ok(())
}

/// Store the outcome of a run the runner has returned from.
///
/// A stop can be accepted after the runner returns and before this write.
/// The writer refuses the write then. Such a stop comes too late to interrupt
/// anything: the log and the root span of the run already say how it ended,
/// so the journal keeps that status. The stop still gets the cleanup it asks
/// for: the rollbacks run here when the run did not run them itself.
pub(super) async fn complete_or_cleanup(
    ingest: &IngestWriter,
    run_id: &str,
    experiment: &Experiment,
    executor: std::sync::Arc<dyn tumult_core::runner::ActivityExecutor>,
    controls: std::sync::Arc<tumult_core::controls::ControlRegistry>,
    token: &CancellationToken,
    mut journal: Journal,
) {
    keep_claims(ingest, run_id, &executor).await;
    let first = record_completion(ingest, run_id, experiment, &journal, token, false).await;
    let Err(error) = first else {
        return;
    };
    let late_stop = token.is_cancelled() && journal.status != ExperimentStatus::Interrupted;
    if !late_stop {
        tracing::error!(%run_id, %error, "completion persistence failed; leaving run recoverable");
        return;
    }
    // A run that rolls back only once its method started, and whose method
    // never started, injected nothing: a stop leaves its target as it was.
    let nothing_injected =
        tumult_core::runner::injected_nothing(experiment, &journal.method_results);
    if !tumult_core::runner::rolled_back(&journal.rollback_results) && !nothing_injected {
        let rolled_back =
            roll_back_after_late_stop(experiment, Arc::clone(&executor), controls, &mut journal)
                .await;
        keep_claims(ingest, run_id, &executor).await;
        if let Err(error) = rolled_back {
            record_failure(ingest, run_id, &format!("late-stop cleanup: {error}")).await;
            return;
        }
    }
    if let Err(error) = record_completion(ingest, run_id, experiment, &journal, token, true).await {
        tracing::error!(%run_id, %error, "stopped-run completion failed; leaving run recoverable");
    }
}

/// End what a run claimed whose runner panicked, and note whether something is
/// left: nobody settled it.
async fn look_after_a_panic(executor: &Arc<dyn tumult_core::runner::ActivityExecutor>) {
    let executor = Arc::clone(executor);
    let looked = tokio::task::spawn_blocking(move || executor.end_own()).await;
    if let Err(error) = looked {
        tracing::error!(%error, "the look at what a run left failed");
    }
}

/// The audit event that says the method of a run started: written before
/// the first method step of a run that rolls back only once its method
/// started, so a recovery after a crash knows whether to roll back.
pub(super) const METHOD_STARTED: &str = "method_started";

/// The controls of `experiment`, and one more that writes
/// [`METHOD_STARTED`] for `run_id` before the first method step. The step
/// waits for the write. A write that fails stops the run: no method step
/// runs that a recovery could not see. The runner then rolls back by the
/// steps that started, not by the mark: none started, so nothing is
/// undone, and one that did would be undone with no mark too.
pub(super) fn marking_the_method(
    experiment: &Experiment,
    executor: &std::sync::Arc<dyn tumult_core::runner::ActivityExecutor>,
    ingest: &IngestWriter,
    run_id: &str,
    token: &CancellationToken,
) -> std::sync::Arc<tumult_core::controls::ControlRegistry> {
    let mut controls = super::queue::control_registry(experiment, executor);
    controls.register(Box::new(MethodStartMark {
        ingest: ingest.clone(),
        run_id: run_id.to_string(),
        token: token.clone(),
        runtime: tokio::runtime::Handle::current(),
    }));
    std::sync::Arc::new(controls)
}

/// Writes [`METHOD_STARTED`] when the method of the run begins.
struct MethodStartMark {
    ingest: IngestWriter,
    run_id: String,
    token: CancellationToken,
    runtime: tokio::runtime::Handle,
}

impl tumult_core::controls::ControlHandler for MethodStartMark {
    fn name(&self) -> &str {
        "method-start-mark"
    }

    fn on_event(&self, event: &tumult_core::controls::LifecycleEvent) {
        if !matches!(event, tumult_core::controls::LifecycleEvent::BeforeMethod) {
            return;
        }
        let id = self.run_id.clone();
        // The runner calls this on its own blocking thread, outside the
        // runtime, so it may wait for the write here.
        let written = self
            .runtime
            .block_on(super::exec_write(&self.ingest, move |writer| {
                writer
                    .insert_run_audit(&id, METHOD_STARTED, None, None)
                    .map_err(|e| e.to_string())
            }));
        if let Err(error) = written {
            tracing::error!(
                name: "runs.method_mark.failed",
                { resilience.run.id = %self.run_id, error.message = %error },
                "the start of the method could not be recorded; the run is stopped"
            );
            self.token.cancel();
        }
    }
}

/// Run the rollbacks a late stop asks for and add their results to the
/// journal. The run itself had ended: its status, end time and duration stay
/// as the runner wrote them, and each rollback result carries its own times.
async fn roll_back_after_late_stop(
    experiment: &Experiment,
    executor: std::sync::Arc<dyn tumult_core::runner::ActivityExecutor>,
    controls: std::sync::Arc<tumult_core::controls::ControlRegistry>,
    journal: &mut Journal,
) -> Result<(), tokio::task::JoinError> {
    let experiment = experiment.clone();
    let results = tokio::task::spawn_blocking(move || {
        tumult_core::runner::roll_back_and_settle(&experiment, &executor, &controls)
    })
    .await?;
    let failures = results
        .iter()
        .filter(|result| result.status != tumult_core::types::ActivityStatus::Succeeded)
        .count();
    journal.rollback_failures = u32::try_from(failures).unwrap_or(u32::MAX);
    journal.rollback_results = results;
    Ok(())
}

/// Terminal state + journal ingest for a finished run.
///
/// Refused when a stop was accepted that the runner did not see, until
/// `stop_cleaned_up` says the cleanup of that stop is done.
async fn record_completion(
    ingest: &IngestWriter,
    run_id: &str,
    experiment: &Experiment,
    journal: &Journal,
    token: &CancellationToken,
    stop_cleaned_up: bool,
) -> Result<(), String> {
    let state = if journal.rollback_failures > 0 {
        run_state::ROLLBACK_PENDING
    } else {
        run_state::of_status(&journal.status)
    }
    .to_string();
    let rb = if journal.rollback_results.is_empty() {
        rollback_status::NOT_NEEDED
    } else if journal.rollback_failures == 0 {
        rollback_status::COMPLETED
    } else {
        rollback_status::FAILED
    }
    .to_string();
    // The verdict of the experiment stays in its journal, also when the run
    // waits for a person.
    let left = tumult_core::runner::left_of(&journal.rollback_results)
        .map(|left| format!("a fault may still be active: {left}"));
    let experiment_id = journal.experiment_id.clone();
    let experiment = experiment.clone();
    let id = run_id.to_string();
    let journal = journal.clone();
    let token = token.clone();
    let result = exec_write(ingest, move |writer| {
        let stop_unseen = token.is_cancelled() && journal.status != ExperimentStatus::Interrupted;
        if stop_unseen && !stop_cleaned_up {
            return Err("stop accepted before completion; cleanup required".into());
        }
        // Evidence must commit before a terminal state excludes this run from
        // recovery. If the second write fails the conservative retry is safe.
        let held = writer
            .store_own_journal(&journal, Some(&experiment))
            .map_err(|e| e.to_string())?;
        if held {
            tracing::warn!(
                name: "run.journal.took_its_place",
                { resilience.run.id = %id, resilience.experiment.id = %experiment_id },
                "the lake held a journal under the id of this run; the one of the daemon took \
                 its place"
            );
        }
        if let Some(left) = &left {
            writer
                .insert_run_audit(&id, "rollback_failed", Some(left), None)
                .map_err(|e| e.to_string())?;
        }
        writer
            .finish_run(
                &id,
                &state,
                Some(&experiment_id),
                Some(&rb),
                left.as_deref(),
            )
            .map_err(|e| e.to_string())
    })
    .await;
    if result.is_ok() {
        crate::daemon_metrics::run_completed();
    }
    result
}

/// Claim the queued run for this worker; `false` when no provider may run.
/// A refused claim means that the run moved on, for example a stop came
/// first, and the run is left as it is. Any other failure fails the run
/// with the reason, so that it does not wait for a restart.
pub(super) async fn claim(ingest: &IngestWriter, run_id: &str) -> bool {
    let id = run_id.to_string();
    let Err(error) = store_write(ingest, move |writer| writer.claim_run(&id)).await else {
        return true;
    };
    if matches!(
        error,
        IngestError::Store(StoreError::TransitionRefused { .. })
    ) {
        tracing::warn!(run_id = %run_id, %error, "run claim refused; no provider dispatched");
        return false;
    }
    tracing::error!(run_id = %run_id, %error, "run claim failed; no provider dispatched");
    record_failure(ingest, run_id, &format!("run claim failed: {error}")).await;
    false
}

/// Fail the run `run_id` with `error` once it has an `executor`. The claims
/// that this one keeps count for the next look, so they are marked first.
async fn fail(
    ingest: &IngestWriter,
    run_id: &str,
    executor: &std::sync::Arc<dyn tumult_core::runner::ActivityExecutor>,
    error: &str,
) {
    keep_claims(ingest, run_id, executor).await;
    record_failure(ingest, run_id, error).await;
}

async fn record_failure(ingest: &IngestWriter, run_id: &str, error: &str) {
    crate::daemon_metrics::run_failed();
    let id = run_id.to_string();
    let error = error.to_string();
    if let Err(persistence_error) = exec_write(ingest, move |writer| {
        writer.fail_run(&id, &error).map_err(|e| e.to_string())
    })
    .await
    {
        tracing::error!(%run_id, %persistence_error, "failure persistence failed; run remains recoverable");
    }
}

struct TokenRegistration<'a> {
    shared: &'a Shared,
    run_id: &'a str,
}

impl Drop for TokenRegistration<'_> {
    fn drop(&mut self) {
        self.shared
            .tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(self.run_id);
    }
}

/// Refuse a run that nobody approved when what let it start does not hold any
/// more: its trail `audit` says who allowed the test, where and when.
fn still_allowed(
    audit: &[serde_json::Value],
    judged: &crate::execution_policy::Judged,
    env: &str,
) -> Result<(), String> {
    let kept = audit
        .iter()
        .find(|row| row["event"] == tumult_lake::approvals::ALLOWED_TEST)
        .and_then(|row| row["detail"].as_str());
    if kept.is_some() && judged.starts_alone(false).as_deref() == kept {
        return Ok(());
    }
    let why = if judged.stops.is_empty() {
        format!("its test is not allowed in {env:?} any more as it was when the run was asked for")
    } else {
        judged.stops.join("; ")
    };
    Err(format!(
        "This run did not start: nobody approved it, and {why}. Ask for the run again."
    ))
}

/// Re-evaluate authenticated permissions and the operator-owned environment
/// binding at dispatch, including changes since approval or scheduling.
pub(super) fn validate_dispatch_context(
    shared: &Shared,
    run_id: &str,
    request: &super::RunRequest,
    (experiment, injected): (&Experiment, &std::collections::HashMap<String, String>),
    executor: &dyn tumult_core::runner::ActivityExecutor,
) -> Result<(), String> {
    let reader = Store::at(&shared.db_path)
        .read_only()
        .map_err(|e| e.to_string())?;
    let audit = reader.run_audit_trail(run_id).map_err(|e| e.to_string())?;
    let actor = audit.iter().find_map(|row| row["actor"].as_str());
    let requires_binding =
        crate::execution_policy::actor_requires_binding(&shared.db_path, actor, &request.env)?;
    let approval = reader.approval_request(run_id).map_err(|e| e.to_string())?;
    let recorded_hash = reader
        .run_execution_hash(run_id)
        .map_err(|error| error.to_string())?;
    if let Some(recorded_hash) = recorded_hash {
        let current_hash = crate::execution_policy::execution_hash(experiment, injected)?;
        if current_hash != recorded_hash {
            return Err("resolved configuration or credentials changed after submission; submit for approval again".into());
        }
    } else if actor.is_some() || approval.is_some() {
        return Err("run has no pinned execution fingerprint; submit it again".into());
    }
    // While sign-in is off nobody is named: a run of an allowed test is still
    // checked. Any other one is a trusted enqueue in this process.
    let as_allowed = |row: &serde_json::Value| row["event"] == tumult_lake::approvals::ALLOWED_TEST;
    if actor.is_none() && approval.is_none() && !audit.iter().any(as_allowed) {
        return Ok(());
    }
    let run = RunToJudge {
        plan: experiment,
        injected,
        env: &request.env,
        target: request.target.as_deref(),
    };
    // The tools that this executor names are the ones that the run gets.
    let known = || shared.known_to(executor, experiment);
    let judged = shared.judge_knowing(run, requires_binding, known)?;
    let Some(approval) = approval else {
        return still_allowed(&audit, &judged, &request.env);
    };
    let approved_tier = approval["tier"].as_str().unwrap_or("T0");
    if judged.tier.as_str() > approved_tier {
        return Err(
            "resolved execution requires a higher approval tier; submit for approval again".into(),
        );
    }
    Ok(())
}
