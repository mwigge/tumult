//! Script plugin dispatch: resolve a `type: script` provider among the
//! plugins the tool policy lets a step run, and run the manifest-declared
//! script from the private copy of the run via
//! [`tumult_plugin::executor::execute_script_until`].

use std::collections::HashMap;

use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityOutcome;
use tumult_core::sync_bridge::sync_await;
use tumult_plugin::arguments::arguments_of_a_step;
use tumult_plugin::discovery::{DiscoveryReport, ALLOW_PLUGIN};
use tumult_plugin::executor::execute_script_until;

use super::{fired, timeout_of};

/// What a script step takes of its run: the private copies of the plugins
/// and the small environment of its steps.
#[derive(Clone, Copy)]
pub(super) struct OfTheRun<'a> {
    pub(super) copies: &'a crate::copies::RunCopies,
    pub(super) base: &'a tumult_core::spawn::environment::StepEnvironment,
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
pub(super) fn execute_script_provider(
    run: &OfTheRun<'_>,
    report: &DiscoveryReport,
    plugin: &str,
    function: &str,
    arguments: &HashMap<String, String>,
    timeout_s: Option<&f64>,
    stop: Option<&CancellationToken>,
) -> ActivityOutcome {
    let OfTheRun { copies, base } = *run;
    let start = std::time::Instant::now();
    let timeout = match timeout_of(timeout_s) {
        Ok(timeout) => timeout,
        Err(reason) => {
            return ActivityOutcome {
                success: false,
                output: None,
                error: Some(reason),
                duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            };
        }
    };

    let warnings = if report.warnings.is_empty() {
        String::new()
    } else {
        format!("; discovery warnings: {}", report.warnings.join("; "))
    };

    if let Some(refused) = report.refusal_of(plugin) {
        return ActivityOutcome {
            success: false,
            output: None,
            error: Some(refused.reason.clone()),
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
    let script_rel = discovered
        .manifest
        .actions
        .iter()
        .find(|a| a.name == function)
        .map(|a| &a.script)
        .or_else(|| {
            discovered
                .manifest
                .probes
                .iter()
                .find(|p| p.name == function)
                .map(|p| &p.script)
        });
    let Some(script_rel) = script_rel else {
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

    let arguments = match arguments_of_a_step(plugin, arguments) {
        Ok(arguments) => arguments,
        Err(refused) => {
            return ActivityOutcome {
                success: false,
                output: None,
                error: Some(refused.to_string()),
                duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            };
        }
    };
    let root = match copies.root_of(discovered) {
        Ok(root) => root,
        Err(reason) => {
            return ActivityOutcome {
                success: false,
                output: None,
                error: Some(reason),
                duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            };
        }
    };
    let script_path = root.join(script_rel);

    let result = sync_await(execute_script_until(
        &script_path,
        &root,
        &arguments,
        base,
        timeout,
        fired(stop),
    ));
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    match result {
        Ok(result) => {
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
                    Some(format!(
                        "script '{}' failed ({status})",
                        script_rel.display()
                    ))
                } else {
                    Some(stderr.to_string())
                },
                duration_ms,
            }
        }
        Err(e) => ActivityOutcome {
            success: false,
            output: None,
            error: Some(e.to_string()),
            duration_ms,
        },
    }
}
