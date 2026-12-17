//! No bundled script starts a program, an image or shell code that a
//! `TUMULT_*` value names, unless only the operator can set that value.
//! [`ARGUMENT_RULES`] lists those values.

mod shell;

use std::path::{Path, PathBuf};

use tumult_plugin::arguments::{Bound, ARGUMENT_RULES};

fn plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins")
}

/// The shell scripts in `folder` and below it.
fn scripts(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).expect("a folder of plugins");
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(scripts(&path));
        } else if path.extension().is_some_and(|extension| extension == "sh") {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// Each script that starts what a value names: the plugin, the script in it
/// and the variable of the value.
fn findings() -> Vec<(String, String, String)> {
    let root = plugins();
    let mut found = Vec::new();
    for path in scripts(&root) {
        let text = std::fs::read_to_string(&path).expect("a script");
        let name = path.strip_prefix(&root).unwrap().to_string_lossy();
        let (plugin, script) = name.split_once('/').expect("a script of a plugin");
        for variable in shell::started_by(&text) {
            found.push((plugin.to_string(), script.to_string(), variable));
        }
    }
    found
}

/// Whether only the operator sets `variable` for the scripts of `plugin`.
fn only_the_operator_sets(plugin: &str, variable: &str) -> bool {
    ARGUMENT_RULES.iter().any(|rule| {
        let same = format!("TUMULT_{}", rule.argument.to_uppercase()) == variable;
        rule.plugin == plugin && same && matches!(rule.bound, Bound::Operator(_))
    })
}

#[test]
fn no_bundled_script_starts_what_an_experiment_names() {
    let open: Vec<String> = findings()
        .into_iter()
        .filter(|(plugin, _, variable)| !only_the_operator_sets(plugin, variable))
        .map(|(plugin, script, variable)| format!("{plugin}/{script} starts what {variable} names"))
        .collect();

    assert!(
        open.is_empty(),
        "an experiment can set these values. Use a fixed program, check the value with \
         validate_enum, or give it a rule in ARGUMENT_RULES:\n{}",
        open.join("\n")
    );
}

/// The scripts as they were before their values had a rule: without the
/// table, the check finds each place where a value names what starts.
#[test]
fn without_the_rules_the_check_finds_every_script_that_starts_a_named_program() {
    let found: Vec<String> = findings()
        .iter()
        .map(|(plugin, script, variable)| format!("{plugin}/{script} {variable}"))
        .collect();

    let mut expected: Vec<String> = [
        "iptables-loss",
        "kill-container",
        "netem-corrupt",
        "netem-delay",
        "netem-duplicate",
        "netem-loss",
        "netem-rate",
        "pause-container",
        "stop-container",
        "stress-container",
    ]
    .map(|action| format!("tumult-pumba/actions/{action}.sh TUMULT_PUMBA_IMAGE"))
    .to_vec();
    expected.extend(
        [
            "tumult-kafka/probes/broker-count.sh TUMULT_KAFKA_DIR",
            "tumult-kafka/probes/consumer-lag.sh TUMULT_KAFKA_DIR",
            "tumult-kafka/probes/under-replicated.sh TUMULT_KAFKA_DIR",
            "tumult-loadtest/drivers/k6-start.sh TUMULT_K6_BINARY",
            "tumult-pumba/actions/stress-container.sh TUMULT_STRESS_IMAGE",
            "tumult-timewarp/actions/skew-clock.sh TUMULT_FAKETIME_CMD",
            "tumult-timewarp/probes/clock-offset.sh TUMULT_TARGET_CMD",
        ]
        .map(String::from),
    );
    expected.sort();
    assert_eq!(found, expected);
}

/// Ways a script can start what `TUMULT_X` names.
const STARTS: [&str; 25] = [
    "\"$TUMULT_X\" run",
    "X=\"${TUMULT_X:-k6}\"\nif true; then\n    exec \"${X}\" run\nfi",
    "DIR=$TUMULT_X\nTOOL=\"${DIR}/bin/tool\"\n\"$TOOL\" --list 2>&1 | head -n 1",
    "${OTHER:-$TUMULT_X}",
    "true && \"$TUMULT_X\"",
    "cat list | \"$TUMULT_X\"",
    "out=$(\"$TUMULT_X\" 2>/dev/null)",
    "out=`$TUMULT_X`",
    "sh -c \"$TUMULT_X\"",
    "bash -euc \"a $TUMULT_X b\"",
    "sh \"$TUMULT_X\"",
    ". \"$TUMULT_X\"",
    "eval \"run $TUMULT_X\"",
    "timeout 5 \"$TUMULT_X\"",
    "env A=b \"$TUMULT_X\"",
    "PATH=\"$TUMULT_X/bin:$PATH\" tool",
    "export LD_PRELOAD=\"$TUMULT_X\"",
    "run() { \"$@\"; }\nrun \"$TUMULT_X\"",
    "set -- \"$TUMULT_X\" run\n\"$@\"",
    "for tool in $TUMULT_X; do \"$tool\"; done",
    "docker exec -i app \"$TUMULT_X\"",
    "docker exec app sh -c \"$TUMULT_X\"",
    "docker run --rm -v a:b --network=host \"$TUMULT_X\" tool",
    "pumba stress --stress-image \"$TUMULT_X\" app",
    "pumba stress \"--stress-image=$TUMULT_X\" app",
];

/// Ways a script can use `TUMULT_X` that start nothing it names.
const ONLY_USES: [&str; 13] = [
    "kill -s TERM \"$TUMULT_X\"",
    "echo \"$TUMULT_X\" > out",
    "tool 2> \"$TUMULT_X\" run",
    "# \"$TUMULT_X\"",
    "echo '\n$TUMULT_X\n'",
    "cat <<EOF\n$TUMULT_X\nEOF\necho done",
    "docker exec -i \"$TUMULT_X\" tool",
    "docker run --rm -e \"A=$TUMULT_X\" image tool \"$TUMULT_X\"",
    "timeout \"$TUMULT_X\" tool",
    "validate_enum \"TUMULT_X\" \"$TUMULT_X\" \"docker podman\"\n\"$TUMULT_X\" ps",
    "case \"$TUMULT_X\" in\n    a|b) echo yes ;;\nesac",
    "[ -z \"$TUMULT_X\" ] || echo \"$(( 1 + 2 ))\"",
    "sh -c 'tool \"$0\"' \"$TUMULT_X\"",
];

#[test]
fn the_check_follows_a_value_to_the_program_it_names() {
    let missed: Vec<&str> = STARTS
        .into_iter()
        .filter(|script| !shell::started_by(script).contains("TUMULT_X"))
        .collect();

    assert!(missed.is_empty(), "{}", missed.join("\n\n"));
}

#[test]
fn the_check_passes_a_value_that_names_no_program() {
    let wrong: Vec<&str> = ONLY_USES
        .into_iter()
        .filter(|script| !shell::started_by(script).is_empty())
        .collect();

    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
