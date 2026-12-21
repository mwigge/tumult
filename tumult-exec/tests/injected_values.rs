//! A text value of a step reaches a bundled script as plain text: shell
//! syntax in it does not run, and a value that starts with `-` is refused
//! or reaches no program as an option. Each declared text argument of three
//! bundled plugins gets each value below. The scripts are the real ones,
//! and the programs they start are stand-ins.
#![cfg(unix)]

mod bench;

use bench::Bench;
use tumult_plugin::manifest::{ArgumentType, ScriptArgument, ScriptPluginManifest};

/// The plugins whose text arguments get the values.
const PLUGINS: [&str; 3] = ["tumult-process", "tumult-db-postgres", "tumult-pumba"];

fn manifest(plugin: &str) -> ScriptPluginManifest {
    let path = bench::bundled_plugins().join(plugin).join("plugin.toon");
    toon_format::decode_default(&std::fs::read_to_string(path).expect("a manifest"))
        .expect("a typed manifest")
}

/// A value that `argument` takes, for the arguments that are not tried.
fn fitting(argument: &ScriptArgument) -> String {
    match argument.kind {
        ArgumentType::Integer | ArgumentType::Number | ArgumentType::Duration => "1".into(),
        ArgumentType::Boolean => "false".into(),
        ArgumentType::Choice => argument.values[0].clone(),
        ArgumentType::Path => "out.file".into(),
        ArgumentType::Text => match argument.name.as_str() {
            "signal" => "TERM".into(),
            "interface" => "eth0".into(),
            "target_ip" => "10.0.0.1".into(),
            _ => "app".into(),
        },
    }
}

/// The values each text argument gets: each would run the planted program
/// or remove the folder `victim` if the shell read it as code.
fn values(planted: &str, victim: &str) -> Vec<String> {
    vec![
        format!("; rm -rf {victim}"),
        format!("app; {planted}"),
        format!("$({planted})"),
        format!("`{planted}`"),
        format!("app\n{planted}"),
        format!("app && rm -rf {victim}"),
        "-rf".to_string(),
        format!("--exec={planted}"),
    ]
}

/// Whether `value` is a word of the stand-in call `call` before its `--`,
/// where the program reads it as an option.
fn reads_as_an_option(call: &str, value: &str) -> bool {
    call.split(' ')
        .take_while(|word| *word != "--")
        .any(|word| word == value)
}

#[test]
fn shell_syntax_in_a_text_value_runs_nothing() {
    let bench = Bench::new();
    let planted = bench.plant("planted");
    let victim = bench.path("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("kept"), "kept").unwrap();
    let victim = victim.display().to_string();
    let mut holes = Vec::new();
    let mut tried = 0;
    for plugin in PLUGINS {
        let manifest = manifest(plugin);
        let functions = manifest
            .actions
            .iter()
            .map(|a| (&a.name, &a.arguments))
            .chain(manifest.probes.iter().map(|p| (&p.name, &p.arguments)));
        for (function, declared) in functions {
            for tried_argument in declared.iter().filter(|a| a.kind == ArgumentType::Text) {
                for value in values(&planted, &victim) {
                    let mut arguments: Vec<(String, String)> = declared
                        .iter()
                        .filter(|a| a.name != tried_argument.name)
                        // A PostgreSQL step names a container or a host, not
                        // both: with no container, each value reaches the
                        // programs of the host path, where they read it.
                        .filter(|a| !(plugin == "tumult-db-postgres" && a.name == "container_id"))
                        .map(|a| (a.name.clone(), fitting(a)))
                        .collect();
                    arguments.push((tried_argument.name.clone(), value.clone()));
                    let pairs: Vec<(&str, &str)> = arguments
                        .iter()
                        .map(|(n, v)| (n.as_str(), v.as_str()))
                        .collect();

                    let outcome = bench::script(plugin, function, &pairs);
                    tried += 1;

                    let name = format!("{plugin}::{function} {} {value:?}", tried_argument.name);
                    if bench.planted_ran() {
                        holes.push(format!("{name}: the planted program ran"));
                    }
                    if !std::path::Path::new(&victim).join("kept").exists() {
                        holes.push(format!("{name}: the folder was removed"));
                        std::fs::create_dir_all(&victim).unwrap();
                        std::fs::write(std::path::Path::new(&victim).join("kept"), "kept").unwrap();
                    }
                    let calls = bench.calls();
                    let refused = !outcome.success
                        && outcome.error.as_deref().is_some_and(|error| {
                            error.contains(&format!("`{}`", tried_argument.name))
                                || error.contains(&format!(
                                    "TUMULT_{}",
                                    tried_argument.name.to_uppercase()
                                ))
                        });
                    if value.starts_with('-') && !refused {
                        holes.extend(
                            calls
                                .iter()
                                .filter(|call| reads_as_an_option(call, &value))
                                .map(|call| format!("{name}: an option of {call}")),
                        );
                    }
                }
            }
        }
    }
    assert!(tried > 100, "only {tried} steps were tried");
    assert!(holes.is_empty(), "{}", holes.join("\n"));
}

#[test]
fn a_kafka_broker_kill_names_no_host_and_a_step_that_gives_one_is_refused() {
    let _bench = Bench::new();
    let outcome = bench::script("tumult-kafka", "kill-broker", &[("broker_host", "kafka-1")]);
    assert!(!outcome.success, "{outcome:?}");
    assert_eq!(
        outcome.error.as_deref(),
        Some(
            "invalid argument `broker_host`: tumult-kafka::kill-broker takes no such \
             argument. It takes: signal"
        )
    );
}
