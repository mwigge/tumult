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
    assert_eq!(found.len(), 11, "the bundled plugins");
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
/// plugin that it loads in front.
fn script_with_its_files(folder: &str, script: &str) -> String {
    let path = plugins().join(folder).join(script);
    let text = std::fs::read_to_string(&path).expect("a script");
    let mut whole = String::new();
    for line in text.lines() {
        let loaded = [". \"$(dirname \"$0\")/", ". \"${SCRIPT_DIR}/"]
            .iter()
            .find_map(|start| line.strip_prefix(start))
            .and_then(|rest| rest.strip_suffix('"'));
        if let Some(loaded) = loaded {
            let file = path.parent().unwrap().join(loaded);
            whole.push_str(&std::fs::read_to_string(file).expect("a loaded file"));
            whole.push('\n');
        }
    }
    whole.push_str(&text);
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
/// run, and the images that only the operator names.
const GIVEN_BY_TUMULT: [&str; 3] = [
    "TUMULT_RUN_DIR",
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
