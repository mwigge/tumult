//! One `DuckDB` database per lake in a process.
//!
//! The driver opens a new `DuckDB` database on every `Connection::open`:
//! it does not use the instance cache of `DuckDB`. Two databases on one
//! file in one process do not see each other's writes. Each one writes the
//! file and its WAL as if it were alone, so one loses the work of the
//! other. `DuckDB` also locks the file with `fcntl`, and that lock belongs
//! to the process: when one of the two closes the file, the process holds
//! no lock on it any more.
//!
//! So every writer and reader that a process opens on a lake shares one
//! database. The first open opens it: read-write for a writer, read-only
//! for a reader. Each open takes a connection of its own to it
//! (`Connection::try_clone`) and a [`Share`]. The database closes when the
//! last share is dropped, and with it the file lock. A reader beside a
//! writer shares the database of the writer, so it sees each write once
//! it is committed, and no file of the lake closes while the writer lives.
//!
//! # The file lock
//!
//! The lock that a process holds on a file is the last one it asked for.
//! A read-write database asks for an exclusive lock, which keeps every
//! other process out, readers too. Tumult lets the readers of other
//! processes in, such as the CLI beside the daemon, and keeps their
//! writers out with its own writer lock ([`crate::LakeLock`]). So on Unix
//! a read-write database comes with a read-only one that serves no
//! connection: it asks for a shared lock, which the process then holds.
//! Other processes can open the lake read-only, and `DuckDB` refuses them
//! a read-write open.
//!
//! # A second database
//!
//! Two cases open a database beside the one a lake has:
//!
//! - A writer that comes while only a read-only database is open. Its
//!   readers keep reading the lake as it was when it opened.
//! - An open that finds a database that `DuckDB` stopped after a fatal
//!   error. Every statement on such a database fails.
//!
//! The first database then stays open until the lake closes, because
//! closing its file would drop the lock of the second.
//!
//! A registry keyed by the path, not an `Arc` that the store hands out:
//! the API opens a reader per request with `Store::at`, the ingest writer
//! reconnects with a new `Store`, and the analytics family has no `Store`
//! at all. Only the path is common to all of them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use duckdb::{params, AccessMode, Config, Connection};

/// How an open uses the lake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// A writer: the database must be open read-write.
    ReadWrite,
    /// A reader: any database of the lake serves it.
    ReadOnly,
}

/// The lakes this process has open, by [`key`].
static LAKES: Mutex<BTreeMap<PathBuf, Lake>> = Mutex::new(BTreeMap::new());

/// The open database of one lake.
struct Lake {
    /// The connection that keeps the database open. Each share is a clone
    /// of it; it runs no statement but the check of [`Lake::serves`].
    root: Connection,
    /// How the database is open.
    access: Access,
    /// The shares taken of the lake, of this database and the earlier ones.
    shares: usize,
    /// The databases this lake had open before `root`, and the ones that
    /// hold its lock, kept open until the lake closes.
    earlier: Vec<Connection>,
}

impl Lake {
    /// Whether the database can serve an open for `access`: it is open
    /// read-write or the open only reads, and `DuckDB` has not stopped it.
    fn serves(&self, access: Access) -> bool {
        if self.access == Access::ReadOnly && access == Access::ReadWrite {
            return false;
        }
        // Every statement fails on a database that `DuckDB` stopped; the
        // storage version is a cheap one to ask.
        let asked = self
            .root
            .query_row(crate::sql::store::STORAGE_VERSION, params![], |_| Ok(()));
        let Err(error) = asked else {
            return true;
        };
        tracing::warn!(
            name: "lake.database.stopped",
            { error.message = %error },
            "the database of the lake no longer answers; a new one is opened beside it"
        );
        false
    }
}

/// The open lakes. A panic of another holder leaves the map whole: each
/// change to it is one insert, one count or one remove.
fn lakes() -> MutexGuard<'static, BTreeMap<PathBuf, Lake>> {
    LAKES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One key for every path of one lake file: the file with links resolved
/// when it is there, or else its folder with links resolved and its name.
fn key(path: &Path) -> PathBuf {
    if let Ok(file) = std::fs::canonicalize(path) {
        return file;
    }
    let Ok(full) = std::path::absolute(path) else {
        return path.to_path_buf();
    };
    match (full.parent(), full.file_name()) {
        (Some(folder), Some(name)) => {
            std::fs::canonicalize(folder).map_or_else(|_| full.clone(), |folder| folder.join(name))
        }
        _ => full,
    }
}

/// Open a new database on the lake at `path`.
fn open(path: &Path, access: Access) -> duckdb::Result<Connection> {
    match access {
        Access::ReadWrite => Connection::open(path),
        Access::ReadOnly => {
            Connection::open_with_flags(path, Config::default().access_mode(AccessMode::ReadOnly)?)
        }
    }
}

/// Open a new database on the lake at `path`, and the databases that keep
/// it open beside it: for a read-write one on Unix, the read-only one
/// that turns the lock of the process into a shared lock (see the module
/// docs). The first connection serves the lake.
fn open_with_holders(path: &Path, access: Access) -> duckdb::Result<(Connection, Vec<Connection>)> {
    let root = open(path, access)?;
    if access == Access::ReadOnly || !cfg!(unix) {
        return Ok((root, Vec::new()));
    }
    let config = Config::default()
        .access_mode(AccessMode::ReadOnly)?
        .threads(1)?;
    match Connection::open_with_flags(path, config) {
        Ok(holder) => Ok((root, vec![holder])),
        Err(error) => {
            tracing::warn!(
                name: "lake.lock.shared_failed",
                { error.message = %error },
                "the lock of the lake stays exclusive: other processes cannot read it"
            );
            Ok((root, Vec::new()))
        }
    }
}

/// A share of the database of one lake. The process keeps the database
/// open until its last share is dropped. Hold it after the connection
/// it came with: declare it after that connection in a struct.
#[derive(Debug)]
#[must_use = "the database of the lake closes with its last share"]
pub(crate) struct Share {
    key: PathBuf,
}

/// [`connect`] to read the lake at `path`. A process that has it closed lets
/// a writer that waits go first. One that has it open does not: the writer
/// waits for what is open already.
pub(crate) fn connect_to_read(path: &Path) -> duckdb::Result<(Connection, Share)> {
    let is_open = lakes().contains_key(&key(path));
    if !is_open {
        crate::lake_lock::let_a_writer_go_first(path);
    }
    connect(path, Access::ReadOnly)
}

/// A connection to the database of the lake at `path`, and a share of
/// it. The database of the lake is opened when this process has none
/// that serves `access`.
///
/// # Errors
///
/// Returns the error of `DuckDB` when it cannot open the lake, for
/// example because another process holds it.
pub(crate) fn connect(path: &Path, access: Access) -> duckdb::Result<(Connection, Share)> {
    let key = key(path);
    let mut lakes = lakes();
    if let Some(lake) = lakes.get_mut(&key) {
        if !lake.serves(access) {
            let (root, holders) = open_with_holders(path, access)?;
            lake.earlier.push(std::mem::replace(&mut lake.root, root));
            lake.earlier.extend(holders);
            lake.access = access;
        }
        let conn = lake.root.try_clone()?;
        lake.shares += 1;
        return Ok((conn, Share { key }));
    }
    let (root, earlier) = open_with_holders(path, access)?;
    let conn = root.try_clone()?;
    lakes.insert(
        key.clone(),
        Lake {
            root,
            access,
            shares: 1,
            earlier,
        },
    );
    Ok((conn, Share { key }))
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut lakes = lakes();
        let Some(lake) = lakes.get_mut(&self.key) else {
            return;
        };
        lake.shares -= 1;
        if lake.shares > 0 {
            return;
        }
        // The last share: the databases close here, under the lock, so no
        // open of this lake comes between and finds the file half closed.
        drop(lakes.remove(&self.key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shares(path: &Path) -> Option<usize> {
        lakes().get(&key(path)).map(|lake| lake.shares)
    }

    #[test]
    fn the_last_share_closes_the_database_of_the_lake() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let (first, first_share) = connect(&lake, Access::ReadWrite).unwrap();
        let (second, second_share) = connect(&lake, Access::ReadOnly).unwrap();
        assert_eq!(shares(&lake), Some(2));

        drop(second);
        drop(second_share);
        assert_eq!(shares(&lake), Some(1));
        drop(first);
        drop(first_share);
        assert_eq!(shares(&lake), None, "the last share closes the database");
    }

    /// The databases a lake keeps open beside the one that serves it.
    fn earlier(path: &Path) -> Option<usize> {
        lakes().get(&key(path)).map(|lake| lake.earlier.len())
    }

    #[test]
    fn a_read_write_database_comes_with_one_that_holds_a_shared_lock() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        drop(Connection::open(&lake).unwrap());

        let reader = connect(&lake, Access::ReadOnly).unwrap();
        assert_eq!(earlier(&lake), Some(0), "a read-only database is alone");
        let writer = connect(&lake, Access::ReadWrite).unwrap();
        let holders = usize::from(cfg!(unix));
        assert_eq!(
            earlier(&lake),
            Some(1 + holders),
            "the read-only database stays, and on Unix one holds the lock"
        );
        drop(reader);
        drop(writer);
    }

    #[test]
    fn two_spellings_of_one_path_name_one_lake() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        let lake = dir.path().join("lake.duckdb");
        let other = dir
            .path()
            .join("data")
            .join("..")
            .join(".")
            .join("lake.duckdb");
        assert_eq!(key(&other), key(&lake));
        drop(Connection::open(&lake).unwrap());
        assert_eq!(key(&other), key(&lake), "also once the file is there");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_folder_of_a_lake_names_the_same_lake() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        assert_eq!(
            key(&link.join("lake.duckdb")),
            key(&folder.join("lake.duckdb"))
        );
    }

    #[test]
    fn a_lake_in_a_folder_that_is_not_there_has_a_key_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("missing").join("lake.duckdb");
        assert_eq!(key(&lake), lake);
        assert!(connect(&lake, Access::ReadWrite).is_err());
        assert_eq!(shares(&lake), None, "a failed open keeps no share");
    }
}
