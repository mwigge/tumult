//! Experiment runner — orchestrates five-phase execution lifecycle.
//!
//! The runner coordinates:
//! 1. Estimate recording (Phase 0)
//! 2. Optional probe-only observation (statistical acquisition remains external)
//! 3. Hypothesis evaluation (before)
//! 4. Method execution with during-phase sampling (Phase 2)
//! 5. Post-phase recovery measurement (Phase 3)
//! 6. Hypothesis evaluation (after)
//! 7. Rollback execution
//! 8. Analysis (Phase 4)
//! 9. Journal creation

use std::time::Duration;

use crate::execution::RollbackStrategy;
use crate::types::{Activity, Experiment, LoadConfig, LoadResult, LoadTool, VersionShare};

use thiserror::Error;
use tokio_util::sync::CancellationToken;

mod activity;
mod baseline;
mod claim;
/// K6 load executor — spawns k6 and parses its summary into a `LoadResult`.
pub mod driver_environment;
mod experiment;
mod gameday;
mod guard;
pub mod k6;
mod load;
pub mod load_profile;
mod looks;
pub(crate) mod nfr;
pub mod oha;
mod phases;
pub(crate) mod robustness;
mod sampler;
mod settle;
mod telemetry;

pub use experiment::{
    injected_nothing, run_experiment, run_experiment_with_sampling, run_orphan_rollback,
};
pub use gameday::{run_gameday, run_gameday_with_wiring, ExperimentWiring};
pub use settle::{left_of, roll_back_and_settle, rolled_back, settle, Settled, LEFT_BEHIND};
pub use telemetry::epoch_nanos_now;

pub(crate) const TRACER_NAME: &str = "tumult-engine";

/// Errors produced by the runner before or during experiment orchestration.
#[derive(Error, Debug)]
pub enum RunnerError {
    /// The experiment's method section contains no steps.
    #[error("experiment has no method steps")]
    EmptyMethod,
    #[error("baseline-only requires at least one steady-state probe")]
    MissingBaselineProbes,
    /// A declared load could not start, or its tool has no adapter. No
    /// fault ran.
    #[error("load startup failed: {0}")]
    LoadStart(String),
    /// The tool policy refuses the script of a k6 load
    /// ([`crate::tool_policy::ToolPolicy::load_script`]). No fault ran.
    #[error("{0}")]
    LoadScriptRefused(String),
    /// A `GameDay` declares a different number of experiments than were provided.
    #[error("gameday declares {declared} experiments but {provided} were provided")]
    ExperimentCountMismatch { declared: usize, provided: usize },
    /// The `recovery` block asks for a window the post phase cannot watch
    /// (see [`crate::types::RecoveryConfig::invalid_reason`]). No fault ran.
    #[error("recovery is invalid: {0}")]
    InvalidRecovery(String),
    /// An objective names an SLO that [`RunConfig::slos`] does not hold.
    /// No fault ran.
    #[error(transparent)]
    UnknownSlo(#[from] crate::slo::UnknownSlo),
    /// The tool policy refuses a step of the plan. No step ran.
    #[error("{0}")]
    ToolPolicy(crate::tool_policy::PlanRefusal),
    /// The run did not start its method, and a probe before it left
    /// something: `left` says what.
    #[error("{error}; a fault may still be active: {left}")]
    Left {
        /// Why the run did not start.
        error: Box<RunnerError>,
        /// What is left, for the reader of the run.
        left: String,
    },
}

impl RunnerError {
    /// The error for a remote caller: made from fixed words and the
    /// experiment as `written`, never from the filled plan. A tool policy
    /// refusal and an unknown SLO name what `written` names at the same
    /// place, or their place without it; an error whose text could hold a
    /// filled value says only what failed. The full text is for the log of
    /// the service.
    #[must_use]
    pub fn for_caller(&self, written: Option<&crate::types::Experiment>) -> String {
        match self {
            Self::ToolPolicy(refusal) => {
                written.map_or_else(|| refusal.to_string(), |written| refusal.named_in(written))
            }
            Self::UnknownSlo(unknown) => written.map_or_else(
                || {
                    format!(
                        "objective {} names an SLO the run has no SLO of",
                        unknown.index + 1
                    )
                },
                |written| unknown.as_in(written).to_string(),
            ),
            Self::Left { error, left } => format!(
                "{}; a fault may still be active: {left}",
                error.for_caller(written)
            ),
            Self::LoadStart(_) => "load startup failed; the log of the service says why".into(),
            Self::LoadScriptRefused(_) => crate::tool_policy::LOAD_SCRIPT_RULE.into(),
            Self::InvalidRecovery(_) => {
                "recovery is invalid; the log of the service says why".into()
            }
            Self::EmptyMethod
            | Self::MissingBaselineProbes
            | Self::ExperimentCountMismatch { .. } => self.to_string(),
        }
    }

    /// The full text, a tool policy refusal named as the `filled` plan
    /// names its steps: for the log of a service and the user of the CLI,
    /// never for a remote caller.
    #[must_use]
    pub fn with_values(&self, filled: &crate::types::Experiment) -> String {
        match self {
            Self::ToolPolicy(refusal) => refusal.named_in(filled),
            Self::Left { error, left } => format!(
                "{}; a fault may still be active: {left}",
                error.with_values(filled)
            ),
            other => other.to_string(),
        }
    }
}

/// Probe sampling cadence for during-phase and post-phase collection.
///
/// The runner samples hypothesis probes concurrently with the method
/// (during phase) and again after it completes (post phase, to measure
/// recovery). Defaults are conservative: experiments without hypothesis
/// probes skip sampling entirely, and probes that are already back within
/// tolerance finish the post phase after a single round, so simple
/// experiments see no added latency.
#[derive(Debug, Clone)]
pub struct SamplingConfig {
    /// Pause between probe sampling rounds of the during phase, and
    /// between two reads of the guards.
    pub interval: Duration,
    /// Upper bound on during-phase sampling rounds, guarding against
    /// unbounded sample growth for long-running methods.
    pub max_during_samples: u32,
    /// How long the post phase keeps sampling while waiting for probes to
    /// return within tolerance (recovery) before giving up.
    pub recovery_timeout: Duration,
    /// Pause between probe sampling rounds of the post phase.
    pub recovery_interval: Duration,
}

impl Default for SamplingConfig {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(1),
            max_during_samples: 300,
            recovery_timeout: Duration::from_secs(30),
            recovery_interval: Duration::from_secs(1),
        }
    }
}

impl SamplingConfig {
    /// The cadence of a run of `experiment`: its `recovery` block sets how
    /// long the post phase watches and how often it reads the probes. An
    /// experiment without the block gets [`SamplingConfig::default`].
    ///
    /// # Errors
    ///
    /// Returns [`RunnerError::InvalidRecovery`] for a window the post phase
    /// cannot watch.
    pub fn for_experiment(experiment: &Experiment) -> Result<Self, RunnerError> {
        let Some(recovery) = experiment.recovery else {
            return Ok(Self::default());
        };
        if let Some(reason) = recovery.invalid_reason() {
            return Err(RunnerError::InvalidRecovery(reason));
        }
        Ok(Self {
            recovery_timeout: Duration::from_secs_f64(recovery.window_s),
            recovery_interval: Duration::from_secs_f64(recovery.interval_s),
            ..Self::default()
        })
    }
}

/// Outcome of executing a single activity via a provider.
#[derive(Debug, Clone)]
pub struct ActivityOutcome {
    /// Whether the activity succeeded.
    pub success: bool,
    /// Provider output captured on success, if any.
    pub output: Option<String>,
    /// Failure reason captured on error, if any.
    pub error: Option<String>,
    /// Execution duration in milliseconds.
    pub duration_ms: u64,
}

/// Trait for executing activities -- allows mocking in tests.
pub trait ActivityExecutor: Send + Sync {
    /// Executes a single activity and returns its outcome.
    fn execute(&self, activity: &Activity) -> ActivityOutcome;

    /// Executes a single activity, and ends it early when `stop` fires.
    ///
    /// The runner calls this for the steps of the method, with the token
    /// that a guard halt or a stop of the run cancels. A step that was ended
    /// this way did not succeed, and its error says that it was stopped.
    /// Rollbacks and the probes of the steady state go through
    /// [`execute`](Self::execute): a stop does not end the cleanup.
    ///
    /// The default cannot stop a step: it runs the step to its end.
    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        let _ = stop;
        self.execute(activity)
    }

    /// Where the probe `step` looks from, its values filled in, as the
    /// plugin it calls says it. The runner asks for the probes that ran and
    /// whose author did not say it, to keep it in the journal. `None`, the
    /// default, is "not said".
    fn layer_of(&self, step: &Activity) -> Option<crate::types::Layer> {
        let _ = step;
        None
    }

    /// Executes the step a control declares, at the event `identity`
    /// names. An executor that judges steps judges `activity` as it is
    /// declared, and then gives the step the identity: in the environment
    /// of a `process` step, as arguments of a `script` or `native` step.
    ///
    /// The default gives the identity first, then runs the step with
    /// [`execute`](Self::execute).
    fn execute_control(
        &self,
        activity: &Activity,
        identity: &crate::controls::ControlIdentity,
    ) -> ActivityOutcome {
        self.execute(&identity.given_to(activity))
    }

    /// The verdict of the tool policy on the whole plan of `experiment`,
    /// its values filled in, before the first step: what the journal
    /// records of it, or why the run may not start. The runner asks before
    /// its first step.
    ///
    /// The default judges nothing and records nothing: it is for an
    /// executor that starts no program, such as a stand-in in a test. The
    /// executor that starts programs judges each step again when it starts.
    ///
    /// # Errors
    ///
    /// Returns the refusal, with the place and the rule of each refused
    /// step.
    fn clear_plan(
        &self,
        experiment: &crate::types::Experiment,
    ) -> Result<Option<crate::tool_policy::ToolPolicyRecord>, crate::tool_policy::PlanRefusal> {
        let _ = experiment;
        Ok(None)
    }

    /// Makes ready what the cleared plan of `experiment` needs before its
    /// first step. What it installed is in [`installed`](Self::installed),
    /// also when it ends with an error. The runner calls it
    /// after [`clear_plan`](Self::clear_plan), once, before the load, the
    /// controls and every step. When `stop` fires it ends early with an
    /// error. The default, for an executor that starts no program, makes
    /// nothing.
    ///
    /// # Errors
    ///
    /// Returns why the plan can not start. No step ran then.
    fn prepare(
        &self,
        experiment: &crate::types::Experiment,
        stop: Option<&CancellationToken>,
    ) -> Result<(), crate::tool_policy::PlanRefusal> {
        let _ = (experiment, stop);
        Ok(())
    }

    /// Every package this executor installed so far, the oldest first. The
    /// default, for an executor that installs nothing, has none.
    fn installed(&self) -> Vec<crate::tool_policy::PackageRecord> {
        Vec::new()
    }

    /// This executor for a run in `environment`, the one its operator or
    /// the daemon names. `None`, the default, for an executor that does the
    /// same in every environment.
    fn in_environment(&self, environment: &str) -> Option<std::sync::Arc<dyn ActivityExecutor>> {
        let _ = environment;
        None
    }

    /// Every refusal the plan of `experiment`, its values filled in, would
    /// get before its first step. It only reads: it starts nothing and
    /// writes nothing, so a dry run asks it. The default, for an executor
    /// that judges nothing, refuses nothing.
    fn refusals_of(
        &self,
        experiment: &crate::types::Experiment,
    ) -> Vec<crate::tool_policy::PlanRefusal> {
        let _ = experiment;
        Vec::new()
    }

    /// Each step of the plan of `experiment`, its values filled in, that
    /// runs under an entry of the admin; none for a plan that is refused. It
    /// only reads. The default, for an executor that judges nothing, knows
    /// none.
    fn admin_steps_of(
        &self,
        experiment: &crate::types::Experiment,
    ) -> Vec<crate::tool_policy::AdminStep> {
        let _ = experiment;
        Vec::new()
    }

    /// The tools the plan of `experiment`, its values filled in, uses, each
    /// with the digest of its files or the version it is built in. An
    /// approval binds them. It only reads, and a run gets the tools this
    /// executor named. The default, for an executor that starts no
    /// program, names none.
    ///
    /// # Errors
    ///
    /// Returns the refusal when the tools can not be known, as when the
    /// tool policy was not taken.
    fn tools_of(
        &self,
        experiment: &crate::types::Experiment,
    ) -> Result<std::collections::BTreeMap<String, String>, crate::tool_policy::PlanRefusal> {
        let _ = experiment;
        Ok(std::collections::BTreeMap::new())
    }

    /// The tool policy this executor judges steps with. The run judges its
    /// load block with the same one. The default, for an executor that
    /// starts no program, is the policy of no policy file.
    fn tool_policy(&self) -> std::sync::Arc<crate::tool_policy::ToolPolicy> {
        std::sync::Arc::new(crate::tool_policy::ToolPolicy::without_file())
    }

    /// What a service stores of the run of this executor, before its first
    /// step, to find what the run left when the service crashes. The
    /// default is for an executor that starts no program.
    ///
    /// # Errors
    ///
    /// Why the run can not be traced. Such a run does not start.
    fn traces(&self) -> Result<Option<RunTraces>, String> {
        Ok(None)
    }

    /// The folder where the runner claims the k6 or the oha of the `load:`
    /// block while it runs. Only a run that a service traces
    /// ([`traces`](Self::traces)) has one. The default has none.
    ///
    /// # Errors
    ///
    /// Why the folder can not be made. The load does not start then.
    fn load_claims(&self) -> Result<Option<std::path::PathBuf>, String> {
        Ok(None)
    }

    /// End what a run of an earlier process of the service left on this
    /// host, from the `traces` that process stored.
    ///
    /// The default is for an executor that starts no program.
    ///
    /// # Errors
    ///
    /// [`NotEnded`]: what the run left still runs, or nothing tells.
    fn end_left_behind(&self, traces: &RunTraces) -> Result<(), NotEnded> {
        let _ = traces;
        Ok(())
    }

    /// How many claims that a later look needs the folder of `traces` holds.
    ///
    /// The default is for an executor that starts no program.
    fn count_claims(&self, traces: &RunTraces) -> usize {
        let _ = traces;
        0
    }

    /// Remove the folders of the run with `traces`: it is over, or a person
    /// closed it, and no later look needs its claims.
    ///
    /// The default is for an executor that starts no program.
    fn forget(&self, traces: &RunTraces) {
        let _ = traces;
    }

    /// End what the run of this executor claimed, and look for what is left
    /// of it, within a bounded time. The end of every run asks
    /// ([`settle`](fn@settle)), before it says that it is done.
    ///
    /// The default is for an executor that starts no program.
    ///
    /// # Errors
    ///
    /// [`NotEnded`]: something still runs, or nothing tells.
    fn end_own(&self) -> Result<(), NotEnded> {
        Ok(())
    }

    /// Where the k6 script of a load of a run of this executor is looked
    /// for, besides the folders of the tool policy. The runner asks only
    /// for a k6 load. The default is the places of this process, with no
    /// bundled scripts.
    fn load_places(&self) -> crate::tool_policy::LoadPlaces {
        crate::tool_policy::LoadPlaces::of_this_process()
    }
}

/// What a service stores of a run to find, after a crash, the processes its
/// steps left on the host.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunTraces {
    /// The private folder of the run: every script step has it in its
    /// environment, and a session that outlives its step is claimed in it.
    pub folder: std::path::PathBuf,
    /// The folder of `HOME` and `TMPDIR` of the steps: a `process` step has
    /// it in its environment too. `None` in the plan of an earlier version.
    #[serde(default)]
    pub home: Option<std::path::PathBuf>,
    /// When the run began, in clock ticks since boot. A process whose
    /// environment can not be read may come from the run only if it started
    /// later.
    #[serde(default)]
    pub since: Option<u64>,
    /// How many claims `folder` held when a look at the run was not clean.
    /// They count for the next look: when one is gone then, nothing tells what
    /// is left. `None` for a run with no such look.
    #[serde(default)]
    pub open_claims: Option<usize>,
    /// Where the processes of the run have their pids. `None` when the
    /// system does not tell.
    pub pids: Option<PidPlace>,
}

/// Why the end of what a run left is not known to be complete. The words
/// name no folder of the host, and on a service no process either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotEnded {
    /// A process of the run still runs, and no claim lets the service end
    /// it.
    StillRuns(String),
    /// Nothing tells whether one does.
    Unknown(String),
}

/// The boot of a host and the space of its pids. A pid means the same
/// process only in the same place.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PidPlace {
    /// The id of the boot of the host.
    pub boot: String,
    /// The id of the machine (`/etc/machine-id`), when it has one. Another
    /// boot on another machine does not tell that the first one ended.
    #[serde(default)]
    pub machine: Option<String>,
    /// The start time of the process 1, in clock ticks since boot: another
    /// one for each container. `None` when it can not be read.
    pub init_start: Option<u64>,
    /// The number of the space of the pids. The system may give it again once
    /// the space ended.
    #[serde(default)]
    pub space: Option<u64>,
    /// Whether the pids are those of a container, not of the host.
    pub container: bool,
    /// Whether that place ends with the process that ran the run, and every
    /// process in it: it was process 1, or the child that a known init as
    /// process 1 waited for. Read when the run began.
    #[serde(default)]
    pub ends_with_it: bool,
    /// The control group of the process that ran the run, which its steps
    /// inherit. `None` when it can not be read.
    #[serde(default)]
    pub control_group: Option<String>,
}

/// Handle to a running load test process.
///
/// Returned by [`LoadExecutor::start`]. Call [`LoadExecutor::stop`]
/// to terminate the process and collect results.
pub struct LoadHandle {
    /// Opaque handle — implementations store process state here.
    pub inner: Box<dyn std::any::Any + Send>,
}

/// Trait for starting and stopping load test tools (k6, `JMeter`).
///
/// Implementations spawn a background process and parse metrics
/// from its output when stopped.
pub trait LoadExecutor: Send + Sync {
    /// Starts the load tool as a background process.
    ///
    /// # Errors
    ///
    /// Returns an error if the load tool binary is not found or fails to start.
    fn start(&self, config: &LoadConfig) -> Result<LoadHandle, String>;

    /// Stops the running load test and collects metrics.
    ///
    /// # Errors
    ///
    /// Returns an error if the process cannot be stopped or metrics cannot be parsed.
    fn stop(&self, handle: LoadHandle) -> Result<LoadResult, String>;

    /// Ends the load test at once because the run was halted or
    /// interrupted: nothing may keep hitting the target while a fault is
    /// still injected and rollbacks wait. Whatever had been measured is
    /// kept. The default is [`LoadExecutor::stop`], for tools whose stop
    /// never waits.
    ///
    /// # Errors
    ///
    /// Returns an error if the tool had measured nothing yet.
    fn abort(&self, handle: LoadHandle) -> Result<LoadResult, String> {
        self.stop(handle)
    }
}

/// The adapter for a configured load tool. `jmeter` is accepted by the
/// definition format but has no adapter, so asking for it is an error
/// rather than a silent fallback to k6. Validation asks here too, so such
/// a load is refused before the run. An adapter starts only if `policy`
/// clears its tool.
///
/// # Errors
///
/// Returns an error naming the supported tools when `tool` has no adapter,
/// and the rule when `policy` refuses the tool.
pub fn load_executor_for(
    tool: &LoadTool,
    policy: &crate::tool_policy::ToolPolicy,
) -> Result<std::sync::Arc<dyn LoadExecutor>, String> {
    claimed_load_executor_for(tool, policy, None)
}

/// [`load_executor_for`], with the folder `claims` where the driver is
/// claimed while it runs.
fn claimed_load_executor_for(
    tool: &LoadTool,
    policy: &crate::tool_policy::ToolPolicy,
    claims: Option<std::path::PathBuf>,
) -> Result<std::sync::Arc<dyn LoadExecutor>, String> {
    let environment = driver_environment::DriverEnvironment::of(policy).claimed_in(claims);
    let adapter: std::sync::Arc<dyn LoadExecutor> = match tool {
        LoadTool::K6 => std::sync::Arc::new(k6::K6LoadExecutor::new(environment)),
        LoadTool::Oha => {
            std::sync::Arc::new(oha::OhaLoadExecutor::default().with_environment(environment))
        }
        LoadTool::Jmeter => {
            return Err("no load adapter for jmeter; supported tools: k6, oha".into())
        }
    };
    match policy.judge_load(tool) {
        crate::tool_policy::Verdict::Refused { rule } => Err(rule.to_string()),
        crate::tool_policy::Verdict::Cleared { .. } => Ok(adapter),
    }
}

/// Selects the probe-only measurement path or ordinary fault execution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BaselineMode {
    /// Runs the experiment. One with a `baseline:` block is measured before
    /// its fault. The probes are judged by the tolerances they declare.
    #[default]
    Full,
    /// Runs the experiment and takes no baseline.
    Skip,
    /// Measures hypothesis probes only; never runs controls, load or faults.
    Only,
}

/// What a run measured and when: the question a
/// [`TargetVersionResolver`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunWindow {
    /// The definition's `target.system`.
    pub system: String,
    /// The definition's `target.environment`.
    pub environment: Option<String>,
    /// The definition's `target.namespace` (`service.namespace`).
    pub namespace: Option<String>,
    /// The run's start and end; each moved outwards by
    /// [`VERSION_WINDOW_SKEW`] when the telemetry named no version
    /// between them.
    pub started_at_ns: i64,
    pub ended_at_ns: i64,
}

/// How far the window a resolver is asked about reaches beyond the run on
/// either side when the run's own window is silent: the tolerance for the
/// runner's clock and the target's disagreeing about when a request
/// happened.
pub const VERSION_WINDOW_SKEW: Duration = Duration::from_secs(2);

/// How a run waits for its target's telemetry to arrive before it reads
/// the version from it: the question is put again every `pause` until two
/// answers in a row count the same requests, or `deadline` has passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionSettle {
    pub pause: Duration,
    pub deadline: Duration,
}

impl VersionSettle {
    /// Ask once and take the answer.
    pub const ONCE: Self = Self {
        pause: Duration::ZERO,
        deadline: Duration::ZERO,
    };
}

impl Default for VersionSettle {
    /// A second between questions, five seconds in all: an exporter
    /// batches its spans, so the last of a run's can arrive after it.
    fn default() -> Self {
        Self {
            pause: Duration::from_secs(1),
            deadline: Duration::from_secs(5),
        }
    }
}

/// Finds the version of the target that served a run, from the target's
/// own telemetry. Asked once, when the run ends, and only when the
/// definition declares a target without a version.
pub trait TargetVersionResolver: Send + Sync {
    /// Every `service.version` the target reported inside `window`, in
    /// the window's environment and namespace, with the requests each
    /// served; empty when its telemetry says nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if the telemetry could not be read.
    fn resolve(&self, window: &RunWindow) -> Result<Vec<VersionShare>, String>;

    /// How long the run waits for the telemetry to settle.
    fn settle(&self) -> VersionSettle {
        VersionSettle::default()
    }
}

/// Ask `resolver` about `window` until two answers in a row count the
/// same requests or the resolver's deadline has passed, and return the
/// last answer.
///
/// # Errors
///
/// Returns the resolver's error.
pub fn settled_versions(
    resolver: &dyn TargetVersionResolver,
    window: &RunWindow,
) -> Result<Vec<VersionShare>, String> {
    settled_versions_unless(resolver, window, None)
}

/// [`settled_versions`] for a run that can be told to stop: once
/// `cancelled` is set the asking ends, inside a pause too, and the last
/// answer stands.
///
/// # Errors
///
/// Returns the resolver's error.
pub fn settled_versions_unless(
    resolver: &dyn TargetVersionResolver,
    window: &RunWindow,
    cancelled: Option<&CancellationToken>,
) -> Result<Vec<VersionShare>, String> {
    let requests = |seen: &[VersionShare]| -> u64 { seen.iter().map(|share| share.requests).sum() };
    let settle = resolver.settle();
    let asked_at = std::time::Instant::now();
    let mut last = resolver.resolve(window)?;
    while !settle.pause.is_zero() && asked_at.elapsed() + settle.pause <= settle.deadline {
        if !activity::wait_pause(Some(settle.pause.as_secs_f64()), cancelled) {
            break;
        }
        let next = resolver.resolve(window)?;
        let settled = requests(&next) == requests(&last);
        last = next;
        if settled {
            break;
        }
    }
    Ok(last)
}

/// Configuration for an experiment run.
///
/// Dry-run is handled before calling the runner.
pub struct RunConfig {
    /// Baseline-only measurement is enforced by the runner before any actions.
    pub baseline_mode: BaselineMode,
    /// When to execute rollbacks (defaults to `RollbackStrategy::OnDeviation`).
    pub rollback_strategy: RollbackStrategy,
    /// Optional cancellation token. When cancelled, the runner stops before
    /// dispatching waiting foreground/background activities, interrupts pauses,
    /// runs rollbacks for any fault
    /// already injected, and ends the run with `ExperimentStatus::Interrupted`
    /// — a cancelled run is never reported `Completed`.
    pub cancellation_token: Option<CancellationToken>,
    /// Optional parent OpenTelemetry context. When provided, the root
    /// `resilience.experiment` span is created as a child of this context,
    /// enabling cross-service trace linking (e.g. from an MCP tool span).
    pub parent_context: Option<opentelemetry::Context>,
    /// Optional load test executor for the declared `load`. When `None`,
    /// the runner uses the adapter of the tool the load names
    /// ([`load_executor_for`]); tests give a stand-in here. The runner
    /// starts the load in the background during method execution.
    pub load_executor: Option<std::sync::Arc<dyn LoadExecutor>>,
    /// Optional source of the target's observed version. Without one a
    /// run whose definition declares no `target.version` records none.
    pub version_resolver: Option<std::sync::Arc<dyn TargetVersionResolver>>,
    /// The SLOs the objectives of the run may name. A run whose objective
    /// names an SLO that is not here does not start; the journal of one
    /// that does says what it did to each SLO named.
    pub slos: Vec<crate::slo::SloDefinition>,
    /// The tool policy of the run. The load starts only with a load tool it
    /// clears.
    pub tool_policy: std::sync::Arc<crate::tool_policy::ToolPolicy>,
    /// The id the run and its journal get. `None` makes a new one. The
    /// daemon gives the id it stored with the run before the first step.
    pub experiment_id: Option<String>,
    /// The environment the run was asked for in. The run is filed under it
    /// when its definition names none.
    pub asked_environment: Option<String>,
}

impl RunConfig {
    /// The environment a run of `experiment` is filed under: the one its
    /// target names, else the one it was asked for in.
    pub(crate) fn environment_of<'a>(&'a self, experiment: &'a Experiment) -> Option<&'a str> {
        let target = experiment.target.as_ref();
        target
            .and_then(|target| target.environment.as_deref())
            .or(self.asked_environment.as_deref())
    }

    /// The id of a run of this configuration.
    pub(crate) fn id_of_the_run(&self) -> String {
        self.experiment_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    }

    /// The configuration of a run judged by `tool_policy`, with the other
    /// settings at their defaults. A caller gives the policy its executor
    /// judges the steps with, so the load block is judged by the same one.
    #[must_use]
    pub fn new(tool_policy: std::sync::Arc<crate::tool_policy::ToolPolicy>) -> Self {
        Self {
            baseline_mode: BaselineMode::Full,
            rollback_strategy: RollbackStrategy::OnDeviation,
            cancellation_token: None,
            parent_context: None,
            load_executor: None,
            version_resolver: None,
            slos: Vec::new(),
            tool_policy,
            experiment_id: None,
            asked_environment: None,
        }
    }

    /// [`RunConfig::new`] with the policy of no policy file
    /// ([`crate::tool_policy::ToolPolicy::without_file`]): for a run that
    /// has no tool policy of its own, such as a test with stand-ins.
    #[must_use]
    pub fn without_policy_file() -> Self {
        Self::new(std::sync::Arc::new(
            crate::tool_policy::ToolPolicy::without_file(),
        ))
    }
}

#[cfg(test)]
mod tests;
