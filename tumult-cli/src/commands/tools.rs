//! `tumult tools`: what an admin lets an experiment run.

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use tumult_core::engine::{fill_in, flatten_secrets, resolve_config, resolve_secrets};
use tumult_core::tool_policy::{
    guard_place, read_policy_bytes, sets_a_control_variable, AllowedRemote, AllowedStep,
    PolicyFile, Reader, Rule,
};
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
    refuse_values_from_outside(&experiment, activity, vars, options.store_values_in_clear)?;
    // The values as the run fills them in. No secret is among them in the
    // step, so none goes in the policy file.
    let config = resolve_config(&experiment.configuration)?;
    let secrets = flatten_secrets(&resolve_secrets(&experiment.secrets)?);
    // A placeholder that nothing fills is refused here, as the run refuses
    // it; without a source of values, the run leaves it for the shell.
    let filled = fill_in(experiment, vars, &config, &secrets)?;
    let steps = steps_named(&filled, activity)?;
    if steps.iter().any(|step| sets_a_control_variable(step)) {
        bail!("'{activity}' is refused: {}", Rule::ControlVariableSet);
    }
    let path = match options.policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    let added_by = std::env::var("USER").ok().filter(|user| !user.is_empty());
    let written = update_policy_file(&path, |file| {
        let before = file.allow_steps.len() + file.allow_remote.len();
        for step in &steps {
            add_entry(file, step, added_by.as_ref(), options.reason)?;
        }
        Ok(file.allow_steps.len() + file.allow_remote.len() != before)
    })?;
    let made = match written {
        Written::Unchanged => {
            crate::outln!(
                "The tool policy {} allows activity '{activity}' already.",
                path.display()
            );
            return Ok(());
        }
        Written::Changed { new_system_file } => new_system_file,
    };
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

/// Where a value the run fills in comes from.
enum Origin {
    /// A secret: never kept in a policy file.
    Secret,
    /// The environment or `--var`, named for the person.
    Outside(String),
}

/// A mark for each value from outside the experiment, to find where the
/// run puts it.
#[derive(Default)]
struct Marks {
    origins: Vec<Origin>,
}

impl Marks {
    /// A new mark for a value of `origin`. No mark is the start of another.
    fn mark(&mut self, origin: Origin) -> String {
        self.origins.push(origin);
        format!("@@tumult-value-{}@@", self.origins.len())
    }

    /// The origins whose mark `text` holds.
    fn found_in<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a Origin> + 'a {
        self.origins
            .iter()
            .enumerate()
            .filter(move |(at, _)| text.contains(&format!("@@tumult-value-{}@@", at + 1)))
            .map(|(_, origin)| origin)
    }
}

/// Refuse a step named `name` that would keep in its entry a secret, or a
/// value from the environment (a configuration value of type env) or from
/// `--var` unless `keep_outside`. The run fills in the experiment as
/// written, with a mark for each such value; any text of the step that
/// holds a mark (a program, an argument, a name or a value of its
/// environment, a field of an SSH command) would keep it. The refusal
/// names the key, never the value.
fn refuse_values_from_outside<S: BuildHasher>(
    experiment: &Experiment,
    name: &str,
    vars: &HashMap<String, String, S>,
    keep_outside: bool,
) -> Result<()> {
    let mut marks = Marks::default();
    let marked_vars: HashMap<String, String> = vars
        .keys()
        .map(|key| {
            (
                key.clone(),
                marks.mark(Origin::Outside(format!("--var '{key}'"))),
            )
        })
        .collect();
    let marked_config: HashMap<String, String> = experiment
        .configuration
        .iter()
        .map(|(key, value)| {
            let value = match value {
                ConfigValue::Inline { value } => value.clone(),
                ConfigValue::Env { .. } => {
                    marks.mark(Origin::Outside(format!("config key '{key}'")))
                }
            };
            (key.clone(), value)
        })
        .collect();
    let marked_secrets: HashMap<String, String> = experiment
        .secrets
        .iter()
        .flat_map(|(group, entries)| entries.keys().map(move |key| format!("{group}.{key}")))
        .map(|key| (key, marks.mark(Origin::Secret)))
        .collect();
    let marked = fill_in(
        experiment.clone(),
        &marked_vars,
        &marked_config,
        &marked_secrets,
    )?;
    // A step that is not there is named by the pass with the values.
    let Ok(steps) = steps_named(&marked, name) else {
        return Ok(());
    };
    let text = serde_json::to_string(&steps)?;
    let mut keys: Vec<&str> = Vec::new();
    for origin in marks.found_in(&text) {
        match origin {
            Origin::Secret => bail!(
                "'{name}' holds a secret in its command, which a policy file must not keep: \
                 read the secret from its TUMULT_SECRET_* environment variable"
            ),
            Origin::Outside(key) if !keys.contains(&key.as_str()) => keys.push(key),
            Origin::Outside(_) => {}
        }
    }
    if keys.is_empty() || keep_outside {
        return Ok(());
    }
    bail!(
        "'{name}' takes {} from outside the experiment; the policy file would keep the value \
         in clear. Pass --store-values-in-clear to keep it there",
        keys.join(" and ")
    )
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

/// What [`update_policy_file`] did.
enum Written {
    /// The change changed nothing; the file is as it was.
    Unchanged,
    /// The file was written; the line that says a new system file was
    /// made, if it was.
    Changed { new_system_file: Option<String> },
}

/// Change the policy file at `path` with `change`, under the lock beside
/// it, in one step.
///
/// The file is read with the checks of the loader. A link is followed
/// only when the user that runs the command owns it and the file it leads
/// to. A file that is there keeps its mode and its owner. A new file is
/// made only where the closest folder that is there belongs to that user;
/// a new system file is readable by all, mode 0644, any other mode 0600.
fn update_policy_file(
    path: &Path,
    change: impl FnOnce(&mut PolicyFile) -> Result<bool>,
) -> Result<Written> {
    let target = writable_target(path)?;
    let system = tumult_core::tool_policy::system_policy().is_some_and(|system| system == target);
    if std::fs::symlink_metadata(&target).is_err() {
        refuse_a_folder_of_another_user(&target)?;
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("can not make {}", folder.display()))?;
        }
        guard_place(&target).map_err(anyhow::Error::msg)?;
    }
    let lock = lock_beside(&target)?;
    let bytes = read_policy_bytes(&target).map_err(anyhow::Error::msg)?;
    let was = bytes
        .as_ref()
        .map(|_| std::fs::metadata(&target))
        .transpose()?;
    let mut file = match &bytes {
        Some(bytes) => PolicyFile::from_bytes(bytes)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("the tool policy {} is not valid", target.display()))?,
        None => PolicyFile::default(),
    };
    if !change(&mut file)? {
        return Ok(Written::Unchanged);
    }
    let text = file.to_toon().map_err(anyhow::Error::msg)?;
    let mode = match (&was, system) {
        (Some(was), _) => mode_of(was),
        (None, true) => 0o644,
        (None, false) => 0o600,
    };
    let next = target.with_extension("toon.next");
    let written = write_new(&next, &text, mode)
        .with_context(|| format!("can not write {}", next.display()))
        .and_then(|written| keep_owner(&target, &written, was.as_ref()));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&next);
        return Err(error);
    }
    std::fs::rename(&next, &target)
        .with_context(|| format!("can not write {}", target.display()))?;
    drop(lock);
    Ok(Written::Changed {
        new_system_file: (was.is_none() && system).then(|| {
            format!(
                "{} is a new system file, readable by all (mode 0644), owned by the user that \
                 ran this command (uid {}).",
                target.display(),
                reader_uid()
            )
        }),
    })
}

/// The file allow-step writes for `path`: the path itself, made absolute,
/// or the file a link leads to when the user that runs the command owns
/// the link and that file.
fn writable_target(path: &Path) -> Result<PathBuf> {
    let absolute =
        std::path::absolute(path).with_context(|| format!("can not look at {}", path.display()))?;
    let link = match std::fs::symlink_metadata(&absolute) {
        Ok(link) if link.file_type().is_symlink() => link,
        Ok(_) => return Ok(absolute),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(absolute),
        Err(error) => {
            return Err(error).with_context(|| format!("can not look at {}", path.display()))
        }
    };
    let target = std::fs::canonicalize(&absolute)
        .with_context(|| format!("{} is a link that leads nowhere", path.display()))?;
    let leads_to = std::fs::metadata(&target)
        .with_context(|| format!("can not look at {}", target.display()))?;
    if owner_of(&link) != reader_uid() || owner_of(&leads_to) != reader_uid() {
        bail!(
            "{} is a link, and the user that runs this command does not own both the link and \
             the file it leads to: allow-step writes through a link only then",
            path.display()
        );
    }
    Ok(target)
}

/// Take the lock beside the policy file at `target`, `<name>.lock`, for
/// the read, the change and the rename. It waits for another writer.
fn lock_beside(target: &Path) -> Result<std::fs::File> {
    let mut name = target.as_os_str().to_owned();
    name.push(".lock");
    let at = PathBuf::from(name);
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let lock = options
        .open(&at)
        .with_context(|| format!("can not open the lock {}", at.display()))?;
    lock.lock()
        .with_context(|| format!("can not take the lock {}", at.display()))?;
    Ok(lock)
}

/// The user that owns a file.
fn owner_of(metadata: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::uid(metadata)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0
    }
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

/// Refuse to make a policy file, or a folder for it, where the closest
/// folder that is there belongs to another user than the one that runs
/// the command: what it makes there would not be that user's.
fn refuse_a_folder_of_another_user(path: &Path) -> Result<()> {
    let Some((folder, metadata)) = path
        .ancestors()
        .skip(1)
        .find_map(|folder| std::fs::metadata(folder).ok().map(|found| (folder, found)))
    else {
        return Ok(());
    };
    if owner_of(&metadata) != reader_uid() {
        bail!(
            "the folder {} belongs to another user: a policy file made there would not be \
             theirs. Run the command as that user, or give the file with --policy",
            folder.display()
        );
    }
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
