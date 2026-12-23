//! The open of a lake for writing.
//!
//! Three things can stand in its way, and they are told apart here:
//!
//! - A writer of another process that holds the lake for good, most often a
//!   running tumultd. Waiting does not help, so it is named at once.
//! - A writer of another process that opened the lake for one write. It says
//!   so in the lock file (see [`crate::LakeLock`]), and soon lets go.
//! - A reader of another process. `DuckDB` refuses the open while one has
//!   the file, and a reader soon lets go too.
//!
//! The run whose journal is stored here has happened already, so the open
//! waits for the last two. The writer lock is free between two tries: writers
//! that wait do not refuse each other, and neither does a tumultd that
//! starts meanwhile.

use std::path::Path;
use std::time::Instant;

use duckdb::Connection;

use crate::instance::{self, Access, Share};
use crate::lake_lock::{Hold, Patience};
use crate::{LakeLock, LockError, StoreErrorKind};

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

/// Open the lake at `path` for writing, for as long as `hold` says: a share
/// of its writer lock, a connection, and a share of its database. It waits
/// until `end` at the latest, and tries at least once.
pub(crate) fn open_to_write(
    path: &Path,
    hold: Hold,
    end: Instant,
) -> Result<(LakeLock, Connection, Share), NotOpened> {
    let mut patience = Patience::until(end);
    loop {
        let refused = match try_once(path, hold) {
            Ok(opened) => return Ok(opened),
            Err(refused) => refused,
        };
        let goes_on = match &refused {
            NotOpened::Held => patience.lasts_for_a_reader(),
            NotOpened::Lock(LockError::InUse(_)) => patience.lasts_for_a_writer(path),
            NotOpened::Lock(LockError::Io { .. }) | NotOpened::DuckDb(_) => false,
        };
        if !goes_on {
            return Err(refused);
        }
        patience.pause();
    }
}

/// One try. The writer lock is let go when it fails.
fn try_once(path: &Path, hold: Hold) -> Result<(LakeLock, Connection, Share), NotOpened> {
    let lock = LakeLock::acquire_for(path, hold).map_err(NotOpened::Lock)?;
    match instance::connect(path, Access::ReadWrite) {
        Ok((conn, share)) => Ok((lock, conn, share)),
        Err(error) if crate::error::duckdb_kind(&error) == StoreErrorKind::Lock => {
            Err(NotOpened::Held)
        }
        Err(error) => Err(NotOpened::DuckDb(error)),
    }
}
