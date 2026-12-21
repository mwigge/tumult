//! On a service, a bundled function its manifest marks runs only under a
//! `service_functions` entry of the operator, and the refusal reaches the
//! step before its script starts. The CLI runs it with no entry. The
//! scripts are the real ones of `tumult-rehearsal`.
#![cfg(unix)]

mod bench;

use std::collections::HashMap;
use std::sync::Arc;

use bench::Bench;
use tumult_core::tool_policy::{PolicyFile, Reader, Seat, ToolPolicy};
use tumult_exec::ProviderExecutor;

fn executor(bench: &Bench, seat: Seat, listed: &[&str]) -> ProviderExecutor {
    let file = PolicyFile {
        service_functions: listed.iter().map(|name| (*name).to_string()).collect(),
        // The port of the proxy that the native step names: the step meets
        // the rule of its target, so the entry of its function decides.
        targets: vec!["127.0.0.1:1".to_string()],
        ..PolicyFile::default()
    };
    let path = bench.write("admin/tools.toon", &bench::with_calls(file));
    let reader = Reader::Service {
        operator: Some(path),
    };
    let policy = ToolPolicy::load(&reader).expect("the policy").on_seat(seat);
    ProviderExecutor::new(Arc::new(policy), HashMap::new())
}

fn make_files(executor: &ProviderExecutor) -> (bool, String) {
    let outcome = bench::script_with(
        executor,
        "tumult-rehearsal",
        "make-files",
        &[("area", "disk"), ("prefix", "job"), ("count", "2")],
    );
    (outcome.success, outcome.error.unwrap_or_default())
}

#[test]
fn a_marked_function_runs_on_a_service_only_under_its_entry() {
    let bench = Bench::new();
    let bare = executor(&bench, Seat::Service, &[]);
    let listed = executor(&bench, Seat::Service, &["tumult-rehearsal/make-files"]);
    let cli = executor(&bench, Seat::Cli, &[]);

    let (refused, error) = make_files(&bare);
    let (taken, taken_error) = make_files(&listed);
    let (on_the_cli, cli_error) = make_files(&cli);
    let (plain, plain_error) = {
        let outcome = bench::script_with(
            &bare,
            "tumult-rehearsal",
            "write-file",
            &[("area", "disk"), ("name", "small")],
        );
        (outcome.success, outcome.error.unwrap_or_default())
    };

    assert!(!refused, "a marked function ran with no entry");
    assert!(
        error.contains("tumult tools allow-function tumult-rehearsal/make-files"),
        "{error}"
    );
    assert!(taken, "{taken_error}");
    assert!(on_the_cli, "{cli_error}");
    assert!(plain, "{plain_error}");
}

/// The native functions a service starts only under an operator's entry:
/// they act on the machine of the service or destroy data.
#[test]
fn the_native_functions_an_operator_lists_are_these() {
    let registry = tumult_exec::native_registry();
    let plugins = tumult_exec::policy::plugins_of(&ToolPolicy::without_file());
    let mut marked: Vec<String> = registry
        .plugin_names()
        .into_iter()
        .flat_map(|plugin| {
            let executor = registry.get(plugin).expect("a registered plugin");
            executor
                .functions()
                .iter()
                .filter(|function| {
                    tumult_exec::policy::listed_on_a_service(&plugins, plugin, function)
                })
                .map(move |function| format!("{plugin}/{function}"))
                .collect::<Vec<_>>()
        })
        .collect();
    marked.sort();

    assert_eq!(
        marked,
        [
            "tumult-cloud/aws_ec2_terminate_instance",
            "tumult-kubernetes/delete_network_policy",
            "tumult-kubernetes/delete_pod",
            "tumult-net/corrupt_bytes",
            "tumult-net/fragment_stream",
            "tumult-net/inject_latency",
            "tumult-net/start_proxy",
            "tumult-net/stop_proxy",
            "tumult-net/terminate_connections",
            "tumult-net/throttle_bandwidth",
            "tumult-windows/cpu_stress",
            "tumult-windows/network_blackhole",
            "tumult-windows/network_blackhole_rollback",
            "tumult-windows/process_kill",
        ]
    );
}

#[test]
fn a_marked_native_function_is_refused_on_a_service_with_no_entry() {
    let bench = Bench::new();
    let bare = executor(&bench, Seat::Service, &[]);
    let listed = executor(&bench, Seat::Service, &["tumult-net/stop_proxy"]);
    let step = tumult_core::types::Activity {
        name: "stop".into(),
        activity_type: tumult_core::types::ActivityType::Action,
        provider: tumult_core::types::Provider::Native {
            plugin: "tumult-net".into(),
            function: "stop_proxy".into(),
            arguments: [("listen".to_string(), serde_json::json!("127.0.0.1:1"))]
                .into_iter()
                .collect(),
        },
        ..Default::default()
    };

    let refused = tumult_core::runner::ActivityExecutor::execute(&bare, &step);
    let taken = tumult_core::runner::ActivityExecutor::execute(&listed, &step);

    let error = refused.error.unwrap_or_default();
    assert!(
        error.contains("tumult tools allow-function tumult-net/stop_proxy"),
        "{error}"
    );
    // Listed, it runs: the proxy it names is not there.
    let taken_error = taken.error.unwrap_or_default();
    assert!(!taken_error.contains("allow-function"), "{taken_error}");
}

/// The table of marked functions in the production guide: one row for
/// each function a manifest or a native plugin marks, and no other row.
#[test]
fn the_production_guide_lists_every_marked_function() {
    let page = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/guides/production-deployment.md");
    let text = std::fs::read_to_string(&page).expect("the production guide");
    let rows: std::collections::BTreeSet<String> = text
        .lines()
        .filter_map(|line| line.strip_prefix("| tumult-"))
        .filter_map(|rest| rest.split_once(" |"))
        .map(|(name, _)| format!("tumult-{name}"))
        .collect();

    let plugins = tumult_exec::policy::plugins_of(&ToolPolicy::without_file());
    let mut marked = std::collections::BTreeSet::new();
    for found in &plugins.plugins {
        let manifest = &found.manifest;
        let actions = manifest.actions.iter().map(|action| &action.name);
        for function in actions.chain(manifest.probes.iter().map(|probe| &probe.name)) {
            if tumult_exec::policy::listed_on_a_service(&plugins, &manifest.name, function) {
                marked.insert(format!("{}/{function}", manifest.name));
            }
        }
    }
    let registry = tumult_exec::native_registry();
    for plugin in registry.plugin_names() {
        for function in registry.get(plugin).expect("registered").functions() {
            if tumult_exec::policy::listed_on_a_service(&plugins, plugin, function) {
                marked.insert(format!("{plugin}/{function}"));
            }
        }
    }

    assert_eq!(rows, marked);
}
