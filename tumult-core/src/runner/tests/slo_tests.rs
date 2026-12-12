//! A run whose objectives name an SLO: it needs the SLO to start, and its
//! journal says what it did to the SLO.

use super::*;
use crate::controls::ControlRegistry;
use crate::slo::SloDefinition;

const SLO: &str = "id: health-availability
name: The target answers
service: demo-app
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
";

/// The experiment with a hypothesis, and an objective on its probe that
/// names the SLO `slo`.
fn naming(slo: &str) -> Experiment {
    let mut experiment = experiment_with_hypothesis();
    experiment.nfr = vec![NfrObjective {
        id: "health-up".into(),
        kind: NfrKind::ErrorRate,
        metric: "probe.health-check.error_rate".into(),
        operator: NfrOperator::Lte,
        threshold: 0.01,
        window_s: None,
        criticality: NfrCriticality::Major,
        description: None,
        slo: Some(slo.into()),
    }];
    experiment
}

#[test]
fn a_run_whose_objective_names_an_slo_it_was_not_given_runs_no_step() {
    let mock = MockExecutor::always_succeed();
    let calls = mock.call_count.clone();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(mock);
    let controls = Arc::new(ControlRegistry::new());

    let refused = run_experiment_with_sampling(
        &naming("health-availability"),
        &executor,
        &controls,
        &default_config(),
        &fast_sampling(),
    )
    .expect_err("a run without the SLO it names");

    let RunnerError::UnknownSlo(unknown) = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(unknown.slo, "health-availability");
    assert!(
        refused.to_string().contains("SLO health-availability"),
        "{refused}"
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0, "no step ran");
}

#[test]
fn the_journal_of_a_run_that_names_an_slo_says_what_the_run_did_to_it() {
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let controls = Arc::new(ControlRegistry::new());
    let config = RunConfig {
        slos: vec![SloDefinition::from_yaml(SLO).expect("a valid SLO")],
        ..default_config()
    };

    let journal = run_experiment_with_sampling(
        &naming("health-availability"),
        &executor,
        &controls,
        &config,
        &fast_sampling(),
    )
    .expect("the run");

    assert_eq!(journal.slo_impacts.len(), 1, "{:?}", journal.slo_impacts);
    let impact = &journal.slo_impacts[0];
    assert_eq!(impact.slo_id, "health-availability");
    assert_eq!(impact.objectives, ["health-up"]);
    assert_eq!(impact.probes, ["health-check"]);
    let samples = journal
        .probe_samples
        .iter()
        .filter(|sample| sample.probe == "health-check")
        .count();
    assert!(samples > 0, "the run sampled its probe");
    assert_eq!(impact.valid_events, u64::try_from(samples).unwrap());
    assert_eq!(impact.bad_events, 0);
    assert_eq!(impact.budget_burned, Some(0.0));
    assert_eq!(impact.downtime_seen_s, Some(0.0));
}
