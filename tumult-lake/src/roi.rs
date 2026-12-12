//! The register of information a financial entity imports (schema v32,
//! DORA gap G9): each import of an EBA report package or of its table
//! files, with the rows of the four templates Tumult reads. No row is
//! changed. The same file for the same legal entity again adds no row of a
//! template, so an import can be sent again: the lake keeps who sent it
//! again and when, under the id of the first import. An import is removed
//! with each of its rows.
//!
//! The rows keep the cells as the file gave them: the raw EBA codes, an
//! empty cell as `None`. The reader of the file (`tumult-compliance`)
//! types the dates and hours, checks the codes and drops or hashes the
//! personal data before a row comes here.

use chrono::NaiveDate;
use duckdb::{params, OptionalExt, Row};

use crate::error::StoreError;
use crate::sql;
use crate::store::with_tx;
use crate::{Reader, Writer};

/// How the lake writes a day as text.
const DAY_FORMAT: &str = "%Y-%m-%d";

/// One import of a file, apart from what the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoiImport {
    /// The id the caller gives the import.
    pub import_id: String,
    /// The name of the file, such as the name of the report package.
    pub file_name: String,
    /// The SHA-256 of the file, in lower-case hex.
    pub file_sha256: String,
    /// Who imported the file.
    pub imported_by: String,
    pub imported_at_ns: i64,
}

/// What a file of the register holds, as the reader of the file gives it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoiPackage {
    /// The legal entity the register is of: the `entityID` of the package.
    pub lei: String,
    /// `IND` (one entity) or `CON` (consolidated); `None` for a table file.
    pub scope: Option<String>,
    /// The reference date of the register: `refPeriod` of the package.
    pub ref_date: Option<NaiveDate>,
    /// The EBA module the package says it is made for, such as `dora/4.0`.
    pub module: Option<String>,
    /// `B_06.01`, the functions.
    pub functions: Vec<RoiFunction>,
    /// `B_05.01`, the ICT third-party service providers.
    pub providers: Vec<RoiProvider>,
    /// `B_02.02`, the ICT services that support each function.
    pub service_links: Vec<RoiServiceLink>,
    /// `B_07.01`, the assessment of each ICT service.
    pub assessments: Vec<RoiAssessment>,
    /// What the reader found and kept anyway, such as an unknown code.
    pub warnings: Vec<String>,
}

/// One row of `B_06.01`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoiFunction {
    /// The line of the row in its table file.
    pub line: u64,
    /// `c0010`, such as `F1`.
    pub code: Option<String>,
    /// `c0020`, an `eba_TA` code.
    pub activity: Option<String>,
    /// `c0030`
    pub name: Option<String>,
    /// `c0040`
    pub lei: Option<String>,
    /// `c0050`, an `eba_BT` code.
    pub criticality: Option<String>,
    /// `c0060`
    pub reasons: Option<String>,
    /// `c0070`
    pub assessed_on: Option<NaiveDate>,
    /// `c0080`, whole hours.
    pub rto_hours: Option<u32>,
    /// `c0090`, whole hours.
    pub rpo_hours: Option<u32>,
    /// `c0100`, an `eba_ZZ` code.
    pub impact: Option<String>,
    /// Whether the reader removed personal data from the row.
    pub redacted: bool,
}

/// One row of `B_05.01`, without the currency and the annual expense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoiProvider {
    /// The line of the row in its table file.
    pub line: u64,
    /// `c0010`
    pub code: Option<String>,
    /// `c0020`, an `eba_qCO` code.
    pub code_type: Option<String>,
    /// `c0030`
    pub other_code: Option<String>,
    /// `c0040`
    pub other_code_type: Option<String>,
    /// `c0050`
    pub legal_name: Option<String>,
    /// `c0060`
    pub latin_name: Option<String>,
    /// `c0070`, an `eba_CT` code.
    pub person_type: Option<String>,
    /// `c0080`, an `eba_GA` code.
    pub hq_country: Option<String>,
    /// `c0110`
    pub parent_code: Option<String>,
    /// `c0120`
    pub parent_code_type: Option<String>,
    /// Whether the reader removed personal data from the row.
    pub redacted: bool,
}

/// One row of `B_02.02`, without the notice periods and the governing law.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoiServiceLink {
    /// The line of the row in its table file.
    pub line: u64,
    /// `c0010`
    pub contract_ref: Option<String>,
    /// `c0020`
    pub entity_lei: Option<String>,
    /// `c0030`
    pub provider_code: Option<String>,
    /// `c0040`
    pub provider_code_type: Option<String>,
    /// `c0050`, the function code of `B_06.01`.
    pub function_code: Option<String>,
    /// `c0060`, an `eba_TA` code `S01` to `S19`.
    pub service_type: Option<String>,
    /// `c0070`
    pub starts_on: Option<NaiveDate>,
    /// `c0080`
    pub ends_on: Option<NaiveDate>,
    /// `c0090`
    pub termination_reason: Option<String>,
    /// `c0130`
    pub provision_country: Option<String>,
    /// `c0140`
    pub stores_data: Option<String>,
    /// `c0150`
    pub storage_country: Option<String>,
    /// `c0160`
    pub processing_country: Option<String>,
    /// `c0170`
    pub sensitiveness: Option<String>,
    /// `c0180`
    pub reliance: Option<String>,
    /// Whether the reader removed personal data from the row.
    pub redacted: bool,
}

/// One row of `B_07.01`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoiAssessment {
    /// The line of the row in its table file.
    pub line: u64,
    /// `c0010`
    pub contract_ref: Option<String>,
    /// `c0020`
    pub provider_code: Option<String>,
    /// `c0030`
    pub provider_code_type: Option<String>,
    /// `c0040`
    pub service_type: Option<String>,
    /// `c0050`
    pub substitutability: Option<String>,
    /// `c0060`
    pub substitutability_reason: Option<String>,
    /// `c0070`
    pub last_audit_on: Option<NaiveDate>,
    /// `c0080`
    pub exit_plan: Option<String>,
    /// `c0090`
    pub reintegration: Option<String>,
    /// `c0100`
    pub discontinuing_impact: Option<String>,
    /// `c0110`
    pub alternatives: Option<String>,
    /// `c0120`
    pub alternatives_text: Option<String>,
    /// Whether the reader removed personal data from the row.
    pub redacted: bool,
}

/// What an import did with a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoiImportOutcome {
    /// The lake keeps the import and its rows.
    Created,
    /// The lake kept the same file for the same legal entity already, as
    /// the import `import_id`. No row of a template was added; the lake
    /// keeps who sent the file again and when, under that id.
    Duplicate { import_id: String },
}

/// How many rows of each template an import keeps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoiCounts {
    pub functions: u64,
    pub providers: u64,
    pub service_links: u64,
    pub assessments: u64,
}

/// One row of `roi_imports`: one time a file was sent. A file sent again
/// has a row of its own, under the id of its first import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRoiImport {
    pub import: RoiImport,
    pub lei: String,
    pub scope: Option<String>,
    pub ref_date: Option<NaiveDate>,
    pub module: Option<String>,
    pub counts: RoiCounts,
    pub warnings: Vec<String>,
}

/// A stored row of `import_id` that this build cannot read.
fn unreadable(import_id: &str, cause: impl std::fmt::Display) -> StoreError {
    StoreError::Internal(format!("stored RoI import {import_id}: {cause}"))
}

/// A line as the lake keeps it, a BIGINT.
fn stored(line: u64) -> i64 {
    i64::try_from(line).unwrap_or(i64::MAX)
}

/// How many rows a list holds, as the lake keeps it, a BIGINT.
fn rows<T>(list: &[T]) -> i64 {
    i64::try_from(list.len()).unwrap_or(i64::MAX)
}

fn day_text(day: Option<NaiveDate>) -> Option<String> {
    day.map(|day| day.format(DAY_FORMAT).to_string())
}

fn hours_stored(hours: Option<u32>) -> Option<i64> {
    hours.map(i64::from)
}

impl Writer {
    /// Keep an import of `package`: the import, then each row, in one
    /// transaction. When the lake keeps an import of the same file for the
    /// same legal entity, no row of a template is added: the lake keeps the
    /// name of the file, who sent it and when, under the id of that import,
    /// and the answer names it.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn record_roi_import(
        &self,
        import: &RoiImport,
        package: &RoiPackage,
    ) -> Result<RoiImportOutcome, StoreError> {
        with_tx(&self.conn, || {
            let kept: Option<String> = self
                .conn
                .query_row(
                    sql::roi::IMPORT_KEPT,
                    params![package.lei, import.file_sha256],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(import_id) = kept {
                self.conn.execute(
                    sql::roi::INSERT_SENT_AGAIN,
                    params![
                        import.file_name,
                        import.imported_by,
                        import.imported_at_ns,
                        import_id
                    ],
                )?;
                return Ok(RoiImportOutcome::Duplicate { import_id });
            }
            self.put_roi_import(import, package)?;
            Ok(RoiImportOutcome::Created)
        })
    }

    /// Remove the import `import_id`, each time it was sent and each of its
    /// rows, in one transaction. Returns its legal entity, or `None` when
    /// the lake keeps no import of that id.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn remove_roi_import(&self, import_id: &str) -> Result<Option<String>, StoreError> {
        with_tx(&self.conn, || {
            let lei: Option<String> = self
                .conn
                .query_row(sql::roi::IMPORT_LEI, params![import_id], |row| row.get(0))
                .optional()?;
            let Some(lei) = lei else {
                return Ok(None);
            };
            for statement in [
                sql::roi::DELETE_FUNCTIONS,
                sql::roi::DELETE_PROVIDERS,
                sql::roi::DELETE_SERVICE_LINKS,
                sql::roi::DELETE_ASSESSMENTS,
                sql::roi::DELETE_IMPORT,
            ] {
                self.conn.execute(statement, params![import_id])?;
            }
            Ok(Some(lei))
        })
    }

    fn put_roi_import(&self, import: &RoiImport, package: &RoiPackage) -> Result<(), StoreError> {
        let warnings = serde_json::to_string(&package.warnings)
            .map_err(|e| StoreError::Internal(e.to_string()))?;
        self.conn.execute(
            sql::roi::INSERT_IMPORT,
            params![
                import.import_id,
                package.lei,
                package.scope,
                day_text(package.ref_date),
                package.module,
                import.file_name,
                import.file_sha256,
                import.imported_by,
                import.imported_at_ns,
                rows(&package.functions),
                rows(&package.providers),
                rows(&package.service_links),
                rows(&package.assessments),
                warnings
            ],
        )?;
        let id = import.import_id.as_str();
        package
            .functions
            .iter()
            .try_for_each(|row| self.put_roi_function(id, row))?;
        package
            .providers
            .iter()
            .try_for_each(|row| self.put_roi_provider(id, row))?;
        package
            .service_links
            .iter()
            .try_for_each(|row| self.put_roi_service_link(id, row))?;
        package
            .assessments
            .iter()
            .try_for_each(|row| self.put_roi_assessment(id, row))
    }

    fn put_roi_function(&self, import_id: &str, row: &RoiFunction) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::roi::INSERT_FUNCTION)?;
        stmt.execute(params![
            import_id,
            stored(row.line),
            row.code,
            row.activity,
            row.name,
            row.lei,
            row.criticality,
            row.reasons,
            day_text(row.assessed_on),
            hours_stored(row.rto_hours),
            hours_stored(row.rpo_hours),
            row.impact,
            row.redacted
        ])?;
        Ok(())
    }

    fn put_roi_provider(&self, import_id: &str, row: &RoiProvider) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::roi::INSERT_PROVIDER)?;
        stmt.execute(params![
            import_id,
            stored(row.line),
            row.code,
            row.code_type,
            row.other_code,
            row.other_code_type,
            row.legal_name,
            row.latin_name,
            row.person_type,
            row.hq_country,
            row.parent_code,
            row.parent_code_type,
            row.redacted
        ])?;
        Ok(())
    }

    fn put_roi_service_link(
        &self,
        import_id: &str,
        row: &RoiServiceLink,
    ) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::roi::INSERT_SERVICE_LINK)?;
        stmt.execute(params![
            import_id,
            stored(row.line),
            row.contract_ref,
            row.entity_lei,
            row.provider_code,
            row.provider_code_type,
            row.function_code,
            row.service_type,
            day_text(row.starts_on),
            day_text(row.ends_on),
            row.termination_reason,
            row.provision_country,
            row.stores_data,
            row.storage_country,
            row.processing_country,
            row.sensitiveness,
            row.reliance,
            row.redacted
        ])?;
        Ok(())
    }

    fn put_roi_assessment(&self, import_id: &str, row: &RoiAssessment) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::roi::INSERT_ASSESSMENT)?;
        stmt.execute(params![
            import_id,
            stored(row.line),
            row.contract_ref,
            row.provider_code,
            row.provider_code_type,
            row.service_type,
            row.substitutability,
            row.substitutability_reason,
            day_text(row.last_audit_on),
            row.exit_plan,
            row.reintegration,
            row.discontinuing_impact,
            row.alternatives,
            row.alternatives_text,
            row.redacted
        ])?;
        Ok(())
    }
}

/// A row of `roi_imports` as the lake gives it.
struct ImportRow {
    import_id: String,
    lei: String,
    scope: Option<String>,
    ref_date: Option<String>,
    module: Option<String>,
    file_name: String,
    file_sha256: String,
    imported_by: String,
    imported_at_ns: i64,
    counts: [i64; 4],
    warnings_json: String,
}

/// The cells of a row of a template table as the lake gives them: the
/// line, then the text cells by index.
type Cells = (i64, Vec<Option<String>>);

impl Reader {
    /// Each time a file was sent for the legal entity `lei`, or for every
    /// one, oldest first. A file sent again is there again, under the id
    /// of its first import, with who sent it and when.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn roi_imports(&self, lei: Option<&str>) -> Result<Vec<StoredRoiImport>, StoreError> {
        let mut stmt = self.conn.prepare(sql::roi::IMPORTS)?;
        let rows = stmt.query_map(params![lei], |row| {
            Ok(ImportRow {
                import_id: row.get(0)?,
                lei: row.get(1)?,
                scope: row.get(2)?,
                ref_date: row.get(3)?,
                module: row.get(4)?,
                file_name: row.get(5)?,
                file_sha256: row.get(6)?,
                imported_by: row.get(7)?,
                imported_at_ns: row.get(8)?,
                counts: [row.get(9)?, row.get(10)?, row.get(11)?, row.get(12)?],
                warnings_json: row.get(13)?,
            })
        })?;
        rows.map(|row| stored_import(row?)).collect()
    }

    /// The rows of `B_06.01` of the import `import_id`, by line.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn roi_functions(&self, import_id: &str) -> Result<Vec<RoiFunction>, StoreError> {
        let mut stmt = self.conn.prepare(sql::roi::FUNCTIONS)?;
        let rows = stmt.query_map(params![import_id], |row| {
            let (line, texts) = cells(row, &[1, 2, 3, 4, 5, 6, 7, 10])?;
            let rto: Option<i64> = row.get(8)?;
            let rpo: Option<i64> = row.get(9)?;
            Ok((line, texts, rto, rpo, row.get::<_, bool>(11)?))
        })?;
        rows.map(|row| {
            let (line, mut t, rto, rpo, redacted) = row?;
            Ok(RoiFunction {
                line: line_of(import_id, line)?,
                code: t[0].take(),
                activity: t[1].take(),
                name: t[2].take(),
                lei: t[3].take(),
                criticality: t[4].take(),
                reasons: t[5].take(),
                assessed_on: day(import_id, t[6].take())?,
                rto_hours: hours(import_id, rto)?,
                rpo_hours: hours(import_id, rpo)?,
                impact: t[7].take(),
                redacted,
            })
        })
        .collect()
    }

    /// The rows of `B_05.01` of the import `import_id`, by line.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn roi_providers(&self, import_id: &str) -> Result<Vec<RoiProvider>, StoreError> {
        let mut stmt = self.conn.prepare(sql::roi::PROVIDERS)?;
        let rows = stmt.query_map(params![import_id], |row| {
            let (line, texts) = cells(row, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10])?;
            Ok((line, texts, row.get::<_, bool>(11)?))
        })?;
        rows.map(|row| {
            let (line, mut t, redacted) = row?;
            Ok(RoiProvider {
                line: line_of(import_id, line)?,
                code: t[0].take(),
                code_type: t[1].take(),
                other_code: t[2].take(),
                other_code_type: t[3].take(),
                legal_name: t[4].take(),
                latin_name: t[5].take(),
                person_type: t[6].take(),
                hq_country: t[7].take(),
                parent_code: t[8].take(),
                parent_code_type: t[9].take(),
                redacted,
            })
        })
        .collect()
    }

    /// The rows of `B_02.02` of the import `import_id`, by line.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn roi_service_links(&self, import_id: &str) -> Result<Vec<RoiServiceLink>, StoreError> {
        let mut stmt = self.conn.prepare(sql::roi::SERVICE_LINKS)?;
        let rows = stmt.query_map(params![import_id], |row| {
            let columns: Vec<usize> = (1..=15).collect();
            let (line, texts) = cells(row, &columns)?;
            Ok((line, texts, row.get::<_, bool>(16)?))
        })?;
        rows.map(|row| {
            let (line, mut t, redacted) = row?;
            Ok(RoiServiceLink {
                line: line_of(import_id, line)?,
                contract_ref: t[0].take(),
                entity_lei: t[1].take(),
                provider_code: t[2].take(),
                provider_code_type: t[3].take(),
                function_code: t[4].take(),
                service_type: t[5].take(),
                starts_on: day(import_id, t[6].take())?,
                ends_on: day(import_id, t[7].take())?,
                termination_reason: t[8].take(),
                provision_country: t[9].take(),
                stores_data: t[10].take(),
                storage_country: t[11].take(),
                processing_country: t[12].take(),
                sensitiveness: t[13].take(),
                reliance: t[14].take(),
                redacted,
            })
        })
        .collect()
    }

    /// The rows of `B_07.01` of the import `import_id`, by line.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn roi_assessments(&self, import_id: &str) -> Result<Vec<RoiAssessment>, StoreError> {
        let mut stmt = self.conn.prepare(sql::roi::ASSESSMENTS)?;
        let rows = stmt.query_map(params![import_id], |row| {
            let columns: Vec<usize> = (1..=12).collect();
            let (line, texts) = cells(row, &columns)?;
            Ok((line, texts, row.get::<_, bool>(13)?))
        })?;
        rows.map(|row| {
            let (line, mut t, redacted) = row?;
            Ok(RoiAssessment {
                line: line_of(import_id, line)?,
                contract_ref: t[0].take(),
                provider_code: t[1].take(),
                provider_code_type: t[2].take(),
                service_type: t[3].take(),
                substitutability: t[4].take(),
                substitutability_reason: t[5].take(),
                last_audit_on: day(import_id, t[6].take())?,
                exit_plan: t[7].take(),
                reintegration: t[8].take(),
                discontinuing_impact: t[9].take(),
                alternatives: t[10].take(),
                alternatives_text: t[11].take(),
                redacted,
            })
        })
        .collect()
    }
}

/// The line of a row (column 0) and the text cells at `columns`.
fn cells(row: &Row<'_>, columns: &[usize]) -> duckdb::Result<Cells> {
    let texts = columns
        .iter()
        .map(|&index| row.get::<_, Option<String>>(index))
        .collect::<duckdb::Result<Vec<_>>>()?;
    Ok((row.get(0)?, texts))
}

fn line_of(import_id: &str, line: i64) -> Result<u64, StoreError> {
    u64::try_from(line).map_err(|_| unreadable(import_id, format!("line {line}")))
}

fn count_of(import_id: &str, count: i64) -> Result<u64, StoreError> {
    u64::try_from(count).map_err(|_| unreadable(import_id, format!("count {count}")))
}

fn hours(import_id: &str, stored: Option<i64>) -> Result<Option<u32>, StoreError> {
    stored
        .map(|hours| {
            u32::try_from(hours).map_err(|_| unreadable(import_id, format!("{hours} hours")))
        })
        .transpose()
}

fn day(import_id: &str, text: Option<String>) -> Result<Option<NaiveDate>, StoreError> {
    text.map(|text| {
        NaiveDate::parse_from_str(&text, DAY_FORMAT).map_err(|cause| unreadable(import_id, cause))
    })
    .transpose()
}

fn stored_import(row: ImportRow) -> Result<StoredRoiImport, StoreError> {
    let id = row.import_id.as_str();
    let warnings: Vec<String> =
        serde_json::from_str(&row.warnings_json).map_err(|cause| unreadable(id, cause))?;
    let [functions, providers, service_links, assessments] = row.counts;
    let counts = RoiCounts {
        functions: count_of(id, functions)?,
        providers: count_of(id, providers)?,
        service_links: count_of(id, service_links)?,
        assessments: count_of(id, assessments)?,
    };
    let ref_date = day(id, row.ref_date)?;
    Ok(StoredRoiImport {
        import: RoiImport {
            import_id: row.import_id,
            file_name: row.file_name,
            file_sha256: row.file_sha256,
            imported_by: row.imported_by,
            imported_at_ns: row.imported_at_ns,
        },
        lei: row.lei,
        scope: row.scope,
        ref_date,
        module: row.module,
        counts,
        warnings,
    })
}
