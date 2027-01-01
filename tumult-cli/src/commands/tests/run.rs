//! Tests for `cmd_run`, `cmd_validate`, `cmd_discover`, `cmd_init` and templates.

use super::super::*;
use super::helpers::*;
use tempfile::TempDir;
use tumult_core::execution::RollbackStrategy;

// ── cmd_run tests ─────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_valid_experiment_produces_journal() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_valid_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);
    let journal_path = dir.path().join("journal.toon");

    let result = cmd_run(
        &exp_path,
        &journal_path,
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;

    assert!(result.is_ok());
    assert!(journal_path.exists());
}

/// `tumult run` prints the SHA-256 of the journal it wrote, so the file can
/// be checked later with `sha256sum` and matched with the hash in a report.
#[test]
fn run_prints_the_sha256_of_the_journal_it_wrote() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_valid_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);
    let journal_path = dir.path().join("journal.toon");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (result, printed) = crate::output::testing::capture(|| {
        runtime.block_on(cmd_run(
            &exp_path,
            &journal_path,
            false,
            false,
            RollbackStrategy::OnDeviation,
            false,
            std::collections::HashMap::new(),
            None,
        ))
    });

    result.unwrap();
    let of_the_file = crate::commands::report::source_hash(&journal_path).unwrap();
    assert_eq!(of_the_file.len(), 64);
    let line = format!("Journal SHA-256: {of_the_file}\n");
    assert!(printed.stdout.contains(&line), "{}", printed.stdout);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_dry_run_does_not_create_journal() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_valid_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);
    let journal_path = dir.path().join("journal.toon");

    let result = cmd_run(
        &exp_path,
        &journal_path,
        false,
        true,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;

    assert!(result.is_ok());
    assert!(!journal_path.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_nonexistent_file_returns_error() {
    let result = cmd_run(
        Path::new("/nonexistent/experiment.toon"),
        Path::new("journal.toon"),
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;
    assert!(result.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_invalid_toon_returns_error() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_invalid_experiment(dir.path());

    let result = cmd_run(
        &exp_path,
        &dir.path().join("journal.toon"),
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;
    assert!(result.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_empty_method_returns_error() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_empty_method_experiment(dir.path());

    let result = cmd_run(
        &exp_path,
        &dir.path().join("journal.toon"),
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;
    assert!(result.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_refuses_to_overwrite_existing_journal_without_force() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_valid_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);
    let journal_path = dir.path().join("journal.toon");

    // First run writes the journal.
    cmd_run(
        &exp_path,
        &journal_path,
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await
    .unwrap();

    // Second run without --force refuses before executing anything.
    let err = cmd_run(
        &exp_path,
        &journal_path,
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("holds the result of an earlier run"),
        "{err}"
    );
    assert!(err.to_string().contains("--force"), "{err}");

    // With --force the rerun succeeds.
    cmd_run(
        &exp_path,
        &journal_path,
        true,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dry_run_ignores_existing_journal() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_valid_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);
    let journal_path = dir.path().join("journal.toon");
    std::fs::write(&journal_path, "previous run").unwrap();

    // A dry run writes no journal, so an existing file must not block it.
    let result = cmd_run(
        &exp_path,
        &journal_path,
        false,
        true,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;
    assert!(result.is_ok());
    assert_eq!(
        std::fs::read_to_string(&journal_path).unwrap(),
        "previous run"
    );
}

// ── configuration / secrets wiring ──────────────────────────

/// End-to-end proof for the config/secrets wiring: resolved values are
/// available to templates (`${config.*}` / `${secrets.*}`) and injected into
/// process-provider environments as `TUMULT_CONFIG_*` / `TUMULT_SECRET_*`,
/// while the journal of the run never contains the secret value.
// The guard covers the awaited run: the secret's variable is read inside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_config_secrets_experiment_injects_env_and_journals_no_secret() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set(SECRET_ENV_VAR, SECRET_MARKER);
    let dir = TempDir::new().unwrap();
    let exp_path = write_config_secrets_experiment(dir.path());
    admin_allows(&mut env, dir.path(), &exp_path);
    let journal_path = dir.path().join("journal.toon");

    let result = cmd_run(
        &exp_path,
        &journal_path,
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await;

    assert!(result.is_ok(), "run failed: {result:?}");
    let journal = std::fs::read_to_string(&journal_path).unwrap();

    // Config templated into the title and injected into the env.
    assert!(
        journal.contains("config/secrets hello-config"),
        "config template substitution missing from journal title: {journal}"
    );
    assert!(
        journal.contains("cfg=hello-config"),
        "TUMULT_CONFIG_* env injection missing from journal output: {journal}"
    );
    // The secret was really there: length reported, and the
    // template-substituted secret matched the env-injected one.
    assert!(
        journal.contains("secret_len=20"),
        "TUMULT_SECRET_* env injection missing from journal output: {journal}"
    );
    assert!(
        journal.contains("match"),
        "template-substituted secret did not reach the activity: {journal}"
    );
    // Escape hatch: literal ${HOME} survived templating and the shell.
    assert!(
        journal.contains("literal ${HOME}"),
        "escape hatch output missing from journal: {journal}"
    );

    // HARD REQUIREMENT: the secret value appears nowhere in the journal.
    assert!(
        !journal.contains(SECRET_MARKER),
        "secret value leaked into the journal: {journal}"
    );
}

/// A run whose template references several unknown variables must fail
/// before executing anything, naming ALL missing variables. (Passing any
/// --var activates substitution, which makes every ${...} a required
/// variable unless escaped with $${...}.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_with_missing_template_vars_fails_naming_all() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("missing-vars.toon");
    let toon = "title: \"${alpha} vs ${beta}\"\nmethod[1]:\n  - name: step\n    activity_type: action\n    provider:\n      type: process\n      path: echo\n";
    std::fs::write(&path, toon).unwrap();

    let err = cmd_run(
        &path,
        &dir.path().join("journal.toon"),
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::from([("unrelated".to_string(), "x".to_string())]),
        None,
    )
    .await
    .unwrap_err();

    let msg = format!("{err:#}");
    assert!(msg.contains("${alpha}"), "should name alpha: {msg}");
    assert!(msg.contains("${beta}"), "should name beta: {msg}");
}

// ── declared controls wiring ────────────────────────────────

/// An experiment-declared control must actually execute at lifecycle events
/// (previously the registry was built empty and declared controls were
/// silently dropped).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_executes_declared_controls_at_lifecycle_events() {
    let dir = TempDir::new().unwrap();
    let (exp_path, events_file) = write_control_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);

    cmd_run(
        &exp_path,
        &dir.path().join("journal.toon"),
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        None,
    )
    .await
    .unwrap();

    let events = std::fs::read_to_string(&events_file).unwrap();
    for expected in [
        "before_experiment",
        "before_method",
        "before_activity",
        "after_activity",
        "after_method",
        "after_experiment",
    ] {
        assert!(
            events.contains(expected),
            "declared control did not fire on {expected}; events file: {events}"
        );
    }
}

// ── cmd_validate tests ────────────────────────────────────

#[test]
fn validate_valid_experiment_succeeds() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_valid_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp_path);

    let result = cmd_validate(&exp_path, &std::collections::HashMap::new());
    assert!(result.is_ok());
}

#[test]
fn validate_nonexistent_file_returns_error() {
    let result = cmd_validate(
        Path::new("/nonexistent/experiment.toon"),
        &std::collections::HashMap::new(),
    );
    assert!(result.is_err());
}

#[test]
fn validate_invalid_toon_returns_error() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_invalid_experiment(dir.path());

    let result = cmd_validate(&exp_path, &std::collections::HashMap::new());
    assert!(result.is_err());
}

/// The `http` provider variant was removed; experiment files that still use
/// it must fail parsing with a comprehensible serde unknown-variant error
/// that names the offending provider type and lists the supported ones.
#[test]
fn validate_http_provider_returns_unknown_variant_error() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_http_provider_experiment(dir.path());

    let err = cmd_validate(&exp_path, &std::collections::HashMap::new()).unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("does not know: 'http' (line "),
        "error should name the unknown provider type: {msg}"
    );
    assert!(
        msg.contains("native, script, process"),
        "error should list the supported provider types: {msg}"
    );
}

#[test]
fn validate_empty_method_returns_error() {
    let dir = TempDir::new().unwrap();
    let exp_path = write_empty_method_experiment(dir.path());

    let result = cmd_validate(&exp_path, &std::collections::HashMap::new());
    assert!(result.is_err());
}

// ── cmd_discover tests ────────────────────────────────────

#[test]
fn discover_without_plugins_shows_empty() {
    // No plugins in default search paths during tests
    let result = cmd_discover(None);
    assert!(result.is_ok());
}

#[test]
fn discover_nonexistent_plugin_returns_error() {
    let result = cmd_discover(Some("nonexistent-plugin"));
    assert!(result.is_err());
}

#[test]
fn discover_lists_native_plugins_with_kind_and_functions() {
    let registry = tumult_plugin::registry::PluginRegistry::new();
    let output = render_discover(None, &registry, native_registry(), &[]).unwrap();

    assert!(output.contains("tumult-kubernetes (native)"));
    assert!(output.contains("tumult-net (native)"));
    assert!(output.contains("tumult-ssh (native)"));
    assert!(output.contains("tumult-ssh::execute"));
    assert!(output.contains("tumult-kubernetes::delete_pod"));
}

#[test]
fn discover_labels_script_and_native_kinds() {
    let mut registry = tumult_plugin::registry::PluginRegistry::new();
    registry.register_script(tumult_plugin::manifest::ScriptPluginManifest {
        name: "tumult-kafka".into(),
        version: "1.0.0".into(),
        description: "Kafka chaos".into(),
        actions: vec![tumult_plugin::manifest::ScriptAction {
            name: "broker-kill".into(),
            script: "actions/broker-kill.sh".into(),
            description: "Kill a broker".into(),
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: tumult_plugin::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
        probes: vec![],
    });

    let output = render_discover(None, &registry, native_registry(), &[]).unwrap();

    assert!(output.contains("(1 script, 8 native)"));
    assert!(output.contains("tumult-kafka (script)"));
    assert!(output.contains("tumult-kafka::broker-kill"));
}

#[test]
fn discover_filter_matches_native_plugin() {
    let registry = tumult_plugin::registry::PluginRegistry::new();
    let output = render_discover(Some("tumult-ssh"), &registry, native_registry(), &[]).unwrap();

    assert!(output.contains("Plugin: tumult-ssh (native)"));
    assert!(output.contains("- execute"));
}

/// A script plugin with one action and one probe.
fn example_plugin(name: &str) -> tumult_plugin::manifest::ScriptPluginManifest {
    tumult_plugin::manifest::ScriptPluginManifest {
        name: name.into(),
        version: "1.0.0".into(),
        description: "a plugin of the test".into(),
        actions: vec![tumult_plugin::manifest::ScriptAction {
            name: "break-thing".into(),
            script: "actions/break-thing.sh".into(),
            description: "Break the thing".into(),
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: tumult_plugin::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
        probes: vec![tumult_plugin::manifest::ScriptProbe {
            name: "thing-is-up".into(),
            script: "probes/thing-is-up.sh".into(),
            description: "Say if the thing is up".into(),
            layer: None,
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: tumult_plugin::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
    }
}

/// The lines under the `header` line of `output`, up to the next blank line.
fn section<'a>(output: &'a str, header: &str) -> Vec<&'a str> {
    output
        .lines()
        .skip_while(|line| !line.starts_with(header))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .map(str::trim)
        .collect()
}

#[test]
fn discover_lists_each_probe_as_a_probe_and_each_action_as_an_action() {
    let mut registry = tumult_plugin::registry::PluginRegistry::new();
    registry.register_script(example_plugin("tumult-example"));

    let output = render_discover(None, &registry, native_registry(), &[]).unwrap();

    let actions = section(&output, "Actions: ");
    let probes = section(&output, "Probes: ");
    assert!(actions.contains(&"tumult-example::break-thing"), "{output}");
    assert!(
        actions.contains(&"tumult-kubernetes::delete_pod"),
        "{output}"
    );
    assert!(probes.contains(&"tumult-example::thing-is-up"), "{output}");
    assert!(
        probes.contains(&"tumult-kubernetes::pod_is_ready"),
        "{output}"
    );
    assert!(probes.contains(&"tumult-net::reachable"), "{output}");
    assert!(
        !actions.contains(&"tumult-example::thing-is-up"),
        "{output}"
    );
    assert!(
        !actions.contains(&"tumult-kubernetes::pod_is_ready"),
        "{output}"
    );
    assert!(output.contains(&format!("Actions: {}\n", actions.len())));
    assert!(output.contains(&format!("Probes: {}\n", probes.len())));
}

#[test]
fn discover_of_one_script_plugin_shows_its_actions_and_probes_with_descriptions() {
    let mut registry = tumult_plugin::registry::PluginRegistry::new();
    registry.register_script(example_plugin("tumult-example"));

    let output =
        render_discover(Some("tumult-example"), &registry, native_registry(), &[]).unwrap();

    assert_eq!(
        section(&output, "Actions:"),
        ["- break-thing: Break the thing"]
    );
    assert_eq!(
        section(&output, "Probes:"),
        ["- thing-is-up [Not said]: Say if the thing is up"]
    );
}

#[test]
fn discover_of_one_native_plugin_splits_its_actions_and_probes() {
    let registry = tumult_plugin::registry::PluginRegistry::new();

    let output =
        render_discover(Some("tumult-kubernetes"), &registry, native_registry(), &[]).unwrap();

    let actions = section(&output, "Actions:");
    let probes = section(&output, "Probes:");
    assert!(actions.contains(&"- delete_pod"), "{output}");
    assert!(!output.contains("- delete_pod ["), "{output}");
    assert!(probes.contains(&"- pod_is_ready [Told]"), "{output}");
    assert!(!probes.contains(&"- delete_pod"), "{output}");
}

#[test]
fn discover_of_a_native_plugin_lists_the_arguments_each_function_declares() {
    let registry = tumult_plugin::registry::PluginRegistry::new();

    let http = render_discover(Some("tumult-http"), &registry, native_registry(), &[]).unwrap();
    let hold = render_discover(Some("tumult-hold"), &registry, native_registry(), &[]).unwrap();

    assert!(http.starts_with("Plugin: tumult-http (native)\n"), "{http}");
    assert!(section(&http, "Actions:").contains(&"- send"), "{http}");
    assert!(
        section(&http, "Probes:")
            .iter()
            .any(|line| line.starts_with("- check [Outside, or Told when")),
        "{http}"
    );
    assert!(
        http.contains("\n      url (text, required): an http or https URL"),
        "{http}"
    );
    assert!(http.contains("\n      deadline_s (number): "), "{http}");
    assert!(
        hold.contains("- hold\n      seconds (number, required): how long to wait"),
        "{hold}"
    );
}

#[test]
fn discover_of_an_unknown_plugin_lists_the_known_names() {
    let mut registry = tumult_plugin::registry::PluginRegistry::new();
    registry.register_script(example_plugin("tumult-example"));

    let err = render_discover(Some("tumult-db"), &registry, native_registry(), &[]).unwrap_err();

    let message = err.to_string();
    assert!(
        message.starts_with("plugin 'tumult-db' not found. Discovered 9 plugin(s): "),
        "{message}"
    );
    assert!(
        message
            .contains("tumult-cloud, tumult-example, tumult-hold, tumult-http, tumult-kubernetes"),
        "{message}"
    );
}

#[test]
fn a_script_plugin_with_the_name_of_a_native_plugin_gets_one_warning() {
    let found = ["tumult-ssh", "tumult-example"].map(|name| {
        let tree = tumult_plugin::tree::PluginTree::from_files(Vec::new(), "");
        tumult_plugin::discovery::DiscoveredPlugin {
            origin: tumult_plugin::discovery::PluginOrigin::Admin {
                folder: format!("/plugins/{name}").into(),
            },
            digest: tree.digest(),
            tree: std::sync::Arc::new(tree),
            manifest: example_plugin(name),
        }
    });

    // The CLI names the folder of an admin plugin: its user owns the host.
    let _shown = HostPathsShown::set(true);
    let warnings = super::super::validate::native_name_warnings(&found, native_registry());

    assert_eq!(
        warnings,
        [
            "script plugin 'tumult-ssh' of the admin folder /plugins/tumult-ssh has the name of a native plugin; \
          plugin names must be unique, so rename it"
        ]
    );
}

// ── cmd_init tests ────────────────────────────────────────

#[test]
fn init_creates_experiment_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("experiment.toon");

    let result = init_at(&path, None);

    assert!(result.is_ok());
    assert!(path.exists());
}

#[test]
fn init_fails_if_file_exists() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("experiment.toon");
    std::fs::write(&path, "existing").unwrap();

    let result = init_at(&path, None);
    assert!(result.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn baseline_only_never_creates_fault_or_rollback_markers() {
    let dir = TempDir::new().unwrap();
    let marker = dir.path().join("fault-marker");
    let rollback = dir.path().join("rollback-marker");
    let experiment = dir.path().join("baseline.toon");
    std::fs::write(
        &experiment,
        format!(
            r"
title: Safe measurement
steady_state_hypothesis:
  title: Healthy
  probes[1]:
    - name: health
      activity_type: probe
      provider:
        type: process
        path: echo
        arguments[1]: OK
method[1]:
  - name: fault
    activity_type: action
    provider:
      type: process
      path: touch
      arguments[1]: {}
rollbacks[1]:
  - name: rollback
    activity_type: action
    provider:
      type: process
      path: touch
      arguments[1]: {}
",
            marker.display(),
            rollback.display()
        ),
    )
    .unwrap();
    let _admin = as_admin_of(dir.path(), &experiment);
    let journal = dir.path().join("journal.toon");
    cmd_run_with_baseline_mode(
        &experiment,
        &journal,
        false,
        false,
        RollbackStrategy::Always,
        false,
        std::collections::HashMap::new(),
        LoadOverride::Keep,
        tumult_core::runner::BaselineMode::Only,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert!(!marker.exists());
    assert!(!rollback.exists());
    let journal = tumult_core::journal::read_journal(&journal).unwrap();
    assert!(journal.method_results.is_empty() && journal.rollback_results.is_empty());
    assert!(journal
        .experiment_title
        .ends_with("[baseline-only observation]"));
}

const TARGETED: &str = "
title: Versioned run
target:
  system: checkout
  environment: demo
method[1]:
  - name: echo-action
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: hello
";

async fn run_with_version(
    dir: &Path,
    toon: &str,
    version: Option<&str>,
) -> anyhow::Result<tumult_core::types::Journal> {
    let experiment = dir.join("versioned.toon");
    std::fs::write(&experiment, toon).unwrap();
    let _admin = as_admin_of(dir, &experiment);
    let journal = dir.join("journal.toon");
    cmd_run_with_baseline_mode(
        &experiment,
        &journal,
        true,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        LoadOverride::Keep,
        tumult_core::runner::BaselineMode::Full,
        version,
        None,
        &[],
    )
    .await?;
    Ok(tumult_core::journal::read_journal(&journal).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_records_the_version_given_on_the_command_line() {
    use tumult_core::types::VersionSource;

    let dir = TempDir::new().unwrap();
    let journal = run_with_version(dir.path(), TARGETED, Some("1.5.0"))
        .await
        .unwrap();
    let recorded = journal.target_version.expect("a recorded version");
    assert_eq!(recorded.version, "1.5.0");
    assert_eq!(recorded.version_source, VersionSource::Declared);

    // It wins over the file's.
    let filed = TARGETED.replace("  environment: demo", "  version: 1.4.0");
    let journal = run_with_version(dir.path(), &filed, Some("1.5.0"))
        .await
        .unwrap();
    assert_eq!(journal.target_version.unwrap().version, "1.5.0");
    let journal = run_with_version(dir.path(), &filed, None).await.unwrap();
    assert_eq!(journal.target_version.unwrap().version, "1.4.0");

    // A run that does not report to a store asks nobody: no version.
    let journal = run_with_version(dir.path(), TARGETED, None).await.unwrap();
    assert!(journal.target_version.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_refuses_a_version_without_a_target_before_anything_executes() {
    let dir = TempDir::new().unwrap();
    let marker = dir.path().join("ran");
    let targetless = format!(
        "
title: No target
method[1]:
  - name: touch
    activity_type: action
    provider:
      type: process
      path: touch
      arguments[1]: {}
",
        marker.display()
    );
    let error = run_with_version(dir.path(), &targetless, Some("1.5.0"))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("no `target` block"), "{error}");
    assert!(!marker.exists());
    assert!(!dir.path().join("journal.toon").exists());
}

/// A DR experiment on the file `up`: the method removes it and leaves a
/// process behind that puts it back 1.5 s after a read of the probe saw it
/// away. A read that finds the file away adds `down` to the file `reads`
/// next to it, and the process waits on that file. The file watches for
/// `window_s` seconds and reads the target every tenth of a second.
fn outage_toon(up: &Path, window_s: f64) -> String {
    let reads = up.with_file_name("reads");
    format!(
        r#"title: The target comes back
kind: dr
rto_target_s: 5
recovery:
  window_s: {window_s}
  interval_s: 0.1
steady_state_hypothesis:
  title: The target is there
  probes[1]:
    - name: up
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "test -f {up} || {{ echo down >> {reads}; exit 1; }}"
method[1]:
  - name: remove the target
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "rm -f {up}; (n=0; until grep -qs down {reads} || test $n -ge 200; do sleep 0.05; n=$((n + 1)); done; sleep 1.5; touch {up}) >/dev/null 2>&1 &"
"#,
        up = up.display(),
        reads = reads.display(),
    )
}

/// The reads of the watch after the method of `journal`, in time order.
fn watch_reads(journal: &tumult_core::types::Journal) -> Vec<&tumult_core::types::ProbeSample> {
    journal
        .probe_samples
        .iter()
        .filter(|sample| sample.phase == tumult_core::types::SamplePhase::Post)
        .collect()
}

/// Seconds from the start of the watch of `journal` to the start of its
/// last read.
fn last_read_s(journal: &tumult_core::types::Journal) -> f64 {
    let post = journal.post_result.as_ref().expect("the run watched");
    let last = *watch_reads(journal).last().expect("a read");
    let ns = u64::try_from(last.ts_ns - post.started_at_ns).expect("a read in the watch");
    std::time::Duration::from_nanos(ns).as_secs_f64()
}

/// Run the outage in a lab of its own, with `--recovery-window` set to
/// `recovery_window_s`. The file watches for half a second.
async fn run_outage(
    lab: &Path,
    recovery_window_s: Option<f64>,
) -> (anyhow::Result<()>, Option<tumult_core::types::Journal>) {
    let up = lab.join("up");
    std::fs::write(&up, "").unwrap();
    let experiment = lab.join("outage.toon");
    std::fs::write(&experiment, outage_toon(&up, 0.5)).unwrap();
    let _admin = as_admin_of(lab, &experiment);
    let journal = lab.join("journal.toon");
    let ended = cmd_run_with_baseline_mode(
        &experiment,
        &journal,
        false,
        false,
        RollbackStrategy::OnDeviation,
        false,
        std::collections::HashMap::new(),
        LoadOverride::Keep,
        tumult_core::runner::BaselineMode::Full,
        None,
        recovery_window_s,
        &[],
    )
    .await;
    let journal = journal
        .exists()
        .then(|| tumult_core::journal::read_journal(&journal).unwrap());
    (ended, journal)
}

fn rto_of(journal: &tumult_core::types::Journal) -> &tumult_core::types::NfrVerdict {
    journal
        .objectives
        .as_ref()
        .and_then(|objectives| objectives.verdicts.iter().find(|v| v.nfr_id == "rto"))
        .expect("a verdict on the rto")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_recovery_window_flag_overrides_the_window_of_the_file() {
    use tumult_core::types::{ExperimentStatus, NfrState};

    // The file watches half a second, and the outage outlasts it.
    let lab = TempDir::new().unwrap();
    let (ended, journal) = run_outage(lab.path(), None).await;
    let error = ended.unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<NotCompleted>(),
            Some(NotCompleted(ExperimentStatus::Deviated))
        ),
        "{error}"
    );
    let journal = journal.expect("a journal");
    // The watch starts no read after its window. The pause before a read
    // may run long on a busy machine.
    let last_read = last_read_s(&journal);
    assert!(last_read <= 1.0, "{last_read}: {:?}", journal.post_result);
    let rto = rto_of(&journal);
    assert_eq!(rto.state, NfrState::Breached, "{rto:?}");
    assert_eq!(rto.recovered, Some(false));

    // The flag watches four seconds, and the run sees the target come back.
    let lab = TempDir::new().unwrap();
    let (ended, journal) = run_outage(lab.path(), Some(4.0)).await;
    ended.unwrap();
    let journal = journal.expect("a journal");
    let post = journal.post_result.as_ref().expect("the run watched");
    assert!(post.full_recovery, "{post:?}");
    // The watch stops at the first read that saw the target back.
    let reads: Vec<bool> = watch_reads(&journal).iter().map(|read| read.ok).collect();
    assert_eq!(reads.iter().filter(|ok| **ok).count(), 1, "{reads:?}");
    assert_eq!(reads.last(), Some(&true), "{reads:?}");
    let rto = rto_of(&journal);
    assert_eq!(rto.state, NfrState::Met, "{rto:?}");
    let measured = rto.observed.expect("a recovery time");
    assert!((1.3..2.5).contains(&measured), "{measured}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_refuses_a_recovery_window_above_an_hour_before_anything_executes() {
    let lab = TempDir::new().unwrap();

    let (ended, journal) = run_outage(lab.path(), Some(3601.0)).await;

    let error = ended.unwrap_err();
    assert!(format!("{error:#}").contains("3600"), "{error:#}");
    assert!(journal.is_none());
    assert!(lab.path().join("up").exists(), "the method ran");
}

/// The process-wide environment lock, while the texts of this process name
/// host paths as `shown` says. The old value comes back on drop.
struct HostPathsShown {
    old: bool,
    _env: tumult_test_utils::EnvGuard,
}

impl HostPathsShown {
    fn set(shown: bool) -> Self {
        let env = tumult_test_utils::EnvGuard::lock();
        let old = tumult_plugin::discovery::host_paths_shown();
        tumult_plugin::discovery::set_host_paths_shown(shown);
        Self { old, _env: env }
    }
}

impl Drop for HostPathsShown {
    fn drop(&mut self) {
        tumult_plugin::discovery::set_host_paths_shown(self.old);
    }
}
