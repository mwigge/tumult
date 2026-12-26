use super::*;
use tempfile::TempDir;

fn file(path: &str, executable: bool, bytes: &[u8]) -> TreeFile {
    TreeFile {
        path: path.into(),
        executable,
        bytes: bytes.to_vec(),
    }
}

fn digest(files: Vec<TreeFile>) -> String {
    PluginTree::from_files(files, "").digest()
}

#[test]
fn the_digest_changes_with_a_path_an_executable_bit_or_a_byte() {
    let base = digest(vec![file("a.sh", true, b"echo a\n")]);

    assert_eq!(base.len(), 64);
    assert_eq!(base, digest(vec![file("a.sh", true, b"echo a\n")]));
    assert_ne!(base, digest(vec![file("b.sh", true, b"echo a\n")]));
    assert_ne!(base, digest(vec![file("a.sh", false, b"echo a\n")]));
    assert_ne!(base, digest(vec![file("a.sh", true, b"echo b\n")]));
    assert_ne!(
        base,
        digest(vec![file("a.sh", true, b"echo a\n"), file("c", false, b"")])
    );
}

#[test]
fn the_digest_does_not_depend_on_the_order_the_files_come_in() {
    let one = digest(vec![file("a", false, b"1"), file("b/c", true, b"2")]);
    let other = digest(vec![file("b/c", true, b"2"), file("a", false, b"1")]);

    assert_eq!(one, other);
}

#[cfg(unix)]
#[test]
fn a_tree_on_disk_reads_each_file_with_its_path_and_executable_bit() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("actions")).unwrap();
    std::fs::write(dir.path().join("plugin.toon"), "name: x\n").unwrap();
    std::fs::write(dir.path().join("actions/run.sh"), "echo run\n").unwrap();
    std::fs::set_permissions(
        dir.path().join("actions/run.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let tree = PluginTree::read(dir.path()).unwrap();

    assert_eq!(
        tree.files(),
        [
            file("actions/run.sh", true, b"echo run\n"),
            file("plugin.toon", false, b"name: x\n"),
        ]
    );
    assert_eq!(folder_digest(dir.path()).unwrap(), tree.digest());
}

#[cfg(unix)]
#[test]
fn a_link_in_a_tree_refuses_it() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("actions")).unwrap();
    std::fs::write(dir.path().join("plugin.toon"), "name: x\n").unwrap();
    std::os::unix::fs::symlink("/bin/sh", dir.path().join("actions/run.sh")).unwrap();

    let refused = PluginTree::read(dir.path()).unwrap_err();

    assert_eq!(
        refused,
        TreeError::Link {
            tree: dir.path().to_path_buf(),
            at: dir.path().join("actions/run.sh"),
        }
    );
}

#[cfg(unix)]
#[test]
fn a_folder_that_is_a_link_is_refused() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("real")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("linked")).unwrap();

    let refused = PluginTree::read(&dir.path().join("linked")).unwrap_err();

    assert!(matches!(refused, TreeError::Link { .. }), "{refused}");
}

#[cfg(unix)]
#[test]
fn a_fifo_in_a_tree_refuses_it_without_waiting() {
    let dir = TempDir::new().unwrap();
    let fifo = dir.path().join("pipe");
    let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    // SAFETY: mkfifo reads a valid C string and makes a FIFO in a temp dir.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

    let refused = PluginTree::read(dir.path()).unwrap_err();

    assert_eq!(
        refused,
        TreeError::Special {
            tree: dir.path().to_path_buf(),
            at: fifo,
        }
    );
}

/// A FIFO, a device or a socket in a tree is refused from what the folder
/// says it is, before it is opened: opening a device can do something.
/// The kernel notes each open of the FIFO when it happens, so the test
/// reads that note and does not wait on a clock.
#[cfg(target_os = "linux")]
#[test]
fn a_fifo_in_a_tree_is_refused_before_it_is_opened() {
    let dir = TempDir::new().unwrap();
    let fifo = dir.path().join("pipe");
    let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    // SAFETY: mkfifo reads a valid C string and makes a FIFO in a temp dir.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    // SAFETY: inotify_init1 takes flags only and returns a new descriptor.
    let watch = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    assert!(watch >= 0);
    // SAFETY: the descriptor is open and the path is a valid C string.
    assert!(unsafe { libc::inotify_add_watch(watch, name.as_ptr(), libc::IN_OPEN) } >= 0);

    let refused = PluginTree::read(dir.path()).unwrap_err();
    let mut events = [0_u8; 4096];
    // SAFETY: the buffer is valid for its whole length.
    let read = unsafe { libc::read(watch, events.as_mut_ptr().cast(), events.len()) };
    let error = std::io::Error::last_os_error();
    // SAFETY: the descriptor is ours and is closed once.
    unsafe { libc::close(watch) };

    assert!(matches!(refused, TreeError::Special { .. }), "{refused}");
    assert!(
        read < 0 && error.kind() == std::io::ErrorKind::WouldBlock,
        "the read opened the FIFO"
    );
}

#[cfg(unix)]
#[test]
fn a_copy_holds_the_same_bytes_and_no_file_of_it_may_be_written() {
    use std::os::unix::fs::PermissionsExt as _;
    let tree = PluginTree::from_files(
        vec![
            file("lib/validate.sh", true, b"check\n"),
            file("plug/plugin.toon", false, b"name: plug\n"),
            file("plug/actions/run.sh", true, b"echo run\n"),
        ],
        "plug",
    );
    let dir = TempDir::new().unwrap();

    let root = tree.write_into(dir.path()).unwrap();

    assert_eq!(root, dir.path().join("plug"));
    assert_eq!(
        std::fs::read(root.join("actions/run.sh")).unwrap(),
        b"echo run\n"
    );
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&root.join("actions/run.sh")), 0o500);
    assert_eq!(mode(&root.join("plugin.toon")), 0o400);
    assert_eq!(mode(&dir.path().join("lib")), 0o700);
    assert_eq!(mode(&root.join("actions")), 0o700);
    assert_eq!(
        PluginTree::read(dir.path()).unwrap().digest(),
        tree.digest()
    );
}

#[test]
fn a_file_is_found_from_the_folder_of_the_plugin_and_never_above_it() {
    let tree = PluginTree::from_files(
        vec![
            file("lib/validate.sh", true, b"check\n"),
            file("plug/actions/run.sh", true, b"echo run\n"),
        ],
        "plug",
    );

    assert!(tree.file(Path::new("actions/run.sh")).is_some());
    assert!(tree.file(Path::new("./actions/run.sh")).is_some());
    assert!(tree.file(Path::new("../lib/validate.sh")).is_none());
    assert!(tree.file(Path::new("/plug/actions/run.sh")).is_none());
}

#[cfg(unix)]
#[test]
fn a_file_that_became_a_link_after_the_folder_was_read_is_refused() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("real.sh"), "echo real\n").unwrap();
    let swapped = dir.path().join("swapped.sh");
    std::os::unix::fs::symlink(dir.path().join("real.sh"), &swapped).unwrap();

    let refused = super::read_file(dir.path(), &swapped, "swapped.sh".into()).unwrap_err();

    assert_eq!(
        refused,
        TreeError::Link {
            tree: dir.path().to_path_buf(),
            at: swapped,
        }
    );
}

#[test]
fn a_file_that_is_gone_after_the_folder_was_read_is_unreadable_and_not_a_link() {
    let dir = TempDir::new().unwrap();
    let gone = dir.path().join("gone.sh");

    let refused = super::read_file(dir.path(), &gone, "gone.sh".into()).unwrap_err();

    assert!(
        matches!(refused, TreeError::Unreadable { ref at, .. } if *at == gone),
        "{refused}"
    );
}

#[cfg(unix)]
#[test]
fn a_file_that_became_a_fifo_after_the_folder_was_read_is_refused_without_waiting() {
    let dir = TempDir::new().unwrap();
    let fifo = dir.path().join("swapped.sh");
    let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    // SAFETY: mkfifo reads a valid C string and makes a FIFO in a temp dir.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

    // An open that waits for a writer never ends: the test fails after a
    // bounded wait instead.
    let (top, at) = (dir.path().to_path_buf(), fifo.clone());
    let (send, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(super::read_file(&top, &at, "swapped.sh".into())));
    let refused = read
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the read waited on the FIFO")
        .unwrap_err();

    assert_eq!(
        refused,
        TreeError::Special {
            tree: dir.path().to_path_buf(),
            at: fifo,
        }
    );
}

/// A plugin folder `plugin` in a folder `holder` of a new temp folder,
/// with one script; the temp folder and the plugin folder, by its real path:
/// the guard names that one, and the temp folder of macOS is behind a link.
#[cfg(unix)]
fn plugin_on_disk() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let real = std::fs::canonicalize(dir.path()).unwrap();
    let plugin = real.join("holder").join("plugin");
    std::fs::create_dir_all(plugin.join("actions")).unwrap();
    std::fs::write(plugin.join("plugin.toon"), "name: plugin\n").unwrap();
    std::fs::write(plugin.join("actions/run.sh"), "echo run\n").unwrap();
    for folder in [
        dir.path().join("holder"),
        plugin.clone(),
        plugin.join("actions"),
    ] {
        set_mode(&folder, 0o755);
    }
    for file in [plugin.join("plugin.toon"), plugin.join("actions/run.sh")] {
        set_mode(&file, 0o644);
    }
    (dir, plugin)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn my_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and can not fail.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
#[test]
fn a_plugin_folder_only_its_owner_may_write_is_taken() {
    let (_dir, plugin) = plugin_on_disk();

    assert_eq!(super::guard_folder(&plugin), Ok(()));
}

#[cfg(unix)]
#[test]
fn a_plugin_folder_others_may_write_is_refused_with_its_path_and_what_to_change() {
    for (part, mode) in [("", 0o777), ("", 0o775), ("actions", 0o757)] {
        let (_dir, plugin) = plugin_on_disk();
        let at = plugin.join(part);
        set_mode(&at, mode);

        let refused = super::guard_folder(&plugin).unwrap_err();

        assert_eq!(
            refused,
            TreeError::WritableByOthers {
                tree: plugin.clone(),
                at: at.components().collect(),
            },
            "{mode:o} on {part:?}"
        );
        assert!(refused.to_string().contains("chmod go-w"), "{refused}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_others_may_write_refuses_its_plugin_folder() {
    let (_dir, plugin) = plugin_on_disk();
    let script = plugin.join("actions/run.sh");
    set_mode(&script, 0o646);

    assert_eq!(
        super::guard_folder(&plugin),
        Err(TreeError::WritableByOthers {
            tree: plugin.clone(),
            at: script,
        })
    );
}

#[cfg(unix)]
#[test]
fn a_parent_folder_others_may_write_refuses_the_plugin_folder() {
    let (dir, plugin) = plugin_on_disk();
    let real = std::fs::canonicalize(dir.path()).unwrap();
    let holder = real.join("holder");
    set_mode(&holder, 0o777);

    assert_eq!(
        super::guard_folder(&plugin),
        Err(TreeError::WritableByOthers {
            tree: plugin.clone(),
            at: holder.clone(),
        })
    );
    // A sticky folder others may write is taken above the nearest folder,
    // as the temp folder of the system is; not as the nearest folder.
    set_mode(&holder, 0o1777);
    assert!(super::guard_folder(&plugin).is_err());
    set_mode(&holder, 0o755);
    set_mode(dir.path(), 0o1777);
    assert_eq!(super::guard_folder(&plugin), Ok(()));
    // Above the nearest folder, one others may write that is not sticky is
    // refused.
    set_mode(dir.path(), 0o777);
    assert_eq!(
        super::guard_folder(&plugin),
        Err(TreeError::WritableByOthers {
            tree: plugin.clone(),
            at: real,
        })
    );
    set_mode(dir.path(), 0o700);
}

#[cfg(unix)]
#[test]
fn a_plugin_folder_of_another_user_than_root_or_the_user_that_runs_is_refused() {
    let (_dir, plugin) = plugin_on_disk();

    let refused = super::guard_folder_for(&plugin, my_uid() + 1).unwrap_err();

    assert!(
        matches!(refused, TreeError::NotOwned { ref tree, .. } if *tree == plugin),
        "{refused}"
    );
    assert!(refused.to_string().contains("chown"), "{refused}");
}

/// A link on the way to a plugin folder does not hide a folder others may
/// write: the guard walks the real path, the one the read reads.
#[cfg(unix)]
#[test]
fn a_link_above_a_plugin_folder_does_not_hide_a_folder_others_may_write() {
    let (dir, _) = plugin_on_disk();
    let open = dir.path().join("open");
    let plugin = open.join("real").join("plugin");
    std::fs::create_dir_all(plugin.join("actions")).unwrap();
    std::fs::write(plugin.join("plugin.toon"), "name: plugin\n").unwrap();
    for folder in [open.join("real"), plugin.clone(), plugin.join("actions")] {
        set_mode(&folder, 0o755);
    }
    set_mode(&plugin.join("plugin.toon"), 0o644);
    set_mode(&open, 0o777);
    std::fs::create_dir(dir.path().join("safe")).unwrap();
    set_mode(&dir.path().join("safe"), 0o755);
    std::os::unix::fs::symlink(open.join("real"), dir.path().join("safe/link")).unwrap();

    let refused = super::guard_folder(&dir.path().join("safe/link/plugin"));

    let real = |path: &Path| std::fs::canonicalize(path).unwrap();
    assert_eq!(
        refused,
        Err(TreeError::WritableByOthers {
            tree: real(&plugin),
            at: real(&open),
        })
    );
}

#[test]
fn the_files_that_changed_in_a_tree_are_named_each_once() {
    let tree = |files: &[(&str, bool, &str)]| {
        let files = files
            .iter()
            .map(|(path, executable, text)| file(path, *executable, text.as_bytes()));
        PluginTree::from_files(files.collect(), "")
    };
    let was = tree(&[
        ("a.sh", false, "a"),
        ("b.sh", false, "b"),
        ("c.sh", false, "c"),
        ("gone.sh", false, "g"),
    ]);
    let now = tree(&[
        ("a.sh", false, "a"),
        ("b.sh", false, "other"),
        ("c.sh", true, "c"),
        ("new.sh", false, "n"),
    ]);

    assert_eq!(was.changed_in(&now), ["b.sh", "c.sh", "gone.sh", "new.sh"]);
    assert_eq!(was.changed_in(&was), Vec::<String>::new());
}
