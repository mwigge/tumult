//! `GameDay` runner tests.

use super::*;
use crate::controls::ControlRegistry;

// -- GameDay runner tests

#[test]
fn gameday_runs_all_experiments() {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    let gameday = GameDay {
        title: "Test GameDay".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load: None,
        experiments: vec![
            GameDayExperiment {
                path: "exp1.toon".into(),
                compliance_maps: vec![],
            },
            GameDayExperiment {
                path: "exp2.toon".into(),
                compliance_maps: vec![],
            },
        ],
        scoring: ScoringConfig::default(),
        plan: None,
    };

    let exp1 = minimal_experiment();
    let mut exp2 = minimal_experiment();
    exp2.title = "Second experiment".into();

    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let controls = Arc::new(ControlRegistry::new());

    let result = run_gameday(
        &gameday,
        &[exp1, exp2],
        &executor,
        &controls,
        &default_config(),
    )
    .expect("gameday should succeed");

    assert_eq!(result.experiment_journals.len(), 2);
    assert_eq!(result.title, "Test GameDay");
    assert!(result.resilience_score.overall > 0.0);
    assert!(result.resilience_score.reaches_bar());
    assert_eq!(result.compliance_status, None);
}

#[test]
fn an_aborted_run_of_a_gameday_is_left_out_of_its_pass_rate() {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    let gameday = GameDay {
        title: "Mixed GameDay".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load: None,
        experiments: vec![
            GameDayExperiment {
                path: "pass.toon".into(),
                compliance_maps: vec!["ART-1".into()],
            },
            GameDayExperiment {
                path: "fail.toon".into(),
                compliance_maps: vec!["ART-2".into()],
            },
        ],
        scoring: ScoringConfig::default(),
        plan: None,
    };

    let exp_pass = minimal_experiment();
    // Failing experiment: empty method triggers RunnerError, so use
    // a hypothesis that will fail instead
    let mut exp_fail = experiment_with_hypothesis();
    if let Some(ref mut hyp) = exp_fail.steady_state_hypothesis {
        hyp.probes[0].tolerance = Some(Tolerance::Regex {
            pattern: "^NEVER_MATCH$".into(),
        });
    }

    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let controls = Arc::new(ControlRegistry::new());

    let result = run_gameday(
        &gameday,
        &[exp_pass, exp_fail],
        &executor,
        &controls,
        &default_config(),
    )
    .expect("gameday should succeed even with deviations");

    let statuses: Vec<_> = result
        .experiment_journals
        .iter()
        .map(|j| &j.status)
        .collect();
    assert_eq!(
        statuses,
        [&ExperimentStatus::Completed, &ExperimentStatus::Aborted]
    );
    // The aborted run proves nothing: one run passed of the one judged.
    assert_eq!(result.resilience_score.pass_rate, Some(1.0));
    // ART-1 has a run that passed, ART-2 none.
    assert!((result.resilience_score.compliance_coverage - 0.5).abs() < 1e-9);
    // No run watched for recovery, so the other three share its weight:
    // (1.0*0.3 + 1.0*0.25 + 0.5*0.2) / 0.75 = 0.87, PARTIAL.
    assert_eq!(result.resilience_score.recovery_compliance, None);
    assert!(
        (result.resilience_score.overall - 0.65 / 0.75).abs() < 1e-9,
        "{:?}",
        result.resilience_score
    );
    assert!(!result.resilience_score.reaches_bar());
}

#[test]
fn a_gameday_where_every_run_was_aborted_has_no_pass_rate_and_scores_0() {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    let gameday = GameDay {
        title: "Aborted GameDay".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load: None,
        experiments: vec![GameDayExperiment {
            path: "abort.toon".into(),
            compliance_maps: vec![],
        }],
        scoring: ScoringConfig::default(),
        plan: None,
    };
    let mut aborts = experiment_with_hypothesis();
    if let Some(ref mut hyp) = aborts.steady_state_hypothesis {
        hyp.probes[0].tolerance = Some(Tolerance::Regex {
            pattern: "^NEVER_MATCH$".into(),
        });
    }
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let controls = Arc::new(ControlRegistry::new());

    let result = run_gameday(&gameday, &[aborts], &executor, &controls, &default_config())
        .expect("gameday should succeed");

    assert_eq!(
        result.experiment_journals[0].status,
        ExperimentStatus::Aborted
    );
    assert_eq!(result.resilience_score.pass_rate, None);
    assert!(
        result.resilience_score.overall.abs() < f64::EPSILON,
        "{:?}",
        result.resilience_score
    );
    assert!(!result.resilience_score.reaches_bar());
}

#[test]
fn gameday_experiment_count_mismatch_returns_error() {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    let gameday = GameDay {
        title: "Misaligned GameDay".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load: None,
        experiments: vec![
            GameDayExperiment {
                path: "exp1.toon".into(),
                compliance_maps: vec!["ART-1".into()],
            },
            GameDayExperiment {
                path: "exp2.toon".into(),
                compliance_maps: vec!["ART-2".into()],
            },
        ],
        scoring: ScoringConfig::default(),
        plan: None,
    };

    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let controls = Arc::new(ControlRegistry::new());

    // Only one parsed experiment for two declared entries: journals could
    // not be paired with the declared experiments, so this must error.
    let result = run_gameday(
        &gameday,
        &[minimal_experiment()],
        &executor,
        &controls,
        &default_config(),
    );

    assert!(matches!(
        result,
        Err(RunnerError::ExperimentCountMismatch {
            declared: 2,
            provided: 1
        })
    ));
}

// -- A game day that stops early

/// A game day of three experiments: the first maps `dora.art24`, the third
/// `dora.art11`, and the third names an SLO the day was not given.
fn gameday_whose_third_experiment_cannot_run() -> (crate::types::GameDay, Vec<Experiment>) {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    let mapped = |path: &str, maps: &[&str]| GameDayExperiment {
        path: path.into(),
        compliance_maps: maps.iter().map(|id| (*id).to_string()).collect(),
    };
    let gameday = GameDay {
        title: "Stops early".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load: None,
        experiments: vec![
            mapped("a.toon", &["dora.art24"]),
            mapped("b.toon", &[]),
            mapped("slo-run.toon", &["dora.art11"]),
        ],
        scoring: ScoringConfig::default(),
        plan: None,
    };
    let mut third = minimal_experiment();
    third.nfr = vec![NfrObjective {
        id: "pay-up".into(),
        kind: NfrKind::ErrorRate,
        metric: "during.error_rate".into(),
        operator: NfrOperator::Lte,
        threshold: 0.01,
        window_s: None,
        criticality: NfrCriticality::Major,
        description: None,
        slo: Some("payments-availability".into()),
    }];
    (
        gameday,
        vec![minimal_experiment(), minimal_experiment(), third],
    )
}

#[test]
fn a_game_day_that_stops_early_fails_and_names_the_experiment_and_why() {
    let (mut gameday, experiments) = gameday_whose_third_experiment_cannot_run();
    // With no article mapped, the runs that ran score the day at the bar.
    for declared in &mut gameday.experiments {
        declared.compliance_maps.clear();
    }
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());

    let journal = run_gameday(
        &gameday,
        &experiments,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &default_config(),
    )
    .expect("the game day keeps the runs that ended");

    assert_eq!(journal.experiment_journals.len(), 2);
    let stop = journal.stopped.as_ref().expect("the day says it stopped");
    assert_eq!(stop.position, 3);
    assert_eq!(stop.experiment, std::path::Path::new("slo-run.toon"));
    assert!(
        stop.reason == "objective 1 names an SLO the run has no SLO of",
        "{}",
        stop.reason
    );
    assert!(
        journal.resilience_score.reaches_bar(),
        "the runs that ran passed"
    );
    assert!(!journal.passed(), "a day that stopped early passed");
    assert_eq!(
        journal.status_text(),
        format!(
            "failed, stopped at experiment 3 (slo-run.toon): {}",
            stop.reason
        )
    );
}

/// A filled value in the title of the experiment that stops the day, or in
/// the error, stays in the log of the service. The day stores the words a
/// caller may read, and no exported event holds the value.
#[test]
fn a_game_day_that_stops_keeps_a_filled_value_in_the_log_of_the_service() {
    const SERVER: &str = "Q7J9VZK3W8";
    let (mut gameday, mut experiments) = gameday_whose_third_experiment_cannot_run();
    for declared in &mut gameday.experiments {
        declared.compliance_maps.clear();
    }
    experiments[2].title = format!("title-{SERVER}");
    experiments[2].nfr[0].slo = Some(format!("slo-{SERVER}"));
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumult"),
    );

    let journal = run_gameday(
        &gameday,
        &experiments,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &default_config(),
    )
    .expect("the game day keeps the runs that ended");

    let stop = journal.stopped.as_ref().expect("the day says it stopped");
    assert_eq!(
        stop.reason,
        "objective 1 names an SLO the run has no SLO of"
    );
    let local = capture.local();
    let holding: Vec<_> = local
        .events
        .iter()
        .filter(|event| event.to_string().contains(SERVER))
        .collect();
    assert!(!holding.is_empty(), "the service log keeps the full text");
    for event in holding {
        assert_eq!(event["target"], crate::tool_policy::SERVICE_ONLY, "{event}");
    }
    for exported in capture.exported() {
        assert_ne!(exported.target, crate::tool_policy::SERVICE_ONLY);
        assert!(!exported.body.unwrap_or_default().contains(SERVER));
    }
}

#[test]
fn an_article_mapped_only_to_an_experiment_that_did_not_run_is_not_met() {
    let (gameday, experiments) = gameday_whose_third_experiment_cannot_run();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());

    let journal = run_gameday(
        &gameday,
        &experiments,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &default_config(),
    )
    .expect("the game day keeps the runs that ended");

    // dora.art24 has a passing run; dora.art11 has none.
    assert!(
        (journal.resilience_score.compliance_coverage - 0.5).abs() < 1e-9,
        "{:?}",
        journal.resilience_score
    );
}

#[test]
fn a_game_day_cancelled_before_its_first_experiment_says_so() {
    let (gameday, experiments) = gameday_whose_third_experiment_cannot_run();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());
    let token = tokio_util::sync::CancellationToken::new();
    token.cancel();
    let config = RunConfig {
        cancellation_token: Some(token),
        ..default_config()
    };

    let journal = run_gameday(
        &gameday,
        &experiments,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &config,
    )
    .expect("a cancelled game day ends");

    let stop = journal.stopped.expect("the day says it stopped");
    assert_eq!(stop.position, 1);
    assert_eq!(stop.experiment, std::path::Path::new("a.toon"));
    assert_eq!(stop.reason, "the game day was cancelled");
}

#[test]
fn a_game_day_that_ran_every_experiment_did_not_stop() {
    let (mut gameday, mut experiments) = gameday_whose_third_experiment_cannot_run();
    gameday.experiments.pop();
    experiments.pop();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(MockExecutor::always_succeed());

    let journal = run_gameday(
        &gameday,
        &experiments,
        &executor,
        &Arc::new(ControlRegistry::new()),
        &default_config(),
    )
    .expect("the game day runs");

    assert_eq!(journal.stopped, None);
    assert!(journal.passed());
    assert_eq!(journal.status_text(), journal.resilience_score.bar_text());
}

// -- GameDay scoring tests

/// Probes answer, except the first read after an action, which fails: the
/// probes see an outage and its recovery. Every action of the method
/// fails.
#[derive(Default)]
struct FailingMethodExecutor {
    down_reads: AtomicUsize,
}

impl ActivityExecutor for FailingMethodExecutor {
    #[allow(deprecated, reason = "try_update is newer than rust-version")]
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let is_probe = activity.activity_type == ActivityType::Probe;
        if !is_probe {
            self.down_reads.store(1, Ordering::SeqCst);
        }
        let down = is_probe
            && self
                .down_reads
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok();
        ActivityOutcome {
            success: is_probe && !down,
            output: Some("200".into()),
            error: None,
            duration_ms: 1,
        }
    }
}

#[test]
fn a_run_whose_method_failed_measures_no_recovery_and_fails_one_that_is_required() {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    // Left out of the share, the run leaves no recovery to score. Required,
    // it is a recovery that failed.
    for (recovery_required, recovery) in [(false, None), (true, Some(0.0))] {
        let gameday = GameDay {
            title: "Failed method".into(),
            description: None,
            tags: vec![],
            regulatory: None,
            load: None,
            experiments: vec![GameDayExperiment {
                path: "fail.toon".into(),
                compliance_maps: vec![],
            }],
            scoring: ScoringConfig {
                recovery_required,
                ..ScoringConfig::default()
            },
            plan: None,
        };
        let executor: Arc<dyn ActivityExecutor> = Arc::new(FailingMethodExecutor::default());

        let result = run_gameday(
            &gameday,
            &[experiment_with_hypothesis()],
            &executor,
            &Arc::new(ControlRegistry::new()),
            &default_config(),
        )
        .expect("gameday should run");

        let journal = &result.experiment_journals[0];
        assert_eq!(journal.status, ExperimentStatus::Failed);
        assert!(journal.post_result.is_some(), "the probes were sampled");
        assert_eq!(
            result.resilience_score.recovery_compliance, recovery,
            "required: {recovery_required}"
        );
    }
}

// -- The shared load of a game day

/// A game day of one experiment under `load`.
pub(super) fn gameday_under(load: Option<LoadConfig>) -> crate::types::GameDay {
    use crate::types::{GameDay, GameDayExperiment, ScoringConfig};

    GameDay {
        title: "Under load".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load,
        experiments: vec![GameDayExperiment {
            path: "exp.toon".into(),
            compliance_maps: vec![],
        }],
        scoring: ScoringConfig::default(),
        plan: None,
    }
}

/// A short load of `tool`.
pub(super) fn short_load(tool: LoadTool) -> LoadConfig {
    LoadConfig {
        tool,
        script: std::path::PathBuf::from("http://127.0.0.1:9/health"),
        vus: Some(1),
        duration_s: Some(0.2),
        thresholds: HashMap::new(),
        profile: None,
        max_rps: None,
    }
}

/// Run `gameday` with its one experiment; the outcome and the number of
/// steps the experiment ran.
fn run_one(
    gameday: &crate::types::GameDay,
    config: &RunConfig,
) -> (Result<GameDayJournal, RunnerError>, usize) {
    let mock = MockExecutor::always_succeed();
    let calls = mock.call_count.clone();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(mock);
    let result = run_gameday(
        gameday,
        &[minimal_experiment()],
        &executor,
        &Arc::new(ControlRegistry::new()),
        config,
    );
    (result, calls.load(Ordering::SeqCst))
}

#[test]
fn a_game_day_whose_load_does_not_start_ends_with_the_error_before_any_step() {
    let config = RunConfig {
        load_executor: Some(Arc::new(super::load_tests::NoStart)),
        ..RunConfig::without_policy_file()
    };

    let (result, steps) = run_one(&gameday_under(Some(short_load(LoadTool::Oha))), &config);

    assert!(
        matches!(&result, Err(RunnerError::LoadStart(reason)) if reason == super::load_tests::NO_START),
        "{result:?}"
    );
    assert_eq!(steps, 0);
}

#[test]
fn a_game_day_whose_load_tool_has_no_adapter_ends_with_the_error_before_any_step() {
    let gameday = gameday_under(Some(short_load(LoadTool::Jmeter)));

    let (result, steps) = run_one(&gameday, &RunConfig::without_policy_file());

    assert!(
        matches!(&result, Err(RunnerError::LoadStart(reason)) if reason.contains("jmeter")),
        "{result:?}"
    );
    assert_eq!(steps, 0);
}

#[test]
fn a_game_day_that_declares_no_load_scores_full_load_impact() {
    let (result, _) = run_one(&gameday_under(None), &RunConfig::without_policy_file());

    let journal = result.expect("the game day runs");
    assert!(journal.load_result.is_none());
    assert_eq!(
        journal.resilience_score.load_impact_tolerance,
        Some(1.0),
        "{:?}",
        journal.resilience_score
    );
}

#[test]
fn a_game_day_whose_load_left_no_result_scores_no_load_impact() {
    let (load, _) = super::load_tests::ScriptedLoad::answering(Err("no summary".into()));
    let config = RunConfig {
        load_executor: Some(Arc::new(load)),
        ..RunConfig::without_policy_file()
    };

    let (result, _) = run_one(&gameday_under(Some(short_load(LoadTool::Oha))), &config);

    let journal = result.expect("the game day runs");
    assert!(journal.load_result.is_none());
    assert_eq!(
        journal.resilience_score.load_impact_tolerance,
        Some(0.0),
        "{:?}",
        journal.resilience_score
    );
}

#[test]
fn a_game_day_scores_its_load_by_the_share_of_requests_without_error() {
    let measured = LoadResult {
        error_rate: 0.25,
        ..super::load_tests::load_result(100, true)
    };
    let (load, _) = super::load_tests::ScriptedLoad::answering(Ok(measured));
    let config = RunConfig {
        load_executor: Some(Arc::new(load)),
        ..RunConfig::without_policy_file()
    };

    let (result, _) = run_one(&gameday_under(Some(short_load(LoadTool::Oha))), &config);

    let journal = result.expect("the game day runs");
    assert!(
        journal
            .resilience_score
            .load_impact_tolerance
            .is_some_and(|share| (share - 0.75).abs() < 1e-9),
        "{:?}",
        journal.resilience_score
    );
}
