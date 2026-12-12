//! Major ICT-related incidents in the file format `tumult.incidents/v1`
//! (DORA gap G8).
//!
//! A file names one financial entity by its LEI, the period it covers and
//! its incidents. Each incident is the reports the entity sent to its
//! competent authority, keyed by the field numbers of the incident
//! template of ITS (EU) 2025/302. Field 1.1 of a report gives its stage and
//! field 2.1 the reference of the incident, the same in every report. A
//! report gives the time it was sent (`submitted_at`) or, when its source
//! gives no time of its own, the latest time it was sent by
//! (`submitted_by`). A file with no incident says the entity had none in
//! the period.
//!
//! ```json
//! {
//!   "format": "tumult.incidents/v1",
//!   "lei": "529900T8BM49AURSDO55",
//!   "period": {"from": "2026-01-01", "to": "2026-12-31"},
//!   "incidents": [{
//!     "reports": [{
//!       "submitted_at": "2026-03-02T12:30:00Z",
//!       "its": {"1.1": "initial_notification", "2.1": "INC-2026-042",
//!               "2.2": "2026-03-02T08:10:00Z", "2.3": "2026-03-02T09:00:00Z",
//!               "2.5": ["critical_services_affected"], "2.7": "monitoring_systems"},
//!       "records": [{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}]
//!     }],
//!     "tumult": {"functions": ["cif-0001"], "tests": ["db-failover"]}
//!   }]
//! }
//! ```
//!
//! [`parse`] checks every value against the template ([`FIELDS`]): a closed
//! list takes one of its values, a time is UTC and ends in `Z`, a duration
//! is `DD:HH:MM` and a LEI has valid check digits. It drops the fields
//! Tumult does not keep: the contact persons (1.7 to 1.12) and the
//! indicators of compromise (3.35). A key that is not known, or that is
//! written twice, refuses the file.
//!
//! The [`adapters`] read the reports an entity sent to its authority, in
//! the file formats of Finansinspektionen (Sweden) and the CSSF
//! (Luxembourg), and make each into a file of this format.

pub mod adapters;
mod fields;
mod parse;
mod values;

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use serde_json::{Map, Value};

pub use fields::{field, FieldKind, FieldSpec, FIELDS, SUBMISSION_TYPES, TEXT_MAX_CHARS};

/// The value of `format` in a file of this format.
pub const FORMAT: &str = "tumult.incidents/v1";

/// A file of incidents, parsed and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct IncidentFile {
    /// The LEI of the financial entity the incidents affected.
    pub lei: String,
    /// The period the file covers.
    pub period: Period,
    /// The incidents, in the order of the file.
    pub incidents: Vec<Incident>,
    /// The fields the file held that Tumult does not keep, by number.
    pub dropped: BTreeSet<&'static str>,
}

/// The days a file covers, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// One incident: its reports and what it links to in Tumult.
#[derive(Debug, Clone, PartialEq)]
pub struct Incident {
    /// Field 2.1, the reference the financial entity gave the incident.
    /// With the LEI it is the key of the incident.
    pub reference: String,
    /// The reports, in the order of the file.
    pub reports: Vec<Report>,
    /// The functions, services, workloads and tests the incident touches.
    pub links: Links,
}

/// One report of an incident to the competent authority.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The stage, from field 1.1.
    pub stage: Stage,
    /// When the report was sent, in nanoseconds since the Unix epoch: the
    /// time its file gives, or the latest time it was sent by when the
    /// file gives no time of its own ([`Report::time_given`]).
    pub submitted_at_ns: i64,
    /// Whether the file gives the time the report was sent (`submitted_at`)
    /// or only the latest time it was sent by (`submitted_by`): a report to
    /// Finansinspektionen gives only its day, and a CSSF file one time for
    /// all its sections. A report is never called late by a time its file
    /// does not give.
    pub time_given: bool,
    /// The fields of the template the report holds.
    pub fields: Fields,
    /// What the entity did, with times: the records of activities of
    /// DORA Art. 11(8). Not a field of the template.
    pub records: Vec<Record>,
}

/// The stage of a report, from field 1.1. A later stage ranks higher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    Initial,
    Intermediate,
    Final,
    /// A major incident reclassified as non-major.
    Reclassified,
}

/// One entry of the records of activities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// When it happened, in nanoseconds since the Unix epoch.
    pub at_ns: i64,
    pub text: String,
}

/// What an incident touches in Tumult.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    /// Function ids of the register. None means the whole legal entity.
    pub functions: Vec<String>,
    /// Service names.
    pub services: Vec<String>,
    /// Workload names.
    pub workloads: Vec<String>,
    /// Experiment names: the tests that must pass after the incident.
    pub tests: Vec<String>,
}

/// The kind of thing a link names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Function,
    Service,
    Workload,
    Test,
}

/// The format of a file an import read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceFormat {
    /// `tumult.incidents/v1`.
    TumultV1,
    /// A report to Finansinspektionen (Sweden), DORA schema version 2:
    /// [`adapters::fi_se_v2`].
    FiSeV2,
    /// A DICTIR report to the CSSF (Luxembourg), version 1.0.0:
    /// [`adapters::cssf_dictir_v1`].
    CssfDictirV1,
}

/// The fields of one report, by number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields(BTreeMap<&'static str, FieldValue>);

/// The value of one field.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Text(String),
    /// A UTC time, in nanoseconds since the Unix epoch.
    Time(i64),
    /// A length of time, in minutes.
    Duration(u32),
    Choice(&'static str),
    Choices(Vec<&'static str>),
    Flag(bool),
    Count(u64),
    /// A percentage or an amount.
    Number(f64),
    Lei(String),
}

/// Why a file, or a stored part of one, was refused: where, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{at}: {reason}")]
pub struct IncidentFileError {
    /// Where in the file, such as `incidents[0].reports[1].its["2.2"]`.
    pub at: String,
    pub reason: String,
}

/// Parse and check a `tumult.incidents/v1` file.
///
/// # Errors
/// Returns where and why the file is refused.
pub fn parse(text: &str) -> Result<IncidentFile, IncidentFileError> {
    parse::parse(text)
}

impl IncidentFile {
    /// Check that no report is sent after `now_ns` by a time its file
    /// gives: a report is sent before it is imported. A time a report was
    /// sent by may be later, such as the end of the day of a report to
    /// Finansinspektionen sent today.
    ///
    /// # Errors
    /// Returns where the first report sent after `now_ns` is, and when it
    /// is sent.
    pub fn check_sent_before(&self, now_ns: i64) -> Result<(), IncidentFileError> {
        for (i, incident) in self.incidents.iter().enumerate() {
            let late = incident
                .reports
                .iter()
                .position(|report| report.time_given && report.submitted_at_ns > now_ns);
            let Some(r) = late else {
                continue;
            };
            return Err(parse::error(
                format!("incidents[{i}].reports[{r}].submitted_at"),
                format!(
                    "is {}, after the time now ({}): give the time the report was sent",
                    values::time_text(incident.reports[r].submitted_at_ns),
                    values::time_text(now_ns)
                ),
            ));
        }
        Ok(())
    }
}

impl Stage {
    /// Every stage, from the lowest rank to the highest.
    pub const ALL: [Self; 4] = [
        Self::Initial,
        Self::Intermediate,
        Self::Final,
        Self::Reclassified,
    ];

    /// The name of the stage in the lake.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Initial => "initial",
            Self::Intermediate => "intermediate",
            Self::Final => "final",
            Self::Reclassified => "reclassified",
        }
    }

    /// The stage named `name` in the lake.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.as_str() == name)
    }

    /// The rank of the stage: of two reports, the one of the higher rank
    /// is the newer.
    #[must_use]
    pub fn rank(self) -> u8 {
        match self {
            Self::Initial => 1,
            Self::Intermediate => 2,
            Self::Final => 3,
            Self::Reclassified => 4,
        }
    }

    /// The value of field 1.1 for the stage.
    fn submission_type(self) -> &'static str {
        match self {
            Self::Initial => SUBMISSION_TYPES[0],
            Self::Intermediate => SUBMISSION_TYPES[1],
            Self::Final => SUBMISSION_TYPES[2],
            Self::Reclassified => SUBMISSION_TYPES[3],
        }
    }
}

impl LinkKind {
    /// Every kind of link, in the order of the `tumult` block.
    pub const ALL: [Self; 4] = [Self::Function, Self::Service, Self::Workload, Self::Test];

    /// The name of the kind in the lake.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Service => "service",
            Self::Workload => "workload",
            Self::Test => "test",
        }
    }

    /// The kind named `name` in the lake.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// Check a target of a link of this kind as a file names it: a
    /// function is an `ict.entity.id`, any other target a name that is not
    /// empty. Whether the register holds the function is for the caller,
    /// which reads the register.
    ///
    /// # Errors
    /// Returns why the target is refused.
    pub fn check_target(self, target: &str) -> Result<(), String> {
        parse::check_target(self, target)
    }

    /// The key of the list of the kind in the `tumult` block of a file.
    fn block_key(self) -> &'static str {
        match self {
            Self::Function => "functions",
            Self::Service => "services",
            Self::Workload => "workloads",
            Self::Test => "tests",
        }
    }
}

impl SourceFormat {
    /// Every format an import reads.
    pub const ALL: [Self; 3] = [Self::TumultV1, Self::FiSeV2, Self::CssfDictirV1];

    /// The name of the format in the lake.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TumultV1 => "tumult-v1",
            Self::FiSeV2 => "fi-se-v2",
            Self::CssfDictirV1 => "cssf-dictir-v1",
        }
    }

    /// The format named `name` in the lake.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.as_str() == name)
    }
}

impl Links {
    /// The targets of the kind `kind`.
    fn targets(&self, kind: LinkKind) -> &[String] {
        match kind {
            LinkKind::Function => &self.functions,
            LinkKind::Service => &self.services,
            LinkKind::Workload => &self.workloads,
            LinkKind::Test => &self.tests,
        }
    }

    /// Every link, as its kind and its target, in the order of
    /// [`LinkKind::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = (LinkKind, &str)> {
        LinkKind::ALL.into_iter().flat_map(move |kind| {
            self.targets(kind)
                .iter()
                .map(move |target| (kind, target.as_str()))
        })
    }
}

impl Fields {
    /// The value of the field numbered `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&FieldValue> {
        self.0.get(id)
    }

    /// The stage, from field 1.1.
    #[must_use]
    pub fn stage(&self) -> Option<Stage> {
        let Some(FieldValue::Choice(token)) = self.get("1.1") else {
            return None;
        };
        Stage::ALL
            .into_iter()
            .find(|stage| stage.submission_type() == *token)
    }

    /// Field 2.1, the reference the financial entity gave the incident.
    #[must_use]
    pub fn reference(&self) -> Option<&str> {
        self.text("2.1")
    }

    /// Field 3.1, the reference the competent authority gave the incident.
    #[must_use]
    pub fn authority_reference(&self) -> Option<&str> {
        self.text("3.1")
    }

    fn text(&self, id: &str) -> Option<&str> {
        let Some(FieldValue::Text(text)) = self.get(id) else {
            return None;
        };
        Some(text)
    }

    /// The fields as a JSON object, by number.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let map: Map<String, Value> = self
            .0
            .iter()
            .map(|(id, value)| ((*id).to_string(), value.to_json()))
            .collect();
        Value::Object(map)
    }

    /// The fields from the JSON object of [`Fields::to_json`], checked as
    /// a file is.
    ///
    /// # Errors
    /// Returns where and why the text is refused.
    pub fn from_json(text: &str) -> Result<Self, IncidentFileError> {
        let its = serde_json::from_str(text)
            .map_err(|cause| parse::error("fields", cause.to_string()))?;
        parse::parse_fields("fields", its, &mut BTreeSet::new())
    }
}

impl Report {
    /// The report as a JSON object: its stage, time, fields and records.
    /// The time is `submitted_at` when the file gives it, else
    /// `submitted_by`, as a file writes it. The keys are in order, so the
    /// text is the same in every build.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("fields".into(), self.fields.to_json());
        map.insert("records".into(), records_to_json(&self.records));
        map.insert("stage".into(), Value::from(self.stage.as_str()));
        let sent = if self.time_given {
            "submitted_at"
        } else {
            "submitted_by"
        };
        map.insert(
            sent.into(),
            Value::from(values::time_text(self.submitted_at_ns)),
        );
        Value::Object(map)
    }
}

/// The records as a JSON list.
#[must_use]
pub fn records_to_json(records: &[Record]) -> Value {
    records
        .iter()
        .map(|record| {
            let mut map = Map::new();
            map.insert("at".into(), Value::from(values::time_text(record.at_ns)));
            map.insert("text".into(), Value::from(record.text.as_str()));
            Value::Object(map)
        })
        .collect()
}

/// The records from the JSON list of [`records_to_json`], checked as a
/// file is.
///
/// # Errors
/// Returns where and why the text is refused.
pub fn records_from_json(text: &str) -> Result<Vec<Record>, IncidentFileError> {
    let raw =
        serde_json::from_str(text).map_err(|cause| parse::error("records", cause.to_string()))?;
    parse::parse_records("records", raw)
}
