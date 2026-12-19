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
        }],
        probes: vec![],
    };
    fs::create_dir_all(folder.join("actions")).unwrap();
    fs::write(
        folder.join("plugin.toon"),
        toon_format::encode_default(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(folder.join("actions/act.sh"), "echo acted\n").unwrap();
}

/// The folder of the plugins of the workspace.
fn workspace_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins")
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
fn a_bundled_name_wins_over_an_admin_folder_and_says_so() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("own-containers");
    write_plugin(&folder, "tumult-containers");
    let digest = crate::tree::folder_digest(&folder).unwrap();

    let report = with_admin(&[(folder.clone(), digest)]);

    let used = report.find("tumult-containers").unwrap();
    assert_eq!(used.origin, PluginOrigin::Bundled);
    assert_eq!(
        report.warnings,
        [format!(
            "plugin 'tumult-containers' of the admin folder {} is not used: the bundled plugin \
             of that name runs",
            folder.display()
        )]
    );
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
