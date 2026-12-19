//! `tumult discover` through the real binary, with script plugins in a temp
//! dir and the native plugins built into the binary.
//!
//! Every test has a home of its own and a plugin folder in a temp dir. No
//! test runs a plugin script: discover only reads the manifests.

use std::path::Path;
use std::process::{Command, Output};

use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest, ScriptProbe};

/// `tumult discover` with `args` in `dir`: a home of its own and the script
/// plugins of `plugin_path` (and of `dir/plugins`) only.
fn discover(dir: &Path, plugin_path: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tumult"))
        .arg("discover")
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join("home"))
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env("TUMULT_PLUGIN_PATH", plugin_path)
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .output()
        .expect("run tumult")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A script plugin `name` with one action and one probe, in `folder`. The
/// scripts are never written: nothing here runs them.
fn plugin(folder: &Path, name: &str) {
    let manifest = ScriptPluginManifest {
        name: name.to_string(),
        version: "0.0.1".to_string(),
        description: "a plugin of the test".to_string(),
        actions: vec![ScriptAction {
            name: "break-thing".to_string(),
            script: "actions/break-thing.sh".into(),
            description: "Break the thing".to_string(),
        }],
        probes: vec![ScriptProbe {
            name: "thing-is-up".to_string(),
            script: "probes/thing-is-up.sh".into(),
            description: "Say if the thing is up".to_string(),
        }],
    };
    let root = folder.join(name);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("plugin.toon"),
        toon_format::encode_default(&manifest).unwrap(),
    )
    .unwrap();
}

/// The lines under the `header` line of `listing`, up to the next blank line.
fn section(listing: &str, header: &str) -> Vec<String> {
    listing
        .lines()
        .skip_while(|line| !line.starts_with(header))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_string())
        .collect()
}

/// The stderr lines of `output` that warn about a shadowed plugin.
fn shadow_warnings(output: &Output) -> Vec<String> {
    stderr(output)
        .lines()
        .filter(|line| line.contains("shadowed"))
        .map(str::to_string)
        .collect()
}

#[test]
fn discover_lists_the_probes_of_script_and_native_plugins_as_probes() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");

    let output = discover(dir.path(), catalog.to_str().unwrap(), &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    let listing = stdout(&output);
    let actions = section(&listing, "Actions: ");
    let probes = section(&listing, "Probes: ");
    assert!(
        actions.contains(&"tumult-example::break-thing".to_string()),
        "{listing}"
    );
    assert!(
        probes.contains(&"tumult-example::thing-is-up".to_string()),
        "{listing}"
    );
    assert!(
        probes.contains(&"tumult-kubernetes::pod_is_ready".to_string()),
        "{listing}"
    );
    assert!(
        !actions.contains(&"tumult-kubernetes::pod_is_ready".to_string()),
        "{listing}"
    );
}

#[test]
fn discover_of_one_plugin_shows_its_probe() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");

    let output = discover(
        dir.path(),
        catalog.to_str().unwrap(),
        &["--plugin", "tumult-example"],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let listing = stdout(&output);
    assert_eq!(
        section(&listing, "Probes:"),
        ["- thing-is-up: Say if the thing is up"],
        "{listing}"
    );
}

#[test]
fn the_local_folder_named_again_in_the_plugin_path_gives_no_warning() {
    let dir = tempfile::tempdir().unwrap();
    plugin(&dir.path().join("plugins"), "tumult-example");

    let output = discover(dir.path(), "./plugins", &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(shadow_warnings(&output).is_empty(), "{}", stderr(&output));
    assert!(stdout(&output).contains("tumult-example (script)"));
}

#[test]
fn a_plugin_hidden_by_an_earlier_folder_gives_one_warning() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    plugin(&first, "tumult-example");
    plugin(&second, "tumult-example");
    let path = format!("{}:{}", first.display(), second.display());

    let output = discover(dir.path(), &path, &[]);

    let warnings = shadow_warnings(&output);
    assert_eq!(warnings.len(), 1, "{}", stderr(&output));
    assert!(warnings[0].contains("second"), "{}", warnings[0]);
}

#[test]
fn a_script_plugin_named_like_a_native_plugin_gives_one_warning() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-ssh");

    let output = discover(dir.path(), catalog.to_str().unwrap(), &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    let warnings = stderr(&output)
        .lines()
        .filter(|line| line.contains("has the name of a native plugin"))
        .count();
    assert_eq!(warnings, 1, "{}", stderr(&output));
}

#[test]
fn an_unknown_plugin_name_gets_the_list_of_known_names() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");

    let output = discover(
        dir.path(),
        catalog.to_str().unwrap(),
        &["--plugin", "tumult-db"],
    );

    assert!(!output.status.success());
    let error = stderr(&output);
    assert!(error.contains("plugin 'tumult-db' not found"), "{error}");
    assert!(
        error.contains("tumult-cloud, tumult-example, tumult-hold, tumult-http, tumult-kubernetes"),
        "{error}"
    );
}
