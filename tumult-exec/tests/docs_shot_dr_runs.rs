//! The DR runs of the docs pictures, run by the real runner and the real
//! provider: each step is a function of tumult-rehearsal, in the folder of
//! the run. The pictures show three verdicts of `config-service`: a
//! restore that lost about two seconds of markers, a zone loss that does
//! not recover while the run watches, and a replica stop with no outage.
#![cfg(target_os = "linux")]

mod policy;

use std::path::PathBuf;
use std::sync::Arc;

use tumult_core::controls::{ControlRegistry, ProviderControl};
use tumult_core::engine::{parse_experiment, validate_experiment};
use tumult_core::runner::{
    run_experiment_with_sampling, ActivityExecutor, RunConfig, SamplingConfig,
};
use tumult_core::types::{Journal, Provider};

fn shot(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace")
        .join("scripts/docs-shots/experiments")
        .join(format!("{name}.toon"))
}

/// Run the file as it ships, as `tumult run` does: its controls share the
/// executor of the run.
fn run(name: &str) -> Journal {
    let text = std::fs::read_to_string(shot(name)).expect("read the file");
    let experiment = parse_experiment(&text).expect("parse the file");
    validate_experiment(&experiment).expect("validate the file");
    let process: Vec<&str> = experiment
        .method
        .iter()
        .filter(|step| matches!(step.provider, Provider::Process { .. }))
        .map(|step| step.name.as_str())
        .collect();
    assert!(process.is_empty(), "{name} runs a program: {process:?}");
    let executor: Arc<dyn ActivityExecutor> = Arc::new(policy::experiment_executor(&experiment));
    let mut controls = ControlRegistry::new();
    for control in &experiment.controls {
        controls.register(Box::new(ProviderControl::new(
            control.clone(),
            executor.clone(),
        )));
    }
    run_experiment_with_sampling(
        &experiment,
        &executor,
        &Arc::new(controls),
        &RunConfig::without_policy_file(),
        &SamplingConfig::default(),
    )
    .expect("the run starts")
}

#[test]
fn the_restore_recovers_and_measures_the_seconds_of_markers_it_lost() {
    let journal = run("dr-config-restore");

    let outcome = journal.objectives.expect("the objectives");
    let lost = outcome.rpo_measured_s.expect("the RPO is measured");
    // Four markers 500 ms apart after the backup: the newest is 1.5 s to
    // 2.5 s after the last one the backup kept.
    assert!((1.0..=2.6).contains(&lost), "{lost}");
    assert!(outcome.rto_measured_s.is_some(), "the store came back");
    let rpo = outcome
        .verdicts
        .iter()
        .find(|verdict| verdict.nfr_id == "rpo")
        .expect("the rpo verdict");
    assert_eq!(serde_json::json!(rpo.state), "met");
}

#[test]
fn the_zone_loss_does_not_recover_while_the_run_watches() {
    let journal = run("dr-config-zone-loss");

    let outcome = journal.objectives.expect("the objectives");
    assert!(outcome.rto_measured_s.is_none(), "{outcome:?}");
    assert_eq!(journal.rollback_results.len(), 1);
    assert_eq!(
        serde_json::json!(journal.rollback_results[0].status),
        "succeeded"
    );
}

#[test]
fn the_replica_stop_sees_no_outage() {
    let journal = run("dr-config-replica-kill");

    assert_eq!(serde_json::json!(journal.status), "completed");
    let outcome = journal.objectives.expect("the objectives");
    assert!(outcome.rto_measured_s.is_none(), "{outcome:?}");
}
