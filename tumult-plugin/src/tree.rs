//! A plugin tree: the files of one script plugin, read once.
//!
//! A tree is read into memory in one pass. Its digest is taken from those
//! bytes, and a run writes those same bytes to a private folder and runs
//! from there. A symbolic link, a device, a FIFO or a socket in the tree
//! refuses the whole tree.

mod digest;
mod guard;

use std::path::{Path, PathBuf};

pub use digest::tree_digest;
pub use guard::guard_folder;
#[cfg(all(test, unix))]
pub(crate) use guard::guard_folder_for;
#[cfg(test)]
pub(crate) use guard::reads_of;

/// One file of a plugin tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeFile {
    /// The path from the top of the tree, with `/` between folders.
    pub path: String,
    /// Whether the file may be run.
    pub executable: bool,
    /// The bytes of the file.
    pub bytes: Vec<u8>,
}

/// Why a plugin tree was not read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TreeError {
    /// The tree holds a symbolic link.
    #[error(
        "the plugin tree {} holds a symbolic link at {}; a plugin tree holds files and \
         folders only",
        .tree.display(),
        .at.display()
    )]
    Link { tree: PathBuf, at: PathBuf },
    /// The tree holds a device, a FIFO or a socket.
    #[error(
        "the plugin tree {} holds a device, a FIFO or a socket at {}; a plugin tree holds \
         files and folders only",
        .tree.display(),
        .at.display()
    )]
    Special { tree: PathBuf, at: PathBuf },
    /// A path in the tree is not UTF-8.
    #[error("the plugin tree {} holds a path that is not UTF-8: {}", .tree.display(), .at.display())]
    NotUtf8 { tree: PathBuf, at: PathBuf },
    /// A part of the tree can not be read.
    #[error("the plugin tree {} can not be read at {}: {reason}", .tree.display(), .at.display())]
    Unreadable {
        tree: PathBuf,
        at: PathBuf,
        reason: String,
    },
    /// The group or others may write a part of the tree or a folder above
    /// it.
    #[error(
        "the plugin tree {} may be changed by other users: the group or others may write {}; \
         take that right away (chmod go-w {})",
        .tree.display(),
        .at.display(),
        .at.display()
    )]
    WritableByOthers { tree: PathBuf, at: PathBuf },
    /// A part of the tree or a folder above it belongs to another user than
    /// root or the user that runs Tumult.
    #[error(
        "the plugin tree {} may be changed by another user: {} belongs to another user than \
         root or the user that runs Tumult; give it to one of them (chown)",
        .tree.display(),
        .at.display()
    )]
    NotOwned { tree: PathBuf, at: PathBuf },
}

/// The files of one script plugin, sorted by path, and the folder of the
/// tree that holds its `plugin.toon`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginTree {
    files: Vec<TreeFile>,
    /// The folder of the plugin in the tree: empty for a tree that is the
    /// folder of the plugin, the name of the folder for a bundled plugin
    /// whose tree also holds the shared `lib` folder.
    base: String,
}

impl PluginTree {
    /// The tree of `files`, with the plugin in the folder `base`.
    #[must_use]
    pub fn from_files(mut files: Vec<TreeFile>, base: &str) -> Self {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Self {
            files,
            base: base.to_string(),
        }
    }

    /// Read the tree of the folder `folder` once: every file below it.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError`] when the folder is a link, holds a link, a
    /// device, a FIFO or a socket, or a part of it can not be read.
    pub fn read(folder: &Path) -> Result<Self, TreeError> {
        #[cfg(test)]
        guard::count_read(folder);
        let mut files = Vec::new();
        let top = std::fs::symlink_metadata(folder).map_err(|error| TreeError::Unreadable {
            tree: folder.to_path_buf(),
            at: folder.to_path_buf(),
            reason: error.to_string(),
        })?;
        if top.file_type().is_symlink() {
            return Err(TreeError::Link {
                tree: folder.to_path_buf(),
                at: folder.to_path_buf(),
            });
        }
        read_folder(folder, folder, "", &mut files)?;
        Ok(Self::from_files(files, ""))
    }

    /// The path of each file that `other` has in another form, has not, or
    /// has beside the files of this tree, sorted.
    #[must_use]
    pub fn changed_in(&self, other: &Self) -> Vec<String> {
        let changed = |from: &Self, to: &Self| {
            let files = from.files.iter().filter(|file| !to.files.contains(file));
            files.map(|file| file.path.clone()).collect::<Vec<_>>()
        };
        let mut paths = changed(self, other);
        paths.extend(changed(other, self));
        paths.sort();
        paths.dedup();
        paths
    }

    /// The SHA-256 of the tree, as [`tree_digest`] takes it.
    #[must_use]
    pub fn digest(&self) -> String {
        tree_digest(
            self.files
                .iter()
                .map(|file| (file.path.as_str(), file.executable, file.bytes.as_slice())),
        )
    }

    /// Every file of the tree, sorted by path.
    #[must_use]
    pub fn files(&self) -> &[TreeFile] {
        &self.files
    }

    /// The file at `path` from the folder of the plugin, such as
    /// `actions/stop.sh`, or `None` when the tree has none there. A path
    /// that climbs out of the folder of the plugin names no file.
    #[must_use]
    pub fn file(&self, path: &Path) -> Option<&TreeFile> {
        let wanted = self.path_in_tree(path)?;
        self.files.iter().find(|file| file.path == wanted)
    }

    /// The path in the tree of `path` from the folder of the plugin.
    fn path_in_tree(&self, path: &Path) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        for part in path.components() {
            match part {
                std::path::Component::Normal(name) => parts.push(name.to_str()?),
                std::path::Component::CurDir => {}
                _ => return None,
            }
        }
        if parts.is_empty() {
            return None;
        }
        let relative = parts.join("/");
        if self.base.is_empty() {
            return Some(relative);
        }
        Some(format!("{}/{relative}", self.base))
    }

    /// Write the tree into the empty folder `into`, which only its owner
    /// may use, and return the folder of the plugin in it. Each folder is
    /// made for the owner only, and no file may be written after.
    ///
    /// # Errors
    ///
    /// Returns the error of the file system.
    pub fn write_into(&self, into: &Path) -> std::io::Result<PathBuf> {
        for file in &self.files {
            let path = into.join(&file.path);
            if let Some(parent) = path.parent() {
                make_private_folders(into, parent)?;
            }
            write_read_only(&path, &file.bytes, file.executable)?;
        }
        Ok(if self.base.is_empty() {
            into.to_path_buf()
        } else {
            into.join(&self.base)
        })
    }
}

/// The digest of the plugin tree of the folder `folder`.
///
/// # Errors
///
/// As [`PluginTree::read`].
pub fn folder_digest(folder: &Path) -> Result<String, TreeError> {
    PluginTree::read(folder).map(|tree| tree.digest())
}

/// Add each file below `folder` to `files`, with its path from `top`
/// behind `prefix`.
fn read_folder(
    top: &Path,
    folder: &Path,
    prefix: &str,
    files: &mut Vec<TreeFile>,
) -> Result<(), TreeError> {
    let unreadable = |at: &Path, error: &std::io::Error| TreeError::Unreadable {
        tree: top.to_path_buf(),
        at: at.to_path_buf(),
        reason: error.to_string(),
    };
    let entries = std::fs::read_dir(folder).map_err(|error| unreadable(folder, &error))?;
    for entry in entries {
        let entry = entry.map_err(|error| unreadable(folder, &error))?;
        let at = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            return Err(TreeError::NotUtf8 {
                tree: top.to_path_buf(),
                at,
            });
        };
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type().map_err(|error| unreadable(&at, &error))?;
        if kind.is_symlink() {
            return Err(TreeError::Link {
                tree: top.to_path_buf(),
                at,
            });
        }
        if kind.is_dir() {
            read_folder(top, &at, &path, files)?;
            continue;
        }
        if !kind.is_file() {
            return Err(TreeError::Special {
                tree: top.to_path_buf(),
                at,
            });
        }
        files.push(read_file(top, &at, path)?);
    }
    Ok(())
}

/// Read the regular file at `at` once. The open follows no link and does
/// not wait on a FIFO, so a file swapped after the folder was read is
/// refused, not followed.
fn read_file(top: &Path, at: &Path, path: String) -> Result<TreeFile, TreeError> {
    use std::io::Read as _;
    let unreadable = |error: &std::io::Error| TreeError::Unreadable {
        tree: top.to_path_buf(),
        at: at.to_path_buf(),
        reason: error.to_string(),
    };
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY,
    );
    let mut file = match options.open(at) {
        Ok(file) => file,
        Err(error) if is_a_link(&error) => {
            return Err(TreeError::Link {
                tree: top.to_path_buf(),
                at: at.to_path_buf(),
            })
        }
        Err(error) => return Err(unreadable(&error)),
    };
    let metadata = file.metadata().map_err(|error| unreadable(&error))?;
    if !metadata.is_file() {
        return Err(TreeError::Special {
            tree: top.to_path_buf(),
            at: at.to_path_buf(),
        });
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| unreadable(&error))?;
    Ok(TreeFile {
        path,
        executable: is_executable(&metadata),
        bytes,
    })
}

/// Whether an open failed because the path is a link.
fn is_a_link(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(libc::ELOOP)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

/// Whether anyone may run the file. Windows has no such bit.
fn is_executable(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

/// Make each folder from `top` down to `folder` that is not there, for
/// its owner only.
fn make_private_folders(top: &Path, folder: &Path) -> std::io::Result<()> {
    if folder.strip_prefix(top).is_err() {
        return Err(std::io::Error::other("a file of the tree is outside it"));
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Write `bytes` to the new file `path`, then take away the right to
/// write it.
fn write_read_only(path: &Path, bytes: &[u8], executable: bool) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    make_read_only(path, executable)
}

/// Let the owner read the file `path`, and run it when `executable`, and
/// let no one else use it. Windows has no modes: the file is read-only.
fn make_read_only(path: &Path, executable: bool) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if executable { 0o500 } else { 0o400 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = executable;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(path, permissions)
    }
}

#[cfg(test)]
mod tests;
