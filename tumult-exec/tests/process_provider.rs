//! Behavior tests for the `process` provider dispatch: async execution inside
//! a Tokio runtime, the synchronous fallback used on runtime-less threads,
//! timeout kills, and spawn failures. Everything runs through the public
//! [`ProviderExecutor`] API with `/bin/sh`, so these tests are Unix-only.
#![cfg(unix)]

mod policy;

use std::collections::HashMap;

use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::types::{Activity, ActivityType, Provider};

fn process_activity(path: &str, arguments: &[&str], timeout_s: Option<f64>) -> Activity {
    Activity {
        name: "test-activity".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Process {
            path: path.into(),
            arguments: arguments.iter().map(|a| (*a).to_string()).collect(),
            env: HashMap::new(),
            timeout_s,
        },
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
        layer: None,
    }
}

fn sh(command: &str, timeout_s: Option<f64>) -> Activity {
    process_activity("sh", &["-c", command], timeout_s)
}

/// Run `activity` under a policy file that allows exactly its step.
fn execute(activity: &Activity) -> ActivityOutcome {
    policy::executor(&[activity]).execute(activity)
}

/// [`execute`], ended early when `stop` fires.
fn execute_until(
    activity: &Activity,
    stop: &tokio_util::sync::CancellationToken,
) -> ActivityOutcome {
    policy::executor(&[activity]).execute_until(activity, stop)
}

// ── Async path (a Tokio runtime is current) ─────────────────

#[tokio::test(flavor = "multi_thread")]
async fn nonexistent_binary_reports_failed_to_execute() {
    let outcome = execute(&process_activity(
        "/nonexistent/tumult-cov-no-such-binary",
        &[],
        Some(5.0),
    ));
    assert!(!outcome.success);
    let error = outcome.error.expect("spawn failure must carry an error");
    assert!(
        error.contains("failed to execute"),
        "unexpected error: {error}"
    );
    assert!(
        error.contains("tumult-cov-no-such-binary"),
        "error must name the binary: {error}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn timed_out_process_reports_timeout_quickly() {
    let start = std::time::Instant::now();
    let outcome = execute(&sh("sleep 30", Some(0.2)));
    assert!(!outcome.success);
    let error = outcome.error.expect("timeout must carry an error");
    assert!(error.contains("timed out"), "unexpected error: {error}");
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "the executor must not wait out the child's full sleep"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn timed_out_process_group_is_actually_gone() {
    // The child records its own pid (== its process group id, since children
    // are spawned with process_group(0)) before sleeping past the timeout.
    let dir = std::env::temp_dir().join(format!("tumult-exec-kill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pid_file = dir.join("child.pid");

    let command = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());
    let outcome = execute(&sh(&command, Some(1.0)));
    assert!(outcome
        .error
        .as_deref()
        .is_some_and(|e| e.contains("timed out")));

    // The child writes its pid before sleeping; under load the write can
    // still be in flight when the timeout kill lands, so retry briefly.
    let mut pid = String::new();
    for _ in 0..30 {
        if let Ok(content) = std::fs::read_to_string(&pid_file) {
            if !content.trim().is_empty() {
                pid = content.trim().to_string();
                break;
            }
        }
        // sleep: interval of the bounded poll for the pid file above.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!pid.is_empty(), "child never recorded its pid");

    // ESRCH: signalling the group fails because the whole group was killed.
    let probe = std::process::Command::new("sh")
        .args(["-c", &format!("kill -0 -{pid}")])
        .status()
        .unwrap();
    assert!(
        !probe.success(),
        "process group {pid} survived the timeout kill"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn stderr_is_captured_on_non_zero_exit() {
    let outcome = execute(&sh("echo out-line; echo err-line >&2; exit 3", Some(5.0)));
    assert!(!outcome.success);
    assert_eq!(outcome.output.as_deref(), Some("out-line"));
    let error = outcome.error.expect("stderr must be surfaced");
    assert!(error.contains("err-line"), "unexpected error: {error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn non_zero_exit_without_stderr_reports_exit_status() {
    let outcome = execute(&sh("exit 4", Some(5.0)));
    assert!(!outcome.success);
    assert_eq!(outcome.output, None);
    let error = outcome
        .error
        .expect("unsuccessful exits must explain the failure");
    assert!(error.contains("exit status: 4"), "{error}");
}

// ── Sync fallback (no Tokio runtime on the calling thread) ──

/// The runner executes background activities on `std::thread::scope` threads,
/// which never carry a Tokio runtime; the shared executor bridge must provide
/// one there. Each scenario starts on its own plain thread without a runtime.
#[test]
fn sync_fallback_handles_success_failure_timeout_and_spawn_errors() {
    let run = |activity: Activity| {
        std::thread::spawn(move || {
            assert!(
                tokio::runtime::Handle::try_current().is_err(),
                "this scenario must run without a Tokio runtime"
            );
            execute(&activity)
        })
        .join()
        .unwrap()
    };

    let outcome = run(sh("echo sync-hello", Some(5.0)));
    assert!(outcome.success, "{:?}", outcome.error);
    assert_eq!(outcome.output.as_deref(), Some("sync-hello"));

    let outcome = run(sh("echo sync-err >&2; exit 3", Some(5.0)));
    assert!(!outcome.success);
    let error = outcome.error.expect("stderr must be surfaced");
    assert!(error.contains("sync-err"), "unexpected error: {error}");

    let outcome = run(sh("exit 4", Some(5.0)));
    assert!(!outcome.success);
    let error = outcome.error.expect("exit status must be reported");
    assert!(
        error.contains("exited with exit status: 4"),
        "unexpected error: {error}"
    );

    let start = std::time::Instant::now();
    let outcome = run(sh("sleep 30", Some(0.2)));
    assert!(!outcome.success);
    let error = outcome.error.expect("timeout must carry an error");
    assert!(error.contains("timed out"), "unexpected error: {error}");
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "the sync fallback must not wait out the child's full sleep"
    );

    let outcome = run(process_activity(
        "/nonexistent/tumult-cov-no-such-binary",
        &[],
        Some(5.0),
    ));
    assert!(!outcome.success);
    let error = outcome.error.expect("spawn failure must carry an error");
    assert!(
        error.contains("failed to execute"),
        "unexpected error: {error}"
    );
}

// ── Native dispatch through the executor ────────────────────

#[test]
fn unknown_native_plugin_is_a_failed_outcome_not_a_panic() {
    let executor = policy::executor(&[]);
    let activity = Activity {
        name: "native-test".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Native {
            plugin: "no-such-native-plugin".into(),
            function: "no-such-function".into(),
            arguments: HashMap::new(),
        },
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
        layer: None,
    };
    let outcome = executor.execute(&activity);
    assert!(!outcome.success);
    let error = outcome.error.expect("unknown plugin must carry an error");
    assert!(
        error.contains("there is no native plugin"),
        "unexpected error: {error}"
    );
}

#[cfg(unix)]
fn assert_descendant_pipe_timeout() {
    let start = std::time::Instant::now();
    // The shell exits immediately. Its child retains stdout/stderr, so a
    // timeout covering only wait() never bounds the subsequent pipe drain.
    let outcome = execute(&sh("sleep 30 & exit 0", Some(0.1)));
    assert!(
        !outcome.success,
        "an inherited pipe must not bypass the execution timeout"
    );
    assert!(outcome.error.unwrap().contains("timed out"));
    // The child holds the pipes for 30 seconds.
    assert!(
        start.elapsed() < std::time::Duration::from_secs(15),
        "the step waited for the child: {:?}",
        start.elapsed()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timeout_includes_descendant_pipe_drain_async() {
    assert_descendant_pipe_timeout();
}

#[cfg(unix)]
#[test]
fn timeout_includes_descendant_pipe_drain_plain_thread() {
    assert_descendant_pipe_timeout();
}

// ── A stop from outside ──────────────────────────────────────

/// A token that fires after `delay`.
fn stop_after(delay: std::time::Duration) -> tokio_util::sync::CancellationToken {
    let token = tokio_util::sync::CancellationToken::new();
    let trigger = token.clone();
    std::thread::spawn(move || {
        // sleep: the stop comes while the step runs, not before it.
        std::thread::sleep(delay);
        trigger.cancel();
    });
    token
}

fn assert_a_stop_ends_the_process() {
    let stop = stop_after(std::time::Duration::from_millis(200));
    let started = std::time::Instant::now();

    let outcome = execute_until(&sh("sleep 30", Some(60.0)), &stop);

    assert!(!outcome.success);
    assert_eq!(
        outcome.error.as_deref(),
        Some("process \x27sh\x27 stopped before it finished")
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the stop waited for the process: {:?}",
        started.elapsed()
    );
}

#[test]
fn a_stop_ends_the_process_on_a_plain_thread() {
    assert_a_stop_ends_the_process();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_ends_the_process_inside_a_runtime() {
    assert_a_stop_ends_the_process();
}

#[test]
fn a_stopped_process_takes_its_children_with_it() {
    // The step starts a child that would leave a marker after the stop.
    let dir = tempfile::TempDir::new().unwrap();
    let marker = dir.path().join("child-survived");
    let command = format!("( sleep 0.6; touch \"{}\" ) & sleep 30", marker.display());
    let stop = stop_after(std::time::Duration::from_millis(200));

    let outcome = execute_until(&sh(&command, None), &stop);

    assert!(!outcome.success);
    // sleep: there is no event for a file that must stay absent; wait past
    // the time the child would have written it.
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(!marker.exists(), "a child of the step outlived the stop");
}

#[test]
fn a_process_that_ends_before_the_stop_keeps_its_outcome() {
    let stop = tokio_util::sync::CancellationToken::new();

    let outcome = execute_until(&sh("echo done", Some(10.0)), &stop);

    assert!(outcome.success, "{:?}", outcome.error);
    assert_eq!(outcome.output.as_deref(), Some("done"));
}

#[test]
fn a_timeout_that_comes_before_the_stop_is_still_a_timeout() {
    let stop = tokio_util::sync::CancellationToken::new();

    let outcome = execute_until(&sh("sleep 30", Some(0.2)), &stop);

    assert_eq!(
        outcome.error.as_deref(),
        Some("process \x27sh\x27 timed out")
    );
}

// ── One spawn at a time ─────────────────────────────────────

/// A child that another thread spawns while a step makes its pipes would
/// keep a copy of them on macOS, and the step would wait for that child to
/// end. So a step starts only when no other spawn runs.
#[test]
fn a_process_starts_only_when_no_other_spawn_runs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let marker = dir.path().join("started");
    let step = sh(&format!("touch {}", marker.display()), Some(5.0));

    let ran = tumult_core::spawn::alone(|| {
        let ran = std::thread::spawn(move || execute(&step));
        // sleep: there is no event for a file that must stay absent; wait
        // past the time the step would need to start.
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!marker.exists(), "the step started during another spawn");
        ran
    });

    let outcome = ran.join().expect("the step ends");
    assert!(outcome.success, "{:?}", outcome.error);
    assert!(marker.exists(), "the step did not run");
}
