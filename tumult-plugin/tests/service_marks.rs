//! The functions a bundled manifest marks as ones the operator of a service
//! lists (`on_a_service: listed`): those that drop data on purpose or load
//! the host that runs them. Any change to the set is a change of what a
//! remote caller of a service may start, so this test pins it.

use std::collections::BTreeSet;

use tumult_plugin::manifest::{OnAService, ScriptPluginManifest};

#[test]
fn the_bundled_functions_an_operator_lists_are_these() {
    let marked: BTreeSet<String> = tumult_plugin::discovery::bundled()
        .into_manifests()
        .iter()
        .flat_map(|manifest| {
            let actions = manifest
                .actions
                .iter()
                .filter(|action| action.on_a_service == OnAService::Listed)
                .map(|action| format!("{}/{}", manifest.name, action.name));
            let probes = manifest
                .probes
                .iter()
                .filter(|probe| probe.on_a_service == OnAService::Listed)
                .map(|probe| format!("{}/{}", manifest.name, probe.name));
            actions.chain(probes).collect::<Vec<_>>()
        })
        .collect();

    let expected: BTreeSet<String> = [
        "tumult-db-postgres/backup",
        "tumult-db-postgres/drop-database",
        "tumult-db-postgres/exhaust-connections",
        "tumult-db-postgres/restore",
        "tumult-db-redis/flush-all",
        "tumult-db-redis/flush-db",
        "tumult-kafka/add-broker-latency",
        "tumult-kafka/kill-broker",
        "tumult-kafka/partition-broker",
        "tumult-kafka/partition-broker-rollback",
        "tumult-loadtest/k6-start",
        "tumult-loadtest/k6-stop",
        "tumult-network/add-corruption",
        "tumult-network/add-latency",
        "tumult-network/add-packet-loss",
        "tumult-network/block-dns",
        "tumult-network/block-dns-rollback",
        "tumult-network/delay-dns",
        "tumult-network/partition-host",
        "tumult-network/partition-host-rollback",
        "tumult-network/redirect-dns",
        "tumult-network/redirect-dns-rollback",
        "tumult-network/reset-tc",
        "tumult-process/kill-process",
        "tumult-process/resume-process",
        "tumult-process/suspend-process",
        "tumult-rehearsal/burn-cpu",
        "tumult-rehearsal/fill",
        "tumult-rehearsal/freeze-worker",
        "tumult-rehearsal/kill-worker",
        "tumult-rehearsal/make-files",
        "tumult-rehearsal/start-worker",
        "tumult-stress/combined-stress",
        "tumult-stress/cpu-stress",
        "tumult-stress/io-stress",
        "tumult-stress/memory-stress",
        "tumult-timewarp/advance-clock-past-cert-expiry",
        "tumult-timewarp/entropy-drain",
        "tumult-timewarp/rng-pressure",
        "tumult-timewarp/skew-clock",
        "tumult-timewarp/token-ttl",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(marked, expected);
}

#[test]
fn a_manifest_takes_only_listed_as_a_mark() {
    let text = |mark: &str| {
        format!(
            "name: p\nversion: \"1\"\ndescription: d\nactions[1]:\n  - name: a\n    \
             script: actions/a.sh\n    description: d\n    on_a_service: {mark}\nprobes[0]:\n"
        )
    };

    let listed: ScriptPluginManifest = toon_format::decode_default(&text("listed")).unwrap();
    let other: Result<ScriptPluginManifest, _> = toon_format::decode_default(&text("open"));

    assert_eq!(listed.actions[0].on_a_service, OnAService::Listed);
    assert!(other.is_err());
    assert_eq!(
        listed.function("a").map(|function| function.on_a_service),
        Some(OnAService::Listed)
    );
}

#[test]
fn a_manifest_written_back_names_only_the_mark_of_a_listed_function() {
    let cleared = tumult_plugin::manifest::ScriptAction {
        name: "read".into(),
        ..Default::default()
    };
    let listed = tumult_plugin::manifest::ScriptAction {
        name: "drop".into(),
        on_a_service: OnAService::Listed,
        ..Default::default()
    };

    let cleared = serde_json::to_value(&cleared).expect("the action as JSON");
    let listed = serde_json::to_value(&listed).expect("the action as JSON");

    assert_eq!(cleared.get("on_a_service"), None);
    assert_eq!(listed["on_a_service"], "listed");
}

#[test]
fn the_bundled_functions_whose_entry_names_a_value_are_these() {
    let bound: BTreeSet<(String, String)> = tumult_plugin::discovery::bundled()
        .into_manifests()
        .iter()
        .flat_map(|manifest| {
            let actions = manifest
                .actions
                .iter()
                .map(|action| (&action.name, &action.entry_names, action.on_a_service));
            let probes = manifest
                .probes
                .iter()
                .map(|probe| (&probe.name, &probe.entry_names, probe.on_a_service));
            actions
                .chain(probes)
                .filter_map(|(name, bound, mark)| {
                    let argument = bound.as_ref()?;
                    assert_eq!(mark, OnAService::Listed, "{}/{name}", manifest.name);
                    Some((format!("{}/{name}", manifest.name), argument.clone()))
                })
                .collect::<Vec<_>>()
        })
        .collect();

    let expected: BTreeSet<(String, String)> = [
        ("tumult-db-postgres/drop-database", "pg_database"),
        ("tumult-db-postgres/restore", "pg_database"),
    ]
    .into_iter()
    .map(|(function, argument)| (function.to_string(), argument.to_string()))
    .collect();
    assert_eq!(bound, expected);
}

#[test]
fn a_bound_argument_is_a_required_text_of_its_function() {
    for manifest in tumult_plugin::discovery::bundled().into_manifests() {
        for action in &manifest.actions {
            let Some(bound) = &action.entry_names else {
                continue;
            };
            let argument = action
                .arguments
                .iter()
                .find(|argument| argument.name == *bound)
                .unwrap_or_else(|| panic!("{}/{} declares no {bound}", manifest.name, action.name));
            assert!(argument.required, "{}/{}", manifest.name, action.name);
        }
    }
}
