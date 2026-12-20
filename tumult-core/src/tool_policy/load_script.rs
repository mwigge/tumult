//! Which file a run may start as a load script: the `script` of the
//! `load:` block and the `k6_script` of the `k6-start` step follow one rule.
//!
//! On the CLI the script is a file inside the working folder of the run or
//! the folder for files. On a service it is a bundled script, or a file in
//! a folder of the `load_scripts` list of the policy. That folder and each
//! folder above it belong to root or to the user of the service, and no one
//! else may write them, as for a plugin folder of the admin. In each case
//! the script is a regular file, with every link followed, and no `..`
//! leads out of its folder.

use std::path::{Path, PathBuf};

use super::{Seat, ToolPolicy};

/// The command that adds a folder to the `load_scripts` list.
pub const ALLOW_LOAD_FOLDER: &str = "tumult tools allow-load-folder";

/// The rule for a caller of a service, without a path.
pub const LOAD_SCRIPT_RULE: &str = "the load script is refused. On a service a load script is \
     a bundled script or a file in a folder of the load_scripts list of the tool policy. An \
     admin adds a folder with: tumult tools allow-load-folder <folder>";

/// The variable that names the folder for files. Without it the folder is
/// `.tumult/files` in the home folder.
const FILES_DIR: &str = "TUMULT_FILES_DIR";

/// Where a run looks for a load script, besides the folders of the policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadPlaces {
    /// The working folder of the run.
    pub work: Option<PathBuf>,
    /// The folder for files.
    pub files: Option<PathBuf>,
    /// The folders of bundled scripts.
    pub bundled: Vec<PathBuf>,
}

impl LoadPlaces {
    /// The working folder of this process and its folder for files.
    #[must_use]
    pub fn of_this_process() -> Self {
        Self {
            work: std::env::current_dir().ok(),
            files: files_folder(),
            bundled: Vec::new(),
        }
    }
}

/// The folder for files: `TUMULT_FILES_DIR`, else `.tumult/files` in the
/// home folder. `None` when neither variable is set.
#[must_use]
pub fn files_folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let folder = set(FILES_DIR)
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| Path::new(&home).join(".tumult/files")))?;
    std::path::absolute(folder).ok()
}

impl ToolPolicy {
    /// The full path of the load script `given`, with every link followed,
    /// when the rule of the seat takes it. A relative `given` is read from
    /// each place in turn.
    ///
    /// # Errors
    ///
    /// Returns the rule, and on a service the command that lists a folder,
    /// when no place holds `given` as a regular file, or when a folder of
    /// the policy fails the owner and mode rule.
    pub fn load_script(&self, given: &Path, places: &LoadPlaces) -> Result<PathBuf, String> {
        let bundled = || {
            places
                .bundled
                .iter()
                .find_map(|folder| inside(folder, given))
        };
        if self.seat == Seat::Cli {
            let mut folders = places.work.iter().chain(places.files.iter());
            return folders
                .find_map(|folder| inside(folder, given))
                .or_else(bundled)
                .ok_or_else(|| {
                    format!(
                        "the load script {} is refused: a load script is a file inside the \
                         working folder of the run or the folder for files ({FILES_DIR}, \
                         default: ~/.tumult/files)",
                        given.display()
                    )
                });
        }
        for folder in &self.file.load_scripts {
            if let Some(path) = inside(folder, given) {
                let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.clone());
                if let Some(reason) = super::load_folder_refusal(&real, self.path()) {
                    return Err(refusal(given, &reason));
                }
                guarded(&path).map_err(|reason| refusal(given, &reason))?;
                return Ok(path);
            }
        }
        bundled().ok_or_else(|| refusal(given, "it is not in a folder of load_scripts"))
    }
}

/// The refusal on a service, with the command that lists a folder.
fn refusal(given: &Path, reason: &str) -> String {
    format!(
        "the load script {} is refused: {reason}. On a service a load script is a bundled \
         script or a file in a folder of the load_scripts list of the tool policy. An admin \
         adds a folder with: {ALLOW_LOAD_FOLDER} <folder>",
        given.display()
    )
}

/// The full path of the regular file `given`, read from `folder`, with
/// every link followed, when it is inside `folder`.
fn inside(folder: &Path, given: &Path) -> Option<PathBuf> {
    let root = std::fs::canonicalize(folder).ok()?;
    let path = std::fs::canonicalize(root.join(given)).ok()?;
    let regular = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file());
    (regular && path.starts_with(&root)).then_some(path)
}

/// Refuse a script that others may write, or on a way that another user
/// could change.
fn guarded(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let changeable = |_| {
            format!(
                "another user than root or the user of the service could change {} or a folder \
                 above it",
                path.display()
            )
        };
        let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
        super::file::guard_file(path, &metadata).map_err(changeable)?;
        super::file::guard_folders(
            path,
            super::file::reader_uid(),
            super::file::Missing::Refuse,
        )
        .map_err(changeable)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
