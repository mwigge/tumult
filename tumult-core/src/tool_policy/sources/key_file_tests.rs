//! The file that holds the key to another tool.

use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{mode_is_open, read_key_file, SECRET_FILE_CAP};

const KEY: &str = "s3cret-of-the-test";

fn mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A key file of the mode `bits` in `dir`.
fn key_file(dir: &Path, bits: u32) -> PathBuf {
    let path = dir.join("key");
    std::fs::write(&path, KEY).unwrap();
    mode(&path, bits);
    path
}

#[test]
fn a_private_key_file_is_read_also_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let path = key_file(dir.path(), 0o600);
    let link = dir.path().join("link");
    symlink("key", &link).unwrap();

    assert_eq!(read_key_file(&path).as_deref(), Ok(KEY));
    assert_eq!(read_key_file(&link).as_deref(), Ok(KEY));
    mode(&path, 0o400);
    assert_eq!(read_key_file(&path).as_deref(), Ok(KEY));
}

#[test]
fn a_key_file_that_others_may_read_is_refused() {
    for bits in [0o644, 0o640, 0o604, 0o601] {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_key_file(&key_file(dir.path(), bits)).unwrap_err(),
            "others than its owner may read it",
            "{bits:o}"
        );
    }
}

#[test]
fn only_a_secret_of_root_may_be_read_by_its_group() {
    assert!(!mode_is_open(0o100_440, 0));
    assert!(!mode_is_open(0o100_600, 1000));
    assert!(mode_is_open(0o100_440, 1000));
    assert!(mode_is_open(0o100_444, 0));
}

#[test]
fn a_key_file_that_others_may_write_or_swap_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let written = read_key_file(&key_file(dir.path(), 0o620)).unwrap_err();
    let open = dir.path().join("open");
    std::fs::create_dir(&open).unwrap();
    let path = key_file(&open, 0o600);
    mode(&open, 0o777);

    let swapped = read_key_file(&path).unwrap_err();

    assert!(written.contains("may write it"), "{written}");
    assert!(swapped.contains("may be written by others"), "{swapped}");
}

#[test]
fn a_path_that_is_no_key_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let large = key_file(dir.path(), 0o600);
    let size = usize::try_from(SECRET_FILE_CAP).unwrap() + 1;
    std::fs::write(&large, "k".repeat(size)).unwrap();

    let refused = |path: &Path| read_key_file(path).unwrap_err();

    assert_eq!(refused(Path::new("key")), "it is not an absolute path");
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(refused(&folder), "it is not a regular file");
    assert!(refused(&large).contains("larger than"));
    assert!(refused(&dir.path().join("none")).contains("No such file"));
}
