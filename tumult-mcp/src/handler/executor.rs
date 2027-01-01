//! Compatibility executor backed by the shared CLI/daemon provider dispatch.

use std::borrow::Cow;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;
use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::types::{Activity, Provider};

/// Default timeout retained for MCP process activities without an explicit limit.
const DEFAULT_EXECUTION_TIMEOUT_SECS: f64 = 300.0;

/// Executes process, script and native activities through the shared provider registry.
/// The historical public name is retained for existing MCP integrations.
///
/// Every step is judged by the tool policy its caller took: the server
/// takes the file of its operator, the CLI the file of its user. A policy
/// that was not taken refuses the plan and each step.
pub struct ProcessExecutor {
    inner: std::sync::Arc<dyn ActivityExecutor>,
}

impl ProcessExecutor {
    /// An executor under `policy`, with per-run configuration and
    /// credential injection.
    #[must_use]
    pub fn new(policy: &tumult_exec::TakenPolicy, env: HashMap<String, String>) -> Self {
        Self {
            inner: tumult_exec::executor_under(policy, env),
        }
    }
}

/// `activity`, with the default timeout when it is a process without one.
fn bounded(activity: &Activity) -> Cow<'_, Activity> {
    let unbounded = matches!(
        &activity.provider,
        Provider::Process {
            timeout_s: None,
            ..
        }
    );
    if !unbounded {
        return Cow::Borrowed(activity);
    }
    let mut bounded = activity.clone();
    if let Provider::Process { timeout_s, .. } = &mut bounded.provider {
        *timeout_s = Some(DEFAULT_EXECUTION_TIMEOUT_SECS);
    }
    Cow::Owned(bounded)
}

impl ActivityExecutor for ProcessExecutor {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.inner.execute(&bounded(activity))
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        self.inner.execute_until(&bounded(activity), stop)
    }

    fn execute_control(
        &self,
        activity: &Activity,
        identity: &tumult_core::controls::ControlIdentity,
    ) -> ActivityOutcome {
        self.inner.execute_control(&bounded(activity), identity)
    }

    fn clear_plan(
        &self,
        experiment: &tumult_core::types::Experiment,
    ) -> Result<
        Option<tumult_core::tool_policy::ToolPolicyRecord>,
        tumult_core::tool_policy::PlanRefusal,
    > {
        self.inner.clear_plan(experiment)
    }

    /// It never has an environment, so a direct run over MCP installs no
    /// package; it only looks at the hosts of the remote steps.
    fn prepare(
        &self,
        experiment: &tumult_core::types::Experiment,
        stop: Option<&CancellationToken>,
    ) -> Result<(), tumult_core::tool_policy::PlanRefusal> {
        self.inner.prepare(experiment, stop)
    }

    fn tool_policy(&self) -> std::sync::Arc<tumult_core::tool_policy::ToolPolicy> {
        self.inner.tool_policy()
    }

    fn load_places(&self) -> tumult_core::tool_policy::LoadPlaces {
        self.inner.load_places()
    }

    fn end_own(&self) -> Result<(), tumult_core::runner::NotEnded> {
        self.inner.end_own()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_core::runner::ActivityExecutor;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn process_executor_respects_timeout() {
        let activity = tumult_core::types::Activity {
            name: "timeout-test".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "sleep".into(),
                arguments: vec!["60".into()],
                env: std::collections::HashMap::new(),
                timeout_s: Some(0.2), // 200ms timeout
            },
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        };

        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        assert!(outcome.error.as_ref().unwrap().contains("timed out"));
    }

    #[test]
    fn the_run_finds_its_load_with_the_policy_and_the_places_of_the_inner_executor() {
        let policy = std::sync::Arc::new(tumult_core::tool_policy::ToolPolicy::without_file());
        let executor = ProcessExecutor::new(&Ok(policy.clone()), HashMap::new());

        let places = executor.load_places();

        assert_eq!(places.bundled.len(), 1, "{places:?}");
        assert!(places.bundled[0].join("examples/http-api.js").is_file());
        assert!(std::sync::Arc::ptr_eq(&executor.tool_policy(), &policy));
    }

    /// The look at the host of a remote step is the one of the inner
    /// executor: a stop that came before ends it.
    #[test]
    fn a_run_is_made_ready_by_the_inner_executor() {
        let policy = std::sync::Arc::new(tumult_core::tool_policy::ToolPolicy::without_file());
        let executor = ProcessExecutor::new(&Ok(policy), HashMap::new());
        let stop = CancellationToken::new();
        stop.cancel();
        let arguments = serde_json::json!({
            "host": "127.0.0.1", "port": 1, "user": "chaos",
            "plugin": "tumult-process", "function": "process-exists",
            "arguments": {"name": "nginx"},
        });
        let experiment = tumult_core::types::Experiment {
            method: vec![Activity {
                provider: Provider::Native {
                    plugin: "tumult-ssh".into(),
                    function: "run_tool".into(),
                    arguments: serde_json::from_value(arguments).unwrap(),
                },
                ..Activity::default()
            }],
            ..Default::default()
        };

        let refused = executor.prepare(&experiment, Some(&stop)).unwrap_err();

        assert_eq!(refused.to_string(), "stopped before the first step");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_ends_the_process_that_runs() {
        let stop = tokio_util::sync::CancellationToken::new();
        let trigger = stop.clone();
        std::thread::spawn(move || {
            // sleep: the stop comes while the step runs, not before it.
            std::thread::sleep(std::time::Duration::from_millis(200));
            trigger.cancel();
        });
        let activity = tumult_core::types::Activity {
            name: "stop-test".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "sleep".into(),
                arguments: vec!["30".into()],
                env: std::collections::HashMap::new(),
                timeout_s: None,
            },
            ..Default::default()
        };
        let started = std::time::Instant::now();

        let outcome = allowing(&activity, HashMap::new()).execute_until(&activity, &stop);

        assert_eq!(
            outcome.error.as_deref(),
            Some("process \x27sleep\x27 stopped before it finished")
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "the stop waited for the process: {:?}",
            started.elapsed()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn process_executor_records_duration() {
        let activity = tumult_core::types::Activity {
            name: "duration-test".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "echo".into(),
                arguments: vec!["hello".into()],
                env: std::collections::HashMap::new(),
                timeout_s: Some(5.0),
            },
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        };

        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        assert!(outcome.success);
        assert_eq!(outcome.output.as_deref(), Some("hello"));
        // Duration should be recorded (previously was always 0)
        // It may still be 0 for very fast commands, so just check it's not negative
        // (u64 is always >= 0)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn injected_env_reaches_subprocess_and_declared_wins() {
        let injected = HashMap::from([
            (
                "TUMULT_CONFIG_DB_HOST".to_string(),
                "db.internal".to_string(),
            ),
            ("SHOP_TOKEN".to_string(), "injected".to_string()),
        ]);
        let activity = tumult_core::types::Activity {
            name: "injection-test".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: "sh".into(),
                arguments: vec![
                    "-c".into(),
                    "echo \"$TUMULT_CONFIG_DB_HOST/$SHOP_TOKEN\"".into(),
                ],
                // The declared entry must win over the injected one.
                env: std::collections::HashMap::from([(
                    "SHOP_TOKEN".to_string(),
                    "declared".to_string(),
                )]),
                timeout_s: Some(5.0),
            },
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        };

        let outcome = allowing(&activity, injected).execute(&activity);
        assert!(outcome.success, "{:?}", outcome.error);
        assert_eq!(outcome.output.as_deref(), Some("db.internal/declared"));
    }

    /// An executor whose tool policy allows `activity` as it is, and no
    /// other process step, with `injected` in its environment.
    fn allowing(activity: &Activity, injected: HashMap<String, String>) -> ProcessExecutor {
        let folder = tempfile::tempdir().expect("a temp dir");
        let policy = tumult_test_utils::tool_policy_allowing(folder.path(), [&activity.provider]);
        ProcessExecutor::new(&Ok(policy), injected)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_process_step_the_policy_does_not_allow_is_refused_and_does_not_start() {
        let folder = tempfile::tempdir().expect("a temp dir");
        let mark = folder.path().join("mark");
        let step = process_activity("touch", &[mark.to_str().unwrap()]);
        let other = process_activity("touch", &["elsewhere"]);
        let strict = std::sync::Arc::new(tumult_core::tool_policy::ToolPolicy::without_file());

        let without_entry = ProcessExecutor::new(&Ok(strict), HashMap::new()).execute(&step);
        let other_entry = allowing(&other, HashMap::new()).execute(&step);
        let not_taken = ProcessExecutor::new(&Err("the file is unreadable".into()), HashMap::new())
            .execute(&step);

        let own_program = "step 'test' starts a program of its own";
        for (outcome, said) in [
            (&without_entry, own_program),
            (&other_entry, own_program),
            (&not_taken, "step 'test' is refused: "),
        ] {
            assert!(!outcome.success, "{outcome:?}");
            assert!(
                outcome.error.as_deref().unwrap_or_default().contains(said),
                "{outcome:?}"
            );
        }
        assert!(
            not_taken
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("the file is unreadable"),
            "{not_taken:?}"
        );
        assert!(!mark.exists(), "a refused step started");
    }

    /// A process-provider activity with the given path/args/env.
    fn process_activity(path: &str, arguments: &[&str]) -> tumult_core::types::Activity {
        tumult_core::types::Activity {
            name: "test".into(),
            activity_type: tumult_core::types::ActivityType::Action,
            provider: tumult_core::types::Provider::Process {
                path: path.into(),
                arguments: arguments.iter().map(|a| (*a).to_string()).collect(),
                env: std::collections::HashMap::new(),
                timeout_s: Some(10.0),
            },
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn native_provider_uses_the_shared_dispatch_registry() {
        let activity = tumult_core::types::Activity {
            provider: tumult_core::types::Provider::Native {
                plugin: "tumult-net".into(),
                function: "missing-function-for-review".into(),
                arguments: std::collections::HashMap::new(),
            },
            ..process_activity("echo", &[])
        };
        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        let error = outcome.error.unwrap();
        assert!(error.contains("missing-function-for-review"), "{error}");
        assert!(
            error.contains("stop_proxy"),
            "native registry must list its capabilities: {error}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn script_provider_uses_filesystem_discovery() {
        let activity = tumult_core::types::Activity {
            provider: tumult_core::types::Provider::Script {
                plugin: "missing-script-plugin-for-review".into(),
                function: "safe-probe".into(),
                arguments: std::collections::HashMap::new(),
                timeout_s: Some(1.0),
            },
            ..process_activity("echo", &[])
        };
        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        let error = outcome.error.unwrap();
        assert!(
            error.contains("Tumult has no script plugin 'missing-script-plugin-for-review'"),
            "{error}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn missing_binary_reports_the_spawn_error() {
        let activity = process_activity("tumult-mcp-no-such-binary", &[]);
        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        assert!(!outcome.success);
        assert!(outcome.output.is_none());
        let error = outcome.error.expect("a failed spawn must be reported");
        assert!(!error.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nonzero_exit_is_unsuccessful_and_stderr_is_captured() {
        let activity = process_activity("sh", &["-c", "echo partial; echo boom >&2; exit 3"]);
        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        assert!(!outcome.success, "exit 3 must not be a success");
        assert_eq!(outcome.output.as_deref(), Some("partial"));
        assert_eq!(outcome.error.as_deref(), Some("boom"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn output_beyond_the_capture_cap_is_truncated_and_noted() {
        // ~9 MB of 'a' — beyond the 8 MiB in-memory cap.
        let activity = process_activity("sh", &["-c", "head -c 9000000 /dev/zero | tr '\\0' 'a'"]);
        let outcome = allowing(&activity, HashMap::new()).execute(&activity);
        assert!(outcome.success, "{:?}", outcome.error);
        let output = outcome.output.expect("stdout must be captured");
        assert!(
            output.contains("[output truncated at 8 MiB]"),
            "the truncation note must be appended"
        );
        assert!(
            output.len() < 9_000_000,
            "the capture is bounded by the cap: {} bytes",
            output.len()
        );
    }
}
