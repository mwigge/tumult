use super::*;
use crate::manifest::{ScriptAction, ScriptPluginManifest};
use std::fs;
use tempfile::TempDir;

/// Write a plugin named `name` with one action into the folder `folder`.
fn write_plugin(folder: &Path, name: &str) {
    let manifest = ScriptPluginManifest {
        name: name.into(),
        version: "0.1.0".into(),
        description: format!("{name} plugin"),
        actions: vec![ScriptAction {
            name: "act".into(),
            script: PathBuf::from("actions/act.sh"),
            description: "Test action".into(),
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: crate::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
        probes: vec![],
    };
    fs::create_dir_all(folder.join("actions")).unwrap();
    fs::write(
        folder.join("plugin.toon"),
        tumult_core::toon::write(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(folder.join("actions/act.sh"), "echo acted\n").unwrap();
}

/// The folder of the plugins of the workspace.
fn workspace_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins")
}

/// The environment lock, while the texts of this process name the folder
/// of an admin plugin on the host or not, as `shown` says.
struct HostPaths(#[allow(dead_code)] tumult_test_utils::EnvGuard);

fn host_paths(shown: bool) -> HostPaths {
    let env = tumult_test_utils::EnvGuard::lock();
    set_host_paths_shown(shown);
    HostPaths(env)
}

impl Drop for HostPaths {
    fn drop(&mut self) {
        set_host_paths_shown(false);
    }
}

#[test]
fn the_bundled_plugins_are_every_plugin_folder_of_the_workspace() {
    let found = bundled();

    let mut names: Vec<&str> = found
        .plugins
        .iter()
        .map(|p| p.manifest.name.as_str())
        .collect();
    names.sort_unstable();
    let mut folders: Vec<String> = fs::read_dir(workspace_plugins())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("plugin.toon").is_file())
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    folders.sort_unstable();
    assert_eq!(names, folders);
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    assert!(found
        .plugins
        .iter()
        .all(|plugin| plugin.origin == PluginOrigin::Bundled));
}

/// The digest the build took of a bundled tree is the digest of the same
/// files on disk: the plugin folder and the shared `lib` folder.
#[test]
fn a_bundled_digest_is_the_digest_of_its_files_on_disk() {
    let on_disk = crate::tree::PluginTree::read(&workspace_plugins()).unwrap();
    for plugin in bundled().plugins {
        let folder = plugin.tree.files()[0].path.clone();
        let own: Vec<crate::tree::TreeFile> = on_disk
            .files()
            .iter()
            .filter(|file| {
                file.path.starts_with("lib/")
                    || plugin
                        .tree
                        .files()
                        .iter()
                        .any(|bundled| bundled.path == file.path)
            })
            .cloned()
            .collect();
        let expected = crate::tree::PluginTree::from_files(own, "").digest();
        assert_eq!(
            plugin.digest, expected,
            "{} ({folder})",
            plugin.manifest.name
        );
        assert_eq!(plugin.tree.digest(), plugin.digest);
        assert!(plugin.tree.file(Path::new("plugin.toon")).is_some());
    }
}

#[test]
fn a_bundled_tree_holds_the_shared_folder_its_scripts_load() {
    let found = bundled();
    let containers = found.find("tumult-containers").expect("a bundled plugin");

    assert!(containers
        .tree
        .files()
        .iter()
        .any(|file| file.path == "lib/validate.sh"));
    assert!(containers
        .tree
        .files()
        .iter()
        .all(|file| file.path.starts_with("lib/") || file.path.starts_with("tumult-containers/")));
}

#[test]
fn an_admin_folder_with_its_listed_digest_loads_from_the_bytes_read() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");
    let digest = crate::tree::folder_digest(&folder).unwrap();

    let plugin = admin_plugin(&folder, &digest).unwrap();

    assert_eq!(plugin.manifest.name, "acme-queue");
    assert_eq!(
        plugin.origin,
        PluginOrigin::Admin {
            folder: folder.clone()
        }
    );
    assert_eq!(plugin.digest, digest);
    assert_eq!(
        plugin.tree.file(Path::new("actions/act.sh")).unwrap().bytes,
        b"echo acted\n"
    );
}

#[test]
fn a_tree_changed_after_it_was_listed_is_refused_with_both_digests_and_the_command() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    fs::write(folder.join("actions/act.sh"), "echo changed\n").unwrap();
    let now = crate::tree::folder_digest(&folder).unwrap();
    let _shown = host_paths(true);

    let refused = admin_plugin(&folder, &listed).unwrap_err();

    assert_eq!(refused.name.as_deref(), Some("acme-queue"));
    assert_eq!(
        refused.reason,
        format!(
            "the plugin 'acme-queue' in the admin folder {0} changed: the tool policy lists the \
             tree {listed}, the folder now has {now}. An admin allows the new tree with: \
             tumult tools allow-plugin {0}",
            folder.display()
        )
    );
}

#[cfg(unix)]
#[test]
fn an_admin_folder_with_a_link_in_its_tree_is_refused() {
    let _shown = host_paths(true);
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", folder.join("actions/linked.sh")).unwrap();

    let refused = admin_plugin(&folder, &listed).unwrap_err();

    assert!(
        refused.reason.contains("holds a symbolic link"),
        "{}",
        refused.reason
    );
}

#[test]
fn an_admin_plugin_with_the_name_of_a_bundled_plugin_is_refused_and_others_run() {
    let dir = TempDir::new().unwrap();
    let native = crate::native::NATIVE_PLUGIN_NAMES;
    let script: Vec<String> = bundled()
        .plugins
        .iter()
        .map(|plugin| plugin.manifest.name.clone())
        .collect();
    let names: Vec<String> = native
        .iter()
        .map(ToString::to_string)
        .chain(script)
        .collect();
    let own = dir.path().join("acme-queue");
    write_plugin(&own, "acme-queue");
    let mut admin = vec![(own.clone(), crate::tree::folder_digest(&own).unwrap())];
    for name in &names {
        let folder = dir.path().join(format!("own-{name}"));
        write_plugin(&folder, name);
        admin.push((folder.clone(), crate::tree::folder_digest(&folder).unwrap()));
    }
    let _shown = host_paths(true);

    let report = with_admin(&admin);

    assert_eq!(
        report.find("acme-queue").map(|found| &found.origin),
        Some(&PluginOrigin::Admin { folder: own })
    );
    assert_eq!(report.refused.len(), names.len(), "{:?}", report.refused);
    for (name, (folder, digest)) in names.iter().zip(&admin[1..]) {
        let refused = admin_plugin(folder, digest).unwrap_err();
        assert_eq!(refused.name.as_deref(), Some(name.as_str()));
        assert_eq!(
            refused.reason,
            format!(
                "the plugin '{name}' of an admin folder takes the name of a plugin of Tumult, so \
                 it is refused. Give it a name of its own in its plugin.toon"
            )
        );
        if let Some(found) = report.find(name) {
            assert_eq!(found.origin, PluginOrigin::Bundled, "{name}");
        }
    }
}

#[test]
fn a_refused_admin_folder_is_kept_with_its_reason() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");

    let report = with_admin(&[(folder, "0".repeat(64))]);

    assert!(report.find("acme-queue").is_none());
    let refused = report.refusal_of("acme-queue").expect("the refusal");
    assert!(refused.reason.contains("changed"), "{}", refused.reason);
}

#[test]
fn the_listing_holds_the_admin_folders_the_process_set() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-listed");
    let digest = crate::tree::folder_digest(&folder).unwrap();
    let _env = tumult_test_utils::EnvGuard::lock();

    set_listed_admin_folders(vec![(folder, digest)]);
    let with = listed();
    set_listed_admin_folders(Vec::new());
    let without = listed();

    assert!(with.find("acme-listed").is_some());
    assert!(without.find("acme-listed").is_none());
    assert_eq!(without.plugins.len(), bundled().plugins.len());
}

/// A folder `./plugins` of the working folder, a home folder and the old
/// variable are not read: only the bundled plugins are there.
#[test]
fn no_folder_of_the_working_folder_the_home_folder_or_the_variable_is_read() {
    let dir = TempDir::new().unwrap();
    write_plugin(&dir.path().join("plugins").join("own"), "own-from-cwd");
    write_plugin(
        &dir.path().join(".tumult").join("plugins").join("own"),
        "own-from-home",
    );
    write_plugin(&dir.path().join("extra").join("own"), "own-from-variable");
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path())
        .set(PLUGIN_PATH_VARIABLE, dir.path().join("extra"));

    let report = listed();

    assert!(report
        .plugins
        .iter()
        .all(|plugin| plugin.origin == PluginOrigin::Bundled));
    assert_eq!(
        plugin_path_warning().as_deref(),
        Some(
            "TUMULT_PLUGIN_PATH is set but no longer read; an admin allows a plugin folder \
             with: tumult tools allow-plugin <folder>"
        )
    );
}

#[test]
fn text_of_gives_a_file_of_the_tree_as_it_was_read() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("mine");
    write_plugin(&folder, "mine");
    fs::write(folder.join("actions/binary.bin"), [0xff, 0xfe]).unwrap();
    let plugin = admin_plugin(&folder, &crate::tree::folder_digest(&folder).unwrap()).unwrap();
    fs::write(folder.join("actions/act.sh"), "echo changed\n").unwrap();

    assert_eq!(
        plugin.text_of(Path::new("actions/act.sh")),
        Some("echo acted\n")
    );
    assert_eq!(plugin.text_of(Path::new("actions/none.sh")), None);
    assert_eq!(plugin.text_of(Path::new("actions/binary.bin")), None);
}

#[test]
fn for_a_caller_of_a_service_a_changed_tree_is_named_without_its_folder() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    fs::write(folder.join("actions/act.sh"), "echo changed\n").unwrap();
    let now = crate::tree::folder_digest(&folder).unwrap();
    let _hidden = host_paths(false);

    let refused = admin_plugin(&folder, &listed).unwrap_err();

    assert_eq!(
        refused.reason,
        format!(
            "the plugin 'acme-queue' of an admin folder changed: the tool policy lists the tree \
             {listed}, the folder now has {now}. An admin allows the new tree with: tumult \
             tools allow-plugin <folder>"
        )
    );
    assert_eq!(
        PluginOrigin::Admin { folder }.to_string(),
        "admin folder",
        "the origin names no folder"
    );
}

#[cfg(unix)]
#[test]
fn for_a_caller_of_a_service_a_tree_that_can_not_be_read_is_named_by_its_listed_digest() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", folder.join("actions/linked.sh")).unwrap();
    let _hidden = host_paths(false);

    let refused = admin_plugin(&folder, &listed).unwrap_err();

    assert_eq!(
        refused.reason,
        format!(
            "the plugin of an admin folder with the tree {} may not be used; the log of the \
             service says why",
            &listed[..12]
        )
    );
    assert!(!refused.reason.contains(&dir.path().display().to_string()));
}

#[cfg(unix)]
#[test]
fn an_admin_folder_others_may_write_is_refused_before_its_tree_is_read() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new().unwrap();
    // The refusal names the real path, and the temp folder of macOS is behind
    // a link.
    let folder = fs::canonicalize(dir.path()).unwrap().join("acme");
    write_plugin(&folder, "acme-queue");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
    let _shown = host_paths(true);

    let refused = admin_plugin(&folder, &listed).unwrap_err();

    assert_eq!(
        refused.reason,
        crate::tree::TreeError::WritableByOthers {
            tree: folder.clone(),
            at: folder,
        }
        .to_string()
    );
}

#[test]
fn a_refused_admin_copy_of_a_bundled_name_leaves_the_bundled_plugin_to_run() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("own-process");
    write_plugin(&folder, "tumult-process");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    fs::write(folder.join("actions/act.sh"), "echo changed\n").unwrap();

    let report = with_admin(&[(folder, listed)]);

    let found = report.find("tumult-process").expect("the bundled plugin");
    assert_eq!(found.origin, PluginOrigin::Bundled);
    assert!(report.refusal_of("tumult-process").is_none());
    assert_eq!(
        report.refused.len(),
        1,
        "the refusal is kept for the listings"
    );
}

#[test]
fn of_two_admin_folders_with_one_name_the_first_of_the_policy_runs_and_a_warning_names_the_other() {
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    write_plugin(&first, "acme-queue");
    write_plugin(&second, "acme-queue");
    fs::write(second.join("actions/act.sh"), "echo second\n").unwrap();
    let digests = [&first, &second].map(|folder| crate::tree::folder_digest(folder).unwrap());
    let _shown = host_paths(true);

    let report = with_admin(&[
        (first.clone(), digests[0].clone()),
        (second.clone(), digests[1].clone()),
    ]);

    let found = report.find("acme-queue").unwrap();
    assert_eq!(
        found.origin,
        PluginOrigin::Admin {
            folder: first.clone()
        }
    );
    assert_eq!(
        report.warnings,
        [format!(
            "plugin 'acme-queue' of the admin folder {} is not used: the admin folder {} \
             plugin of that name runs",
            second.display(),
            first.display()
        )]
    );
}

#[test]
fn the_listings_read_each_admin_tree_once_for_its_listed_digest() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-counted");
    let digest = crate::tree::folder_digest(&folder).unwrap();
    let _env = tumult_test_utils::EnvGuard::lock();
    set_listed_admin_folders(vec![(folder.clone(), digest)]);
    let real = fs::canonicalize(&folder).unwrap();
    let before = crate::tree::reads_of(&real);

    let first = listed();
    let second = listed();
    set_listed_admin_folders(Vec::new());

    assert!(first.find("acme-counted").is_some());
    assert!(second.find("acme-counted").is_some());
    assert_eq!(crate::tree::reads_of(&real) - before, 1);
}

#[test]
fn a_bundled_tree_that_does_not_match_the_digest_of_its_build_is_not_used() {
    let mut trees = crate::bundled::trees();
    let (folder, tree, _) = trees.remove(0);
    let changed = crate::tree::PluginTree::from_files(
        tree.files()
            .iter()
            .cloned()
            .map(|mut file| {
                file.bytes.push(b'\n');
                file
            })
            .collect(),
        folder,
    );
    let built = tree.digest();

    let report = super::read_bundled_from(vec![(folder, changed, built.as_str())]);

    assert!(report.plugins.is_empty());
    assert_eq!(
        report.warnings,
        [format!(
            "the bundled plugin {folder} does not match the digest of its build; it is not used"
        )]
    );
}

#[test]
fn for_a_caller_of_a_service_the_folder_of_a_refused_plugin_goes_to_the_log_of_the_service_only() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-queue");
    let listed = crate::tree::folder_digest(&folder).unwrap();
    write_plugin(&folder, "acme-queue-2");
    let _hidden = host_paths(false);
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumult"),
    );

    let refused = admin_plugin(&folder, &listed).unwrap_err();

    let shown = folder.display().to_string();
    assert!(!refused.reason.contains(&shown), "{}", refused.reason);
    let local = capture.local();
    let naming: Vec<_> = local
        .events
        .iter()
        .filter(|event| event.to_string().contains(&shown))
        .collect();
    assert!(
        !naming.is_empty(),
        "the log of the service names the folder"
    );
    for event in naming {
        assert_eq!(
            event["target"],
            tumult_otel::logging::SERVICE_ONLY,
            "{event}"
        );
    }
    for exported in capture.exported() {
        assert!(!exported.body.unwrap_or_default().contains(&shown));
    }
}

/// A refusal is not kept: a folder fixed after a listing refused it is
/// listed on the next call.
#[cfg(unix)]
#[test]
fn a_listing_takes_a_folder_fixed_after_it_was_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    write_plugin(&folder, "acme-fixed");
    let digest = crate::tree::folder_digest(&folder).unwrap();
    let script = folder.join("actions/act.sh");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o666)).unwrap();
    let _env = tumult_test_utils::EnvGuard::lock();
    set_listed_admin_folders(vec![(folder.clone(), digest)]);

    let refused = listed();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();
    let fixed = listed();
    set_listed_admin_folders(Vec::new());

    assert!(refused.find("acme-fixed").is_none());
    assert!(fixed.find("acme-fixed").is_some(), "{:?}", fixed.warnings);
}

/// The listings keep one read for each folder: a new digest of the folder
/// takes the place of the old one.
#[test]
fn the_listings_keep_one_read_for_each_folder() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("acme");
    let _env = tumult_test_utils::EnvGuard::lock();
    for word in ["one", "two", "three"] {
        write_plugin(&folder, "acme-bounded");
        fs::write(folder.join("actions/act.sh"), format!("echo {word}\n")).unwrap();
        let digest = crate::tree::folder_digest(&folder).unwrap();
        set_listed_admin_folders(vec![(folder.clone(), digest)]);
        assert!(listed().find("acme-bounded").is_some());
    }
    set_listed_admin_folders(Vec::new());

    assert_eq!(super::listed_reads_of(&folder), 1);
}

/// `entry_names` and a target with `absent: all` are for the bundled
/// functions only: an admin plugin that uses one is refused, and the
/// reason says what to do instead.
#[test]
fn an_admin_plugin_with_a_form_for_bundled_functions_only_is_refused() {
    let dir = TempDir::new().unwrap();
    let forms = [
        (
            "    on_a_service: listed\n    entry_names: database\n    arguments[1]:\n      \
             - name: database\n        type: text\n",
            "entry_names",
        ),
        (
            "    arguments[1]:\n      - name: host\n        type: text\n        target: host\n        \
             absent: all\n",
            "absent: all",
        ),
    ];
    for (at, (form, named)) in forms.iter().enumerate() {
        let folder = dir.path().join(format!("acme-{at}"));
        fs::create_dir_all(folder.join("actions")).unwrap();
        fs::write(
            folder.join("plugin.toon"),
            format!(
                "name: acme-{at}\nversion: 0.1.0\ndescription: d\nprobes[0]:\nactions[1]:\n  \
                 - name: act\n    script: actions/act.sh\n    description: d\n{form}"
            ),
        )
        .unwrap();
        fs::write(folder.join("actions/act.sh"), "echo acted\n").unwrap();
        let digest = crate::tree::folder_digest(&folder).unwrap();

        let refused = admin_plugin(&folder, &digest).unwrap_err();

        assert_eq!(refused.name.as_deref(), Some(format!("acme-{at}").as_str()));
        assert!(
            refused.reason.contains(&format!(
                "the function act of the plugin 'acme-{at}' uses {named}"
            )),
            "{}",
            refused.reason
        );
        assert!(
            refused.reason.contains("for the bundled functions only"),
            "{}",
            refused.reason
        );
        assert!(
            refused.reason.contains("on_a_service: listed"),
            "{}",
            refused.reason
        );
    }
}
