//! Tests for `tumult templates` and `tumult new` (template instantiation,
//! overrides, output handling, and the non-TTY interactive guard).

use std::path::PathBuf;

use super::super::new::{picked_toon, Answers};
use super::super::*;
use tempfile::TempDir;
use tumult_authoring::builder::ProbeSpec;

#[test]
fn templates_lists_every_curated_starter() {
    // The catalog it prints is the one `new --from` instantiates from.
    let (result, printed) = crate::output::testing::capture(cmd_templates);

    result.unwrap();
    let out = printed.stdout;
    let templates = tumult_authoring::templates::all_templates();
    assert!(
        out.starts_with(&format!(
            "Curated starter templates ({}):\n",
            templates.len()
        )),
        "{out}"
    );
    assert!(!templates.is_empty());
    for template in templates {
        let line = format!("  {}  [{}]\n", template.name, template.domain.label());
        assert!(out.contains(&line), "{line} missing from {out}");
    }
    assert!(out.contains("  tumult new --from <name>"), "{out}");
}

#[test]
fn new_from_template_writes_validated_experiment() {
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("cpu.toon");

    cmd_new(Some("cpu-stress"), &[], Some(&out)).unwrap();

    let content = std::fs::read_to_string(&out).unwrap();
    // The written file is a parseable, valid experiment.
    let experiment = tumult_core::engine::parse_experiment(&content).unwrap();
    assert!(!experiment.method.is_empty());
}

#[test]
fn new_from_template_applies_set_overrides() {
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("cpu.toon");

    cmd_new(
        Some("cpu-stress"),
        &[
            "target=staging-host".to_string(),
            "duration=30s".to_string(),
        ],
        Some(&out),
    )
    .unwrap();

    let content = std::fs::read_to_string(&out).unwrap();
    assert!(content.contains("staging-host"), "{content}");
    assert!(content.contains("30s"), "{content}");
}

#[test]
fn new_unknown_template_errors_listing_available() {
    let dir = TempDir::new().unwrap();
    let err = cmd_new(
        Some("no-such-template"),
        &[],
        Some(&dir.path().join("x.toon")),
    )
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("unknown template 'no-such-template'"),
        "{err}"
    );
    assert!(err.to_string().contains("cpu-stress"), "{err}");
}

#[test]
fn new_rejects_override_without_equals() {
    let dir = TempDir::new().unwrap();
    let err = cmd_new(
        Some("cpu-stress"),
        &["not-a-key-value".to_string()],
        Some(&dir.path().join("x.toon")),
    )
    .unwrap_err();
    assert!(err.to_string().contains("not-a-key-value"), "{err}");
}

#[test]
fn new_refuses_to_clobber_existing_output() {
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("existing.toon");
    std::fs::write(&out, "precious").unwrap();

    let err = cmd_new(Some("cpu-stress"), &[], Some(&out)).unwrap_err();
    assert!(err.to_string().contains("already exists"), "{err}");
    // The pre-existing file is untouched.
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "precious");
}

/// The arguments the script that `plugin` names for `function` reads.
fn script_reads(
    plugin: &tumult_plugin::discovery::DiscoveredPlugin,
    function: &str,
) -> Vec<String> {
    let action = plugin
        .manifest
        .actions
        .iter()
        .find(|action| action.name == function)
        .unwrap_or_else(|| panic!("{} names no script for {function}", plugin.manifest.name));
    tumult_authoring::script_args::read_script_arguments(&plugin.root.join(&action.script))
        .unwrap()
        .into_iter()
        .map(|argument| argument.name)
        .collect()
}

#[test]
fn the_picker_writes_only_arguments_the_scripts_read_for_every_shipped_action() {
    let shipped = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../plugins");
    let config = tumult_plugin::discovery::PluginDiscoveryConfig {
        plugin_paths: vec![shipped.clone()],
    };
    let catalog = tumult_authoring::catalog::build_catalog_with_config(&config).unwrap();
    let found = tumult_plugin::discovery::discover_plugins_in_dir(&shipped);
    assert!(!found.plugins.is_empty());

    for plugin in &found.plugins {
        for action in &plugin.manifest.actions {
            let entry = catalog.find(&plugin.manifest.name, &action.name).unwrap();
            let answers = Answers {
                args: entry
                    .args
                    .iter()
                    .filter(|arg| arg.required)
                    .map(|arg| (arg.name.clone(), "demo-value".to_string()))
                    .collect(),
                target: "demo-target".to_string(),
                probe: ProbeSpec::default_for("demo-target"),
                title: format!("{} test", action.name),
            };

            let toon = picked_toon(&catalog, entry, answers).unwrap();

            let experiment = tumult_core::engine::parse_experiment(&toon).unwrap();
            tumult_core::engine::validate_experiment(&experiment).unwrap();
            for step in experiment.method.iter().chain(&experiment.rollbacks) {
                let tumult_core::types::Provider::Script {
                    function,
                    arguments,
                    ..
                } = &step.provider
                else {
                    panic!("{} is not a script step", step.name);
                };
                let read = script_reads(plugin, function);
                for name in arguments.keys() {
                    assert!(
                        read.contains(name),
                        "the {function} step for {}::{} sets {name}, which its script \
                         does not read (it reads {read:?})",
                        plugin.manifest.name,
                        action.name
                    );
                }
            }
        }
    }
}
