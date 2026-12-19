//! Integration tests that build the fault catalog from the repository's
//! shipped `plugins/` directory and scaffold an experiment from each domain.

use indexmap::IndexMap;

use tumult_authoring::builder::{
    build_experiment, build_experiment_toon, ProbeSpec, ScaffoldRequest,
};
use tumult_authoring::catalog::{catalog_from_plugins, ActionKind, Domain, FaultCatalog};
use tumult_authoring::script_args::script_arguments;
use tumult_core::engine::{parse_experiment, validate_experiment};
use tumult_core::types::{Activity, Provider};
use tumult_plugin::discovery::{bundled, DiscoveredPlugin};

/// The shipped script plugins, as the binary holds them.
fn shipped_plugins() -> Vec<DiscoveredPlugin> {
    let found = bundled();
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    assert!(!found.plugins.is_empty());
    found.plugins
}

/// The arguments, with whether each is required, that the script `plugin`
/// names for the action or probe `name` reads.
fn script_reads(plugin: &DiscoveredPlugin, name: &str) -> Vec<(String, bool)> {
    let manifest = &plugin.manifest;
    let script = manifest
        .actions
        .iter()
        .map(|action| (&action.name, &action.script))
        .chain(
            manifest
                .probes
                .iter()
                .map(|probe| (&probe.name, &probe.script)),
        )
        .find(|(candidate, _)| *candidate == name)
        .map_or_else(
            || panic!("{} names no script for {name}", manifest.name),
            |(_, script)| plugin.text_of(script).expect("the script is in the tree"),
        );
    script_arguments(script)
        .into_iter()
        .map(|argument| (argument.name, argument.required))
        .collect()
}

/// The names `step` sets, as a script step of `plugin`.
fn set_names<'a>(step: &'a Activity, plugin: &str) -> (&'a str, Vec<&'a str>) {
    let Provider::Script {
        plugin: owner,
        function,
        arguments,
        ..
    } = &step.provider
    else {
        panic!("{} is not a script step: {:?}", step.name, step.provider);
    };
    assert_eq!(owner, plugin);
    let mut names: Vec<&str> = arguments.keys().map(String::as_str).collect();
    names.sort_unstable();
    (function, names)
}

#[test]
fn every_catalog_entry_lists_the_arguments_its_function_declares() {
    let catalog = catalog_from_plugins(&shipped_plugins());

    for plugin in shipped_plugins() {
        let manifest = &plugin.manifest;
        let names = manifest
            .actions
            .iter()
            .map(|action| &action.name)
            .chain(manifest.probes.iter().map(|probe| &probe.name));
        for name in names {
            let entry = catalog
                .find(&manifest.name, name)
                .unwrap_or_else(|| panic!("{}::{name} is not in the catalog", manifest.name));
            let listed: Vec<(String, bool, String)> = entry
                .args
                .iter()
                .map(|arg| (arg.name.clone(), arg.required, arg.kind.clone()))
                .collect();
            let declared: Vec<(String, bool, String)> = manifest
                .function(name)
                .expect("a function of the manifest")
                .arguments
                .iter()
                .map(|arg| (arg.name.clone(), arg.required, arg.kind.words().to_string()))
                .collect();
            assert_eq!(listed, declared, "{}::{name}", manifest.name);
        }
    }
}

#[test]
fn a_scaffold_of_every_shipped_action_sets_only_what_its_scripts_read() {
    let catalog: FaultCatalog = catalog_from_plugins(&shipped_plugins());
    for plugin in shipped_plugins() {
        let manifest = &plugin.manifest;
        for action in &manifest.actions {
            let reads = script_reads(&plugin, &action.name);
            let args: IndexMap<String, String> = reads
                .iter()
                .filter(|(_, required)| *required)
                .map(|(name, _)| (name.clone(), "demo-value".to_string()))
                .collect();
            let request = ScaffoldRequest {
                title: format!("{} scaffold", action.name),
                plugin: manifest.name.clone(),
                action: action.name.clone(),
                args: args.clone(),
                target: "demo-target".to_string(),
                probe: ProbeSpec::default_for("demo-target"),
            };

            let experiment = build_experiment(&request, &catalog)
                .unwrap_or_else(|e| panic!("{}::{}: {e}", manifest.name, action.name));

            for step in experiment.method.iter().chain(&experiment.rollbacks) {
                let (function, set) = set_names(step, &manifest.name);
                let read: Vec<String> = script_reads(&plugin, function)
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect();
                for name in &set {
                    assert!(
                        read.iter().any(|candidate| candidate == name),
                        "the {function} step of a {}::{} scaffold sets {name}, \
                         which its script does not read (it reads {read:?})",
                        manifest.name,
                        action.name
                    );
                }
            }
            for rollback in &experiment.rollbacks {
                let (function, set) = set_names(rollback, &manifest.name);
                for (name, _) in script_reads(&plugin, function) {
                    if args.contains_key(&name) {
                        assert!(
                            set.contains(&name.as_str()),
                            "the {function} rollback of {}::{} leaves out {name}, \
                             which the action sets and the rollback reads",
                            manifest.name,
                            action.name
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn catalog_is_non_empty_and_covers_shipped_plugins() {
    let catalog = catalog_from_plugins(&shipped_plugins());
    assert!(!catalog.is_empty(), "catalog must not be empty");

    // Covers the first-party plugins shipped in the repo.
    let plugins: std::collections::HashSet<&str> =
        catalog.all_actions().map(|a| a.plugin.as_str()).collect();
    for expected in [
        "tumult-network",
        "tumult-stress",
        "tumult-db-postgres",
        "tumult-db-redis",
        "tumult-containers",
        "tumult-timewarp",
    ] {
        assert!(
            plugins.contains(expected),
            "catalog must cover built-in plugin '{expected}'; got {plugins:?}"
        );
    }

    // The catalog is grouped into the curated domains.
    let domains: std::collections::HashSet<Domain> =
        catalog.domains.iter().map(|d| d.domain).collect();
    assert!(domains.contains(&Domain::Network));
    assert!(domains.contains(&Domain::Resource));
    assert!(domains.contains(&Domain::Database));
}

#[test]
fn scaffold_from_each_domain_validates() {
    let catalog = catalog_from_plugins(&shipped_plugins());

    // Scaffold the first fault (non-probe) action of each domain and confirm
    // the generated TOON parses and validates.
    for domain in &catalog.domains {
        let Some(action) = domain.actions.iter().find(|a| a.kind == ActionKind::Action) else {
            continue;
        };

        let mut args = IndexMap::new();
        for arg in &action.args {
            if arg.required {
                args.insert(arg.name.clone(), "1".to_string());
            }
        }

        let request = ScaffoldRequest {
            title: format!("{} scaffold", action.name),
            plugin: action.plugin.clone(),
            action: action.name.clone(),
            args,
            target: "demo-target".to_string(),
            probe: ProbeSpec::default_for("demo-target"),
        };

        let toon = build_experiment_toon(&request, &catalog).unwrap_or_else(|e| {
            panic!(
                "scaffold for {}::{} ({}) failed: {e}",
                action.plugin, action.name, domain.label
            )
        });
        let parsed = parse_experiment(&toon).unwrap();
        validate_experiment(&parsed).unwrap_or_else(|e| {
            panic!(
                "scaffold for {}::{} did not validate: {e}",
                action.plugin, action.name
            )
        });
    }
}

#[test]
fn scaffold_carries_target_and_rollback_where_applicable() {
    let mut args = IndexMap::new();
    args.insert("delay_ms".to_string(), "150".to_string());
    let request = ScaffoldRequest {
        title: "latency".to_string(),
        plugin: "tumult-network".to_string(),
        action: "add-latency".to_string(),
        args,
        target: "checkout".to_string(),
        probe: ProbeSpec::default_for("checkout"),
    };
    let catalog = catalog_from_plugins(&shipped_plugins());
    let toon = build_experiment_toon(&request, &catalog).unwrap();
    assert!(toon.contains("checkout"));
    // add-latency has a curated rollback (reset-tc).
    let parsed = parse_experiment(&toon).unwrap();
    assert_eq!(parsed.rollbacks.len(), 1);
    assert_eq!(parsed.rollbacks[0].name, "reset-tc");
}

#[test]
fn the_catalog_of_a_process_holds_the_bundled_plugins() {
    let catalog = tumult_authoring::build_catalog();

    assert_eq!(catalog, catalog_from_plugins(&shipped_plugins()));
    assert!(
        catalog
            .plugins
            .iter()
            .any(|plugin| plugin.name == "tumult-process"
                && plugin.origin == "bundled"
                && plugin.tree_sha256.len() == 64),
        "{:?}",
        catalog.plugins
    );
}
