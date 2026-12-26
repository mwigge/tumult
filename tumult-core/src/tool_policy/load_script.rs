//! Which file a run may start as a load script: the `script` of the
//! `load:` block and the `k6_script` of the `k6-start` step follow one rule.
//!
//! On the CLI the script is a file inside the working folder of the run or
//! the folder for files. On a service it is a bundled script, or a file in
//! a folder of the `load_scripts` list of the policy. That folder and each
//! folder above it belong to root or to the user of the service, and no one
//! else may write them, as for a plugin folder of the admin. The script
//! and each folder from it up to the listed folder are read-only to the
//! service, so no file the service writes is started as a script. On a
//! service a refusal names the script as written and no folder of the
//! host. In each case
//! the script is a regular file, with every link followed, and no `..`
//! leads out of its folder.

use std::path::{Path, PathBuf};

use super::{Seat, ToolPolicy};

/// The command that adds a folder to the `load_scripts` list.
pub const ALLOW_LOAD_FOLDER: &str = "tumult tools allow-load-folder";

/// The rule for a caller of a service, without a path.
pub const LOAD_SCRIPT_RULE: &str = "the load script is refused. On a service a load script is \
     a bundled script or a file in a folder of the load_scripts list of the tool policy, and \
     the script and its folders are read-only to the service. An admin adds a folder with: \
     tumult tools allow-load-folder <folder>";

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
    /// The copies the run made of folders of the `load_scripts` list.
    pub copied: Vec<LoadCopy>,
}

/// The private copy a run made of a folder of load scripts: k6 starts from
/// it, so the files that run are the files that were digested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadCopy {
    /// The listed folder, with every link followed.
    pub listed: PathBuf,
    /// Its copy.
    pub copy: PathBuf,
}

impl LoadPlaces {
    /// The working folder of this process and its folder for files.
    #[must_use]
    pub fn of_this_process() -> Self {
        Self {
            work: std::env::current_dir().ok(),
            files: files_folder(),
            bundled: Vec::new(),
            copied: Vec::new(),
        }
    }

    /// `path` of the listed folder `listed` in the copy of that folder, or
    /// `None` when the run made no copy.
    fn in_the_copy(&self, listed: &Path, path: &Path) -> Option<PathBuf> {
        let copy = self.copied.iter().find(|copy| copy.listed == listed)?;
        let relative = path.strip_prefix(listed).ok()?;
        Some(copy.copy.join(relative))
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
    /// each place in turn. A script of a listed folder is given as the file
    /// of the copy the run made of that folder.
    ///
    /// # Errors
    ///
    /// As [`Self::find_load_script`], and when the run has no copy of the
    /// listed folder: the files of the folder itself were not checked.
    pub fn load_script(&self, given: &Path, places: &LoadPlaces) -> Result<PathBuf, String> {
        let path = self.find_load_script(given, places)?;
        match self.load_folder_of(given) {
            None => Ok(path),
            Some((listed, _)) => places
                .in_the_copy(&listed, &path)
                .ok_or_else(|| refusal(given, "the run has no private copy of its folder")),
        }
    }

    /// Where the load script `given` is, by the rule of [`Self::load_script`]
    /// and before the run made a copy: the file is not one to start.
    ///
    /// # Errors
    ///
    /// Returns the rule, and on a service the command that lists a folder,
    /// when no place holds `given` as a regular file, or when a folder of
    /// the policy fails the owner and mode rule.
    pub fn find_load_script(&self, given: &Path, places: &LoadPlaces) -> Result<PathBuf, String> {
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
                    return Err(on_the_service(given, NOT_A_LOAD_FOLDER, &reason));
                }
                guarded(&path).map_err(|reason| on_the_service(given, CHANGEABLE, &reason))?;
                read_only(&real, &path)
                    .map_err(|reason| on_the_service(given, WRITABLE, &reason))?;
                return Ok(path);
            }
        }
        bundled().ok_or_else(|| refusal(given, "it is not in a folder of load_scripts"))
    }

    /// The folder of the `load_scripts` list that holds the load script
    /// `given` on a service, and the script in it, both with every link
    /// followed. `None` for a bundled script and on the CLI.
    #[must_use]
    pub fn load_folder_of(&self, given: &Path) -> Option<(PathBuf, PathBuf)> {
        if self.seat == Seat::Cli {
            return None;
        }
        self.file.load_scripts.iter().find_map(|folder| {
            let script = inside(folder, given)?;
            Some((std::fs::canonicalize(folder).ok()?, script))
        })
    }
}

/// Why a script is refused when its folder may not be a folder of load
/// scripts, in words that name no folder.
const NOT_A_LOAD_FOLDER: &str = "its folder of load_scripts is the root, a system folder, a \
     folder of the kernel, or a folder that holds, lies above or lies in a file or folder of \
     Tumult";

/// Why a script is refused when another user could change it.
const CHANGEABLE: &str =
    "another user than root or the user of the service could change it or a folder above it";

/// Why a script is refused when the service itself could change it.
pub(super) const WRITABLE: &str =
    "the service could change it or a folder between it and its folder of \
     load_scripts. Make the folder and its scripts read-only to the user of the service (no \
     write bit for the owner, or another owner than that user), or mount it read-only. A \
     service that runs as root may write any file, so it needs a read-only mount";

/// The refusal on a service: the script as written and fixed words, to the
/// caller. The full reason, which may name folders of the host, goes to
/// the log of the service only.
fn on_the_service(given: &Path, words: &str, reason: &str) -> String {
    tracing::warn!(
        name: "tool_policy.load_script.refused",
        target: super::SERVICE_ONLY,
        { script = %given.display(), reason = %reason },
        "a load script is refused"
    );
    refusal(given, words)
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

/// Whether the service, which runs as the user `service`, could write a
/// file or folder of the user `owner` with the mode `mode`.
/// Root writes any file whatever its owner and mode, so for a service that
/// runs as root only a read-only mount keeps a script as it is.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn writable_by_the_service(
    owner: u32,
    service: u32,
    mode: u32,
    read_only_mount: bool,
) -> bool {
    if read_only_mount {
        return false;
    }
    service == 0 || (owner == service && mode & 0o200 != 0)
}

/// Refuse a script that the service itself could change: the script, and
/// each folder from it up to the listed folder `listed`, is on a read-only
/// mount, belongs to another user than the service, or has no write bit
/// for its owner; for a service that runs as root only the mount counts.
/// No file a service writes can then be started as a load script.
fn read_only(listed: &Path, script: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let service = super::file::reader_uid();
        for at in script.ancestors() {
            let metadata = std::fs::metadata(at).map_err(|error| error.to_string())?;
            let mode = metadata.permissions().mode();
            if writable_by_the_service(metadata.uid(), service, mode, on_a_read_only_mount(at)) {
                return Err(format!("the service could change {}", at.display()));
            }
            if at == listed {
                break;
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (listed, script);
        Ok(())
    }
}

/// Whether `path` is on a file system mounted read-only.
#[cfg(unix)]
fn on_a_read_only_mount(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `name` is a valid C string and `stats` has room for the
    // answer; it is read only when the call succeeds.
    let answered = unsafe { libc::statvfs(name.as_ptr(), stats.as_mut_ptr()) } == 0;
    // SAFETY: the call succeeded, so it filled `stats`.
    answered && unsafe { stats.assume_init() }.f_flag & libc::ST_RDONLY != 0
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

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_script_that_others_may_write_is_guarded_against() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("load.js");
        std::fs::write(&script, "").unwrap();
        for mode in [0o464, 0o446] {
            let may = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&script, may).unwrap();

            let reason = guarded(&script).unwrap_err();

            assert!(reason.contains("another user than root"), "{reason}");
        }
        assert!(guarded(&folder.path().join("gone.js")).is_err());
    }
}
