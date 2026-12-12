//! The DORA catalogue in OSCAL 1.2.1: a catalog with a control per row of
//! the requirement registry, and two profiles that take rows from it.
//!
//! The catalog has a group per act. The group `dora` holds a group per
//! article (`dora.art24`), and each of those holds its rows. The group
//! `rts1774` holds the rows of RTS 2024/1774. The back matter holds each
//! act with its ELI and its text. A control is one row
//! ([`super::catalogue::Requirement`]):
//!
//! - `label` is the cite, `sort-id` the place of the row in the registry,
//!   and `alt-identifier` each older id of the row.
//! - The other fields of the row are props in [`TUMULT_NS`].
//! - One link goes to the ELI of the article, one to the paragraph in the
//!   Official Journal.
//! - The `statement` is the house reading of the paragraph, not the text
//!   of the law. The statement of Art. 25(1) lists its test types.
//! - `guidance` is the note of the row, when it has one, and `overview`
//!   the dated citation of its paragraph, when there is one.
//! - The `assessment-method` says how evidence of the row is chosen: TEST
//!   for a test that ran, EXAMINE for a record, a register or telemetry.
//! - Each plan scenario the row needs a test of is an
//!   `assessment-objective`.
//!
//! The profile `full` takes the rows that apply to a full-framework entity
//! with no flags set. The profile `core` takes the core rows of it: those
//! of weight [`CORE_WEIGHT_MIN`] or more, which such an entity is expected
//! to hold at Operating.
//!
//! The ids are the same on every build. A document has a UUID v5 in
//! [`namespace`] (v5 of [`TUMULT_NS`] in the URL namespace): the name is
//! the document itself as compact JSON, with the nil UUID in its own place.
//! So the UUID changes when the document does, and only then. An act in the
//! back matter has the UUID v5 of `act/<key>`, the same in every version.
//! No document names a person or a party.

use serde::Serialize;
use tumult_core::compliance::{
    self as registry, act, ComplianceFramework, EliError, EntityProfile, IncidentFact, LawRef,
    ARTICLES, CITATIONS, CORE_WEIGHT_MIN, EVIDENCE_DISCLAIMER, OLD_IDS, REQUIREMENTS,
    REQUIREMENTS_DATE, REQUIREMENTS_VERSION, SCENARIOS,
};
use uuid::Uuid;

use super::catalogue::{self, Requirement};
use super::test_types::{self, TEST_TYPES};
use crate::oscal::{
    BackMatter, Catalog, CatalogDocument, Control, DocumentId, Group, Import, Link, Merge,
    Metadata, Part, Profile, ProfileDocument, Property, Resource, Rlink, SelectControls,
    OSCAL_VERSION, RMF_NS, TUMULT_NS,
};

/// Why an export could not be built.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// A row of the registry is no reference to the law.
    #[error("a row of the registry has no link to the law: {0}")]
    Law(#[from] EliError),
    /// The document could not be written as JSON.
    #[error("the document could not be written as JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// The namespace of the UUIDs of the exports.
#[must_use]
pub fn namespace() -> Uuid {
    Uuid::new_v5(&Uuid::NAMESPACE_URL, TUMULT_NS.as_bytes())
}

/// The UUID of a document: v5 of its compact JSON, which holds the nil
/// UUID in its own place.
pub(crate) fn document_uuid(body: &impl Serialize) -> Result<Uuid, serde_json::Error> {
    Ok(Uuid::new_v5(&namespace(), &serde_json::to_vec(body)?))
}

/// The UUID of an act in the back matter.
fn act_uuid(key: &str) -> Uuid {
    Uuid::new_v5(&namespace(), format!("act/{key}").as_bytes())
}

/// The name of the file of the catalog, with the registry version.
#[must_use]
pub fn catalog_file_name() -> String {
    format!("tumult-dora-catalog-{REQUIREMENTS_VERSION}.oscal.json")
}

/// Said in the remarks of every document.
const READING: &str = "Each statement is the house reading of a paragraph, not the text of \
     the law. Each control links the ELI of its article and the paragraph in the Official \
     Journal.";

fn metadata(title: &str, remarks: String) -> Metadata {
    Metadata {
        title: title.to_owned(),
        last_modified: REQUIREMENTS_DATE.to_owned(),
        version: REQUIREMENTS_VERSION.to_owned(),
        oscal_version: OSCAL_VERSION.to_owned(),
        links: Vec::new(),
        remarks: Some(remarks),
    }
}

/// The catalog.
///
/// # Errors
///
/// [`ExportError`] when a row is no reference to the law, or the document
/// cannot be written as JSON.
pub fn catalog() -> Result<CatalogDocument, ExportError> {
    let mut metadata = metadata(
        "DORA requirement catalogue of Tumult",
        format!("{READING}\n\n{EVIDENCE_DISCLAIMER}"),
    );
    metadata.links.push(Link {
        href: catalogue::file_name(),
        rel: Some("alternate".to_owned()),
        media_type: Some("application/json".to_owned()),
        text: Some("The same catalogue as Tumult JSON".to_owned()),
    });
    let (groups, acts) = groups()?;
    let mut doc = CatalogDocument {
        catalog: Catalog {
            uuid: Uuid::nil(),
            metadata,
            groups,
            back_matter: Some(BackMatter {
                resources: acts.into_iter().map(resource).collect(),
            }),
        },
    };
    doc.catalog.uuid = document_uuid(&doc)?;
    Ok(doc)
}

/// The groups of the catalog, and the acts they read in that order.
fn groups() -> Result<(Vec<Group>, Vec<&'static registry::Act>), ExportError> {
    let dora = act("dora").ok_or_else(|| unknown_act("dora"))?;
    let mut articles = Vec::new();
    let mut acts = vec![dora];
    let mut act_groups = Vec::new();
    for (key, title) in ARTICLES {
        let controls = controls_of(key)?;
        let Some(rts) = act(key) else {
            articles.push(article_group(key, title, controls)?);
            continue;
        };
        act_groups.push(act_group(rts, Vec::new(), controls));
        acts.push(rts);
    }
    let mut groups = vec![act_group(dora, articles, Vec::new())];
    groups.extend(act_groups);
    Ok((groups, acts))
}

fn unknown_act(key: &str) -> EliError {
    EliError::UnknownAct {
        reference: key.to_owned(),
        key: key.to_owned(),
    }
}

/// The group of an act: its article groups, or its rows.
fn act_group(act: &registry::Act, groups: Vec<Group>, controls: Vec<Control>) -> Group {
    Group {
        id: act.key.to_owned(),
        title: act.title.to_owned(),
        links: vec![Link {
            href: format!("#{}", act_uuid(act.key)),
            rel: Some("reference".to_owned()),
            media_type: None,
            text: Some(act.short_name.to_owned()),
        }],
        parts: Vec::new(),
        groups,
        controls,
    }
}

/// The group of a DORA article, with the dated citation of the article as
/// its overview.
fn article_group(key: &str, title: &str, controls: Vec<Control>) -> Result<Group, ExportError> {
    let id = format!("dora.art{key}");
    let law = LawRef::parse(&id)?;
    Ok(Group {
        title: title.to_owned(),
        links: vec![Link {
            href: law.article_eli(),
            rel: Some("reference".to_owned()),
            media_type: None,
            text: None,
        }],
        parts: overview(&id, &format!("Art. {key}")).into_iter().collect(),
        groups: Vec::new(),
        controls,
        id,
    })
}

/// The controls of the rows of an article key, in registry order.
fn controls_of(key: &str) -> Result<Vec<Control>, ExportError> {
    REQUIREMENTS
        .iter()
        .enumerate()
        .filter(|(_, row)| row.article == key)
        .map(|(position, row)| control(row, position + 1))
        .collect()
}

/// The dated DORA citation of a cite, such as `Art. 24(6)`, as an
/// overview part of the group or control `id`.
fn overview(id: &str, cite: &str) -> Option<Part> {
    let citation = CITATIONS
        .iter()
        .find(|c| c.framework == ComplianceFramework::Dora && c.control_id == cite)?;
    let mut part = Part::new(format!("{id}_ovw"), "overview", citation.summary);
    part.title = Some(citation.title.to_owned());
    part.props = vec![Property::tumult("last-verified", citation.last_verified)];
    Some(part)
}

/// The control of one row; `position` is its place in the registry,
/// from 1.
fn control(row: &registry::Requirement, position: usize) -> Result<Control, ExportError> {
    let entry = catalogue::requirement(row)?;
    let mut parts: Vec<Part> = overview(row.id, row.cite).into_iter().collect();
    parts.push(statement(row));
    if let Some(help) = row.help {
        parts.push(Part::new(format!("{}_gdn", row.id), "guidance", help));
    }
    parts.push(assessment_method(row, &entry));
    parts.extend(objectives(row));
    Ok(Control {
        id: row.id.to_owned(),
        title: row.title.to_owned(),
        props: props(&entry, position),
        links: vec![
            Link {
                href: entry.article_eli.clone(),
                rel: Some("reference".to_owned()),
                media_type: None,
                text: Some("ELI of the article".to_owned()),
            },
            Link {
                href: entry.paragraph_url.clone(),
                rel: Some("alternate".to_owned()),
                media_type: Some("text/html".to_owned()),
                text: Some("Text in the Official Journal".to_owned()),
            },
        ],
        parts,
    })
}

/// The props of a control: the OSCAL ones, then the fields of the row.
fn props(entry: &Requirement, position: usize) -> Vec<Property> {
    let mut props = vec![
        Property::oscal("label", &entry.cite),
        Property::oscal("sort-id", format!("{position:03}")),
    ];
    props.extend(
        OLD_IDS
            .iter()
            .filter(|(_, id)| *id == entry.id)
            .map(|(old, _)| Property::oscal("alt-identifier", *old)),
    );
    props.extend([
        Property::tumult("weight", entry.weight.to_string()),
        Property::tumult("evidence-class", &entry.evidence),
        Property::tumult("window-days", entry.window_days.to_string()),
        Property::tumult("scope", &entry.scope),
        Property::tumult("scope-basis", &entry.scope_basis),
        Property::tumult("micro-periodic", entry.micro_periodic.to_string()),
        Property::tumult("strength", &entry.strength),
        Property::tumult("profiles", &entry.profiles),
        Property::tumult("micro", &entry.micro),
        Property::tumult("flag", &entry.flag),
    ]);
    props
}

/// The house reading of the row. The statement of Art. 25(1) lists its
/// test types as items, in the words of the regulation.
fn statement(row: &registry::Requirement) -> Part {
    let id = format!("{}_smt", row.id);
    let mut part = Part::new(id.clone(), "statement", row.title);
    part.props = vec![Property::tumult("reading", "house")];
    if row.id == test_types::ROW {
        part.parts = TEST_TYPES
            .iter()
            .map(|t| {
                let mut item = Part::new(format!("{id}.{}", t.id), "item", t.title);
                item.props = test_type_props(t);
                item
            })
            .collect();
    }
    part
}

fn test_type_props(t: &test_types::TestType) -> Vec<Property> {
    let mut props = vec![Property::tumult("evidence", t.evidenced_by())];
    if !t.run_kinds.is_empty() {
        props.push(Property::tumult("run-kinds", t.run_kinds.join(", ")));
    }
    if !t.exercise_types.is_empty() {
        props.push(Property::tumult(
            "exercise-types",
            t.exercise_types.join(", "),
        ));
    }
    props
}

/// How evidence of the row is chosen.
fn assessment_method(row: &registry::Requirement, entry: &Requirement) -> Part {
    let mut part = Part::new(
        format!("{}_asm", row.id),
        "assessment-method",
        &method_prose(&row.selector),
    );
    part.props = vec![
        Property::in_ns(RMF_NS, "method", method(&row.selector)),
        Property::tumult("selector", &entry.selector.kind),
    ];
    let selector = &entry.selector;
    let lists = [("kinds", &selector.kinds), ("types", &selector.types)];
    for (name, list) in lists {
        if let Some(list) = list.as_ref().filter(|l| !l.is_empty()) {
            part.props.push(Property::tumult(name, list.join(", ")));
        }
    }
    if let Some(cited) = selector.cited {
        part.props
            .push(Property::tumult("cited", cited.to_string()));
    }
    if let Some(feed) = &selector.feed {
        part.props.push(Property::tumult("feed", feed));
    }
    if let Some(min) = selector.min {
        part.props.push(Property::tumult("min", min.to_string()));
    }
    if let Some(fact) = &selector.fact {
        part.props.push(Property::tumult("fact", fact));
    }
    part
}

/// TEST when the evidence is a test that ran; EXAMINE when it is a record,
/// a register, a feed or telemetry.
pub(crate) fn method(selector: &registry::Selector) -> &'static str {
    use registry::Selector as S;
    match selector {
        S::Run { .. }
        | S::Restore { .. }
        | S::Disciplines { .. }
        | S::Remediation
        | S::RecoveryMet
        | S::RecoveryPoint
        | S::Exercise { .. }
        | S::PlanExecuted
        | S::Scenarios
        | S::Load
        | S::AfterChange { .. } => "TEST",
        S::Attestation
        | S::FunctionAssessed
        | S::Programme
        | S::Telemetry
        | S::Topology
        | S::Feed(_)
        | S::Incident(_) => "EXAMINE",
    }
}

/// What a row reads of each imported incident, in words. A field is
/// named by its number in the template of ITS (EU) 2025/302.
fn fact_prose(fact: IncidentFact) -> &'static str {
    match fact {
        IncidentFact::Records => {
            "The reports of the incident keep records of activities: a record with its time, \
             or the temporary actions taken (field 3.34)."
        }
        IncidentFact::Lessons => {
            "The reports of the incident give its resolution and lessons (field 4.6), and a \
             test is linked to the incident."
        }
        IncidentFact::Classified => {
            "The reports of the incident give the time of classification (field 2.3) and the \
             criteria met (field 2.5), or reclassify it as non-major."
        }
        IncidentFact::InitialNotification => {
            "The initial notification of a major incident is submitted. It falls due 4 hours \
             after classification, and 24 hours after detection at the latest."
        }
        IncidentFact::IntermediateReport => {
            "The intermediate report of a major incident is submitted. It falls due 72 hours \
             after the initial notification."
        }
        IncidentFact::FinalReport => {
            "The final report of a major incident is submitted. It falls due one month after \
             the last intermediate report."
        }
    }
}

/// The evidence a row takes, in words.
pub(crate) fn method_prose(selector: &registry::Selector) -> String {
    use registry::Selector as S;
    match *selector {
        S::Run { kinds } => format!(
            "A run against the function, or a verified manual exercise, {}.",
            disciplines(kinds)
        ),
        S::Restore { kinds } => format!(
            "A test that backs up or restores data, or fails over to a standby: a run with a \
             backup, restore or promote step, or a verified manual exercise, {}. A run whose \
             step failed is a failed test.",
            disciplines(kinds)
        ),
        S::Disciplines { min } => {
            format!("Runs in at least {min} different disciplines in the window.")
        }
        S::Remediation => "Each failed test is followed by a passing run of the same test.".into(),
        S::RecoveryMet => "A measured recovery time within its target, and a measured recovery \
             point within its target when there is one."
            .into(),
        S::RecoveryPoint => "A measured recovery point within its target.".into(),
        S::Exercise { types, cited } => {
            let cites = if cited {
                " The record also cites this row."
            } else {
                ""
            };
            format!(
                "A verified manual exercise that names the function, of one of these types: {}.{cites}",
                types.join(", ")
            )
        }
        S::Attestation => "A verified manual record that cites this row.".into(),
        S::FunctionAssessed => {
            "The function is registered with the date of its criticality assessment.".into()
        }
        S::Programme => "A test plan or a test schedule is declared for the function.".into(),
        S::PlanExecuted => {
            "The planned tests of the function ran in their planned interval.".into()
        }
        S::Telemetry => "Telemetry from the services of the function in the window.".into(),
        S::Topology => "The dependencies of the function are observed, so single points of \
             failure can be found."
            .into(),
        S::Feed(feed) => format!(
            "Only the {} feed can show evidence of this row.",
            feed.as_str()
        ),
        S::Incident(fact) => format!(
            "{} The share of the imported incidents of the function that show it, among those \
             it is asked of.",
            fact_prose(fact)
        ),
        S::Scenarios => "A test of each plan scenario of RTS 2024/1774 that the row needs. Each \
             scenario is an assessment objective of the row."
            .into(),
        S::Load => "A run whose load ran its whole plan, with an objective on latency, \
             throughput or capacity judged met or breached."
            .into(),
        S::AfterChange { kinds } => format!(
            "A test, {}, after each substantive change of a service of the function: in the \
             environment of the change, or on its new version in any environment.",
            disciplines(kinds)
        ),
    }
}

/// `in any discipline`, or the disciplines that count.
fn disciplines(kinds: &[&str]) -> String {
    if kinds.is_empty() {
        return "in any discipline".to_owned();
    }
    format!("in one of these disciplines: {}", kinds.join(", "))
}

/// Each plan scenario the row needs a test of.
fn objectives(row: &registry::Requirement) -> Vec<Part> {
    SCENARIOS
        .iter()
        .filter(|s| s.rows.contains(&row.id))
        .map(|s| {
            let mut part = Part::new(
                format!("{}_obj.{}", row.id, s.id),
                "assessment-objective",
                s.title,
            );
            part.props = vec![Property::oscal("label", s.cite)];
            if s.micro_exempt {
                part.props.push(Property::tumult("micro-exempt", "true"));
            }
            part
        })
        .collect()
}

/// An act in the back matter: its ELI, its CELEX number and its text.
fn resource(act: &registry::Act) -> Resource {
    Resource {
        uuid: act_uuid(act.key),
        title: act.title.to_owned(),
        description: None,
        props: vec![
            Property::oscal("type", "regulation"),
            Property::tumult("celex", act.celex),
        ],
        document_ids: vec![DocumentId {
            identifier: act.eli_uri(),
        }],
        rlinks: vec![
            Rlink {
                href: act.eur_lex_eli(),
                media_type: Some("text/html".to_owned()),
            },
            Rlink {
                href: act.text_url(),
                media_type: Some("text/html".to_owned()),
            },
        ],
    }
}

/// The profiles of the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileKind {
    /// The core rows of a full-framework entity with no flags set.
    Core,
    /// Every row of a full-framework entity with no flags set.
    Full,
}

impl ProfileKind {
    /// Every profile, in the order of their names.
    pub const ALL: [Self; 2] = [Self::Core, Self::Full];

    /// The name of the profile.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Full => "full",
        }
    }

    /// The name of the file of the profile, with the registry version.
    #[must_use]
    pub fn file_name(self) -> String {
        format!(
            "tumult-dora-profile-{}-{REQUIREMENTS_VERSION}.oscal.json",
            self.name()
        )
    }

    /// Whether the profile takes the row.
    #[must_use]
    pub fn includes(self, row: &registry::Requirement) -> bool {
        let full = row.applies(&EntityProfile::full());
        match self {
            Self::Core => full && row.weight >= CORE_WEIGHT_MIN,
            Self::Full => full,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Core => "DORA profile of Tumult: core rows of the full framework",
            Self::Full => "DORA profile of Tumult: full framework",
        }
    }

    fn remarks(self) -> String {
        match self {
            Self::Core => format!(
                "The rows of weight {CORE_WEIGHT_MIN} or more that apply to an entity under \
                 the full framework with no flags set. The house expects such an entity to \
                 hold them at Operating."
            ),
            Self::Full => "The rows that apply to an entity under the full framework with no \
                 flags set. A row that needs a flag (TLPT, CSD, CCP) or binds a \
                 microenterprise only is left out."
                .to_owned(),
        }
    }
}

/// A profile of the catalog.
///
/// # Errors
///
/// [`ExportError`] when the document cannot be written as JSON.
pub fn profile(kind: ProfileKind) -> Result<ProfileDocument, ExportError> {
    let with_ids = REQUIREMENTS
        .iter()
        .filter(|row| kind.includes(row))
        .map(|row| row.id.to_owned())
        .collect();
    let mut doc = ProfileDocument {
        profile: Profile {
            uuid: Uuid::nil(),
            metadata: metadata(
                kind.title(),
                format!("{}\n\n{READING}\n\n{EVIDENCE_DISCLAIMER}", kind.remarks()),
            ),
            imports: vec![Import {
                href: catalog_file_name(),
                include_controls: vec![SelectControls { with_ids }],
            }],
            merge: Some(Merge { as_is: true }),
        },
    };
    doc.profile.uuid = document_uuid(&doc)?;
    Ok(doc)
}
