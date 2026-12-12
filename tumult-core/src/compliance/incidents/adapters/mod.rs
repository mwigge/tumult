//! Adapters: an incident report as a competent authority takes it, made
//! into a file of `tumult.incidents/v1`.
//!
//! Two authorities publish a JSON Schema for the reports they take:
//! Finansinspektionen in Sweden ([`fi_se_v2`], DORA schemas of version 2,
//! one file per report) and the CSSF in Luxembourg ([`cssf_dictir_v1`],
//! DICTIR v1.0.0, one file of up to three sections). An adapter maps the
//! keys of the file to the field numbers of the template and the tokens of
//! each closed list to the tokens of [`FIELDS`]. Then it reads its own
//! output with [`parse`](fn@super::parse), so a mapped file
//! passes the same checks as any other file of the format.
//!
//! An adapter never guesses. A key, a version or a closed-list value it
//! does not know refuses the file, and the error names the key, the field
//! and the value. An empty text is no value. The contact persons (1.7 to
//! 1.12) and the indicators of compromise (3.35) never reach the output:
//! like the parser, the adapter lists them in `dropped`. A key that is no
//! field of the template, such as a list of attached files, is not kept.

mod cssf;
mod cssf_values;
mod fi_se;
mod json;

use std::collections::{BTreeMap, BTreeSet};

use chrono::DateTime;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

pub use cssf::{cssf_dictir_v1, CssfKey, CssfSection, CSSF_DICTIR_V1_SECTIONS};
pub use cssf_values::CSSF_VALUES;
pub use fi_se::{fi_se_v2, FI_SE_V2_KEYS, FI_SE_V2_ROW_KEYS, FI_SE_V2_SCHEMAS};

use super::fields::SUBMISSION;
use super::parse::error;
use super::values::{check_lei, parse_value, time_text};
use super::{IncidentFile, IncidentFileError, Stage, FIELDS, FORMAT};

/// What the caller states when the file of the authority does not say it.
/// A value the file gives too must be the same.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The LEI of the entity the incident affected. A report of several
    /// affected entities needs it to pick one.
    pub lei: Option<String>,
    /// Field 2.1, the reference the financial entity gave the incident. A
    /// CSSF file of only later sections does not hold it.
    pub reference: Option<String>,
    /// When the report was sent, in nanoseconds since the Unix epoch. It
    /// takes the place of the day or the time the file gives. A section
    /// of a CSSF file before its last still has no time of its own.
    pub submitted_at_ns: Option<i64>,
}

/// A file of an authority, made into a file of `tumult.incidents/v1`.
#[derive(Debug, Clone, PartialEq)]
pub struct Adapted {
    /// The file of `tumult.incidents/v1`, as JSON text: one incident and
    /// no link. Its period is the day the reports were sent.
    pub document: String,
    /// The same file, parsed and checked. Its `dropped` lists the fields
    /// the file of the authority held that Tumult does not keep.
    pub file: IncidentFile,
}

/// How the tokens of one closed list of an authority map to the tokens of
/// a field of the template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueTable {
    /// The number of the field, such as `2.7`.
    pub field: &'static str,
    /// Each token of the authority, with the token of the field.
    pub values: &'static [(&'static str, &'static str)],
}

impl ValueTable {
    /// The token of the field for the token `token` of the authority.
    fn get(&self, token: &str) -> Option<&'static str> {
        self.values
            .iter()
            .find(|(from, _)| *from == token)
            .map(|(_, to)| *to)
    }
}

/// The place of field 1.1 in the template: the first.
const SUBMISSION_PLACE: usize = 0;

/// The fields of one report as an adapter maps them, by their place in the
/// template, so the output lists them in the order of the template.
#[derive(Debug, Default)]
struct Draft(BTreeMap<usize, (&'static str, Value)>);

impl Draft {
    /// A report of `stage`: field 1.1 only.
    fn of(stage: Stage) -> Self {
        let mut draft = Self::default();
        let token = Value::from(stage.submission_type());
        draft.0.insert(SUBMISSION_PLACE, (SUBMISSION.id, token));
        draft
    }

    /// Put `value`, read at `at` in the file, as the field numbered `id`,
    /// once it passes the check of the field. A field Tumult does not keep
    /// goes into `dropped` instead.
    fn put(
        &mut self,
        id: &'static str,
        value: Value,
        at: &str,
        dropped: &mut BTreeSet<&'static str>,
    ) -> Result<(), IncidentFileError> {
        let Some((place, spec)) = FIELDS.iter().enumerate().find(|(_, spec)| spec.id == id) else {
            return Err(error(at, format!("maps to {id}, which is not a field")));
        };
        let checked = parse_value(spec.kind, &value)
            .map_err(|reason| error(at, format!("{reason} (field {id}: {})", spec.name)))?;
        if checked.is_none() {
            dropped.insert(spec.id);
            return Ok(());
        }
        self.0.insert(place, (spec.id, value));
        Ok(())
    }

    /// The value of the field numbered `id`.
    fn get(&self, id: &str) -> Option<&Value> {
        self.0
            .values()
            .find(|(field, _)| *field == id)
            .map(|(_, value)| value)
    }

    /// The text of the field numbered `id`.
    fn text(&self, id: &str) -> Option<&str> {
        self.get(id).and_then(Value::as_str)
    }

    /// Whether the report holds a field other than those named in `ids`.
    fn has_other_than(&self, ids: &[&str]) -> bool {
        self.0.values().any(|(id, _)| !ids.contains(id))
    }
}

/// The fields of a draft as a JSON object, in the order of the template.
struct Its<'a>(&'a Draft);

impl Serialize for Its<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0 .0.len()))?;
        for (id, value) in self.0 .0.values() {
            map.serialize_entry(id, value)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
struct Document<'a> {
    format: &'static str,
    lei: &'a str,
    period: Period<'a>,
    incidents: [Incident<'a>; 1],
}

#[derive(Serialize)]
struct Period<'a> {
    from: &'a str,
    to: &'a str,
}

#[derive(Serialize)]
struct Incident<'a> {
    reports: Vec<Report<'a>>,
}

#[derive(Serialize)]
struct Report<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    submitted_at: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    submitted_by: Option<&'a str>,
    its: Its<'a>,
}

/// When the reports of a file of an authority were sent.
struct Sent {
    /// The time of the file, or of the option.
    at_ns: i64,
    /// How many reports, from the first, the file gives no time of their
    /// own: each was sent by `at_ns` at the latest.
    untimed: usize,
}

/// Write the reports of one incident of `lei`, sent as `sent` says, as a
/// file of `tumult.incidents/v1`, and read it back with the parser.
fn finish(
    lei: &str,
    sent: &Sent,
    drafts: &[Draft],
    dropped: BTreeSet<&'static str>,
) -> Result<Adapted, IncidentFileError> {
    let submitted_at = time_text(sent.at_ns);
    let day = DateTime::from_timestamp_nanos(sent.at_ns)
        .format("%Y-%m-%d")
        .to_string();
    let document = Document {
        format: FORMAT,
        lei,
        period: Period {
            from: &day,
            to: &day,
        },
        incidents: [Incident {
            reports: drafts
                .iter()
                .enumerate()
                .map(|(place, draft)| {
                    let untimed = place < sent.untimed;
                    Report {
                        submitted_at: (!untimed).then_some(submitted_at.as_str()),
                        submitted_by: untimed.then_some(submitted_at.as_str()),
                        its: Its(draft),
                    }
                })
                .collect(),
        }],
    };
    let mut text = serde_json::to_string_pretty(&document)
        .map_err(|cause| error("file", cause.to_string()))?;
    text.push('\n');
    let mut file = super::parse(&text)?;
    file.dropped.extend(dropped);
    Ok(Adapted {
        document: text,
        file,
    })
}

/// `key` inside the object at `at`.
fn key_at(at: &str, key: &str) -> String {
    if at.is_empty() {
        return key.to_string();
    }
    format!("{at}.{key}")
}

/// The object `value`, found at `at`.
fn object<'a>(at: &str, value: &'a Value) -> Result<&'a Map<String, Value>, IncidentFileError> {
    value
        .as_object()
        .ok_or_else(|| error(if at.is_empty() { "file" } else { at }, "is not an object"))
}

/// The value of `key` in the object at `at`, which the file must hold.
fn required<'a>(
    at: &str,
    map: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Value, IncidentFileError> {
    map.get(key)
        .ok_or_else(|| error(key_at(at, key), "is missing"))
}

/// Refuse the object at `at` when it holds a key `known` does not take.
/// Of several such keys, the first in sort order is named.
fn refuse_unknown(
    at: &str,
    map: &Map<String, Value>,
    known: impl Fn(&str) -> bool,
    schema: &str,
) -> Result<(), IncidentFileError> {
    match map.keys().filter(|key| !known(key.as_str())).min() {
        Some(key) => Err(error(key_at(at, key), format!("is not a key of {schema}"))),
        None => Ok(()),
    }
}

/// Whether `value` holds a value: an empty text holds none.
fn has_value(value: &Value) -> bool {
    value.as_str() != Some("")
}

/// The reference of the incident: field 2.1 of the file, or of the
/// options when the file has none. Returns the value and where it was
/// read.
fn reference(
    from_file: Option<&str>,
    options: &Options,
    missing_at: &str,
) -> Result<(Value, String), IncidentFileError> {
    let option = options.reference.as_deref().filter(|text| !text.is_empty());
    match (from_file, option) {
        (Some(file), Some(option)) if file != option => Err(error(
            "options.reference",
            format!("is '{option}', but the file names the incident '{file}' (field 2.1)"),
        )),
        (Some(file), _) => Ok((Value::from(file), missing_at.to_string())),
        (None, Some(option)) => Ok((Value::from(option), "options.reference".to_string())),
        (None, None) => Err(error(
            missing_at,
            "is missing: field 2.1 (Incident reference code of the financial entity) names \
             the incident; give it with the option reference",
        )),
    }
}

/// An affected entity a file names: its LEI (field 1.6) and where.
struct Affected<'a> {
    lei: &'a str,
    at: String,
}

/// The LEI of the entity of the file. Field 1.6 names the affected
/// entity; ITS 2025/302 gives it only when it is not the submitting
/// entity, so with no 1.6 the entity is the submitting entity (field
/// 1.3a). The option picks one of several affected entities, or names the
/// entity when the file names none.
fn entity_lei(
    options: &Options,
    affected: &[Affected<'_>],
    submitting: Option<&str>,
    missing_at: &str,
) -> Result<String, IncidentFileError> {
    let mut seen = BTreeSet::new();
    for entity in affected {
        if !seen.insert(entity.lei) {
            return Err(error(&entity.at, format!("names {} twice", entity.lei)));
        }
    }
    let Some(option) = options.lei.as_deref() else {
        return lei_of_the_file(affected, submitting, missing_at);
    };
    check_lei(option).map_err(|reason| error("options.lei", reason))?;
    let named: Vec<&str> = affected.iter().map(|entity| entity.lei).collect();
    if named.contains(&option) {
        return Ok(option.to_string());
    }
    match (named.as_slice(), submitting) {
        ([], None) => Ok(option.to_string()),
        ([], Some(submitting)) if submitting == option => Ok(option.to_string()),
        ([], Some(submitting)) => Err(error(
            "options.lei",
            format!(
                "is '{option}', but the file is of the submitting entity {submitting} (field \
                 1.3a), as it names no affected entity"
            ),
        )),
        ([one], _) => Err(error(
            "options.lei",
            format!("is '{option}', but the file names the affected entity {one} (field 1.6)"),
        )),
        (several, _) => Err(error(
            "options.lei",
            format!(
                "is '{option}', but the file names the affected entities {} (field 1.6)",
                several.join(", ")
            ),
        )),
    }
}

/// The LEI of the entity of the file, with no option to pick one.
fn lei_of_the_file(
    affected: &[Affected<'_>],
    submitting: Option<&str>,
    missing_at: &str,
) -> Result<String, IncidentFileError> {
    match (affected, submitting) {
        ([one], _) => Ok(one.lei.to_string()),
        ([], Some(submitting)) => Ok(submitting.to_string()),
        ([], None) => Err(error(
            missing_at,
            "is missing: neither field 1.6 nor field 1.3a names the LEI of the entity; give it \
             with the option lei",
        )),
        (several, _) => {
            let leis: Vec<&str> = several.iter().map(|entity| entity.lei).collect();
            Err(error(
                missing_at,
                format!(
                    "names {} affected entities ({}): pick one with the option lei",
                    leis.len(),
                    leis.join(", ")
                ),
            ))
        }
    }
}
