//! The run counters (`tumult.experiments.total`,
//! `tumult.hypothesis.deviations.total` and `tumult.experiment.duration`)
//! name the environment of the target of the run on each point, as
//! `resilience.target.environment`. A run whose definition names no
//! environment names the one it was asked for in, or none.
//!
//! The runner records on the global meter, so the capture is the meter
//! provider of this binary. Each test reads only the points of its own run.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{
    run_experiment_with_sampling, ActivityExecutor, ActivityOutcome, RunConfig, SamplingConfig,
};
use tumult_core::types::*;
use tumult_test_utils::{attribute, MetricCapture};

const ENVIRONMENT: &str = "resilience.target.environment";
const OUTCOME: &str = "resilience.outcome.status";
const NAME: &str = "resilience.experiment.name";

/// A target that is down after every fault: each probe prints `down`.
struct Down;

impl ActivityExecutor for Down {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let output = match activity.activity_type {
            ActivityType::Probe => "down",
            ActivityType::Action => "done",
        };
        ActivityOutcome {
            success: true,
            output: Some(output.into()),
            error: None,
            duration_ms: 1,
        }
    }
}

fn activity(name: &str, activity_type: ActivityType) -> Activity {
    Activity {
        name: name.into(),
        activity_type,
        provider: Provider::Native {
            plugin: "test".into(),
            function: "noop".into(),
            arguments: HashMap::new(),
        },
        ..Default::default()
    }
}

/// Run `title` against the payments service in `environment`. The probe
/// after the fault wants `ok` and the target is down, so the run deviates
/// and records all three run counters.
fn run(title: &str, environment: Option<&str>) -> ExperimentStatus {
    run_asked_for_in(None, title, environment)
}

/// [`run`], asked for in the environment `asked`.
fn run_asked_for_in(
    asked: Option<&str>,
    title: &str,
    environment: Option<&str>,
) -> ExperimentStatus {
    let experiment = Experiment {
        title: title.into(),
        target: Some(ExperimentTarget {
            system: "payments".into(),
            technology: None,
            environment: environment.map(Into::into),
            criticality: None,
            namespace: None,
            version: None,
        }),
        method: vec![
            activity("failover", ActivityType::Action),
            Activity {
                tolerance: Some(Tolerance::Regex {
                    pattern: "^ok$".into(),
                }),
                ..activity("answers", ActivityType::Probe)
            },
        ],
        ..Experiment::default()
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(Down);
    let sampling = SamplingConfig {
        interval: Duration::from_millis(10),
        max_during_samples: 50,
        recovery_timeout: Duration::from_millis(80),
        recovery_interval: Duration::from_millis(10),
    };
    run_experiment_with_sampling(
        &experiment,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig {
            asked_environment: asked.map(Into::into),
            ..RunConfig::without_policy_file()
        },
        &sampling,
    )
    .expect("run")
    .status
}

/// The runs `tumult.experiment.duration` timed with every attribute of
/// `with`, each a key and its text.
fn timed(capture: &MetricCapture, with: &[(&str, &str)]) -> u64 {
    capture
        .histogram_points("tumult.experiment.duration")
        .iter()
        .filter(|point| {
            with.iter().all(|(key, text)| {
                attribute(&point.attributes, key).is_some_and(|found| found.as_str() == *text)
            })
        })
        .map(|point| point.count)
        .sum()
}

/// The keys of the points of the counter `name` that have the attribute
/// `key` with the text `text`.
fn keys_of(capture: &MetricCapture, name: &str, key: &str, text: &str) -> Vec<Vec<String>> {
    capture
        .points(name)
        .iter()
        .filter(|point| attribute(&point.attributes, key).is_some_and(|v| v.as_str() == text))
        .map(|point| {
            let mut keys: Vec<String> = point
                .attributes
                .iter()
                .map(|kv| kv.key.to_string())
                .collect();
            keys.sort();
            keys
        })
        .collect()
}

#[test]
fn a_run_names_the_environment_of_its_target_on_each_run_counter() {
    let capture = MetricCapture::global();

    let status = run("payments fail over in prod", Some("prod"));

    assert_eq!(status, ExperimentStatus::Deviated);
    let in_prod = [(ENVIRONMENT, "prod")];
    let failed_in_prod = [(ENVIRONMENT, "prod"), (OUTCOME, "failure")];
    let deviated = [(ENVIRONMENT, "prod"), (NAME, "payments fail over in prod")];
    assert_eq!(
        (
            capture.total("tumult.experiments.total", &in_prod),
            capture.total("tumult.experiments.total", &failed_in_prod),
            capture.total("tumult.hypothesis.deviations.total", &deviated),
            timed(capture, &failed_in_prod),
        ),
        (1.0, 1.0, 1.0, 1)
    );
}

#[test]
fn a_run_with_no_target_environment_sends_its_run_counters_without_one() {
    let capture = MetricCapture::global();
    let title = "payments fail over anywhere";

    let status = run(title, None);

    assert_eq!(status, ExperimentStatus::Deviated);
    assert_eq!(
        keys_of(capture, "tumult.hypothesis.deviations.total", NAME, title),
        [[NAME]]
    );
    // Only this run records the counters without an environment.
    let counted: Vec<_> = capture
        .points("tumult.experiments.total")
        .into_iter()
        .filter(|point| attribute(&point.attributes, ENVIRONMENT).is_none())
        .map(|point| (point.value, point.attributes.len()))
        .collect();
    assert_eq!(counted, [(1.0, 1)]);
    let untagged: Vec<_> = capture
        .histogram_points("tumult.experiment.duration")
        .into_iter()
        .filter(|point| attribute(&point.attributes, ENVIRONMENT).is_none())
        .map(|point| (point.count, point.attributes.len()))
        .collect();
    assert_eq!(untagged, [(1, 1)]);
}

#[test]
fn a_run_whose_target_names_no_environment_counts_in_the_one_it_was_asked_for_in() {
    let capture = MetricCapture::global();

    let status = run_asked_for_in(Some("asked-here"), "asked for by a person", None);

    assert_eq!(status, ExperimentStatus::Deviated);
    assert_eq!(timed(capture, &[(ENVIRONMENT, "asked-here")]), 1);
    for counter in [
        "tumult.experiments.total",
        "tumult.hypothesis.deviations.total",
    ] {
        let found = keys_of(capture, counter, ENVIRONMENT, "asked-here");
        assert_eq!(found.len(), 1, "{counter}: {found:?}");
    }
}
