//! Put the bundled script plugins in the binary.
//!
//! Every file of the `plugins` folder of the workspace is embedded, with
//! its path and its executable bit, and each plugin tree gets its digest
//! here. A bundled plugin is then never read from a folder on disk at run
//! time. The files are taken in sorted order, so the same tree gives the
//! same source.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[path = "src/tree/digest.rs"]
mod digest;

/// The folder of the shared scripts that the plugins load.
const SHARED: &str = "lib";

/// One file of the plugins folder.
struct Found {
    path: String,
    executable: bool,
    at: PathBuf,
    bytes: Vec<u8>,
}

fn main() {
    let crate_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("the crate folder"));
    let plugins = crate_dir
        .parent()
        .expect("the workspace folder")
        .join("plugins");
    println!("cargo:rerun-if-changed={}", plugins.display());

    let mut files = Vec::new();
    walk(&plugins, &plugins, &mut files);
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let mut source = String::from("pub(crate) static FILES: &[BundledFile] = &[\n");
    for file in &files {
        writeln!(
            source,
            "    BundledFile {{ path: {:?}, executable: {}, bytes: include_bytes!({:?}) }},",
            file.path,
            file.executable,
            file.at.display().to_string()
        )
        .expect("write to a string");
    }
    source.push_str("];\n\npub(crate) static TREES: &[BundledTree] = &[\n");
    for folder in plugin_folders(&files) {
        let tree = files
            .iter()
            .filter(|file| in_folder(&file.path, SHARED) || in_folder(&file.path, &folder));
        let digest = digest::tree_digest(
            tree.map(|file| (file.path.as_str(), file.executable, file.bytes.as_slice())),
        );
        writeln!(
            source,
            "    BundledTree {{ folder: {folder:?}, digest: {digest:?} }},"
        )
        .expect("write to a string");
    }
    source.push_str("];\n");

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("the out folder"));
    std::fs::write(out.join("bundled.rs"), source).expect("write the bundled plugins");
}

/// Whether `path` is in the top folder `folder`.
fn in_folder(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The top folders that hold a `plugin.toon`, sorted.
fn plugin_folders(files: &[Found]) -> Vec<String> {
    files
        .iter()
        .filter_map(|file| file.path.strip_suffix("/plugin.toon"))
        .filter(|folder| !folder.contains('/') && *folder != SHARED)
        .map(str::to_string)
        .collect()
}

/// Add every file below `folder` to `files`. A link, a device, a FIFO or a
/// socket stops the build: a plugin tree holds files and folders only.
fn walk(top: &Path, folder: &Path, files: &mut Vec<Found>) {
    let entries = std::fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("read {}: {error}", folder.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("read {}: {error}", folder.display()));
        let at = entry.path();
        let kind = entry
            .file_type()
            .unwrap_or_else(|error| panic!("read {}: {error}", at.display()));
        assert!(
            !kind.is_symlink(),
            "{} is a link; a plugin tree holds files and folders only",
            at.display()
        );
        if kind.is_dir() {
            walk(top, &at, files);
            continue;
        }
        assert!(
            kind.is_file(),
            "{} is not a file; a plugin tree holds files and folders only",
            at.display()
        );
        let path = at
            .strip_prefix(top)
            .expect("a file below the plugins folder")
            .components()
            .map(|part| {
                part.as_os_str()
                    .to_str()
                    .unwrap_or_else(|| panic!("{} is not UTF-8", at.display()))
            })
            .collect::<Vec<_>>()
            .join("/");
        let metadata =
            std::fs::metadata(&at).unwrap_or_else(|error| panic!("read {}: {error}", at.display()));
        let bytes =
            std::fs::read(&at).unwrap_or_else(|error| panic!("read {}: {error}", at.display()));
        files.push(Found {
            path,
            executable: executable(&metadata),
            at,
            bytes,
        });
    }
}

/// Whether anyone may run the file, as the tree module reads it.
fn executable(metadata: &std::fs::Metadata) -> bool {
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
