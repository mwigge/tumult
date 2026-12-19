//! Who may change a plugin folder on disk.
//!
//! An admin pins a plugin folder by the digest of its tree. That is worth
//! something only when no other user can change the folder: before the
//! admin pins it, or between two runs. So the folder, every folder and
//! file in it, and every folder above it up to the root belong to root or
//! to the user that runs Tumult, and neither the group nor others may
//! write them. A folder above the nearest one may be sticky, as the temp
//! folder of the system is. The rule is the one of the folders on the way
//! to the tool policy file.

use std::path::Path;

use super::TreeError;

/// Refuse the plugin folder `folder` when another user than root or the
/// user that runs could change it.
///
/// # Errors
///
/// Returns [`TreeError::WritableByOthers`] or [`TreeError::NotOwned`],
/// naming the path, or [`TreeError::Unreadable`] when a part can not be
/// read.
pub fn guard_folder(folder: &Path) -> Result<(), TreeError> {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and can not fail.
        guard_folder_for(folder, unsafe { libc::geteuid() })
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(())
    }
}

/// [`guard_folder`] for the user `user`.
#[cfg(unix)]
pub(crate) fn guard_folder_for(folder: &Path, user: u32) -> Result<(), TreeError> {
    // The real path: a link on the way could hide a folder others may
    // write, and the read of the tree reads the real path too.
    let folder =
        std::fs::canonicalize(folder).map_err(|error| unreadable(folder, folder, &error))?;
    guard_inside(&folder, &folder, user)?;
    let mut nearest = true;
    for above in folder.ancestors().skip(1) {
        let metadata =
            std::fs::metadata(above).map_err(|error| unreadable(&folder, above, &error))?;
        judge(&folder, above, &metadata, user, !nearest)?;
        nearest = false;
    }
    Ok(())
}

/// Judge `at` in the tree `tree` and everything below it. A link is left
/// for the read of the tree, which refuses it.
#[cfg(unix)]
fn guard_inside(tree: &Path, at: &Path, user: u32) -> Result<(), TreeError> {
    let metadata = std::fs::symlink_metadata(at).map_err(|error| unreadable(tree, at, &error))?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    judge(tree, at, &metadata, user, false)?;
    if !metadata.is_dir() {
        return Ok(());
    }
    let entries = std::fs::read_dir(at).map_err(|error| unreadable(tree, at, &error))?;
    for entry in entries {
        let entry = entry.map_err(|error| unreadable(tree, at, &error))?;
        guard_inside(tree, &entry.path(), user)?;
    }
    Ok(())
}

/// Refuse `at` when it belongs to another user than root or `user`, or the
/// group or others may write it. A sticky folder others may write is
/// taken when `sticky_taken`.
#[cfg(unix)]
fn judge(
    tree: &Path,
    at: &Path,
    metadata: &std::fs::Metadata,
    user: u32,
    sticky_taken: bool,
) -> Result<(), TreeError> {
    use std::os::unix::fs::MetadataExt as _;
    let owner = metadata.uid();
    if owner != 0 && owner != user {
        return Err(TreeError::NotOwned {
            tree: tree.to_path_buf(),
            at: at.to_path_buf(),
        });
    }
    let mode = metadata.mode();
    let sticky = mode & 0o1000 != 0;
    if mode & 0o022 != 0 && !(sticky && sticky_taken) {
        return Err(TreeError::WritableByOthers {
            tree: tree.to_path_buf(),
            at: at.to_path_buf(),
        });
    }
    Ok(())
}

#[cfg(unix)]
fn unreadable(tree: &Path, at: &Path, error: &std::io::Error) -> TreeError {
    TreeError::Unreadable {
        tree: tree.to_path_buf(),
        at: at.to_path_buf(),
        reason: error.to_string(),
    }
}

/// The folders each read of a tree read, for the tests that count reads.
#[cfg(test)]
static READS: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Count a read of the tree of `folder`.
#[cfg(test)]
pub(crate) fn count_read(folder: &Path) {
    READS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(folder.to_path_buf());
}

/// How many times the tree of `folder` was read.
#[cfg(test)]
pub(crate) fn reads_of(folder: &Path) -> usize {
    READS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|read| *read == folder)
        .count()
}
