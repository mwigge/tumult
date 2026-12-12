//! The CSSF (Luxembourg): DORA major incident reports, DICTIR v1.0.0.
//!
//! A file is an envelope: a `header` (report type `DICTIR`, version
//! `v1.0.0`, the time the file was made) and a `payload` of up to three
//! sections, `initialNotification`, `intermediateReport` and
//! `finalReport`. Each section holds only the fields of its stage, and an
//! entity sends them in one file or one by one. So each section that holds
//! a field of the template is a report of its stage. The last section was
//! sent at the time in the header; each section before it was sent by
//! then, at a time the file does not give (`submitted_by`). The reference
//! of the incident (field 2.1) and the LEI of the entity are in the initial
//! section only: a file of later sections needs them as options.
//!
//! A reclassification as non-major is the flag `incidentReclassifiedAsMinor`
//! of the initial section. It is a report of its own, after the reports of
//! the sections, with the reasons as field 2.10, as ITS 2025/302 Art. 5
//! asks. A time is any date and time of RFC 3339; the adapter writes it in
//! UTC, to the second.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use super::cssf_values::{
    COUNTRIES, CRITERIA, CURRENCIES, DATA_LOSSES, DISCOVERY, DURATION_ACTUAL_OR_ESTIMATE,
    ENTITY_TYPES, FINANCIAL_INTEREST, INCIDENT_TYPES, INFRASTRUCTURE, MEMBER_STATE_IMPACT,
    NUMBERS_ACTUAL_OR_ESTIMATE, OTHER_AUTHORITIES, REPUTATIONAL_IMPACT, ROOT_CAUSES_ADDITIONAL,
    ROOT_CAUSES_DETAILED, ROOT_CAUSES_HIGH_LEVEL, THREAT_TECHNIQUES,
};
use super::{
    entity_lei, error, finish, has_value, json, key_at, object, reference, refuse_unknown,
    required, Adapted, Affected, Draft, Options, Sent, ValueTable,
};
use crate::compliance::incidents::{field, IncidentFileError, Stage};
use crate::compliance::lei_is_valid;

/// What the adapter does with one key of a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssfKey {
    /// The value is the value of the field, as it is.
    Field(&'static str),
    /// A date and time of RFC 3339, written in UTC to the second.
    Time(&'static str),
    /// A token, or a list of tokens, of the table.
    Token(&'static ValueTable),
    /// `YES` or `NO`: true or false.
    YesNo(&'static str),
    /// The code of the submitting entity: field 1.3a when it is a LEI,
    /// else field 1.3b (its EU ID).
    SubmitterCode,
    /// Whether the incident is reclassified as non-major.
    Reclassified,
    /// The reasons of a reclassification: field 2.10 of the reclassified
    /// report.
    ReclassificationReasons,
    /// Not a field of the template: not kept.
    NotKept,
}

/// One section of the payload: the report of one stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CssfSection {
    /// The key of the section in the payload.
    pub key: &'static str,
    /// The stage of the report the section holds.
    pub stage: Stage,
    /// Each key of the section, with what the adapter does with it.
    pub keys: &'static [(&'static str, CssfKey)],
}

use CssfKey::{
    Field, NotKept, ReclassificationReasons, Reclassified, SubmitterCode, Time, Token, YesNo,
};

const INITIAL: &[(&str, CssfKey)] = &[
    ("submittingEntityName", Field("1.2")),
    ("submittingEntityCode", SubmitterCode),
    ("financialEntityType", Token(&ENTITY_TYPES)),
    ("financialEntityName", Field("1.5")),
    ("financialEntityLei", Field("1.6")),
    ("contactPerson", Field("1.7")),
    ("contactEmail", Field("1.8")),
    ("contactPhone", Field("1.9")),
    ("secondContactPerson", Field("1.10")),
    ("secondContactEmail", Field("1.11")),
    ("secondContactPhone", Field("1.12")),
    ("undertakingParentNm", Field("1.13")),
    ("undertakingParentLei", Field("1.14")),
    ("rptngCurrency", Token(&CURRENCIES)),
    ("incidentFinancialEntityRefCode", Field("2.1")),
    ("incidentDetectionDate", Time("2.2")),
    ("incidentReclassDate", Time("2.3")),
    ("description", Field("2.4")),
    ("incidentClassCriteria", Token(&CRITERIA)),
    ("incidentMatThresholdGeoSpread", Token(&COUNTRIES)),
    ("incidentDiscovery", Token(&DISCOVERY)),
    ("incidentThirdPartyOriginInfo", Field("2.8")),
    ("incidentBcpActivation", YesNo("2.9")),
    ("incidentOtherInfo", Field("2.10")),
    ("incidentReclassifiedAsMinor", Reclassified),
    ("reclassificationDate", NotKept),
    ("reclassificationReasons", ReclassificationReasons),
    ("summaryOfChanges", NotKept),
    ("attachedFiles", NotKept),
];

const INTERMEDIATE: &[(&str, CssfKey)] = &[
    ("incidentCmptntAuthrtyRefCode", Field("3.1")),
    ("incidentOccurrenceDate", Time("3.2")),
    ("servicesRestorageDate", Time("3.3")),
    ("numberClientsAffected", Field("3.4")),
    ("percentageClientsAffected", Field("3.5")),
    ("numberCounterpartsAffected", Field("3.6")),
    ("percentageCounterpartsAffected", Field("3.7")),
    ("financialCounterpartImpact", Field("3.8")),
    ("numberTransactionsAffected", Field("3.9")),
    ("percentageTransactionsAffected", Field("3.10")),
    ("valueTransactionAffected", Field("3.11")),
    (
        "impactNumbersOrEstimates",
        Token(&NUMBERS_ACTUAL_OR_ESTIMATE),
    ),
    ("impactReputation", Token(&REPUTATIONAL_IMPACT)),
    ("impactReputationInfo", Field("3.14")),
    ("incidentDuration", Field("3.15")),
    ("serviceDowntime", Field("3.16")),
    (
        "downtimeActualsOrEstimates",
        Token(&DURATION_ACTUAL_OR_ESTIMATE),
    ),
    ("memberStatesImpactType", Token(&MEMBER_STATE_IMPACT)),
    ("memberStatesImpactDscrptn", Field("3.19")),
    ("incidentMatThresholdDataLoss", Token(&DATA_LOSSES)),
    ("dataLossDscrptn", Field("3.21")),
    ("criticalServicesAffected", Field("3.22")),
    ("incidentType", Token(&INCIDENT_TYPES)),
    ("otherIncidentTypes", Field("3.24")),
    ("threatsAndTechniques", Token(&THREAT_TECHNIQUES)),
    ("otherTechniqueTypes", Field("3.26")),
    ("affectedAreasProcesses", Field("3.27")),
    ("affectedInfraComponents", Token(&INFRASTRUCTURE)),
    ("affectedInfraComponentsInfo", Field("3.29")),
    ("impactFinancialInterests", Token(&FINANCIAL_INTEREST)),
    ("otherAuthoritiesReporting", Token(&OTHER_AUTHORITIES)),
    ("otherAuthoritiesSpecification", Field("3.32")),
    ("temporaryActionsMeasures", YesNo("3.33")),
    ("temporaryActionsMeasuresDscrptn", Field("3.34")),
    ("indicatorsOfCompromise", Field("3.35")),
    ("summaryOfChanges", NotKept),
    ("attachedFiles", NotKept),
];

const FINAL: &[(&str, CssfKey)] = &[
    ("incidentHighLevelRootCause", Token(&ROOT_CAUSES_HIGH_LEVEL)),
    ("incidentDetailedRootCause", Token(&ROOT_CAUSES_DETAILED)),
    (
        "incidentAdditionalRootCause",
        Token(&ROOT_CAUSES_ADDITIONAL),
    ),
    ("incidentRootCauseOtherTyp", Field("4.4")),
    ("incidentRootCauseInfo", Field("4.5")),
    ("incidentResolution", Field("4.6")),
    ("incidentRootCauseDate", Time("4.7")),
    ("incidentResolutionDate", Time("4.8")),
    ("incidentResolutionInfo", Field("4.9")),
    ("incidentResolutionAssessment", Field("4.10")),
    ("incidentResolutionAuthorities", Field("4.11")),
    ("incidentMatThresholdEcoImpact", Field("4.12")),
    ("amountCostsLosses", Field("4.13")),
    ("amountFinancialRecoveries", Field("4.14")),
    ("recurringIncidentRecurrence", Field("4.15")),
    ("recurringIncidentOccurrenceDate", Time("4.16")),
    ("summaryOfChanges", NotKept),
    ("attachedFiles", NotKept),
];

/// The sections of the payload, in the order of the stages.
pub const CSSF_DICTIR_V1_SECTIONS: [CssfSection; 3] = [
    CssfSection {
        key: "initialNotification",
        stage: Stage::Initial,
        keys: INITIAL,
    },
    CssfSection {
        key: "intermediateReport",
        stage: Stage::Intermediate,
        keys: INTERMEDIATE,
    },
    CssfSection {
        key: "finalReport",
        stage: Stage::Final,
        keys: FINAL,
    },
];

/// The keys of the header. Only the type, the version and the time are
/// read.
const HEADER: [&str; 6] = [
    "reportUid",
    "reportType",
    "version",
    "createdBy",
    "submittedBy",
    "creationTimestamp",
];

const REPORT_TYPE: &str = "DICTIR";
const VERSION: &str = "v1.0.0";

/// The name of the schema in an error.
const SCHEMA: &str = "the CSSF schema DICTIR v1.0.0";

/// How the template writes a time: UTC, to the second.
const UTC_FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";

/// A time as the template writes it.
const TIME_EXAMPLE: &str = "2026-03-02T08:10:00Z";

/// What the sections of a file hold.
#[derive(Default)]
struct Read {
    /// The draft of each section that holds a field of the template, by
    /// the place of the section.
    sections: [Option<Draft>; 3],
    /// Field 2.1, 1.3a and 1.6 of the initial section.
    initial: Draft,
    /// The report of the reclassification, when the file reclassifies the
    /// incident.
    reclassified: Option<Draft>,
    dropped: BTreeSet<&'static str>,
}

/// Map a DICTIR report to the CSSF, as the schema v1.0.0 describes it, to
/// a file of `tumult.incidents/v1`.
///
/// # Errors
/// Returns where in the file, and why, it is refused: JSON that does not
/// read, a key, a report type or a version this adapter does not know, a
/// value its field or the table of the CSSF does not take, a time that is
/// not RFC 3339, a payload with no report, or a reference, a LEI or a time
/// that is missing or does not match the options.
pub fn cssf_dictir_v1(bytes: &[u8], options: &Options) -> Result<Adapted, IncidentFileError> {
    let root = json::read(bytes)?;
    let top = object("", &root)?;
    refuse_unknown("", top, |key| key == "header" || key == "payload", SCHEMA)?;
    let header = object("header", required("", top, "header")?)?;
    refuse_unknown("header", header, |key| HEADER.contains(&key), SCHEMA)?;
    pinned(header, "reportType", REPORT_TYPE)?;
    pinned(header, "version", VERSION)?;
    let payload = object("payload", required("", top, "payload")?)?;
    let section_keys: Vec<&str> = CSSF_DICTIR_V1_SECTIONS.iter().map(|s| s.key).collect();
    refuse_unknown(
        "payload",
        payload,
        |key| section_keys.contains(&key),
        SCHEMA,
    )?;
    let Read {
        sections,
        initial,
        reclassified,
        mut dropped,
    } = read_sections(payload)?;
    let section_reports = sections.iter().flatten().count();
    let mut drafts: Vec<Draft> = sections.into_iter().flatten().chain(reclassified).collect();
    if drafts.is_empty() {
        return Err(error(
            "payload",
            "holds no report: no section has a field of the template",
        ));
    }
    let initial_at = key_at("payload", "initialNotification");
    let reference_at = key_at(&initial_at, "incidentFinancialEntityRefCode");
    let (reference, at) = reference(initial.text("2.1"), options, &reference_at)?;
    for draft in &mut drafts {
        draft.put("2.1", reference.clone(), &at, &mut dropped)?;
    }
    let lei_at = key_at(&initial_at, "financialEntityLei");
    let affected: Vec<Affected<'_>> = initial
        .text("1.6")
        .map(|lei| Affected {
            lei,
            at: lei_at.clone(),
        })
        .into_iter()
        .collect();
    let lei = entity_lei(options, &affected, initial.text("1.3a"), &lei_at)?;
    let at_ns = match options.submitted_at_ns {
        Some(ns) => ns,
        None => creation_time(header)?,
    };
    // The last section is the one the file was made for; a
    // reclassification is as new as it.
    let untimed = section_reports.saturating_sub(1);
    finish(&lei, &Sent { at_ns, untimed }, &drafts, dropped)
}

/// Check that the header names `wanted` as its `key`.
fn pinned(header: &Map<String, Value>, key: &str, wanted: &str) -> Result<(), IncidentFileError> {
    let at = key_at("header", key);
    let Some(text) = required("header", header, key)?.as_str() else {
        return Err(error(at, "is not text"));
    };
    if text == wanted {
        return Ok(());
    }
    Err(error(
        at,
        format!("is '{text}', but this adapter reads {wanted}"),
    ))
}

/// The time the file was made, from `creationTimestamp`.
fn creation_time(header: &Map<String, Value>) -> Result<i64, IncidentFileError> {
    let at = key_at("header", "creationTimestamp");
    let value = required("header", header, "creationTimestamp")?;
    let Some(text) = value.as_str() else {
        return Err(error(at, "is not text"));
    };
    rfc3339(text)
        .and_then(|time| time.timestamp_nanos_opt())
        .ok_or_else(|| {
            error(
                at,
                format!("'{text}' is not a date and time like {TIME_EXAMPLE}"),
            )
        })
}

/// The UTC time of `text`, a date and time of RFC 3339.
fn rfc3339(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// Read each section of the payload.
fn read_sections(payload: &Map<String, Value>) -> Result<Read, IncidentFileError> {
    let mut read = Read::default();
    for (place, section) in CSSF_DICTIR_V1_SECTIONS.iter().enumerate() {
        let Some(value) = payload.get(section.key) else {
            continue;
        };
        let at = key_at("payload", section.key);
        let map = object(&at, value)?;
        refuse_unknown(&at, map, |key| key_of(section, key).is_some(), SCHEMA)?;
        let mut draft = Draft::of(section.stage);
        let mut reclassified = false;
        let mut reasons = None;
        for &(key, target) in section.keys {
            let Some(value) = map.get(key).filter(|value| has_value(value)) else {
                continue;
            };
            let path = key_at(&at, key);
            match target {
                Reclassified => {
                    reclassified = value
                        .as_bool()
                        .ok_or_else(|| error(&path, "is not true or false"))?;
                }
                ReclassificationReasons => reasons = Some((value.clone(), path)),
                _ => put(&mut draft, target, value, &path, &mut read.dropped)?,
            }
        }
        if reclassified {
            let mut report = Draft::of(Stage::Reclassified);
            if let Some((reasons, path)) = reasons {
                report.put("2.10", reasons, &path, &mut read.dropped)?;
            }
            read.reclassified = Some(report);
        }
        if section.stage == Stage::Initial {
            read.initial = identity(&draft);
        }
        if draft.has_other_than(&["1.1", "2.1", "1.6"]) {
            read.sections[place] = Some(draft);
        }
    }
    Ok(read)
}

/// What the adapter does with `key` of `section`.
fn key_of(section: &CssfSection, key: &str) -> Option<CssfKey> {
    section
        .keys
        .iter()
        .find(|(from, _)| *from == key)
        .map(|(_, target)| *target)
}

/// The fields of the initial section that name the incident and the
/// entity: 2.1, 1.3a and 1.6.
fn identity(initial: &Draft) -> Draft {
    let mut identity = Draft::default();
    for (place, (id, value)) in &initial.0 {
        if ["2.1", "1.3a", "1.6"].contains(id) {
            identity.0.insert(*place, (*id, value.clone()));
        }
    }
    identity
}

/// Put the value of a key read as `target` into `draft`.
fn put(
    draft: &mut Draft,
    target: CssfKey,
    value: &Value,
    at: &str,
    dropped: &mut BTreeSet<&'static str>,
) -> Result<(), IncidentFileError> {
    let (id, value) = match target {
        Field(id) => (id, value.clone()),
        Time(id) => (id, utc_time(id, value, at)?),
        Token(table) => (table.field, tokens(table, value, at)?),
        YesNo(id) => (id, yes_no(id, value, at)?),
        SubmitterCode => {
            let is_lei = value.as_str().is_some_and(lei_is_valid);
            (if is_lei { "1.3a" } else { "1.3b" }, value.clone())
        }
        Reclassified | ReclassificationReasons | NotKept => return Ok(()),
    };
    draft.put(id, value, at, dropped)
}

/// An error at `at` of the field numbered `id`, with its name.
fn field_error(id: &str, at: &str, reason: &str) -> IncidentFileError {
    let name = field(id).map_or("", |spec| spec.name);
    error(at, format!("{reason} (field {id}: {name})"))
}

/// The text of a value read for the field numbered `id`.
fn text<'a>(id: &str, value: &'a Value, at: &str) -> Result<&'a str, IncidentFileError> {
    value
        .as_str()
        .ok_or_else(|| field_error(id, at, "is not text"))
}

/// A date and time of RFC 3339, as the template writes it: UTC, to the
/// second.
fn utc_time(id: &str, value: &Value, at: &str) -> Result<Value, IncidentFileError> {
    let text = text(id, value, at)?;
    let Some(time) = rfc3339(text) else {
        let reason = format!("'{text}' is not a date and time like {TIME_EXAMPLE}");
        return Err(field_error(id, at, &reason));
    };
    Ok(Value::from(time.format(UTC_FORMAT).to_string()))
}

/// `YES` or `NO` as true or false.
fn yes_no(id: &str, value: &Value, at: &str) -> Result<Value, IncidentFileError> {
    match text(id, value, at)? {
        "YES" => Ok(Value::Bool(true)),
        "NO" => Ok(Value::Bool(false)),
        other => {
            let reason = format!("'{other}' is not one of the values of the field");
            Err(field_error(id, at, &reason))
        }
    }
}

/// The token of the template for a token, or a list of tokens, of the
/// table. A value of another kind is left for the check of the field.
fn tokens(table: &ValueTable, value: &Value, at: &str) -> Result<Value, IncidentFileError> {
    let id = table.field;
    match value {
        Value::String(_) => Ok(Value::from(token(id, table, value, at)?)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| token(id, table, item, &format!("{at}[{i}]")).map(Value::from))
            .collect(),
        other => Ok(other.clone()),
    }
}

/// The token of the template for one token of the table.
fn token(
    id: &str,
    table: &ValueTable,
    value: &Value,
    at: &str,
) -> Result<&'static str, IncidentFileError> {
    let text = text(id, value, at)?;
    table.get(text).ok_or_else(|| {
        let reason = format!("'{text}' is not one of the values of the field");
        field_error(id, at, &reason)
    })
}
