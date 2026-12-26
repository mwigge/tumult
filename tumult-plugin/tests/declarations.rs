//! Each bundled manifest declares what its scripts take and what they
//! start: every `TUMULT_*` value a script reads is a declared argument of
//! its action or probe, and every program a script starts is a declared
//! program of its action or probe.
//!
//! How the scan of programs works: it reads each script with the reader of
//! `shell`, and takes the first word of each command, after the keywords,
//! the assignments and the programs that run the rest of their words (such
//! as `timeout` and `setsid`). It reads the fixed code of `sh -c` as a
//! script too. Shell builtins and the functions of the script and of the
//! files it loads start no program.
//!
//! What it can not see: a program named by a variable (a test below finds
//! none), a program that another program starts by its own lookup (the
//! Kafka tools start `kafka-run-class.sh` and `java`), and a program in a
//! container (`docker exec`), which runs there and not on this host.

mod shell;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins")
}

/// The manifest of each bundled plugin, by its folder.
fn manifests() -> BTreeMap<String, serde_json::Value> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(plugins()).expect("the plugins folder") {
        let folder = entry.expect("an entry").path();
        let manifest = folder.join("plugin.toon");
        if !manifest.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&manifest).expect("a manifest");
        let value: serde_json::Value = toon_format::decode_default(&text).expect("a manifest");
        let name = folder.file_name().unwrap().to_string_lossy().to_string();
        found.insert(name, value);
    }
    assert_eq!(found.len(), 12, "the bundled plugins");
    found
}

/// Each action and probe of `manifest`: its name, its script and the
/// arguments it declares.
fn functions(manifest: &serde_json::Value) -> Vec<(String, String, Vec<serde_json::Value>)> {
    let mut found = Vec::new();
    for kind in ["actions", "probes"] {
        for function in manifest[kind].as_array().into_iter().flatten() {
            let arguments = function["arguments"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            found.push((
                function["name"].as_str().unwrap().to_string(),
                function["script"].as_str().unwrap().to_string(),
                arguments,
            ));
        }
    }
    found
}

/// The text of `script` of the plugin in `folder`, with the files of the
/// plugin that it loads in front, each with the files it loads, and the text of a script of the plugin
/// that it runs in its place (`exec sh "$(dirname "$0")/other.sh"`) after
/// it: the values and the programs of that script are those of the step.
fn script_with_its_files(folder: &str, script: &str) -> String {
    let path = plugins().join(folder).join(script);
    let text = std::fs::read_to_string(&path).expect("a script");
    let mut whole = String::new();
    let mut runs = Vec::new();
    for line in text.lines() {
        let sourced = [". \"$(dirname \"$0\")/", ". \"${SCRIPT_DIR}/"]
            .iter()
            .find_map(|start| line.strip_prefix(start))
            .and_then(|rest| rest.strip_suffix('"'));
        // A script of the plugin that this one starts in a session of its
        // own, a worker that outlives the step: its programs count too.
        let started = line
            .split_once("setsid sh \"$(dirname \"$0\")/")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(file, _)| file);
        let loaded = sourced.or(started);
        if let Some(loaded) = loaded {
            // With the files it loads in turn.
            let dir = Path::new(script).parent().unwrap_or(Path::new(""));
            let file = dir.join(loaded).to_string_lossy().to_string();
            whole.push_str(&script_with_its_files(folder, &file));
            whole.push('\n');
        }
        let run = line
            .trim_start()
            .strip_prefix("exec sh \"$(dirname \"$0\")/")
            .and_then(|rest| rest.split_once('"'))
            .map(|(other, _)| other);
        if let Some(other) = run {
            let dir = Path::new(script).parent().unwrap_or(Path::new(""));
            runs.push(dir.join(other).to_string_lossy().to_string());
        }
    }
    whole.push_str(&text);
    for other in runs {
        whole.push('\n');
        whole.push_str(&script_with_its_files(folder, &other));
    }
    whole
}

/// The `TUMULT_*` variables that `text` reads, comments left out.
fn variables_read(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
    {
        let mut rest = line;
        while let Some(at) = rest.find("TUMULT_") {
            let name: String = rest[at..]
                .chars()
                .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
                .collect();
            rest = &rest[at + name.len()..];
            found.insert(name);
        }
    }
    found
}

/// What Tumult gives a script, which no step declares: the folder of the
/// run, the event of a control, and the images that only the operator
/// names.
const GIVEN_BY_TUMULT: [&str; 4] = [
    "TUMULT_RUN_DIR",
    "TUMULT_CONTROL_EVENT",
    "TUMULT_PUMBA_IMAGE",
    "TUMULT_STRESS_IMAGE",
];

#[test]
fn every_value_a_bundled_script_reads_is_an_argument_it_declares() {
    let mut wrong = Vec::new();
    for (folder, manifest) in manifests() {
        for (function, script, arguments) in functions(&manifest) {
            let declared: BTreeSet<String> = arguments
                .iter()
                .map(|argument| {
                    let name = argument["name"].as_str().expect("a name");
                    format!("TUMULT_{}", name.to_uppercase())
                })
                .collect();
            let read: BTreeSet<String> = variables_read(&script_with_its_files(&folder, &script))
                .into_iter()
                .filter(|name| !GIVEN_BY_TUMULT.contains(&name.as_str()))
                .collect();
            if declared != read {
                wrong.push(format!(
                    "{folder}::{function}: reads {read:?}, declares {declared:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The default of `variable` in `text`, as `${VARIABLE:-default}` gives it.
/// A default that the script makes of another value, such as a file in the
/// folder of the run, is no fixed text: it counts as none.
fn default_in(text: &str, variable: &str) -> Option<String> {
    let start = format!("${{{variable}:-");
    let at = text.find(&start)? + start.len();
    let mut depth = 0;
    let end = text[at..].char_indices().find_map(|(i, c)| match c {
        '{' => {
            depth += 1;
            None
        }
        '}' if depth == 0 => Some(i),
        '}' => {
            depth -= 1;
            None
        }
        _ => None,
    })?;
    let default = &text[at..at + end];
    (!default.contains('$')).then(|| default.to_string())
}

#[test]
fn the_default_a_manifest_names_is_the_default_of_the_script() {
    let mut wrong = Vec::new();
    for (folder, manifest) in manifests() {
        for (function, script, arguments) in functions(&manifest) {
            let text = script_with_its_files(&folder, &script);
            for argument in &arguments {
                let name = argument["name"].as_str().unwrap();
                let variable = format!("TUMULT_{}", name.to_uppercase());
                let script_default = default_in(&text, &variable).filter(|d| !d.is_empty());
                let declared = argument["default"].as_str().map(str::to_string);
                if declared != script_default {
                    wrong.push(format!(
                        "{folder}::{function} {name}: script {script_default:?}, manifest \
                         {declared:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The programs that `function` of a manifest declares, each alternative
/// on its own and without the `?` of a program that may be missing.
fn programs_declared(manifest: &serde_json::Value, function: &str) -> BTreeSet<String> {
    let mut declared = BTreeSet::new();
    for kind in ["actions", "probes"] {
        for entry in manifest[kind].as_array().into_iter().flatten() {
            if entry["name"] != function {
                continue;
            }
            for program in entry["programs"].as_array().into_iter().flatten() {
                let text = program.as_str().expect("a name");
                let text = text.strip_suffix('?').unwrap_or(text);
                declared.extend(text.split('|').map(str::to_string));
            }
        }
    }
    declared
}

#[test]
fn every_program_a_bundled_script_starts_is_a_program_its_function_declares() {
    let mut wrong = Vec::new();
    for (folder, manifest) in manifests() {
        for (function, script, _) in functions(&manifest) {
            let declared = programs_declared(&manifest, &function);
            let started = shell::programs(&script_with_its_files(&folder, &script));
            if declared != started {
                let missing: Vec<&String> = started.difference(&declared).collect();
                let unused: Vec<&String> = declared.difference(&started).collect();
                wrong.push(format!(
                    "{folder}::{function}: starts but does not declare {missing:?}; declares but \
                     does not start {unused:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn no_bundled_script_starts_a_program_that_a_variable_names() {
    let mut wrong = Vec::new();
    for (folder, manifest) in manifests() {
        for (_, script, _) in functions(&manifest) {
            let text = script_with_its_files(&folder, &script);
            for program in shell::programs(&text) {
                if program.contains('$') || program.contains('/') {
                    wrong.push(format!("{folder}/{script} starts {program}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Scripts and the programs the scan finds in them.
const SCANNED: [(&str, &[&str]); 10] = [
    ("docker ps | grep -c x", &["docker", "grep"]),
    ("if ! command -v tc >/dev/null; then tc qdisc; fi", &["tc"]),
    ("X=$(date -u +%s)\necho \"$X\"", &["date"]),
    ("timeout 5 dd if=/dev/zero of=/dev/null", &["dd", "timeout"]),
    (
        "setsid sh -c 'exec openssl rand 4' &",
        &["openssl", "setsid", "sh"],
    ),
    ("say() { echo \"$1\"; }\nsay hi", &[]),
    (
        "validate_enum() { :; }\nvalidate_enum \"T\" \"$R\" \"docker podman\"\n\"$R\" ps",
        &["docker", "podman"],
    ),
    ("docker exec app psql -c 'select 1'", &["docker"]),
    ("A=1 B=2 awk '{print}' < f", &["awk"]),
    ("kill -0 1 && printf '%s' ok && [ -f x ] && echo yes", &[]),
];

#[test]
fn the_scan_finds_the_programs_a_script_starts() {
    for (script, expected) in SCANNED {
        let found: Vec<String> = shell::programs(script).into_iter().collect();
        assert_eq!(found, expected, "{script}");
    }
}

#[test]
fn each_default_and_pattern_of_a_bundled_manifest_holds_for_its_own_declaration() {
    let mut wrong = Vec::new();
    for folder in manifests().keys() {
        let text = std::fs::read_to_string(plugins().join(folder).join("plugin.toon"))
            .expect("a manifest");
        let manifest: tumult_plugin::manifest::ScriptPluginManifest =
            toon_format::decode_default(&text).expect("a typed manifest");
        let arguments = manifest
            .actions
            .iter()
            .flat_map(|a| &a.arguments)
            .chain(manifest.probes.iter().flat_map(|p| &p.arguments));
        for argument in arguments {
            if let Some(default) = &argument.default {
                if let Err(reason) = tumult_plugin::declared::check_value(argument, default) {
                    wrong.push(format!("{folder} {}: {reason}", argument.name));
                }
            }
            if argument.kind == tumult_plugin::manifest::ArgumentType::Choice
                && argument.values.is_empty()
            {
                wrong.push(format!(
                    "{folder} {}: a choice with no words",
                    argument.name
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A process name or pattern that the manifest takes is one the script
/// takes too, and the other way round.
#[test]
fn the_pattern_of_a_process_name_refuses_what_the_script_refuses() {
    let text = std::fs::read_to_string(plugins().join("tumult-process/plugin.toon")).expect("read");
    let manifest: tumult_plugin::manifest::ScriptPluginManifest =
        toon_format::decode_default(&text).expect("a typed manifest");
    let name = manifest.actions[0]
        .arguments
        .iter()
        .find(|a| a.name == "name")
        .expect("name");
    for good in [
        "nginx",
        "java -jar app.jar",
        "/usr/sbin/sshd",
        "ab-cde_f.g:h=i@j",
        "abc",
    ] {
        assert_eq!(
            tumult_plugin::declared::check_value(name, good),
            Ok(()),
            "{good}"
        );
    }
    for bad in [
        "-u0", ".", ".*", "^", "a|", "[a-z]", "x?", "ab", "a b c", "nginx;id", "-nginx",
    ] {
        assert!(
            tumult_plugin::declared::check_value(name, bad).is_err(),
            "{bad}"
        );
    }
}

/// The text arguments that keep no pattern, with the reason. Each other
/// text argument of a bundled manifest has a pattern or a list of words.
const FREE_TEXT: [(&str, &str, &str); 6] = [
    (
        "tumult-db-mysql",
        "mysql_password",
        "it reaches mysql in MYSQL_PWD, never as a word of a command",
    ),
    (
        "tumult-db-postgres",
        "pg_password",
        "it reaches the tools in a .pgpass file of the run",
    ),
    (
        "tumult-db-redis",
        "redis_auth",
        "it reaches redis-cli in REDISCLI_AUTH",
    ),
    (
        "tumult-timewarp",
        "token_secret",
        "it is only hashed with sha256sum, through a pipe",
    ),
    (
        "tumult-loadtest",
        "k6_out",
        "the rule of k6_out settles it: a file in the folder of the run, or an operator output",
    ),
    (
        "tumult-loadtest",
        "k6_script",
        "the rule for load scripts settles it, on the seat of the run",
    ),
];

#[test]
fn every_text_argument_that_reaches_a_program_has_a_pattern() {
    let mut free = Vec::new();
    for folder in manifests().keys() {
        let text = std::fs::read_to_string(plugins().join(folder).join("plugin.toon"))
            .expect("a manifest");
        let manifest: tumult_plugin::manifest::ScriptPluginManifest =
            toon_format::decode_default(&text).expect("a typed manifest");
        let arguments = manifest
            .actions
            .iter()
            .flat_map(|a| &a.arguments)
            .chain(manifest.probes.iter().flat_map(|p| &p.arguments));
        for argument in arguments {
            let listed = FREE_TEXT
                .iter()
                .any(|(plugin, name, _)| plugin == folder && *name == argument.name);
            if argument.kind == tumult_plugin::manifest::ArgumentType::Text
                && argument.pattern.is_none()
                && !listed
            {
                free.push(format!("{folder} {}", argument.name));
            }
        }
    }
    free.sort();
    free.dedup();
    assert!(free.is_empty(), "{}", free.join("\n"));
}

#[test]
fn the_typed_arguments_take_what_their_programs_take_and_nothing_else() {
    let cases: [(&str, &str, &[&str], &[&str]); 8] = [
        (
            "tumult-network",
            "dns_port",
            &["53", "65535"],
            &["0", "65536", "53;id", "-1"],
        ),
        (
            "tumult-network",
            "ping_count",
            &["1", "10"],
            &["0", "1 2", "-c"],
        ),
        (
            "tumult-network",
            "target_ip",
            &["10.0.0.1", "fe80::1"],
            &["10.0.0.1 -j", "a\"b"],
        ),
        (
            "tumult-stress",
            "vm_bytes",
            &["256m", "1G", "50%"],
            &["1g;id", "-1", "1 g"],
        ),
        ("tumult-stress", "cpu_load", &["0", "100"], &["101", "x"]),
        (
            "tumult-kafka",
            "cluster_ips",
            &["10.0.0.1,10.0.0.2"],
            &["10.0.0.1 *", "a,b"],
        ),
        (
            "tumult-loadtest",
            "otel_endpoint",
            &[
                "http://collector:4318",
                "https://otel.example.com/v1/metrics",
            ],
            &[
                "http://user:pass@collector:4318",
                "file:///etc/passwd",
                "http://a b",
            ],
        ),
        (
            "tumult-pumba",
            "container",
            &["web-1"],
            &["a\"b", "web\n1", "-web", "x'y", "re2:a\"b"],
        ),
    ];
    for (folder, name, good, bad) in cases {
        let text = std::fs::read_to_string(plugins().join(folder).join("plugin.toon"))
            .expect("a manifest");
        let manifest: tumult_plugin::manifest::ScriptPluginManifest =
            toon_format::decode_default(&text).expect("a typed manifest");
        let declarations: Vec<_> = manifest
            .actions
            .iter()
            .flat_map(|a| &a.arguments)
            .chain(manifest.probes.iter().flat_map(|p| &p.arguments))
            .filter(|a| a.name == name)
            .collect();
        assert!(!declarations.is_empty(), "{folder} {name}");
        for declaration in declarations {
            for value in good {
                assert_eq!(
                    tumult_plugin::declared::check_value(declaration, value),
                    Ok(()),
                    "{folder} {name} {value}"
                );
            }
            for value in bad {
                assert!(
                    tumult_plugin::declared::check_value(declaration, value).is_err(),
                    "{folder} {name} {value:?}"
                );
            }
        }
    }
}

#[test]
fn a_process_action_takes_no_pid_of_the_system_and_a_pattern_of_six_characters() {
    let text = std::fs::read_to_string(plugins().join("tumult-process/plugin.toon")).expect("read");
    let manifest: tumult_plugin::manifest::ScriptPluginManifest =
        toon_format::decode_default(&text).expect("a typed manifest");
    for action in &manifest.actions {
        let argument = |name: &str| {
            action
                .arguments
                .iter()
                .find(|a| a.name == name)
                .unwrap_or_else(|| panic!("{} {name}", action.name))
        };
        for pid in ["0", "1"] {
            assert!(tumult_plugin::declared::check_value(argument("pid"), pid).is_err());
        }
        assert_eq!(
            tumult_plugin::declared::check_value(argument("pid"), "2"),
            Ok(())
        );
        for good in ["worker --queue", "abcdef", "x.nginx", "ab nginx"] {
            assert_eq!(
                tumult_plugin::declared::check_value(argument("pattern"), good),
                Ok(()),
                "{good}"
            );
        }
        for bad in ["nginx", "abc", "......", "-nginx-x", "a b c d e f"] {
            assert!(
                tumult_plugin::declared::check_value(argument("pattern"), bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(
            tumult_plugin::declared::check_value(argument("count"), "3"),
            Ok(())
        );
    }
}

#[test]
fn a_pumba_action_takes_a_container_pattern_of_plain_signs() {
    let text = std::fs::read_to_string(plugins().join("tumult-pumba/plugin.toon")).expect("read");
    let manifest: tumult_plugin::manifest::ScriptPluginManifest =
        toon_format::decode_default(&text).expect("a typed manifest");
    for action in &manifest.actions {
        let container = action
            .arguments
            .iter()
            .find(|a| a.name == "container")
            .expect("container");
        for good in ["web-1", "re2:^web-[0-9]+$", "re2:(api|web)"] {
            assert_eq!(
                tumult_plugin::declared::check_value(container, good),
                Ok(()),
                "{} {good}",
                action.name
            );
        }
        for bad in ["re2:a\"b", "re2:a\nb", "re2:a b", "re2:a\\b", "re2:"] {
            assert!(
                tumult_plugin::declared::check_value(container, bad).is_err(),
                "{} {bad:?}",
                action.name
            );
        }
    }
}

/// The longest a step may run, in seconds: the longest timeout of a
/// script step and the longest hold.
const LONGEST_STEP_S: i64 = 3600;

/// How many of the unit of the argument `name` make a second, when it is
/// the time a step takes: in seconds, or in milliseconds as its name or its
/// description says.
fn time_unit(name: &str, description: &str) -> Option<i64> {
    if name.ends_with("_ms") || description.contains("milliseconds") {
        return Some(1000);
    }
    let seconds =
        ["timeout", "duration", "interval"].contains(&name) || name.ends_with("_duration");
    seconds.then_some(1)
}

/// The longest a size of a bundled manifest may be, in its own unit.
#[test]
fn every_size_of_a_bundled_manifest_is_bounded() {
    let mut unbounded = Vec::new();
    for (plugin, manifest) in manifests() {
        for (function, _, arguments) in functions(&manifest) {
            for argument in arguments {
                let name = argument["name"].as_str().unwrap();
                let text = argument["type"].as_str() == Some("text");
                if !text || !(name.ends_with("bytes") || name == "memory_limit" || name == "rate") {
                    continue;
                }
                let pattern = argument["pattern"].as_str().unwrap_or_default();
                let whole = regex_lite::Regex::new(&format!("^(?:{pattern})$")).unwrap();
                for too_big in [
                    "100g",
                    "100000000m",
                    "101%",
                    "1000000000000",
                    "100gbit",
                    "1tbit",
                ] {
                    if pattern.is_empty() || whole.is_match(too_big) {
                        unbounded.push(format!("{plugin}/{function} {name} takes {too_big}"));
                    }
                }
            }
        }
    }
    assert_eq!(unbounded, Vec::<String>::new());
}

#[test]
fn every_number_of_a_bundled_manifest_has_both_bounds() {
    let mut unbounded = Vec::new();
    for (plugin, manifest) in manifests() {
        for (function, _, arguments) in functions(&manifest) {
            for argument in arguments {
                let kind = argument["type"].as_str().unwrap_or_default();
                if !["integer", "number", "duration"].contains(&kind) {
                    continue;
                }
                let name = argument["name"].as_str().unwrap().to_string();
                let (min, max) = (argument["min"].as_i64(), argument["max"].as_i64());
                let place = format!("{plugin}/{function} {name}");
                let Some((min, max)) = min.zip(max) else {
                    unbounded.push(format!("{place}: no min or no max"));
                    continue;
                };
                let percent = name.ends_with("_pct")
                    || ["correlation", "load", "cpu_load"].contains(&name.as_str());
                if percent && (min < 0 || max > 100) {
                    unbounded.push(format!("{place}: a percentage runs 0 to 100"));
                }
                let description = argument["description"].as_str().unwrap_or_default();
                if let Some(unit) =
                    time_unit(&name, description).or(Some(1).filter(|_| kind == "duration"))
                {
                    if max > LONGEST_STEP_S * unit {
                        unbounded.push(format!("{place}: longer than a step may run"));
                    }
                }
            }
        }
    }
    assert_eq!(unbounded, Vec::<String>::new());
}
