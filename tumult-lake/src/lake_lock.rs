//! One writer per lake: the writer lock, a lock on a file next to the lake.
//!
//! `DuckDB` locks the lake file for a read-write open with `fcntl`, and an
//! `fcntl` lock belongs to the process, not to the connection. A reader the
//! process opens on the same file turns that lock into a read lock, and
//! closing the reader drops every lock the process has on the file. The
//! daemon opens a reader for each request, so a running tumultd held no
//! lock at all, and a command in another process could write its lake.
//! The readers of a process now share the database of its writer, but the
//! locked reader of `/api/ask` still opens a database of its own: the lock
//! of `DuckDB` is no guard.
//!
//! The writer lock is a lock on `<lake>.lock` (the lake path with `.lock`
//! added), taken with [`File::try_lock`]: `flock` on Unix, `LockFileEx` on
//! Windows. That lock belongs to the open file, so no other open or close
//! in the process drops it, and the system drops it when the process ends,
//! also on a crash or a kill. The file stays: a stale lock file blocks
//! nothing.
//!
//! A process takes the lock once per lake. Every writer of the process
//! shares it: the daemon holds it as long as it runs, and each writer it
//! opens takes a share. A writer in another process gets [`LakeInUse`].
//! A reader takes no share, so readers still work beside the daemon.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The lock file of the lake at `lake`: its path with `.lock` added.
#[must_use]
pub fn lock_path(lake: &Path) -> PathBuf {
    let mut path = lake.as_os_str().to_owned();
    path.push(".lock");
    PathBuf::from(path)
}

/// Another process holds the writer lock of the lake.
#[derive(Debug, thiserror::Error)]
#[error(
    "the lake at {} is in use by another Tumult process, most often a running tumultd: \
     a lake has one writer. Stop that process, or send the change through the daemon",
    lake.display()
)]
pub struct LakeInUse {
    /// The lake that has a writer.
    pub lake: PathBuf,
}

/// Why the writer lock was not taken.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// Another process holds it.
    #[error(transparent)]
    InUse(#[from] LakeInUse),
    /// The lock file could not be opened or locked.
    #[error("cannot take the writer lock {}: {source}", path.display())]
    Io {
        /// The lock file.
        path: PathBuf,
        /// What failed.
        source: std::io::Error,
    },
}

/// The lock files this process holds, each with the shares taken of it.
static HELD: Mutex<BTreeMap<PathBuf, Held>> = Mutex::new(BTreeMap::new());

struct Held {
    /// Open for as long as the lock is held.
    file: File,
    shares: usize,
}

/// The held lock files. A panic of another holder leaves the map whole:
/// each change to it is one insert, one count or one remove.
fn held() -> MutexGuard<'static, BTreeMap<PathBuf, Held>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A share of the writer lock of one lake. The process holds the lock
/// until its last share is dropped.
#[derive(Debug)]
#[must_use = "the writer lock is dropped with this share"]
pub struct LakeLock {
    key: PathBuf,
}

impl LakeLock {
    /// Take the writer lock of the lake at `lake`, or a share of it when
    /// this process holds it already. It does not wait for another
    /// process. The folder of the lake must exist.
    ///
    /// # Errors
    ///
    /// Returns [`LockError::InUse`] when another process holds the lock,
    /// and [`LockError::Io`] when the lock file cannot be opened or locked.
    pub fn acquire(lake: &Path) -> Result<Self, LockError> {
        let path = lock_path(lake);
        let io = |source| LockError::Io {
            path: path.clone(),
            source,
        };
        // One key for a relative and an absolute path to the same file.
        let key = std::path::absolute(&path).map_err(io)?;
        let mut held = held();
        if let Some(entry) = held.get_mut(&key) {
            entry.shares += 1;
            return Ok(Self { key });
        }
        let file = open_lock_file(&path).map_err(io)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(LakeInUse {
                    lake: lake.to_path_buf(),
                }
                .into())
            }
            Err(TryLockError::Error(source)) => return Err(io(source)),
        }
        held.insert(key.clone(), Held { file, shares: 1 });
        Ok(Self { key })
    }

    /// Check that no other process holds the writer lock of the lake at
    /// `lake`. A run that stores its journal there checks this before its
    /// first step, so it never runs a fault whose evidence it cannot store.
    /// The lock is let go at once: the store takes it again when the run
    /// has ended. A lock file that cannot be opened is no refusal: the open
    /// of the lake makes its folder, and reports any error that stays.
    ///
    /// # Errors
    ///
    /// Returns [`LakeInUse`] when another process holds the lock.
    pub fn check(lake: &Path) -> Result<(), LakeInUse> {
        match Self::acquire(lake) {
            Err(LockError::InUse(in_use)) => Err(in_use),
            Ok(_) | Err(LockError::Io { .. }) => Ok(()),
        }
    }
}

impl Drop for LakeLock {
    fn drop(&mut self) {
        let mut held = held();
        let Some(entry) = held.get_mut(&self.key) else {
            return;
        };
        entry.shares -= 1;
        if entry.shares > 0 {
            return;
        }
        let Some(last) = held.remove(&self.key) else {
            return;
        };
        // Unlock before the file closes: a child process that is being
        // spawned has a copy of the file until it runs its program, and the
        // lock would stay with that copy.
        if let Err(error) = last.file.unlock() {
            tracing::warn!(
                name: "lake.lock.unlock_failed",
                { error.message = %error },
                "the writer lock was not unlocked; closing its file drops it"
            );
        }
    }
}

/// Open the lock file, created owner-only when it is not there.
fn open_lock_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_file_is_the_lake_path_with_lock_added() {
        assert_eq!(
            lock_path(Path::new("/data/lake.duckdb")),
            PathBuf::from("/data/lake.duckdb.lock")
        );
    }

    #[test]
    fn a_process_takes_a_share_of_a_lock_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let first = LakeLock::acquire(&lake).unwrap();
        let second = LakeLock::acquire(&lake).unwrap();
        assert_eq!(held()[&first.key].shares, 2);
        drop(second);
        assert_eq!(held()[&first.key].shares, 1);
        let key = first.key.clone();
        drop(first);
        assert!(!held().contains_key(&key), "the last share drops the lock");
    }

    /// A child process that is being spawned has a copy of every open file
    /// until it runs its program. The last share must not leave the lock
    /// with that copy.
    #[test]
    fn a_copy_of_the_lock_file_keeps_no_lock_after_the_last_share() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let lock = LakeLock::acquire(&lake).unwrap();
        let copy = held()[&lock.key].file.try_clone().unwrap();

        drop(lock);

        let again = LakeLock::acquire(&lake);
        assert!(again.is_ok(), "the lock is free: {:?}", again.err());
        drop(copy);
    }

    /// The open of the lake makes its folder, so a lake that is not there
    /// yet is no reason to refuse a run that would make it.
    #[test]
    fn a_check_leaves_a_lock_file_it_cannot_open_to_the_open_of_the_lake() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("missing").join("lake.duckdb");

        let checked = LakeLock::check(&lake);

        assert!(checked.is_ok(), "{checked:?}");
        assert!(!held().contains_key(&lock_path(&lake)), "no lock is kept");
    }

    #[test]
    fn a_lake_in_a_folder_that_is_not_there_is_an_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("missing").join("lake.duckdb");
        let error = LakeLock::acquire(&lake).unwrap_err();
        assert!(
            matches!(&error, LockError::Io { path, .. } if *path == lock_path(&lake)),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_lock_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let _lock = LakeLock::acquire(&lake).unwrap();
        let mode = std::fs::metadata(lock_path(&lake))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
