//! The DORA catalogue as one JSON document that other tools can read.
//!
//! The document holds every row of the requirement registry with all its
//! fields, the acts and articles the rows read, the plan scenarios of RTS
//! 2024/1774, the test types of Art. 25(1) and the older ids of rows. Each
//! row links the ELI of its article and the text of its paragraph in the
//! Official Journal. The title of a row is the house reading of the
//! paragraph, not the text of the law.
//!
//! The document is built from the constants alone, with no lake. Its JSON
//! Schema is `docs/schemas/dora-catalogue-1.schema.json`, published at
//! [`SCHEMA`]. The OSCAL catalog ([`super::oscal_catalog`]) is the same
//! registry in OSCAL form.

use serde::{Deserialize, Serialize};
use tumult_core::compliance::{
    self as registry, EliError, FlagRule, LawRef, MicroRule, ProfileSet, ACTS, ARTICLES,
    EVIDENCE_DISCLAIMER, OLD_IDS, REQUIREMENTS, REQUIREMENTS_VERSION, SCENARIOS,
};

use super::test_types::TEST_TYPES;

/// Where the JSON Schema of the document is published.
pub const SCHEMA: &str = "https://tumult.rs/schemas/dora-catalogue-1.schema.json";

/// The name of the file of the document, with the registry version.
#[must_use]
pub fn file_name() -> String {
    format!("tumult-dora-catalogue-{REQUIREMENTS_VERSION}.json")
}

/// The catalogue document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    /// [`SCHEMA`].
    #[serde(rename = "$schema")]
    pub schema: String,
    /// The registry version.
    pub version: String,
    /// What the evidence of Tumult is and is not.
    pub disclaimer: String,
    pub acts: Vec<Act>,
    pub articles: Vec<Article>,
    pub requirements: Vec<Requirement>,
    pub scenarios: Vec<Scenario>,
    pub test_types: Vec<TestType>,
    pub old_ids: Vec<OldId>,
}

/// An act of EU law that Tumult reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Act {
    pub key: String,
    pub short_name: String,
    pub title: String,
    pub celex: String,
    /// The canonical ELI.
    pub eli: String,
    /// The ELI on EUR-Lex.
    pub eur_lex_eli: String,
    /// The text as published in the Official Journal.
    pub text_url: String,
}

/// An article key of the registry and its title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Article {
    pub key: String,
    pub title: String,
}

/// One row of the registry, with its links to the law.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: String,
    /// The key of the act the row reads.
    pub act: String,
    pub article: String,
    pub cite: String,
    pub title: String,
    pub weight: u8,
    pub evidence: String,
    pub window_days: u32,
    pub scope: String,
    pub scope_basis: String,
    pub micro_periodic: bool,
    pub strength: String,
    pub profiles: String,
    pub micro: String,
    pub flag: String,
    pub selector: Selector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// The ELI of the article on EUR-Lex.
    pub article_eli: String,
    /// The text of the act at the paragraph.
    pub paragraph_url: String,
}

/// How evidence of a row is chosen: the kind, and the parameters the kind
/// has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cited: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<usize>,
    /// What the row reads of each imported incident.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
}

/// A plan scenario of RTS 2024/1774.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: String,
    pub title: String,
    pub cite: String,
    pub rows: Vec<String>,
    pub micro_exempt: bool,
}

/// A test type of Art. 25(1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestType {
    pub id: String,
    pub title: String,
    pub run_kinds: Vec<String>,
    pub exercise_types: Vec<String>,
}

/// An older id of a row and the id of the same row today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OldId {
    pub old: String,
    pub id: String,
}

/// The catalogue of this registry.
///
/// # Errors
///
/// [`EliError`] when a row is no reference to the law.
pub fn catalogue() -> Result<Catalogue, EliError> {
    Ok(Catalogue {
        schema: SCHEMA.to_owned(),
        version: REQUIREMENTS_VERSION.to_owned(),
        disclaimer: EVIDENCE_DISCLAIMER.to_owned(),
        acts: ACTS.iter().map(act).collect(),
        articles: ARTICLES
            .iter()
            .map(|(key, title)| Article {
                key: (*key).to_owned(),
                title: (*title).to_owned(),
            })
            .collect(),
        requirements: REQUIREMENTS
            .iter()
            .map(requirement)
            .collect::<Result<_, _>>()?,
        scenarios: SCENARIOS.iter().map(scenario).collect(),
        test_types: TEST_TYPES
            .iter()
            .map(|t| TestType {
                id: t.id.to_owned(),
                title: t.title.to_owned(),
                run_kinds: strings(t.run_kinds),
                exercise_types: strings(t.exercise_types),
            })
            .collect(),
        old_ids: OLD_IDS
            .iter()
            .map(|(old, id)| OldId {
                old: (*old).to_owned(),
                id: (*id).to_owned(),
            })
            .collect(),
    })
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn act(act: &registry::Act) -> Act {
    Act {
        key: act.key.to_owned(),
        short_name: act.short_name.to_owned(),
        title: act.title.to_owned(),
        celex: act.celex.to_owned(),
        eli: act.eli_uri(),
        eur_lex_eli: act.eur_lex_eli(),
        text_url: act.text_url(),
    }
}

fn scenario(scenario: &registry::Scenario) -> Scenario {
    Scenario {
        id: scenario.id.to_owned(),
        title: scenario.title.to_owned(),
        cite: scenario.cite.to_owned(),
        rows: strings(scenario.rows),
        micro_exempt: scenario.micro_exempt,
    }
}

/// One row of the registry in the document.
///
/// # Errors
///
/// [`EliError`] when the row is no reference to the law. A row that reads
/// one clause of a paragraph links that paragraph.
pub fn requirement(row: &registry::Requirement) -> Result<Requirement, EliError> {
    let law = LawRef::parse(row.law_reference())?;
    Ok(Requirement {
        id: row.id.to_owned(),
        act: law.act().key.to_owned(),
        article: row.article.to_owned(),
        cite: row.cite.to_owned(),
        title: row.title.to_owned(),
        weight: row.weight,
        evidence: row.evidence.as_str().to_owned(),
        window_days: row.window_days,
        scope: row.scope.as_str().to_owned(),
        scope_basis: row.scope_basis.as_str().to_owned(),
        micro_periodic: row.micro_periodic,
        strength: row.strength.as_str().to_owned(),
        profiles: profiles_name(row.profiles).to_owned(),
        micro: micro_name(row.micro).to_owned(),
        flag: flag_name(row.flag).to_owned(),
        selector: selector(&row.selector),
        help: row.help.map(str::to_owned),
        article_eli: law.article_eli(),
        paragraph_url: law.paragraph_url(),
    })
}

fn profiles_name(profiles: ProfileSet) -> &'static str {
    match profiles {
        ProfileSet::Full => "full",
        ProfileSet::Simplified => "simplified",
        ProfileSet::Any => "any",
    }
}

fn micro_name(micro: MicroRule) -> &'static str {
    match micro {
        MicroRule::Any => "any",
        MicroRule::Exempt => "exempt",
        MicroRule::Only => "only",
    }
}

fn flag_name(flag: FlagRule) -> &'static str {
    match flag {
        FlagRule::None => "none",
        FlagRule::Csd => "csd",
        FlagRule::Ccp => "ccp",
        FlagRule::CsdOrCcp => "csd_or_ccp",
        FlagRule::TlptDesignated => "tlpt_designated",
    }
}

/// A selector of the kind `kind` with no parameters yet.
fn named(kind: &str) -> Selector {
    Selector {
        kind: kind.to_owned(),
        kinds: None,
        types: None,
        cited: None,
        feed: None,
        min: None,
        fact: None,
    }
}

fn selector(selector: &registry::Selector) -> Selector {
    use registry::Selector as S;
    match *selector {
        S::Run { kinds } => Selector {
            kinds: Some(strings(kinds)),
            ..named("run")
        },
        S::Restore { kinds } => Selector {
            kinds: Some(strings(kinds)),
            ..named("restore")
        },
        S::Disciplines { min } => Selector {
            min: Some(min),
            ..named("disciplines")
        },
        S::Remediation => named("remediation"),
        S::RecoveryMet => named("recovery_met"),
        S::RecoveryPoint => named("recovery_point"),
        S::Exercise { types, cited } => Selector {
            types: Some(strings(types)),
            cited: Some(cited),
            ..named("exercise")
        },
        S::Attestation => named("attestation"),
        S::FunctionAssessed => named("function_assessed"),
        S::Programme => named("programme"),
        S::PlanExecuted => named("plan_executed"),
        S::Telemetry => named("telemetry"),
        S::Topology => named("topology"),
        S::Feed(feed) => Selector {
            feed: Some(feed.as_str().to_owned()),
            ..named("feed")
        },
        S::Incident(fact) => Selector {
            fact: Some(fact.as_str().to_owned()),
            ..named("incident")
        },
        S::Scenarios => named("scenarios"),
        S::Load => named("load"),
        S::AfterChange { kinds } => Selector {
            kinds: Some(strings(kinds)),
            ..named("after_change")
        },
    }
}
