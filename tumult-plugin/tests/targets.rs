//! Each argument of a bundled plugin that names a host, an address, a
//! URL or a container says which kind of target it names, so that the
//! tool policy of a service can judge it.

use tumult_plugin::manifest::{ArgumentType, ScriptArgument, TargetKind};

/// The arguments that look like a target but name none that the step
/// reaches, each with the reason.
const NOT_TARGETS: [(&str, &str, &str); 2] = [
    (
        "tumult-process",
        "name",
        "the name of a process on the host the step runs on",
    ),
    (
        "tumult-rehearsal",
        "name",
        "a file or a folder in an area of the folder of the run",
    ),
];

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
        "domain",
        "redirect",
        "dns",
        "fqdn",
        "name",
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
            argument.kind == ArgumentType::Text
                && looks_like_a_target(argument)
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
    for (plugin, name, _) in NOT_TARGETS.iter().chain(NOT_HOSTS.iter()) {
        assert!(
            all.iter()
                .any(|(owner, _, argument)| owner == *plugin && argument.name == *name),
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

/// The arguments whose pattern takes a host name or an address but name
/// no target, each with the reason.
const NOT_HOSTS: [(&str, &str, &str); 22] = [
    (
        "tumult-rehearsal",
        "name",
        "a file or a folder in an area of the folder of the run",
    ),
    (
        "tumult-rehearsal",
        "from",
        "a file in an area of the folder of the run",
    ),
    (
        "tumult-rehearsal",
        "to",
        "a file in an area of the folder of the run",
    ),
    (
        "tumult-rehearsal",
        "prefix",
        "the start of the names of batch files in an area",
    ),
    (
        "tumult-rehearsal",
        "ledger",
        "a file of markers in an area of the folder of the run",
    ),
    ("tumult-rehearsal", "key", "the key of a line of a file"),
    ("tumult-rehearsal", "value", "the value of a line of a file"),
    ("tumult-rehearsal", "text", "the text a file holds"),
    (
        "tumult-db-mysql",
        "mysql_database",
        "a database of the server",
    ),
    ("tumult-db-mysql", "mysql_table", "a table of the server"),
    ("tumult-db-mysql", "mysql_user", "a login of the server"),
    (
        "tumult-db-postgres",
        "pg_database",
        "a database of the server",
    ),
    ("tumult-db-postgres", "pg_table", "a table of the server"),
    ("tumult-db-postgres", "pg_user", "a login of the server"),
    ("tumult-db-redis", "value", "the text written into a key"),
    ("tumult-kafka", "consumer_group", "a group of the brokers"),
    (
        "tumult-kafka",
        "interface",
        "a network interface of the host",
    ),
    ("tumult-kafka", "topic", "a topic of the brokers"),
    (
        "tumult-network",
        "interface",
        "a network interface of the host",
    ),
    (
        "tumult-pumba",
        "interface",
        "a network interface of the container",
    ),
    ("tumult-process", "name", "the name of a local process"),
    (
        "tumult-process",
        "pattern",
        "a pattern of local process command lines",
    ),
];

/// Whether the pattern of `argument` takes a name with dots or an IPv4
/// address.
fn takes_a_host(argument: &ScriptArgument) -> bool {
    let Some(pattern) = argument.pattern.as_deref() else {
        return false;
    };
    let whole = regex_lite::Regex::new(&format!("^(?:{pattern})$")).unwrap();
    ["db.lab.example", "10.0.0.7"]
        .iter()
        .any(|sample| whole.is_match(sample))
}

#[test]
fn every_argument_whose_pattern_takes_a_host_declares_its_kind() {
    let missing: Vec<String> = arguments()
        .into_iter()
        .filter(|(plugin, _, argument)| {
            argument.kind == ArgumentType::Text
                && takes_a_host(argument)
                && argument.target.is_none()
                && !NOT_HOSTS
                    .iter()
                    .any(|(skip, name, _)| skip == plugin && *name == argument.name)
        })
        .map(|(plugin, function, argument)| format!("{plugin}::{function} {}", argument.name))
        .collect();

    assert!(missing.is_empty(), "no target kind: {missing:#?}");
}

/// The default that the scripts of the folder `plugin` give the variable
/// `TUMULT_<NAME>` of `name`: each `${TUMULT_<NAME>:-default}` they hold.
fn script_defaults(plugin: &str, name: &str) -> Vec<(String, String)> {
    let variable = format!("TUMULT_{}:-", name.to_ascii_uppercase());
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../plugins")
        .join(plugin);
    let mut found = Vec::new();
    let mut pending = vec![folder.clone()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "sh") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (at, _) in text.match_indices(&variable) {
                let rest = &text[at + variable.len()..];
                let default = rest.split('}').next().unwrap_or_default();
                let script = path
                    .strip_prefix(&folder)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                found.push((script, default.to_string()));
            }
        }
    }
    found
}

#[test]
fn the_default_of_a_target_in_the_manifest_is_the_default_of_its_scripts() {
    let mut differs = Vec::new();
    for (plugin, function, argument) in arguments() {
        if argument.target.is_none() {
            continue;
        }
        let declared = argument.default.clone().unwrap_or_default();
        for (script, default) in script_defaults(&plugin, &argument.name) {
            // `${TUMULT_X:-}` asks whether a value was given; it is no default.
            if !default.is_empty() && default != declared {
                differs.push(format!(
                    "{plugin}::{function} {}: the manifest says `{declared}`, {script} `{default}`",
                    argument.name
                ));
            }
        }
    }
    differs.sort();
    differs.dedup();

    assert!(differs.is_empty(), "{differs:#?}");
}

#[test]
fn only_a_function_with_a_container_reaches_a_target_from_inside_one() {
    for plugin in tumult_plugin::discovery::bundled().plugins {
        let manifest = &plugin.manifest;
        let actions = manifest.actions.iter().map(|a| (&a.name, &a.arguments));
        let probes = manifest.probes.iter().map(|p| (&p.name, &p.arguments));
        for (function, declared) in actions.chain(probes) {
            let inside = declared
                .iter()
                .any(|argument| argument.reached_from.is_some());
            let container = declared
                .iter()
                .any(|argument| argument.target == Some(TargetKind::Container));
            assert!(
                !inside || container,
                "{}::{function} reaches a target from inside a container it does not name",
                manifest.name
            );
        }
    }
}

/// The port arguments that belong to no host argument of their function,
/// each with the reason.
const NOT_PAIRED: [(&str, &str, &str, &str); 2] = [
    (
        "tumult-kafka",
        "add-broker-latency",
        "kafka_port",
        "the port of the traffic the fault slows on every address",
    ),
    (
        "tumult-network",
        "block-dns",
        "dns_port",
        "the port of the DNS traffic the fault drops on every address",
    ),
];

#[test]
fn every_port_argument_names_the_host_argument_it_belongs_to() {
    let all = arguments();
    let mut wrong = Vec::new();
    for (plugin, function, argument) in &all {
        let a_port = argument.name == "port" || argument.name.ends_with("_port");
        let skipped = NOT_PAIRED
            .iter()
            .any(|(p, f, n, _)| p == plugin && f == function && *n == argument.name);
        match (&argument.port_of, a_port, skipped) {
            (None, true, false) => wrong.push(format!(
                "{plugin}::{function} {} names no host",
                argument.name
            )),
            (Some(_), _, true) | (Some(_), false, _) => {
                wrong.push(format!(
                    "{plugin}::{function} {} is no port of a host",
                    argument.name
                ));
            }
            (Some(host), true, false) => {
                let found = all
                    .iter()
                    .find(|(p, f, a)| p == plugin && f == function && a.name == *host);
                let a_host = found.is_some_and(|(_, _, a)| {
                    matches!(a.target, Some(TargetKind::Host | TargetKind::Address))
                });
                if !a_host || argument.kind != ArgumentType::Integer {
                    wrong.push(format!(
                        "{plugin}::{function} {} pairs with {host}",
                        argument.name
                    ));
                }
            }
            _ => {}
        }
    }
    for (plugin, function, name, _) in NOT_PAIRED {
        assert!(
            all.iter()
                .any(|(p, f, a)| p == plugin && f == function && a.name == name),
            "{plugin}::{function} {name} is gone"
        );
    }

    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_optional_target_without_a_default_says_what_its_absence_reaches() {
    let wrong: Vec<String> = arguments()
        .into_iter()
        .filter(|(_, _, argument)| {
            let optional =
                argument.target.is_some() && argument.default.is_none() && !argument.required;
            optional != argument.absent.is_some()
        })
        .map(|(plugin, function, argument)| format!("{plugin}::{function} {}", argument.name))
        .collect();

    assert!(wrong.is_empty(), "{wrong:#?}");
}
