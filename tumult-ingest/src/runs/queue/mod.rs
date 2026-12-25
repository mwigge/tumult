//! The queue core: configuration, request types, the spawn/shutdown
//! lifecycle and the enqueue paths. Dispatch of approved runs and e-stop
//! live in [`dispatch`] and [`stop`].

mod dispatch;
mod stop;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::{mpsc, Semaphore};
use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityExecutor;
use tumult_core::types::Experiment;
use tumult_lake::approvals::APPROVALS_REQUIRED;
use tumult_lake::{ApprovalRequest, NewRun};

use super::binding::Binding;
use super::worker::{check_stored_slos, process, sweep_expired_approvals};
use super::{exec_write, now_ns, Shared, WorkItem};
use crate::alone::{EffectsOf, Known};
use crate::approvals::Tier;
use crate::execution_policy::{once_bound, Judged, RunToJudge, Waits};
use crate::IngestWriter;

/// Queue sizing. `TUMULTD_RUN_CONCURRENCY` (default 2) bounds concurrently
/// executing experiments; `TUMULTD_RUN_QUEUE_DEPTH` (default 32) bounds
/// runs waiting for a worker — enqueue beyond that is rejected (429 at the
/// API), never silently queued. `TUMULTD_APPROVAL_SWEEP_S` (default 60) is
/// the approval-TTL sweeper interval (T10).
#[derive(Clone, Copy, Debug)]
pub struct RunQueueConfig {
    pub concurrency: usize,
    pub queue_depth: usize,
    pub sweep_interval: std::time::Duration,
}

impl Default for RunQueueConfig {
    fn default() -> Self {
        Self {
            concurrency: 2,
            queue_depth: 32,
            sweep_interval: std::time::Duration::from_secs(60),
        }
    }
}

impl RunQueueConfig {
    /// From `TUMULTD_RUN_CONCURRENCY` / `TUMULTD_RUN_QUEUE_DEPTH` /
    /// `TUMULTD_APPROVAL_SWEEP_S`, falling back to defaults on unset/invalid
    /// values.
    #[must_use]
    pub fn from_env() -> Self {
        let default = Self::default();
        let parse = |key: &str, fallback: usize| {
            std::env::var(key)
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(fallback)
        };
        Self {
            concurrency: parse("TUMULTD_RUN_CONCURRENCY", default.concurrency),
            queue_depth: parse("TUMULTD_RUN_QUEUE_DEPTH", default.queue_depth),
            sweep_interval: std::time::Duration::from_secs(parse(
                "TUMULTD_APPROVAL_SWEEP_S",
                default.sweep_interval.as_secs().max(1) as usize,
            ) as u64),
        }
    }
}

/// Builds the activity executor for one run from its injected
/// `TUMULT_CONFIG_*` / `TUMULT_SECRET_*` environment. Production wires
/// `tumult_exec::ProviderExecutor`; tests inject fakes.
pub type ExecutorFactory =
    Arc<dyn Fn(HashMap<String, String>) -> Arc<dyn ActivityExecutor> + Send + Sync>;

/// The check of a stored definition, with the template values of its run,
/// when the run is dispatched: before any step, and again for a run that
/// waited, as a plugin may have changed since. The error is the reason the
/// run fails with. Production wires the check of `tumult run`
/// (`tumult_exec::check`); [`RunQueue::spawn`] checks the file only, as
/// [`tumult_core::engine::check_definition`] does.
pub type RunCheck =
    Arc<dyn Fn(&Experiment, &HashMap<String, String>) -> Result<(), String> + Send + Sync>;

/// The tool policy whose `env_names` and `secret_sources` say what a run
/// may read of the host of the daemon, taken again for each run. An `Err`
/// is the fixed text a caller gets when the policy file was not taken.
/// Production wires the tool policy of tumultd; [`RunQueue::spawn`] reads
/// no value of the host.
pub type ServerSources =
    Arc<dyn Fn() -> Result<Arc<tumult_core::tool_policy::ToolPolicy>, String> + Send + Sync>;

/// The sources of [`RunQueue::spawn`]: the policy without a file, which
/// lists no variable and no secret folder.
#[must_use]
pub fn no_server_sources() -> ServerSources {
    Arc::new(|| {
        Ok(Arc::new(
            tumult_core::tool_policy::ToolPolicy::without_file(),
        ))
    })
}

/// The check of [`RunQueue::spawn`]: the checks of the file that need no
/// plugin.
#[must_use]
pub fn definition_check() -> RunCheck {
    Arc::new(|experiment, vars| {
        tumult_core::engine::check_definition(experiment, vars).map_err(|e| e.to_string())
    })
}

/// A run accepted by `POST /api/runs`: the validated definition plus the
/// template variables to resolve. `env` and `target` are the
/// approval-relevant execution context — both are covered by the canonical
/// pin (T10, ADR-013).
pub struct RunRequest {
    pub registry_id: String,
    pub definition_toon: String,
    pub vars: HashMap<String, String>,
    /// Target environment name (tier-classified by
    /// [`crate::approvals::env_class`]); `"dev"` when the caller omits it.
    pub env: String,
    /// Whether the caller named `env`. The audit trail keeps it when not, so
    /// that the default never passes as what a person said.
    pub env_stated: bool,
    /// Optional target selector (service/host/…), pinning what the fault
    /// aims at.
    pub target: Option<String>,
}

impl RunRequest {
    /// What the audit trail keeps of where the run goes, with the private
    /// fingerprint `execution_hash` of its plan.
    pub(super) fn context(&self, execution_hash: &str) -> String {
        let mut context = serde_json::json!({
            "env": self.env, "target": self.target, "execution_hash": execution_hash,
        });
        if !self.env_stated {
            context["env_stated"] = serde_json::json!(false);
        }
        context.to_string()
    }
}

/// Why an enqueue was rejected.
#[derive(Debug)]
pub enum EnqueueError {
    /// Waiting queue is at capacity — the API maps this to 429.
    Full,
    /// Persisting the run row failed.
    Store(String),
    /// The tool policy refuses a value of the host the run names, or was
    /// not taken, so the tools of the run are not known. The text is safe
    /// to give the caller: fixed words, the names as written and the
    /// command of the admin, never a value.
    Refused(String),
}

/// The error of an enqueue whose run can not be prepared: the refusal of
/// the tool policy as it is, any other stage in fixed words.
fn not_prepared(error: String) -> EnqueueError {
    if error.starts_with("sources:") {
        return EnqueueError::Refused(error);
    }
    EnqueueError::Store("execution inputs cannot be resolved".into())
}

/// Why a stop request failed.
#[derive(Debug)]
pub enum StopError {
    NotFound,
    /// Already in a terminal state (the state value is included).
    Terminal(String),
    /// It ended and waits for its rollback: a retry is what it needs.
    RollbackPending,
    /// An earlier process of the daemon left it: its rollback comes first.
    Orphaned,
    Store(String),
}

/// Why dispatching an approved run failed.
#[derive(Debug)]
pub enum DispatchError {
    /// The run does not exist or is not waiting for approval.
    NotPending,
    /// The request of the run was bound anew after its release: the run
    /// waits for a new one.
    BoundAgain,
    /// Waiting queue is at capacity — retry before the approval TTL lapses.
    Full,
    /// The approval itself does not clear dispatch (reason included):
    /// rejected, not approved, consumed, or expired.
    Approval(String),
    /// Reading or writing the store failed.
    Store(String),
}

/// Cloneable handle to the run queue (mirrors [`IngestWriter`]).
#[derive(Clone)]
pub struct RunQueue {
    tx: mpsc::Sender<WorkItem>,
    waiting: Arc<Semaphore>,
    pub(super) shared: Arc<Shared>,
}

/// Parse, resolve and validate a run request: the pipeline of `tumult run`,
/// where configuration and secrets are read of the host of the daemon only
/// as the tool policy of `sources` lists them. Returns the resolved
/// experiment and the values of the run by the `TUMULT_CONFIG_*` /
/// `TUMULT_SECRET_*` names of older releases: the fingerprint of an
/// execution binding covers them, so a stored binding keeps matching. No
/// step of the daemon gets them: a step gets a value of the server only
/// where its own argument or env value names it. Shared by the worker
/// (enqueue path) and the API (validate / dry-run).
///
/// # Errors
/// Returns a stage-prefixed message (`parse:` / `sources:` / `config:` /
/// `secrets:` / `template:` / `validate:`) on any failure. A `sources:`
/// text names what the policy refuses in fixed words and the names of the
/// experiment as written, never a value.
pub fn prepare_run(
    definition_toon: &str,
    vars: &HashMap<String, String>,
    sources: &ServerSources,
) -> Result<(Experiment, HashMap<String, String>), String> {
    let definition = parse_definition(definition_toon)?;
    check_written(&definition)?;
    let policy = policy_for(&definition, sources)?;
    prepare_parsed(&definition, vars, &policy)
}

/// The tool policy that judges what `definition` reads of the host, for a
/// validate or a dry run of the API: the one of `sources`, or none when it
/// reads nothing, so a policy file that can not be taken does not stop the
/// check of a run that needs none of it. The worker takes the policy for
/// every run it starts, so there a policy file that can not be taken
/// refuses each run.
fn policy_for(
    definition: &Experiment,
    sources: &ServerSources,
) -> Result<Arc<tumult_core::tool_policy::ToolPolicy>, String> {
    let read = tumult_core::engine::host_read_of(definition);
    if read.variables.is_empty() && read.files.is_empty() {
        return Ok(Arc::new(
            tumult_core::tool_policy::ToolPolicy::without_file(),
        ));
    }
    taken(sources)
}

/// The tool policy of `sources`, or the `sources:` error of a run.
pub(super) fn taken(
    sources: &ServerSources,
) -> Result<Arc<tumult_core::tool_policy::ToolPolicy>, String> {
    sources().map_err(|reason| format!("sources: {reason}"))
}

/// The checks `tumult run` and the MCP run tool make of the written form
/// before any value is filled in, but the one of its placeholders: a
/// definition is registered before its run gives the values, and the fill
/// names a placeholder that nothing fills. The written form holds no value
/// of the daemon, so neither does the error.
fn check_written(definition: &Experiment) -> Result<(), String> {
    tumult_core::engine::validate_experiment(definition)
        .and_then(|()| tumult_core::engine::validate_regulatory(definition))
        .map_err(|error| format!("validate: {error}"))
}

/// As [`prepare_run`], for a stored run of which only the rollbacks are
/// left to run. Recovery starts no load, so the load is left out: one that
/// can no longer run does not keep the run from its cleanup.
pub(super) fn prepare_rollback(
    definition: Experiment,
    vars: &HashMap<String, String>,
    sources: &ServerSources,
) -> Result<(Experiment, HashMap<String, String>), String> {
    let definition = Experiment {
        load: None,
        ..definition
    };
    let policy = policy_for(&definition, sources)?;
    prepare_parsed(&definition, vars, &policy)
}

fn parse_definition(definition_toon: &str) -> Result<Experiment, String> {
    tumult_core::engine::parse_experiment(definition_toon).map_err(|e| format!("parse: {e}"))
}

fn prepare_parsed(
    definition: &Experiment,
    vars: &HashMap<String, String>,
    policy: &tumult_core::tool_policy::ToolPolicy,
) -> Result<(Experiment, HashMap<String, String>), String> {
    let sources = read_sources(definition, vars, policy)?;
    prepare_definition(definition, vars, &sources)
}

/// The values of the host `definition` names, as a service under `policy`
/// reads them, or the error of the run with its stage.
pub(super) fn read_sources(
    definition: &Experiment,
    vars: &HashMap<String, String>,
    policy: &tumult_core::tool_policy::ToolPolicy,
) -> Result<tumult_core::engine::Sources, String> {
    use tumult_core::engine::SourcesError;
    tumult_core::engine::read_sources(definition, vars, policy).map_err(|error| match error {
        SourcesError::Refused(refusal) => format!("sources: {refusal}"),
        SourcesError::Config(e) => format!("config: {e}"),
        SourcesError::Secrets(e) => format!("secrets: {e}"),
    })
}

pub(super) fn prepare_definition(
    definition: &Experiment,
    vars: &HashMap<String, String>,
    sources: &tumult_core::engine::Sources,
) -> Result<(Experiment, HashMap<String, String>), String> {
    use tumult_core::engine::{
        apply_template_vars, build_config_env, build_secret_env, flatten_secrets, validate_filled,
    };
    let experiment = definition.clone();
    let config = &sources.config;
    let secrets_flat = flatten_secrets(&sources.secrets);
    let experiment = if vars.is_empty() && config.is_empty() && secrets_flat.is_empty() {
        experiment
    } else {
        apply_template_vars(&experiment, vars, config, &secrets_flat)
            .map_err(|e| format!("template: {e}"))?
    };
    validate_filled(&experiment).map_err(|e| format!("validate: {e}"))?;
    let (config_env, skipped_config) = build_config_env(config);
    let (secret_env, skipped_secrets) = build_secret_env(&secrets_flat);
    for key in skipped_config {
        tracing::warn!(%key, "configuration key cannot be injected as an environment variable");
    }
    for key in skipped_secrets {
        tracing::warn!(%key, "secret reference cannot be injected as an environment variable");
    }
    let mut injected = config_env;
    injected.extend(secret_env);
    Ok((experiment, injected))
}

/// Wire the experiment's declared controls into a registry sharing the run's
/// executor (mirrors the CLI's wiring).
pub(super) fn build_controls(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
) -> Arc<tumult_core::controls::ControlRegistry> {
    Arc::new(control_registry(experiment, executor))
}

/// The controls `experiment` declares, as a registry that can take more.
pub(super) fn control_registry(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
) -> tumult_core::controls::ControlRegistry {
    let mut controls = tumult_core::controls::ControlRegistry::new();
    for control in &experiment.controls {
        controls.register(Box::new(tumult_core::controls::ProviderControl::new(
            control.clone(),
            Arc::clone(executor),
        )));
    }
    controls
}

impl RunQueue {
    /// Spawn the worker pool on the current tokio runtime. Workers exit when
    /// every `RunQueue` clone is dropped and the channel closes; the approval
    /// sweeper runs until [`RunQueue::shutdown`] is called. A run is checked
    /// with the checks of the file only: see [`RunCheck`].
    #[must_use]
    pub fn spawn(
        ingest: IngestWriter,
        db_path: PathBuf,
        config: RunQueueConfig,
        factory: ExecutorFactory,
    ) -> Self {
        Self::spawn_with_check(ingest, db_path, config, factory, definition_check())
    }

    /// As [`RunQueue::spawn`], with `check` as the check of each run when
    /// it is dispatched.
    #[must_use]
    pub fn spawn_with_check(
        ingest: IngestWriter,
        db_path: PathBuf,
        config: RunQueueConfig,
        factory: ExecutorFactory,
        check: RunCheck,
    ) -> Self {
        Self::spawn_serving(ingest, db_path, config, factory, check, no_server_sources())
    }

    /// As [`RunQueue::spawn_with_check`], with each run reading the values
    /// of the host that the tool policy of `sources` lists.
    #[must_use]
    pub fn spawn_serving(
        ingest: IngestWriter,
        db_path: PathBuf,
        config: RunQueueConfig,
        factory: ExecutorFactory,
        check: RunCheck,
        sources: ServerSources,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<WorkItem>(config.queue_depth.max(1));
        let shared = Arc::new(Shared {
            db_path,
            ingest,
            tokens: Mutex::new(HashMap::new()),
            check,
            sources,
            factory: Arc::clone(&factory),
            shutdown: CancellationToken::new(),
            own_environment: std::sync::RwLock::new(tumult_core::environment::of_this_process()),
            effects: std::sync::RwLock::new(None),
        });
        // One receiver fan-out: wrap in a Mutex so N workers share it.
        let rx = Arc::new(tokio::sync::Mutex::new(rx));
        for _ in 0..config.concurrency.max(1) {
            let rx = Arc::clone(&rx);
            let shared = Arc::clone(&shared);
            let factory = Arc::clone(&factory);
            tokio::spawn(async move {
                loop {
                    let item = {
                        let mut guard = rx.lock().await;
                        guard.recv().await
                    };
                    let Some(item) = item else { break };
                    process(item, &shared, &factory).await;
                }
                tracing::info!("run queue worker exiting (channel closed)");
            });
        }
        // Approval TTL sweeper (T10): gated runs whose approval lapses
        // before dispatch transition to the terminal `expired` state. The
        // approve path also checks the TTL lazily; this task is what makes
        // a lapsed request terminal rather than merely undispatchable. It
        // exits on `RunQueue::shutdown` so the shared `IngestWriter` clone
        // is released before the daemon drains the writer channel.
        {
            let shared = Arc::clone(&shared);
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(config.sweep_interval);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                // interval's first tick fires immediately; consume it so the
                // first sweep runs one full interval after boot (approve and
                // break-glass also check the TTL lazily — nothing is
                // dispatchable in the gap either way).
                interval.tick().await;
                loop {
                    tokio::select! {
                        _ = interval.tick() => sweep_expired_approvals(&shared).await,
                        () = shared.shutdown.cancelled() => {
                            tracing::info!("approval sweeper exiting (shutdown)");
                            break;
                        }
                    }
                }
            });
        }
        Self {
            tx,
            waiting: Arc::new(Semaphore::new(config.queue_depth.max(1))),
            shared,
        }
    }

    /// The tool policy a run of this queue reads the values of the host
    /// under.
    #[must_use]
    pub fn sources(&self) -> ServerSources {
        Arc::clone(&self.shared.sources)
    }

    /// Signal background tasks (the approval sweeper) to stop. The daemon
    /// calls this before draining the ingest writer: the sweeper holds the
    /// shared `IngestWriter` clone, and the writer channel closes only once
    /// every clone is dropped.
    pub fn shutdown(&self) {
        self.shared.shutdown.cancel();
    }

    /// The check a run of `definition_toon` with the template values `vars`
    /// gets when it is dispatched: the file, the SLOs its objectives name,
    /// the tool policy on each step and the programs the steps need. A
    /// campaign checks each of its experiments with it before the first one
    /// starts.
    pub(crate) fn check_definition(
        &self,
        definition_toon: &str,
        vars: &HashMap<String, String>,
        env: Option<&str>,
    ) -> Result<(), String> {
        self.judge_stored(definition_toon, vars, env)?;
        check_stored_slos(&self.shared, definition_toon)
    }

    /// Where the operator says that this daemon runs: `TUMULT_ENVIRONMENT`,
    /// unless [`Self::runs_in`] said another one.
    #[must_use]
    pub fn own_environment(&self) -> Option<String> {
        self.shared.own_environment()
    }

    /// `effects` tells what each step of a plan does. Until someone says it,
    /// no plan counts as one that only measures, and no run starts alone.
    pub fn knows_effects(&self, effects: EffectsOf) {
        let known = self.shared.effects.write();
        *known.unwrap_or_else(std::sync::PoisonError::into_inner) = Some(effects);
    }

    /// The operator says that this daemon runs in `environment`, or says
    /// nothing.
    pub fn runs_in(&self, environment: Option<String>) {
        let own = self.shared.own_environment.write();
        *own.unwrap_or_else(std::sync::PoisonError::into_inner) = environment;
    }

    /// Judge `run` with what the executor of such a run knows of it: the one
    /// place that says its tier and whether it starts with no approval. It
    /// reads the plugin folders of the operator.
    ///
    /// # Errors
    /// Returns why the run may not start, and what to do.
    pub fn judge(&self, run: RunToJudge<'_>, require_binding: bool) -> Result<Judged, String> {
        self.shared.judge(run, require_binding)
    }

    /// What `run` would wait for once an admin allowed its test.
    #[must_use]
    pub fn once_allowed(&self, run: RunToJudge<'_>, by_an_agent: bool) -> Waits {
        let known = self.known(run.plan, run.env);
        let (lake, daemon) = (&self.shared.db_path, self.own_environment());
        once_bound(lake, run, by_an_agent, daemon.as_deref(), &known)
    }

    /// What the executor of a run in `env` knows of `plan`.
    #[must_use]
    pub fn known(&self, plan: &Experiment, env: &str) -> Known {
        self.shared.known(plan, env)
    }

    /// Persist and queue a run. Rejects with [`EnqueueError::Full`] when the
    /// waiting queue is at capacity — before anything is persisted. `actor`
    /// is the authenticated identity behind the enqueue, recorded on the
    /// `enqueued` audit event (`None` when unauthenticated).
    ///
    /// # Errors
    /// See [`EnqueueError`].
    pub async fn enqueue(
        &self,
        request: RunRequest,
        actor: Option<String>,
    ) -> Result<String, EnqueueError> {
        self.enqueue_checked(request, actor, None).await
    }

    /// Enqueue only if inputs still match the caller's resolved preview.
    pub async fn enqueue_checked(
        &self,
        request: RunRequest,
        actor: Option<String>,
        expected_hash: Option<String>,
    ) -> Result<String, EnqueueError> {
        self.enqueue_through(None, request, actor, None, expected_hash)
            .await
    }

    /// As [`Self::enqueue_checked`], for a run asked for through an agent:
    /// `agent` is the detail of the `through_agent` audit event, written in
    /// the same transaction as the run.
    ///
    /// # Errors
    /// See [`EnqueueError`].
    pub async fn enqueue_through(
        &self,
        run_id: Option<String>,
        request: RunRequest,
        actor: Option<String>,
        agent: Option<String>,
        expected_hash: Option<String>,
    ) -> Result<String, EnqueueError> {
        let permit = self
            .waiting
            .clone()
            .try_acquire_owned()
            .map_err(|_| EnqueueError::Full)?;
        let run_id = run_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let params_json = if request.vars.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&request.vars).unwrap_or_default())
        };
        let new_run = NewRun {
            id: run_id.clone(),
            registry_id: request.registry_id.clone(),
            params_json,
            queued_at_ns: now_ns(),
            actor,
        };
        let (resolved, injected) = prepare_run(
            &request.definition_toon,
            &request.vars,
            &self.shared.sources,
        )
        .map_err(not_prepared)?;
        let execution_hash = crate::execution_policy::execution_hash(&resolved, &injected)
            .map_err(EnqueueError::Store)?;
        if expected_hash
            .as_deref()
            .is_some_and(|expected| expected != execution_hash)
        {
            return Err(EnqueueError::Store(
                "execution inputs changed since preview; request again".into(),
            ));
        }
        // A run that nobody approves says why. The worker checks once more that
        // it still holds.
        let run = RunToJudge {
            plan: &resolved,
            injected: &injected,
            env: &request.env,
            target: request.target.as_deref(),
        };
        let judged = self.shared.judge(run, false).map_err(EnqueueError::Store)?;
        let allowed = judged.starts_alone(agent.is_some());
        // Whoever judged the run sends its hash. What let it start may be gone
        // since, and no run waits here for a person. Without a hash it is a
        // trusted call in this process.
        if expected_hash.is_some() && allowed.is_none() {
            return Err(EnqueueError::Store(
                "what let this run start without an approval changed a moment ago; ask for the \
                 run again"
                    .into(),
            ));
        }
        let context = request.context(&execution_hash);
        exec_write(&self.shared.ingest, move |writer| {
            writer
                .insert_allowed_run(
                    &new_run,
                    Some(&context),
                    agent.as_deref(),
                    allowed.as_deref(),
                )
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(EnqueueError::Store)?;
        let item = WorkItem {
            run_id: run_id.clone(),
            request,
            approval: None,
            _permit: permit,
        };
        // The channel capacity matches the semaphore, so this cannot block
        // meaningfully; a closed channel means shutdown.
        if self.tx.send(item).await.is_err() {
            return Err(EnqueueError::Store("run queue stopped".into()));
        }
        Ok(run_id)
    }

    /// Keep a run of `request` that the daemon could not start, for `reason`:
    /// it is failed from the start, waits for no approval and never reaches
    /// a worker. `plan` is its plan with its values, and what they are.
    ///
    /// # Errors
    /// Returns why the run could not be stored.
    pub(crate) async fn record_refused(
        &self,
        request: RunRequest,
        actor: Option<String>,
        plan: (&Experiment, &HashMap<String, String>),
        reason: String,
    ) -> Result<String, String> {
        let execution_hash = crate::execution_policy::execution_hash(plan.0, plan.1)?;
        let context = request.context(&execution_hash);
        let params_json = (!request.vars.is_empty())
            .then(|| serde_json::to_string(&request.vars).unwrap_or_default());
        let run_id = uuid::Uuid::new_v4().to_string();
        let new_run = NewRun {
            id: run_id.clone(),
            registry_id: request.registry_id,
            params_json,
            queued_at_ns: now_ns(),
            actor,
        };
        let not_needed = Some(tumult_lake::rollback_status::NOT_NEEDED);
        exec_write(&self.shared.ingest, move |writer| {
            writer
                .insert_run_with_context(&new_run, Some(&context))
                .and_then(|()| {
                    let failed = tumult_lake::run_state::FAILED;
                    writer.finish_run(&new_run.id, failed, None, not_needed, Some(&reason))
                })
                .map_err(|e| e.to_string())
        })
        .await?;
        crate::daemon_metrics::run_failed();
        Ok(run_id)
    }

    /// Persist a gated run (tier T1–T3): the run row waits in
    /// `pending_approval` with its canonical pin and TTL recorded, and
    /// nothing enters the worker channel until [`Self::dispatch_approved`]
    /// (T10, ADR-013). Returns the run id.
    ///
    /// # Errors
    /// See [`EnqueueError`].
    pub async fn request_gated(
        &self,
        request: RunRequest,
        tier: Tier,
        actor: Option<String>,
    ) -> Result<String, EnqueueError> {
        self.request_gated_checked(request, tier, actor, None).await
    }

    /// Request approval only if inputs still match the classified artifact.
    pub async fn request_gated_checked(
        &self,
        request: RunRequest,
        tier: Tier,
        actor: Option<String>,
        expected_hash: Option<String>,
    ) -> Result<String, EnqueueError> {
        self.request_gated_through(None, request, tier, actor, None, expected_hash)
            .await
    }

    /// As [`Self::request_gated_checked`], for a run asked for through an
    /// agent: `agent` is the detail of the `through_agent` audit event,
    /// written in the same transaction as the run.
    ///
    /// # Errors
    /// See [`EnqueueError`].
    pub async fn request_gated_through(
        &self,
        run_id: Option<String>,
        request: RunRequest,
        tier: Tier,
        actor: Option<String>,
        agent: Option<String>,
        expected_hash: Option<String>,
    ) -> Result<String, EnqueueError> {
        let (resolved, injected) = prepare_run(
            &request.definition_toon,
            &request.vars,
            &self.shared.sources,
        )
        .map_err(not_prepared)?;
        let run = RunToJudge {
            plan: &resolved,
            injected: &injected,
            env: &request.env,
            target: request.target.as_deref(),
        };
        let current_tier = self
            .shared
            .judge(run, false)
            .map_err(EnqueueError::Store)?
            .tier;
        if current_tier > tier {
            return Err(EnqueueError::Store(
                "execution inputs changed risk tier; preview and request again".into(),
            ));
        }
        // The plan, its environment, its target and its tools, as they are
        // now: an approval binds them.
        let executor = self.shared.executor_in(Some(&request.env));
        let binding = Binding::of(&request, &resolved, &injected, executor.as_ref())
            .map_err(|refusal| EnqueueError::Refused(refusal.to_string()))?;
        let execution_hash = binding.execution_hash;
        if expected_hash
            .as_deref()
            .is_some_and(|expected| expected != execution_hash)
        {
            return Err(EnqueueError::Store(
                "execution inputs changed since preview; request again".into(),
            ));
        }
        let run_id = run_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let now = now_ns();
        let approval = ApprovalRequest {
            run_id: run_id.clone(),
            tier: tier.as_str().to_string(),
            pin_hash: binding.pin.clone(),
            env: request.env.clone(),
            target: request.target.clone(),
            quorum_required: APPROVALS_REQUIRED,
            requested_by: actor
                .clone()
                .unwrap_or_else(|| tumult_core::types::RunPeople::OPEN_REQUESTER.into()),
            requested_at_ns: now,
            expires_at_ns: now + tier.ttl_ns(),
            tools: Some(binding.tools),
        };
        let params_json = if request.vars.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&request.vars).unwrap_or_default())
        };
        let new_run = NewRun {
            id: run_id.clone(),
            registry_id: request.registry_id.clone(),
            params_json,
            queued_at_ns: now,
            actor,
        };
        let detail = format!(
            "tier {} ttl {}h pin {}",
            approval.tier,
            tier.ttl_ns() / 3_600_000_000_000,
            binding.pin
        );
        let context = request.context(&execution_hash);
        exec_write(&self.shared.ingest, move |writer| {
            writer
                .insert_gated_run_by_agent(
                    &new_run,
                    &approval,
                    Some(&detail),
                    Some(&context),
                    agent.as_deref(),
                )
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(EnqueueError::Store)?;
        Ok(run_id)
    }
}
