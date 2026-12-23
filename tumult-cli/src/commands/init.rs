//! Experiment scaffolding (`init`) and the print of a dry run.

use std::path::Path;

use anyhow::{bail, Result};

use tumult_authoring::{build_catalog, encode_experiment};
use tumult_core::types::{Experiment, Provider};

// ── Init command ──────────────────────────────────────────────

/// # Errors
///
/// Returns an error if the file already exists or cannot be written.
#[must_use = "callers must handle init errors"]
pub fn cmd_init(plugin: Option<&str>) -> Result<()> {
    init_at(Path::new("experiment.toon"), plugin)
}

pub(crate) fn init_at(path: &Path, plugin: Option<&str>) -> Result<()> {
    if path.exists() {
        bail!(
            "{} already exists — remove it first or use a different name",
            path.display()
        );
    }

    let experiment = match plugin {
        None => tumult_authoring::starter()?,
        Some(plugin) => tumult_authoring::starter_for(&build_catalog(), plugin)?,
    };
    std::fs::write(path, encode_experiment(&experiment)?)?;

    crate::outln!("Created {} from the starter template", path.display());
    if let Some(p) = plugin {
        crate::outln!("{}", plugin_next_step(p, &experiment));
    }
    crate::outln!("Edit the file to configure your experiment, then run:");
    crate::outln!("  tumult run {}", path.display());

    Ok(())
}

/// What to do next with a file started for `plugin`. A script plugin's
/// first probe opens the method; a native plugin gets the plain starter.
fn plugin_next_step(plugin: &str, experiment: &Experiment) -> String {
    let first = experiment.method.first();
    let Some(step) = first.filter(
        |s| matches!(&s.provider, Provider::Script { plugin: named, .. } if named == plugin),
    ) else {
        return format!(
            "{plugin} is a native plugin, so the file is the plain starter: add a step and a \
             fault of {plugin} to the method."
        );
    };
    format!(
        "The first step reads {plugin}::{}. Set its arguments, and add a fault of {plugin}.",
        step.name
    )
}

/// Print what a dry run of `experiment` says. `tool_policy` holds a line
/// for each step that runs under an entry of the admin.
pub(crate) fn print_dry_run(experiment: &Experiment, tool_policy: &[String]) {
    crate::out!(
        "{}",
        tumult_exec::plan_text::dry_run(experiment, tool_policy)
    );
}
