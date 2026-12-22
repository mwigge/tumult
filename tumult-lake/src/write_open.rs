//! The open of a lake for writing.
//!
//! Two things can stand in its way, and they are told apart here:
//!
//! - A writer of another process, most often a running tumultd. It holds
//!   the writer lock ([`LakeLock`]) for as long as it lives, so waiting
//!   does not help: it is named at once.
//! - A reader of another process. `DuckDB` refuses the open while one has
//!   the file, and a reader soon lets go. The run whose journal is stored
//!   here has happened already, so the open waits for it.
//!
//! The writer lock is free between two tries. Two writers that wait for the
//! same reader do not refuse each other, and neither does a tumultd that
//! starts meanwhile.

use std::path::Path;
use std::time::{Duration, Instant};

use duckdb::Connection;

use crate::instance::{self, Access, Share};
use crate::{LakeLock, LockError, StoreErrorKind};

/// How long an open for writing waits for the readers of other processes.
const WAIT: Duration = Duration::from_secs(10);

/// How long the first tries go on while another writer holds the lock: the
/// time of one try of a writer that waits, not that of a daemon.
const GRACE: Duration = Duration::from_millis(150);

/// The pause between two tries.
const PAUSE: Duration = Duration::from_millis(50);

/// Why the lake was not opened for writing.
#[derive(Debug)]
pub(crate) enum NotOpened {
    /// Another process holds the writer lock, or its file cannot be taken.
    Lock(LockError),
    /// `DuckDB` refused the file for as long as the open waited.
    Held,
    /// `DuckDB` could not open the file.
    DuckDb(duckdb::Error),
}

/// Open the lake at `path` for writing: a share of its writer lock, a
/// connection, and a share of its database.
pub(crate) fn open_to_write(path: &Path) -> Result<(LakeLock, Connection, Share), NotOpened> {
    let started = Instant::now();
    // Whether a reader was in the way: a writer that comes after that is
    // one more to wait for.
    let mut waits = false;
    loop {
        let refused = match try_once(path) {
            Ok(opened) => return Ok(opened),
            Err(refused) => refused,
        };
        let limit = match &refused {
            NotOpened::Held => {
                waits = true;
                WAIT
            }
            NotOpened::Lock(LockError::InUse(_)) if waits => WAIT,
            NotOpened::Lock(LockError::InUse(_)) => GRACE,
            NotOpened::Lock(LockError::Io { .. }) | NotOpened::DuckDb(_) => return Err(refused),
        };
        if started.elapsed() >= limit {
            return Err(refused);
        }
        std::thread::sleep(PAUSE);
    }
}

/// One try. The writer lock is let go when it fails.
fn try_once(path: &Path) -> Result<(LakeLock, Connection, Share), NotOpened> {
    let lock = LakeLock::acquire(path).map_err(NotOpened::Lock)?;
    match instance::connect(path, Access::ReadWrite) {
        Ok((conn, share)) => Ok((lock, conn, share)),
        Err(error) if crate::error::duckdb_kind(&error) == StoreErrorKind::Lock => {
            Err(NotOpened::Held)
        }
        Err(error) => Err(NotOpened::DuckDb(error)),
    }
}
