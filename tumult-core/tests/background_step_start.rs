//! A background step starts at its place in the method.
//!
//! The steps are processes that run `sleep` in a lab directory. The times
//! come from the journal of the run: when each step started, and how long
//! it took.
#![cfg(unix)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{run_experiment, ActivityExecutor, ActivityOutcome, RunConfig};
use tumult_core::types::*;

/// Runs the process of a step in the directory of the lab, as a process
/// step does.
struct InLab(PathBuf);

impl ActivityExecutor for InLab {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let Provider::Process {
            path, arguments, ..
        } = &activity.provider
        else {
            panic!("the steps of this lab are processes");
        };
        let started = Instant::now();
        let mut command = Command::new(path);
        command
            .args(arguments)
            .current_dir(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = tumult_core::spawn::alone(|| command.spawn())
            .expect("the process starts")
            .wait_with_output()
            .expect("the process ends");
        ActivityOutcome {
            success: output.status.success(),
            output: Some(String::from_utf8_lossy(&output.stdout).trim().to_string()),
            error: (!output.status.success()).then(|| format!("{}", output.status)),
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }
}

/// An action that runs `command` in `sh`, in the background when
/// `background` is set.
fn step(name: &str, command: &str, background: bool) -> Activity {
    Activity {
        name: name.into(),
        activity_type: ActivityType::Action,
        provider: Provider::Process {
            path: "sh".into(),
            arguments: vec!["-c".into(), command.into()],
            env: HashMap::new(),
            timeout_s: Some(10.0),
        },
        background,
        ..Default::default()
    }
}

/// The result of the step `name` in the method of `journal`.
fn result<'a>(journal: &'a Journal, name: &str) -> &'a ActivityResult {
    journal
        .method_results
        .iter()
        .find(|result| result.name == name)
        .unwrap_or_else(|| panic!("no result for {name}: {:?}", journal.method_results))
}

/// When `result` ended, at the earliest: its start plus the whole
/// milliseconds it took.
fn ended_at_ns(result: &ActivityResult) -> i64 {
    let took_ns = i64::try_from(result.duration_ms).expect("a short step") * 1_000_000;
    result.started_at_ns + took_ns
}

#[test]
fn a_background_step_placed_third_starts_after_steps_one_and_two_end() {
    let lab = tempfile::TempDir::new().expect("lab directory");
    let experiment = Experiment {
        title: "a background step placed third".into(),
        method: vec![
            step("one", "sleep 0.3", false),
            step("two", "sleep 0.3", false),
            step("three", "sleep 0.5", true),
            step("four", "sleep 0.3", false),
        ],
        ..Experiment::default()
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(InLab(lab.path().to_path_buf()));

    let journal = run_experiment(
        &experiment,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    )
    .expect("the run");

    assert_eq!(journal.status, ExperimentStatus::Completed);
    let [one, two, three, four] =
        ["one", "two", "three", "four"].map(|name| result(&journal, name));
    // Step three starts once steps one and two have ended.
    assert!(
        three.started_at_ns >= ended_at_ns(one),
        "{three:?} started before {one:?} ended"
    );
    assert!(
        three.started_at_ns >= ended_at_ns(two),
        "{three:?} started before {two:?} ended"
    );
    // Step four does not wait for it: the two run at the same time.
    assert!(
        four.started_at_ns < ended_at_ns(three),
        "{four:?} waited for {three:?}"
    );
    assert!(
        three.started_at_ns < ended_at_ns(four),
        "{three:?} started after {four:?} ended"
    );
}
