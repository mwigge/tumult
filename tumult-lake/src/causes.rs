//! What a person confirmed of the text about an incident (schema v41), such
//! as a post-mortem: which symptoms it had. The text itself is not kept,
//! only the words of the table of symptoms that it held and its digest. A
//! cause counts from the moment a person confirms it, and that person or
//! another can take it back.

use duckdb::params;

use crate::error::StoreError;
use crate::sql::causes as statements;
use crate::sql::incidents::INCIDENT_KEPT;
use crate::{connector_of, Reader, Writer};

/// One confirmed cause: a row of `incident_causes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentCause {
    /// Field 2.1 of the incident.
    pub reference: String,
    /// The name of the symptom.
    pub symptom: String,
    /// The words of the table that the text held; none when the person named
    /// the symptom without a text.
    pub words: Vec<String>,
    /// The SHA-256 of the text, in lower-case hex. The lake keeps none for an
    /// incident of a tool.
    pub text_sha256: Option<String>,
    /// Who confirmed it.
    pub confirmed_by: String,
    pub confirmed_at_ns: i64,
}

/// What a change of a cause did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CauseChange {
    /// The lake keeps no such incident: nothing changed.
    NoIncident,
    /// The cause was added, or taken back.
    Changed,
    /// The incident had it already, or had none to take back.
    Unchanged,
}

impl CauseChange {
    fn of(changed: bool) -> Self {
        if changed {
            return Self::Changed;
        }
        Self::Unchanged
    }
}

impl Writer {
    /// Keep `cause` of an incident of `lei`, unless the incident has that
    /// symptom already. Of an incident of a tool it keeps no digest of the
    /// text: SQL of a caller reads the causes, and a digest lets somebody try
    /// a guess of a short text that only some may read.
    ///
    /// # Errors
    /// Returns an error if a statement fails.
    pub fn confirm_cause(
        &self,
        lei: &str,
        cause: &IncidentCause,
    ) -> Result<CauseChange, StoreError> {
        let incident = params![lei, cause.reference];
        if !self.holds(INCIDENT_KEPT, incident)? {
            return Ok(CauseChange::NoIncident);
        }
        let this = params![lei, cause.reference, cause.symptom];
        if self.holds(statements::CAUSE_KEPT, this)? {
            return Ok(CauseChange::Unchanged);
        }
        let text_sha256 = match connector_of(lei) {
            Some(_) => None,
            None => cause.text_sha256.as_deref(),
        };
        self.conn.execute(
            statements::INSERT_CAUSE,
            params![
                lei,
                cause.reference,
                cause.symptom,
                serde_json::to_string(&cause.words)?,
                text_sha256,
                cause.confirmed_by,
                cause.confirmed_at_ns,
            ],
        )?;
        Ok(CauseChange::Changed)
    }

    /// Take the cause `symptom` of the incident `reference` of `lei` back.
    ///
    /// # Errors
    /// Returns an error if a statement fails.
    pub fn withdraw_cause(
        &self,
        lei: &str,
        reference: &str,
        symptom: &str,
    ) -> Result<CauseChange, StoreError> {
        if !self.holds(INCIDENT_KEPT, params![lei, reference])? {
            return Ok(CauseChange::NoIncident);
        }
        let this = params![lei, reference, symptom];
        let removed = self.conn.execute(statements::DELETE_CAUSE, this)?;
        Ok(CauseChange::of(removed > 0))
    }

    /// The one answer, true or false, of `question`.
    fn holds(&self, question: &str, params: impl duckdb::Params) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(question, params, |row| row.get(0))?)
    }
}

impl Reader {
    /// The confirmed causes of the incident `reference` of `lei`, in the
    /// order they were confirmed.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn incident_causes(
        &self,
        lei: &str,
        reference: &str,
    ) -> Result<Vec<IncidentCause>, StoreError> {
        let mut stmt = self.conn.prepare(statements::CAUSES)?;
        let rows = stmt.query_map(params![lei, reference], |row| {
            let words: String = row.get(1)?;
            Ok((
                words,
                IncidentCause {
                    reference: reference.to_string(),
                    symptom: row.get(0)?,
                    words: Vec::new(),
                    text_sha256: row.get(2)?,
                    confirmed_by: row.get(3)?,
                    confirmed_at_ns: row.get(4)?,
                },
            ))
        })?;
        rows.map(|row| {
            let (words, cause) = row?;
            Ok(IncidentCause {
                words: serde_json::from_str(&words)?,
                ..cause
            })
        })
        .collect()
    }
}
