//! Tumult Exec — the provider-dispatch activity executor shared by the
//! tumult CLI and `tumultd`.
//!
//! [`ProviderExecutor`] implements [`tumult_core::runner::ActivityExecutor`]
//! by dispatching each activity to its declared provider: external processes
//! (`process`), filesystem-discovered script plugins (`script`), and
//! in-process Rust plugins (`native`). The native composition root built by
//! [`native_registry`] registers every native provider crate, so both the CLI
//! and the daemon execute experiments with the identical plugin set.
//!
//! The executor can not be built without a [`ToolPolicy`]: it judges every
//! step with it when the step starts, and refuses a step the policy does
//! not clear.

use std::collections::HashMap;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use tumult_core::controls::ControlIdentity;
use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::tool_policy::{PlanRefusal, ToolPolicy, ToolPolicyRecord, Verdict};
use tumult_core::types::{Activity, Experiment, Provider};

pub mod check;
mod hold;
mod native;
pub mod policy;
mod process;
mod script;

use native::execute_native;
use process::execute_process;
use script::execute_script_provider;

pub use hold::{HoldExecutor, MAX_HOLD, PLUGIN as HOLD_PLUGIN};
pub use native::registry as native_registry;

// ── Provider-based executor ───────────────────────────────────

/// Executes activities by dispatching to the appropriate provider.
///
/// Supports Process, Script, and Native (Rust) providers. Script plugins
/// resolve through the filesystem discovery search paths and run via
/// `tumult_plugin::executor::execute_script_until`; native plugins dispatch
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
/// start.
pub struct ProviderExecutor {
    injected_env: HashMap<String, String>,
    policy: Arc<ToolPolicy>,
    today: Today,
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
        Self {
            injected_env,
            policy,
            today,
        }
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
            .finish()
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
        let plugins = match &activity.provider {
            Provider::Script { .. } => policy::plugins_of(&self.policy),
            _ => tumult_plugin::discovery::DiscoveryReport::default(),
        };
        // A script plugin that no allowed folder holds fails below, with
        // the plugins there are: it starts nothing either way.
        let unknown_script = matches!(
            &activity.provider,
            Provider::Script { plugin, .. }
                if !plugins.plugins.iter().any(|found| found.manifest.name == *plugin)
        );
        let verdict = if unknown_script {
            Verdict::Cleared { admin: None }
        } else {
            policy::judge_on(&self.policy, &plugins, &activity.provider, (self.today)())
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
                // The declared env, with the identity, wins over the
                // injected env.
                let env = self.merged_process_env(env);
                execute_process(path, arguments, &env, timeout_s.as_ref(), stop)
            }
            Provider::Script {
                plugin,
                function,
                arguments,
                timeout_s,
            } => execute_script_provider(
                &plugins,
                plugin,
                function,
                &self.script_arguments(arguments),
                timeout_s.as_ref(),
                stop,
            ),
            Provider::Native {
                plugin,
                function,
                arguments,
            } => execute_native(plugin, function, arguments, &self.policy, stop),
        }
    }
}

/// What the caller of a service learns when the tool policy file of the
/// service was not taken. The path and the reason go to the log only.
pub const POLICY_NOT_TAKEN: &str = "the tool policy of this server could not be taken";

/// The tool policy a run is judged by, as its caller took it: the policy,
/// or the reason its file was not taken.
pub type TakenPolicy = Result<Arc<ToolPolicy>, String>;

/// The tool policy that `reader` finds, for a service. When a file can not
/// be taken, every run under it is refused: the log of the service says
/// which file and why, and the caller gets [`POLICY_NOT_TAKEN`] only.
///
/// # Errors
///
/// [`POLICY_NOT_TAKEN`], when the file can not be taken.
pub fn take_policy(reader: &tumult_core::tool_policy::Reader) -> TakenPolicy {
    ToolPolicy::load(reader).map(Arc::new).map_err(|error| {
        tracing::error!(
            name: "tool_policy.not_taken",
            { error.message = %error },
            "the tool policy file was not taken; the run is refused"
        );
        POLICY_NOT_TAKEN.to_string()
    })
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
                "activity '{}' is refused: {}",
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
}

/// The outcome of a step that the tool policy refuses. It names the step
/// and the rule, never a value of the step.
fn refused(activity: &str, rule: &tumult_core::tool_policy::Rule) -> ActivityOutcome {
    ActivityOutcome {
        success: false,
        output: None,
        error: Some(format!("activity '{activity}' is refused: {rule}")),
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

    /// The step of the control is judged as declared; a `process` step then
    /// gets the event in its environment.
    fn execute_control(&self, activity: &Activity, identity: &ControlIdentity) -> ActivityOutcome {
        self.dispatch_with(activity, None, Some(identity))
    }

    fn clear_plan(&self, experiment: &Experiment) -> Result<Option<ToolPolicyRecord>, PlanRefusal> {
        let admin_steps = match check::clear_plan_on(experiment, &self.policy, (self.today)()) {
            Ok(admin_steps) => admin_steps,
            Err(check::CheckError::Refused { refusal, .. }) => return Err(refusal),
            Err(other) => return Err(PlanRefusal::NotTaken(other.to_string())),
        };
        for step in &admin_steps {
            tracing::warn!(
                name: "tool_policy.admin_entry",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { step = %step },
                "a step runs under an entry of the admin, not as a tool Tumult provides"
            );
        }
        Ok(self.policy.digest().map(|digest| ToolPolicyRecord {
            digest: digest.to_string(),
            admin_steps,
        }))
    }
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
        assert_eq!(refused.to_string(), POLICY_NOT_TAKEN);
        let outcome = executor.execute(&step);
        assert!(!outcome.success);
        assert_eq!(
            outcome.error.as_deref(),
            Some(format!("activity 'touch-step' is refused: {POLICY_NOT_TAKEN}").as_str())
        );
        assert!(!mark.exists(), "the step ran");
    }

    /// A caller of a service learns that the policy was not taken, and
    /// nothing of the path of the file or of why: that goes to the log of
    /// the service.
    #[test]
    fn a_policy_that_was_not_taken_names_no_path_and_no_reason() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret-place").join("tools.toon");
        std::fs::create_dir_all(&path).unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path),
        };

        let taken = take_policy(&reader).unwrap_err();

        assert_eq!(taken, POLICY_NOT_TAKEN);
        assert!(!taken.contains("secret-place"), "{taken}");
        assert_eq!(
            POLICY_NOT_TAKEN,
            "the tool policy of this server could not be taken"
        );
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
        Arc::new(ToolPolicy::without_file(Vec::new()))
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
        Arc::new(ToolPolicy::load_first(&[path], Vec::new()).unwrap())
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
                "activity 'write-a-file' is refused: a process step runs only under an exact \
                 allow_steps entry of the tool policy"
            )
        );
        assert!(!mark.exists(), "the refused step ran");
    }
}
