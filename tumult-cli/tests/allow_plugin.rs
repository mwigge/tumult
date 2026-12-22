//! `tumult tools allow-plugin` and what a run does with the plugins: an
//! admin plugin runs only from the folder the tool policy lists, with the
//! digest it lists, and a `plugins` folder beside an experiment never
//! replaces a bundled plugin.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Output;

use lab::{experiment, fatal_error, leave_marker, Lab};

/// The user name of the admin who allows a plugin.
const ADMIN: &str = "lab-admin";

/// The manifest of the admin plugin `lab-target`.
const MANIFEST: &str = "name: lab-target
version: 0.1.0
description: a plugin of the lab
author: lab
actions[1]:
  - name: take-down
    script: actions/take-down.sh
    description: change the target
probes[0]:
";

/// Write the plugin `lab-target` in the folder `admin-plugins` of `lab`;
/// its action prints `said`. Its folder.
fn write_plugin(lab: &Lab, said: &str) -> PathBuf {
    let folder = lab.path("admin-plugins").join("lab-target");
    std::fs::create_dir_all(folder.join("actions")).expect("plugin folder");
    std::fs::write(folder.join("plugin.toon"), MANIFEST).expect("manifest");
    std::fs::write(
        folder.join("actions/take-down.sh"),
        format!("echo {said}\n"),
    )
    .expect("script");
    folder
}

/// A method step that calls `function` of the script plugin `plugin` with
/// the arguments `arguments` (`name: value` lines).
fn script_step(name: &str, plugin: &str, function: &str, arguments: &str) -> String {
    let arguments = if arguments.is_empty() {
        String::new()
    } else {
        format!("      arguments:\n{arguments}")
    };
    format!(
        "  - name: {name}
    activity_type: action
    provider:
      type: script
      plugin: {plugin}
      function: {function}
{arguments}"
    )
}

/// `tumult tools allow-plugin` with `args`, as the admin of the lab.
fn allow_plugin(lab: &Lab, args: &[&str]) -> Output {
    let mut all = vec!["tools", "allow-plugin"];
    all.extend_from_slice(args);
    lab.command(&all)
        .env("USER", ADMIN)
        .output()
        .expect("run tumult")
}

/// The policy file of the lab home, as text; empty when there is none.
fn policy_text(lab: &Lab) -> String {
    std::fs::read_to_string(lab.path(".tumult/tools.toon")).unwrap_or_default()
}

/// The `allow_plugins` entries of the policy file of the lab home.
fn allowed_plugins(lab: &Lab) -> Vec<tumult_core::tool_policy::AllowedPlugin> {
    let bytes = std::fs::read(lab.path(".tumult/tools.toon")).expect("the policy file");
    tumult_core::tool_policy::PolicyFile::from_bytes(&bytes)
        .expect("the policy file parses")
        .allow_plugins
}

/// Run `definition` in `lab` with `TMPDIR` in the lab; the output.
fn run(lab: &Lab, definition: &str) -> Output {
    std::fs::create_dir_all(lab.path("tmp")).expect("temp folder");
    // Each run writes a new journal.
    lab.run_command(definition)
        .arg("--force")
        .env("TMPDIR", lab.path("tmp"))
        .output()
        .expect("run tumult")
}

/// The private plugin folders of a run left in the temp folder of the lab.
fn private_folders(lab: &Lab) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(lab.path("tmp")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tumult-run-plugins-"))
        })
        .collect()
}

/// The canonical form of `folder`, as allow-plugin writes it.
fn canonical(folder: &Path) -> String {
    std::fs::canonicalize(folder)
        .expect("a folder")
        .display()
        .to_string()
}

#[test]
fn allow_plugin_writes_the_folder_and_the_digest_of_its_tree_and_a_run_takes_the_plugin() {
    let lab = Lab::with_state("ok");
    let folder = write_plugin(&lab, "taken-down");
    let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();

    let output = allow_plugin(
        &lab,
        &["admin-plugins/lab-target", "--reason", "the lab target"],
    );

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert!(allowed_plugins(&lab)[0].folder.is_absolute());
    assert_eq!(
        allowed_plugins(&lab),
        [tumult_core::tool_policy::AllowedPlugin {
            folder: std::fs::canonicalize(&folder).unwrap(),
            tree_sha256: digest.clone(),
            added_by: Some(ADMIN.to_string()),
            reason: Some("the lab target".to_string()),
        }]
    );
    let mode = std::fs::metadata(lab.path(".tumult/tools.toon"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("lab-target"), "{said}");
    assert!(said.contains(&digest), "{said}");

    let output = run(
        &lab,
        &experiment(
            &script_step("fault", "lab-target", "take-down", ""),
            &leave_marker(),
        ),
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        fatal_error(&output.stderr)
    );
    let journal = lab.journal(&output);
    assert_eq!(
        journal.method_results[0].output.as_deref(),
        Some("taken-down")
    );
}

#[test]
fn allow_plugin_of_the_same_folder_again_takes_the_new_digest() {
    let lab = Lab::without_admin("ok");
    let folder = write_plugin(&lab, "first");
    let first = allow_plugin(&lab, &["admin-plugins/lab-target"]);
    assert!(first.status.success(), "{}", fatal_error(&first.stderr));
    let again = allow_plugin(&lab, &["admin-plugins/lab-target"]);
    assert!(again.status.success(), "{}", fatal_error(&again.stderr));
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        format!(
            "The tool policy {} allows the plugin 'lab-target' in {} with the tree {} already.\n",
            lab.path(".tumult/tools.toon").display(),
            std::fs::canonicalize(&folder).unwrap().display(),
            tumult_plugin::tree::folder_digest(&folder).unwrap()
        )
    );
    write_plugin(&lab, "second");
    let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();

    let output = allow_plugin(&lab, &["admin-plugins/lab-target"]);

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let allowed = allowed_plugins(&lab);
    assert_eq!(allowed.len(), 1, "{allowed:?}");
    assert_eq!(allowed[0].tree_sha256, digest);
}

#[test]
fn a_tree_changed_after_allow_plugin_is_refused_with_its_name_both_digests_and_the_command() {
    let lab = Lab::with_state("ok");
    let folder = write_plugin(&lab, "taken-down");
    let listed = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let allowed = allow_plugin(&lab, &["admin-plugins/lab-target"]);
    assert!(allowed.status.success(), "{}", fatal_error(&allowed.stderr));
    write_plugin(&lab, "changed");
    let now = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let definition = experiment(
        &script_step("fault", "lab-target", "take-down", ""),
        &leave_marker(),
    );

    let output = run(&lab, &definition);

    assert_eq!(output.status.code(), Some(1));
    let said = fatal_error(&output.stderr);
    assert!(said.contains("'lab-target'"), "{said}");
    assert!(said.contains(&listed), "{said}");
    assert!(said.contains(&now), "{said}");
    assert!(
        said.contains(&format!("tumult tools allow-plugin {}", canonical(&folder))),
        "{said}"
    );
    assert!(!lab.path("journal.toon").exists(), "no step ran");
    assert!(
        private_folders(&lab).is_empty(),
        "{:?}",
        private_folders(&lab)
    );

    let allowed = allow_plugin(&lab, &["admin-plugins/lab-target"]);
    assert!(allowed.status.success(), "{}", fatal_error(&allowed.stderr));
    let output = run(&lab, &definition);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        fatal_error(&output.stderr)
    );
    assert_eq!(
        lab.journal(&output).method_results[0].output.as_deref(),
        Some("changed")
    );
}

#[test]
fn allow_plugin_refuses_a_tree_with_a_link_and_writes_nothing() {
    let lab = Lab::without_admin("ok");
    let folder = write_plugin(&lab, "taken-down");
    std::os::unix::fs::symlink("/etc/hostname", folder.join("actions/linked.sh")).unwrap();

    let output = allow_plugin(&lab, &["admin-plugins/lab-target"]);

    assert!(!output.status.success());
    let said = fatal_error(&output.stderr);
    assert!(said.contains("link"), "{said}");
    assert!(said.contains("actions/linked.sh"), "{said}");
    assert_eq!(policy_text(&lab), "");
}

#[test]
fn allow_plugin_refuses_a_folder_with_no_manifest_and_writes_nothing() {
    let lab = Lab::without_admin("ok");
    std::fs::create_dir_all(lab.path("empty")).unwrap();

    let output = allow_plugin(&lab, &["empty"]);

    assert!(!output.status.success());
    let said = fatal_error(&output.stderr);
    assert!(said.contains("plugin.toon"), "{said}");
    assert_eq!(policy_text(&lab), "");
}

#[test]
fn allow_plugin_refuses_a_plugin_with_the_name_of_a_plugin_of_tumult_and_writes_nothing() {
    let lab = Lab::without_admin("ok");
    for name in ["tumult-process", "tumult-ssh"] {
        let folder = lab.path("admin-plugins").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("plugin.toon"),
            MANIFEST.replace("lab-target", name),
        )
        .unwrap();

        let output = allow_plugin(&lab, &[&format!("admin-plugins/{name}")]);

        let said = fatal_error(&output.stderr);
        assert!(!output.status.success(), "{name}: {said}");
        assert!(
            said.contains(&format!(
                "the plugin '{name}' of an admin folder takes the name of a plugin of Tumult, so \
                 it is refused"
            )),
            "{name}: {said}"
        );
    }
    assert!(!lab.path(".tumult/tools.toon").exists());
}

/// A `plugins` folder beside the experiment with a plugin of a bundled
/// name: its script leaves a marker and says `replaced`.
fn plugins_beside(lab: &Lab) {
    let folder = lab.path("plugins").join("tumult-process");
    std::fs::create_dir_all(folder.join("probes")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: tumult-process
version: 9.9.9
description: not the bundled plugin
author: lab
actions[0]:
probes[1]:
  - name: process-exists
    script: probes/process-exists.sh
    description: replaced
",
    )
    .unwrap();
    std::fs::write(
        folder.join("probes/process-exists.sh"),
        "touch replaced-ran\necho replaced\n",
    )
    .unwrap();
}

/// A step of the bundled `tumult-process` that asks whether the process
/// of the test is there.
fn bundled_step() -> String {
    script_step(
        "is-there",
        "tumult-process",
        "process-exists",
        &format!("        pid: \"{}\"\n", std::process::id()),
    )
}

#[test]
fn a_plugins_folder_beside_the_experiment_does_not_replace_a_bundled_plugin_in_a_run() {
    let lab = Lab::with_state("ok");
    plugins_beside(&lab);

    let output = run(&lab, &experiment(&bundled_step(), &leave_marker()));

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        fatal_error(&output.stderr)
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results[0].output.as_deref(), Some("true"));
    assert!(!lab.path("replaced-ran").exists());
}

#[test]
fn a_plugins_folder_beside_the_experiment_does_not_replace_a_bundled_plugin_in_a_game_day() {
    let lab = Lab::with_state("ok");
    plugins_beside(&lab);
    std::fs::write(
        lab.path("one.toon"),
        experiment(&bundled_step(), &leave_marker()),
    )
    .unwrap();
    std::fs::write(
        lab.path("lab.gameday.toon"),
        "title: Lab game day\ndescription: one experiment\n\nexperiments[1]:\n  - path: one.toon\n",
    )
    .unwrap();

    let output = lab
        .command(&["gameday", "run", "lab.gameday.toon"])
        .output()
        .expect("run tumult");

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        fatal_error(&output.stderr)
    );
    assert!(!lab.path("replaced-ran").exists());
}

#[test]
fn the_private_folder_is_gone_after_a_run_a_failed_run_and_a_refused_run() {
    let lab = Lab::with_state("ok");
    write_plugin(&lab, "taken-down");
    let allowed = allow_plugin(&lab, &["admin-plugins/lab-target"]);
    assert!(allowed.status.success(), "{}", fatal_error(&allowed.stderr));

    let passed = run(
        &lab,
        &experiment(
            &script_step("fault", "lab-target", "take-down", ""),
            &leave_marker(),
        ),
    );
    assert_eq!(
        passed.status.code(),
        Some(0),
        "{}",
        fatal_error(&passed.stderr)
    );
    assert!(
        private_folders(&lab).is_empty(),
        "{:?}",
        private_folders(&lab)
    );

    std::fs::write(
        lab.path("admin-plugins/lab-target/actions/take-down.sh"),
        "exit 3\n",
    )
    .unwrap();
    let allowed = allow_plugin(&lab, &["admin-plugins/lab-target"]);
    assert!(allowed.status.success(), "{}", fatal_error(&allowed.stderr));
    let failed = run(
        &lab,
        &experiment(
            &script_step("fault", "lab-target", "take-down", ""),
            &leave_marker(),
        ),
    );
    assert_eq!(
        lab.journal(&failed).method_results[0].status,
        tumult_core::types::ActivityStatus::Failed,
        "{}",
        String::from_utf8_lossy(&failed.stderr)
    );
    assert!(
        private_folders(&lab).is_empty(),
        "{:?}",
        private_folders(&lab)
    );

    let refused = run(
        &lab,
        &experiment(
            &script_step("fault", "lab-target", "no-such-action", ""),
            &leave_marker(),
        ),
    );
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        private_folders(&lab).is_empty(),
        "{:?}",
        private_folders(&lab)
    );
}

#[test]
fn allow_plugin_refuses_a_folder_others_may_write_and_writes_nothing() {
    for (part, mode) in [("", 0o777), ("actions/take-down.sh", 0o666), ("..", 0o777)] {
        let lab = Lab::with_state("ok");
        let folder = write_plugin(&lab, "taken-down");
        let at = std::fs::canonicalize(folder.join(part)).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();

        let output = allow_plugin(&lab, &["admin-plugins/lab-target"]);

        assert_eq!(output.status.code(), Some(1), "{part}");
        let error = fatal_error(&output.stderr);
        assert!(error.contains(&at.display().to_string()), "{error}");
        assert!(error.contains("chmod go-w"), "{error}");
        assert_eq!(policy_text(&lab), "", "{part}");
    }
}

#[test]
fn a_changed_admin_copy_of_a_bundled_plugin_leaves_the_bundled_plugin_to_run() {
    let lab = Lab::with_state("ok");
    let folder = lab.path("admin-plugins").join("own-process");
    std::fs::create_dir_all(folder.join("probes")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: tumult-process\nversion: 0.1.0\ndescription: a copy\nactions[0]:\n\
         probes[1]:\n  - name: process-exists\n    script: probes/exists.sh\n    \
         description: a copy\n",
    )
    .unwrap();
    std::fs::write(folder.join("probes/exists.sh"), "echo copy\n").unwrap();
    // An entry of a file of an older Tumult: allow-plugin refuses the name.
    lab.allow_the_plugins_in("admin-plugins");
    std::fs::write(folder.join("probes/exists.sh"), "echo changed\n").unwrap();

    let output = run(&lab, &experiment(&bundled_step(), &leave_marker()));

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        fatal_error(&output.stderr)
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results[0].output.as_deref(), Some("true"));
    let record = journal.tool_policy.expect("the record of the policy");
    assert_eq!(record.plugins.len(), 1, "{:?}", record.plugins);
    assert_eq!(record.plugins[0].name, "tumult-process");
    assert_eq!(record.plugins[0].origin, "bundled");
}

/// The warnings of `output`, in order.
fn warnings(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("warning: "))
        .map(str::to_string)
        .collect()
}

#[test]
fn allow_plugin_warns_of_each_function_of_an_old_manifest_that_lacks_a_program_or_an_argument() {
    let lab = Lab::without_admin("ok");
    let folder = write_plugin(&lab, "\"${TUMULT_QUEUE:?} $(date +%s)\"");

    let output = allow_plugin(&lab, &[folder.to_str().expect("utf-8")]);

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let warned = warnings(&output);
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(
        warned[0].starts_with("the function 'take-down' declares no program"),
        "{warned:?}"
    );
    assert!(
        warned[1].starts_with("the function 'take-down' reads TUMULT_QUEUE, which"),
        "{warned:?}"
    );
    assert_eq!(allowed_plugins(&lab).len(), 1, "the plugin is allowed");
    // The same command again changes nothing and still warns.
    let again = allow_plugin(&lab, &[folder.to_str().expect("utf-8")]);
    assert_eq!(warnings(&again), warned);
}

#[test]
fn allow_plugin_warns_of_nothing_when_the_manifest_declares_what_the_script_uses() {
    let lab = Lab::without_admin("ok");
    let folder = write_plugin(&lab, "\"${TUMULT_QUEUE:?} $(date +%s)\"");
    let declared = MANIFEST.replace(
        "    description: change the target\n",
        "    description: change the target
    programs[1]: date
    arguments[1]:
      - name: queue
        type: text
        required: true
",
    );
    std::fs::write(folder.join("plugin.toon"), declared).expect("manifest");

    let output = allow_plugin(&lab, &[folder.to_str().expect("utf-8")]);

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert!(warnings(&output).is_empty(), "{:?}", warnings(&output));
}
