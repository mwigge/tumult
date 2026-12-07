//! The service level objectives a team defines (schema v29).
//!
//! The lake keeps every version of each SLO in `slo_definitions`. A save
//! that changes the SLO or its status adds a version, numbered from 1 for
//! each SLO; a save that changes neither adds none, so a retry keeps one
//! version. A stored day or run names the version it was judged by. A
//! definition read back is checked again as an SLO ([`SloDefinition`]), so a
//! stored row that breaks a rule is an error, never a definition.

use duckdb::{params, Connection, OptionalExt};
use tumult_core::slo::SloDefinition;

use crate::error::StoreError;
use crate::ict::input_hash;
use crate::sql;
use crate::store::with_tx;
use crate::{Reader, Writer};

/// Where an SLO stands. Each status an SLO takes is a version of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SloStatus {
    /// Saved, and not approved yet.
    Draft,
    /// Approved for use.
    Active,
    /// No longer in use. Its versions stay.
    Retired,
}

/// Every status, in the order of a lifecycle.
const STATUSES: [SloStatus; 3] = [SloStatus::Draft, SloStatus::Active, SloStatus::Retired];

impl SloStatus {
    /// The status as the lake stores it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }

    /// The status the lake stores as `text`, or `None` for a text it does
    /// not know.
    fn stored(text: &str) -> Option<Self> {
        STATUSES.into_iter().find(|status| status.as_str() == text)
    }
}

/// One version of an SLO as the lake keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSlo {
    pub definition: SloDefinition,
    /// The number of the version: 1 for the first save of the SLO.
    pub version: i64,
    pub status: SloStatus,
    /// Who saved the version.
    pub created_by: String,
    /// When the version was saved, in nanoseconds since the Unix epoch.
    pub created_at_ns: i64,
}

/// The newest version of an SLO: its number, its content hash and its
/// status as stored.
type Newest = (i64, String, String);

/// The newest version of the SLO `slo_id`, or `None` when the lake keeps
/// none.
fn newest_version(conn: &Connection, slo_id: &str) -> Result<Option<Newest>, StoreError> {
    Ok(conn
        .query_row(sql::slo::NEWEST_VERSION, params![slo_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?)
}

impl Writer {
    /// Keep `slo` with `status` as a new version of its SLO, saved by
    /// `author` at `now_ns`, and return the number of the version. When the
    /// newest version holds the same SLO with the same status, add none and
    /// return its number. An SLO that goes back to the content of an older
    /// version is a new version.
    ///
    /// # Errors
    /// Returns an error if the SLO cannot be written as JSON, or a
    /// statement fails (the transaction is rolled back).
    pub fn save_slo(
        &self,
        slo: &SloDefinition,
        status: SloStatus,
        author: &str,
        now_ns: i64,
    ) -> Result<i64, StoreError> {
        let spec_json = serde_json::to_string(slo)?;
        let hash = input_hash(&spec_json);
        with_tx(&self.conn, || {
            let newest = newest_version(&self.conn, slo.id())?;
            let unchanged = |(_, kept_hash, kept_status): &&Newest| {
                *kept_hash == hash && kept_status == status.as_str()
            };
            if let Some((version, _, _)) = newest.as_ref().filter(unchanged) {
                return Ok(*version);
            }
            let version = newest.map_or(1, |(version, _, _)| version + 1);
            self.conn.execute(
                sql::slo::INSERT_VERSION,
                params![
                    slo.id(),
                    version,
                    status.as_str(),
                    spec_json,
                    hash,
                    author,
                    now_ns
                ],
            )?;
            Ok(version)
        })
    }
}

/// A row of `slo_definitions` as it is stored, before it is checked.
struct Row {
    version: i64,
    status: String,
    spec_json: String,
    created_by: String,
    created_at_ns: i64,
}

/// Check the stored row of a version of the SLO `slo_id` again: its status
/// and its definition.
fn checked(slo_id: &str, row: Row) -> Result<StoredSlo, StoreError> {
    let refused =
        |why: String| StoreError::Internal(format!("SLO {slo_id} version {}: {why}", row.version));
    let status = SloStatus::stored(&row.status)
        .ok_or_else(|| refused(format!("unknown status {}", row.status)))?;
    let definition = serde_json::from_str(&row.spec_json).map_err(|e| refused(e.to_string()))?;
    Ok(StoredSlo {
        definition,
        version: row.version,
        status,
        created_by: row.created_by,
        created_at_ns: row.created_at_ns,
    })
}

impl Reader {
    /// Every version of the SLO `slo_id`, oldest first; empty when the lake
    /// keeps none.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read, or a version holds a
    /// definition that is no valid SLO or a status the lake does not know.
    pub fn slo_versions(&self, slo_id: &str) -> Result<Vec<StoredSlo>, StoreError> {
        let mut stmt = self.conn.prepare(sql::slo::VERSIONS)?;
        let rows = stmt.query_map(params![slo_id], |row| {
            Ok(Row {
                version: row.get(0)?,
                status: row.get(1)?,
                spec_json: row.get(2)?,
                created_by: row.get(3)?,
                created_at_ns: row.get(4)?,
            })
        })?;
        rows.map(|row| checked(slo_id, row?)).collect()
    }

    /// The newest version of every SLO the lake keeps, by id.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read, or a version holds a
    /// definition that is no valid SLO or a status the lake does not know.
    pub fn current_slos(&self) -> Result<Vec<StoredSlo>, StoreError> {
        let mut stmt = self.conn.prepare(sql::slo::CURRENT)?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Row {
                    version: row.get(1)?,
                    status: row.get(2)?,
                    spec_json: row.get(3)?,
                    created_by: row.get(4)?,
                    created_at_ns: row.get(5)?,
                },
            ))
        })?;
        rows.map(|row| {
            let (slo_id, row) = row?;
            checked(&slo_id, row)
        })
        .collect()
    }
}
