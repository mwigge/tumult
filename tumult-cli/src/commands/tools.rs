//! `tumult tools`: what an admin lets an experiment run.

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use tumult_core::engine::{fill_in, flatten_secrets, resolve_config, resolve_secrets};
use tumult_core::tool_policy::{AllowedRemote, AllowedStep, PolicyFile, Reader};
use tumult_core::types::{ConfigValue, Experiment, Provider};

/// How `tumult tools allow-step` writes its entries.
#[derive(Debug, Default)]
pub struct AllowStepOptions<'a> {
    /// Why the step is allowed; the entry keeps it.
    pub reason: Option<&'a str>,
    /// The policy file to write, else the one the CLI reads, else
    /// `~/.tumult/tools.toon`.
    pub policy: Option<&'a Path>,
    /// Keep in clear a value that comes from the environment or `--var`.
    pub store_values_in_clear: bool,
}

/// Write the exact entry of each `process` step and SSH command named
/// `activity` in the experiment at `experiment_path`, with the `--var`
/// values `vars` filled in, to the policy file of `options`. An entry that
/// is there already is kept as it is.
///
/// # Errors
///
/// Returns an error when the experiment can not be read, no such step has
/// the name, a step holds a secret or a placeholder, a step takes a value
/// from the environment or `--var` and `options` does not keep it in clear,
/// or the policy file can not be read or written as it was.
pub fn cmd_tools_allow_step<S: BuildHasher>(
    experiment_path: &Path,
    activity: &str,
    vars: &HashMap<String, String, S>,
    options: &AllowStepOptions<'_>,
) -> Result<()> {
    let experiment = super::read_experiment(experiment_path)?;
    refuse_a_secret_in(&experiment, activity)?;
    if !options.store_values_in_clear {
        refuse_values_from_outside(&experiment, activity, vars)?;
    }
    // The values as the run fills them in. The step holds no secret, so
    // none goes in the policy file.
    let config = resolve_config(&experiment.configuration)?;
    let secrets = flatten_secrets(&resolve_secrets(&experiment.secrets)?);
    // A placeholder that nothing fills is refused here, as the run refuses
    // it; without a source of values, the run leaves it for the shell.
    let filled = fill_in(experiment, vars, &config, &secrets)?;
    let steps = steps_named(&filled, activity)?;
    let path = match options.policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    let mut file = read_policy_file(&path)?;
    let added_by = std::env::var("USER").ok().filter(|user| !user.is_empty());
    let before = file.allow_steps.len() + file.allow_remote.len();
    for step in steps {
        add_entry(&mut file, step, added_by.as_ref(), options.reason)?;
    }
    if file.allow_steps.len() + file.allow_remote.len() == before {
        crate::outln!(
            "The tool policy {} allows activity '{activity}' already.",
            path.display()
        );
        return Ok(());
    }
    let made = write_policy_file(&path, &file)?;
    crate::outln!(
        "The tool policy {} now allows activity '{activity}' of {}.",
        path.display(),
        experiment_path.display()
    );
    if let Some(made) = made {
        crate::outln!("{made}");
    }
    Ok(())
}

/// Add the exact entry of `step` to `file`, unless an entry names the same
/// command already.
fn add_entry(
    file: &mut PolicyFile,
    step: &Provider,
    added_by: Option<&String>,
    reason: Option<&str>,
) -> Result<()> {
    if let Some(entry) = AllowedStep::exactly(step) {
        if !file.allow_steps.iter().any(|old| same_command(old, &entry)) {
            file.allow_steps.push(AllowedStep {
                added_by: added_by.cloned(),
                reason: reason.map(str::to_string),
                ..entry
            });
        }
        return Ok(());
    }
    let entry = AllowedRemote::exactly(step)
        .context("the SSH command needs a host, a user and a command the plugin takes")?;
    if !file.allow_remote.iter().any(|old| same_remote(old, &entry)) {
        file.allow_remote.push(AllowedRemote {
            added_by: added_by.cloned(),
            reason: reason.map(str::to_string),
            ..entry
        });
    }
    Ok(())
}

/// Refuse a step named `name` that takes a value from the environment (a
/// configuration value of type env) or from `--var`: the policy file would
/// keep it in clear. The refusal names the key, never the value.
fn refuse_values_from_outside<S: BuildHasher>(
    experiment: &Experiment,
    name: &str,
    vars: &HashMap<String, String, S>,
) -> Result<()> {
    let Ok(steps) = steps_named(experiment, name) else {
        return Ok(());
    };
    let mut keys: Vec<String> = Vec::new();
    for text in steps.iter().flat_map(|step| texts_of(step)) {
        for placeholder in placeholders(text) {
            let key = if vars.contains_key(placeholder) {
                format!("--var '{placeholder}'")
            } else if let Some(Some(ConfigValue::Env { .. })) = placeholder
                .strip_prefix("config.")
                .map(|key| experiment.configuration.get(key))
            {
                format!("config key '{}'", &placeholder["config.".len()..])
            } else {
                continue;
            };
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    if keys.is_empty() {
        return Ok(());
    }
    bail!(
        "'{name}' takes {} from outside the experiment; the policy file would keep the value \
         in clear. Pass --store-values-in-clear to keep it there",
        keys.join(" and ")
    )
}

/// The names of the `${...}` placeholders of `text`, as the run reads
/// them: `$${...}` is no placeholder.
fn placeholders(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let escaped = rest[..at].ends_with('$');
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else {
            break;
        };
        if !escaped {
            names.push(&after[..end]);
        }
        rest = &after[end + 1..];
    }
    names
}

/// The text values of a `process` step or an SSH command: what the run
/// fills in.
fn texts_of(provider: &Provider) -> Vec<&str> {
    match provider {
        Provider::Process {
            path,
            arguments,
            env,
            ..
        } => std::iter::once(path)
            .chain(arguments)
            .chain(env.values())
            .map(String::as_str)
            .collect(),
        Provider::Native { arguments, .. } => arguments
            .values()
            .filter_map(serde_json::Value::as_str)
            .collect(),
        Provider::Script { .. } => Vec::new(),
    }
}

/// Refuse a step named `name` whose command holds a secret placeholder:
/// its value would be kept in the policy file. The step reads the secret
/// from its `TUMULT_SECRET_*` environment variable instead.
fn refuse_a_secret_in(experiment: &Experiment, name: &str) -> Result<()> {
    let Ok(steps) = steps_named(experiment, name) else {
        return Ok(());
    };
    if steps.iter().any(|step| holds_a_secret(step)) {
        bail!(
            "'{name}' holds a secret in its command, which a policy file must not keep: \
             read the secret from its TUMULT_SECRET_* environment variable"
        );
    }
    Ok(())
}

/// Every `process` step and SSH command of `experiment` named `name`: an
/// activity, the probe of a guard, or a control.
fn steps_named<'a>(experiment: &'a Experiment, name: &str) -> Result<Vec<&'a Provider>> {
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
        .filter(|provider| needs_an_entry(provider))
        .collect();
    if steps.is_empty() {
        bail!(
            "'{name}' is not a process step or an SSH command: a tool Tumult provides needs no \
             entry"
        );
    }
    Ok(steps)
}

/// Whether `provider` runs only under an entry of the admin: a `process`
/// step or an SSH command.
fn needs_an_entry(provider: &Provider) -> bool {
    match provider {
        Provider::Process { .. } => true,
        Provider::Native {
            plugin, function, ..
        } => plugin == "tumult-ssh" && function == "execute",
        Provider::Script { .. } => false,
    }
}

/// Whether a text value of a `process` step or an SSH command holds a
/// `${secrets.*}` placeholder.
fn holds_a_secret(provider: &Provider) -> bool {
    texts_of(provider)
        .iter()
        .any(|text| text.contains("${secrets."))
}

/// Whether two entries name the same command.
fn same_command(old: &AllowedStep, new: &AllowedStep) -> bool {
    old.program == new.program && old.arguments == new.arguments && old.env == new.env
}

/// Whether two entries name the same SSH command.
fn same_remote(old: &AllowedRemote, new: &AllowedRemote) -> bool {
    AllowedRemote {
        added_by: None,
        reason: None,
        ..old.clone()
    } == *new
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
    let system = tumult_core::tool_policy::system_policy();
    candidates
        .into_iter()
        .rfind(|path| Some(path) != system.as_ref())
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

/// Write `file` to `path` in one step. A file that is there keeps its
/// mode and its owner. A new file in the home is the user's own, mode
/// 0600; a new system file is readable by all, mode 0644, and the line
/// returned says so. A new file elsewhere is mode 0600.
fn write_policy_file(path: &Path, file: &PolicyFile) -> Result<Option<String>> {
    let text = file.to_toon().map_err(anyhow::Error::msg)?;
    // A link is written at the file it leads to.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let was = std::fs::metadata(&path).ok();
    let system = tumult_core::tool_policy::system_policy().is_some_and(|system| system == path);
    if was.is_none() && !system {
        refuse_a_home_of_another_user(&path)?;
    }
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("can not make {}", folder.display()))?;
    }
    let mode = match (&was, system) {
        (Some(was), _) => mode_of(was),
        (None, true) => 0o644,
        (None, false) => 0o600,
    };
    let next = path.with_extension("toon.next");
    let written = write_new(&next, &text, mode)
        .with_context(|| format!("can not write {}", next.display()))
        .and_then(|written| keep_owner(&path, &written, was.as_ref()));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&next);
        return Err(error);
    }
    std::fs::rename(&next, &path).with_context(|| format!("can not write {}", path.display()))?;
    Ok((was.is_none() && system).then(|| {
        format!(
            "{} is a new system file, readable by all (mode 0644), owned by the user that ran \
             this command (uid {}).",
            path.display(),
            reader_uid()
        )
    }))
}

/// The permission bits of a file.
fn mode_of(metadata: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o7777
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0o600
    }
}

/// The user that runs the command.
#[cfg(unix)]
fn reader_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and can not fail.
    unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
fn reader_uid() -> u32 {
    0
}

/// Refuse to make a policy file in a home folder of another user: the
/// file would belong to the user that runs the command, not to the user
/// of the home.
fn refuse_a_home_of_another_user(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else {
            return Ok(());
        };
        let home = PathBuf::from(home);
        if !path.starts_with(&home) {
            return Ok(());
        }
        let owner = std::fs::metadata(&home)
            .with_context(|| format!("can not look at the home folder {}", home.display()))?
            .uid();
        if owner != reader_uid() {
            bail!(
                "the home folder {} belongs to another user: a policy file made there would not \
                 be theirs. Run the command as that user, or give the file with --policy",
                home.display()
            );
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Give the new file `written` the owner and group of the file `was` at
/// `path` replaces.
fn keep_owner(path: &Path, written: &std::fs::File, was: Option<&std::fs::Metadata>) -> Result<()> {
    #[cfg(unix)]
    if let Some(was) = was {
        use std::os::unix::fs::MetadataExt as _;
        let now = written.metadata()?;
        if (now.uid(), now.gid()) != (was.uid(), was.gid()) {
            std::os::unix::fs::fchown(written, Some(was.uid()), Some(was.gid())).with_context(
                || {
                    format!(
                        "can not keep the owner of {}: run the command as its owner",
                        path.display()
                    )
                },
            )?;
        }
    }
    #[cfg(not(unix))]
    let _ = (path, written, was);
    Ok(())
}

/// Write `text` to a new file at `path` with the mode `mode` on unix, and
/// give the open file.
fn write_new(path: &Path, text: &str, mode: u32) -> std::io::Result<std::fs::File> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // A file left by an earlier write goes first; `create_new` refuses one
    // that stays.
    let _ = std::fs::remove_file(path);
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(file)
}
