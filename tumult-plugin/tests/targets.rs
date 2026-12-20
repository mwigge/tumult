//! Each argument of a bundled plugin that names a host, an address, a
//! URL or a container says which kind of target it names, so that the
//! tool policy of a service can judge it.

use tumult_plugin::manifest::{ArgumentType, ScriptArgument, TargetKind};

/// The arguments that look like a target but name none that the step
/// reaches, each with the reason.
const NOT_TARGETS: [(&str, &str, &str); 1] = [(
    "tumult-network",
    "dns_redirect",
    "an address written into the DNS answers of this host; the step does not reach it",
)];

/// Whether the name or the pattern of `argument` looks like a target.
fn looks_like_a_target(argument: &ScriptArgument) -> bool {
    let name = argument.name.as_str();
    let named = [
        "host",
        "address",
        "url",
        "endpoint",
        "container",
        "bootstrap",
        "server",
    ]
    .iter()
    .any(|word| name.contains(word))
        || name.ends_with("_ip")
        || name.ends_with("_ips")
        || name == "target";
    let pattern = argument.pattern.as_deref().unwrap_or_default();
    let an_address = pattern.contains("[0-9]{1,3}") || pattern.contains("[0-9a-fA-F.:]");
    named || an_address
}

/// Each argument of each action and probe of the bundled plugins, with
/// the name of its plugin and of its function.
fn arguments() -> Vec<(String, String, ScriptArgument)> {
    let mut found = Vec::new();
    for plugin in tumult_plugin::discovery::bundled().plugins {
        let manifest = &plugin.manifest;
        let actions = manifest
            .actions
            .iter()
            .map(|action| (&action.name, &action.arguments));
        let probes = manifest
            .probes
            .iter()
            .map(|probe| (&probe.name, &probe.arguments));
        for (function, declared) in actions.chain(probes) {
            for argument in declared {
                found.push((manifest.name.clone(), function.clone(), argument.clone()));
            }
        }
    }
    assert!(found.len() > 300, "the bundled arguments: {}", found.len());
    found
}

#[test]
fn every_argument_that_looks_like_a_target_declares_its_kind() {
    let missing: Vec<String> = arguments()
        .into_iter()
        .filter(|(plugin, _, argument)| {
            looks_like_a_target(argument)
                && argument.target.is_none()
                && !NOT_TARGETS
                    .iter()
                    .any(|(skip, name, _)| skip == plugin && *name == argument.name)
        })
        .map(|(plugin, function, argument)| format!("{plugin}::{function} {}", argument.name))
        .collect();

    assert!(missing.is_empty(), "no target kind: {missing:#?}");
}

#[test]
fn a_target_is_text_and_each_skipped_argument_is_still_there() {
    let all = arguments();
    for (plugin, function, argument) in &all {
        if argument.target.is_some() {
            assert_eq!(
                argument.kind,
                ArgumentType::Text,
                "{plugin}::{function} {}",
                argument.name
            );
        }
    }
    for (plugin, name, _) in NOT_TARGETS {
        assert!(
            all.iter()
                .any(|(owner, _, argument)| owner == plugin && argument.name == name),
            "{plugin} {name} is gone: drop it from the list"
        );
    }
}

#[test]
fn a_manifest_names_the_kind_of_a_target_in_words() {
    let text = "name: t\nversion: \"1\"\ndescription: d\nprobes[0]:\nactions[1]:\n  - name: a\n    script: a.sh\n    description: d\n    arguments[2]:\n      - name: upstream\n        type: text\n        target: host_port\n      - name: ips\n        type: text\n        target: address_list\n";
    let manifest: tumult_plugin::manifest::ScriptPluginManifest =
        toon_format::decode_default(text).unwrap();

    let kinds: Vec<Option<TargetKind>> = manifest.actions[0]
        .arguments
        .iter()
        .map(|argument| argument.target)
        .collect();
    assert_eq!(
        kinds,
        [Some(TargetKind::HostPort), Some(TargetKind::AddressList)]
    );
}
