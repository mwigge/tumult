//! `tumult tools`: what an admin lets an experiment run.

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use tumult_core::engine::{fill_in, flatten_secrets, resolve_config, resolve_secrets};
use tumult_core::tool_policy::{
    guard_place, read_policy_bytes, sets_a_control_variable, sets_a_refused_variable,
    AllowedPlugin, AllowedRemote, AllowedStep, PolicyFile, Reader, Rule,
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
    /// The values from the environment or `--var` to keep in clear, each
    /// named by its placeholder: `config.<key>` or the name of a var.
    pub store_values_in_clear: &'a [String],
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
    // The values as the run fills them in.
    let config = resolve_config(&experiment.configuration)?;
    let secrets = flatten_secrets(&resolve_secrets(&experiment.secrets)?);
    // A placeholder that nothing fills is refused here, as the run refuses
    // it; without a source of values, the run leaves it for the shell.
    let filled = fill_in(experiment.clone(), vars, &config, &secrets)?;
    // The steps are picked by their names as the run fills them in, and
    // checked at the same places in the experiment as written: no secret
    // goes in the policy file.
    let at = places_named(&filled, activity)?;
    let places = places_of(&filled);
    let path = match options.policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    refuse_a_file_the_cli_does_not_read(&path)?;
    refuse_values_from_outside(
        &Picked {
            experiment: &experiment,
            filled_places: places.len(),
            at: &at,
            name: activity,
        },
        vars,
        &Keep {
            named: options.store_values_in_clear,
            readers: readers_of(&path),
            path: &path,
        },
    )?;
    let steps: Vec<&Provider> = at.iter().map(|&at| places[at].provider).collect();
    if steps.iter().any(|step| sets_a_control_variable(step)) {
        bail!("'{activity}' is refused: {}", Rule::ControlVariableSet);
    }
    if steps.iter().any(|step| sets_a_refused_variable(step)) {
        bail!("'{activity}' is refused: {}", Rule::StepVariableRefused);
    }
    let added_by = std::env::var("USER").ok().filter(|user| !user.is_empty());
    let written = update_policy_file(&path, |file| {
        let before = file.allow_steps.len() + file.allow_remote.len();
        for step in &steps {
            add_entry(file, step, added_by.as_ref(), options.reason)?;
        }
        Ok(file.allow_steps.len() + file.allow_remote.len() != before)
    })?;
    let note = match written {
        Written::Unchanged => {
            crate::outln!(
                "The tool policy {} allows step '{activity}' already.",
                path.display()
            );
            return Ok(());
        }
        Written::Changed { note } => note,
    };
    crate::outln!(
        "The tool policy {} now allows step '{activity}' of {}.",
        path.display(),
        experiment_path.display()
    );
    if let Some(note) = note {
        crate::outln!("{note}");
    }
    if steps
        .iter()
        .any(|step| tumult_core::tool_policy::sets_a_setting_of_the_service(step))
    {
        crate::outln!(
            "A daemon or an MCP server does not run '{activity}' under this entry: {}. The \
             CLI runs it.",
            Rule::ServiceStepVariableRefused
        );
    }
    Ok(())
}

/// Write the `http_hosts` entry `host` to the policy file `policy`, else
/// the one the CLI reads, else `~/.tumult/tools.toon`. An entry that is
/// there already is kept as it is.
///
/// # Errors
///
/// Returns an error when `host` is not a host with an optional port, or
/// the policy file can not be read or written as it was.
pub fn cmd_tools_allow_host(host: &str, policy: Option<&Path>) -> Result<()> {
    let pattern = tumult_core::tool_policy::HostPattern::parse(host).map_err(anyhow::Error::msg)?;
    let path = match policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    if pattern.names_every_port_of_this_machine() {
        if a_service_reads(&path) {
            anyhow::bail!(
                "a daemon or an MCP server reads this file and refuses the entry {host}: name \
                 the one port a step calls, such as localhost:8080"
            );
        }
        crate::errln!(
            "warning: the entry {host} is only for the runs you start with tumult. It opens every \
             port of this machine, so a server (tumultd, tumult-mcp) whose file holds it refuses \
             every run. For a server, name the one port a step calls, such as localhost:8080"
        );
    }
    refuse_a_file_the_cli_does_not_read(&path)?;
    let written = update_policy_file(&path, |file| {
        if file.http_hosts.iter().any(|known| known == host) {
            return Ok(false);
        }
        file.http_hosts.push(host.to_string());
        Ok(true)
    })?;
    let note = match written {
        Written::Unchanged => {
            crate::outln!(
                "The tool policy {} allows HTTP steps to {host} already.",
                path.display()
            );
            return Ok(());
        }
        Written::Changed { note } => note,
    };
    crate::outln!(
        "The tool policy {} now allows HTTP steps to {host}.",
        path.display()
    );
    if let Some(note) = note {
        crate::outln!("{note}");
    }
    Ok(())
}

/// How `tumult tools allow-plugin` writes its entry.
#[derive(Debug, Default)]
pub struct AllowPluginOptions<'a> {
    /// Why the plugin is allowed; the entry keeps it.
    pub reason: Option<&'a str>,
    /// The policy file to write, else the one the CLI reads, else
    /// `~/.tumult/tools.toon`.
    pub policy: Option<&'a Path>,
}

/// Say whether the tool policy the CLI reads, or the file at `policy`,
/// lets an HTTP step that carries a secret call `host`, with the rules of
/// `seat`. It writes nothing.
///
/// # Errors
///
/// Returns an error when `host` is not one host, the policy can not be
/// read, or it does not list the host; that error names the command that
/// adds it.
pub fn cmd_tools_check_host(
    host: &str,
    policy: Option<&Path>,
    seat: tumult_core::tool_policy::Seat,
) -> Result<()> {
    use tumult_core::tool_policy::PolicyError;
    tumult_core::tool_policy::HostPattern::parse(host).map_err(anyhow::Error::msg)?;
    if host.starts_with("*.") {
        bail!("{host} is a pattern: name one host");
    }
    let candidates = match policy {
        Some(path) if std::fs::symlink_metadata(path).is_err() => {
            return Err(PolicyError::Missing(path.to_path_buf()).into());
        }
        Some(path) => vec![path.to_path_buf()],
        None => files_a_seat_reads(seat)?,
    };
    let policy_file = tumult_exec::load_policy_from(&candidates, seat)?;
    let place = policy_file.path().map_or_else(
        || "No tool policy file".to_string(),
        |path| format!("The tool policy {}", path.display()),
    );
    let named = policy.map_or_else(String::new, |path| format!(" --policy {}", path.display()));
    if policy_file
        .http_rules()
        .judge_url(&format!("http://{host}/"), true)
        .is_err()
    {
        bail!(
            "{place} does not list {host} for HTTP steps. An admin adds it with: tumult tools \
             allow-host {host}{named}"
        );
    }
    crate::outln!("{place} lists {host} for HTTP steps.");
    Ok(())
}

/// The policy files a run on `seat` reads when no file is named: those of
/// the CLI, or for a service the system file only. A service reads the
/// file its operator names too, which this command can not know, so with
/// no system file it asks for that file.
///
/// # Errors
///
/// Returns an error when the files of the CLI can not be found, or on the
/// seat of a service when there is no system file.
fn files_a_seat_reads(seat: tumult_core::tool_policy::Seat) -> Result<Vec<PathBuf>> {
    if seat == tumult_core::tool_policy::Seat::Cli {
        return Ok(Reader::Cli.candidates()?);
    }
    let system = tumult_core::tool_policy::system_policy();
    if let Some(system) = system
        .as_ref()
        .filter(|system| std::fs::symlink_metadata(system).is_ok())
    {
        return Ok(vec![system.clone()]);
    }
    let shown = system.map_or_else(
        || tumult_core::tool_policy::SYSTEM_POLICY.to_string(),
        |system| system.display().to_string(),
    );
    bail!(
        "a service reads only the system tool policy file {shown} or the file its operator \
         names, and {shown} is not there: name the file of the service with --policy <file>"
    )
}

/// Write the `allow_plugins` entry of the script plugin in `folder`: the
/// folder and the digest its tree has now. An entry of the same folder
/// with another digest is replaced; one with the same digest is kept as it
/// is. The file is written with the lock, the temp file, the owner and the
/// mode rules of `allow-step`. A warning names each function whose manifest
/// declares no program, or not each argument its script reads.
///
/// # Errors
///
/// Returns an error when the folder is not there, another user than root
/// or the user that runs could change it or a folder above it, its tree
/// holds a link, a device or a FIFO, it has no manifest that parses, it
/// changed while it was read, or the policy file can not be read or
/// written as it was.
pub fn cmd_tools_allow_plugin(folder: &Path, options: &AllowPluginOptions<'_>) -> Result<()> {
    let folder = std::fs::canonicalize(folder)
        .with_context(|| format!("can not find the plugin folder {}", folder.display()))?;
    let digest = tumult_plugin::tree::folder_digest(&folder)?;
    // Read again with the checks of a run: a folder no other user could
    // change, a manifest that parses, and the same tree. Nothing is pinned
    // before they pass.
    let found = tumult_plugin::discovery::admin_plugin(&folder, &digest)
        .map_err(|refused| anyhow::anyhow!(refused.reason))?;
    let gaps = super::plugin_gaps::gaps(&folder, &found.manifest)?;
    let name = found.manifest.name;
    let path = match options.policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    refuse_a_file_the_cli_does_not_read(&path)?;
    let added_by = std::env::var("USER").ok().filter(|user| !user.is_empty());
    let written = update_policy_file(&path, |file| {
        if file
            .allow_plugins
            .iter()
            .any(|old| old.folder == folder && old.tree_sha256 == digest)
        {
            return Ok(false);
        }
        file.allow_plugins.retain(|old| old.folder != folder);
        file.allow_plugins.push(AllowedPlugin {
            folder: folder.clone(),
            tree_sha256: digest.clone(),
            added_by,
            reason: options.reason.map(str::to_string),
        });
        Ok(true)
    })?;
    let note = match written {
        Written::Unchanged => {
            crate::outln!(
                "The tool policy {} allows the plugin '{name}' in {} with the tree {digest} \
                 already.",
                path.display(),
                folder.display()
            );
            None
        }
        Written::Changed { note } => {
            crate::outln!(
                "The tool policy {} now allows the plugin '{name}' in {} with the tree {digest}.",
                path.display(),
                folder.display()
            );
            note
        }
    };
    if let Some(note) = note {
        crate::outln!("{note}");
    }
    for gap in &gaps {
        crate::errln!("warning: {gap}");
    }
    Ok(())
}

/// Which list of names of the tool policy a command writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameList {
    /// `env_names`: the variables a run of a service may read.
    EnvNames,
    /// `step_env`: the variables every step gets.
    StepEnv,
}

impl NameList {
    fn field(self) -> &'static str {
        match self {
            Self::EnvNames => "env_names",
            Self::StepEnv => "step_env",
        }
    }

    fn names(self, file: &mut PolicyFile) -> &mut Vec<String> {
        match self {
            Self::EnvNames => &mut file.env_names,
            Self::StepEnv => &mut file.step_env,
        }
    }

    /// Why `name` may not be on this list, if it may not.
    fn refusal(self, name: &str) -> Option<String> {
        use tumult_core::spawn::environment as step;
        if !tumult_core::tool_policy::is_a_variable_name(name) {
            return Some(format!("`{name}` is not the exact name of a variable"));
        }
        let steps = self == Self::StepEnv;
        if steps && (name == "PATH" || step::is_a_loader_variable(name)) {
            return Some(format!(
                "{name} steers the loader, a shell or the PATH: a step never gets it"
            ));
        }
        if steps && (step::SET_BY_TUMULT.contains(&name) || step::OPERATOR_SETTINGS.contains(&name))
        {
            return Some(format!("{name} is set for every step by Tumult itself"));
        }
        if step::a_run_never_reads(name) {
            return Some(format!(
                "{name} is a variable of Tumult, of a service of Tumult or of the export of its \
                 telemetry: a run never reads it and a step never gets it"
            ));
        }
        None
    }
}

/// Write `name` on the list `list` of the tool policy, with the lock, the
/// temp file, the owner and the mode rules of `allow-step`.
///
/// # Errors
///
/// Returns an error when `name` is not the exact name of a variable, or a
/// name the list may not hold, or the policy file can not be read or
/// written as it was.
pub fn cmd_tools_allow_name(list: NameList, name: &str, policy: Option<&Path>) -> Result<()> {
    if let Some(reason) = list.refusal(name) {
        bail!("{reason}");
    }
    let path = match policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    refuse_a_file_the_cli_does_not_read(&path)?;
    let field = list.field();
    let written = update_policy_file(&path, |file| {
        let names = list.names(file);
        if names.iter().any(|old| old == name) {
            return Ok(false);
        }
        names.push(name.to_string());
        Ok(true)
    })?;
    say_written(&path, written, &format!("lists {name} under {field}"));
    Ok(())
}

/// Write `folder` under `secret_sources` of the tool policy, with the lock,
/// the temp file, the owner and the mode rules of `allow-step`. The entry
/// is the real path of the folder.
///
/// # Errors
///
/// Returns an error when the folder is not there, is not a folder, is the
/// root or a file system of the kernel, a folder on the way to it belongs
/// to another user than root or this user or another user may write it, or
/// the policy file can not be read or written as it was.
pub fn cmd_tools_allow_secret_folder(folder: &Path, policy: Option<&Path>) -> Result<()> {
    let folder = std::fs::canonicalize(folder)
        .with_context(|| format!("can not find the folder {}", folder.display()))?;
    let path = match policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    refuse_a_file_the_cli_does_not_read(&path)?;
    if let Some(reason) = tumult_core::tool_policy::secret_folder_refusal(&folder, Some(&path)) {
        bail!("{} may not be a secret folder: {reason}", folder.display());
    }
    let entry = folder.display().to_string();
    let written = update_policy_file(&path, |file| {
        if file.secret_sources.contains(&entry) {
            return Ok(false);
        }
        file.secret_sources.push(entry.clone());
        Ok(true)
    })?;
    say_written(
        &path,
        written,
        &format!("lists {entry} under secret_sources"),
    );
    Ok(())
}

/// Say what [`update_policy_file`] did to the file at `path`: `what` is
/// what the file now holds.
fn say_written(path: &Path, written: Written, what: &str) {
    match written {
        Written::Unchanged => {
            crate::outln!("The tool policy {} {what} already.", path.display());
        }
        Written::Changed { note } => {
            crate::outln!("The tool policy {} now {what}.", path.display());
            if let Some(note) = note {
                crate::outln!("{note}");
            }
        }
    }
}

/// How `tumult tools allow-load-folder` writes its entry.
#[derive(Debug, Default)]
pub struct AllowLoadFolderOptions<'a> {
    /// The policy file to write, else the one the CLI reads, else
    /// `~/.tumult/tools.toon`.
    pub policy: Option<&'a Path>,
}

/// Add `folder`, by its full path, to the `load_scripts` list: a run on a
/// service may start a file in it as a load script. It first shows what
/// the folder holds, and at a terminal asks before it goes on. The file is written
/// with the lock, the temp file, the owner and the mode rules of
/// `allow-step`.
///
/// # Errors
///
/// Returns an error when the folder is not there, is not a folder, is the
/// root, a system folder or a folder of the kernel or of devices, holds,
/// lies above or lies in a file or folder of Tumult, another user than root
/// or the user that runs could change it or a folder above it, or the
/// policy file can not be read or written as it was, or the admin at a
/// terminal does not say yes.
pub fn cmd_tools_allow_load_folder(
    folder: &Path,
    options: &AllowLoadFolderOptions<'_>,
) -> Result<()> {
    let folder = std::fs::canonicalize(folder)
        .with_context(|| format!("can not find the folder {}", folder.display()))?;
    if !folder.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    let path = match options.policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    if let Some(reason) = tumult_core::tool_policy::load_folder_refusal(&folder, Some(&path)) {
        bail!("{reason}");
    }
    // The same owner and mode rule as a plugin folder: no other user than
    // root or the user that runs could change the folder or one above it.
    tumult_core::tool_policy::guard_place(&folder.join("load.js")).map_err(|_| {
        anyhow::anyhow!(
            "another user than root or the user that runs could change the folder {} or a \
             folder above it. Fix it with: chmod go-w <folder>",
            folder.display()
        )
    })?;
    refuse_a_file_the_cli_does_not_read(&path)?;
    check_what_the_folder_holds(&folder)?;
    let written = update_policy_file(&path, |file| {
        if file.load_scripts.contains(&folder) {
            return Ok(false);
        }
        file.load_scripts.push(folder.clone());
        Ok(true)
    })?;
    match written {
        Written::Unchanged => crate::outln!(
            "The tool policy {} lists the load script folder {} already.",
            path.display(),
            folder.display()
        ),
        Written::Changed { note } => {
            crate::outln!(
                "The tool policy {} now lists the load script folder {}.",
                path.display(),
                folder.display()
            );
            if let Some(note) = note {
                crate::outln!("{note}");
            }
        }
    }
    Ok(())
}

/// Write the `targets` entry `target` to the policy file `policy`, else
/// the one the CLI reads, else `~/.tumult/tools.toon`. An entry that is
/// there already is kept as it is. The file is written with the lock, the
/// temp file, the owner and the mode rules of `allow-step`.
///
/// # Errors
///
/// Returns an error when `target` is not a host, an address, a range or a
/// container prefix, or the policy file can not be read or written as it
/// was.
pub fn cmd_tools_allow_target(target: &str, policy: Option<&Path>) -> Result<()> {
    let pattern =
        tumult_core::tool_policy::TargetPattern::parse(target).map_err(anyhow::Error::msg)?;
    if pattern.clears_nothing_on_a_service() {
        crate::errln!(
            "warning: the entry {target} clears no target on a service: a range never holds \
             a loopback, unspecified, link-local or metadata address. Name the one address \
             with its port in place of the range."
        );
    }
    let path = match policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    refuse_a_file_the_cli_does_not_read(&path)?;
    let written = update_policy_file(&path, |file| {
        if file.targets.iter().any(|known| known == target) {
            return Ok(false);
        }
        file.targets.push(target.to_string());
        Ok(true)
    })?;
    let note = match written {
        Written::Unchanged => {
            crate::outln!(
                "The tool policy {} lets a step of a service name the target {target} already.",
                path.display()
            );
            return Ok(());
        }
        Written::Changed { note } => note,
    };
    crate::outln!(
        "The tool policy {} now lets a step of a service name the target {target}.",
        path.display()
    );
    if let Some(note) = note {
        crate::outln!("{note}");
    }
    Ok(())
}

/// Write the `cloud` entry `function` to the policy file `policy`, else the
/// one the CLI reads, else `~/.tumult/tools.toon`, with the rules of
/// `allow-target`.
///
/// # Errors
///
/// Returns an error when `function` names no function of tumult-cloud, or
/// the policy file can not be read or written as it was.
pub fn cmd_tools_allow_cloud(function: &str, policy: Option<&Path>) -> Result<()> {
    tumult_core::tool_policy::CloudEntry::parse(function).map_err(anyhow::Error::msg)?;
    let path = match policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    refuse_a_file_the_cli_does_not_read(&path)?;
    let written = update_policy_file(&path, |file| {
        if file.cloud.iter().any(|known| known == function) {
            return Ok(false);
        }
        file.cloud.push(function.to_string());
        Ok(true)
    })?;
    let note = match written {
        Written::Unchanged => {
            crate::outln!(
                "The tool policy {} lets a service call {function} already.",
                path.display()
            );
            return Ok(());
        }
        Written::Changed { note } => note,
    };
    crate::outln!(
        "The tool policy {} now lets a service call {function}.",
        path.display()
    );
    if let Some(note) = note {
        crate::outln!("{note}");
    }
    Ok(())
}

/// Add `function`, one `plugin/function` that its manifest marks, of a
/// bundled plugin or of a plugin in an `allow_plugins` folder of the file,
/// to the `service_functions` list: a run on a service may then start it.
/// With `value` the entry is `plugin/function:<value>`: the database of a
/// function whose entry names one, or `every-address` for a function that
/// a step may give no target. The file is written with the rules of
/// `allow-step`. The options are those of `allow-load-folder`: only the
/// policy file to write.
///
/// # Errors
///
/// Returns an error when `function` is not one `plugin/function`, names no
/// bundled function nor one of a plugin in an `allow_plugins` folder of the
/// policy file, names one that runs on a service with no entry, when
/// `value` is not the form its entry takes, or the policy file can not be
/// read or written as it was.
pub fn cmd_tools_allow_function(
    function: &str,
    value: Option<&str>,
    options: &AllowLoadFolderOptions<'_>,
) -> Result<()> {
    if !tumult_core::tool_policy::is_a_function_name(function) {
        bail!("{function:?} is not one plugin/function, such as tumult-db-postgres/drop-database");
    }
    let (plugin, name) = function.split_once('/').unwrap_or((function, ""));
    let path = match options.policy {
        Some(path) => path.to_path_buf(),
        None => policy_to_write()?,
    };
    let plugins = plugins_of_the_file(&path)?;
    let script = plugins
        .find(plugin)
        .is_some_and(|found| found.manifest.function(name).is_some());
    let native = tumult_exec::native_registry()
        .get(plugin)
        .is_some_and(|native| native.functions().contains(&name));
    if !script && !native {
        let refused = plugins
            .refused
            .iter()
            .find(|refused| refused.name.as_deref() == Some(plugin))
            .map_or_else(String::new, |refused| format!(": {}", refused.reason));
        bail!(
            "{function} is no bundled function, nor one of a plugin in an allow_plugins folder \
             of {}{refused}",
            path.display()
        );
    }
    if !tumult_exec::policy::listed_on_a_service(&plugins, plugin, name) {
        bail!("{function} needs no entry: a run on a service starts it as it is");
    }
    let entry = entry_of(&plugins, function, value)?;
    refuse_a_file_the_cli_does_not_read(&path)?;
    let written = update_policy_file(&path, |file| {
        if file.service_functions.contains(&entry) {
            return Ok(false);
        }
        file.service_functions.push(entry.clone());
        Ok(true)
    })?;
    match written {
        Written::Unchanged => crate::outln!(
            "The entry {entry} is already listed in the tool policy {}.",
            path.display()
        ),
        Written::Changed { note } => {
            crate::outln!(
                "The tool policy {} now lets a run on a service start {entry}.",
                path.display()
            );
            if let Some(note) = note {
                crate::outln!("{note}");
            }
        }
    }
    Ok(())
}

/// The plugins a run under the policy file at `path` may use: the bundled
/// ones and those of its `allow_plugins` folders, found as the loader of a
/// run finds them. The bundled ones only when there is no file yet.
///
/// # Errors
///
/// Returns an error when the file is there and can not be read or parsed.
fn plugins_of_the_file(path: &Path) -> Result<tumult_plugin::discovery::DiscoveryReport> {
    let Some(bytes) = read_policy_bytes(path).map_err(anyhow::Error::msg)? else {
        return Ok(tumult_plugin::discovery::bundled());
    };
    let file = PolicyFile::from_bytes(&bytes)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("the tool policy {} is not valid", path.display()))?;
    let folders: Vec<(PathBuf, String)> = file
        .allow_plugins
        .iter()
        .map(|entry| (entry.folder.clone(), entry.tree_sha256.clone()))
        .collect();
    Ok(tumult_plugin::discovery::with_admin(&folders))
}

/// The `service_functions` entry of the marked `function` with `value`:
/// the form its manifest and its targets allow. A refusal names the
/// command that adds the form that works.
fn entry_of(
    plugins: &tumult_plugin::discovery::DiscoveryReport,
    function: &str,
    value: Option<&str>,
) -> Result<String> {
    use tumult_core::tool_policy::ServiceEntry;
    let (plugin, name) = function.split_once('/').unwrap_or((function, ""));
    let works = match tumult_exec::policy::entry_names(plugins, plugin, name) {
        Some(argument) => ServiceEntry::Value { argument }.command(function),
        None if tumult_exec::policy::reaches_every_address(plugins, plugin, name) => {
            let every = ServiceEntry::EveryAddress {
                argument: String::new(),
            };
            format!("{function}, or {}", every.command(function))
        }
        None => function.to_string(),
    };
    let entry = value.map_or_else(
        || function.to_string(),
        |value| format!("{function}:{value}"),
    );
    tumult_core::tool_policy::split_entry(&entry).map_err(|reason| {
        anyhow::anyhow!("{reason}. The command: tumult tools allow-function {works}")
    })?;
    Ok(entry)
}

/// Whether `allow-load-folder` goes on after it showed what the folder
/// holds: at a terminal the admin answers, elsewhere it goes on.
///
/// # Errors
///
/// Returns an error when the answer can not be read.
pub(crate) fn go_on_after_the_check(
    interactive: bool,
    answer: &mut impl std::io::BufRead,
) -> Result<bool> {
    if !interactive {
        return Ok(true);
    }
    crate::out!("List the folder? [y/N]: ");
    std::io::Write::flush(&mut std::io::stdout()).ok();
    let mut line = String::new();
    answer
        .read_line(&mut line)
        .context("can not read the answer")?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes" | "Yes"))
}

/// The most files `allow-load-folder` reads in a folder, so a large tree
/// does not keep it busy.
const MOST_FILES: usize = 10_000;

/// What `allow-load-folder` found in a folder.
#[derive(Debug)]
pub(crate) struct Holds {
    /// How many files it read.
    pub count: usize,
    /// Whether the folder holds more than it read.
    pub more: bool,
    /// The files a user other than root owns, by their path from the
    /// folder: such a user, as the user of a service, could have written
    /// them.
    pub owned: Vec<PathBuf>,
}

/// The files in `folder` and below it, up to `most` of them.
pub(crate) fn files_in(folder: &Path, most: usize) -> Holds {
    let mut holds = Holds {
        count: 0,
        more: false,
        owned: Vec::new(),
    };
    let mut todo = vec![folder.to_path_buf()];
    while let Some(at) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.path().symlink_metadata() else {
                continue;
            };
            if metadata.is_dir() {
                todo.push(entry.path());
                continue;
            }
            if holds.count == most {
                holds.more = true;
                holds.owned.sort();
                return holds;
            }
            holds.count += 1;
            if not_of_root(&metadata) {
                let path = entry.path();
                holds
                    .owned
                    .push(path.strip_prefix(folder).unwrap_or(&path).to_path_buf());
            }
        }
    }
    holds.owned.sort();
    holds
}

/// Whether a user other than root owns the file of `metadata`.
pub(crate) fn not_of_root(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::uid(metadata) != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        true
    }
}

/// Show what `folder` holds and ask the admin to check it.
///
/// # Errors
///
/// Returns an error when the admin at a terminal does not say yes.
fn check_what_the_folder_holds(folder: &Path) -> Result<()> {
    let holds = files_in(folder, MOST_FILES);
    let more = if holds.more { " or more" } else { "" };
    crate::outln!(
        "The folder {} holds {}{more} files.",
        folder.display(),
        holds.count
    );
    if !holds.owned.is_empty() {
        crate::outln!(
            "A user other than root owns these, so the user of a service could have written them:"
        );
        for path in &holds.owned {
            crate::outln!("  {}", path.display());
        }
    }
    crate::outln!(
        "A run starts each of them as code: check that the folder holds only your own scripts \
         before you list it or make it read-only."
    );
    let stdin = std::io::stdin();
    let interactive = std::io::IsTerminal::is_terminal(&stdin);
    if !go_on_after_the_check(interactive, &mut stdin.lock())? {
        bail!("the folder {} is not listed", folder.display());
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
    /// The environment or `--var`.
    Outside {
        /// The name `--store-values-in-clear` takes for it: the name of its
        /// placeholder, `config.<key>` or the name of the var.
        key: String,
        /// Where it comes from, for the person: the config key and the
        /// environment variable it reads, or the var.
        named: String,
    },
}

impl Origin {
    /// The origin, named for the person; never the value.
    fn named(&self) -> &str {
        match self {
            Self::Secret => "a secret",
            Self::Outside { named, .. } => named,
        }
    }
}

/// The steps allow-step picked, to check in the experiment as written.
struct Picked<'a> {
    /// The experiment as written.
    experiment: &'a Experiment,
    /// How many places the filled experiment has.
    filled_places: usize,
    /// The places of the steps picked.
    at: &'a [usize],
    /// The name the person gave.
    name: &'a str,
}

/// What the person keeps in clear, and where.
struct Keep<'a> {
    /// The names of `--store-values-in-clear`.
    named: &'a [String],
    /// The policy file.
    path: &'a Path,
    /// Who can read the policy file, for the person.
    readers: &'static str,
}

/// Who can read the policy file at `path`, or the new file allow-step
/// would make there.
fn readers_of(path: &Path) -> &'static str {
    let mode = match std::fs::metadata(path) {
        Ok(metadata) => mode_of(&metadata),
        Err(_)
            if tumult_core::tool_policy::system_policy().is_some_and(|system| system == path) =>
        {
            0o644
        }
        Err(_) => 0o600,
    };
    if mode & 0o004 != 0 {
        return "every user of this machine";
    }
    if mode & 0o040 != 0 {
        return "its owner and its group";
    }
    "only its owner"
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

/// Refuse the steps `picked`, when a name of their place takes a value
/// from outside the experiment, or a step would keep in its entry a
/// secret, or a value from the environment (a configuration value of type
/// env) or from `--var` that `keep` does not name. The run fills in the
/// experiment as written, with a mark for each such value; any text of the
/// step that holds a mark (a program, an argument, a name or a value of its
/// environment, a field of an SSH command) would keep it. The refusal names
/// where each value comes from, never the value.
fn refuse_values_from_outside<S: BuildHasher>(
    picked: &Picked<'_>,
    vars: &HashMap<String, String, S>,
    keep: &Keep<'_>,
) -> Result<()> {
    let Picked {
        experiment,
        filled_places,
        at,
        name,
    } = *picked;
    let mut marks = Marks::default();
    let marked_vars: HashMap<String, String> = vars
        .keys()
        .map(|key| {
            (
                key.clone(),
                marks.mark(Origin::Outside {
                    key: key.clone(),
                    named: format!("--var '{key}'"),
                }),
            )
        })
        .collect();
    let marked_config: HashMap<String, String> = experiment
        .configuration
        .iter()
        .map(|(key, value)| {
            let value = match value {
                ConfigValue::Inline { value } => value.clone(),
                ConfigValue::Env { key: variable } => marks.mark(Origin::Outside {
                    key: format!("config.{key}"),
                    named: format!("config key '{key}' (the environment variable {variable})"),
                }),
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
    let written = places_of(experiment);
    let places = places_of(&marked);
    // The fill changes no step but its texts: the places are the same.
    if !places_line_up(filled_places, places.len(), at) {
        bail!("the steps are not where the experiment has them: nothing is written");
    }
    // The name the person typed may hold the value: the refusal names the
    // step as written.
    for &at in at {
        let named = places[at].names.join(" ");
        let origin = marks.found_in(&named).next().map(Origin::named);
        if let Some(origin) = origin {
            bail!(
                "'{}' is refused: the name of the step takes {origin} from outside the \
                 experiment. A step allowed by name must have a name written in the experiment",
                written[at].names.join("' or '"),
            );
        }
    }
    let steps: Vec<&Provider> = at.iter().map(|&at| places[at].provider).collect();
    let text = serde_json::to_string(&steps)?;
    // Each key has one mark, so it is named once.
    let mut taken: Vec<(&str, &str)> = Vec::new();
    for origin in marks.found_in(&text) {
        match origin {
            Origin::Secret => bail!(
                "'{name}' holds a secret in its command, which a policy file must not keep: \
                 read the secret from its TUMULT_SECRET_* environment variable"
            ),
            Origin::Outside { key, named } => taken.push((key, named)),
        }
    }
    // One order, whatever the order of the maps.
    taken.sort_unstable();
    refuse_what_is_not_named(name, &taken, keep)
}

/// Refuse the values `taken` from outside the experiment, each its key and
/// where it comes from, that `keep` does not name, and a name of `keep`
/// that no value of the step has.
fn refuse_what_is_not_named(name: &str, taken: &[(&str, &str)], keep: &Keep<'_>) -> Result<()> {
    let not_named: Vec<&str> = taken
        .iter()
        .filter(|(key, _)| !keep.named.iter().any(|named| named == key))
        .map(|(_, named)| *named)
        .collect();
    if !not_named.is_empty() {
        let keys: Vec<&str> = taken.iter().map(|(key, _)| *key).collect();
        bail!(
            "'{name}' takes {} from outside the experiment. The policy file {} would keep \
             each value in clear, and {} can read it. To keep them there, pass \
             --store-values-in-clear {}",
            not_named.join(" and "),
            keep.path.display(),
            keep.readers,
            keys.join(",")
        );
    }
    if let Some(unknown) = keep
        .named
        .iter()
        .find(|named| !taken.iter().any(|(key, _)| key == named))
    {
        bail!(
            "--store-values-in-clear names '{unknown}', and '{name}' takes no value of that name \
             from outside the experiment: name only the config keys (config.<key>) and vars \
             whose values the step keeps"
        );
    }
    Ok(())
}

/// Whether the places `at`, picked among the `filled` steps, are in the
/// `marked` steps of the same experiment: both passes hold as many steps,
/// and each place is among them.
pub(crate) fn places_line_up(filled: usize, marked: usize, at: &[usize]) -> bool {
    filled == marked && at.iter().all(|&at| at < marked)
}

/// A step of an experiment, and the names that pick it.
struct Place<'a> {
    /// The name of the step; for the probe of a guard, the name of the
    /// guard too.
    names: Vec<&'a str>,
    /// What the step runs.
    provider: &'a Provider,
}

/// Every step of `experiment` in one order: the method, the rollbacks, the
/// probes of the steady state, the probes of the guards, the controls.
fn places_of(experiment: &Experiment) -> Vec<Place<'_>> {
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| &hypothesis.probes);
    let activities = experiment
        .method
        .iter()
        .chain(&experiment.rollbacks)
        .chain(probes)
        .map(|step| Place {
            names: vec![&step.name],
            provider: &step.provider,
        });
    let guards = experiment.guards.iter().map(|guard| Place {
        names: vec![&guard.name, &guard.probe.name],
        provider: &guard.probe.provider,
    });
    let controls = experiment.controls.iter().map(|control| Place {
        names: vec![&control.name],
        provider: &control.provider,
    });
    activities.chain(guards).chain(controls).collect()
}

/// The places of every `process` step and SSH command of `experiment`
/// named `name`: an activity, the probe of a guard, or a control.
fn places_named(experiment: &Experiment, name: &str) -> Result<Vec<usize>> {
    let places = places_of(experiment);
    let named: Vec<usize> = (0..places.len())
        .filter(|&at| places[at].names.contains(&name))
        .collect();
    if named.is_empty() {
        bail!("the experiment has no step named '{name}'");
    }
    let steps: Vec<usize> = named
        .into_iter()
        .filter(|&at| needs_an_entry(places[at].provider))
        .collect();
    if steps.is_empty() {
        bail!(
            "'{name}' is not a process step or an SSH command: a tool Tumult provides needs no \
             entry"
        );
    }
    Ok(steps)
}

/// Whether `provider` can run under an entry of the admin: a `process`
/// step, an SSH command, or a bundled tool over SSH, which needs an entry
/// for its host when it names a key file or another check of the host key.
pub(crate) fn needs_an_entry(provider: &Provider) -> bool {
    match provider {
        Provider::Process { .. } => true,
        Provider::Native {
            plugin, function, ..
        } => plugin == "tumult-ssh" && matches!(function.as_str(), "execute" | "run_tool"),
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

/// Refuse to write `path` when it is a policy file of the CLI that the CLI
/// does not read: the CLI reads the first one that is there, so the file
/// in the home folder does nothing while the system file is there.
fn refuse_a_file_the_cli_does_not_read(path: &Path) -> Result<()> {
    if tumult_core::tool_policy::is_the_system_file(path) {
        return Ok(());
    }
    let absolute =
        std::path::absolute(path).with_context(|| format!("can not look at {}", path.display()))?;
    let candidates = Reader::Cli.candidates()?;
    let Some(at) = candidates
        .iter()
        .position(|candidate| *candidate == absolute)
    else {
        return Ok(());
    };
    let Some(read) = candidates[..at]
        .iter()
        .find(|candidate| std::fs::symlink_metadata(candidate).is_ok())
    else {
        return Ok(());
    };
    bail!(
        "the CLI reads the tool policy {} and no other file while it is there, so it would never \
         read {}. Ask the admin of {} to add the entry there",
        read.display(),
        path.display(),
        read.display()
    )
}

/// Whether a daemon or an MCP server reads the policy file at `path`: the
/// file of the system, or the one `TUMULT_TOOL_POLICY` names.
fn a_service_reads(path: &Path) -> bool {
    let same = |other: &Path| {
        other == path
            || std::fs::canonicalize(other)
                .ok()
                .zip(std::fs::canonicalize(path).ok())
                .is_some_and(|(other, path)| other == path)
    };
    let named = std::env::var_os(tumult_core::tool_policy::POLICY_VARIABLE)
        .filter(|named| !named.is_empty())
        .map(PathBuf::from);
    tumult_core::tool_policy::system_policy()
        .into_iter()
        .chain(named)
        .any(|other| same(&other))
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
    /// The file was written; what the person has to know of it, if there is
    /// something.
    Changed { note: Option<String> },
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
    // The place is judged before anything is made in it: a folder, the
    // lock, the temp file.
    if std::fs::symlink_metadata(&target).is_err() {
        refuse_a_folder_of_another_user(&target)?;
        guard_place(&target).map_err(anyhow::Error::msg)?;
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("can not make {}", folder.display()))?;
        }
        guard_place(&target).map_err(anyhow::Error::msg)?;
    } else {
        // The folders only: the file is read under the lock, as another
        // writer may replace it now.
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
    let text = file
        .to_toon_in_place_of(bytes.as_deref().unwrap_or_default())
        .map_err(anyhow::Error::msg)?;
    let mode = match (&was, system) {
        (Some(was), _) => mode_of(was),
        (None, true) => 0o644,
        (None, false) => 0o600,
    };
    replace_file(&target, &text, mode, was.as_ref())?;
    drop(lock);
    Ok(Written::Changed {
        note: note_on(&target, system, was.is_none()),
    })
}

/// What the person has to know of the policy file `target` they just wrote:
/// that a `system` file is `new`, that no server reads the one of their
/// home folder, or how a server gets to read any other one that is `new`.
fn note_on(target: &Path, system: bool, new: bool) -> Option<String> {
    if system {
        return new.then(|| {
            format!(
                "{} is a new system file, readable by all (mode 0644), owned by the user that \
                 ran this command (uid {}).",
                target.display(),
                reader_uid()
            )
        });
    }
    let of_the_cli = Reader::Cli.candidates().ok()?;
    if !of_the_cli.iter().any(|read| read == target) {
        return new.then(|| {
            format!(
                "It is a new file. A server reads it once it is started with \
                 TUMULT_TOOL_POLICY={}.",
                target.display()
            )
        });
    }
    Some(
        "It is for the runs you start with tumult. A server (tumultd, tumult-mcp) does not read \
         this file: for its runs, run this command again with --policy <the file of the server>."
            .to_string(),
    )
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

/// The temp file beside `target`: its full name and `.next`, so two
/// policy files in one folder never share one.
pub(crate) fn temp_beside(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".next");
    PathBuf::from(name)
}

/// Replace the file at `target` with `text`, mode `mode`, and the owner of
/// the file `was` it replaces: write the temp file beside it, then rename
/// it over. A file at the temp name is never followed or removed: the
/// write fails. The temp file this makes is removed when a later step
/// fails.
pub(crate) fn replace_file(
    target: &Path,
    text: &str,
    mode: u32,
    was: Option<&std::fs::Metadata>,
) -> Result<()> {
    let next = temp_beside(target);
    let mut file = create_new(&next).with_context(|| {
        format!(
            "can not make {}: a file is there, left by an earlier write that stopped. Check that \
             no other allow-step runs, then remove {} and run the command again",
            next.display(),
            next.display()
        )
    })?;
    let done = fill(&mut file, text, mode)
        .with_context(|| format!("can not write {}", next.display()))
        .and_then(|()| keep_owner(target, &file, was))
        .and_then(|()| {
            // On the disk before it takes the name of the file.
            file.sync_all()
                .with_context(|| format!("can not write {}", next.display()))
        })
        .and_then(|()| {
            std::fs::rename(&next, target)
                .with_context(|| format!("can not write {}", target.display()))
        });
    let Err(error) = done else {
        return sync_folder_of(target);
    };
    match std::fs::remove_file(&next) {
        Ok(()) => Err(error),
        Err(left) => Err(error.context(format!("and can not remove {}: {left}", next.display()))),
    }
}

/// Put the rename in the folder of `target` on the disk. Windows keeps
/// the rename without it.
pub(super) fn sync_folder_of(target: &Path) -> Result<()> {
    #[cfg(unix)]
    if let Some(folder) = target.parent() {
        std::fs::File::open(folder)
            .and_then(|folder| folder.sync_all())
            .with_context(|| format!("can not write the folder {}", folder.display()))?;
    }
    #[cfg(not(unix))]
    let _ = target;
    Ok(())
}

/// Make a new file at `path`, mode 0600 on unix. Nothing may be there, not
/// even a link.
fn create_new(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

/// Write `text` to the new `file` and give it the mode `mode` on unix.
fn fill(file: &mut std::fs::File, text: &str, mode: u32) -> std::io::Result<()> {
    use std::io::Write as _;
    file.write_all(text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}
