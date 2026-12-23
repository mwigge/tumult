//! What a plan lacks on this machine, the words that say how to get it, and
//! the packages a run installs before its first step.
//!
//! Only the operator decides: the `install_in` list of the tool policy, for
//! the environment that the operator or the daemon gives the run. The
//! packages come from the table of [`tumult_plugin::packages`], for the
//! programs that the manifests of the bundled plugins declare. Nothing here
//! reads an argument, a value or a name of an experiment into a command.

use std::ffi::OsStr;

use tokio_util::sync::CancellationToken;
use tumult_core::tool_policy::{AskedBy, PackageRecord, Place, Seat, ToolPolicy, SERVICE_ONLY};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::discovery::{DiscoveredPlugin, DiscoveryReport, PluginOrigin};
use tumult_plugin::packages::{
    elsewhere, package_of_entry, InstallError, Installed, Manager, Stop, System,
};
use tumult_plugin::programs::{missing_on, system_path};

/// The one program that a native plugin starts and that a machine may
/// lack: `kill`, with which `tumult-net` ends its proxy.
const NATIVE: [(&str, &str, &str); 1] = [("tumult-net", "stop_proxy", "kill")];

/// The load tools, which `tumult tools install` takes by their names.
const LOAD_TOOLS: [&str; 2] = ["k6", "oha"];

/// What needs a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tool {
    /// A function of a plugin, and whether the plugin is one Tumult
    /// provides.
    Function {
        plugin: String,
        function: String,
        provided: bool,
    },
    /// The load, with the variable that names its program, and whether the
    /// operator set it.
    Load { variable: &'static str, set: bool },
}

/// The programs that one tool of a plan needs and that are not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lack {
    pub(crate) tool: Tool,
    /// Entries of the list of programs, as the manifest writes them.
    pub(crate) missing: Vec<String>,
}

impl Lack {
    /// What `function` of the script plugin `found` lacks.
    pub(crate) fn of_a_script(
        found: &DiscoveredPlugin,
        function: &str,
        missing: Vec<String>,
    ) -> Self {
        Self {
            tool: Tool::Function {
                plugin: found.manifest.name.clone(),
                function: function.to_string(),
                provided: found.origin == PluginOrigin::Bundled,
            },
            missing,
        }
    }

    /// The name `tumult tools install` takes for the tool.
    fn name(&self) -> String {
        match &self.tool {
            Tool::Function {
                plugin, function, ..
            } => format!("{plugin}/{function}"),
            Tool::Load { .. } => self.missing.join(", "),
        }
    }

    /// Whether Tumult may install for the tool: it provides the tool, and
    /// the operator names no other program for it.
    fn may_install(&self) -> bool {
        match self.tool {
            Tool::Function { provided, .. } => provided,
            Tool::Load { set, .. } => !set,
        }
    }
}

/// What the tools of `experiment` need and `path`, the path of the programs
/// of the steps, does not hold: each tool once, in the order of the plan.
pub(crate) fn lacks_of(
    experiment: &Experiment,
    plugins: &DiscoveryReport,
    path: &OsStr,
) -> Vec<Lack> {
    let mut lacks: Vec<Lack> = Vec::new();
    for (_, provider) in Place::providers_of(experiment) {
        let lack = match provider {
            Provider::Script {
                plugin, function, ..
            } => lack_of_a_script(plugins, plugin, function, path),
            Provider::Native {
                plugin, function, ..
            } => lack_of_a_native(plugin, function),
            Provider::Process { .. } => None,
        };
        lacks.extend(lack.filter(|lack| !lacks.contains(lack)));
    }
    let load = experiment.load.as_ref();
    lacks.extend(load.and_then(|load| crate::check::load_lack(load, path)));
    lacks
}

fn lack_of_a_script(
    plugins: &DiscoveryReport,
    plugin: &str,
    function: &str,
    path: &OsStr,
) -> Option<Lack> {
    let found = plugins.find(plugin)?;
    let missing = missing_on(found.manifest.function(function)?.programs, path);
    (!missing.is_empty()).then(|| Lack::of_a_script(found, function, missing))
}

/// A native plugin starts its program from the fixed system path.
fn lack_of_a_native(plugin: &str, function: &str) -> Option<Lack> {
    let (_, _, program) = NATIVE
        .iter()
        .find(|(owner, name, _)| cfg!(unix) && *owner == plugin && *name == function)?;
    let missing = missing_on(&[(*program).to_string()], &system_path());
    (!missing.is_empty()).then(|| Lack {
        tool: Tool::Function {
            plugin: plugin.to_string(),
            function: function.to_string(),
            provided: true,
        },
        missing,
    })
}

/// One package a run installs, and the tools that need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Planned {
    pub(crate) package: &'static str,
    tools: Vec<String>,
}

/// The packages a run of `experiment` installs before its first step for
/// `lacks`. `Ok(None)` when the operator does not let it install, or
/// nothing is missing.
///
/// # Errors
///
/// Why the setting of the operator does not help: a program has no package,
/// or this process can not install.
pub(crate) fn planned(
    experiment: &Experiment,
    lacks: &[Lack],
    policy: &ToolPolicy,
) -> Result<Option<(Manager, Vec<Planned>)>, String> {
    let Some(environment) = policy.installs_for(experiment) else {
        return Ok(None);
    };
    if lacks.is_empty() {
        return Ok(None);
    }
    let but = |why: &str| {
        format!("The tool policy lets a run install packages in {environment}, but {why}")
    };
    let system = System::this();
    let none = || but("not each of these programs has a package here that Tumult may install");
    let manager = system
        .manager()
        .filter(|_| !system.is_read_only())
        .ok_or_else(none)?;
    let mut planned: Vec<Planned> = Vec::new();
    for lack in lacks {
        for entry in &lack.missing {
            let package = package_of_entry(entry, manager)
                .filter(|_| lack.may_install())
                .ok_or_else(none)?;
            let tool = lack.name();
            match planned.iter_mut().find(|known| known.package == package) {
                Some(known) if known.tools.contains(&tool) => {}
                Some(known) => known.tools.push(tool),
                None => planned.push(Planned {
                    package,
                    tools: vec![tool],
                }),
            }
        }
    }
    match system.lacks_rights(manager) {
        Some(why) => Err(but(why)),
        None => Ok(Some((manager, planned))),
    }
}

/// How an approval, a dry run and the CLI name the packages of `planned`:
/// each with what installs it, when, and for which tools.
pub(crate) fn named(planned: Option<(Manager, Vec<Planned>)>) -> Vec<(String, String)> {
    let Some((manager, packages)) = planned else {
        return Vec::new();
    };
    packages
        .into_iter()
        .map(|planned| {
            (
                format!("package {}", planned.package),
                format!(
                    "{} installs it before the first step, for {}",
                    manager.name(),
                    planned.tools.join(", ")
                ),
            )
        })
        .collect()
}

/// Why the run of `experiment` can not start for `lacks`: `None` when
/// nothing is missing, or the run installs it.
pub(crate) fn refusal(
    experiment: &Experiment,
    lacks: &[Lack],
    policy: &ToolPolicy,
    path: &OsStr,
) -> Option<String> {
    let why = match planned(experiment, lacks, policy) {
        Ok(Some(_)) => return None,
        Ok(None) => None,
        Err(why) => Some(why),
    };
    let reasons: Vec<String> = lacks
        .iter()
        .map(|lack| in_words(lack, path, policy))
        .chain(why)
        .collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// Install what `experiment` lacks, when the operator lets it. `bound`
/// holds the names an approval of the run binds: another package is not
/// installed. Each package goes to `installed`, also one of an install that
/// failed or was stopped half way.
///
/// # Errors
///
/// Why the run can not start, for its caller. On a service the output of
/// the package manager goes to the log only.
pub(crate) fn for_the_run(
    experiment: &Experiment,
    plugins: &DiscoveryReport,
    policy: &ToolPolicy,
    path: impl Fn() -> std::ffi::OsString,
    bound: Option<&std::collections::BTreeSet<String>>,
    stop: Option<&CancellationToken>,
    installed: impl FnOnce(Vec<PackageRecord>),
) -> Result<(), String> {
    let lacks = || lacks_of(experiment, plugins, &path());
    let first = lacks();
    let Some((manager, packages)) = planned(experiment, &first, policy)? else {
        // The check of the plan, just before, refused what is missing.
        return Ok(());
    };
    // Also what the check under the lock keeps to: a wait can be long.
    let agreed: Vec<&'static str> = packages.iter().map(|planned| planned.package).collect();
    let names = named(Some((manager, packages)));
    let unbound = names
        .iter()
        .find(|(name, _)| bound.is_some_and(|bound| !bound.contains(name)));
    if let Some((name, _)) = unbound {
        return Err(format!(
            "the approval of the run does not bind the {name}, so nothing was installed and no \
             step ran"
        ));
    }
    // Asked again under the lock: another run may have installed some.
    let needed = || match planned(experiment, &lacks(), policy) {
        Ok(Some((_, packages))) => packages.iter().map(|planned| planned.package).collect(),
        _ => Vec::new(),
    };
    let stopped = || stop.is_some_and(CancellationToken::is_cancelled);
    let (made, why) = match System::this().install(manager, &agreed, needed, &stopped) {
        Ok(made) => (made, None),
        Err(broken) => (broken.installed, Some(broken.why)),
    };
    installed(records(made, manager, AskedBy::Setting));
    if let Some(why) = why {
        return Err(failed(&why, policy));
    }
    let still = lacks();
    if still.is_empty() {
        return Ok(());
    }
    let reasons: Vec<String> = still
        .iter()
        .map(|lack| in_words(lack, &path(), policy))
        .collect();
    Err(format!(
        "the packages were installed, but {}",
        reasons.join("; ")
    ))
}

/// The records of `installed`, each told in the log of this process.
fn records(installed: Vec<Installed>, manager: Manager, asked_by: AskedBy) -> Vec<PackageRecord> {
    installed
        .into_iter()
        .map(|installed| {
            tracing::info!(
                name: "tool.package.installed",
                {
                    package.name = installed.package,
                    package.version = %installed.version,
                    package.manager = manager.name(),
                    package.asked_by = asked_by.as_str(),
                },
                "Tumult installed a package"
            );
            PackageRecord {
                name: installed.package.to_string(),
                version: installed.version,
                manager: manager.name().to_string(),
                asked_by,
            }
        })
        .collect()
}

/// What the caller of a run is told of a failed install. The output of a
/// package manager may name a folder or a mirror of the host: a service
/// keeps it in its log.
fn failed(error: &InstallError, policy: &ToolPolicy) -> String {
    let InstallError::Failed(manager, status, _) = error else {
        return format!("{error}, so no step ran");
    };
    if policy.seat() == Seat::Cli {
        return format!("no step ran: {error}");
    }
    tracing::error!(
        name: "tool.package.failed",
        target: SERVICE_ONLY,
        { error.message = %error },
        "the package manager failed; the run did not start"
    );
    format!(
        "the package manager {manager} failed ({status}), so no step ran. The log of the server \
         holds its output"
    )
}

/// Why a step or the load can not start: `lack`, with `path`, where Tumult
/// looked, and how to get what is missing. The CLI, the daemon and MCP say
/// the same. The CLI adds the folders; on a service the caller learns no
/// folder of the host, and the log names them.
pub(crate) fn in_words(lack: &Lack, path: &OsStr, policy: &ToolPolicy) -> String {
    let listed = !policy.step_path().is_empty();
    let (programs, it) = match lack.missing.as_slice() {
        [one] => (format!("the program {one}"), "it"),
        many => (format!("the programs {}", many.join(", ")), "them"),
    };
    let needs = match &lack.tool {
        Tool::Function {
            plugin, function, ..
        } => format!("the function {plugin}/{function} needs {programs}"),
        Tool::Load { .. } => format!("the load needs {programs}"),
    };
    let place = if listed {
        "the step_path folders of the tool policy"
    } else {
        "the system folders of the steps"
    };
    let folders: Vec<String> = std::env::split_paths(path)
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(|folder| folder.display().to_string())
        .collect();
    if folders.is_empty() {
        return format!(
            "{needs}, and Tumult had no folder to look in: each of {place} is missing, or others \
             than its owner may write it. Ask the admin to fix the folders"
        );
    }
    let folders = folders.join(", ");
    let mut words = format!(
        "{needs}, and Tumult did not find {it} in {place}. {}. A program in another folder needs \
         that folder under step_path in the tool policy",
        how_to_get(lack, it, &System::this())
    );
    if policy.seat() == Seat::Cli {
        if let Tool::Load { variable, .. } = &lack.tool {
            words.push_str(". Or set ");
            words.push_str(variable);
            words.push_str(" to the full path of the program");
        }
        words.push_str(". Tumult looked in: ");
        words.push_str(&folders);
        return words;
    }
    tracing::warn!(
        name: "plugin.programs.missing",
        target: SERVICE_ONLY,
        needed_by = %lack.name(),
        programs = %lack.missing.join(", "),
        folders = %folders,
        "a run needs programs that are not in the folders of the steps"
    );
    words
}

/// How to get the missing programs of `lack`, named `it`, on `system`.
fn how_to_get(lack: &Lack, it: &str, system: &System) -> String {
    if !lack.may_install() {
        return match lack.tool {
            Tool::Function { .. } => format!(
                "The plugin is one of an admin folder, so Tumult installs nothing for it: ask \
                 the admin to install {it}"
            ),
            Tool::Load { .. } => {
                format!("The operator names another program for it: ask the admin to install {it}")
            }
        };
    }
    if system.is_read_only() {
        return format!(
            "This image does not hold {it}, and its file system is read-only, so nothing can be \
             installed here. Use an image that holds {it}"
        );
    }
    let Some(manager) = system.manager() else {
        let places = lack.missing.iter().filter_map(|entry| elsewhere(entry));
        return std::iter::once(format!(
            "Tumult knows no package manager here, so install {it} by hand"
        ))
        .chain(places.map(without_its_end))
        .collect::<Vec<_>>()
        .join(". ");
    };
    let order = order_of(&lack.missing, manager);
    let mut sentences = Vec::new();
    if !order.packages.is_empty() {
        sentences.push(format!(
            "Install {} with: tumult tools install {}",
            if order.without.is_empty() {
                it
            } else {
                "the others"
            },
            lack.name()
        ));
    }
    sentences.extend(order.without);
    sentences.join(". ")
}

/// `text` without the point at its end: the sentences are joined with one.
fn without_its_end(text: &str) -> String {
    text.trim_end_matches('.').to_string()
}

/// What one package manager can do for a list of missing programs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// The packages, each once.
    pub packages: Vec<&'static str>,
    /// One sentence, with no point at its end, for each program that no
    /// package of the manager holds.
    pub without: Vec<String>,
}

/// The packages of `manager` for the entries `missing`.
#[must_use]
pub fn order_of(missing: &[String], manager: Manager) -> Order {
    let mut order = Order {
        packages: Vec::new(),
        without: Vec::new(),
    };
    for entry in missing {
        match package_of_entry(entry, manager) {
            Some(package) if order.packages.contains(&package) => {}
            Some(package) => order.packages.push(package),
            None => order.without.push(format!(
                "No package of {} holds {}. {}",
                manager.name(),
                entry.replace('|', " or "),
                without_its_end(elsewhere(entry).unwrap_or("Install it by hand"))
            )),
        }
    }
    order
}

/// The programs of `tool` that are not on this machine: what `tumult tools
/// install <tool>` installs. `tool` is a bundled plugin, `<plugin>/<function>`,
/// `k6` or `oha`.
///
/// # Errors
///
/// Returns why Tumult installs nothing for `tool`: it is not a tool Tumult
/// provides, or it is a plugin of an admin folder, whose programs the text
/// lists.
pub fn missing_of_tool(tool: &str, policy: &ToolPolicy) -> Result<Vec<String>, String> {
    let path = crate::check::path_of_the_programs(policy);
    let (plugin, function) = match tool.split_once('/') {
        Some((plugin, function)) => (plugin, Some(function)),
        None => (tool, None),
    };
    let wanted = |name: &str| function.is_none_or(|function| function == name);
    if LOAD_TOOLS.contains(&tool) {
        return Ok(missing_on(&[tool.to_string()], &path));
    }
    if let Some(native) = crate::native_registry().get(plugin) {
        if !native.functions().iter().any(|name| wanted(name)) {
            return Err(format!("{plugin} has no function of that name"));
        }
        let programs: Vec<String> = NATIVE
            .iter()
            .filter(|(owner, name, _)| *owner == plugin && wanted(name))
            .map(|(_, _, program)| (*program).to_string())
            .collect();
        return Ok(missing_on(&programs, &system_path()));
    }
    let plugins = crate::policy::plugins_of(policy);
    let Some(found) = plugins.find(plugin) else {
        return Err(format!(
            "{tool:?} is no tool of Tumult. Name a bundled plugin such as tumult-stress, one of \
             its functions such as tumult-stress/cpu-stress, k6 or oha. `tumult discover` lists \
             them"
        ));
    };
    let actions = found
        .manifest
        .actions
        .iter()
        .map(|a| (&a.name, &a.programs));
    let probes = found.manifest.probes.iter().map(|p| (&p.name, &p.programs));
    let functions: Vec<&Vec<String>> = actions
        .chain(probes)
        .filter(|(name, _)| wanted(name))
        .map(|(_, programs)| programs)
        .collect();
    if functions.is_empty() {
        return Err(format!("{plugin} has no function of that name"));
    }
    let mut programs: Vec<String> = functions.into_iter().flatten().cloned().collect();
    programs.sort();
    programs.dedup();
    if !matches!(found.origin, PluginOrigin::Bundled) {
        return Err(format!(
            "{plugin} is a plugin of an admin folder, so Tumult installs nothing for it. It \
             needs these programs: {}",
            programs.join(", ")
        ));
    }
    Ok(missing_on(&programs, &path))
}

/// Install with `manager` the packages for the programs of `tool` that are
/// still missing, for the person who saw the list `shown` and said yes: no
/// other package is installed. Gives each package that was installed, and
/// why not every one was.
pub fn for_a_person(
    tool: &str,
    policy: &ToolPolicy,
    (manager, shown): (Manager, &[&'static str]),
    stop: Stop<'_>,
) -> (Vec<PackageRecord>, Option<InstallError>) {
    let needed = || {
        let missing = missing_of_tool(tool, policy).unwrap_or_default();
        order_of(&missing, manager).packages
    };
    let (made, why) = match System::this().install(manager, shown, needed, stop) {
        Ok(made) => (made, None),
        Err(broken) => (broken.installed, Some(broken.why)),
    };
    (records(made, manager, AskedBy::Person), why)
}
