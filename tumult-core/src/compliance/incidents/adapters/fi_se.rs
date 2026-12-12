//! Finansinspektionen (Sweden): DORA incident reports, schema version 2.
//!
//! A file is one report. `schemaRef` names the schema of its stage,
//! `reportingDate` the day it was sent, `data` holds the fields of the
//! template and the table `DYN-ROWS-Initial_report_affectedEntities` the
//! affected entities (fields 1.4 to 1.6), one row each. FI writes the
//! closed-list tokens of the template, so the values need no table: each
//! is checked against the list of its field.
//!
//! The file gives only the day it was sent. The report counts as sent by
//! the last second of that day in UTC (`submitted_by`): it never shows as
//! sent earlier than it was, and it is never called late by a time the
//! file does not give. The option `submitted_at_ns` gives the time
//! instead.

use std::collections::BTreeSet;

use chrono::NaiveDate;
use serde_json::{Map, Value};

use super::{
    entity_lei, error, finish, has_value, json, key_at, object, reference, refuse_unknown,
    required, Adapted, Affected, Draft, Options, Sent,
};
use crate::compliance::incidents::{IncidentFileError, Stage};

/// The schemas of version 2, by `$id`, one per stage. A report of any
/// stage may be a reclassification.
pub const FI_SE_V2_SCHEMAS: &[(&str, Stage)] = &[
    (
        "https://schemas.fi.se/esma/dora/v2/dora_initial_schema.json",
        Stage::Initial,
    ),
    (
        "https://schemas.fi.se/esma/dora/v2/dora_intermediate_schema.json",
        Stage::Intermediate,
    ),
    (
        "https://schemas.fi.se/esma/dora/v2/dora_final_schema.json",
        Stage::Final,
    ),
];

/// Each key of `data`, with the number of its field.
pub const FI_SE_V2_KEYS: &[(&str, &str)] = &[
    ("incidentSubmission", "1.1"),
    ("submittingEntity-name", "1.2"),
    ("submittingEntity-LEI", "1.3a"),
    ("submittingEntity-code", "1.3b"),
    ("primaryContact-name", "1.7"),
    ("primaryContact-email", "1.8"),
    ("primaryContact-phone", "1.9"),
    ("secondaryContact-name", "1.10"),
    ("secondaryContact-email", "1.11"),
    ("secondaryContact-phone", "1.12"),
    ("ultimateParentUndertaking-name", "1.13"),
    ("ultimateParentUndertaking-LEI", "1.14"),
    ("reportCurrency", "1.15"),
    ("financialEntityCode", "2.1"),
    ("detectionDateTime", "2.2"),
    ("classificationDateTime", "2.3"),
    ("incidentDescription", "2.4"),
    ("classificationCriterion", "2.5"),
    ("countryCodeMaterialityThresholds", "2.6"),
    ("incidentDiscovery", "2.7"),
    ("originatesFromThirdPartyProvider", "2.8"),
    ("isBusinessContinuityActivated", "2.9"),
    ("otherInformation", "2.10"),
    ("competentAuthorityCode", "3.1"),
    ("incidentOccurrenceDateTime", "3.2"),
    ("serviceRestorationDateTime", "3.3"),
    ("numberOfAffectedClients", "3.4"),
    ("percentageOfAffectedClients", "3.5"),
    ("numberOfAffectedFinancialCounterparts", "3.6"),
    ("percentageOfAffectedFinancialCounterparts", "3.7"),
    ("hasImpactOnRelevantClients", "3.8"),
    ("numberOfAffectedTransactions", "3.9"),
    ("percentageOfAffectedTransactions", "3.10"),
    ("valueOfAffectedTransactions", "3.11"),
    ("numbersActualEstimate", "3.12"),
    ("reputationalImpactType", "3.13"),
    ("reputationalImpactDescription", "3.14"),
    ("incidentDuration", "3.15"),
    ("serviceDowntime", "3.16"),
    ("informationDurationServiceDowntimeActualOrEstimate", "3.17"),
    ("memberStatesImpactType", "3.18"),
    ("memberStatesImpactTypeDescription", "3.19"),
    ("materialityThresholdsDataLosses", "3.20"),
    ("dataLossesDescription", "3.21"),
    ("criticalServicesAffected", "3.22"),
    ("incidentClassification", "3.23"),
    ("otherIncidentClassification", "3.24"),
    ("threatTechniques", "3.25"),
    ("otherThreatTechniques", "3.26"),
    ("affectedFunctionalAreas", "3.27"),
    ("isAffectedInfrastructureComponents", "3.28"),
    ("affectedInfrastructureComponents", "3.29"),
    ("isImpactOnFinancialInterest", "3.30"),
    ("reportingToOtherAuthorities", "3.31"),
    ("reportingToOtherAuthoritiesOther", "3.32"),
    ("isTemporaryActionsMeasuresForRecovery", "3.33"),
    ("descriptionOfTemporaryActionsMeasuresForRecovery", "3.34"),
    ("indicatorsOfCompromise", "3.35"),
    ("rootCauseHLClassification", "4.1"),
    ("rootCausesDetailedClassification", "4.2"),
    ("rootCausesAdditionalClassification", "4.3"),
    ("rootCausesOther", "4.4"),
    ("rootCausesInformation", "4.5"),
    ("incidentResolutionSummary", "4.6"),
    ("rootCauseAddressingDateTime", "4.7"),
    ("incidentResolutionDateTime", "4.8"),
    ("incidentResolutionVsPlannedImplementation", "4.9"),
    ("assessmentOfRiskToCriticalFunctions", "4.10"),
    ("informationRelevantToResolutionAuthorities", "4.11"),
    ("materialityThresholdsEconomicImpact", "4.12"),
    ("grossAmountIndirectDirectCosts", "4.13"),
    ("financialRecoveriesAmount", "4.14"),
    ("recurringNonMajorIncidentsDescription", "4.15"),
    ("recurringIncidentDate", "4.16"),
];

/// Each key of a row of affected entities, with the number of its field.
pub const FI_SE_V2_ROW_KEYS: &[(&str, &str)] = &[
    ("affectedEntityType", "1.4"),
    ("affectedEntity-name", "1.5"),
    ("affectedEntity-LEI", "1.6"),
];

/// The table of affected entities.
const ROWS: &str = "DYN-ROWS-Initial_report_affectedEntities";

/// The keys of a file besides `data` and the rows. FI uses them to route
/// the file; none is a field of the template, so none is kept.
const ENVELOPE: [&str; 5] = [
    "schemaRef",
    "reportingDate",
    "financialEntityId",
    "resubmission",
    "consolidationScope",
];

/// The name of the schemas in an error.
const SCHEMA: &str = "the FI DORA schemas of version 2";

/// Map a report to Finansinspektionen, as the DORA schemas of version 2
/// describe it, to a file of `tumult.incidents/v1`.
///
/// # Errors
/// Returns where in the file, and why, it is refused: JSON that does not
/// read, a key or a schema this adapter does not know, a value its field
/// does not take, a missing type of submission or reference, or a LEI
/// that is missing or does not match the options.
pub fn fi_se_v2(bytes: &[u8], options: &Options) -> Result<Adapted, IncidentFileError> {
    let root = json::read(bytes)?;
    let top = object("", &root)?;
    refuse_unknown(
        "",
        top,
        |key| key == "data" || key == ROWS || ENVELOPE.contains(&key),
        SCHEMA,
    )?;
    let schema_stage = schema_stage(top)?;
    let data = object("data", required("", top, "data")?)?;
    refuse_unknown(
        "data",
        data,
        |key| id_of(FI_SE_V2_KEYS, key).is_some(),
        SCHEMA,
    )?;
    let mut dropped = BTreeSet::new();
    let mut draft = Draft::default();
    put_all(&mut draft, "data", data, FI_SE_V2_KEYS, &mut dropped)?;
    check_stage(&draft, schema_stage)?;
    let rows = rows(top, &mut dropped)?;
    let affected: Vec<Affected<'_>> = rows
        .iter()
        .filter_map(|(at, row)| {
            row.text("1.6").map(|lei| Affected {
                lei,
                at: key_at(at, "affectedEntity-LEI"),
            })
        })
        .collect();
    let lei = entity_lei(options, &affected, draft.text("1.3a"), ROWS)?;
    let row = row_of(&rows, &lei, affected.is_empty())?;
    let reference_at = key_at("data", "financialEntityCode");
    let (reference, at) = reference(draft.text("2.1"), options, &reference_at)?;
    draft.put("2.1", reference, &at, &mut dropped)?;
    if let Some(row) = row {
        draft.0.extend(row.0.clone());
    }
    let sent = match options.submitted_at_ns {
        Some(at_ns) => Sent { at_ns, untimed: 0 },
        None => Sent {
            at_ns: reporting_day_end(top)?,
            untimed: 1,
        },
    };
    finish(&lei, &sent, &[draft], dropped)
}

/// The number of the field of `key` in `keys`.
fn id_of(keys: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    keys.iter()
        .find(|(from, _)| *from == key)
        .map(|(_, id)| *id)
}

/// Put each value of the object at `at` that holds a value into `draft`.
fn put_all(
    draft: &mut Draft,
    at: &str,
    map: &Map<String, Value>,
    keys: &[(&str, &'static str)],
    dropped: &mut BTreeSet<&'static str>,
) -> Result<(), IncidentFileError> {
    for &(key, id) in keys {
        let Some(value) = map.get(key).filter(|value| has_value(value)) else {
            continue;
        };
        draft.put(id, value.clone(), &key_at(at, key), dropped)?;
    }
    Ok(())
}

/// The stage of the schema `schemaRef` names.
fn schema_stage(top: &Map<String, Value>) -> Result<Stage, IncidentFileError> {
    let Some(text) = required("", top, "schemaRef")?.as_str() else {
        return Err(error("schemaRef", "is not text"));
    };
    let known = FI_SE_V2_SCHEMAS.iter().find(|(id, _)| *id == text);
    let Some((_, stage)) = known else {
        let ids: Vec<&str> = FI_SE_V2_SCHEMAS.iter().map(|(id, _)| *id).collect();
        return Err(error(
            "schemaRef",
            format!(
                "is '{text}', but this adapter reads the DORA schemas of version 2: {}",
                ids.join(", ")
            ),
        ));
    };
    Ok(*stage)
}

/// Check that the report has a type of submission (field 1.1), and that
/// the schema of the file takes it: the stage of the schema, or a
/// reclassification.
fn check_stage(draft: &Draft, schema_stage: Stage) -> Result<(), IncidentFileError> {
    let at = key_at("data", "incidentSubmission");
    let Some(token) = draft.text("1.1") else {
        return Err(error(
            at,
            "is missing: field 1.1 (Type of submission) gives the stage of the report",
        ));
    };
    let fits = [schema_stage, Stage::Reclassified]
        .iter()
        .any(|stage| stage.submission_type() == token);
    if fits {
        return Ok(());
    }
    Err(error(
        at,
        format!(
            "is '{token}', but schemaRef names the schema of the {} stage",
            schema_stage.as_str()
        ),
    ))
}

/// The rows of affected entities, each with where it is.
fn rows(
    top: &Map<String, Value>,
    dropped: &mut BTreeSet<&'static str>,
) -> Result<Vec<(String, Draft)>, IncidentFileError> {
    let Some(value) = top.get(ROWS) else {
        return Ok(Vec::new());
    };
    let Some(items) = value.as_array() else {
        return Err(error(ROWS, "is not a list"));
    };
    let mut rows = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let at = format!("{ROWS}[{i}]");
        let row = object(&at, item)?;
        refuse_unknown(
            &at,
            row,
            |key| id_of(FI_SE_V2_ROW_KEYS, key).is_some(),
            SCHEMA,
        )?;
        let mut draft = Draft::default();
        put_all(&mut draft, &at, row, FI_SE_V2_ROW_KEYS, dropped)?;
        rows.push((at, draft));
    }
    Ok(rows)
}

/// The row of the entity `lei`: the row with its LEI or, when no row
/// names a LEI, the only row.
fn row_of<'a>(
    rows: &'a [(String, Draft)],
    lei: &str,
    none_named: bool,
) -> Result<Option<&'a Draft>, IncidentFileError> {
    if !none_named {
        let row = rows.iter().find(|(_, row)| row.text("1.6") == Some(lei));
        return Ok(row.map(|(_, row)| row));
    }
    match rows {
        [] => Ok(None),
        [(_, row)] => Ok(Some(row)),
        several => Err(error(
            ROWS,
            format!(
                "has {} rows and none names the LEI of the entity (field 1.6)",
                several.len()
            ),
        )),
    }
}

/// The last second, in UTC, of the day `reportingDate` names.
fn reporting_day_end(top: &Map<String, Value>) -> Result<i64, IncidentFileError> {
    let value = required("", top, "reportingDate")?;
    value
        .as_str()
        .and_then(|text| {
            NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .ok()
                .filter(|day| day.format("%Y-%m-%d").to_string() == text)
        })
        .and_then(|day| day.and_hms_opt(23, 59, 59))
        .and_then(|end| end.and_utc().timestamp_nanos_opt())
        .ok_or_else(|| error("reportingDate", "is not a day like 2026-03-02"))
}
