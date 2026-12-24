//! A real tool policy file for tests that run `process` steps.
//!
//! The file holds one exact `allow_steps` entry for each `process` step,
//! the way `tumult tools allow-step` writes it. It allows nothing more.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tumult_core::tool_policy::{
    AllowedPlugin, AllowedRemote, AllowedStep, PolicyFile, Reader, ToolPolicy,
};
use tumult_core::types::{Experiment, Provider};

/// Every provider of `experiment`: the method, the rollbacks, the steady
/// state, the guards and the controls.
#[must_use]
pub fn providers_of(experiment: &Experiment) -> Vec<Provider> {
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| &hypothesis.probes);
    experiment
        .method
        .iter()
        .chain(&experiment.rollbacks)
        .chain(probes)
        .map(|step| step.provider.clone())
        .chain(
            experiment
                .guards
                .iter()
                .map(|guard| guard.probe.provider.clone()),
        )
        .chain(
            experiment
                .controls
                .iter()
                .map(|control| control.provider.clone()),
        )
        .collect()
}

/// Write `tools.toon` in `folder` with an exact entry for each `process`
/// step of `providers`, readable by its owner only, and return its path.
///
/// # Panics
///
/// Panics when the file can not be written.
pub fn write_tool_policy<'a>(
    folder: &Path,
    providers: impl IntoIterator<Item = &'a Provider>,
) -> PathBuf {
    let file = PolicyFile {
        allow_steps: providers
            .into_iter()
            .filter_map(AllowedStep::exactly)
            .collect(),
        ..PolicyFile::default()
    };
    let path = folder.join("tools.toon");
    write_private(&path, &file);
    path
}

/// Write `tools.toon` in `folder` with the exact `allow_remote` entry of
/// each SSH step of `providers`, as `tumult tools allow-step` writes it,
/// readable by its owner only, and return its path.
///
/// # Panics
///
/// Panics when the file can not be written.
pub fn write_remote_policy<'a>(
    folder: &Path,
    providers: impl IntoIterator<Item = &'a Provider>,
) -> PathBuf {
    let file = PolicyFile {
        allow_remote: providers
            .into_iter()
            .filter_map(tumult_core::tool_policy::AllowedRemote::exactly)
            .collect(),
        ..PolicyFile::default()
    };
    let path = folder.join("tools.toon");
    write_private(&path, &file);
    path
}

/// The tool policy of a service whose operator file is `tools.toon` in
/// `folder`, written by [`write_tool_policy`].
///
/// # Panics
///
/// Panics when the file can not be written or read back.
#[must_use]
pub fn tool_policy_allowing<'a>(
    folder: &Path,
    providers: impl IntoIterator<Item = &'a Provider>,
) -> Arc<ToolPolicy> {
    let path = write_tool_policy(folder, providers);
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("load the tool policy"))
}

/// The tool policy of a service whose operator file, `tools.toon` in
/// `folder`, allows exactly the `process` steps among `providers` and the
/// plugin folders `plugins` with the digests their trees have now.
///
/// # Panics
///
/// Panics when a tree can not be read or the file can not be written or
/// read back.
#[must_use]
pub fn tool_policy_allowing_plugins<'a>(
    folder: &Path,
    plugins: &[&Path],
    providers: impl IntoIterator<Item = &'a Provider>,
) -> Arc<ToolPolicy> {
    let path = write_tool_policy(folder, providers);
    let mut file = PolicyFile::from_bytes(&std::fs::read(&path).expect("the policy file"))
        .expect("the policy file parses");
    file.allow_plugins = plugins.iter().map(|plugin| plugin_entry(plugin)).collect();
    write_private(&path, &file);
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("load the tool policy"))
}

/// An `allow_plugins` entry for the plugin folder `folder`, with the
/// digest its tree has now.
fn plugin_entry(folder: &Path) -> AllowedPlugin {
    AllowedPlugin {
        folder: folder.to_path_buf(),
        tree_sha256: tumult_plugin::tree::folder_digest(folder).expect("the digest of the tree"),
        added_by: None,
        reason: None,
    }
}

/// The tool policy of a service whose operator file, `tools.toon` in
/// `folder`, lists the variables `env_names` and the secret folders
/// `secret_sources` it may read for a run, and the variables `step_env`
/// a step gets, and allows nothing else.
///
/// # Panics
///
/// Panics when the file can not be written or read back.
#[must_use]
pub fn tool_policy_listing(
    folder: &Path,
    env_names: &[&str],
    secret_sources: &[&Path],
    step_env: &[&str],
) -> Arc<ToolPolicy> {
    let file = PolicyFile {
        env_names: env_names.iter().map(ToString::to_string).collect(),
        secret_sources: secret_sources
            .iter()
            .map(|source| source.display().to_string())
            .collect(),
        step_env: step_env.iter().map(ToString::to_string).collect(),
        ..PolicyFile::default()
    };
    let path = folder.join("tools.toon");
    write_private(&path, &file);
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("load the tool policy"))
}

/// [`tool_policy_allowing`] the `process` steps of `experiment`.
/// A tool policy in `folder` that allows each `process` step of
/// `experiment` exactly, each entry until the day `expires` (YYYY-MM-DD).
///
/// # Panics
///
/// Panics when the policy can not be written or taken.
#[must_use]
pub fn tool_policy_expiring(
    folder: &Path,
    experiment: &Experiment,
    expires: &str,
) -> Arc<ToolPolicy> {
    let file = PolicyFile {
        allow_steps: providers_of(experiment)
            .iter()
            .filter_map(AllowedStep::exactly)
            .map(|step| AllowedStep {
                expires: Some(expires.to_string()),
                ..step
            })
            .collect(),
        ..PolicyFile::default()
    };
    let path = folder.join("tools.toon");
    write_private(&path, &file);
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("load the tool policy"))
}

#[must_use]
pub fn tool_policy_for(folder: &Path, experiment: &Experiment) -> Arc<ToolPolicy> {
    tool_policy_allowing(folder, &providers_of(experiment))
}

/// Add to `<home>/.tumult/tools.toon` an exact entry for each `process`
/// step and each SSH command of the experiments `args` name (an experiment file, or a game day
/// file and its experiments, relative to `folder`), filled in with the
/// `--var` values, the configuration and the secrets as the run fills them
/// in. This is what an admin of the test does before the command.
///
/// # Panics
///
/// Panics when the policy file can not be written.
pub fn allow_steps_named_by(home: &Path, folder: &Path, args: &[&str]) {
    let vars: HashMap<String, String> = args
        .windows(2)
        .filter(|pair| pair[0] == "--var")
        .filter_map(|pair| pair[1].split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let providers: Vec<Provider> = args
        .iter()
        .filter(|arg| Path::new(arg).extension().is_some_and(|ext| ext == "toon"))
        .flat_map(|arg| experiments_in(&folder.join(arg)))
        .filter_map(|experiment| filled_in(&experiment, &vars))
        .flat_map(|experiment| providers_of(&experiment))
        .collect();
    let entries: Vec<AllowedStep> = providers.iter().filter_map(AllowedStep::exactly).collect();
    let remotes: Vec<AllowedRemote> = providers
        .iter()
        .filter_map(AllowedRemote::exactly)
        .collect();
    if entries.is_empty() && remotes.is_empty() {
        return;
    }
    let path = home.join(".tumult").join("tools.toon");
    let mut file = std::fs::read(&path)
        .ok()
        .and_then(|bytes| PolicyFile::from_bytes(&bytes).ok())
        .unwrap_or_default();
    for entry in entries {
        if !file.allow_steps.contains(&entry) {
            file.allow_steps.push(entry);
        }
    }
    for entry in remotes {
        if !file.allow_remote.contains(&entry) {
            file.allow_remote.push(entry);
        }
    }
    write_private(&path, &file);
}

/// Add to `<home>/.tumult/tools.toon` an `allow_plugins` entry for each
/// plugin folder of `folders`, with the digest its tree has now, the way
/// `tumult tools allow-plugin` writes it. This is what an admin of the test
/// does before the command.
///
/// # Panics
///
/// Panics when a tree can not be read or the policy file can not be
/// written.
pub fn allow_plugin_folders(home: &Path, folders: &[&Path]) {
    let path = home.join(".tumult").join("tools.toon");
    let mut file = std::fs::read(&path)
        .ok()
        .and_then(|bytes| PolicyFile::from_bytes(&bytes).ok())
        .unwrap_or_default();
    for folder in folders {
        file.allow_plugins.retain(|entry| entry.folder != *folder);
        file.allow_plugins.push(plugin_entry(folder));
    }
    write_private(&path, &file);
}

/// Each plugin folder in `folder`: each folder in it with a `plugin.toon`.
///
/// # Panics
///
/// Panics when `folder` can not be read.
#[must_use]
pub fn plugin_folders_in(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("the folder of the plugins")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("plugin.toon").is_file())
        .collect();
    found.sort();
    found
}

/// Counts the writes of this process: each has a file of its own.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Write `file` at `path`, readable by its owner only. The new file takes
/// the place of the old one whole: a server may read it at any moment.
fn write_private(path: &Path, file: &PolicyFile) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the folder of the tool policy");
    }
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let next = path.with_extension(format!("{}-{write}.new", std::process::id()));
    std::fs::write(&next, file.to_toon().expect("the tool policy as TOON"))
        .expect("write the tool policy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o600))
            .expect("the mode of the tool policy");
    }
    std::fs::rename(&next, path).expect("put the tool policy in its place");
}

/// The experiment at `path`, or each experiment of the game day at
/// `path`; none when it is neither.
fn experiments_in(path: &Path) -> Vec<Experiment> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    if let Ok(experiment) = tumult_core::engine::parse_experiment(&text) {
        return vec![experiment];
    }
    let Ok(gameday) = tumult_core::toon::read_plan::<tumult_core::types::GameDay>(&text) else {
        return Vec::new();
    };
    let folder = path.parent().unwrap_or(Path::new("."));
    gameday
        .experiments
        .iter()
        .filter_map(|entry| std::fs::read_to_string(folder.join(&entry.path)).ok())
        .filter_map(|text| tumult_core::engine::parse_experiment(&text).ok())
        .collect()
}

/// `experiment` with `vars`, its configuration and its secrets filled in;
/// `None` when a value is missing, for the run to say so.
fn filled_in(experiment: &Experiment, vars: &HashMap<String, String>) -> Option<Experiment> {
    let config = tumult_core::engine::resolve_config(&experiment.configuration).unwrap_or_default();
    let secrets = tumult_core::engine::resolve_secrets(&experiment.secrets)
        .map(|resolved| tumult_core::engine::flatten_secrets(&resolved))
        .unwrap_or_default();
    tumult_core::engine::fill_in(experiment.clone(), vars, &config, &secrets).ok()
}

/// The name of a folder whose files [`allow_steps_in_folder`] leaves out.
pub const UNLISTED: &str = "unlisted";

/// Add to `<home>/.tumult/tools.toon` an exact entry for each `process`
/// step and each SSH command of every experiment and game day file under
/// `folder`, filled in as a run fills it in. A folder that is not there has
/// none. A folder named [`UNLISTED`] is left out: it holds the files of a
/// test whose steps the admin has not seen.
///
/// # Panics
///
/// Panics when the policy file can not be written.
pub fn allow_steps_in_folder(home: &Path, folder: &Path) {
    let mut files = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != UNLISTED) {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "toon") {
                files.push(path.to_string_lossy().into_owned());
            }
        }
    }
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    allow_steps_named_by(home, Path::new(""), &names);
}

/// A tool policy that allows each `process` step and each SSH command of
/// every experiment and game day file under `folder`, as
/// [`allow_steps_in_folder`] writes it, and nothing else.
///
/// # Panics
///
/// Panics when the policy can not be written or taken.
#[must_use]
pub fn tool_policy_for_folder(folder: &Path) -> Arc<ToolPolicy> {
    let home = tempfile::tempdir().expect("a home for the policy");
    allow_steps_in_folder(home.path(), folder);
    let file = home.path().join(".tumult").join("tools.toon");
    let reader = Reader::Service {
        operator: file.exists().then_some(file),
    };
    Arc::new(ToolPolicy::load(&reader).expect("the policy of the test"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server reads the policy file while the next request of the test
    /// writes it again.
    #[test]
    fn a_policy_that_is_written_again_is_never_seen_half_written() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("tools.toon");
        let step = Provider::Process {
            path: "echo".into(),
            arguments: vec!["hello".into()],
            env: HashMap::new(),
            timeout_s: None,
        };
        let file = PolicyFile {
            allow_steps: AllowedStep::exactly(&step).into_iter().collect(),
            ..PolicyFile::default()
        };
        let whole = file.to_toon().unwrap();
        assert!(whole.contains("hello"), "{whole}");
        write_private(&path, &file);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                for _ in 0..2_000 {
                    write_private(&path, &file);
                }
            });
            while !writer.is_finished() {
                let seen = std::fs::read_to_string(&path).ok();
                assert_eq!(seen.as_deref(), Some(whole.as_str()));
            }
        });
    }
}
