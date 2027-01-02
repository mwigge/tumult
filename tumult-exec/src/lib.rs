//! Tumult Exec — the provider-dispatch activity executor shared by the
//! tumult CLI and `tumultd`.
//!
//! [`ProviderExecutor`] implements [`tumult_core::runner::ActivityExecutor`]
//! by dispatching each activity to its declared provider: external processes
//! (`process`), script plugins bundled in the binary or allowed by the
//! admin (`script`), and
//! in-process Rust plugins (`native`). The native composition root built by
//! [`native_registry`] registers every native provider crate, so both the CLI
//! and the daemon execute experiments with the identical plugin set.
//!
//! The executor can not be built without a [`ToolPolicy`]: it judges every
//! step with it when the step starts, and refuses a step the policy does
//! not clear.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use tokio_util::sync::CancellationToken;
use tumult_core::controls::ControlIdentity;
use tumult_core::runner::{ActivityExecutor, ActivityOutcome, NotEnded, RunTraces};
use tumult_core::tool_policy::{
    PackageRecord, Place, PlanRefusal, PluginRecord, ToolPolicy, ToolPolicyRecord, Verdict,
};
use tumult_core::types::{Activity, Experiment, Provider};
use tumult_plugin::discovery::{DiscoveredPlugin, DiscoveryReport};

pub mod check;
mod copies;
mod digests;
mod docker_socket;
mod environment;
mod hold;
#[cfg(target_os = "linux")]
mod init;
pub mod install;
mod k6_imports;
mod kept;
pub mod layer;
mod left_behind;
mod load_folder;
mod native;
pub mod plan_text;
pub mod policy;
mod process;
#[cfg(target_os = "linux")]
mod reach;
mod remote_programs;
mod script;
mod tools;

use native::execute_native;
use process::execute_process;
use script::execute_script_provider;

pub use digests::of_this_build;
pub use hold::{HoldExecutor, MAX_HOLD, PLUGIN as HOLD_PLUGIN};
pub use native::registry as native_registry;

// ── Provider-based executor ───────────────────────────────────

/// Executes activities by dispatching to the appropriate provider.
///
/// Supports Process, Script, and Native (Rust) providers. Script plugins
/// are those the tool policy lets a step run, read once per executor; each
/// runs from the private copy of the run via
/// `tumult_plugin::executor::execute_script_on`; native plugins dispatch
/// through the `tumult_plugin::native::NativeExecutorRegistry` composition
/// root in the native executor, via async execution on the Tokio runtime.
///
/// `injected_env` carries the experiment's resolved `configuration:` and
/// `secrets:` values as pre-built `TUMULT_CONFIG_*` / `TUMULT_SECRET_*`
/// pairs (see [`tumult_core::engine::build_config_env`]). They reach
/// `process` activities as environment variables and `script` activities as
/// extra arguments (which the script executor exports as the same env
/// vars). Entries declared on the activity itself always win over injected
/// ones; `native` providers receive no injection.
///
/// `policy` judges each step when it starts; a step it refuses does not
/// start. An executor serves one run: the private copy of its plugins is
/// removed when it is dropped.
pub struct ProviderExecutor {
    injected_env: HashMap<String, String>,
    policy: Arc<ToolPolicy>,
    today: Today,
    /// The script plugins the policy lets a step run, read once.
    plugins: OnceLock<DiscoveryReport>,
    /// The private copy of the plugins the run uses.
    copies: copies::RunCopies,
    /// The folders of k6 scripts the run uses, and their private copies.
    load_folders: load_folder::LoadFolders,
    /// The folder of the run and the small environment of its steps.
    environment: environment::RunEnvironment,
    /// When this executor was made, before the first step of its run.
    since: Option<u64>,
    /// The programs of the `process` steps that did not end.
    stuck: process::StuckSteps,
    /// The packages the first call of `tools_of` named: what an approval
    /// of the run binds.
    bound_packages: OnceLock<BTreeSet<String>>,
    /// The packages this executor installed.
    installed: std::sync::Mutex<Vec<PackageRecord>>,
}

/// When the texts of this process name no folder of the host, the record
/// of a run names an admin plugin by its name and digest: the log of the
/// service keeps its folder.
fn log_admin_folder(plugin: &tumult_plugin::discovery::DiscoveredPlugin) {
    let tumult_plugin::discovery::PluginOrigin::Admin { folder } = &plugin.origin else {
        return;
    };
    if tumult_plugin::discovery::host_paths_shown() {
        return;
    }
    tracing::info!(
        name: "plugin.admin_folder.used",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        plugin = %plugin.manifest.name,
        tree_sha256 = %plugin.digest,
        folder = %folder.display(),
        "a run uses a plugin of an admin folder"
    );
}

/// The day an executor judges the expiry of an `allow_steps` entry on.
pub type Today = Arc<dyn Fn() -> chrono::NaiveDate + Send + Sync>;

impl ProviderExecutor {
    /// An executor that judges each step with `policy` on the day of the
    /// system clock, and injects the given `TUMULT_CONFIG_*` /
    /// `TUMULT_SECRET_*` pairs into process and script provider
    /// subprocesses.
    #[must_use]
    pub fn new(policy: Arc<ToolPolicy>, injected_env: HashMap<String, String>) -> Self {
        Self::with_clock(
            policy,
            injected_env,
            Arc::new(|| chrono::Utc::now().date_naive()),
        )
    }

    /// As [`ProviderExecutor::new`], judging on the day `today` gives each
    /// time the policy judges the plan or a step.
    #[must_use]
    pub fn with_clock(
        policy: Arc<ToolPolicy>,
        injected_env: HashMap<String, String>,
        today: Today,
    ) -> Self {
        let reader = reader_of(&policy);
        Self {
            environment: environment::RunEnvironment::new(
                policy.step_env(),
                Some(policy.step_path()).filter(|folders| !folders.is_empty()),
            ),
            injected_env,
            policy,
            today,
            plugins: OnceLock::new(),
            copies: copies::RunCopies::default(),
            since: left_behind::now(),
            stuck: process::StuckSteps::new(reader),
            load_folders: load_folder::LoadFolders::default(),
            bound_packages: OnceLock::new(),
            installed: std::sync::Mutex::default(),
        }
    }

    /// Who reads what this executor says of the processes of its run.
    fn reader(&self) -> left_behind::Reader {
        reader_of(&self.policy)
    }

    /// The script plugins the policy lets a step run, read the first time
    /// a plan or a step needs them.
    fn plugins(&self) -> &DiscoveryReport {
        self.plugins
            .get_or_init(|| policy::plugins_of(&self.policy))
    }

    /// The verdict of the tool policy on every step of `experiment`: a line
    /// for each step that runs under an entry of the admin.
    fn judged(&self, experiment: &Experiment) -> Result<Vec<String>, PlanRefusal> {
        check::clear_plan_with(experiment, &self.policy, self.plugins(), (self.today)()).map_err(
            |error| match error {
                check::CheckError::Refused { refusal, .. } => refusal,
                other => PlanRefusal::NotTaken(other.to_string()),
            },
        )
    }

    /// The refusal of a plan whose programs are not there under `policy`,
    /// which is not refused when the run installs them, or with a step that
    /// needs the Docker socket where the steps have none.
    fn lacks_programs(&self, experiment: &Experiment, policy: &ToolPolicy) -> Option<PlanRefusal> {
        let path = self.environment.path_of_programs();
        docker_socket::refusal(experiment, self.plugins(), policy, &path).or_else(|| {
            let lacks = install::lacks_of(experiment, self.plugins(), &path);
            install::refusal(experiment, &lacks, policy, &path).map(PlanRefusal::NotTaken)
        })
    }

    fn kept_packages(&self) -> std::sync::MutexGuard<'_, Vec<PackageRecord>> {
        self.installed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The tool policy this executor judges each step with.
    #[must_use]
    pub fn policy(&self) -> &ToolPolicy {
        &self.policy
    }

    /// Merge the injected env into a process activity's declared environment;
    /// declared entries win.
    fn merged_process_env(&self, env: &HashMap<String, String>) -> HashMap<String, String> {
        let mut merged = self.injected_env.clone();
        merged.extend(env.iter().map(|(k, v)| (k.clone(), v.clone())));
        merged
    }

    /// The arguments a `script` step gets, as text: its own and the injected
    /// ones. The script executor exports each as a `TUMULT_*` env var.
    #[must_use]
    pub fn script_arguments(
        &self,
        arguments: &HashMap<String, serde_json::Value>,
    ) -> HashMap<String, String> {
        script_arguments(&self.injected_env, arguments)
    }
}

/// The arguments of a script activity, with the injected env as `config_*`
/// / `secret_*` argument keys; declared arguments win.
fn merged_script_arguments(
    injected_env: &HashMap<String, String>,
    arguments: &HashMap<String, serde_json::Value>,
) -> HashMap<String, serde_json::Value> {
    let mut merged: HashMap<String, serde_json::Value> = injected_env
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix("TUMULT_")
                .map(|rest| (rest.to_lowercase(), serde_json::Value::String(v.clone())))
        })
        .collect();
    merged.extend(arguments.iter().map(|(k, v)| (k.clone(), v.clone())));
    merged
}

/// The arguments a `script` step gets from an executor that injects
/// `injected_env`, as text. A check before the run reads the names from
/// here, so it sees the names the step gets.
fn script_arguments(
    injected_env: &HashMap<String, String>,
    arguments: &HashMap<String, serde_json::Value>,
) -> HashMap<String, String> {
    merged_script_arguments(injected_env, arguments)
        .iter()
        .map(|(name, value)| (name.clone(), argument_text(value)))
        .collect()
}

/// Debug prints only the injected variable NAMES (sorted), never values —
/// the map carries resolved secrets.
impl std::fmt::Debug for ProviderExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut names: Vec<&str> = self.injected_env.keys().map(String::as_str).collect();
        names.sort_unstable();
        f.debug_struct("ProviderExecutor")
            .field("injected_env_names", &names)
            .field("tool_policy_digest", &self.policy.digest())
            .field("today", &(self.today)())
            .finish_non_exhaustive()
    }
}

/// An argument value of a script step as text: strings pass through
/// unquoted; numbers, booleans, and composite values use their JSON
/// representation.
fn argument_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Completes when `stop` fires. Without a token it never completes.
async fn fired(stop: Option<&CancellationToken>) {
    match stop {
        Some(stop) => stop.cancelled().await,
        None => std::future::pending().await,
    }
}

/// The timeout of a `process` or a `script` step. A number of seconds that
/// no duration can hold (negative, not a number, infinite or too large) is
/// an error, not a panic: validation refuses it, but a caller of the
/// executor may not validate.
fn timeout_of(timeout_s: Option<&f64>) -> Result<Option<std::time::Duration>, String> {
    timeout_s
        .map(|seconds| std::time::Duration::try_from_secs_f64(*seconds))
        .transpose()
        .map_err(|error| format!("invalid timeout: {error}"))
}

impl ProviderExecutor {
    /// Run `activity` with its provider. A `stop` that fires ends a
    /// `process` or a `script` step and kills its process group, and ends a
    /// step of `tumult-http` or `tumult-hold`. Another `native` step runs
    /// in this process and cannot be ended from outside: it runs to its
    /// end.
    fn dispatch(&self, activity: &Activity, stop: Option<&CancellationToken>) -> ActivityOutcome {
        self.dispatch_with(activity, stop, None)
    }

    /// [`Self::dispatch`], with `identity`, the event Tumult gives a
    /// control, added to the step after the judge.
    fn dispatch_with(
        &self,
        activity: &Activity,
        stop: Option<&CancellationToken>,
        identity: Option<&ControlIdentity>,
    ) -> ActivityOutcome {
        let plugins = self.plugins();
        // A script plugin that may not run fails below, with the plugins
        // there are: it starts nothing either way.
        let unknown_script = matches!(
            &activity.provider,
            Provider::Script { plugin, .. } if plugins.find(plugin).is_none()
        );
        let verdict = if unknown_script {
            Verdict::Cleared { admin: None }
        } else {
            policy::judge_on(&self.policy, plugins, &activity.provider, (self.today)())
        };
        match verdict {
            Verdict::Refused { rule } => return refused(&activity.name, &rule),
            // The run warned of the entry once, before its first step.
            Verdict::Cleared { admin: Some(entry) } => tracing::debug!(
                name: "tool_policy.admin_entry",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { activity = %activity.name, entry = %entry },
                "a step runs under an entry of the admin"
            ),
            Verdict::Cleared { admin: None } => {}
        }
        let given = identity.map(|identity| identity.given_to(activity));
        match &given.as_ref().unwrap_or(activity).provider {
            Provider::Process {
                path,
                arguments,
                env,
                timeout_s,
            } => {
                let base = match self.environment.get() {
                    Ok(base) => base,
                    Err(reason) => return not_started(&reason),
                };
                // The declared env, with the identity, wins over the
                // injected env.
                let env = self.merged_process_env(env);
                execute_process(
                    path,
                    arguments,
                    &env,
                    base,
                    timeout_s.as_ref(),
                    stop,
                    &self.stuck,
                )
            }
            Provider::Script {
                plugin,
                function,
                arguments,
                timeout_s,
            } => {
                let base = match self.environment.get() {
                    Ok(base) => base,
                    Err(reason) => return not_started(&reason),
                };
                // The script gets each host as the judge read it.
                let facts = policy::Facts { plugins };
                let plain = policy::in_plain_form(
                    &tumult_core::tool_policy::StepFacts::targets(&facts, plugin, function),
                    arguments,
                );
                execute_script_provider(
                    &script::OfTheRun {
                        copies: &self.copies,
                        base,
                        policy: &self.policy,
                        load_folders: &self.load_folders,
                        programs: &self.environment.path_of_programs(),
                        stuck: &self.stuck,
                    },
                    plugins,
                    plugin,
                    function,
                    &self.script_arguments(&plain),
                    timeout_s.as_ref(),
                    stop,
                )
            }
            Provider::Native {
                plugin,
                function,
                arguments,
            } => {
                let sent = policy::native_in_plain_form(
                    &policy::Facts { plugins },
                    plugin,
                    function,
                    arguments,
                );
                execute_native(plugin, function, &sent, &self.policy, stop, &self.copies)
            }
        }
    }
}

/// The outcome of a step that did not start, for `reason`.
fn not_started(reason: &str) -> ActivityOutcome {
    ActivityOutcome {
        success: false,
        output: None,
        error: Some(reason.to_string()),
        duration_ms: 0,
    }
}

/// What the caller of a service learns when the tool policy file of the
/// service was not taken; the cause follows it. The path and the full
/// reason go to the log only.
pub const POLICY_NOT_TAKEN: &str = "the tool policy of this server could not be taken";

/// The tool policy a run is judged by, as its caller took it: the policy,
/// or the reason its file was not taken.
pub type TakenPolicy = Result<Arc<ToolPolicy>, String>;

/// The tool policy that `reader` finds, for a service. When a file can not
/// be taken, every run under it is refused: the log of the service says
/// which file and why, and the caller gets [`POLICY_NOT_TAKEN`] with the
/// rule the file breaks and its line
/// ([`tumult_core::tool_policy::PolicyError::for_a_caller`]).
///
/// # Errors
///
/// [`POLICY_NOT_TAKEN`] and the cause, when the file can not be taken.
pub fn take_policy(reader: &tumult_core::tool_policy::Reader) -> TakenPolicy {
    load_policy(reader).map(Arc::new).map_err(|error| {
        tracing::error!(
            name: "tool_policy.not_taken",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { error.message = %error.for_the_log(), file.path = %error.path().display() },
            "the tool policy file was not taken; the run is refused"
        );
        format!(
            "{POLICY_NOT_TAKEN}: {}. The log of the server says more",
            error.for_a_caller()
        )
    })
}

/// The tool policy that `reader` finds, as [`ToolPolicy::load`] reads it,
/// unless an entry of `service_functions` names a bundled plugin, script or
/// native, and a function it does not have.
///
/// # Errors
///
/// The [`tumult_core::tool_policy::PolicyError`] of the file.
pub fn load_policy(
    reader: &tumult_core::tool_policy::Reader,
) -> Result<ToolPolicy, tumult_core::tool_policy::PolicyError> {
    ToolPolicy::load(reader)?.refuse_unknown_functions(bundled_functions)
}

/// The tool policy of the first file of `candidates` that is there, for
/// `seat`, as [`load_policy`] takes it: for a command that names the file.
///
/// # Errors
///
/// The [`tumult_core::tool_policy::PolicyError`] of the file.
pub fn load_policy_from(
    candidates: &[std::path::PathBuf],
    seat: tumult_core::tool_policy::Seat,
) -> Result<ToolPolicy, tumult_core::tool_policy::PolicyError> {
    ToolPolicy::load_first_on(candidates, seat)?.refuse_unknown_functions(bundled_functions)
}

/// The functions of the bundled plugin `plugin`, script or native; `None`
/// for a plugin that is not bundled.
fn bundled_functions(plugin: &str) -> Option<Vec<String>> {
    if let Some(native) = native_registry().get(plugin) {
        return Some(native.functions().iter().map(ToString::to_string).collect());
    }
    let bundled = tumult_plugin::discovery::bundled();
    let manifest = &bundled.find(plugin)?.manifest;
    let actions = manifest.actions.iter().map(|action| action.name.clone());
    let probes = manifest.probes.iter().map(|probe| probe.name.clone());
    Some(actions.chain(probes).collect())
}

/// Warn, at the start of a service, of each entry of `service_functions`
/// of `policy` that names a function no plugin of the policy holds: a
/// plugin of an admin folder that is missing, refused, or lacks it.
pub fn warn_of_unknown_functions(policy: &ToolPolicy) {
    let plugins = policy::plugins_of(policy);
    for entry in &policy.file().service_functions {
        let named = entry
            .split_once(':')
            .map_or(entry.as_str(), |(named, _)| named);
        let Some((plugin, function)) = named.split_once('/') else {
            continue;
        };
        let script = plugins
            .find(plugin)
            .is_some_and(|found| found.manifest.function(function).is_some());
        let native = native_registry()
            .get(plugin)
            .is_some_and(|native| native.functions().contains(&function));
        if script || native {
            continue;
        }
        tracing::warn!(
            name: "tool_policy.function_unknown",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { config.key = "service_functions", config.value = %entry },
            "an entry of service_functions names a function no plugin of the policy holds"
        );
    }
}

/// Let the listings of this process (the catalog, the recommendations,
/// `tumult discover` and the discover tool of MCP) show the plugins a run
/// may use: the bundled ones and those of the admin folders of the tool
/// policy that `reader` finds, read again each time they list. When the
/// file can not be taken, a listing holds the bundled plugins only, and
/// the log says why.
pub fn list_plugins_under(reader: tumult_core::tool_policy::Reader) {
    tumult_plugin::discovery::set_listing_source(move || match load_policy(&reader) {
        Ok(policy) => policy.admin_plugin_folders(),
        Err(error) => {
            tracing::warn!(
                name: "tool_policy.not_taken",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { error.message = %error.for_the_log(), file.path = %error.path().display() },
                "the tool policy file was not taken; the listings show the bundled plugins only"
            );
            Vec::new()
        }
    });
}

/// The executor of one run under `policy`, with `injected_env`. When the
/// policy was not taken, the executor refuses the plan and each step, and
/// starts nothing.
#[must_use]
// The map moves into the executor as it is, as in `ProviderExecutor::new`.
#[allow(clippy::implicit_hasher)]
pub fn executor_under(
    policy: &TakenPolicy,
    injected_env: HashMap<String, String>,
) -> Arc<dyn ActivityExecutor> {
    match policy {
        Ok(policy) => Arc::new(ProviderExecutor::new(policy.clone(), injected_env)),
        Err(reason) => Arc::new(PolicyNotTaken {
            reason: reason.clone(),
        }),
    }
}

/// The executor of a service for one run: the providers under the tool
/// policy that `reader` finds, with `injected_env`. When a policy file is
/// there but can not be taken, the executor refuses the run and starts
/// nothing.
#[must_use]
#[allow(clippy::implicit_hasher)]
pub fn for_service(
    reader: &tumult_core::tool_policy::Reader,
    injected_env: HashMap<String, String>,
) -> Arc<dyn ActivityExecutor> {
    executor_under(&take_policy(reader), injected_env)
}

/// The executor of a run whose tool policy file was not taken. It refuses
/// the plan, and each step, with the reason.
struct PolicyNotTaken {
    reason: String,
}

impl ActivityExecutor for PolicyNotTaken {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        ActivityOutcome {
            success: false,
            output: None,
            error: Some(format!(
                "step '{}' is refused: {}",
                activity.name, self.reason
            )),
            duration_ms: 0,
        }
    }

    fn clear_plan(
        &self,
        _experiment: &Experiment,
    ) -> Result<Option<ToolPolicyRecord>, PlanRefusal> {
        Err(PlanRefusal::NotTaken(self.reason.clone()))
    }

    fn refusals_of(&self, _experiment: &Experiment) -> Vec<PlanRefusal> {
        vec![PlanRefusal::NotTaken(self.reason.clone())]
    }

    fn tools_of(&self, _experiment: &Experiment) -> Result<BTreeMap<String, String>, PlanRefusal> {
        Err(PlanRefusal::NotTaken(self.reason.clone()))
    }

    /// By the traces alone, whatever the policy says now.
    fn end_left_behind(&self, traces: &RunTraces) -> Result<(), NotEnded> {
        left_behind::end(traces, left_behind::Reader::Caller)
    }

    fn count_claims(&self, traces: &RunTraces) -> usize {
        kept::count_claims(&traces.folder)
    }

    fn forget(&self, traces: &RunTraces) {
        forget(traces);
    }
}

/// Who reads what an executor under `policy` says of the processes of a run.
fn reader_of(policy: &ToolPolicy) -> left_behind::Reader {
    match policy.seat() {
        tumult_core::tool_policy::Seat::Cli => left_behind::Reader::User,
        tumult_core::tool_policy::Seat::Service => left_behind::Reader::Caller,
    }
}

/// Remove the folders that the run with `traces` left on this host.
fn forget(traces: &RunTraces) {
    kept::forget(&traces.folder);
    if let Some(home) = &traces.home {
        kept::forget(home);
    }
}

/// Warn a service that starts of what no look at a run can see on this host.
pub fn warn_of_hidden_processes() {
    left_behind::warn_of_hidden_processes();
}

/// The outcome of a step that the tool policy refuses. It names the step
/// and the rule, never a value of the step.
fn refused(activity: &str, rule: &tumult_core::tool_policy::Rule) -> ActivityOutcome {
    ActivityOutcome {
        success: false,
        output: None,
        error: Some(rule.words().of(&format!("step '{activity}'"))),
        duration_ms: 0,
    }
}

impl ActivityExecutor for ProviderExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.dispatch(activity, None)
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        self.dispatch(activity, Some(stop))
    }

    fn layer_of(&self, step: &Activity) -> Option<tumult_core::types::Layer> {
        layer::layer_of(step, self.plugins())
    }

    /// The step of the control is judged as declared; a `process` step then
    /// gets the event in its environment.
    fn execute_control(&self, activity: &Activity, identity: &ControlIdentity) -> ActivityOutcome {
        self.dispatch_with(activity, None, Some(identity))
    }

    fn tool_policy(&self) -> Arc<ToolPolicy> {
        self.policy.clone()
    }

    /// The private folder of the run, which holds the claims of its
    /// sessions and of its load, and the folder of the `HOME` of its steps.
    /// Both are made now, so what is stored holds for every step.
    fn traces(&self) -> Result<Option<RunTraces>, String> {
        let folder = self
            .copies
            .traced_folder()
            .map_err(|error| folder_not_made(&error))?;
        let home = self.environment.folder()?;
        Ok(Some(RunTraces {
            open_claims: self.copies.open_claims(),
            ..left_behind::traces_of(&folder, Some(home), self.since)
        }))
    }

    /// What the steps of this run left. A run that made no folder started no
    /// program.
    fn end_own(&self) -> Result<(), NotEnded> {
        let home = self.environment.made();
        let Some(folder) = self.copies.folder().or_else(|| home.clone()) else {
            return Ok(());
        };
        let traces = left_behind::traces_of(&folder, home, self.since);
        let said = left_behind::end_own(&traces, self.reader(), &self.stuck.pids());
        self.copies.looked(said.is_ok());
        said
    }

    fn load_claims(&self) -> Result<Option<std::path::PathBuf>, String> {
        self.copies
            .load_claims()
            .map_err(|error| folder_not_made(&error))
    }

    /// By the traces alone, whatever the policy says now.
    fn end_left_behind(&self, traces: &RunTraces) -> Result<(), NotEnded> {
        left_behind::end(traces, self.reader())
    }

    fn count_claims(&self, traces: &RunTraces) -> usize {
        kept::count_claims(&traces.folder)
    }

    fn forget(&self, traces: &RunTraces) {
        if self.copies.folder().as_ref() == Some(&traces.folder) {
            // Its own folder goes with it.
            self.copies.looked(true);
            return;
        }
        forget(traces);
    }

    /// The places of this process, and the bundled k6 scripts in the
    /// private copy of the load plugin for this run.
    fn load_places(&self) -> tumult_core::tool_policy::LoadPlaces {
        let mut places = tumult_core::tool_policy::LoadPlaces::of_this_process();
        if let Some(root) = script::bundled_load_root(self.plugins(), &self.copies) {
            places.bundled.push(root);
        }
        places.copied = self.load_folders.copies();
        places
    }

    /// The verdict on each step, the programs the script steps lack and a
    /// k6 script no run may start: what [`Self::clear_plan`] and the start
    /// of the load refuse, found with no private copy made.
    ///
    /// A plan that is checked for no environment yet is not refused for a
    /// package that a run in an environment of `install_in` installs: the
    /// request of a run names its environment, and is judged again.
    fn refusals_of(&self, experiment: &Experiment) -> Vec<PlanRefusal> {
        let policy = ToolPolicy::clone(&self.policy).in_a_listed_environment();
        let load_script = || {
            let there = tools::load_script_is_there(experiment, &self.policy, self.plugins());
            let rule = tumult_core::tool_policy::LOAD_SCRIPT_RULE;
            (!there).then(|| PlanRefusal::NotTaken(rule.into()))
        };
        self.judged(experiment)
            .err()
            .into_iter()
            .chain(self.lacks_programs(experiment, &policy))
            .chain(self.tools_of(experiment).err())
            .chain(load_script())
            .collect()
    }

    fn admin_steps_of(&self, experiment: &Experiment) -> Vec<tumult_core::tool_policy::AdminStep> {
        check::admin_steps_with(experiment, &self.policy, self.plugins(), (self.today)())
            .unwrap_or_default()
    }

    fn tools_of(&self, experiment: &Experiment) -> Result<BTreeMap<String, String>, PlanRefusal> {
        let path = self.environment.path_of_programs();
        let mut tools = tools::tools_of(
            experiment,
            &self.policy,
            self.plugins(),
            &self.load_folders,
            &path,
            (self.today)(),
        )
        .map_err(PlanRefusal::NotTaken)?;
        // A setting that does not help is a refusal of the plan, not here.
        let lacks = install::lacks_of(experiment, self.plugins(), &path);
        let packages =
            install::named(install::planned(experiment, &lacks, &self.policy).unwrap_or_default());
        self.bound_packages
            .get_or_init(|| packages.iter().map(|(name, _)| name.clone()).collect());
        tools.extend(packages);
        Ok(tools)
    }

    fn in_environment(&self, environment: &str) -> Option<Arc<dyn ActivityExecutor>> {
        use tumult_core::environment::{env_class, of_this_process, EnvClass};
        // A Tumult that itself runs in production installs nothing, whatever
        // environment a run names.
        let production =
            of_this_process().is_some_and(|own| env_class(&own) == EnvClass::Production);
        let policy =
            ToolPolicy::clone(&self.policy).in_environment((!production).then_some(environment));
        Some(Arc::new(Self::with_clock(
            Arc::new(policy),
            self.injected_env.clone(),
            self.today.clone(),
        )))
    }

    /// A look at the hosts of the `run_tool` steps, then the packages the
    /// plan lacks, when the operator lets a run install in its environment.
    fn prepare(
        &self,
        experiment: &Experiment,
        stop: Option<&CancellationToken>,
    ) -> Result<(), PlanRefusal> {
        // First, as a host that lacks a program refuses the run: nothing is
        // installed for a run that does not start.
        remote_programs::check(experiment, stop).map_err(PlanRefusal::NotTaken)?;
        install::for_the_run(
            experiment,
            self.plugins(),
            &self.policy,
            || self.environment.path_of_programs(),
            self.bound_packages.get(),
            stop,
            |packages| self.kept_packages().extend(packages),
        )
        .map_err(PlanRefusal::NotTaken)
    }

    fn installed(&self) -> Vec<PackageRecord> {
        self.kept_packages().clone()
    }

    /// The verdict on the plan, then the private copy of each script
    /// plugin it uses, written before the first step from the bytes that
    /// were checked. The record names the policy file and each plugin.
    fn clear_plan(&self, experiment: &Experiment) -> Result<Option<ToolPolicyRecord>, PlanRefusal> {
        let plugins = self.plugins();
        let admin_steps = self.judged(experiment)?;
        let used = plugins_used(experiment, plugins);
        for plugin in &used {
            if let Err(reason) = self.copies.root_of(plugin) {
                tracing::error!(
                    name: "tool_policy.private_copy",
                    target: tumult_core::tool_policy::SERVICE_ONLY,
                    { reason = %reason },
                    "the private copy of a plugin of the run could not be made"
                );
                return Err(PlanRefusal::NotTaken(PRIVATE_COPY_FAILED.into()));
            }
        }
        if let Some(refusal) = self.lacks_programs(experiment, &self.policy) {
            return Err(refusal);
        }
        for (_, script) in tools::load_scripts_of(experiment) {
            self.load_folders
                .copy_for(&self.policy, &self.copies, &script)
                .map_err(PlanRefusal::NotTaken)?;
        }
        for step in &admin_steps {
            tracing::warn!(
                name: "tool_policy.admin_entry",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { step = %step },
                "a step runs under an entry of the admin, not as a tool Tumult provides"
            );
        }
        for plugin in &used {
            log_admin_folder(plugin);
        }
        let plugins: Vec<PluginRecord> = used
            .iter()
            .map(|plugin| PluginRecord {
                name: plugin.manifest.name.clone(),
                origin: plugin.origin.to_string(),
                tree_sha256: plugin.digest.clone(),
            })
            .collect();
        let step_env = tumult_core::spawn::environment::passed_names(self.policy.step_env());
        if self.policy.digest().is_none() && plugins.is_empty() && step_env.is_empty() {
            return Ok(None);
        }
        Ok(Some(ToolPolicyRecord {
            digest: self.policy.digest().unwrap_or_default().to_string(),
            admin_steps,
            plugins,
            step_env,
            ..ToolPolicyRecord::default()
        }))
    }
}

/// [`environment::FOLDER_NOT_MADE`], with `error` in the log of the service.
fn folder_not_made(error: &std::io::Error) -> String {
    tracing::error!(
        name: "run.folder_not_made",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        { error.message = %error },
        "the private folder of a run could not be made"
    );
    environment::FOLDER_NOT_MADE.to_string()
}

/// What a run is told when the private copy of its plugins can not be
/// made. The reason goes to the log of the service.
pub const PRIVATE_COPY_FAILED: &str =
    "the private copy of the plugins of the run could not be made; the log says why";

/// Each script plugin of `plugins` that a step of `experiment` names, once,
/// in the order of the plan.
fn plugins_used<'a>(
    experiment: &Experiment,
    plugins: &'a DiscoveryReport,
) -> Vec<&'a DiscoveredPlugin> {
    let mut used: Vec<&DiscoveredPlugin> = Vec::new();
    for (_, provider) in Place::providers_of(experiment) {
        let Provider::Script { plugin, .. } = provider else {
            continue;
        };
        let Some(found) = plugins.find(plugin) else {
            continue;
        };
        if !used
            .iter()
            .any(|kept| kept.manifest.name == found.manifest.name)
        {
            used.push(found);
        }
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_whose_policy_file_others_may_write_refuses_the_run_and_each_step() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        let mark = dir.path().join("mark");
        // A step that writes the mark, and an entry that would allow it.
        let step = Activity {
            name: "touch-step".into(),
            provider: Provider::Process {
                path: "touch".into(),
                arguments: vec![mark.display().to_string()],
                env: HashMap::new(),
                timeout_s: Some(5.0),
            },
            ..Activity::default()
        };
        let file = tumult_core::tool_policy::PolicyFile {
            allow_steps: vec![
                tumult_core::tool_policy::AllowedStep::exactly(&step.provider).unwrap(),
            ],
            ..Default::default()
        };
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path.clone()),
        };

        let executor = for_service(&reader, HashMap::new());

        let plan = Experiment {
            title: "one allowed step".into(),
            method: vec![step.clone()],
            ..Experiment::default()
        };
        let refused = executor.clear_plan(&plan).unwrap_err();
        let cause = format!(
            "{POLICY_NOT_TAKEN}: others than its owner may write the tool policy file the \
             operator names. The log of the server says more"
        );
        assert_eq!(refused.to_string(), cause);
        let outcome = executor.execute(&step);
        assert!(!outcome.success);
        assert_eq!(
            outcome.error.as_deref(),
            Some(format!("step 'touch-step' is refused: {cause}").as_str())
        );
        assert!(!mark.exists(), "the step ran");
    }

    /// A caller of a service learns that the policy was not taken and the
    /// rule the file breaks, and nothing of the path of the file: the log
    /// of the service names it.
    #[test]
    fn a_policy_that_was_not_taken_names_the_rule_and_no_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret-place").join("tools.toon");
        std::fs::create_dir_all(&path).unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path.clone()),
        };

        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::ERROR, || {
            let taken = take_policy(&reader).unwrap_err();
            assert_eq!(
                taken,
                format!(
                    "{POLICY_NOT_TAKEN}: the tool policy file the operator names is not a \
                     regular file. The log of the server says more"
                )
            );
            assert!(!taken.contains("secret-place"), "{taken}");
        });

        let logged = logs.named("tool_policy.not_taken");
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert_eq!(logged[0]["file.path"], path.display().to_string());
        assert_eq!(
            POLICY_NOT_TAKEN,
            "the tool policy of this server could not be taken"
        );
    }

    /// The log of a policy that was not taken names the file, the rule and
    /// the line, and no word of the file: the operator opens the file.
    #[test]
    fn the_log_of_a_policy_that_was_not_taken_holds_no_word_of_the_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        let files = [
            ("secret_word_one: 1\n", "is not valid"),
            (
                "images[1]: x\nservice_functions[1]:\n  - tumult-network/secret-word-two\n",
                "is not valid at line 3",
            ),
        ];
        for (text, rule) in files {
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let reader = tumult_core::tool_policy::Reader::Service {
                operator: Some(path.clone()),
            };

            let logs = tumult_otel::logging::testing::capture_json(tracing::Level::ERROR, || {
                take_policy(&reader).unwrap_err();
            });

            let logged = logs.named("tool_policy.not_taken");
            assert_eq!(logged.len(), 1, "{logged:?}");
            assert_eq!(
                logged[0]["error.message"],
                format!("the tool policy file the operator names {rule}")
            );
            assert_eq!(logged[0]["file.path"], path.display().to_string());
            assert!(!logged[0].to_string().contains("secret"), "{logged:?}");
        }
    }

    /// The names of the native plugins the plugin crate knows, which no
    /// plugin of an admin folder may take, are those of the registry.
    #[test]
    fn the_native_names_an_admin_plugin_may_not_take_are_those_of_the_registry() {
        let mut known = tumult_plugin::native::NATIVE_PLUGIN_NAMES.to_vec();
        known.sort_unstable();

        assert_eq!(known, native_registry().plugin_names());
    }

    /// A `service_functions` entry that names a bundled plugin and a
    /// function it does not have is refused, with its line. One of another
    /// plugin is taken, with a warning when no plugin of the policy holds
    /// it.
    #[test]
    fn an_entry_of_a_bundled_plugin_that_names_no_function_of_it_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path.clone()),
        };
        let write = |entries: &str| {
            std::fs::write(
                &path,
                format!("images[1]: x\nservice_functions[2]: {entries}\n"),
            )
            .unwrap();
        };

        for (entries, at) in [
            (
                "tumult-db-redis/flush-all,tumult-db-redis/flush",
                "tumult-db-redis",
            ),
            (
                "tumult-net/inject_latency,tumult-net/no-such-function",
                "tumult-net",
            ),
        ] {
            write(entries);
            let error = load_policy(&reader).unwrap_err();
            let said = error.to_string();
            assert!(said.contains("line 2: "), "{said}");
            assert!(
                said.contains(&format!("names no function of the bundled plugin {at}")),
                "{said}"
            );
            assert!(take_policy(&reader).is_err());
        }

        write("tumult-db-redis/flush-all,acme-ops/flush");
        let policy = load_policy(&reader).expect("an entry of another plugin is taken");
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::WARN, || {
            warn_of_unknown_functions(&policy);
        });
        let warned = logs.named("tool_policy.function_unknown");
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert_eq!(warned[0]["config.value"], "acme-ops/flush");
    }

    /// A step that writes the mark in `dir`, with `env`.
    fn marking(dir: &std::path::Path, env: &[(&str, &str)]) -> Activity {
        Activity {
            name: "mark-it".into(),
            provider: Provider::Process {
                path: "sh".into(),
                arguments: vec![
                    "-c".into(),
                    format!(
                        "printf '%s' \"$TUMULT_CONTROL_EVENT\" > '{}'",
                        dir.join("mark").display()
                    ),
                ],
                env: env
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
                timeout_s: Some(5.0),
            },
            ..Activity::default()
        }
    }

    /// A step that sets a variable only Tumult sets is refused when it
    /// starts, also with an entry that names it, and also as a rollback
    /// that runs alone, with no check of a plan before it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_step_that_sets_a_control_variable_is_refused_when_it_starts() {
        for name in ["TUMULT_CONTROL_EVENT", "TUMULT_CONTROL_ACTIVITY"] {
            let dir = tempfile::tempdir().unwrap();
            let step = marking(dir.path(), &[(name, "after_experiment")]);
            let executor = ProviderExecutor::new(allowing(&step), HashMap::new());

            let outcome = executor.execute(&step);
            let rollback = Experiment {
                title: "a rollback alone".into(),
                rollbacks: vec![step.clone()],
                ..Experiment::default()
            };
            let alone = tumult_core::runner::run_orphan_rollback(
                &rollback,
                &(Arc::new(executor) as Arc<dyn ActivityExecutor>),
                &Arc::new(tumult_core::controls::ControlRegistry::new()),
            );

            assert!(!outcome.success, "{name}");
            assert!(
                outcome
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("TUMULT_CONTROL_EVENT")),
                "{outcome:?}"
            );
            assert!(!alone.is_empty(), "the rollback was not tried");
            assert!(
                alone
                    .iter()
                    .all(|result| result.status != tumult_core::types::ActivityStatus::Succeeded),
                "{alone:?}"
            );
            assert!(!dir.path().join("mark").exists(), "{name}: the step ran");
        }
    }

    /// A control is judged as it declares its step, and gets the event
    /// from Tumult after the judge.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_control_runs_under_the_entry_of_its_step_and_gets_the_event() {
        let dir = tempfile::tempdir().unwrap();
        let declared = marking(dir.path(), &[("MODE", "fast")]);
        let executor = ProviderExecutor::new(allowing(&declared), HashMap::new());
        let identity = tumult_core::controls::ControlIdentity::of(
            &tumult_core::controls::LifecycleEvent::AfterExperiment,
        );

        let outcome = executor.execute_control(&declared, &identity);

        assert!(outcome.success, "{outcome:?}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("mark")).unwrap(),
            "after_experiment"
        );
    }

    #[test]
    fn a_service_with_its_policy_file_runs_under_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, "").unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path),
        };

        let executor = for_service(&reader, HashMap::new());

        let record = executor
            .clear_plan(&Experiment {
                title: "nothing".into(),
                ..Experiment::default()
            })
            .unwrap()
            .expect("the record of the policy file");
        assert_eq!(record.digest.len(), 64);
    }

    /// A policy with no policy file: native actions and bundled plugins.
    fn provided_only() -> Arc<ToolPolicy> {
        Arc::new(ToolPolicy::without_file())
    }

    /// A policy whose policy file allows exactly the `process` step of
    /// `activity`.
    fn allowing(activity: &Activity) -> Arc<ToolPolicy> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        let file = tumult_core::tool_policy::PolicyFile {
            allow_steps: tumult_core::tool_policy::AllowedStep::exactly(&activity.provider)
                .into_iter()
                .collect(),
            ..Default::default()
        };
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        Arc::new(ToolPolicy::load_first(&[path]).unwrap())
    }

    fn injected() -> HashMap<String, String> {
        HashMap::from([
            (
                "TUMULT_CONFIG_DB_HOST".to_string(),
                "db.internal".to_string(),
            ),
            ("TUMULT_SECRET_API_TOKEN".to_string(), "s3cret".to_string()),
        ])
    }

    #[test]
    fn process_env_merges_injected_with_declared_winning() {
        let executor = ProviderExecutor::new(provided_only(), injected());
        let declared =
            HashMap::from([("TUMULT_CONFIG_DB_HOST".to_string(), "declared".to_string())]);
        let merged = executor.merged_process_env(&declared);
        assert_eq!(merged.get("TUMULT_CONFIG_DB_HOST").unwrap(), "declared");
        assert_eq!(merged.get("TUMULT_SECRET_API_TOKEN").unwrap(), "s3cret");
    }

    #[test]
    fn script_arguments_receive_injected_env_as_lowercase_keys() {
        let merged = merged_script_arguments(&injected(), &HashMap::new());
        // The script executor prefixes TUMULT_ and uppercases, so these keys
        // round-trip back to the exact injected env var names.
        assert_eq!(
            merged.get("config_db_host").unwrap(),
            &serde_json::Value::String("db.internal".to_string())
        );
        assert_eq!(
            merged.get("secret_api_token").unwrap(),
            &serde_json::Value::String("s3cret".to_string())
        );
    }

    #[test]
    fn script_declared_arguments_win_over_injected() {
        let declared = HashMap::from([(
            "config_db_host".to_string(),
            serde_json::Value::String("declared".to_string()),
        )]);
        let merged = merged_script_arguments(&injected(), &declared);
        assert_eq!(
            merged.get("config_db_host").unwrap(),
            &serde_json::Value::String("declared".to_string())
        );
    }

    #[test]
    fn a_script_gets_its_arguments_and_the_injected_ones_as_text() {
        let executor = ProviderExecutor::new(provided_only(), injected());
        let declared = HashMap::from([
            ("host".to_string(), serde_json::json!("db")),
            ("port".to_string(), serde_json::json!(5432)),
            ("fast".to_string(), serde_json::json!(true)),
            ("tags".to_string(), serde_json::json!(["a", "b"])),
        ]);

        let arguments = executor.script_arguments(&declared);

        let text = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                .collect()
        };
        assert_eq!(
            arguments,
            text(&[
                ("host", "db"),
                ("port", "5432"),
                ("fast", "true"),
                ("tags", r#"["a","b"]"#),
                ("config_db_host", "db.internal"),
                ("secret_api_token", "s3cret"),
            ])
        );
    }

    #[test]
    fn debug_output_names_keys_but_never_values() {
        let executor = ProviderExecutor::new(provided_only(), injected());
        let debug = format!("{executor:?}");
        assert!(debug.contains("TUMULT_SECRET_API_TOKEN"));
        assert!(!debug.contains("s3cret"), "secret value leaked: {debug}");
        assert!(
            !debug.contains("db.internal"),
            "config value leaked: {debug}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn injected_env_reaches_process_subprocess() {
        let activity = Activity {
            name: "injection-test".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: Provider::Process {
                path: "sh".into(),
                arguments: vec!["-c".into(), "echo \"$TUMULT_CONFIG_DB_HOST\"".into()],
                env: HashMap::new(),
                timeout_s: Some(5.0),
            },
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        };
        let executor = ProviderExecutor::new(allowing(&activity), injected());
        let outcome = executor.execute(&activity);
        assert!(outcome.success, "{:?}", outcome.error);
        assert_eq!(outcome.output.as_deref(), Some("db.internal"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_process_step_without_its_entry_is_refused_and_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("ran");
        let activity = Activity {
            name: "write-a-file".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: Provider::Process {
                path: "touch".into(),
                arguments: vec![mark.display().to_string()],
                env: HashMap::new(),
                timeout_s: Some(5.0),
            },
            ..Activity::default()
        };

        let outcome = ProviderExecutor::new(provided_only(), HashMap::new()).execute(&activity);

        assert!(!outcome.success);
        assert_eq!(
            outcome.error.as_deref(),
            Some(
                "step 'write-a-file' starts a program of its own. Tumult runs only the tools it \
                 provides and the programs an admin allowed. Use a tool of Tumult, such as \
                 tumult-http for a health check. tumult discover lists them. Or ask an admin, who \
                 can allow this step with: tumult tools allow-step <experiment file> <step name>"
            )
        );
        assert!(!mark.exists(), "the refused step ran");
    }
}
