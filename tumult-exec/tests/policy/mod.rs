//! Tool policies for the tests: a real policy file, in a folder of its
//! own, with an exact entry for each `process` step a test runs.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use tumult_core::tool_policy::{AllowedStep, PolicyFile, Reader, ToolPolicy};
use tumult_core::types::{Activity, Experiment, Provider};
use tumult_exec::ProviderExecutor;

/// The policy whose file allows exactly the `process` steps among
/// `providers`. Its bundled plugin folders are those of
/// `TUMULT_PLUGIN_PATH`, as the test set it.
pub fn allowing_providers<'a>(
    providers: impl IntoIterator<Item = &'a Provider>,
) -> Arc<ToolPolicy> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("tools.toon");
    let file = PolicyFile {
        allow_steps: providers
            .into_iter()
            .filter_map(AllowedStep::exactly)
            .collect(),
        ..PolicyFile::default()
    };
    std::fs::write(&path, file.to_toon().expect("the policy as TOON")).expect("the policy file");
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("the policy"))
}

/// The policy whose file allows exactly the `process` steps of `steps`.
pub fn allowing(steps: &[&Activity]) -> Arc<ToolPolicy> {
    allowing_providers(steps.iter().map(|step| &step.provider))
}

/// Every provider of `experiment`: its steps, rollbacks, probes, guards
/// and controls.
pub fn providers_of(experiment: &Experiment) -> Vec<&Provider> {
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| &hypothesis.probes);
    let activities = experiment
        .method
        .iter()
        .chain(&experiment.rollbacks)
        .chain(probes)
        .map(|activity| &activity.provider);
    let guards = experiment.guards.iter().map(|guard| &guard.probe.provider);
    let controls = experiment.controls.iter().map(|control| &control.provider);
    activities.chain(guards).chain(controls).collect()
}

/// An executor whose policy allows exactly the `process` steps of `steps`.
pub fn executor(steps: &[&Activity]) -> ProviderExecutor {
    ProviderExecutor::new(allowing(steps), HashMap::new())
}

/// An executor whose policy allows exactly the `process` steps of
/// `experiment`.
pub fn experiment_executor(experiment: &Experiment) -> ProviderExecutor {
    ProviderExecutor::new(allowing_providers(providers_of(experiment)), HashMap::new())
}
