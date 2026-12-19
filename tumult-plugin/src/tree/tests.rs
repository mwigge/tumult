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
