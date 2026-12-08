//! Reading a file: its JSON shape first, then the checks of each part.
//! Every error says where in the file it is.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use chrono::NaiveDate;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::Value;

use super::fields::{field, FieldSpec, REFERENCE, SUBMISSION};
use super::values::{check_lei, check_text, parse_time, parse_value, time_text, TIME_REASON};
use super::{
    FieldValue, Fields, Incident, IncidentFile, IncidentFileError, LinkKind, Links, Period, Record,
    Report, FORMAT,
};
use crate::compliance::check_entity_id;

/// How a day is written.
const DAY_FORMAT: &str = "%Y-%m-%d";

/// The one key read before the rest: a file of another format is refused
/// by its format, not by its first key this format does not have.
#[derive(Deserialize)]
struct Probe {
    format: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(rename = "format")]
    _format: IgnoredAny,
    lei: String,
    period: RawPeriod,
    incidents: Vec<RawIncident>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPeriod {
    from: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIncident {
    reports: Vec<RawReport>,
    #[serde(default)]
    tumult: RawLinks,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReport {
    #[serde(default)]
    submitted_at: Option<String>,
    #[serde(default)]
    submitted_by: Option<String>,
    its: ItsMap,
    #[serde(default)]
    records: Vec<RawRecord>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawRecord {
    at: String,
    text: String,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawLinks {
    functions: Vec<String>,
    services: Vec<String>,
    workloads: Vec<String>,
    tests: Vec<String>,
}

/// The fields of a report as the file writes them, in its order. A key
/// written twice refuses the file: JSON would keep the last of the two
/// and say nothing.
pub(super) struct ItsMap(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for ItsMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ItsVisitor)
    }
}

struct ItsVisitor;

impl<'de> Visitor<'de> for ItsVisitor {
    type Value = ItsMap;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("an object of the fields of a report, by number")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ItsMap, A::Error> {
        let mut entries: Vec<(String, Value)> = Vec::new();
        let mut seen = BTreeSet::new();
        while let Some((key, value)) = map.next_entry::<String, Value>()? {
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom(format!("field {key} is written twice")));
            }
            entries.push((key, value));
        }
        Ok(ItsMap(entries))
    }
}

pub(super) fn error(at: impl Into<String>, reason: impl Into<String>) -> IncidentFileError {
    IncidentFileError {
        at: at.into(),
        reason: reason.into(),
    }
}

/// An error of the JSON of the file: it says the line and the column.
fn syntax(cause: &serde_json::Error) -> IncidentFileError {
    error("file", cause.to_string())
}

pub(super) fn parse(text: &str) -> Result<IncidentFile, IncidentFileError> {
    check_format(text)?;
    let RawFile {
        lei,
        period,
        incidents: raw,
        ..
    } = serde_json::from_str(text).map_err(|cause| syntax(&cause))?;
    check_lei(&lei).map_err(|reason| error("lei", reason))?;
    let period = parse_period(&period)?;
    let mut dropped = BTreeSet::new();
    let mut incidents: Vec<Incident> = Vec::with_capacity(raw.len());
    let mut first_of: BTreeMap<String, usize> = BTreeMap::new();
    for (i, incident) in raw.into_iter().enumerate() {
        let at = format!("incidents[{i}]");
        let incident = parse_incident(&at, &lei, incident, &mut dropped)?;
        if let Some(first) = first_of.insert(incident.reference.clone(), i) {
            return Err(error(
                at,
                format!(
                    "the incident '{}' is also incidents[{first}]: put all its reports in one entry",
                    incident.reference
                ),
            ));
        }
        incidents.push(incident);
    }
    Ok(IncidentFile {
        lei,
        period,
        incidents,
        dropped,
    })
}

fn check_format(text: &str) -> Result<(), IncidentFileError> {
    let probe: Probe = serde_json::from_str(text).map_err(|cause| syntax(&cause))?;
    match probe.format.as_deref() {
        Some(FORMAT) => Ok(()),
        Some(other) => Err(error(
            "format",
            format!("is '{other}', but this build reads {FORMAT}"),
        )),
        None => Err(error(
            "format",
            format!("is missing: a file of incidents starts with \"format\": \"{FORMAT}\""),
        )),
    }
}

fn parse_period(raw: &RawPeriod) -> Result<Period, IncidentFileError> {
    let from = parse_day(&raw.from).map_err(|reason| error("period.from", reason))?;
    let to = parse_day(&raw.to).map_err(|reason| error("period.to", reason))?;
    if to < from {
        return Err(error(
            "period",
            format!("ends on {to}, before it starts on {from}"),
        ));
    }
    Ok(Period { from, to })
}

fn parse_day(text: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(text, DAY_FORMAT)
        .ok()
        .filter(|day| day.format(DAY_FORMAT).to_string() == text)
        .ok_or_else(|| format!("'{text}' is not a day like 2026-01-31"))
}

fn parse_incident(
    at: &str,
    lei: &str,
    raw: RawIncident,
    dropped: &mut BTreeSet<&'static str>,
) -> Result<Incident, IncidentFileError> {
    let mut reports: Vec<Report> = Vec::with_capacity(raw.reports.len());
    for (r, raw_report) in raw.reports.into_iter().enumerate() {
        let at = format!("{at}.reports[{r}]");
        let report = parse_report(&at, lei, raw_report, dropped)?;
        check_same_incident(&at, &reports, &report)?;
        reports.push(report);
    }
    let Some(first) = reports.first() else {
        return Err(error(
            format!("{at}.reports"),
            "an incident needs at least one report",
        ));
    };
    let reference = first.fields.reference().unwrap_or_default().to_string();
    let links = parse_links(&format!("{at}.tumult"), raw.tumult)?;
    Ok(Incident {
        reference,
        reports,
        links,
    })
}

/// Check that `report` names the incident of the reports before it, and
/// is not a second report of one stage at one time.
fn check_same_incident(
    at: &str,
    before: &[Report],
    report: &Report,
) -> Result<(), IncidentFileError> {
    let reference = report.fields.reference();
    if let Some(first) = before.first().and_then(|first| first.fields.reference()) {
        if reference != Some(first) {
            return Err(error(
                format!("{at}.its[\"{}\"]", REFERENCE.id),
                format!(
                    "is '{}', but the first report of the incident has '{first}'",
                    reference.unwrap_or_default()
                ),
            ));
        }
    }
    let twice = before
        .iter()
        .any(|seen| seen.stage == report.stage && seen.submitted_at_ns == report.submitted_at_ns);
    if twice {
        return Err(error(
            at,
            format!(
                "is a second {} report submitted at {}",
                report.stage.as_str(),
                time_text(report.submitted_at_ns)
            ),
        ));
    }
    Ok(())
}

/// When a report was sent, and whether its file gives that time: the time
/// of `submitted_at`, or the latest time of `submitted_by`. A report gives
/// one of the two.
fn submission(
    at: &str,
    given: Option<&str>,
    by: Option<&str>,
) -> Result<(i64, bool), IncidentFileError> {
    let (key, text, time_given) = match (given, by) {
        (Some(text), None) => ("submitted_at", text, true),
        (None, Some(text)) => ("submitted_by", text, false),
        (Some(_), Some(_)) => {
            return Err(error(
                at,
                "gives both submitted_at and submitted_by: give one of the two",
            ))
        }
        (None, None) => {
            return Err(error(
                at,
                "gives neither submitted_at nor submitted_by: give the time the report was \
                 sent, or the latest time it was sent by",
            ))
        }
    };
    let ns = parse_time(text).ok_or_else(|| error(format!("{at}.{key}"), TIME_REASON))?;
    Ok((ns, time_given))
}

fn parse_report(
    at: &str,
    lei: &str,
    raw: RawReport,
    dropped: &mut BTreeSet<&'static str>,
) -> Result<Report, IncidentFileError> {
    let (submitted_at_ns, time_given) =
        submission(at, raw.submitted_at.as_deref(), raw.submitted_by.as_deref())?;
    let its_at = format!("{at}.its");
    let fields = parse_fields(&its_at, raw.its, dropped)?;
    let Some(stage) = fields.stage() else {
        return Err(error(&its_at, missing(SUBMISSION)));
    };
    if fields.reference().is_none() {
        return Err(error(&its_at, missing(REFERENCE)));
    }
    if let Some(FieldValue::Lei(affected)) = fields.get("1.6") {
        if affected != lei {
            return Err(error(
                format!("{its_at}[\"1.6\"]"),
                format!("names the entity {affected}, but the file is of {lei}"),
            ));
        }
    }
    let records = parse_records(&format!("{at}.records"), raw.records)?;
    Ok(Report {
        stage,
        submitted_at_ns,
        time_given,
        fields,
        records,
    })
}

fn missing(spec: &FieldSpec) -> String {
    format!("field {} ({}) is missing", spec.id, spec.name)
}

/// The fields of `its`, each checked against the template. A field Tumult
/// does not keep goes into `dropped`.
pub(super) fn parse_fields(
    at: &str,
    its: ItsMap,
    dropped: &mut BTreeSet<&'static str>,
) -> Result<Fields, IncidentFileError> {
    let mut fields = BTreeMap::new();
    for (key, value) in its.0 {
        let field_at = || format!("{at}[\"{key}\"]");
        let Some(spec) = field(&key) else {
            return Err(error(
                field_at(),
                "is not a field of the incident template of ITS 2025/302",
            ));
        };
        match parse_value(spec.kind, &value) {
            Ok(Some(value)) => {
                fields.insert(spec.id, value);
            }
            Ok(None) => {
                dropped.insert(spec.id);
            }
            Err(reason) => return Err(error(field_at(), reason)),
        }
    }
    Ok(Fields(fields))
}

pub(super) fn parse_records(
    at: &str,
    raw: Vec<RawRecord>,
) -> Result<Vec<Record>, IncidentFileError> {
    raw.into_iter()
        .enumerate()
        .map(|(i, record)| {
            let at_ns = parse_time(&record.at)
                .ok_or_else(|| error(format!("{at}[{i}].at"), TIME_REASON))?;
            check_text(&record.text).map_err(|reason| error(format!("{at}[{i}].text"), reason))?;
            Ok(Record {
                at_ns,
                text: record.text,
            })
        })
        .collect()
}

fn parse_links(at: &str, raw: RawLinks) -> Result<Links, IncidentFileError> {
    let links = Links {
        functions: raw.functions,
        services: raw.services,
        workloads: raw.workloads,
        tests: raw.tests,
    };
    for kind in LinkKind::ALL {
        let mut seen = BTreeSet::new();
        for (i, target) in links.targets(kind).iter().enumerate() {
            let target_at = format!("{at}.{}[{i}]", kind.block_key());
            check_target(kind, target).map_err(|reason| error(&target_at, reason))?;
            if !seen.insert(target) {
                return Err(error(target_at, format!("names '{target}' twice")));
            }
        }
    }
    Ok(links)
}

/// Check one target of a link: a function is an id of the register, any
/// other target a name that is not empty.
pub(super) fn check_target(kind: LinkKind, target: &str) -> Result<(), String> {
    if kind == LinkKind::Function {
        return check_entity_id(target).map_err(|cause| cause.to_string());
    }
    if target.trim().is_empty() {
        return Err("is empty".into());
    }
    Ok(())
}
