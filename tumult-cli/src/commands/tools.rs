//! `tumult tools`: what an admin lets an experiment run.

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use tumult_core::engine::{fill_in, flatten_secrets, resolve_config, resolve_secrets};
use tumult_core::tool_policy::{AllowedStep, PolicyFile, Reader};
use tumult_core::types::{Experiment, Provider};

/// Write the exact `allow_steps` entry of each `process` step named
/// `activity` in the experiment at `experiment_path`, with the `--var`
/// values `vars` filled in, to the policy file at `policy`, else to the one
/// the CLI reads, else to `~/.tumult/tools.toon`. An entry that is there
/// already is kept as it is.
///
/// # Errors
///
/// Returns an error when the experiment can not be read, no `process` step
/// has the name, a step still holds a placeholder, or the policy file can
/// not be read or written.
pub fn cmd_tools_allow_step<S: BuildHasher>(
    experiment_path: &Path,
    activity: &str,
    vars: &HashMap<String, String, S>,
    reason: Option<&str>,
    policy: Option<&Path>,
) -> Result<()> {
    let experiment = super::read_experiment(experiment_path)?;
    refuse_a_secret_in(&experiment, activity)?;
    // The values as the run fills them in. The step holds no secret, so
    // none goes in the policy file.
    let config = resolve_config(&experiment.configuration)?;
    let secrets = flatten_secrets(&resolve_secrets(&experiment.secrets)?);
    // A placeholder that nothing fills is refused here, as the run refuses
    // it; without a source of values, the run leaves it for the shell.
    let filled = fill_in(experiment, vars, &config, &secrets)?;
    let steps = process_steps_named(&filled, activity)?;
    let path = match policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    let mut file = read_policy_file(&path)?;
    let added_by = std::env::var("USER").ok().filter(|user| !user.is_empty());
    let before = file.allow_steps.len();
    for step in steps {
        let Some(entry) = AllowedStep::exactly(step) else {
            continue;
        };
        if file.allow_steps.iter().any(|old| same_command(old, &entry)) {
            continue;
        }
        file.allow_steps.push(AllowedStep {
            added_by: added_by.clone(),
            reason: reason.map(str::to_string),
            ..entry
        });
    }
    if file.allow_steps.len() == before {
        crate::outln!(
            "The tool policy {} allows activity '{activity}' already.",
            path.display()
        );
        return Ok(());
    }
    write_policy_file(&path, &file)?;
    crate::outln!(
        "The tool policy {} now allows activity '{activity}' of {}.",
        path.display(),
        experiment_path.display()
    );
    Ok(())
}

/// Refuse a step named `name` whose command holds a secret placeholder:
/// its value would be kept in the policy file. The step reads the secret
/// from its `TUMULT_SECRET_*` environment variable instead.
fn refuse_a_secret_in(experiment: &Experiment, name: &str) -> Result<()> {
    let Ok(steps) = process_steps_named(experiment, name) else {
        return Ok(());
    };
    let holds_a_secret = steps.iter().any(|step| {
        placeholders_in(step)
            .iter()
            .any(|placeholder| placeholder.starts_with("${secrets."))
    });
    if holds_a_secret {
        bail!(
            "'{name}' holds a secret in its command, which a policy file must not keep: \
             read the secret from its TUMULT_SECRET_* environment variable"
        );
    }
    Ok(())
}

/// Every `process` step of `experiment` named `name`: an activity, the
/// probe of a guard, or a control.
fn process_steps_named<'a>(experiment: &'a Experiment, name: &str) -> Result<Vec<&'a Provider>> {
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| &hypothesis.probes);
    let activities = experiment
        .method
        .iter()
        .chain(&experiment.rollbacks)
        .chain(probes)
        .filter(|step| step.name == name)
        .map(|step| &step.provider);
    let guards = experiment
        .guards
        .iter()
        .filter(|guard| guard.name == name || guard.probe.name == name)
        .map(|guard| &guard.probe.provider);
    let controls = experiment
        .controls
        .iter()
        .filter(|control| control.name == name)
        .map(|control| &control.provider);
    let named: Vec<&Provider> = activities.chain(guards).chain(controls).collect();
    if named.is_empty() {
        bail!("the experiment has no step named '{name}'");
    }
    let steps: Vec<&Provider> = named
        .into_iter()
        .filter(|provider| matches!(provider, Provider::Process { .. }))
        .collect();
    if steps.is_empty() {
        bail!("'{name}' is not a process step: a tool Tumult provides needs no entry");
    }
    Ok(steps)
}

/// Each `${...}` in the program, the arguments or the environment of a
/// `process` step.
fn placeholders_in(provider: &Provider) -> Vec<String> {
    let Provider::Process {
        path,
        arguments,
        env,
        ..
    } = provider
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for text in std::iter::once(path).chain(arguments).chain(env.values()) {
        let mut rest = text.as_str();
        while let Some(start) = rest.find("${") {
            let end = rest[start..]
                .find('}')
                .map_or(rest.len(), |end| start + end + 1);
            found.push(rest[start..end].to_string());
            rest = &rest[end..];
        }
    }
    found
}

/// Whether two entries name the same command.
fn same_command(old: &AllowedStep, new: &AllowedStep) -> bool {
    old.program == new.program && old.arguments == new.arguments && old.env == new.env
}

/// The policy file the CLI reads, else the one in the home folder.
fn policy_to_write() -> Result<PathBuf> {
    let candidates = Reader::Cli.candidates()?;
    if let Some(found) = candidates
        .iter()
        .find(|path| std::fs::symlink_metadata(path).is_ok())
    {
        return Ok(found.clone());
    }
    candidates
        .last()
        .filter(|_| candidates.len() > 1)
        .cloned()
        .context("no home folder for the tool policy: give the file with --policy")
}

/// The policy file at `path`, or an empty one when there is none.
fn read_policy_file(path: &Path) -> Result<PolicyFile> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(PolicyFile::default());
        }
        Err(error) => {
            return Err(error).with_context(|| format!("can not read {}", path.display()));
        }
    };
    PolicyFile::from_bytes(&bytes)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("the tool policy {} is not valid", path.display()))
}

/// Write `file` to `path`, readable and writable by its owner only. The
/// new file replaces the old one in one step.
fn write_policy_file(path: &Path, file: &PolicyFile) -> Result<()> {
    let text = file.to_toon().map_err(anyhow::Error::msg)?;
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("can not make {}", folder.display()))?;
    }
    let next = path.with_extension("toon.next");
    write_private(&next, &text).with_context(|| format!("can not write {}", next.display()))?;
    std::fs::rename(&next, path).with_context(|| format!("can not write {}", path.display()))
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let _ = std::fs::remove_file(path);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}
