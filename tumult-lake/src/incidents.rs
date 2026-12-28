//! The incidents a financial entity imports (schema v30, DORA gap G8):
//! each import of a file of `tumult.incidents/v1`, each report of an
//! incident as a version, and the links of each incident. No import or
//! version is changed or deleted. A person may add a link to a kept
//! incident or remove one. An import that brings a version or a link the
//! lake keeps already adds nothing for it, so an import can be sent again.
//! Since v33 a version keeps whether its file gives the time the report was
//! sent (`submitted_at_given`).

use chrono::NaiveDate;
use duckdb::params;
use tumult_core::compliance::incidents::{
    records_from_json, records_to_json, Fields, Incident, IncidentFile, LinkKind, Period, Record,
    Report, SourceFormat, Stage,
};

use crate::error::StoreError;
use crate::sql;
use crate::store::with_tx;
use crate::{Reader, Writer};

/// Where a version came from: a report to a competent authority under
/// the ITS. The incidents of a tool have the kind of the tool
/// (`tool_incidents.rs`).
const SOURCE: &str = "dora-its";

/// How the lake writes a day as text.
const DAY_FORMAT: &str = "%Y-%m-%d";

/// One import of a file, apart from what the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentImport {
    /// The id the caller gives the import.
    pub import_id: String,
    pub source_format: SourceFormat,
    /// The SHA-256 of the file, in lower-case hex.
    pub file_sha256: String,
    /// Who imported the file.
    pub imported_by: String,
    pub imported_at_ns: i64,
}

/// What an import did with one incident of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentOutcome {
    /// The lake kept no version of the incident before.
    Created,
    /// The import added a version or a link to a kept incident.
    Updated,
    /// The lake kept every version and link of the incident already.
    Duplicate,
}

/// What a person's change of a link of an incident did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkChange {
    /// The lake keeps no version of the incident: nothing changed.
    NoIncident,
    /// The link was added, or removed.
    Changed,
    /// The lake kept the link already, or kept no such link to remove.
    Unchanged,
}

/// One incident of an import and what the import did with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedIncident {
    /// Field 2.1 of the incident.
    pub reference: String,
    pub outcome: IncidentOutcome,
}

/// One row of `incident_imports`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImport {
    pub import: IncidentImport,
    pub period: Period,
    /// How many incidents the file held.
    pub incident_count: u64,
}

/// One row of `incident_versions`: one report of an incident.
#[derive(Debug, Clone, PartialEq)]
pub struct IncidentVersion {
    /// Field 2.1 of the incident.
    pub reference: String,
    /// Field 3.1 of the report, the reference of the competent authority.
    pub authority_reference: Option<String>,
    pub report: Report,
    /// The SHA-256 of the JSON of the report, in lower-case hex.
    pub content_sha256: String,
    /// Where the report came from: `dora-its`, a report to an authority.
    pub source: String,
    pub import_id: String,
    /// When the lake stored the version: the time of its import.
    pub recorded_at_ns: i64,
}

/// One row of `incident_links`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentLink {
    /// Field 2.1 of the incident.
    pub reference: String,
    pub kind: LinkKind,
    pub target: String,
    pub added_by: String,
    pub added_at_ns: i64,
    /// The import that added the link, if one did.
    pub import_id: Option<String>,
}

/// One row of the view `incident_latest`: an incident as its newest
/// versions give it.
#[derive(Debug, Clone, PartialEq)]
pub struct LatestIncident {
    /// Field 2.1 of the incident.
    pub reference: String,
    /// The stage of the newest version.
    pub stage: Stage,
    /// False once the incident was reclassified as non-major.
    pub major: bool,
    /// When the newest version was submitted.
    pub submitted_at_ns: i64,
    /// How many versions the lake keeps.
    pub versions: u64,
    /// Each field from the newest version that has it.
    pub fields: Fields,
    /// The records of the newest version that has any.
    pub records: Vec<Record>,
}

/// A stored row that this build cannot read.
fn unreadable(what: &str, cause: impl std::fmt::Display) -> StoreError {
    StoreError::Internal(format!("stored incident {what}: {cause}"))
}

/// A count the lake keeps as a BIGINT, which is never below 0.
fn count(stored: i64) -> u64 {
    u64::try_from(stored).unwrap_or_default()
}

impl Writer {
    /// Keep an import of `file`: the import, then each version and link
    /// the lake does not keep yet, in one transaction.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn record_incident_import(
        &self,
        import: &IncidentImport,
        file: &IncidentFile,
    ) -> Result<Vec<ImportedIncident>, StoreError> {
        with_tx(&self.conn, || {
            self.conn.execute(
                sql::incidents::INSERT_IMPORT,
                params![
                    import.import_id,
                    file.lei,
                    import.source_format.as_str(),
                    import.file_sha256,
                    file.period.from.format(DAY_FORMAT).to_string(),
                    file.period.to.format(DAY_FORMAT).to_string(),
                    import.imported_by,
                    import.imported_at_ns,
                    i64::try_from(file.incidents.len()).unwrap_or(i64::MAX)
                ],
            )?;
            file.incidents
                .iter()
                .map(|incident| self.put_incident(import, &file.lei, incident))
                .collect()
        })
    }

    fn put_incident(
        &self,
        import: &IncidentImport,
        lei: &str,
        incident: &Incident,
    ) -> Result<ImportedIncident, StoreError> {
        let reference = incident.reference.as_str();
        let known = self.incident_kept(lei, reference)?;
        let mut added = false;
        for report in &incident.reports {
            added |= self.put_version(import, lei, reference, report)?;
        }
        for (kind, target) in incident.links.iter() {
            let link = IncidentLink {
                reference: reference.to_string(),
                kind,
                target: target.to_string(),
                added_by: import.imported_by.clone(),
                added_at_ns: import.imported_at_ns,
                import_id: Some(import.import_id.clone()),
            };
            added |= self.put_link(lei, &link)?;
        }
        Ok(ImportedIncident {
            reference: reference.to_string(),
            outcome: outcome(known, added),
        })
    }

    /// Whether the lake keeps a version of the incident `reference` of
    /// `lei`.
    fn incident_kept(&self, lei: &str, reference: &str) -> Result<bool, StoreError> {
        let kept = self.conn.query_row(
            sql::incidents::INCIDENT_KEPT,
            params![lei, reference],
            |row| row.get(0),
        )?;
        Ok(kept)
    }

    /// Add `link`, which a person gives, to the kept incident of `lei` it
    /// names, unless the lake keeps that link already.
    ///
    /// # Errors
    /// Returns an error if a statement fails.
    pub fn add_incident_link(
        &self,
        lei: &str,
        link: &IncidentLink,
    ) -> Result<LinkChange, StoreError> {
        if !self.incident_kept(lei, &link.reference)? {
            return Ok(LinkChange::NoIncident);
        }
        Ok(link_change(self.put_link(lei, link)?))
    }

    /// Remove the link of the kept incident `reference` of `lei` to
    /// `target`, of the kind `kind`.
    ///
    /// # Errors
    /// Returns an error if a statement fails.
    pub fn remove_incident_link(
        &self,
        lei: &str,
        reference: &str,
        kind: LinkKind,
        target: &str,
    ) -> Result<LinkChange, StoreError> {
        if !self.incident_kept(lei, reference)? {
            return Ok(LinkChange::NoIncident);
        }
        let removed = self.conn.execute(
            sql::incidents::DELETE_LINK,
            params![lei, reference, kind.as_str(), target],
        )?;
        Ok(link_change(removed > 0))
    }

    /// Keep `report` as a version, unless the lake keeps it already.
    /// Returns whether it was added.
    fn put_version(
        &self,
        import: &IncidentImport,
        lei: &str,
        reference: &str,
        report: &Report,
    ) -> Result<bool, StoreError> {
        let content_sha256 = crate::input_hash(&report.to_json().to_string());
        let stage = report.stage.as_str();
        let kept: bool = self.conn.query_row(
            sql::incidents::VERSION_KEPT,
            params![lei, reference, stage, content_sha256],
            |row| row.get(0),
        )?;
        if kept {
            return Ok(false);
        }
        self.conn.execute(
            sql::incidents::INSERT_VERSION,
            params![
                lei,
                reference,
                report.fields.authority_reference(),
                stage,
                report.submitted_at_ns,
                content_sha256,
                report.fields.to_json().to_string(),
                records_to_json(&report.records).to_string(),
                SOURCE,
                import.import_id,
                import.imported_at_ns,
                report.time_given
            ],
        )?;
        Ok(true)
    }

    /// Keep a link of an incident of `lei`, unless the lake keeps it
    /// already. Returns whether it was added.
    pub(crate) fn put_link(&self, lei: &str, link: &IncidentLink) -> Result<bool, StoreError> {
        let kind = link.kind.as_str();
        let kept: bool = self.conn.query_row(
            sql::incidents::LINK_KEPT,
            params![lei, link.reference, kind, link.target],
            |row| row.get(0),
        )?;
        if kept {
            return Ok(false);
        }
        self.conn.execute(
            sql::incidents::INSERT_LINK,
            params![
                lei,
                link.reference,
                kind,
                link.target,
                link.added_by,
                link.added_at_ns,
                link.import_id
            ],
        )?;
        Ok(true)
    }
}

/// What an import did with an incident the lake kept before or not, and
/// to which it added a version or a link or not.
fn outcome(known: bool, added: bool) -> IncidentOutcome {
    if !known {
        return IncidentOutcome::Created;
    }
    if added {
        return IncidentOutcome::Updated;
    }
    IncidentOutcome::Duplicate
}

/// What a change of a link of a kept incident did, as it changed a row or
/// not.
fn link_change(changed: bool) -> LinkChange {
    if changed {
        return LinkChange::Changed;
    }
    LinkChange::Unchanged
}

/// A row of `incident_imports` as the lake gives it.
struct ImportRow {
    import_id: String,
    source_format: String,
    file_sha256: String,
    period_from: String,
    period_to: String,
    imported_by: String,
    imported_at_ns: i64,
    incident_count: i64,
}

/// A row of `incident_versions` as the lake gives it.
struct VersionRow {
    reference: String,
    authority_reference: Option<String>,
    stage: String,
    submitted_at_ns: i64,
    content_sha256: String,
    fields_json: String,
    records_json: String,
    source: String,
    import_id: String,
    recorded_at_ns: i64,
    time_given: bool,
}

/// A row of `incident_links` as the lake gives it.
struct LinkRow {
    reference: String,
    kind: String,
    target: String,
    added_by: String,
    added_at_ns: i64,
    import_id: Option<String>,
}

/// A row of `incident_latest` as the lake gives it.
struct LatestRow {
    reference: String,
    stage: String,
    major: bool,
    submitted_at_ns: i64,
    versions: i64,
    fields_json: String,
    records_json: String,
}

impl Reader {
    /// The imports of the legal entity `lei`, oldest first.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn incident_imports(&self, lei: &str) -> Result<Vec<StoredImport>, StoreError> {
        let mut stmt = self.conn.prepare(sql::incidents::IMPORTS)?;
        let rows = stmt.query_map(params![lei], |row| {
            Ok(ImportRow {
                import_id: row.get(0)?,
                source_format: row.get(1)?,
                file_sha256: row.get(2)?,
                period_from: row.get(3)?,
                period_to: row.get(4)?,
                imported_by: row.get(5)?,
                imported_at_ns: row.get(6)?,
                incident_count: row.get(7)?,
            })
        })?;
        rows.map(|row| stored_import(row?)).collect()
    }

    /// The versions of the incidents of `lei`, by incident, then in the
    /// order they were submitted and stored.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn incident_versions(&self, lei: &str) -> Result<Vec<IncidentVersion>, StoreError> {
        let mut stmt = self.conn.prepare(sql::incidents::VERSIONS)?;
        let rows = stmt.query_map(params![lei], |row| {
            Ok(VersionRow {
                reference: row.get(0)?,
                authority_reference: row.get(1)?,
                stage: row.get(2)?,
                submitted_at_ns: row.get(3)?,
                content_sha256: row.get(4)?,
                fields_json: row.get(5)?,
                records_json: row.get(6)?,
                source: row.get(7)?,
                import_id: row.get(8)?,
                recorded_at_ns: row.get(9)?,
                time_given: row.get(10)?,
            })
        })?;
        rows.map(|row| version(lei, row?)).collect()
    }

    /// The links of the incidents of `lei`, by incident, then in the order
    /// they were added.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn incident_links(&self, lei: &str) -> Result<Vec<IncidentLink>, StoreError> {
        let mut stmt = self.conn.prepare(sql::incidents::LINKS)?;
        let rows = stmt.query_map(params![lei], |row| {
            Ok(LinkRow {
                reference: row.get(0)?,
                kind: row.get(1)?,
                target: row.get(2)?,
                added_by: row.get(3)?,
                added_at_ns: row.get(4)?,
                import_id: row.get(5)?,
            })
        })?;
        rows.map(|row| link(lei, row?)).collect()
    }

    /// The newest version of each incident of `lei`, by reference.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn latest_incidents(&self, lei: &str) -> Result<Vec<LatestIncident>, StoreError> {
        let mut stmt = self.conn.prepare(sql::incidents::LATEST)?;
        let rows = stmt.query_map(params![lei], |row| {
            Ok(LatestRow {
                reference: row.get(0)?,
                stage: row.get(1)?,
                major: row.get(2)?,
                submitted_at_ns: row.get(3)?,
                versions: row.get(4)?,
                fields_json: row.get(5)?,
                records_json: row.get(6)?,
            })
        })?;
        rows.map(|row| latest(lei, row?)).collect()
    }
}

fn stored_import(row: ImportRow) -> Result<StoredImport, StoreError> {
    let what = format!("import {}", row.import_id);
    let source_format = SourceFormat::parse(&row.source_format).ok_or_else(|| {
        unreadable(
            &what,
            format!("unknown source format '{}'", row.source_format),
        )
    })?;
    let period = Period {
        from: day(&what, &row.period_from)?,
        to: day(&what, &row.period_to)?,
    };
    Ok(StoredImport {
        import: IncidentImport {
            import_id: row.import_id,
            source_format,
            file_sha256: row.file_sha256,
            imported_by: row.imported_by,
            imported_at_ns: row.imported_at_ns,
        },
        period,
        incident_count: count(row.incident_count),
    })
}

fn day(what: &str, text: &str) -> Result<NaiveDate, StoreError> {
    NaiveDate::parse_from_str(text, DAY_FORMAT).map_err(|cause| unreadable(what, cause))
}

/// The stage named `name`, or an error naming the incident.
fn stage(what: &str, name: &str) -> Result<Stage, StoreError> {
    Stage::parse(name).ok_or_else(|| unreadable(what, format!("unknown stage '{name}'")))
}

fn version(lei: &str, row: VersionRow) -> Result<IncidentVersion, StoreError> {
    let what = format!("{} of {lei}", row.reference);
    let report = Report {
        stage: stage(&what, &row.stage)?,
        submitted_at_ns: row.submitted_at_ns,
        time_given: row.time_given,
        fields: Fields::from_json(&row.fields_json).map_err(|cause| unreadable(&what, cause))?,
        records: records_from_json(&row.records_json).map_err(|cause| unreadable(&what, cause))?,
    };
    Ok(IncidentVersion {
        reference: row.reference,
        authority_reference: row.authority_reference,
        report,
        content_sha256: row.content_sha256,
        source: row.source,
        import_id: row.import_id,
        recorded_at_ns: row.recorded_at_ns,
    })
}

fn link(lei: &str, row: LinkRow) -> Result<IncidentLink, StoreError> {
    let kind = LinkKind::parse(&row.kind).ok_or_else(|| {
        unreadable(
            &format!("{} of {lei}", row.reference),
            format!("unknown kind of link '{}'", row.kind),
        )
    })?;
    Ok(IncidentLink {
        reference: row.reference,
        kind,
        target: row.target,
        added_by: row.added_by,
        added_at_ns: row.added_at_ns,
        import_id: row.import_id,
    })
}

fn latest(lei: &str, row: LatestRow) -> Result<LatestIncident, StoreError> {
    let what = format!("{} of {lei}", row.reference);
    Ok(LatestIncident {
        stage: stage(&what, &row.stage)?,
        major: row.major,
        submitted_at_ns: row.submitted_at_ns,
        versions: count(row.versions),
        fields: Fields::from_json(&row.fields_json).map_err(|cause| unreadable(&what, cause))?,
        records: records_from_json(&row.records_json).map_err(|cause| unreadable(&what, cause))?,
        reference: row.reference,
    })
}
