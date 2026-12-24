//! Full experiment run and journal serialization tests (Task 74).

use crate::common::*;

// ═══════════════════════════════════════════════════════════════
// Task 74: Full experiment run with mock plugin → journal with all phases
// ═══════════════════════════════════════════════════════════════

#[test]
fn full_experiment_run_produces_complete_journal() {
    let mut exp = experiment_builder();
    exp.steady_state_hypothesis = Some(hypothesis(
        "System is healthy",
        vec![probe_with_tolerance(
            "health-check",
            serde_json::Value::Number(200.into()),
        )],
    ));
    exp.method = vec![action("inject-fault"), action("wait-for-propagation")];
    exp.rollbacks = vec![action("cleanup-fault")];
    exp.estimate = Some(Estimate {
        expected_outcome: ExpectedOutcome::Recovered,
        expected_recovery_s: Some(10.0),
        expected_degradation: Some(DegradationLevel::Minor),
        expected_data_loss: Some(false),
        confidence: Some(Confidence::High),
        rationale: Some("Tested before".into()),
        prior_runs: Some(3),
    });
    exp.regulatory = Some(RegulatoryMapping {
        frameworks: vec!["DORA".into()],
        requirements: vec![RegulatoryRequirement {
            id: "DORA-Art24".into(),
            description: "ICT resilience testing".into(),
            evidence: "Recovery within RTO".into(),
        }],
        tester: None,
        scenarios: Vec::new(),
    });

    let mock_plugin = MockPlugin::new().default_output("200");
    let execution_log = mock_plugin.execution_log.clone();
    let plugin: Arc<dyn ActivityExecutor> = Arc::new(mock_plugin);
    let mut controls = ControlRegistry::new();
    let (logger, events) = EventLog::new();
    controls.register(Box::new(logger));
    let controls = Arc::new(controls);

    let config = RunConfig {
        version_resolver: None,
        baseline_mode: tumult_core::runner::BaselineMode::default(),
        rollback_strategy: RollbackStrategy::Always,
        cancellation_token: None,
        parent_context: None,
        load_executor: None,
        slos: Vec::new(),
        ..RunConfig::without_policy_file()
    };

    let journal = run_experiment(&exp, &plugin, &controls, &config).unwrap();

    // Journal completeness checks
    assert_eq!(journal.experiment_title, "Integration test experiment");
    assert!(!journal.experiment_id.is_empty());
    assert_eq!(journal.status, ExperimentStatus::Completed);
    assert!(journal.started_at_ns > 0);
    assert!(journal.ended_at_ns >= journal.started_at_ns);
    assert!(journal.duration_ms < 10_000); // Should be fast with mocks

    // Hypothesis results
    assert!(journal.steady_state_before.is_some());
    assert!(journal.steady_state_before.as_ref().unwrap().met);
    assert!(journal.steady_state_after.is_some());
    assert!(journal.steady_state_after.as_ref().unwrap().met);

    // Method results
    assert_eq!(journal.method_results.len(), 2);
    assert_eq!(journal.method_results[0].name, "inject-fault");
    assert_eq!(journal.method_results[1].name, "wait-for-propagation");

    // Rollback results (Always strategy)
    assert_eq!(journal.rollback_results.len(), 1);
    assert_eq!(journal.rollback_results[0].name, "cleanup-fault");

    // Estimate preserved
    assert!(journal.estimate.is_some());
    assert_eq!(
        journal.estimate.as_ref().unwrap().expected_outcome,
        ExpectedOutcome::Recovered
    );

    // Analysis computed. The probe never failed, so the run was
    // unaffected, not recovered as estimated.
    assert!(journal.analysis.is_some());
    assert_eq!(
        journal.analysis.as_ref().unwrap().estimate_accuracy,
        Some(0.0)
    );

    // Regulatory preserved
    assert!(journal.regulatory.is_some());

    // Lifecycle events emitted in correct order
    let events = events.lock().unwrap();
    assert!(!events.is_empty());
    assert_eq!(events[0], LifecycleEvent::BeforeExperiment);
    assert_eq!(*events.last().unwrap(), LifecycleEvent::AfterExperiment);

    // Execution log shows all activities ran
    let log = execution_log.lock().unwrap();
    assert!(log.contains(&"health-check".to_string())); // hypothesis before
    assert!(log.contains(&"inject-fault".to_string()));
    assert!(log.contains(&"wait-for-propagation".to_string()));
    assert!(log.contains(&"cleanup-fault".to_string()));
}

#[test]
fn journal_serializes_to_toon_and_back() {
    let exp = experiment_builder();
    let plugin: Arc<dyn ActivityExecutor> = Arc::new(MockPlugin::new());
    let controls = Arc::new(ControlRegistry::new());

    let journal =
        run_experiment(&exp, &plugin, &controls, &RunConfig::without_policy_file()).unwrap();

    // Round-trip through TOON
    let toon = tumult_core::journal::encode_journal(&journal).unwrap();
    assert!(!toon.is_empty());

    let decoded: Journal = toon_format::decode_default(&toon).unwrap();
    assert_eq!(decoded.experiment_title, journal.experiment_title);
    assert_eq!(decoded.status, journal.status);
    assert_eq!(decoded.method_results.len(), journal.method_results.len());
}

/// An executor that starts no program judges no plan: the journal records
/// no tool policy, as a journal of an earlier version does.
#[test]
fn a_run_with_an_executor_that_starts_no_program_records_no_tool_policy() {
    let mut exp = experiment_builder();
    exp.method = vec![action("inject-fault")];
    let plugin: Arc<dyn ActivityExecutor> = Arc::new(MockPlugin::new());
    let controls = Arc::new(ControlRegistry::new());

    let journal =
        run_experiment(&exp, &plugin, &controls, &RunConfig::without_policy_file()).unwrap();

    assert_eq!(journal.tool_policy, None);
}

/// An executor that judges the plan: the journal keeps the record of a
/// plan it clears, and a plan it refuses runs no step.
struct Judging {
    plugin: MockPlugin,
    verdict: Result<
        Option<tumult_core::tool_policy::ToolPolicyRecord>,
        tumult_core::tool_policy::PlanRefusal,
    >,
}

impl ActivityExecutor for Judging {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.plugin.execute(activity)
    }

    fn clear_plan(
        &self,
        _experiment: &Experiment,
    ) -> Result<
        Option<tumult_core::tool_policy::ToolPolicyRecord>,
        tumult_core::tool_policy::PlanRefusal,
    > {
        self.verdict.clone()
    }
}

#[test]
fn the_journal_keeps_the_tool_policy_record_of_a_plan_the_executor_clears() {
    let mut exp = experiment_builder();
    exp.method = vec![action("inject-fault")];
    let record = tumult_core::tool_policy::ToolPolicyRecord {
        digest: "ab".repeat(32),
        admin_steps: vec!["method 'inject-fault' runs under an entry".into()],
        plugins: vec![tumult_core::tool_policy::PluginRecord {
            name: "tumult-stress".into(),
            origin: "bundled".into(),
            tree_sha256: "cd".repeat(32),
        }],
        ..tumult_core::tool_policy::ToolPolicyRecord::default()
    };
    let plugin: Arc<dyn ActivityExecutor> = Arc::new(Judging {
        plugin: MockPlugin::new(),
        verdict: Ok(Some(record.clone())),
    });

    let journal = run_experiment(
        &exp,
        &plugin,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    )
    .unwrap();

    assert_eq!(journal.tool_policy, Some(record));
}

#[test]
fn a_plan_the_executor_refuses_runs_no_step() {
    let mut exp = experiment_builder();
    exp.method = vec![action("inject-fault")];
    exp.rollbacks = vec![action("cleanup-fault")];
    let judging = Arc::new(Judging {
        plugin: MockPlugin::new(),
        verdict: Err(tumult_core::tool_policy::PlanRefusal::Steps(vec![
            tumult_core::tool_policy::RefusedStep {
                place: tumult_core::tool_policy::Place::Method(0),
                rule: tumult_core::tool_policy::Rule::ProcessNotListed,
            },
        ])),
    });
    let plugin: Arc<dyn ActivityExecutor> = judging.clone();

    let refused = run_experiment(
        &exp,
        &plugin,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    );

    let error = refused
        .expect_err("a refused plan must not run")
        .to_string();
    assert!(
        error.contains("method step 1 starts a program of its own"),
        "{error}"
    );
    assert!(
        judging.plugin.log().is_empty(),
        "{:?}",
        judging.plugin.log()
    );
}
