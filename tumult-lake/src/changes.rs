//! The changes of a service that a person or a CI job records (DORA gap
//! G19): `service_changes`, one row per recorded change, never changed or
//! removed. A change seen in telemetry is not copied here: the sightings
//! rollup keeps it. A later rule reads both to say when a critical or
//! important function needs a test after a change.

use duckdb::params;
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::sql;
use crate::{Reader, SqlParam, Writer};

/// Who or what recorded a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeSource {
    /// A CI job.
    Ci,
    /// A deploy tool.
    Deploy,
    /// A person.
    Manual,
    /// A webhook of another system.
    Webhook,
}

impl ChangeSource {
    /// The name the lake keeps it under.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ci => "ci",
            Self::Deploy => "deploy",
            Self::Manual => "manual",
            Self::Webhook => "webhook",
        }
    }
}

/// One recorded change of a service: a row of `service_changes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceChange {
    /// A UUID, unique by the way it is made.
    pub id: String,
    /// The `service.name` that changed.
    pub service: String,
    /// The environment it changed in; `None` when the change names none.
    pub environment: Option<String>,
    /// The `service.version` it runs since the change.
    pub version: String,
    /// The `service.version` it ran before, when the recorder knows it.
    pub previous_version: Option<String>,
    /// When the change went live, in unix nanoseconds.
    pub changed_at_ns: i64,
    /// Who or what recorded it.
    pub source: ChangeSource,
    /// A commit, a pull request or a ticket.
    pub reference: Option<String>,
    /// What the recorder declares: `Some(true)` substantive, `Some(false)`
    /// not, `None` when the house rule decides.
    pub substantive: Option<bool>,
    /// Who recorded the change.
    pub recorded_by: String,
    /// When it was recorded, in unix nanoseconds.
    pub recorded_at_ns: i64,
}

/// Which recorded changes a read lists. A field left empty keeps every
/// change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeFilter {
    /// The `service.name` of the changes.
    pub service: Option<String>,
    /// The environments to read. Empty: every environment, and the changes
    /// that name none.
    pub envs: Vec<String>,
    /// The first time of the window, in unix nanoseconds, included.
    pub from_ns: Option<i64>,
    /// The last time of the window, in unix nanoseconds, included.
    pub to_ns: Option<i64>,
}

impl ChangeFilter {
    /// The parameters of `sql::changes::CHANGES` before its limit.
    fn params(&self) -> [SqlParam; 4] {
        let envs = if self.envs.is_empty() {
            SqlParam::Null
        } else {
            SqlParam::text_list(&self.envs)
        };
        [
            self.service.clone().map_or(SqlParam::Null, SqlParam::Text),
            envs,
            self.from_ns.map_or(SqlParam::Null, SqlParam::Int),
            self.to_ns.map_or(SqlParam::Null, SqlParam::Int),
        ]
    }
}

impl Writer {
    /// Store `change` as a new row.
    ///
    /// # Errors
    /// Returns an error if the insert fails.
    pub fn record_service_change(&self, change: &ServiceChange) -> Result<(), StoreError> {
        self.conn.execute(
            sql::changes::INSERT_CHANGE,
            params![
                change.id,
                change.service,
                change.environment,
                change.version,
                change.previous_version,
                change.changed_at_ns,
                change.source.as_str(),
                change.reference,
                change.substantive,
                change.recorded_by,
                change.recorded_at_ns,
            ],
        )?;
        Ok(())
    }
}

impl Reader {
    /// The recorded changes `filter` keeps, at most `limit` of them: the
    /// change that went live last first, and of changes that went live at
    /// one time, the one recorded last.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn service_changes(
        &self,
        filter: &ChangeFilter,
        limit: u32,
    ) -> Result<Vec<ServiceChange>, StoreError> {
        let [service, envs, from, to] = filter.params();
        let rows = self.query_json_rows_bound(
            sql::changes::CHANGES,
            &[service, envs, from, to, SqlParam::Int(i64::from(limit))],
        )?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }
}
