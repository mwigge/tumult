//! Script plugin dispatch: resolve a `type: script` provider among the
//! plugins the tool policy lets a step run, and run the manifest-declared
//! script from the private copy of the run via
//! [`tumult_plugin::executor::execute_script_on`].

use std::collections::HashMap;

use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityOutcome;
use tumult_core::sync_bridge::sync_await;
use tumult_core::tool_policy::{LoadPlaces, ToolPolicy};
use tumult_plugin::arguments::arguments_of_a_step;
use tumult_plugin::declared::RUN_DIR;
use tumult_plugin::discovery::{DiscoveredPlugin, DiscoveryReport, PluginOrigin, ALLOW_PLUGIN};
use tumult_plugin::executor::{execute_script_on, ExecutorError};

use super::{fired, timeout_of};
use tumult_core::types::{MAX_SCRIPT_TIMEOUT_S, SCRIPT_TIMEOUT_S};

/// What a script step takes of its run: the private copies of the plugins
/// and the small environment of its steps.
#[derive(Clone, Copy)]
pub(super) struct OfTheRun<'a> {
    pub(super) copies: &'a crate::copies::RunCopies,
    pub(super) base: &'a tumult_core::spawn::environment::StepEnvironment,
    /// The tool policy of the run, which names the folders of load scripts.
    pub(super) policy: &'a ToolPolicy,
    /// The folders of load scripts the run read, and their copies.
    pub(super) load_folders: &'a crate::load_folder::LoadFolders,
    /// The path the programs of its steps are looked up on.
    pub(super) programs: &'a std::ffi::OsStr,
    /// The programs of its steps that did not end.
    pub(super) stuck: &'a crate::process::StuckSteps,
}

/// Dispatch a script provider call to the discovered plugin's script.
///
/// The plugin manifest is resolved among `report`, the plugins the tool
/// policy lets a step run ([`crate::policy::plugins_of`]), and the script
/// runs from the private copy `copies` of the run;
/// `function` names an entry in its `actions` (falling back to `probes`).
/// The text values in `arguments` reach the script as `TUMULT_*`
/// environment variables (`dns_domain` → `TUMULT_DNS_DOMAIN`), as the rules
/// of [`tumult_plugin::arguments`] give them.
///
/// Lookup failures name what is available, mirroring the native registry's
/// `UnknownPlugin`/`UnknownFunction` style, and append any discovery
/// warnings so a skipped path or malformed manifest is visible instead of
/// silently shrinking the available set.
///
/// The script runs from the private copy of its plugin, in the small
/// environment of its run: both are in `run`.
///
/// A `stop` that fires ends the script and the children it started.
///
/// # Panics
///
/// Panics if called from outside a Tokio multi-threaded runtime context; see
/// [`sync_await`].
#[allow(clippy::too_many_arguments)]
pub(super) fn execute_script_provider(
    run: &OfTheRun<'_>,
    report: &DiscoveryReport,
    plugin: &str,
    function: &str,
    arguments: &HashMap<String, String>,
    timeout_s: Option<&f64>,
    stop: Option<&CancellationToken>,
) -> ActivityOutcome {
    let OfTheRun {
        copies,
        base,
        policy,
        load_folders,
        ..
    } = *run;
    let start = std::time::Instant::now();
    let refused = |reason: String| ActivityOutcome {
        success: false,
        output: None,
        error: Some(reason),
        duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    };
    let timeout = match script_timeout(timeout_s) {
        Ok(timeout) => Some(timeout),
        Err(reason) => return refused(reason),
    };

    let warnings = if report.warnings.is_empty() {
        String::new()
    } else {
        format!("; discovery warnings: {}", report.warnings.join("; "))
    };

    if let Some(refusal) = report.refusal_of(plugin) {
        return ActivityOutcome {
            success: false,
            output: None,
            error: Some(refusal.reason.clone()),
            duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        };
    }
    let Some(discovered) = report.find(plugin) else {
        let available = report
            .plugins
            .iter()
            .map(|p| p.manifest.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return ActivityOutcome {
            success: false,
            output: None,
            error: Some(format!(
                "unknown script plugin: {plugin} (available: {available}){warnings}; \
                 a script plugin runs only if it is bundled in the binary or an admin allows \
                 its folder with: {ALLOW_PLUGIN} <folder>"
            )),
            duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        };
    };

    // Actions first, then probes — a probe activity names a manifest probe.
    let Some(declared) = discovered.manifest.function(function) else {
        let available = discovered
            .manifest
            .actions
            .iter()
            .map(|a| a.name.as_str())
            .chain(discovered.manifest.probes.iter().map(|p| p.name.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        return ActivityOutcome {
            success: false,
            output: None,
            error: Some(format!(
                "unknown {plugin} action: {function} (available: {available}){warnings}"
            )),
            duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        };
    };
    let script_rel = declared.script;

    let mut arguments = match arguments_of_a_step(plugin, function, declared.arguments, arguments) {
        Ok(arguments) => arguments,
        Err(refused_argument) => return refused(refused_argument.to_string()),
    };
    let root = match copies.root_of(discovered) {
        Ok(root) => root,
        Err(reason) => return refused(reason),
    };
    if let Err(reason) = settle_load_script(
        policy,
        (load_folders, copies),
        discovered,
        &root,
        &mut arguments,
    ) {
        return refused(reason);
    }
    let missing = tumult_plugin::programs::missing_on(declared.programs, run.programs);
    if !missing.is_empty() {
        return refused(missing_programs(
            plugin,
            function,
            &missing,
            run.programs,
            policy,
        ));
    }
    let programs = match copies.programs_of(discovered, function, declared.programs, run.programs) {
        Ok(programs) => programs,
        Err(reason) => return refused(reason),
    };
    match copies.run_folder_of(discovered) {
        Ok(folder) => {
            arguments.insert(RUN_DIR.to_string(), folder.display().to_string());
        }
        Err(reason) => return refused(reason),
    }
    let script_path = root.join(script_rel);

    let result = sync_await(execute_script_on(
        &script_path,
        &root,
        &arguments,
        base,
        &programs,
        timeout,
        fired(stop),
    ));
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    match result {
        Ok(result) => outcome_of(&result, script_rel, duration_ms),
        Err(e) => ActivityOutcome {
            success: false,
            output: None,
            error: Some(words_of(&e, run.stuck)),
            duration_ms,
        },
    }
}

/// The outcome of the script `script`, which ended with `result`.
fn outcome_of(
    result: &tumult_plugin::executor::ScriptResult,
    script: &std::path::Path,
    duration_ms: u64,
) -> ActivityOutcome {
    let success = result.succeeded();
    let stdout = result.stdout.trim();
    let stderr = result.stderr.trim();
    ActivityOutcome {
        success,
        output: if stdout.is_empty() {
            None
        } else {
            Some(stdout.to_string())
        },
        error: if success {
            if stderr.is_empty() {
                None
            } else {
                Some(stderr.to_string())
            }
        } else if stderr.is_empty() {
            let status = result.exit_status.code().map_or_else(
                || "termination by signal".to_string(),
                |code| format!("exit code {code}"),
            );
            Some(format!("script '{}' failed ({status})", script.display()))
        } else {
            Some(stderr.to_string())
        },
        duration_ms,
    }
}

/// The words on `error` for the reader of the step. A script that still runs
/// is noted as `stuck` and named.
fn words_of(error: &ExecutorError, stuck: &crate::process::StuckSteps) -> String {
    match error {
        ExecutorError::NotEnded { why, pid } => format!("{why}; {}", stuck.note(*pid)),
        other => other.to_string(),
    }
}

/// Why a step of `function` of `plugin` can not start: `missing`, the
/// programs its manifest declares, are not in a folder of `path`, the path
/// Tumult looked on: the `step_path` of `policy`, else the system folders
/// of the steps. Names the declared programs and no value of the step. On
/// the CLI it names the folders too; on a service the caller learns no
/// folder of the host, and the log of the service names them.
pub(crate) fn missing_programs(
    plugin: &str,
    function: &str,
    missing: &[String],
    path: &std::ffi::OsStr,
    policy: &ToolPolicy,
) -> String {
    let listed = !policy.step_path().is_empty();
    let (programs, it) = match missing {
        [one] => (format!("the program {one}"), "it"),
        _ => (format!("the programs {}", missing.join(", ")), "them"),
    };
    let folders: Vec<String> = std::env::split_paths(path)
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(|folder| folder.display().to_string())
        .collect();
    let (place, fix) = if listed {
        (
            "the step_path folders of the tool policy",
            format!("add the folder that holds {it} to step_path"),
        )
    } else {
        (
            "the system folders of the steps",
            format!("list the folder that holds {it} under step_path"),
        )
    };
    let needs = format!("the function {plugin}/{function} needs {programs}");
    if folders.is_empty() {
        return format!(
            "{needs}, and Tumult had no folder to look in: each of {place} is missing, or others \
             than its owner may write it. Ask the admin to fix the folders"
        );
    }
    let folders = folders.join(", ");
    if policy.seat() == tumult_core::tool_policy::Seat::Cli {
        return format!(
            "{needs}, and Tumult did not find {it} in {place}: {folders}. Install {it} in one of \
             these folders, or ask the admin to {fix} in the tool policy"
        );
    }
    tracing::warn!(
        name: "plugin.programs.missing",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        plugin = %plugin,
        function = %function,
        programs = %missing.join(", "),
        folders = %folders,
        "a step needs programs that are not in the folders of the steps"
    );
    format!(
        "{needs}, and Tumult did not find {it} in {place}. Ask the admin to install {it} there, \
         or to {fix} in the tool policy. The log of the server names the folders"
    )
}

/// The plugin whose `k6-start` step takes a load script.
pub(crate) const LOAD_PLUGIN: &str = "tumult-loadtest";

/// The argument that names the load script.
pub(crate) const LOAD_SCRIPT: &str = "k6_script";

/// How long a script step may run: its `timeout_s`, or
/// [`SCRIPT_TIMEOUT_S`] when it gives none, and never more than
/// [`MAX_SCRIPT_TIMEOUT_S`]. When the time is up, the process group of the
/// script is killed.
///
/// # Errors
///
/// Returns why `timeout_s` is no time a script step may run.
fn script_timeout(timeout_s: Option<&f64>) -> Result<std::time::Duration, String> {
    if let Some(seconds) = timeout_s.filter(|seconds| **seconds > MAX_SCRIPT_TIMEOUT_S) {
        return Err(format!(
            "invalid timeout_s: a script step runs at most {MAX_SCRIPT_TIMEOUT_S} seconds, got \
             {seconds}"
        ));
    }
    let given = timeout_of(timeout_s)?;
    Ok(given.unwrap_or(std::time::Duration::from_secs_f64(SCRIPT_TIMEOUT_S)))
}

/// The folder of the private copy of the bundled load plugin, where its
/// k6 scripts are, made for the run if it is not yet. `None` when the
/// plugin is not bundled here or the copy can not be made; the second is
/// logged.
pub(crate) fn bundled_load_root(
    plugins: &DiscoveryReport,
    copies: &crate::copies::RunCopies,
) -> Option<std::path::PathBuf> {
    let plugin = plugins
        .find(LOAD_PLUGIN)
        .filter(|plugin| plugin.origin == PluginOrigin::Bundled)?;
    copies
        .root_of(plugin)
        .map_err(|reason| {
            tracing::error!(
                name: "load.bundled_scripts",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { reason = %reason },
                "the bundled k6 scripts could not be copied for the run"
            );
        })
        .ok()
}

/// Give the `k6_script` of a step of the bundled load plugin as the full
/// path the rule of the tool policy takes
/// ([`ToolPolicy::load_script`]), the rule of the `load:` block. The files
/// of the bundled plugin, in the copy `root` of the run, are bundled
/// scripts, and a script of a listed folder is the one in the copy of the
/// run.
fn settle_load_script(
    policy: &ToolPolicy,
    (load_folders, copies): (&crate::load_folder::LoadFolders, &crate::copies::RunCopies),
    discovered: &DiscoveredPlugin,
    root: &std::path::Path,
    arguments: &mut HashMap<String, String>,
) -> Result<(), String> {
    if discovered.manifest.name != LOAD_PLUGIN || discovered.origin != PluginOrigin::Bundled {
        return Ok(());
    }
    let Some((name, given)) = arguments
        .iter()
        .find(|(name, _)| name.as_str() == LOAD_SCRIPT)
        .map(|(name, value)| (name.clone(), value.clone()))
    else {
        return Ok(());
    };
    let places = LoadPlaces {
        bundled: vec![root.to_path_buf()],
        copied: load_folders
            .copy_for(policy, copies, std::path::Path::new(&given))?
            .into_iter()
            .collect(),
        ..LoadPlaces::of_this_process()
    };
    let path = policy.load_script(std::path::Path::new(&given), &places)?;
    let path = path
        .into_os_string()
        .into_string()
        .map_err(|_| format!("the load script {given} is not a UTF-8 path"))?;
    arguments.insert(name, path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_step_without_a_timeout_runs_five_minutes_and_none_runs_over_an_hour() {
        assert_eq!(
            script_timeout(None),
            Ok(std::time::Duration::from_secs(300))
        );
        assert_eq!(
            script_timeout(Some(&3600.0)),
            Ok(std::time::Duration::from_secs(3600))
        );
        assert_eq!(
            script_timeout(Some(&0.5)),
            Ok(std::time::Duration::from_millis(500))
        );
        let refused = script_timeout(Some(&3600.5)).unwrap_err();
        assert!(refused.contains("at most 3600 seconds"), "{refused}");
        assert!(script_timeout(Some(&-1.0)).is_err());
    }

    /// The k6 script rule of a step holds for the bundled load plugin. A
    /// plugin of an admin with the same name runs its own files, and its
    /// arguments stay as the step gave them.
    #[test]
    fn the_load_script_of_a_plugin_of_an_admin_stays_as_given() {
        let mut plugin = tumult_plugin::discovery::bundled()
            .find(LOAD_PLUGIN)
            .cloned()
            .expect("the bundled load plugin");
        plugin.origin = PluginOrigin::Admin {
            folder: std::path::PathBuf::from("/srv/plugins/load"),
        };
        let mut arguments = HashMap::from([(LOAD_SCRIPT.to_string(), "load.js".to_string())]);

        let settled = settle_load_script(
            &ToolPolicy::without_file(),
            (
                &crate::load_folder::LoadFolders::default(),
                &crate::copies::RunCopies::default(),
            ),
            &plugin,
            std::path::Path::new("/srv/copy"),
            &mut arguments,
        );

        assert_eq!(settled, Ok(()));
        assert_eq!(arguments[LOAD_SCRIPT], "load.js");
    }

    #[test]
    fn a_script_that_still_runs_is_named_and_kept_for_the_last_look() {
        let stuck = crate::process::StuckSteps::new(crate::left_behind::Reader::Caller);
        let stopped = words_of(&ExecutorError::Stopped, &stuck);
        assert_eq!(stopped, "script stopped before it finished");
        assert!(stuck.pids().is_empty());

        let still_runs = ExecutorError::NotEnded {
            why: "script timed out after 1s".into(),
            pid: Some(4242),
        };
        let words = words_of(&still_runs, &stuck);
        assert!(words.starts_with("script timed out after 1s; "), "{words}");
        assert!(words.contains("still runs"), "{words}");
        assert!(stuck.pids().contains(&4242));
    }
}
