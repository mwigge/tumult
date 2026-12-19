//! The script plugins that ship in the binary.
//!
//! The build script embeds every file of the `plugins` folder of the
//! workspace, and the digest of each plugin tree. A bundled plugin is read
//! from here only, never from a folder on disk.

use crate::tree::{PluginTree, TreeFile};

/// One embedded file, its path from the top of the plugins folder.
pub(crate) struct BundledFile {
    pub(crate) path: &'static str,
    pub(crate) executable: bool,
    pub(crate) bytes: &'static [u8],
}

/// One bundled plugin: its folder and the digest the build took of its
/// tree.
pub(crate) struct BundledTree {
    pub(crate) folder: &'static str,
    pub(crate) digest: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

/// The folder of the shared scripts that each bundled plugin may load.
const SHARED: &str = "lib";

/// Each bundled plugin: its folder, its tree and the digest the build took.
/// The tree of a plugin holds its own folder and the shared `lib` folder,
/// so a script that loads `../../lib/validate.sh` finds it in a copy.
pub(crate) fn trees() -> Vec<(&'static str, PluginTree, &'static str)> {
    TREES
        .iter()
        .map(|tree| (tree.folder, tree_of(tree.folder), tree.digest))
        .collect()
}

/// The tree of the bundled plugin in `folder`.
fn tree_of(folder: &str) -> PluginTree {
    let files = FILES
        .iter()
        .filter(|file| in_folder(file.path, SHARED) || in_folder(file.path, folder))
        .map(|file| TreeFile {
            path: file.path.to_string(),
            executable: file.executable,
            bytes: file.bytes.to_vec(),
        })
        .collect();
    PluginTree::from_files(files, folder)
}

/// Whether `path` is in the top folder `folder`.
fn in_folder(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}
