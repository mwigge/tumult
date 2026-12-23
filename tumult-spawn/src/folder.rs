//! The folders of a run: where they are, how they go, and how Tumult writes
//! in them.
//!
//! A step of the run can write to them too. So nothing here follows a link in
//! them or enters what is mounted there, and a file is written anew and never
//! through what is under its name.

use std::io;
use std::path::{Path, PathBuf};

/// The log target of `tumult_otel::logging::SERVICE_ONLY`, which this crate is
/// below: an event with it names a folder of the host.
const SERVICE_ONLY: &str = "tumult::service_only";

/// The temp folder of the system, where the folders of the runs are.
#[must_use]
pub fn temp_folder() -> PathBuf {
    set_or_default(std::env::temp_dir())
}

/// `TMPDIR=` with no text is not set: a run would make its folders in the
/// working folder.
fn set_or_default(temp: PathBuf) -> PathBuf {
    if temp.as_os_str().is_empty() {
        return PathBuf::from("/tmp");
    }
    temp
}

/// Remove the folder `path` of a run that is over, and say in the log of the
/// service when a part of it stays.
pub fn remove(path: &Path) {
    if let Err(error) = system::remove(path) {
        not_removed(path, &error);
    }
}

/// Say in the log of the service that the folder `path` of a run that is over
/// stays, or a part of it.
pub fn not_removed(path: &Path, error: &io::Error) {
    tracing::warn!(
        name: "run.folder.not_removed",
        target: SERVICE_ONLY,
        { file.path = %path.display(), error.message = %error },
        "a folder of a run that ended could not be removed as a whole"
    );
}

/// Make the folder `below` in the folder `base`, and those on the way to it,
/// for their owner only. One that is there already stays.
///
/// # Errors
///
/// A folder can not be made, or a link or a mount is on the way.
pub fn make_below(base: &Path, below: &Path) -> io::Result<()> {
    system::make_below(base, below)
}

/// Write `text` to a new file next to `path`, then rename it over that name.
/// What was under the name, a link or a second name of another file too, is
/// replaced and never written through. The folder it is in is no link.
///
/// # Errors
///
/// The file can not be made, written or renamed.
pub fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    system::replace_file(path, text)
}

#[cfg(unix)]
use crate::open_folder as system;

/// Without a Unix no step runs a script, and a folder is used by its name.
#[cfg(not(unix))]
mod system {
    use std::io;
    use std::path::Path;

    pub(super) fn remove(path: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(path)
    }

    pub(super) fn make_below(base: &Path, below: &Path) -> io::Result<()> {
        std::fs::create_dir_all(base.join(below))
    }

    pub(super) fn replace_file(path: &Path, text: &str) -> io::Result<()> {
        std::fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_name_of_the_temp_folder_counts_as_not_set() {
        assert_eq!(set_or_default(PathBuf::new()), Path::new("/tmp"));
        assert_eq!(set_or_default("/var/tmp".into()), Path::new("/var/tmp"));
    }

    #[test]
    fn the_temp_folder_is_the_one_of_the_system() {
        assert!(temp_folder().is_absolute() && temp_folder().is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_is_made_written_in_and_removed_and_what_stays_is_in_the_log() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let mode = |of: &Path, mode| {
            std::fs::set_permissions(of, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let (goes, stays) = (dir.path().join("goes"), dir.path().join("stays"));
        for folder in ["goes/a", "stays/a"] {
            make_below(dir.path(), Path::new(folder)).unwrap();
            replace_file(&dir.path().join(folder).join("file"), "text").unwrap();
        }
        let written = std::fs::read_to_string(stays.join("a/file")).unwrap();
        mode(&stays.join("a"), 0o500);
        let refused = make_below(&stays, Path::new("a/b")).unwrap_err();

        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::DEBUG, || {
            remove(&goes);
            remove(&stays);
        });

        mode(&stays.join("a"), 0o700);
        assert_eq!(written, "text");
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(!goes.exists() && stays.exists());
        let said = logs.named("run.folder.not_removed");
        assert_eq!(said.len(), 1, "{}", logs.raw);
        assert_eq!(said[0]["file.path"], stays.display().to_string());
        assert_eq!(SERVICE_ONLY, tumult_otel::logging::SERVICE_ONLY);
    }
}
