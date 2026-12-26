//! Tool policies for the tests: a real policy file, in a folder of its
//! own, with an exact entry for each `process` step a test runs.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use tumult_core::tool_policy::{AllowedPlugin, AllowedStep, PolicyFile, Reader, ToolPolicy};
use tumult_core::types::{Activity, Experiment, Provider};
use tumult_exec::ProviderExecutor;

/// The policy whose file allows exactly the `process` steps among
/// `providers`.
pub fn allowing_providers<'a>(
    providers: impl IntoIterator<Item = &'a Provider>,
) -> Arc<ToolPolicy> {
    allowing_with_plugins(&[], providers)
}

/// An `allow_plugins` entry for the plugin folder `folder`, with the digest
/// its tree has now, as `tumult tools allow-plugin` writes it.
pub fn plugin_entry(folder: &Path) -> AllowedPlugin {
    AllowedPlugin {
        folder: folder.to_path_buf(),
        tree_sha256: tumult_plugin::tree::folder_digest(folder).expect("the digest of the tree"),
        added_by: None,
        reason: None,
    }
}

/// The policy whose file allows the plugin folders `folders`, with the
/// digests their trees have now, exactly the `process` steps among
/// `providers`, and each script and native function among them, as the operator of a
/// service lists the functions a run may start.
pub fn allowing_with_plugins<'a>(
    folders: &[&Path],
    providers: impl IntoIterator<Item = &'a Provider>,
) -> Arc<ToolPolicy> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("tools.toon");
    let providers: Vec<&Provider> = providers.into_iter().collect();
    let mut functions: Vec<String> = providers
        .iter()
        .filter_map(|provider| match provider {
            Provider::Script {
                plugin, function, ..
            }
            | Provider::Native {
                plugin, function, ..
            } => Some(format!("{plugin}/{function}")),
            Provider::Process { .. } => None,
        })
        .collect();
    functions.sort();
    functions.dedup();
    let file = PolicyFile {
        allow_steps: providers
            .iter()
            .copied()
            .filter_map(AllowedStep::exactly)
            .collect(),
        service_functions: functions,
        allow_plugins: folders.iter().map(|folder| plugin_entry(folder)).collect(),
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

/// An executor whose policy allows the plugin folders `folders` as they
/// are now, and exactly the `process` steps of `steps`.
pub fn executor_with_plugins(folders: &[&Path], steps: &[&Activity]) -> ProviderExecutor {
    ProviderExecutor::new(
        allowing_with_plugins(folders, steps.iter().map(|step| &step.provider)),
        HashMap::new(),
    )
}

/// An executor whose policy allows exactly the `process` steps of
/// `experiment`.
pub fn experiment_executor(experiment: &Experiment) -> ProviderExecutor {
    ProviderExecutor::new(allowing_providers(providers_of(experiment)), HashMap::new())
}

/// The policy of the file `file`, in a folder of its own.
pub fn of_file(file: &PolicyFile) -> Arc<ToolPolicy> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("tools.toon");
    std::fs::write(&path, file.to_toon().expect("the policy as TOON")).expect("the policy file");
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("the policy"))
}
