//! Complete privileged installation backups, including credentials.
//!
//! Uses DuckDB's database copy so all tables, indexes, sequences and views are
//! included, including future schema additions. The daemon must be stopped for
//! CLI backup/restore: both take the writer lock of the lake they copy or
//! write ([`crate::LakeLock`]), so no other process writes it meanwhile.
//! Portable customer exports use [`crate::lake`] instead.
//!
//! The files attached to manual records travel with the database: each is
//! copied, hash-checked, to `attachments/<first 2 hex>/<sha256>` in the
//! backup and named in the `attachments` map of the manifest. A restore
//! brings them back, hash-checked, and never writes over a file that is
//! there. A backup made before files were attached has no such map and
//! restores with no files.
//!
//! An open that upgrades the schema of a lake first copies the lake file
//! next to it (`copy_before_upgrade`), and a restore refuses a backup of
//! a later schema than this build knows.
use crate::file_integrity::{checksum, entry_exists};
use crate::manual::files::{bring_back, carry, FILE_HASHES_SQL};
use crate::sql;
use crate::{attachments_dir, LakeLock, Store, StoreError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Manifest {
    format_version: u32,
    sha256: String,
    schema_version: i64,
    credential_policy: String,
    /// The files attached to manual records: each SHA-256 with its path in
    /// the backup. Left out when there are none, as in a backup made
    /// before files were attached.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    attachments: BTreeMap<String, String>,
}

/// What a backup holds of the files attached to manual records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupReport {
    /// The files the backup holds.
    pub attachments: usize,
    /// The hashes of files whose stored file is missing or does not hash
    /// to its name, so the backup does not hold them.
    pub missing_attachments: Vec<String>,
}
fn schema_version(reader: &crate::Reader) -> Result<i64, StoreError> {
    reader
        .query_json_rows(sql::store::SCHEMA_VERSION_AS_V)?
        .first()
        .and_then(|row| row["v"].as_i64())
        .ok_or_else(|| StoreError::Internal("missing schema version".into()))
}
fn private_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// The folder that holds the file at `path`: its parent, or the working
/// directory for a bare file name.
fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Create a complete operational backup in a new directory. It contains
/// password hashes, tokens and webhook secrets; protect it as the live DB.
/// The files attached to manual records are copied with it; a stored file
/// that is missing or changed is logged and named in the report.
///
/// # Errors
/// Refuses an existing destination or unavailable/locked source, and a
/// source whose writer lock another process holds
/// ([`StoreError::WriterLock`]). A failed backup has no completed manifest
/// and must not be used for restore.
pub fn create(source: &Path, directory: &Path) -> Result<BackupReport, StoreError> {
    if !source.is_file() {
        return Err(StoreError::Internal("backup source does not exist".into()));
    }
    // Verify and obtain the source lock before creating the destination.
    // The writer lock keeps every writer out until the copy is done.
    let _lock = LakeLock::acquire(source)?;
    let source_reader = Store::at(source).read_only()?;
    let schema_version = schema_version(&source_reader)?;
    std::fs::create_dir(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))?;
    }
    let snapshot = directory.join("store.duckdb");
    let conn = duckdb::Connection::open_in_memory()?;
    conn.execute(ATTACH_SOURCE, [source.to_string_lossy().as_ref()])?;
    conn.execute(ATTACH_SNAPSHOT, [snapshot.to_string_lossy().as_ref()])?;
    conn.execute_batch(COPY_TO_SNAPSHOT)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&snapshot, std::fs::Permissions::from_mode(0o600))?;
    }
    File::open(&snapshot)?.sync_all()?;
    // The source is held read-only, so no write can come between the copy
    // of the database and the list of its files.
    let hashes: Vec<String> = source_reader
        .query_json_rows(FILE_HASHES_SQL)?
        .iter()
        .filter_map(|row| row["h"].as_str().map(str::to_owned))
        .collect();
    let (attachments, missing) = carry(&attachments_dir(source), directory, &hashes)?;
    let manifest = Manifest {
        format_version: 1,
        sha256: checksum(&snapshot)?,
        schema_version,
        credential_policy: "complete-installation-including-credentials".into(),
        attachments,
    };
    let mut file = private_file(&directory.join("manifest.json"))?;
    file.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    file.sync_all()?;
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(BackupReport {
        attachments: manifest.attachments.len(),
        missing_attachments: missing,
    })
}

/// Restore a verified complete backup to a new database path. Does not replace
/// an existing database or WAL; restart services only after selecting the new
/// path and reviewing restored schedules/webhook credentials. The files
/// attached to manual records are brought into the attachments folder next
/// to `destination` first, each hash-checked, and a file that is there
/// already is never written again. Returns the files copied. A backup of
/// an older schema restores as it is; the first open upgrades it.
///
/// # Errors
/// Rejects incomplete/tampered backups, unsupported versions and existing
/// paths, a file of the backup that is missing or does not hash to its
/// name, a backup of a later schema than this build knows
/// ([`StoreError::BackupTooNew`]), and a destination whose writer lock
/// another process holds ([`StoreError::WriterLock`]); then no database is
/// restored.
pub fn restore(directory: &Path, destination: &Path) -> Result<usize, StoreError> {
    let manifest: Manifest =
        serde_json::from_slice(&std::fs::read(directory.join("manifest.json"))?)?;
    if manifest.format_version != 1
        || manifest.credential_policy != "complete-installation-including-credentials"
    {
        return Err(StoreError::Internal(
            "unsupported operational backup manifest".into(),
        ));
    }
    // From the manifest, before the file is opened: this build may not
    // open the file of a later build at all. A manifest that names an
    // older version than the file holds fails the check of the file below.
    if manifest.schema_version > crate::CURRENT_SCHEMA_VERSION {
        return Err(StoreError::BackupTooNew {
            backup: manifest.schema_version,
            supported: crate::CURRENT_SCHEMA_VERSION,
        });
    }
    if entry_exists(destination)?
        || entry_exists(Path::new(&format!("{}.wal", destination.display())))?
    {
        return Err(StoreError::Internal(
            "restore destination or WAL already exists; choose a new store path".into(),
        ));
    }
    let source = directory.join("store.duckdb");
    if std::fs::symlink_metadata(&source)?.file_type().is_symlink() {
        return Err(StoreError::Internal(
            "backup database must not be a symlink".into(),
        ));
    }
    if checksum(&source)? != manifest.sha256 {
        return Err(StoreError::Internal("backup checksum mismatch".into()));
    }
    let reader = Store::at(&source).read_only()?;
    if schema_version(&reader)? != manifest.schema_version {
        return Err(StoreError::Internal(
            "backup schema version mismatch".into(),
        ));
    }
    // The restore writes the lake at `destination`: no other process may
    // hold its writer lock, such as a daemon whose lake file was removed.
    let _lock = LakeLock::acquire(destination)?;
    let files = bring_back(
        directory,
        &manifest.attachments,
        &attachments_dir(destination),
    )?;
    let temp = destination.with_extension("restore.tmp");
    let mut out = private_file(&temp)?;
    let result = (|| {
        std::io::copy(&mut File::open(&source)?, &mut out)?;
        out.sync_all()?;
        // Verify copied bytes as well, catching a concurrent change of source.
        if checksum(&temp)? != manifest.sha256 {
            return Err(StoreError::Internal("backup changed during restore".into()));
        }
        if entry_exists(Path::new(&format!("{}.wal", destination.display())))? {
            return Err(StoreError::Internal(
                "restore WAL appeared during copy".into(),
            ));
        }
        // hard_link publishes atomically without replacing a concurrently-created file.
        std::fs::hard_link(&temp, destination)?;
        #[cfg(unix)]
        File::open(folder_of(destination))?.sync_all()?;
        Ok(())
    })();
    if let Err(cleanup) = std::fs::remove_file(&temp) {
        tracing::error!(error = %cleanup, "failed to remove restore temporary file");
    }
    result.map(|()| files)
}

/// Attach the database at the path `?`, the source of a backup.
const ATTACH_SOURCE: &str = "ATTACH ? AS source_store (READ_ONLY)";

/// Attach a new database at the path `?`, the snapshot of a backup.
const ATTACH_SNAPSHOT: &str = "ATTACH ? AS backup_store";

/// Copy the attached source into the attached snapshot, then detach both.
const COPY_TO_SNAPSHOT: &str = "COPY FROM DATABASE source_store TO backup_store; CHECKPOINT backup_store; DETACH backup_store; DETACH source_store;";

/// The copy that an open makes of the lake at `lake` before it upgrades the
/// schema from version `from` to `to`: the lake path with
/// `.v<from>-to-v<to>.bak` added, such as `lake.duckdb.v26-to-v27.bak`.
pub(crate) fn upgrade_copy_path(lake: &Path, from: i64, to: i64) -> PathBuf {
    let mut path = lake.as_os_str().to_owned();
    path.push(format!(".v{from}-to-v{to}.bak"));
    PathBuf::from(path)
}

/// Copy the lake file at `lake` to `copy`, before an open upgrades the
/// schema of the lake.
///
/// The caller holds the writer lock of the lake and has written every
/// change into the file (`CHECKPOINT`), so the file is the whole lake and
/// nothing writes it meanwhile. The copy is the file as it is, in its
/// storage format, so the build that wrote it opens it. Like a backup it
/// holds credentials, so only the owner can read it.
///
/// The bytes go to a temporary file next to `copy`, which is synced and
/// then renamed to `copy`: a file of that name is always whole, and it
/// replaces a copy of the same name. A temporary file that a crash left is
/// removed first; the writer lock keeps every other copy of this lake
/// away. A copy that fails leaves no file.
pub(crate) fn copy_before_upgrade(lake: &Path, copy: &Path) -> std::io::Result<()> {
    let mut temp = copy.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    discard(&temp);
    let mut out = private_file(&temp)?;
    let copied: std::io::Result<()> = (|| {
        std::io::copy(&mut File::open(lake)?, &mut out)?;
        out.sync_all()?;
        std::fs::rename(&temp, copy)?;
        #[cfg(unix)]
        File::open(folder_of(copy))?.sync_all()?;
        Ok(())
    })();
    // After a rename the temporary file is gone, and this does nothing.
    discard(&temp);
    copied
}

/// Remove the temporary file `temp` of a copy, when it is there. A file
/// that cannot be removed is logged and left.
fn discard(temp: &Path) {
    match std::fs::remove_file(temp) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => tracing::warn!(
            name: "lake.upgrade_copy.remove_failed",
            { file.path = %temp.display(), error.message = %error },
            "could not remove a temporary file of a copy of the lake"
        ),
        _ => {}
    }
}

/// Remove the copies that earlier upgrades made of the lake at `lake`:
/// each file next to it that [`upgrade_copy_path`] names, but `kept`.
/// Tumult keeps one copy of a lake, the one before its last upgrade.
///
/// # Errors
///
/// Returns the first error of listing the folder or of removing a copy;
/// the copies after it are left.
pub(crate) fn remove_older_upgrade_copies(lake: &Path, kept: &Path) -> std::io::Result<()> {
    // A path without a file name names no lake file, so it has no copies.
    let Some(lake_name) = lake.file_name() else {
        return Ok(());
    };
    for entry in std::fs::read_dir(folder_of(lake))? {
        let entry = entry?;
        let name = entry.file_name();
        if Some(name.as_os_str()) == kept.file_name() || !is_upgrade_copy(&name, lake_name) {
            continue;
        }
        let path = entry.path();
        std::fs::remove_file(&path)?;
        tracing::info!(
            name: "lake.upgrade_copy.removed",
            { file.path = %path.display() },
            "removed the copy of an earlier upgrade of the lake"
        );
    }
    Ok(())
}

/// Whether the file name `name` is one that [`upgrade_copy_path`] gives a
/// copy of the lake file named `lake`.
fn is_upgrade_copy(name: &OsStr, lake: &OsStr) -> bool {
    let Some(versions) = name
        .as_encoded_bytes()
        .strip_prefix(lake.as_encoded_bytes())
        .and_then(|rest| rest.strip_prefix(b".v"))
        .and_then(|rest| rest.strip_suffix(b".bak"))
    else {
        return false;
    };
    let Some((from, to)) = std::str::from_utf8(versions)
        .ok()
        .and_then(|versions| versions.split_once("-to-v"))
    else {
        return false;
    };
    is_number(from) && is_number(to)
}

/// Whether `text` is a whole number in decimal digits.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The statements of a backup, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use tumult_test_utils::sql_statement;
    vec![
        sql_statement!(ATTACH_SOURCE).unlinted("sqlfluff has no grammar for ATTACH"),
        sql_statement!(ATTACH_SNAPSHOT).unlinted("sqlfluff has no grammar for ATTACH"),
        sql_statement!(COPY_TO_SNAPSHOT)
            .unprepared("it copies one attached store into the other")
            .unlinted("sqlfluff has no grammar for COPY FROM DATABASE and DETACH"),
    ]
}
