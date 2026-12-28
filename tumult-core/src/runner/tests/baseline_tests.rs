//! What a run measures before its fault when the experiment has a
//! `baseline:` block, as blog post 08 promises it.

use super::*;
use crate::controls::ControlRegistry;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tumult_test_utils::{capture_spans, span_attribute};

/// An executor whose probe reads the next value of a list, and the last one
/// from then on. It notes the names of the steps in their order.
struct Reads {
    values: Mutex<Vec<&'static str>>,
    order: Mutex<Vec<String>>,
}

impl Reads {
    fn new(values: &[&'static str]) -> Arc<Self> {
        let mut values = values.to_vec();
        values.reverse();
        Arc::new(Self {
            values: Mutex::new(values),
            order: Mutex::default(),
        })
    }

    fn steps(&self) -> Vec<String> {
        self.order.lock().unwrap().clone()
    }
}

impl ActivityExecutor for Reads {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.order.lock().unwrap().push(activity.name.clone());
        let mut values = self.values.lock().unwrap();
        let value = if values.len() > 1 {
            values.pop().unwrap()
        } else {
            values[0]
        };
        ActivityOutcome {
            success: true,
            output: Some(value.into()),
            error: None,
            duration_ms: 42,
        }
    }
}

fn baseline(method: BaselineMethod) -> BaselineConfig {
    BaselineConfig {
        duration_s: 0.3,
        warmup_s: None,
        interval_s: 0.01,
        method,
        sigma: None,
        confidence: None,
    }
}

/// An experiment whose one probe reads a number, with a baseline.
fn experiment(baseline: BaselineConfig) -> Experiment {
    Experiment {
        steady_state_hypothesis: Some(Hypothesis {
            title: "the queue is short".into(),
            probes: vec![Activity {
                tolerance: Some(Tolerance::Range {
                    from: 0.0,
                    to: 9999.0,
                }),
                ..test_probe("depth")
            }],
        }),
        baseline: Some(baseline),
        ..minimal_experiment()
    }
}

fn run_with(exp: &Experiment, reads: &Arc<Reads>, config: &RunConfig) -> Journal {
    let executor: Arc<dyn ActivityExecutor> = Arc::clone(reads) as _;
    run_experiment(exp, &executor, &Arc::new(ControlRegistry::new()), config).unwrap()
}

fn run_of(exp: &Experiment, reads: &Arc<Reads>) -> Journal {
    run_with(exp, reads, &RunConfig::without_policy_file())
}

#[test]
fn a_run_with_a_baseline_block_measures_what_is_normal_before_its_fault() {
    let exp = experiment(baseline(BaselineMethod::MeanStddev));
    let reads = Reads::new(&["10", "10", "12", "10", "12", "10", "12", "11"]);

    let journal = run_of(&exp, &reads);

    let measured = journal.baseline_result.expect("the run took a baseline");
    assert!(!measured.anomaly_detected);
    assert_eq!(measured.method, BaselineMethod::MeanStddev);
    assert_eq!(measured.source, BaselineSource::Live);
    let probe = &measured.probes[0];
    assert_eq!(probe.name, "depth");
    assert_eq!(probe.samples, measured.samples);
    assert!((5..=31).contains(&probe.samples), "every 0.01 s for 0.3 s");
    assert_eq!(measured.sigma, Some(2.0));
    assert!((probe.min - 10.0).abs() < 1e-9 && (probe.max - 12.0).abs() < 1e-9);
    assert!(probe.error_rate.abs() < 1e-9);
    let (lower, upper) = (probe.derived_lower.unwrap(), probe.derived_upper.unwrap());
    assert!((lower - (probe.mean - 2.0 * probe.stddev)).abs() < 1e-9);
    assert!((upper - (probe.mean + 2.0 * probe.stddev)).abs() < 1e-9);
    let steps = reads.steps();
    let fault = steps.iter().position(|step| step != "depth").unwrap();
    assert!(fault > measured.samples as usize, "{steps:?}");
}

#[test]
fn a_baseline_that_jumps_about_is_marked_with_the_reason_and_the_run_goes_on() {
    let exp = experiment(baseline(BaselineMethod::Iqr));
    let reads = Reads::new(&[
        "10", "10", "500", "10", "500", "10", "500", "10", "500", "10", "500", "10",
    ]);

    let (journal, spans) = capture_spans(|| run_of(&exp, &reads));

    let measured = journal.baseline_result.expect("the run took a baseline");
    assert!(measured.anomaly_detected);
    assert_eq!(measured.sigma, None, "iqr has no sigma");
    let why = &measured.anomalies;
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(
        why[0].starts_with("probe 'depth': high variance: coefficient of variation "),
        "{why:?}"
    );
    assert!(!journal.method_results.is_empty(), "the fault ran");
    let span = spans
        .iter()
        .find(|span| span.name == "resilience.baseline")
        .expect("a span of the baseline");
    let method = span_attribute(span, "resilience.baseline.method").unwrap();
    assert_eq!(method.as_str(), "iqr");
    let event = span
        .events
        .iter()
        .find(|event| event.name == "anomaly.detected")
        .expect("an event on the span");
    let keys: Vec<&str> = event.attributes.iter().map(|kv| kv.key.as_str()).collect();
    assert_eq!(keys, ["baseline.anomaly.reason", "baseline.anomaly.cv"]);
    assert_eq!(event.attributes[0].value.as_str(), why[0].as_str());
}

#[test]
fn the_samples_of_the_warmup_are_left_out() {
    let exp = experiment(BaselineConfig {
        warmup_s: Some(0.1),
        duration_s: 0.2,
        ..baseline(BaselineMethod::MeanStddev)
    });
    // The first look is the hypothesis, the next one is in the warmup.
    let reads = Reads::new(&["900", "900", "10"]);

    let journal = run_of(&exp, &reads);

    let measured = journal.baseline_result.expect("the run took a baseline");
    assert!((measured.probes[0].max - 10.0).abs() < 1e-9, "{measured:?}");
    assert!((measured.warmup_s - 0.1).abs() < 1e-9);
}

#[test]
fn a_baseline_does_not_change_what_a_probe_is_judged_by() {
    let exp = experiment(baseline(BaselineMethod::MeanStddev));
    let mut values = vec!["10"; 400];
    // Far outside the measured range, inside the written one.
    values.push("5000");
    let reads = Reads::new(&values);

    let journal = run_of(&exp, &reads);

    assert_eq!(journal.status, ExperimentStatus::Completed);
}

#[test]
fn skip_takes_no_baseline() {
    let exp = experiment(baseline(BaselineMethod::MeanStddev));
    let reads = Reads::new(&["10"]);
    let config = RunConfig {
        baseline_mode: BaselineMode::Skip,
        ..RunConfig::without_policy_file()
    };

    let journal = run_with(&exp, &reads, &config);

    assert_eq!(journal.baseline_result, None);
    assert_eq!(journal.status, ExperimentStatus::Completed);
}

#[test]
fn a_stop_ends_the_baseline_and_no_fault_runs() {
    let exp = experiment(BaselineConfig {
        duration_s: 600.0,
        interval_s: 300.0,
        ..baseline(BaselineMethod::MeanStddev)
    });
    let reads = Reads::new(&["10"]);
    let token = CancellationToken::new();
    let stop = token.clone();
    let stopper = std::thread::spawn(move || {
        // sleep: the stop comes while the baseline waits for its next look
        std::thread::sleep(Duration::from_millis(200));
        stop.cancel();
    });
    let config = RunConfig {
        cancellation_token: Some(token),
        ..RunConfig::without_policy_file()
    };
    let started = Instant::now();

    let journal = run_with(&exp, &reads, &config);

    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(60));
    assert_eq!(journal.status, ExperimentStatus::Interrupted);
    assert!(journal.method_results.is_empty());
}

/// An executor whose fault lasts until the run is ended: by its guard, which
/// reads `down`, or by a stop that the fault asks for itself.
struct EndsInTheFault {
    asks_for_a_stop: Option<CancellationToken>,
}

impl ActivityExecutor for EndsInTheFault {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let guarded = activity.name == "guard-probe";
        ActivityOutcome {
            success: true,
            output: Some(if guarded { "down" } else { "10" }.into()),
            error: None,
            duration_ms: 1,
        }
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        if let Some(token) = &self.asks_for_a_stop {
            token.cancel();
        }
        let begun = Instant::now();
        while !stop.is_cancelled() {
            assert!(
                begun.elapsed() < Duration::from_secs(30),
                "nothing ended it"
            );
            // sleep: gives the guard its turn
            std::thread::sleep(Duration::from_millis(5));
        }
        self.execute(activity)
    }
}

#[test]
fn a_run_that_ends_in_its_fault_keeps_its_baseline() {
    let mut exp = experiment(baseline(BaselineMethod::Iqr));
    let run = |exp: &Experiment, token: Option<CancellationToken>| {
        let executor: Arc<dyn ActivityExecutor> = Arc::new(EndsInTheFault {
            asks_for_a_stop: token.clone(),
        });
        let config = RunConfig {
            cancellation_token: token,
            ..RunConfig::without_policy_file()
        };
        run_experiment(exp, &executor, &Arc::new(ControlRegistry::new()), &config).unwrap()
    };

    let stopped = run(&exp, Some(CancellationToken::new()));
    assert_eq!(stopped.status, ExperimentStatus::Interrupted);
    assert!(stopped.baseline_result.is_some());

    let mut probe = test_probe("guard-probe");
    probe.tolerance = Some(Tolerance::Regex {
        pattern: "^up$".into(),
    });
    exp.guards = vec![Guard {
        name: "safety".into(),
        probe,
        min_breaches: 1,
        back_within_s: None,
    }];
    let halted = run(&exp, None);
    assert_eq!(halted.status, ExperimentStatus::Halted);
    assert!(halted.baseline_result.is_some());
}

#[test]
fn times_that_no_run_can_watch_take_no_baseline_and_the_run_goes_on() {
    for (duration_s, interval_s, warmup_s) in [
        (0.0, 0.01, None),
        (0.1, 0.0, None),
        (f64::NAN, 0.01, None),
        (0.1, f64::INFINITY, None),
        (0.1, 0.01, Some(-1.0)),
        (3600.0, 0.01, Some(0.1)),
    ] {
        let exp = experiment(BaselineConfig {
            duration_s,
            warmup_s,
            interval_s,
            ..baseline(BaselineMethod::MeanStddev)
        });

        // A run that did watch such a time is stopped, and is no completed one.
        let token = CancellationToken::new();
        let stop = token.clone();
        std::thread::spawn(move || {
            // sleep: far longer than a run that takes no baseline
            std::thread::sleep(Duration::from_secs(10));
            stop.cancel();
        });
        let config = RunConfig {
            cancellation_token: Some(token),
            ..RunConfig::without_policy_file()
        };
        let journal = run_with(&exp, &Reads::new(&["10"]), &config);

        assert_eq!(journal.baseline_result, None, "{duration_s} {interval_s}");
        assert_eq!(journal.status, ExperimentStatus::Completed);
    }
}

#[test]
fn an_experiment_without_probes_has_no_baseline() {
    let exp = Experiment {
        baseline: Some(baseline(BaselineMethod::Iqr)),
        ..minimal_experiment()
    };

    assert_eq!(run_of(&exp, &Reads::new(&["10"])).baseline_result, None);
}

/// Each `baseline:` block of the post is one a run takes, and the
/// experiment it shows can be read.
#[test]
fn the_blocks_of_blog_post_08_are_valid() {
    #[derive(serde::Deserialize)]
    struct Block {
        #[serde(rename = "baseline")]
        _baseline: BaselineConfig,
    }
    let post = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/blog/08-statistical-baselines.md"
    );
    let post = std::fs::read_to_string(post).unwrap();
    let blocks: Vec<&str> = post
        .split("```toon\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap())
        .collect();

    let mut read = 0;
    for block in &blocks {
        if block.starts_with("title:") {
            crate::engine::parse_experiment(block).unwrap_or_else(|e| panic!("{e}\n{block}"));
            read += 1;
        }
        if block.starts_with("baseline:") && !block.contains("probes") {
            let _: Block = crate::toon::read(block).unwrap_or_else(|e| panic!("{e}\n{block}"));
            read += 1;
        }
    }
    assert_eq!(read, 6, "blocks of the post that were read");
}
