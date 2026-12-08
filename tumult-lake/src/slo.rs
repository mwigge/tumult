//! The service level objectives a team defines (schema v29).
//!
//! The lake keeps every version of each SLO in `slo_definitions`. A save
//! that changes the SLO or its status adds a version, numbered from 1 for
//! each SLO; a save that changes neither adds none, so a retry keeps one
//! version. A stored day or run names the version it was judged by. A
//! definition read back is checked again as an SLO ([`SloDefinition`]), so a
//! stored row that breaks a rule is an error, never a definition.
//!
//! The activation rule:
//!
//! | Request | From a draft | From an active SLO | From a retired SLO |
//! |---|---|---|---|
//! | Save the same SLO | keep | keep | a draft version |
//! | Save a changed SLO | a draft version | a draft version | a draft version |
//! | Activate | an active version | keep | refused |
//! | Retire | a retired version | a retired version | keep |
//!
//! An activation needs a person other than the one who saved the draft
//! ([`Approval::SecondPerson`]), unless sign-in is off. The newest version
//! is the SLO: the day job counts it while it is a draft or active, a run
//! may name it then, and only an active version counts for DORA.

use duckdb::{params, Connection, OptionalExt};
use serde::{Deserialize, Serialize};
use tumult_core::slo::SloDefinition;

use crate::error::{Refusal, StoreError};
use crate::ict::input_hash;
use crate::sql;
use crate::store::with_tx;
use crate::{Reader, Writer};

/// Where an SLO stands. Each status an SLO takes is a version of it. In
/// JSON it is the word the lake stores, such as `"active"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// What a save or a decision did to an SLO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SloSaved {
    /// The newest version after the request.
    pub version: i64,
    /// The status of that version.
    pub status: SloStatus,
    /// Whether the request added the version.
    pub added: bool,
}

/// Who may activate a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// A person other than the one who saved the draft.
    SecondPerson,
    /// Anyone: sign-in is off, so one open identity saves and approves.
    Open,
}

/// What a request does to the newest version of an SLO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Leave it as it is: it already is what the request asks for.
    Keep,
    /// Add a version with this status.
    Add(SloStatus),
}

/// The step a save takes: `newest` is the status of the newest version and
/// whether it holds the same SLO. A save never turns an active SLO that it
/// does not change back into a draft.
fn on_save(newest: Option<(SloStatus, bool)>) -> Step {
    match newest {
        Some((SloStatus::Draft | SloStatus::Active, true)) => Step::Keep,
        _ => Step::Add(SloStatus::Draft),
    }
}

/// The step an activation of the SLO `slo_id` takes from `status`.
fn on_activate(slo_id: &str, status: SloStatus) -> Result<Step, StoreError> {
    match status {
        SloStatus::Draft => Ok(Step::Add(SloStatus::Active)),
        SloStatus::Active => Ok(Step::Keep),
        SloStatus::Retired => Err(StoreError::Refused {
            reason: Refusal::SloRetired {
                slo_id: slo_id.to_string(),
            },
        }),
    }
}

/// The step a retirement takes from `status`.
fn on_retire(status: SloStatus) -> Step {
    match status {
        SloStatus::Retired => Step::Keep,
        SloStatus::Draft | SloStatus::Active => Step::Add(SloStatus::Retired),
    }
}

/// The newest version of the SLO `slo_id` as it is stored, or `None` when
/// the lake keeps none.
fn newest_row(conn: &Connection, slo_id: &str) -> Result<Option<Row>, StoreError> {
    let mut stmt = conn.prepare(sql::slo::VERSIONS)?;
    let rows = stmt.query_map(params![slo_id], Row::read)?;
    let mut newest = None;
    for row in rows {
        newest = Some(row?);
    }
    Ok(newest)
}

/// Take `step` on the SLO `slo_id`, whose newest version is `newest` with
/// `status`: keep it, or add the next version with `spec_json`, saved by
/// `author` at `now_ns`.
fn take(
    conn: &Connection,
    slo_id: &str,
    newest: Option<(i64, SloStatus)>,
    step: Step,
    (spec_json, author, now_ns): (&str, &str, i64),
) -> Result<SloSaved, StoreError> {
    let (version, status) = newest.unwrap_or((0, SloStatus::Draft));
    let Step::Add(to) = step else {
        return Ok(SloSaved {
            version,
            status,
            added: false,
        });
    };
    conn.execute(
        sql::slo::INSERT_VERSION,
        params![
            slo_id,
            version + 1,
            to.as_str(),
            spec_json,
            input_hash(spec_json),
            author,
            now_ns
        ],
    )?;
    Ok(SloSaved {
        version: version + 1,
        status: to,
        added: true,
    })
}

impl Writer {
    /// The newest version of the SLO `slo_id`, read on the writer, so that a
    /// request can look at it before it changes it.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read, or the version holds a
    /// definition that is no valid SLO or a status the lake does not know.
    pub fn newest_slo(&self, slo_id: &str) -> Result<Option<StoredSlo>, StoreError> {
        newest_row(&self.conn, slo_id)?
            .map(|row| checked(slo_id, row))
            .transpose()
    }

    /// Save `slo` as a draft by `author` at `now_ns`: the first step of the
    /// activation rule. A save that changes the SLO adds a draft version, and
    /// so does a save of a retired SLO. A save that changes neither a draft
    /// nor an active SLO adds none: an active SLO stays active.
    ///
    /// # Errors
    /// Returns an error if the SLO cannot be written as JSON, the newest
    /// version holds a status the lake does not know, or a statement fails
    /// (the transaction is rolled back).
    pub fn save_slo_draft(
        &self,
        slo: &SloDefinition,
        author: &str,
        now_ns: i64,
    ) -> Result<SloSaved, StoreError> {
        let spec_json = serde_json::to_string(slo)?;
        with_tx(&self.conn, || {
            let newest = newest_row(&self.conn, slo.id())?
                .map(|row| Ok::<_, StoreError>((status_of(slo.id(), &row)?, row)))
                .transpose()?;
            let step = on_save(
                newest
                    .as_ref()
                    .map(|(status, row)| (*status, row.spec_json == spec_json)),
            );
            let newest = newest.map(|(status, row)| (row.version, status));
            take(
                &self.conn,
                slo.id(),
                newest,
                step,
                (&spec_json, author, now_ns),
            )
        })
    }

    /// Activate the newest version of the SLO `slo_id`, by `by` at `now_ns`:
    /// a draft becomes active as a new version with the same definition. An
    /// active SLO stays as it is. With [`Approval::SecondPerson`], the
    /// person who saved the draft may not activate it.
    ///
    /// # Errors
    /// `NotFound` when the lake keeps no SLO `slo_id`; `Refused` when the
    /// SLO is retired, or `by` saved the draft; any error of a statement
    /// (the transaction is rolled back).
    pub fn activate_slo(
        &self,
        slo_id: &str,
        by: &str,
        approval: Approval,
        now_ns: i64,
    ) -> Result<SloSaved, StoreError> {
        self.decide_slo(slo_id, (by, now_ns), |row, status| {
            let step = on_activate(slo_id, status)?;
            let own = approval == Approval::SecondPerson && row.created_by == by;
            if step != Step::Keep && own {
                return Err(StoreError::Refused {
                    reason: Refusal::SloSavedBy {
                        approver: by.to_string(),
                        slo_id: slo_id.to_string(),
                    },
                });
            }
            Ok(step)
        })
    }

    /// Retire the newest version of the SLO `slo_id`, by `by` at `now_ns`:
    /// a draft or an active SLO gets a retired version with the same
    /// definition. A retired SLO stays as it is.
    ///
    /// # Errors
    /// `NotFound` when the lake keeps no SLO `slo_id`; any error of a
    /// statement (the transaction is rolled back).
    pub fn retire_slo(&self, slo_id: &str, by: &str, now_ns: i64) -> Result<SloSaved, StoreError> {
        self.decide_slo(slo_id, (by, now_ns), |_, status| Ok(on_retire(status)))
    }

    /// Take the step `decide` picks from the newest version of the SLO
    /// `slo_id`; a version it adds keeps the same definition.
    fn decide_slo(
        &self,
        slo_id: &str,
        (by, now_ns): (&str, i64),
        decide: impl FnOnce(&Row, SloStatus) -> Result<Step, StoreError>,
    ) -> Result<SloSaved, StoreError> {
        with_tx(&self.conn, || {
            let row = newest_row(&self.conn, slo_id)?
                .ok_or_else(|| StoreError::NotFound(format!("no SLO {slo_id}")))?;
            let status = status_of(slo_id, &row)?;
            let step = decide(&row, status)?;
            take(
                &self.conn,
                slo_id,
                Some((row.version, status)),
                step,
                (&row.spec_json, by, now_ns),
            )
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

impl Row {
    /// A row of the statement `VERSIONS`.
    fn read(row: &duckdb::Row<'_>) -> duckdb::Result<Self> {
        Ok(Self {
            version: row.get(0)?,
            status: row.get(1)?,
            spec_json: row.get(2)?,
            created_by: row.get(3)?,
            created_at_ns: row.get(4)?,
        })
    }
}

/// Why the row `row` of the SLO `slo_id` is no version the lake can read.
fn unreadable(slo_id: &str, row: &Row, why: &str) -> StoreError {
    StoreError::Internal(format!("SLO {slo_id} version {}: {why}", row.version))
}

/// The status of the stored row `row` of the SLO `slo_id`.
fn status_of(slo_id: &str, row: &Row) -> Result<SloStatus, StoreError> {
    SloStatus::stored(&row.status)
        .ok_or_else(|| unreadable(slo_id, row, &format!("unknown status {}", row.status)))
}

/// Check the stored row of a version of the SLO `slo_id` again: its status
/// and its definition.
fn checked(slo_id: &str, row: Row) -> Result<StoredSlo, StoreError> {
    let status = status_of(slo_id, &row)?;
    let definition = serde_json::from_str(&row.spec_json)
        .map_err(|e| unreadable(slo_id, &row, &e.to_string()))?;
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
        let rows = stmt.query_map(params![slo_id], Row::read)?;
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
