//! `tumult discover` through the real binary, with script plugins in a temp
//! dir and the native plugins built into the binary.
//!
//! Every test has a home of its own. A plugin of a test is in an admin
//! folder that its tool policy allows with its digest. No test runs a
//! plugin script: discover only reads the manifests.

use std::path::Path;
use std::process::{Command, Output};

use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest, ScriptProbe};
use tumult_plugin::Layer;

/// `tumult discover` with `args` in `dir`: a home of its own whose tool
/// policy allows the plugin folders `admin` as they are now, and no plugin
/// path.
fn discover(dir: &Path, admin: &[&Path], args: &[&str]) -> Output {
    discover_with(dir, admin, args, &[])
}

/// [`discover`], with the settings `env` too.
fn discover_with(dir: &Path, admin: &[&Path], args: &[&str], env: &[(&str, &str)]) -> Output {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    if !admin.is_empty() {
        tumult_test_utils::allow_plugin_folders(&home, admin);
    }
    Command::new(env!("CARGO_BIN_EXE_tumult"))
        .arg("discover")
        .args(args)
        .current_dir(dir)
        .env("HOME", &home)
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env_remove("TUMULT_PLUGIN_PATH")
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .envs(env.iter().copied())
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
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: tumult_plugin::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
        probes: vec![ScriptProbe {
            name: "thing-is-up".to_string(),
            script: "probes/thing-is-up.sh".into(),
            description: "Say if the thing is up".to_string(),
            layer: Some(Layer::Grey),
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: tumult_plugin::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
    };
    let root = folder.join(name);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("plugin.toon"),
        tumult_core::toon::write(&manifest).unwrap(),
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

#[test]
fn discover_lists_the_probes_of_script_and_native_plugins_as_probes() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");

    let output = discover(dir.path(), &[&catalog.join("tumult-example")], &[]);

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
        &[&catalog.join("tumult-example")],
        &["--plugin", "tumult-example"],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let listing = stdout(&output);
    assert_eq!(
        section(&listing, "Probes:"),
        ["- thing-is-up [Told]: Say if the thing is up"],
        "{listing}"
    );
    assert!(
        listing.contains("Told (grey box): it reads what the service"),
        "{listing}"
    );
}

#[test]
fn discover_says_where_a_probe_of_a_native_plugin_looks_from() {
    let dir = tempfile::tempdir().unwrap();
    for (plugin, line) in [
        ("tumult-net", "- reachable [Outside]"),
        ("tumult-kubernetes", "- pod_is_ready [Told]"),
        ("tumult-cloud", "- azure_chaos_status [Nothing]"),
        (
            "tumult-http",
            "- check [Outside, or Told when the path ends in health,",
        ),
    ] {
        let output = discover(dir.path(), &[], &["--plugin", plugin]);
        let listing = stdout(&output);
        assert!(
            section(&listing, "Probes:")
                .iter()
                .any(|l| l.starts_with(line)),
            "{listing}"
        );
    }
}

#[test]
fn discover_of_a_plugin_without_a_probe_does_not_explain_the_layers() {
    let dir = tempfile::tempdir().unwrap();
    let output = discover(dir.path(), &[], &["--plugin", "tumult-windows"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stdout(&output).contains("black box"));
}

#[test]
fn discover_of_one_plugin_shows_the_arguments_each_function_declares() {
    let dir = tempfile::tempdir().unwrap();

    let output = discover(dir.path(), &[], &["--plugin", "tumult-process"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let listing = stdout(&output);
    assert!(
        section(&listing, "Probes:").contains(
            &"- process-exists [Told]: Check if a process is running (takes: name, pattern, pid)"
                .to_string()
        ),
        "{listing}"
    );
}

#[test]
fn discover_shows_the_origin_and_digest_of_each_script_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("catalog").join("tumult-example");
    plugin(&dir.path().join("catalog"), "tumult-example");
    let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let bundled = tumult_plugin::discovery::bundled();
    let process = bundled.find("tumult-process").unwrap();

    let output = discover(dir.path(), &[&folder], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    let listing = stdout(&output);
    assert!(
        listing.contains(&format!(
            "tumult-example (script; admin folder {}, tree {digest})",
            folder.display()
        )),
        "{listing}"
    );
    assert!(
        listing.contains(&format!(
            "tumult-process (script; bundled, tree {})",
            process.digest
        )),
        "{listing}"
    );
}

#[test]
fn a_plugins_folder_in_the_working_folder_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    plugin(&dir.path().join("plugins"), "tumult-example");
    plugin(&dir.path().join("plugins"), "tumult-process");

    let output = discover(dir.path(), &[], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    let listing = stdout(&output);
    assert!(!listing.contains("tumult-example"), "{listing}");
    assert!(
        !listing.contains("tumult-process::break-thing"),
        "{listing}"
    );
    assert!(
        listing.contains("tumult-process (script; bundled"),
        "{listing}"
    );
}

#[test]
fn an_admin_plugin_with_the_name_of_a_bundled_plugin_gives_one_warning_and_is_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-process");

    let output = discover(dir.path(), &[&catalog.join("tumult-process")], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    let warnings: Vec<String> = stderr(&output)
        .lines()
        .filter(|line| line.contains("takes the name of a plugin of Tumult, so it is refused"))
        .map(str::to_string)
        .collect();
    assert_eq!(warnings.len(), 1, "{}", stderr(&output));
    let listing = stdout(&output);
    assert!(
        !listing.contains("tumult-process::break-thing"),
        "{listing}"
    );
    assert!(
        listing.contains("tumult-process (script; bundled"),
        "{listing}"
    );
}

#[test]
fn a_plugin_changed_after_it_was_allowed_is_not_listed_and_says_how_to_allow_it() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");
    let folder = catalog.join("tumult-example");
    tumult_test_utils::allow_plugin_folders(&dir.path().join("home"), &[&folder]);
    std::fs::write(folder.join("extra.sh"), "echo changed\n").unwrap();

    let output = discover(dir.path(), &[], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        !stdout(&output).contains("tumult-example"),
        "{}",
        stdout(&output)
    );
    let error = stderr(&output);
    assert!(error.contains("tumult-example"), "{error}");
    assert!(
        error.contains(&format!("tumult tools allow-plugin {}", folder.display())),
        "{error}"
    );
}

#[test]
fn a_set_plugin_path_gives_one_warning_that_it_is_no_longer_read() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");

    let output = discover_with(
        dir.path(),
        &[],
        &[],
        &[("TUMULT_PLUGIN_PATH", catalog.to_str().unwrap())],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        !stdout(&output).contains("tumult-example"),
        "{}",
        stdout(&output)
    );
    let warnings = stderr(&output)
        .lines()
        .filter(|line| line.contains("TUMULT_PLUGIN_PATH is set but no longer read"))
        .count();
    assert_eq!(warnings, 1, "{}", stderr(&output));
    assert!(stderr(&output).contains("tumult tools allow-plugin"));
}

#[test]
fn a_script_plugin_named_like_a_native_plugin_is_refused_with_one_warning() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-ssh");

    let output = discover(dir.path(), &[&catalog.join("tumult-ssh")], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
    let warnings = stderr(&output)
        .lines()
        .filter(|line| line.contains("takes the name of a plugin of Tumult, so it is refused"))
        .count();
    assert_eq!(warnings, 1, "{}", stderr(&output));
    assert!(
        !stdout(&output).contains("tumult-ssh::break-thing"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn an_unknown_plugin_name_gets_the_list_of_known_names() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example");

    let output = discover(
        dir.path(),
        &[&catalog.join("tumult-example")],
        &["--plugin", "tumult-db"],
    );

    assert!(!output.status.success());
    let error = stderr(&output);
    assert!(error.contains("plugin 'tumult-db' not found"), "{error}");
    for name in [
        "tumult-cloud",
        "tumult-example",
        "tumult-hold",
        "tumult-http",
        "tumult-kubernetes",
        "tumult-process",
    ] {
        assert!(error.contains(name), "{error}");
    }
}
