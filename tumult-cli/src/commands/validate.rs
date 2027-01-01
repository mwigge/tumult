//! Experiment validation, plugin discovery, and path-safety helpers.

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::Path;
use std::sync::Arc;

use anyhow::{bail, Context, Result};

use tumult_core::engine::{
    fill_in, flatten_secrets, parse_experiment, resolve_config, resolve_secrets,
};
use tumult_core::tool_policy::{Reader, ToolPolicy};
use tumult_core::types::{Experiment, Layer};
use tumult_plugin::native::{NativeArgs, NativeExecutorRegistry};
use tumult_plugin::registry::PluginRegistry;

// ── Validate command ──────────────────────────────────────────

/// `vars` are the `--var` values the run will get: they fill `${...}`
/// placeholders the way the run fills them.
///
/// # Errors
///
/// Returns an error if the file cannot be read, parsed, or fails validation,
/// or if it holds a `${...}` placeholder that nothing fills.
#[must_use = "callers must handle validation errors"]
pub fn cmd_validate<S: BuildHasher>(
    experiment_path: &Path,
    vars: &HashMap<String, String, S>,
) -> Result<()> {
    let experiment = read_experiment(experiment_path)?;
    let policy = tool_policy()?;
    check_experiment(&experiment, vars, &policy)?;

    // Validate configuration references
    let config_result = resolve_config(&experiment.configuration);
    let secrets_result = resolve_secrets(&experiment.secrets);
    // The tool policy judges the plan as the run fills it in: with the
    // `--var` values, and the configuration and secrets that resolve.
    let config = config_result.as_ref().cloned().unwrap_or_default();
    let secrets = secrets_result
        .as_ref()
        .map(flatten_secrets)
        .unwrap_or_default();
    // A value that is not there yet leaves the verdict to the run, which
    // judges the plan once it is filled in.
    let plugins = tumult_exec::policy::plugins_of(&policy);
    let mut looks = tumult_exec::layer::looks_from(&experiment, &experiment, &plugins);
    let admin = match fill_in(experiment.clone(), vars, &config, &secrets) {
        Ok(filled) => {
            super::run::validate_filled_in(&filled)?;
            looks = tumult_exec::layer::looks_from(&experiment, &filled, &plugins);
            Ok(clear_plan(&filled, &policy)?)
        }
        Err(error) => Err(format!(
            "Tool policy: WARNING — judged when the run fills in the values: {error}"
        )),
    };

    crate::outln!("Experiment: {}", experiment.title);
    if let Some(ref desc) = experiment.description {
        crate::outln!("Description: {desc}");
    }
    crate::outln!("Tags: {}", experiment.tags.join(", "));
    crate::outln!("Method steps: {}", experiment.method.len());
    crate::outln!("Rollback steps: {}", experiment.rollbacks.len());

    if let Some(ref hypothesis) = experiment.steady_state_hypothesis {
        crate::outln!(
            "Hypothesis: {} ({} probes)",
            hypothesis.title,
            hypothesis.probes.len()
        );
    }

    for line in &looks {
        crate::outln!("{line}");
    }

    if experiment.estimate.is_some() {
        crate::outln!("Estimate: present (Phase 0)");
    }
    if experiment.baseline.is_some() {
        crate::outln!("Baseline: a run measures it before the fault (tolerances stay as written)");
    }
    if let Some(mapping) = &experiment.regulatory {
        crate::outln!("Regulatory: mapped");
        for requirement in &mapping.requirements {
            if let Some(id) =
                tumult_core::compliance::run_requirement_id(&mapping.frameworks, &requirement.id)
            {
                crate::outln!("  {} is the DORA requirement {id}", requirement.id);
            }
        }
        if !mapping.scenarios.is_empty() {
            crate::outln!("  plan scenarios: {}", mapping.scenarios.join(", "));
        }
    }

    // Report config/secret resolution
    if config_result.is_err() || secrets_result.is_err() {
        crate::outln!("Filled values: WARNING, not checked here: the run checks them");
    }
    match config_result {
        Ok(_) => crate::outln!("Configuration: all values resolved"),
        Err(e) => crate::outln!("Configuration: WARNING — {e}"),
    }
    match secrets_result {
        Ok(_) => crate::outln!("Secrets: all values resolved"),
        Err(e) => crate::outln!("Secrets: WARNING — {e}"),
    }
    match &admin {
        Ok(admin) => tumult_exec::plan_text::tool_verdict_lines(admin)
            .iter()
            .for_each(|line| crate::outln!("{line}")),
        Err(warning) => crate::outln!("{warning}"),
    }

    for line in tumult_intelligence::agent_policy::warning_lines(&experiment, Some(&policy)) {
        crate::outln!("{line}");
    }

    // This machine may not be the one that runs the file.
    if let Some(missing) = tumult_exec::check::missing_programs(&experiment, &policy) {
        crate::outln!("Programs: WARNING, a run on this machine is refused: {missing}");
    }

    for line in tumult_exec::check::packages_to_install(&experiment, &policy) {
        crate::outln!("Programs: {line}");
    }

    crate::outln!("\nValidation passed.");
    Ok(())
}

// ── The checks before a run ───────────────────────────────────

/// A `GameDay` journal (`.gameday.journal.toon`, with a top-level
/// `gameday_id`) is the record of a `tumult gameday run`, not an
/// experiment. Point at the command that reads it, in the words of
/// [`gameday_file_hint`].
fn gameday_journal_hint(path: &Path, content: &str) -> Option<String> {
    let name = path.to_str()?;
    let named_like_one = name.ends_with(".gameday.journal.toon");
    let has_gameday_id = content.lines().any(|line| line.starts_with("gameday_id:"));
    if !named_like_one && !has_gameday_id {
        return None;
    }
    let gameday_file = name
        .strip_suffix(".journal.toon")
        .filter(|_| named_like_one)
        .map_or_else(
            || "<the GameDay file>".to_string(),
            |stem| format!("{stem}.toon"),
        );
    Some(format!(
        "{name} looks like a GameDay journal, which `tumult validate` and `tumult run` do \
         not read: read it with `tumult gameday analyze {gameday_file}`"
    ))
}

/// `error` with the file `path` in each command that asks for it, and who the
/// admin is. A refusal of the tool policy does not know the file. Any other
/// error, and one of a path that a shell reads as more than a name, stays.
#[must_use]
pub fn name_the_file(error: anyhow::Error, path: &Path) -> anyhow::Error {
    const FILE: &str = "<experiment file>";
    let said = error.to_string();
    if !said.contains(FILE) {
        return error;
    }
    let shown = path.display().to_string();
    let plain = !shown.starts_with('-')
        && shown
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'));
    let said = if plain {
        said.replace(FILE, &shown)
    } else {
        said
    };
    anyhow::anyhow!("{said}\nOn a machine of your own, you are the admin.")
}

/// Read the experiment file at `experiment_path`: at most 10 MB, then
/// parsed. A file that looks like a `GameDay` gets a hint to the command
/// that reads it. `tumult validate` and `tumult run` read a file with it.
///
/// # Errors
///
/// Returns an error if the file is too large, cannot be read, or does not
/// parse as an experiment.
pub(crate) fn read_experiment(experiment_path: &Path) -> Result<Experiment> {
    use tumult_core::toon::old_form;
    // S-C3: File size limit before deserialization (10MB max).
    let file_size = std::fs::metadata(experiment_path).map_or(0, |m| m.len());
    if file_size > 10 * 1024 * 1024 {
        bail!(
            "experiment file too large ({} bytes, max 10MB): {}",
            file_size,
            experiment_path.display()
        );
    }

    let content = std::fs::read_to_string(experiment_path).map_err(|error| {
        anyhow::anyhow!(super::files::cannot_read(
            experiment_path,
            &error,
            super::files::NO_EXPERIMENT
        ))
    })?;

    match parse_experiment(&content) {
        Ok(experiment) => {
            warn_of_an_old_form(experiment_path, old_form::<Experiment>(&content));
            Ok(experiment)
        }
        Err(e) => {
            let hint = gameday_journal_hint(experiment_path, &content)
                .or_else(|| gameday_file_hint(experiment_path, &content));
            if let Some(hint) = hint {
                bail!(
                    "Tumult cannot read '{}': {e}\n\nhint: {hint}",
                    experiment_path.display()
                );
            }
            Err(e).with_context(|| format!("Tumult cannot read '{}'", experiment_path.display()))
        }
    }
}

/// Warn when the file at `path` is in a form that only the versions up to
/// 3.1.1 read: `old_form` says what to write now.
pub(crate) fn warn_of_an_old_form(path: &Path, old_form: Option<String>) {
    if let Some(said) = old_form {
        crate::errln!("warning: {} is in {said}", path.display());
    }
}

/// Every check of an experiment before its first step: the file, its
/// regulatory block, its `${...}` placeholders with the `--var` values
/// `vars`, and what its steps, guards and controls call. `tumult validate`,
/// `tumult run`, `tumult run --dry-run` and `tumult gameday run` call it, so
/// they refuse the same files with the same words. It reads files only and
/// runs nothing.
///
/// # Errors
///
/// Returns the error of the first check that fails.
pub(crate) fn check_experiment<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
    policy: &ToolPolicy,
) -> Result<()> {
    // A plugin folder that was left out is printed, so it does not
    // silently shrink the plugins there are.
    let warn = |warning: &str| crate::errln!("warning: {warning}");
    Ok(tumult_exec::check::check_under(
        experiment, vars, policy, warn,
    )?)
}

/// Let the listings of this command (the catalog, the recommendations and
/// the coverage gaps) show the script plugins a run may use: the bundled
/// ones and those of the admin folders of the tool policy. The texts name
/// the folder of an admin plugin on the host when `host_paths`.
pub fn list_the_plugins_a_run_may_use(host_paths: bool) {
    tumult_plugin::discovery::set_host_paths_shown(host_paths);
    tumult_exec::list_plugins_under(Reader::Cli);
}

/// The tool policy of the CLI: `/etc/tumult/tools.toon`, else
/// `~/.tumult/tools.toon`, else none, which allows the tools Tumult
/// provides only.
///
/// # Errors
///
/// Returns an error when a policy file exists but can not be read, others
/// may write it, or it does not parse: no run starts then.
pub(crate) fn tool_policy() -> Result<Arc<ToolPolicy>> {
    // The operator names the environment, in the environment of the CLI: a
    // file never does.
    let environment = tumult_core::environment::of_this_process();
    let policy = tumult_exec::load_policy(&Reader::Cli)?;
    Ok(Arc::new(policy.in_environment(environment.as_deref())))
}

/// The verdict of `policy` on `experiment`, its values filled in, before
/// the first step: a line for each step that runs under an entry of the
/// admin. The run warns of each in its log when it starts.
///
/// # Errors
///
/// Returns the refusal, with one line for each refused step and how an
/// admin allows a step.
pub(crate) fn clear_plan(experiment: &Experiment, policy: &ToolPolicy) -> Result<Vec<String>> {
    Ok(tumult_exec::check::clear_plan(experiment, policy)?)
}

/// [`clear_plan`] of a run that starts here, or of its dry run: a program
/// that is not on this machine refuses the plan too.
///
/// # Errors
///
/// As [`clear_plan`], and for a missing program.
pub(crate) fn clear_to_start(experiment: &Experiment, policy: &ToolPolicy) -> Result<Vec<String>> {
    Ok(tumult_exec::check::clear_to_start(experiment, policy)?)
}

/// `tumult validate` speaks the experiment schema; a `GameDay` file
/// (`.gameday.toon`, with a top-level `experiments` list) is a different
/// document and fails with a confusing "unknown field `experiments`" error.
/// Detect that case so the error can point at the right command instead.
fn gameday_file_hint(path: &Path, content: &str) -> Option<String> {
    let named_like_gameday = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".gameday.toon"));
    // TOON top-level keys are unindented; arrays render as `key[N]:`.
    let has_experiments_key = content
        .lines()
        .any(|line| line.starts_with("experiments:") || line.starts_with("experiments["));
    (named_like_gameday || has_experiments_key).then(|| {
        format!(
            "{} looks like a GameDay file, which `tumult validate` and `tumult run` \
             do not read: run it with `tumult gameday run {}`",
            path.display(),
            path.display()
        )
    })
}

// ── Discover command ──────────────────────────────────────────

/// # Errors
///
/// Returns an error if the requested plugin filter does not match any
/// discovered plugin.
#[must_use = "callers must handle plugin discovery errors"]
pub fn cmd_discover(plugin_filter: Option<&str>) -> Result<()> {
    let mut registry = PluginRegistry::new();

    // The script plugins that may run: the bundled ones and those of the
    // admin folders of the tool policy. A folder that was left out is said
    // on stderr instead of silently shrinking the listing.
    let policy = tool_policy()?;
    let mut discovery = tumult_exec::policy::plugins_of(&policy);
    let native = tumult_exec::native_registry();
    let clashes = native_name_warnings(&discovery.plugins, native);
    for warning in discovery.warnings.iter().chain(&clashes) {
        crate::errln!("warning: {warning}");
    }
    let origins: Vec<(String, String)> = discovery
        .plugins
        .iter()
        .map(|found| {
            (
                found.manifest.name.clone(),
                format!("{}, tree {}", found.origin, found.digest),
            )
        })
        .collect();
    for discovered in std::mem::take(&mut discovery.plugins) {
        registry.register_script(discovered.manifest);
    }

    // Native plugins come from the same composition-root registry the
    // experiment runner dispatches through, so discovery and execution
    // can never disagree.
    let output = render_discover(plugin_filter, &registry, native, &origins)?;
    crate::out!("{output}");
    Ok(())
}

/// One warning per script plugin that has the name of a native plugin.
/// Plugin names must be unique; a step picks the kind with `type`.
pub(crate) fn native_name_warnings(
    found: &[tumult_plugin::discovery::DiscoveredPlugin],
    native: &NativeExecutorRegistry,
) -> Vec<String> {
    found
        .iter()
        .filter(|plugin| native.get(&plugin.manifest.name).is_some())
        .map(|plugin| {
            format!(
                "script plugin '{}' of the {} has the name of a native plugin; \
                 plugin names must be unique, so rename it",
                plugin.manifest.name, plugin.origin
            )
        })
        .collect()
}

/// Render `tumult discover` output: script plugins from the filesystem and
/// native plugins from the executor registry, labeled by kind, with their
/// actions and probes apart.
///
/// # Errors
///
/// Returns an error that lists the known names if `plugin_filter` does not
/// match any plugin of either kind.
pub(crate) fn render_discover(
    plugin_filter: Option<&str>,
    registry: &PluginRegistry,
    native: &NativeExecutorRegistry,
    origins: &[(String, String)],
) -> Result<String> {
    use std::fmt::Write as _;

    // (name, kind) pairs, merged and sorted by name. A script plugin says
    // where it comes from and the digest of its tree, when that is known.
    let script_names = registry.list_plugins();
    let script_kind = |name: &str| {
        origins.iter().find(|(of, _)| of == name).map_or_else(
            || "script".to_string(),
            |(_, origin)| format!("script; {origin}"),
        )
    };
    let mut plugins: Vec<(String, String)> = script_names
        .iter()
        .map(|name| (name.clone(), script_kind(name)))
        .collect();
    plugins.extend(
        native
            .plugin_names()
            .into_iter()
            .map(|name| (name.to_string(), "native".to_string())),
    );
    plugins.sort();

    // Check filter early — even when no plugins, a filter for a specific one should error
    if let Some(filter) = plugin_filter {
        let Some((name, kind)) = plugins.iter().find(|(name, _)| name == filter) else {
            let mut names: Vec<&str> = plugins.iter().map(|(name, _)| name.as_str()).collect();
            names.dedup();
            bail!(
                "plugin '{}' not found. Discovered {} plugin(s): {}",
                filter,
                plugins.len(),
                names.join(", ")
            );
        };
        let mut output = format!("Plugin: {name} ({kind})\n");
        let (actions, probes) = plugin_details(filter, registry, native);
        write_details(&mut output, "Actions:", &actions);
        write_details(&mut output, "Probes:", &probes);
        if !probes.is_empty() {
            let _ = writeln!(output, "\n{WHERE_A_PROBE_LOOKS_FROM}");
        }
        return Ok(output);
    }

    // List all plugins
    let native_count = native.plugin_names().len();
    let mut output = format!(
        "Discovered {} plugin(s) ({} script, {native_count} native):\n\n",
        plugins.len(),
        script_names.len(),
    );
    for (name, kind) in &plugins {
        let _ = writeln!(output, "  {name} ({kind})");
    }

    // Actions and probes of both kinds, sorted for stable output.
    let mut all_actions: Vec<String> = registry
        .list_all_actions()
        .iter()
        .map(|(plugin, desc)| format!("{plugin}::{}", desc.name))
        .collect();
    all_actions.extend(native.qualified_actions());
    let mut all_probes: Vec<String> = registry
        .list_all_probes()
        .iter()
        .map(|(plugin, desc)| format!("{plugin}::{}", desc.name))
        .collect();
    all_probes.extend(native.qualified_probes());
    write_listing(&mut output, "Actions", all_actions);
    write_listing(&mut output, "Probes", all_probes);

    Ok(output)
}

/// What the word behind a probe means, under the probes of a plugin.
const WHERE_A_PROBE_LOOKS_FROM: &str = "\
Where a probe looks from:
  Outside (black box): it uses the service as a user or a neighbour does
  Told (grey box): it reads what the service, or the platform below it, says about itself
  Inside (white box): it sees the work inside the code, through traces
  Nothing: it does not look at the service
  Not said: the author did not say it. A step can, with the line layer: black, grey or white";

/// The name of a probe, with where it looks from.
fn probe_name(name: &str, layer: Option<Layer>, note: Option<&str>) -> String {
    let from = note.unwrap_or_else(|| layer.map_or("Not said", Layer::word));
    format!("{name} [{from}]")
}

/// The `- name` lines of one plugin's actions and of its probes. A script
/// line carries the description of its manifest. A native plugin wins over
/// a script plugin of the same name, as in the earlier output.
fn plugin_details(
    filter: &str,
    registry: &PluginRegistry,
    native: &NativeExecutorRegistry,
) -> (Vec<String>, Vec<String>) {
    if let Some(executor) = native.get(filter) {
        let (probes, actions): (Vec<&str>, Vec<&str>) = executor
            .functions()
            .iter()
            .partition(|function| executor.is_probe(function));
        let actions = actions
            .into_iter()
            .map(|name| native_line(name, executor.arguments(name)))
            .collect();
        let no_step = NativeArgs::new();
        let probes = probes
            .into_iter()
            .map(|name| {
                let layer = executor.layer(name, &no_step);
                let named = probe_name(name, layer, executor.layer_note(name));
                native_line(&named, executor.arguments(name))
            })
            .collect();
        return (actions, probes);
    }
    // Each function with what it does and the arguments its manifest
    // declares.
    let line = |name: String, description: String, arguments: Vec<String>| {
        let mut line = name;
        if !description.is_empty() {
            line = format!("{line}: {description}");
        }
        if !arguments.is_empty() {
            line = format!("{line} (takes: {})", arguments.join(", "));
        }
        line
    };
    let actions = registry
        .list_all_actions()
        .into_iter()
        .filter(|(plugin, _)| plugin == filter)
        .map(|(_, desc)| line(desc.name, desc.description, desc.arguments))
        .collect();
    let probes = registry
        .list_all_probes()
        .into_iter()
        .filter(|(plugin, _)| plugin == filter)
        .map(|(_, desc)| {
            let named = probe_name(&desc.name, desc.layer, None);
            line(named, desc.description, desc.arguments)
        })
        .collect();
    (actions, probes)
}

/// The line of the native function `name`: its name, then one line for
/// each argument it declares.
fn native_line(name: &str, arguments: &[tumult_plugin::native::NativeArgument]) -> String {
    use std::fmt::Write as _;

    let mut line = name.to_string();
    for argument in arguments {
        let required = if argument.required { ", required" } else { "" };
        let _ = write!(
            line,
            "\n      {} ({}{required}): {}",
            argument.name, argument.kind, argument.meaning
        );
    }
    line
}

/// A `header` block of `  - line` lines, after a blank line. Nothing when
/// `lines` is empty.
fn write_details(output: &mut String, header: &str, lines: &[String]) {
    use std::fmt::Write as _;

    if lines.is_empty() {
        return;
    }
    let _ = writeln!(output, "\n{header}");
    for line in lines {
        let _ = writeln!(output, "  - {line}");
    }
}

/// A `title: count` block of sorted `  plugin::name` lines, after a blank
/// line. Nothing when `names` is empty.
fn write_listing(output: &mut String, title: &str, mut names: Vec<String>) {
    use std::fmt::Write as _;

    if names.is_empty() {
        return;
    }
    names.sort();
    let _ = writeln!(output, "\n{title}: {}", names.len());
    for name in &names {
        let _ = writeln!(output, "  {name}");
    }
}

// ── Path validation ─────────────────────────────────────────

/// Best-effort symlink check. Note: there is an inherent TOCTOU race
/// between this check and subsequent file operations — the path could
/// become a symlink after validation. This is acceptable for our threat
/// model (local CLI tool, not a network service). For stronger guarantees,
/// callers should use `O_NOFOLLOW` or `openat2` with `RESOLVE_NO_SYMLINKS`.
pub(crate) fn validate_path_no_symlink(path: &Path) -> Result<()> {
    if path.is_symlink() {
        bail!("symlink not allowed for security: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAMEDAY_TOON: &str =
        "title: Q2 Resilience\n\nexperiments[1]:\n  - path: pg-cpu-stress.toon\n";

    #[test]
    fn gameday_suffix_parse_failure_carries_gameday_run_hint() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("q2.gameday.toon");
        std::fs::write(&path, GAMEDAY_TOON).unwrap();

        let err = cmd_validate(&path, &HashMap::new()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("looks like a GameDay file"), "{msg}");
        assert!(msg.contains("tumult gameday run"), "{msg}");
    }

    #[test]
    fn experiments_key_without_suffix_also_hints() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("campaign.toon");
        std::fs::write(&path, GAMEDAY_TOON).unwrap();

        let err = cmd_validate(&path, &HashMap::new()).unwrap_err();
        assert!(err.to_string().contains("tumult gameday run"), "{err}");
    }

    #[test]
    fn ordinary_experiment_parse_failure_has_no_gameday_hint() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("experiment.toon");
        std::fs::write(&path, "unknown_field: 1\n").unwrap();

        let err = cmd_validate(&path, &HashMap::new()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("Tumult cannot read '"), "{msg}");
        assert!(!msg.contains("gameday"), "{msg}");
    }

    #[test]
    fn gameday_hint_detection_cases() {
        assert!(gameday_file_hint(Path::new("x.gameday.toon"), "title: x\n").is_some());
        assert!(gameday_file_hint(Path::new("x.toon"), GAMEDAY_TOON).is_some());
        assert!(gameday_file_hint(Path::new("x.toon"), "title: x\n").is_none());
        // An indented `experiments` line is not a top-level key.
        assert!(gameday_file_hint(Path::new("x.toon"), "  experiments: no\n").is_none());
    }

    #[test]
    fn a_gameday_journal_is_known_by_its_name_or_its_gameday_id() {
        let by_name = gameday_journal_hint(Path::new("q2.gameday.journal.toon"), "title: x\n");
        assert!(
            by_name
                .as_deref()
                .is_some_and(|hint| hint.ends_with("`tumult gameday analyze q2.gameday.toon`")),
            "{by_name:?}"
        );
        let by_id = gameday_journal_hint(Path::new("q2.toon"), "gameday_id: abc\n");
        assert!(
            by_id
                .as_deref()
                .is_some_and(|hint| hint.ends_with("`tumult gameday analyze <the GameDay file>`")),
            "{by_id:?}"
        );
        assert_eq!(
            gameday_journal_hint(Path::new("q2.toon"), "title: x\n"),
            None
        );
        // An indented `gameday_id` line is not a top-level key.
        assert_eq!(
            gameday_journal_hint(Path::new("q2.toon"), "  gameday_id: abc\n"),
            None
        );
    }
    #[test]
    fn a_command_names_the_file_only_when_its_path_is_plain() {
        let named = |path: &str| {
            let error = anyhow::anyhow!("Ask with: allow-step <experiment file> look");
            name_the_file(error, Path::new(path)).to_string()
        };
        assert_eq!(
            named("tests/shop-1.toon"),
            "Ask with: allow-step tests/shop-1.toon look\nOn a machine of your own, you are the \
             admin."
        );
        for odd in ["a b.toon", "x;y.toon", "$(id).toon", "-x.toon"] {
            assert!(
                named(odd).contains("allow-step <experiment file> look"),
                "{odd}"
            );
        }
    }

    #[test]
    fn an_error_that_asks_for_no_file_keeps_its_type_and_its_words() {
        let error = anyhow::Error::new(super::super::NotCompleted(
            tumult_core::types::ExperimentStatus::Failed,
        ));
        let kept = name_the_file(error, Path::new("x.toon"));
        assert!(kept.is::<super::super::NotCompleted>());
        assert!(!kept.to_string().contains("admin"));
    }
}
