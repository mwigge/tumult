//! Experiment validation, plugin discovery, and path-safety helpers.

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::path::Path;

use anyhow::{bail, Context, Result};

use tumult_core::engine::{
    build_config_env, build_secret_env, flatten_secrets, parse_experiment, resolve_config,
    resolve_secrets, validate_experiment, validate_placeholders, validate_regulatory,
};
use tumult_core::types::{Experiment, Provider};
use tumult_exec::ProviderExecutor;
use tumult_plugin::discovery::DiscoveredPlugin;
use tumult_plugin::executor::{build_env_vars, check_script_path, validate_arguments};
use tumult_plugin::native::NativeExecutorRegistry;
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
    check_experiment(&experiment, vars)?;

    // Validate configuration references
    let config_result = resolve_config(&experiment.configuration);
    let secrets_result = resolve_secrets(&experiment.secrets);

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

    if experiment.estimate.is_some() {
        crate::outln!("Estimate: present (Phase 0)");
    }
    if experiment.baseline.is_some() {
        crate::outln!("Baseline: declared, but a run does not use it (tolerances stay as written)");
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
    match config_result {
        Ok(_) => crate::outln!("Configuration: all values resolved"),
        Err(e) => crate::outln!("Configuration: WARNING — {e}"),
    }
    match secrets_result {
        Ok(_) => crate::outln!("Secrets: all values resolved"),
        Err(e) => crate::outln!("Secrets: WARNING — {e}"),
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

/// Read the experiment file at `experiment_path`: at most 10 MB, then
/// parsed. A file that looks like a `GameDay` gets a hint to the command
/// that reads it. `tumult validate` and `tumult run` read a file with it.
///
/// # Errors
///
/// Returns an error if the file is too large, cannot be read, or does not
/// parse as an experiment.
pub(crate) fn read_experiment(experiment_path: &Path) -> Result<Experiment> {
    // S-C3: File size limit before deserialization (10MB max).
    let file_size = std::fs::metadata(experiment_path).map_or(0, |m| m.len());
    if file_size > 10 * 1024 * 1024 {
        bail!(
            "experiment file too large ({} bytes, max 10MB): {}",
            file_size,
            experiment_path.display()
        );
    }

    let content = std::fs::read_to_string(experiment_path).with_context(|| {
        format!(
            "failed to read experiment file: {}",
            experiment_path.display()
        )
    })?;

    match parse_experiment(&content) {
        Ok(experiment) => Ok(experiment),
        Err(e) => {
            let hint = gameday_journal_hint(experiment_path, &content)
                .or_else(|| gameday_file_hint(experiment_path, &content));
            if let Some(hint) = hint {
                bail!(
                    "failed to parse experiment: {}: {e}\n\nhint: {hint}",
                    experiment_path.display()
                );
            }
            Err(e).with_context(|| {
                format!("failed to parse experiment: {}", experiment_path.display())
            })
        }
    }
}

/// Every check of an experiment before its first step: the file, its
/// regulatory block, its `${...}` placeholders with the `--var` values
/// `vars`, and what its steps, guards and controls call. `tumult validate`,
/// `tumult run` and `tumult run --dry-run` call it, so they refuse the same
/// files with the same words. It reads files only and runs nothing.
///
/// # Errors
///
/// Returns the error of the first check that fails.
pub(crate) fn check_experiment<S: BuildHasher>(
    experiment: &Experiment,
    vars: &HashMap<String, String, S>,
) -> Result<()> {
    validate_experiment(experiment)?;
    validate_regulatory(experiment)?;
    validate_placeholders(experiment, vars)?;
    refuse_steps_that_cannot_run(experiment)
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

/// SRE-10: refuse an experiment that names a plugin, function or action
/// this binary cannot run, or a script step that the executor would refuse
/// when it starts. Such a step fails only when the run reaches it, which can
/// be after a fault is in place. Discovery problems are printed so a skipped
/// path or malformed manifest does not silently shrink the available plugin
/// set.
fn refuse_steps_that_cannot_run(experiment: &Experiment) -> Result<()> {
    let discovery = tumult_plugin::discovery::discover_all_report();
    for warning in &discovery.warnings {
        crate::errln!("warning: {warning}");
    }
    let faults = steps_that_cannot_run(
        experiment,
        tumult_exec::native_registry(),
        &discovery.plugins,
    );
    if faults.is_empty() {
        return Ok(());
    }
    let subject = if faults.len() == 1 {
        "1 step names"
    } else {
        &format!("{} steps name", faults.len())
    };
    bail!(
        "{subject} something this binary cannot run:\n  {}",
        faults.join("\n  ")
    );
}

/// Every provider of the experiment, with the words it is reported under:
/// method, rollbacks and hypothesis probes as activities, then the probes of
/// the guards and the providers of the controls.
fn named_providers(experiment: &Experiment) -> Vec<(String, &Provider)> {
    let hypothesis_probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|h| &h.probes);
    let activities = experiment
        .method
        .iter()
        .chain(&experiment.rollbacks)
        .chain(hypothesis_probes)
        .map(|a| (format!("activity '{}'", a.name), &a.provider));
    let guards = experiment
        .guards
        .iter()
        .map(|g| (format!("guard '{}'", g.name), &g.probe.provider));
    let controls = experiment
        .controls
        .iter()
        .map(|c| (format!("control '{}'", c.name), &c.provider));
    activities.chain(guards).chain(controls).collect()
}

/// One line per provider that names an unknown plugin, function or action,
/// or a script step that the executor would refuse when it starts.
fn steps_that_cannot_run(
    experiment: &Experiment,
    native: &NativeExecutorRegistry,
    scripts: &[DiscoveredPlugin],
) -> Vec<String> {
    let executor = executor_of(experiment);
    named_providers(experiment)
        .into_iter()
        .filter_map(|(owner, provider)| {
            let fault = match provider {
                Provider::Native {
                    plugin, function, ..
                } => native_fault(native, plugin, function),
                Provider::Script {
                    plugin,
                    function,
                    arguments,
                    ..
                } => {
                    let arguments = executor.script_arguments(arguments);
                    script_fault(scripts, plugin, function, arguments)
                }
                Provider::Process { .. } => None,
            };
            fault.map(|fault| format!("{owner} uses {fault}"))
        })
        .collect()
}

/// The executor a run of `experiment` gives its steps, as far as a check
/// needs it: a script step gets the names of the configuration and the
/// secrets of the file as arguments. A check reads the names only, so every
/// value is empty.
fn executor_of(experiment: &Experiment) -> ProviderExecutor {
    let config: HashMap<String, String> = experiment
        .configuration
        .keys()
        .map(|name| (name.clone(), String::new()))
        .collect();
    let secrets: HashMap<String, HashMap<String, String>> = experiment
        .secrets
        .iter()
        .map(|(group, entries)| {
            let names = entries.keys().map(|key| (key.clone(), String::new()));
            (group.clone(), names.collect())
        })
        .collect();
    let (mut env, _) = build_config_env(&config);
    env.extend(build_secret_env(&flatten_secrets(&secrets)).0);
    ProviderExecutor::with_injected_env(env)
}

fn native_fault(native: &NativeExecutorRegistry, plugin: &str, function: &str) -> Option<String> {
    let Some(executor) = native.get(plugin) else {
        return Some(format!(
            "unknown native plugin '{plugin}' (available: {})",
            native.plugin_names().join(", ")
        ));
    };
    if executor.functions().contains(&function) {
        return None;
    }
    Some(format!(
        "unknown function '{plugin}::{function}' (available: {})",
        executor.functions().join(", ")
    ))
}

/// What stops a script step from starting: its plugin or function is
/// unknown, its script is missing or outside the plugin folder, or the
/// executor refuses the names of `arguments`, the arguments it gets.
fn script_fault(
    scripts: &[DiscoveredPlugin],
    plugin: &str,
    function: &str,
    arguments: HashMap<String, String>,
) -> Option<String> {
    let Some(found) = scripts.iter().find(|p| p.manifest.name == plugin) else {
        let available: Vec<&str> = scripts.iter().map(|p| p.manifest.name.as_str()).collect();
        return Some(format!(
            "unknown script plugin '{plugin}' (available: {})",
            available.join(", ")
        ));
    };
    // Actions first, then probes, as the run looks them up.
    let actions = found.manifest.actions.iter().map(|a| (&a.name, &a.script));
    let probes = found.manifest.probes.iter().map(|p| (&p.name, &p.script));
    let known: Vec<(&String, &std::path::PathBuf)> = actions.chain(probes).collect();
    let Some((_, script)) = known.iter().find(|(name, _)| *name == function) else {
        let names: Vec<&str> = known.iter().map(|(name, _)| name.as_str()).collect();
        return Some(format!(
            "unknown action '{plugin}::{function}' (available: {})",
            names.join(", ")
        ));
    };
    check_script_path(&found.root.join(script), &found.root)
        .and_then(|()| check_argument_names(arguments))
        .err()
        .map(|refused| format!("{plugin}::{function}: {refused}"))
}

/// The checks the script executor makes of the arguments of a step when it
/// starts. The names go into a map of one fixed order first, so a refusal
/// names the same two arguments every time.
fn check_argument_names(
    arguments: HashMap<String, String>,
) -> Result<(), tumult_plugin::executor::ExecutorError> {
    let mut sorted: Vec<(String, String)> = arguments.into_iter().collect();
    sorted.sort();
    let ordered: HashMap<String, String, BuildHasherDefault<DefaultHasher>> =
        sorted.into_iter().collect();
    validate_arguments(&ordered)?;
    build_env_vars(&ordered).map(drop)
}

// ── Discover command ──────────────────────────────────────────

/// # Errors
///
/// Returns an error if the requested plugin filter does not match any
/// discovered plugin.
#[must_use = "callers must handle plugin discovery errors"]
pub fn cmd_discover(plugin_filter: Option<&str>) -> Result<()> {
    let mut registry = PluginRegistry::new();

    // Discover script plugins from filesystem. Discovery is fault-tolerant;
    // problems (unreadable paths, malformed manifests, shadowed plugins) are
    // surfaced on stderr instead of silently shrinking the listing.
    let discovery = tumult_plugin::discovery::discover_all_report();
    let native = tumult_exec::native_registry();
    let clashes = native_name_warnings(&discovery.plugins, native);
    for warning in discovery.warnings.iter().chain(&clashes) {
        crate::errln!("warning: {warning}");
    }
    for discovered in discovery.plugins {
        registry.register_script(discovered.manifest);
    }

    // Native plugins come from the same composition-root registry the
    // experiment runner dispatches through, so discovery and execution
    // can never disagree.
    let output = render_discover(plugin_filter, &registry, native)?;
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
                "script plugin '{}' at {} has the name of a native plugin; \
                 plugin names must be unique, so rename it",
                plugin.manifest.name,
                plugin.root.display()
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
) -> Result<String> {
    use std::fmt::Write as _;

    // (name, kind) pairs, merged and sorted by name.
    let script_names = registry.list_plugins();
    let mut plugins: Vec<(String, &str)> = script_names
        .iter()
        .map(|name| (name.clone(), "script"))
        .collect();
    plugins.extend(
        native
            .plugin_names()
            .into_iter()
            .map(|name| (name.to_string(), "native")),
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
        let lines = |names: Vec<&str>| names.into_iter().map(str::to_string).collect();
        return (lines(actions), lines(probes));
    }
    let line = |name: String, description: String| {
        if description.is_empty() {
            return name;
        }
        format!("{name}: {description}")
    };
    let actions = registry
        .list_all_actions()
        .into_iter()
        .filter(|(plugin, _)| plugin == filter)
        .map(|(_, desc)| line(desc.name, desc.description))
        .collect();
    let probes = registry
        .list_all_probes()
        .into_iter()
        .filter(|(plugin, _)| plugin == filter)
        .map(|(_, desc)| line(desc.name, desc.description))
        .collect();
    (actions, probes)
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
        assert!(msg.contains("failed to parse experiment"), "{msg}");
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
}
