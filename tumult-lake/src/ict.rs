//! Function-register storage (schema v20): legal entities, functions, the
//! telemetry-to-function mapping, the daily per-requirement evidence
//! status and the daily maturity level.
//!
//! The register is declared in `org.yaml` and synced here on daemon start.
//! The sync is the only writer of the register tables and preserves one
//! invariant: a `register_code` (`F<n>`), once assigned to a
//! (function, legal entity, licensed activity) combination, is never
//! changed and never handed to another combination — a function removed
//! from the declaration is kept as an inactive row so its number stays
//! taken.
//!
//! The sync writes the register tables again, so the lake also keeps each
//! version of the register (`ict_register_history`) and each set of house
//! parameters (`house_params_history`). Each stored day names the version
//! and the set it was scored with ([`ScoreInputs`]), so an auditor can see
//! which RTO, tier or weight gave a past day its status (DORA gap G11).

use std::collections::BTreeMap;

use duckdb::{params, Connection, OptionalExt};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::StoreError;
use crate::sql;
use crate::store::{query_json_rows, with_tx};
use crate::{Reader, Writer};

/// One legal entity served by the deployment.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct IctLegalEntity {
    /// Legal Entity Identifier (ISO 17442).
    pub lei: String,
    pub name: String,
    pub country: Option<String>,
    pub entity_type: Option<String>,
    pub competent_authority: Option<String>,
    /// `full` or `simplified`.
    pub profile: String,
    /// Entity flags (`microenterprise`, `tlpt_designated`, …).
    pub flags: Vec<String>,
    /// Evidence feeds connected for this entity (`incident`, `slo`, …).
    pub feeds: Vec<String>,
    /// Who signed off the requirement registry for this entity.
    pub registry_signed_by: Option<String>,
    /// When the registry was signed off (`YYYY-MM-DD`).
    pub registry_signed_at: Option<String>,
}

/// One test the entity plans to run for a function, with its interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedTest {
    /// Discipline (`dr`, `chaos`, …).
    pub kind: String,
    /// Planned interval between executions, in days.
    pub interval_days: u32,
}

/// One registered function under one legal entity and licensed activity.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct IctFunction {
    /// The function's `ict.entity.id`.
    pub function_id: String,
    /// `F<n>`; ignored on sync input, assigned by the store.
    pub register_code: String,
    pub lei: String,
    pub name: String,
    pub licensed_activity: String,
    /// `critical`, `important` or `other`.
    pub tier: String,
    pub reasons: Option<String>,
    /// Date of the last criticality assessment (`YYYY-MM-DD`).
    pub last_assessed: Option<String>,
    pub rto_s: Option<f64>,
    pub rpo_s: Option<f64>,
    pub impact: Option<String>,
    /// Org-tree path of the unit that owns the function.
    pub org_unit: Option<String>,
    /// Requirement ids the entity has declared a plan or policy for.
    pub declared: Vec<String>,
    pub test_plan: Vec<PlannedTest>,
    /// `false` once the function left the declaration or is declared
    /// retired.
    pub active: bool,
}

/// One telemetry-to-function mapping row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IctFunctionService {
    pub function_id: String,
    /// `entity` (an `ict.entity.id`) or `service` (a `service.name` glob).
    pub kind: String,
    pub pattern: String,
}

/// The whole register as declared (sync input) or stored (read output).
/// Its JSON, fields in this order, is the content of a version of the
/// register.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct IctRegister {
    pub legal_entities: Vec<IctLegalEntity>,
    pub functions: Vec<IctFunction>,
    pub services: Vec<IctFunctionService>,
}

/// What a stored day was scored with. Each is `None` on a day stored
/// before schema v28, or by a writer that did not say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScoreInputs {
    /// The version of the function register (`ict_register_history`).
    pub register_version: Option<i64>,
    /// The hash of the house parameters (`house_params_history`); see
    /// [`input_hash`].
    pub params_hash: Option<String>,
    /// The version of the requirement registry.
    pub registry_version: Option<String>,
}

/// One `requirement_status_daily` row.
#[derive(Debug, Clone, PartialEq)]
pub struct RequirementStatusRow {
    /// Days since the Unix epoch (UTC).
    pub as_of_day: i64,
    pub function_id: String,
    pub requirement_id: String,
    /// `na`, `unknown`, `no_events`, `none`, `designed`, `existing`,
    /// `operating`.
    pub status: String,
    /// The evidence value `v` behind the status, when one exists.
    pub value: Option<f64>,
    /// `snapshot`: computed on the day it describes. Only those rows are
    /// read back as score inputs.
    pub source: String,
    /// What the day was scored with.
    pub inputs: ScoreInputs,
}

/// One `maturity_daily` row: what the score showed for a legal entity on
/// one day.
#[derive(Debug, Clone, PartialEq)]
pub struct MaturityDailyRow {
    /// Days since the Unix epoch (UTC).
    pub as_of_day: i64,
    pub lei: String,
    pub level: u8,
    pub index: f64,
    /// The unknown share the index was shown with.
    pub unknown_share: f64,
    /// `snapshot`: computed on the day it describes.
    pub source: String,
    /// What the day was scored with.
    pub inputs: ScoreInputs,
}

/// Key of a register-code assignment.
type CodeKey = (String, String, String);

/// Codes already assigned, and the highest number used per legal entity.
type AssignedCodes = (BTreeMap<CodeKey, String>, BTreeMap<String, u64>);

/// Nanoseconds in a day.
const DAY_NS: i64 = 86_400 * 1_000_000_000;

fn code_key(function: &IctFunction) -> CodeKey {
    (
        function.function_id.clone(),
        function.lei.clone(),
        function.licensed_activity.clone(),
    )
}

fn code_number(code: &str) -> u64 {
    code.strip_prefix('F')
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn json_list(items: &[String]) -> Result<String, StoreError> {
    serde_json::to_string(items).map_err(|e| StoreError::Internal(format!("ict list: {e}")))
}

fn plan_json(plan: &[PlannedTest]) -> String {
    let items: Vec<Value> = plan
        .iter()
        .map(|p| serde_json::json!({ "kind": p.kind, "interval_days": p.interval_days }))
        .collect();
    Value::Array(items).to_string()
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn opt_text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_string)
}

fn inputs_from(row: &Value) -> ScoreInputs {
    ScoreInputs {
        register_version: row.get("register_version").and_then(Value::as_i64),
        params_hash: opt_text(row, "params_hash"),
        registry_version: opt_text(row, "registry_version"),
    }
}

fn list(row: &Value, key: &str) -> Result<Vec<String>, StoreError> {
    let raw = row.get(key).and_then(Value::as_str).unwrap_or("[]");
    serde_json::from_str(raw).map_err(|e| StoreError::Internal(format!("ict column {key}: {e}")))
}

fn plan_from(row: &Value) -> Result<Vec<PlannedTest>, StoreError> {
    let raw = row.get("test_plan").and_then(Value::as_str).unwrap_or("[]");
    let items: Vec<Value> = serde_json::from_str(raw)
        .map_err(|e| StoreError::Internal(format!("ict column test_plan: {e}")))?;
    Ok(items
        .iter()
        .map(|item| PlannedTest {
            kind: text(item, "kind"),
            interval_days: item
                .get("interval_days")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
        })
        .collect())
}

fn legal_entity_from(row: &Value) -> Result<IctLegalEntity, StoreError> {
    Ok(IctLegalEntity {
        lei: text(row, "lei"),
        name: text(row, "name"),
        country: opt_text(row, "country"),
        entity_type: opt_text(row, "entity_type"),
        competent_authority: opt_text(row, "competent_authority"),
        profile: text(row, "profile"),
        flags: list(row, "flags")?,
        feeds: list(row, "feeds")?,
        registry_signed_by: opt_text(row, "registry_signed_by"),
        registry_signed_at: opt_text(row, "registry_signed_at"),
    })
}

fn function_from(row: &Value) -> Result<IctFunction, StoreError> {
    Ok(IctFunction {
        function_id: text(row, "function_id"),
        register_code: text(row, "register_code"),
        lei: text(row, "lei"),
        name: text(row, "name"),
        licensed_activity: text(row, "licensed_activity"),
        tier: text(row, "tier"),
        reasons: opt_text(row, "reasons"),
        last_assessed: opt_text(row, "last_assessed"),
        rto_s: row.get("rto_s").and_then(Value::as_f64),
        rpo_s: row.get("rpo_s").and_then(Value::as_f64),
        impact: opt_text(row, "impact"),
        org_unit: opt_text(row, "org_unit"),
        declared: list(row, "declared")?,
        test_plan: plan_from(row)?,
        active: row.get("active").and_then(Value::as_bool).unwrap_or(false),
    })
}

const REGISTER_FUNCTIONS_SQL: &str = "SELECT function_id, register_code, lei, name, \
     licensed_activity, tier, reasons, last_assessed, rto_s, rpo_s, impact, org_unit, declared, \
     test_plan, active FROM ict_functions \
     ORDER BY lei, CAST(substr(register_code, 2) AS BIGINT)";

fn read_register(conn: &duckdb::Connection) -> Result<IctRegister, StoreError> {
    let legal_entities = query_json_rows(conn, sql::ict::LEGAL_ENTITIES)?
        .iter()
        .map(legal_entity_from)
        .collect::<Result<_, _>>()?;
    let functions = query_json_rows(conn, REGISTER_FUNCTIONS_SQL)?
        .iter()
        .map(function_from)
        .collect::<Result<_, _>>()?;
    let services = query_json_rows(conn, sql::ict::FUNCTION_SERVICES)?
        .iter()
        .map(|row| IctFunctionService {
            function_id: text(row, "function_id"),
            kind: text(row, "kind"),
            pattern: text(row, "pattern"),
        })
        .collect();
    Ok(IctRegister {
        legal_entities,
        functions,
        services,
    })
}

/// Status rows of the days `from_day..=to_day`, oldest first, at most
/// `limit` of them. Over the limit the oldest rows are left out.
fn read_status(
    conn: &duckdb::Connection,
    from_day: i64,
    to_day: i64,
    limit: usize,
) -> Result<Vec<RequirementStatusRow>, StoreError> {
    let sql = sql::ict::status_between(from_day, to_day, limit);
    Ok(query_json_rows(conn, &sql)?
        .iter()
        .map(|row| RequirementStatusRow {
            as_of_day: row.get("as_of_day").and_then(Value::as_i64).unwrap_or(0),
            function_id: text(row, "function_id"),
            requirement_id: text(row, "requirement_id"),
            status: text(row, "status"),
            value: row.get("value").and_then(Value::as_f64),
            source: text(row, "source"),
            inputs: inputs_from(row),
        })
        .collect())
}

/// Maturity rows of one legal entity for the days `from_day..=to_day`,
/// oldest first. One row per day, so the range bounds the result.
fn read_maturity(
    conn: &duckdb::Connection,
    lei: &str,
    from_day: i64,
    to_day: i64,
) -> Result<Vec<MaturityDailyRow>, StoreError> {
    let sql = sql::ict::maturity_between(from_day, to_day);
    Ok(crate::query_json_rows_bound(conn, &sql, &[lei])?
        .iter()
        .map(|row| MaturityDailyRow {
            as_of_day: row.get("as_of_day").and_then(Value::as_i64).unwrap_or(0),
            lei: text(row, "lei"),
            level: row
                .get("level")
                .and_then(Value::as_u64)
                .and_then(|level| u8::try_from(level).ok())
                .unwrap_or(0),
            index: row
                .get("index_value")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            unknown_share: row
                .get("unknown_share")
                .and_then(Value::as_f64)
                .unwrap_or(1.0),
            source: text(row, "source"),
            inputs: inputs_from(row),
        })
        .collect())
}

/// The hash the lake keeps an input of the score under: the SHA-256 of its
/// JSON text, in lower-case hex.
#[must_use]
pub fn input_hash(json: &str) -> String {
    Sha256::digest(json.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The number and the hash of the newest version of the register the lake
/// keeps, or `None` when it keeps none yet.
fn newest_register_version(conn: &Connection) -> Result<Option<(i64, String)>, StoreError> {
    Ok(conn
        .query_row(sql::ict::NEWEST_REGISTER_VERSION, [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?)
}

/// Keep the register the lake holds as a new version when the newest
/// version holds other content, and return the number of the version that
/// holds it. A register that goes back to earlier content is a new
/// version too.
fn record_register(conn: &Connection, now_ns: i64) -> Result<i64, StoreError> {
    let json = serde_json::to_string(&read_register(conn)?)
        .map_err(|e| StoreError::Internal(format!("ict register as JSON: {e}")))?;
    let hash = input_hash(&json);
    let newest = newest_register_version(conn)?;
    if let Some((version, _)) = newest.as_ref().filter(|(_, kept)| *kept == hash) {
        return Ok(*version);
    }
    let version = newest.map_or(1, |(version, _)| version + 1);
    conn.execute(
        sql::ict::INSERT_REGISTER_VERSION,
        params![version, hash, json, now_ns],
    )?;
    Ok(version)
}

/// Keep the set of house parameters `params_json` under its hash, the
/// first time it is used, and return the hash.
fn record_params(conn: &Connection, params_json: &str, now_ns: i64) -> Result<String, StoreError> {
    let hash = input_hash(params_json);
    let kept: bool = conn.query_row(sql::ict::PARAMS_KEPT, params![hash], |row| row.get(0))?;
    if !kept {
        conn.execute(sql::ict::INSERT_PARAMS, params![hash, params_json, now_ns])?;
    }
    Ok(hash)
}

impl Writer {
    /// Replace the stored register with the declared one, keeping every
    /// `register_code` already assigned and numbering new combinations
    /// after the highest code of their legal entity. A sync that changes
    /// the register keeps it as a new version; one that changes nothing
    /// adds none.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn sync_ict_register(&self, register: &IctRegister, now_ns: i64) -> Result<(), StoreError> {
        with_tx(&self.conn, || {
            self.replace_legal_entities(&register.legal_entities, now_ns)?;
            self.sync_functions(&register.functions, now_ns)?;
            self.replace_function_services(&register.services)?;
            record_register(&self.conn, now_ns)?;
            Ok(())
        })
    }

    /// Record what a day scored now is scored with, and return it for the
    /// rows of the day: the version of the register the lake holds (kept
    /// as a new version when no version holds it yet), the hash of the
    /// house parameters `params_json` (kept the first time they are used),
    /// and `registry_version`, the version of the requirement registry.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn record_score_inputs(
        &self,
        params_json: &str,
        registry_version: &str,
        now_ns: i64,
    ) -> Result<ScoreInputs, StoreError> {
        with_tx(&self.conn, || {
            let register_version = record_register(&self.conn, now_ns)?;
            let params_hash = record_params(&self.conn, params_json, now_ns)?;
            Ok(ScoreInputs {
                register_version: Some(register_version),
                params_hash: Some(params_hash),
                registry_version: Some(registry_version.to_string()),
            })
        })
    }

    fn replace_legal_entities(
        &self,
        entities: &[IctLegalEntity],
        now_ns: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(sql::ict::DELETE_LEGAL_ENTITIES, [])?;
        for e in entities {
            self.conn.execute(
                sql::ict::INSERT_LEGAL_ENTITY,
                params![
                    e.lei,
                    e.name,
                    e.country,
                    e.entity_type,
                    e.competent_authority,
                    e.profile,
                    json_list(&e.flags)?,
                    json_list(&e.feeds)?,
                    e.registry_signed_by,
                    e.registry_signed_at,
                    now_ns
                ],
            )?;
        }
        Ok(())
    }

    /// Codes already assigned, and the highest number used per legal entity.
    fn assigned_codes(&self) -> Result<AssignedCodes, StoreError> {
        let mut codes = BTreeMap::new();
        let mut highest: BTreeMap<String, u64> = BTreeMap::new();
        for function in read_register(&self.conn)?.functions {
            let top = highest.entry(function.lei.clone()).or_insert(0);
            *top = (*top).max(code_number(&function.register_code));
            codes.insert(code_key(&function), function.register_code);
        }
        Ok((codes, highest))
    }

    fn sync_functions(&self, functions: &[IctFunction], now_ns: i64) -> Result<(), StoreError> {
        let (codes, mut highest) = self.assigned_codes()?;
        self.conn
            .execute(sql::ict::DEACTIVATE_FUNCTIONS, params![now_ns])?;
        for (position, function) in functions.iter().enumerate() {
            let position = i64::try_from(position).unwrap_or(i64::MAX);
            if codes.contains_key(&code_key(function)) {
                self.update_function(function, position, now_ns)?;
                continue;
            }
            let top = highest.entry(function.lei.clone()).or_insert(0);
            *top += 1;
            self.insert_function(function, &format!("F{top}"), position, now_ns)?;
        }
        Ok(())
    }

    fn update_function(
        &self,
        f: &IctFunction,
        position: i64,
        now_ns: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            sql::ict::UPDATE_FUNCTION,
            params![
                f.name,
                f.tier,
                is_critical_or_important(&f.tier),
                f.reasons,
                f.last_assessed,
                f.rto_s,
                f.rpo_s,
                f.impact,
                f.org_unit,
                json_list(&f.declared)?,
                plan_json(&f.test_plan),
                f.active,
                position,
                now_ns,
                f.function_id,
                f.lei,
                f.licensed_activity
            ],
        )?;
        Ok(())
    }

    fn insert_function(
        &self,
        f: &IctFunction,
        register_code: &str,
        position: i64,
        now_ns: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            sql::ict::INSERT_FUNCTION,
            params![
                f.function_id,
                register_code,
                f.lei,
                f.name,
                f.licensed_activity,
                f.tier,
                is_critical_or_important(&f.tier),
                f.reasons,
                f.last_assessed,
                f.rto_s,
                f.rpo_s,
                f.impact,
                f.org_unit,
                json_list(&f.declared)?,
                plan_json(&f.test_plan),
                f.active,
                position,
                now_ns,
                now_ns
            ],
        )?;
        Ok(())
    }

    fn replace_function_services(&self, services: &[IctFunctionService]) -> Result<(), StoreError> {
        self.conn.execute(sql::ict::DELETE_FUNCTION_SERVICES, [])?;
        for (position, s) in services.iter().enumerate() {
            self.conn.execute(
                sql::ict::INSERT_FUNCTION_SERVICE,
                params![
                    s.function_id,
                    s.kind,
                    s.pattern,
                    i64::try_from(position).unwrap_or(i64::MAX)
                ],
            )?;
        }
        Ok(())
    }

    /// The stored register, read on the write connection.
    ///
    /// # Errors
    /// Returns an error if a table cannot be read or a list column is not
    /// valid JSON.
    pub fn ict_register(&self) -> Result<IctRegister, StoreError> {
        read_register(&self.conn)
    }

    /// Write status rows, replacing any row already stored for the same
    /// day, function and requirement.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn upsert_requirement_status(
        &self,
        rows: &[RequirementStatusRow],
        computed_at_ns: i64,
    ) -> Result<(), StoreError> {
        with_tx(&self.conn, || {
            for row in rows {
                self.conn.execute(
                    sql::ict::DELETE_REQUIREMENT_STATUS,
                    params![row.as_of_day, row.function_id, row.requirement_id],
                )?;
                self.conn.execute(
                    sql::ict::INSERT_REQUIREMENT_STATUS,
                    params![
                        row.as_of_day,
                        row.function_id,
                        row.requirement_id,
                        row.status,
                        row.value,
                        row.source,
                        computed_at_ns,
                        row.inputs.register_version,
                        row.inputs.params_hash,
                        row.inputs.registry_version
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Write maturity rows, replacing any row already stored for the same
    /// day and legal entity.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn upsert_maturity_daily(
        &self,
        rows: &[MaturityDailyRow],
        computed_at_ns: i64,
    ) -> Result<(), StoreError> {
        with_tx(&self.conn, || {
            for row in rows {
                self.conn
                    .execute(sql::ict::DELETE_MATURITY, params![row.as_of_day, row.lei])?;
                self.conn.execute(
                    sql::ict::INSERT_MATURITY,
                    params![
                        row.as_of_day,
                        row.lei,
                        i64::from(row.level),
                        row.index,
                        row.unknown_share,
                        row.source,
                        computed_at_ns,
                        row.inputs.register_version,
                        row.inputs.params_hash,
                        row.inputs.registry_version
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Delete the status and maturity rows of every day before
    /// `before_day`. Then delete the register versions and the sets of
    /// house parameters first recorded before that day that no kept day
    /// names, except the newest of each. Returns the number of rows
    /// deleted.
    ///
    /// # Errors
    /// Returns an error if a statement fails (the transaction is rolled back).
    pub fn prune_score_snapshots(&self, before_day: i64) -> Result<usize, StoreError> {
        let cut_ns = before_day.saturating_mul(DAY_NS);
        with_tx(&self.conn, || {
            let status = self.conn.execute(&sql::ict::prune_status(before_day), [])?;
            let maturity = self
                .conn
                .execute(&sql::ict::prune_maturity(before_day), [])?;
            let versions = self
                .conn
                .execute(sql::ict::PRUNE_REGISTER_HISTORY, params![cut_ns])?;
            let sets = self
                .conn
                .execute(sql::ict::PRUNE_PARAMS_HISTORY, params![cut_ns])?;
            Ok(status + maturity + versions + sets)
        })
    }

    /// Status rows of the days `from_day..=to_day`, read on the write
    /// connection; see [`Reader::requirement_status_between`].
    ///
    /// # Errors
    /// Returns an error if the table cannot be read.
    pub fn requirement_status_between(
        &self,
        from_day: i64,
        to_day: i64,
        limit: usize,
    ) -> Result<Vec<RequirementStatusRow>, StoreError> {
        read_status(&self.conn, from_day, to_day, limit)
    }
}

impl Reader {
    /// The stored register.
    ///
    /// # Errors
    /// Returns an error if a table cannot be read or a list column is not
    /// valid JSON.
    pub fn ict_register(&self) -> Result<IctRegister, StoreError> {
        read_register(&self.conn)
    }

    /// The number of the newest version of the register the lake keeps,
    /// or `None` when it keeps none yet.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read.
    pub fn ict_register_version(&self) -> Result<Option<i64>, StoreError> {
        Ok(newest_register_version(&self.conn)?.map(|(version, _)| version))
    }

    /// Status rows of the days `from_day..=to_day` (days since the Unix
    /// epoch), oldest first, at most `limit` of them. Over the limit the
    /// oldest rows are left out, which can only shorten a streak.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read.
    pub fn requirement_status_between(
        &self,
        from_day: i64,
        to_day: i64,
        limit: usize,
    ) -> Result<Vec<RequirementStatusRow>, StoreError> {
        read_status(&self.conn, from_day, to_day, limit)
    }

    /// Maturity rows of one legal entity for the days
    /// `from_day..=to_day`, oldest first.
    ///
    /// # Errors
    /// Returns an error if the table cannot be read.
    pub fn maturity_daily_between(
        &self,
        lei: &str,
        from_day: i64,
        to_day: i64,
    ) -> Result<Vec<MaturityDailyRow>, StoreError> {
        read_maturity(&self.conn, lei, from_day, to_day)
    }
}

/// Whether a tier name is critical or important.
#[must_use]
pub fn is_critical_or_important(tier: &str) -> bool {
    matches!(tier, "critical" | "important")
}

/// The statements of the function register, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![REGISTER_FUNCTIONS_SQL]
}
