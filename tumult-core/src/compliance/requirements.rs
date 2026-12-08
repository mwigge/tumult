//! Paragraph-level DORA requirement registry.
//!
//! Each row names one obligation of Regulation (EU) 2022/2554 (or of the
//! simplified-framework RTS, Delegated Regulation (EU) 2024/1774), the class
//! of evidence that can speak to it, the window in which that evidence
//! stays fresh, the functions it binds and the entity profiles it applies
//! to. The coverage score, the per-requirement evidence status and the
//! maturity gates all read this table; nothing else carries requirement
//! ids, weights or windows.
//!
//! The weights, the evidence selectors and the expected-status defaults
//! are house choices, not regulatory text. The registry is therefore
//! signed off by the compliance owner per deployment (`signed_by` and
//! `signed_at`, recorded with the legal-entity register) and versioned by
//! [`REQUIREMENTS_VERSION`].

use super::evidence::EvidenceStrength;

/// Version of the requirement registry. Bump on any row change so a score
/// can be traced to the rule set that produced it.
pub const REQUIREMENTS_VERSION: &str = "2026.12.5";

/// The day the registry took [`REQUIREMENTS_VERSION`], in UTC. Bump it with
/// the version: an export of the registry is dated by it, so the same
/// registry gives the same file on every build.
pub const REQUIREMENTS_DATE: &str = "2026-12-08T00:00:00Z";

/// The ELI of Regulation (EU) 2022/2554.
const DORA_ELI: &str = "https://eur-lex.europa.eu/eli/reg/2022/2554/oj";
/// The article key of the rows of Delegated Regulation (EU) 2024/1774.
const RTS_1774: &str = "rts1774";
/// The suffix of the id of a row that reads one clause of its paragraph:
/// `dora.art11.6.a.change` reads the clause of Art. 11(6)(a) on
/// substantive changes.
const CHANGE_CLAUSE: &str = ".change";

/// Evidence status code: a declaration exists but no qualifying evidence.
pub const EXPECTED_STATUS_DESIGNED: u8 = 1;
/// Evidence status code: qualifying evidence exists today.
pub const EXPECTED_STATUS_EXISTING: u8 = 2;
/// Evidence status code: qualifying evidence held without a gap for the
/// whole operating window.
pub const EXPECTED_STATUS_OPERATING: u8 = 3;

/// House default: rows at or above this weight are "core" rows, which a
/// full-framework entity is expected to hold at Operating.
pub const CORE_WEIGHT_MIN: u8 = 3;
/// Weight of a gating row (the level-3 gate reads these).
pub const GATING_WEIGHT: u8 = 5;

/// Yearly window, in days.
const YEAR: u32 = 365;
/// Telemetry-class window, in days.
const TELEMETRY: u32 = 90;
/// SLO-class window, in days.
const SLO: u32 = 30;
/// The note of the two rows that read the SLO feed: the house reading of
/// alert thresholds and early warning indicators.
const SLO_HELP: &str = "The house reads the burn-rate alerts of an SLO as its alert \
     thresholds and its early warning. A function counts when an active SLO serves it, has a \
     burn-rate alert, and counted events in its own window. An SLO serves the function it \
     names, else the functions its service supports. A draft or retired SLO does not count. \
     Whether the SLO met its target is read by pillar S, not by this row.";
/// Capacity and performance window: a quarter, in days. A load test
/// speaks for the builds it measured, and builds change.
const CAPACITY: u32 = 90;
/// Threat-led penetration testing window: three years, in days.
const THREE_YEARS: u32 = 1095;

/// Which ICT risk management framework binds the legal entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Profile {
    /// Entities under Arts. 5–15.
    Full,
    /// Art. 16(1) entities under the simplified framework.
    Simplified,
}

impl Profile {
    /// Stable lower-case name, as stored on `ict_legal_entities`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Simplified => "simplified",
        }
    }
}

/// Entity flags that switch registry rows on or off. Set by the compliance
/// owner on the legal entity; never inferred from telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // one bool per regulatory flag
pub struct EntityFlags {
    pub microenterprise: bool,
    pub tlpt_designated: bool,
    pub csd: bool,
    pub ccp: bool,
    pub trading_venue: bool,
    pub credit_institution: bool,
    pub nis2: bool,
}

/// Every flag name accepted on a legal entity, in display order.
pub const FLAG_NAMES: [&str; 7] = [
    "microenterprise",
    "tlpt_designated",
    "csd",
    "ccp",
    "trading_venue",
    "credit_institution",
    "nis2",
];

impl EntityFlags {
    fn slot(&mut self, name: &str) -> Option<&mut bool> {
        Some(match name {
            "microenterprise" => &mut self.microenterprise,
            "tlpt_designated" => &mut self.tlpt_designated,
            "csd" => &mut self.csd,
            "ccp" => &mut self.ccp,
            "trading_venue" => &mut self.trading_venue,
            "credit_institution" => &mut self.credit_institution,
            "nis2" => &mut self.nis2,
            _ => return None,
        })
    }

    fn get(mut self, name: &str) -> bool {
        self.slot(name).is_some_and(|flag| *flag)
    }
}

/// The profile and flags of one legal entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityProfile {
    pub profile: Profile,
    pub flags: EntityFlags,
}

impl EntityProfile {
    /// A full-framework entity with no flags set.
    #[must_use]
    pub fn full() -> Self {
        Self {
            profile: Profile::Full,
            flags: EntityFlags::default(),
        }
    }

    /// Parse the stored profile name and flag list.
    ///
    /// # Errors
    /// Names the offending value when the profile or a flag is unknown.
    pub fn parse(profile: &str, flags: &[String]) -> Result<Self, String> {
        let profile = match profile {
            "full" => Profile::Full,
            "simplified" => Profile::Simplified,
            other => return Err(format!("unknown profile '{other}' (full|simplified)")),
        };
        let mut parsed = EntityFlags::default();
        for name in flags {
            let Some(slot) = parsed.slot(name) else {
                return Err(format!(
                    "unknown entity flag '{name}' ({})",
                    FLAG_NAMES.join("|")
                ));
            };
            *slot = true;
        }
        Ok(Self {
            profile,
            flags: parsed,
        })
    }

    /// Names of the flags that are set, in display order.
    #[must_use]
    pub fn flag_names(&self) -> Vec<&'static str> {
        FLAG_NAMES
            .into_iter()
            .filter(|name| self.flags.get(name))
            .collect()
    }

    /// The label printed next to every level: `full`, `simplified`, or
    /// either followed by `, microenterprise`.
    #[must_use]
    pub fn label(&self) -> String {
        if self.flags.microenterprise {
            return format!("{}, microenterprise", self.profile.as_str());
        }
        self.profile.as_str().to_string()
    }

    /// Whether the reduced (simplified or microenterprise) rule set applies.
    #[must_use]
    pub fn is_reduced(&self) -> bool {
        self.profile == Profile::Simplified || self.flags.microenterprise
    }
}

/// The class of evidence a requirement can be observed through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceClass {
    /// Executed tests: automated runs and verified manual exercises.
    Test,
    /// Signals derived from ingested telemetry.
    Telemetry,
    /// Signed manual records (attestations, reviews, tabletop exercises).
    Manual,
    /// The incident register.
    Incident,
}

impl EvidenceClass {
    /// Stable lower-case name used in API payloads.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Telemetry => "telemetry",
            Self::Manual => "manual",
            Self::Incident => "incident",
        }
    }
}

/// Which functions a requirement binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionScope {
    /// Every registered function.
    All,
    /// Functions assessed as critical or important.
    CriticalImportant,
}

impl FunctionScope {
    /// Stable name used in API payloads.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::CriticalImportant => "critical,important",
        }
    }
}

/// Which framework profiles a row applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSet {
    Full,
    Simplified,
    Any,
}

/// How the microenterprise flag changes a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicroRule {
    /// Applies regardless of the flag.
    Any,
    /// Carved out for microenterprises.
    Exempt,
    /// Applies to microenterprises only.
    Only,
}

/// Sector or designation flag a row requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagRule {
    None,
    Csd,
    Ccp,
    CsdOrCcp,
    TlptDesignated,
}

/// An external feed whose connection decides whether a row is observable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    /// The SLO registry.
    Slo,
    /// The register-of-information export and reconciliation.
    Register,
}

impl Feed {
    /// Name used in the legal entity's `feeds` list.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slo => "slo",
            Self::Register => "register",
        }
    }
}

/// What a row reads of each incident the legal entity imported, the
/// house reading of the incident rows. The reports of an incident are
/// those of the ITS (EU) 2025/302 template; a field is named by its number
/// there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentFact {
    /// Records of activities kept: a record with its time, or the
    /// temporary actions taken (field 3.34).
    Records,
    /// Lessons fed back: the resolution (field 4.6), and a test linked to
    /// the incident.
    Lessons,
    /// Classified: the time of classification (field 2.3) and the
    /// criteria met (field 2.5), or a reclassification as non-major.
    Classified,
    /// The initial notification of a major incident submitted.
    InitialNotification,
    /// The intermediate report of a major incident submitted.
    IntermediateReport,
    /// The final report of a major incident submitted.
    FinalReport,
}

impl IncidentFact {
    /// Every fact, in the order of the rows that read them.
    pub const ALL: [Self; 6] = [
        Self::Records,
        Self::Lessons,
        Self::Classified,
        Self::InitialNotification,
        Self::IntermediateReport,
        Self::FinalReport,
    ];

    /// Stable lower-case name, as the catalogue gives it. A report takes
    /// the name of its type of submission (field 1.1).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Records => "records",
            Self::Lessons => "lessons",
            Self::Classified => "classified",
            Self::InitialNotification => "initial_notification",
            Self::IntermediateReport => "intermediate_report",
            Self::FinalReport => "final_report",
        }
    }
}

/// How qualifying evidence for a row is selected. The selector is the
/// house reading of what evidences the paragraph; it is data, so the
/// compliance owner can review every row in one table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selector {
    /// A run (or verified manual exercise) of one of these disciplines
    /// against the function; an empty list accepts every discipline.
    Run { kinds: &'static [&'static str] },
    /// A test that backs up or restores data, or fails over to a standby:
    /// a run that ran a backup, restore or promote step, or a verified
    /// manual exercise of one of these disciplines. A run whose step
    /// failed is a failed test.
    Restore { kinds: &'static [&'static str] },
    /// Runs in at least `min` distinct disciplines inside the window.
    Disciplines { min: usize },
    /// Every failed test is followed by a passing run of the same test.
    Remediation,
    /// Recovery time (and recovery point, when measured) within target.
    RecoveryMet,
    /// A measured recovery point within its target.
    RecoveryPoint,
    /// A verified manual exercise of one of these types that names the
    /// function; with `cited`, the record must also cite the row id.
    Exercise {
        types: &'static [&'static str],
        cited: bool,
    },
    /// A verified manual record that cites the row id. Unobservable until
    /// a record citing the row exists at all.
    Attestation,
    /// The function is registered with a criticality assessment date.
    FunctionAssessed,
    /// A test plan or schedule is declared for the function.
    Programme,
    /// The share of the function's planned tests executed in their interval.
    PlanExecuted,
    /// Telemetry from the function's services inside the window.
    Telemetry,
    /// The function's dependencies are observable, so single points of
    /// failure can be identified.
    Topology,
    /// Observable only through the named feed.
    Feed(Feed),
    /// The share of the incidents of the function that show the fact,
    /// among those the row asks it of. Observable only through imported
    /// incidents. A report of Art. 19(4) is asked of a major incident
    /// once it falls due under RTS 2025/301 Art. 5(1), or once it is
    /// submitted.
    Incident(IncidentFact),
    /// Tests of the plan scenarios of RTS 2024/1774 the row needs
    /// ([`super::scenarios::required_by`]): the mean, over those
    /// scenarios, of the best test of each. A scenario with no test
    /// counts 0.
    Scenarios,
    /// A run whose load measured capacity and performance: the load ran
    /// its whole plan, and an objective on latency, throughput or
    /// capacity was judged met or breached. A run of any kind counts. A
    /// manual record is not such a run.
    Load,
    /// A test of one of these disciplines after a substantive change of a
    /// service of the function: the change asks for a re-test, and the
    /// test answers it (`dora::change` of tumult-compliance). A change
    /// inside its grace days does not count yet.
    AfterChange { kinds: &'static [&'static str] },
}

/// Who restricts a row to some functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeBasis {
    /// The provision itself names the functions it binds.
    Regulation,
    /// The provision binds every function; the house checks the row on
    /// critical or important functions only.
    House,
}

impl ScopeBasis {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Regulation => "regulation",
            Self::House => "house",
        }
    }
}

/// One row of the requirement registry.
#[derive(Debug, Clone, Copy)]
pub struct Requirement {
    /// Stable id, e.g. `dora.art24.6`.
    pub id: &'static str,
    /// Article key the row is grouped under (see [`ARTICLES`]).
    pub article: &'static str,
    /// Human citation, e.g. `Art. 24(6)`.
    pub cite: &'static str,
    /// What the row checks, in the house's words.
    pub title: &'static str,
    /// 1 minor, 2 normal, 3 core, 5 gating.
    pub weight: u8,
    /// Class of evidence the row is observed through.
    pub evidence: EvidenceClass,
    /// Days in which evidence counts at full freshness.
    pub window_days: u32,
    /// Functions the row binds.
    pub scope: FunctionScope,
    /// Whether the provision or the house draws that boundary.
    pub scope_basis: ScopeBasis,
    /// A microenterprise has no fixed interval for the row.
    pub micro_periodic: bool,
    /// Strength cap applied to automated evidence for this row.
    pub strength: EvidenceStrength,
    /// Framework profiles the row applies to.
    pub profiles: ProfileSet,
    /// Microenterprise carve-out.
    pub micro: MicroRule,
    /// Sector or designation flag the row needs.
    pub flag: FlagRule,
    /// How qualifying evidence is selected.
    pub selector: Selector,
    /// A note for the reader of the row: where to look, and what does
    /// not count. `None` for most rows.
    pub help: Option<&'static str>,
}

impl Requirement {
    /// Whether the row applies to an entity with this profile and flags.
    /// Rows that do not apply are `na`: dropped from every ratio.
    #[must_use]
    pub fn applies(&self, entity: &EntityProfile) -> bool {
        self.profile_matches(entity.profile)
            && self.micro_matches(entity.flags.microenterprise)
            && self.flag_matches(entity.flags)
    }

    fn profile_matches(&self, profile: Profile) -> bool {
        match self.profiles {
            ProfileSet::Any => true,
            ProfileSet::Full => profile == Profile::Full,
            ProfileSet::Simplified => profile == Profile::Simplified,
        }
    }

    fn micro_matches(&self, microenterprise: bool) -> bool {
        match self.micro {
            MicroRule::Any => true,
            MicroRule::Exempt => !microenterprise,
            MicroRule::Only => microenterprise,
        }
    }

    fn flag_matches(&self, flags: EntityFlags) -> bool {
        match self.flag {
            FlagRule::None => true,
            FlagRule::Csd => flags.csd,
            FlagRule::Ccp => flags.ccp,
            FlagRule::CsdOrCcp => flags.csd || flags.ccp,
            FlagRule::TlptDesignated => flags.tlpt_designated,
        }
    }

    /// Days in which evidence counts at full freshness for this entity;
    /// `None` when the provision sets no interval for it, so a record of
    /// any age counts in full.
    #[must_use]
    pub fn window_for(&self, entity: &EntityProfile) -> Option<u32> {
        if self.micro_periodic && entity.flags.microenterprise {
            return None;
        }
        Some(self.window_days)
    }

    /// The ELI of the act the row comes from: Regulation (EU) 2022/2554,
    /// or Delegated Regulation (EU) 2024/1774 for an `rts1774` row.
    #[must_use]
    pub fn source_url(&self) -> &'static str {
        if self.article == RTS_1774 {
            return super::scenarios::RTS_1774_ELI;
        }
        DORA_ELI
    }

    /// The paragraph of the law the row reads, as a reference in the one
    /// form of [`super::LawRef`]: the id without the suffix of a clause, so
    /// `dora.art11.6.a.change` reads `dora.art11.6.a`.
    #[must_use]
    pub fn law_reference(&self) -> &'static str {
        self.id.strip_suffix(CHANGE_CLAUSE).unwrap_or(self.id)
    }

    /// Whether the row binds a function of this tier.
    #[must_use]
    pub fn binds(&self, critical_or_important: bool) -> bool {
        self.scope == FunctionScope::All || critical_or_important
    }

    /// Registry default for the expected evidence status: core and gating
    /// rows expect Operating under the full framework; every other row,
    /// and every row under the simplified framework or for a
    /// microenterprise, expects Existing.
    #[must_use]
    pub fn expected_status(&self, entity: &EntityProfile) -> u8 {
        if entity.is_reduced() || self.weight < CORE_WEIGHT_MIN {
            return EXPECTED_STATUS_EXISTING;
        }
        EXPECTED_STATUS_OPERATING
    }
}

/// Article keys in display order, with their titles.
pub const ARTICLES: &[(&str, &str)] = &[
    ("5", "Governance and organisation"),
    ("6", "ICT risk management framework"),
    ("8", "Identification"),
    ("9", "Protection and prevention"),
    ("10", "Detection"),
    ("11", "Response and recovery"),
    (
        "12",
        "Backup policies and procedures, restoration and recovery procedures and methods",
    ),
    ("13", "Learning and evolving"),
    ("16", "Simplified ICT risk management framework"),
    ("17", "ICT-related incident management process"),
    (
        "18",
        "Classification of ICT-related incidents and cyber threats",
    ),
    ("19", "Reporting of major ICT-related incidents"),
    (
        "24",
        "General requirements for digital operational resilience testing",
    ),
    ("25", "Testing of ICT tools and systems"),
    ("26", "Advanced testing based on TLPT"),
    ("28", "ICT third-party risk: general principles"),
    (
        "rts1774",
        "Delegated Regulation (EU) 2024/1774 (ICT risk management RTS)",
    ),
];

/// Title of an article key, `None` when the key is not in [`ARTICLES`].
#[must_use]
pub fn article_title(key: &str) -> Option<&'static str> {
    ARTICLES
        .iter()
        .find(|(article, _)| *article == key)
        .map(|(_, title)| *title)
}

/// The row with this id, or the row an older form of the id names
/// ([`super::requirement_id`]), so an org file written with
/// `dora.art11.6a` still finds `dora.art11.6.a`.
#[must_use]
pub fn requirement(id: &str) -> Option<&'static Requirement> {
    let exact = |id: &str| REQUIREMENTS.iter().find(|r| r.id == id);
    exact(id).or_else(|| exact(&super::refs::requirement_id(id)?))
}

/// Rows that apply to an entity, in registry order.
pub fn applicable(entity: &EntityProfile) -> impl Iterator<Item = &'static Requirement> + '_ {
    REQUIREMENTS.iter().filter(move |r| r.applies(entity))
}

/// Every discipline counts.
const ANY_KIND: &[&str] = &[];
/// Disaster-recovery evidence only.
const DR: &[&str] = &["dr"];
/// Continuity evidence: recovery drills and fault injection.
const CONTINUITY: &[&str] = &["dr", "chaos"];
/// Tests under stress: a load or injected faults.
const STRESS: &[&str] = &["performance", "chaos"];
/// Security testing evidence.
const SECURITY: &[&str] = &["security"];
/// Manual exercise types that rehearse crisis communication.
const TABLETOP: &[&str] = &["tabletop", "gameday"];
/// Manual exercise types that rehearse a plan end to end.
const REHEARSAL: &[&str] = &["drill", "failover", "gameday", "tabletop"];
/// Threat-led penetration tests. An ordinary penetration test record
/// (`pentest`) is not one.
const TLPT: &[&str] = &["tlpt"];

/// Row template: a normal-weight, all-function, any-profile row. Every
/// registry row spells out only what differs from it.
const fn row(
    id: &'static str,
    article: &'static str,
    cite: &'static str,
    title: &'static str,
    weight: u8,
    evidence: EvidenceClass,
    selector: Selector,
) -> Requirement {
    Requirement {
        id,
        article,
        cite,
        title,
        weight,
        evidence,
        window_days: YEAR,
        scope: FunctionScope::All,
        scope_basis: ScopeBasis::Regulation,
        micro_periodic: false,
        strength: EvidenceStrength::Direct,
        profiles: ProfileSet::Any,
        micro: MicroRule::Any,
        flag: FlagRule::None,
        selector,
        help: None,
    }
}

impl Requirement {
    const fn full(mut self) -> Self {
        self.profiles = ProfileSet::Full;
        self
    }

    const fn simplified(mut self) -> Self {
        self.profiles = ProfileSet::Simplified;
        self
    }

    const fn micro(mut self, rule: MicroRule) -> Self {
        self.micro = rule;
        self
    }

    const fn flagged(mut self, flag: FlagRule) -> Self {
        self.flag = flag;
        self
    }

    const fn critical_important(mut self) -> Self {
        self.scope = FunctionScope::CriticalImportant;
        self
    }

    /// The restriction to critical or important functions is the
    /// house's, not the provision's.
    const fn house_scope(mut self) -> Self {
        self.scope = FunctionScope::CriticalImportant;
        self.scope_basis = ScopeBasis::House;
        self
    }

    /// "Periodically" for a microenterprise: no fixed interval there.
    const fn micro_periodic(mut self) -> Self {
        self.micro_periodic = true;
        self
    }

    const fn window(mut self, days: u32) -> Self {
        self.window_days = days;
        self
    }

    const fn help(mut self, text: &'static str) -> Self {
        self.help = Some(text);
        self
    }
}

use EvidenceClass::{Incident, Manual, Telemetry as TelemetryClass, Test};

/// The note of the rows of the three reports of Art. 19(4).
const REPORT_HELP: &str = "A report counts once it is submitted, late or not. The cell says \
     how late each report was against its deadline in RTS 2025/301 Art. 5(1): 4 hours after \
     classification, 72 hours after the initial notification, or one month after the last \
     intermediate report.";

/// The requirement registry, in display order.
pub const REQUIREMENTS: &[Requirement] = &[
    // ── Chapter II, full framework (Arts. 5–15) ─────────────────────────
    row(
        "dora.art5.2",
        "5",
        "Art. 5(2)",
        "Management body approves and oversees the ICT risk arrangements",
        2,
        Manual,
        Selector::Attestation,
    )
    .full(),
    row(
        "dora.art6.5",
        "6",
        "Art. 6(5)",
        "ICT risk management framework reviewed and the review recorded",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .micro_periodic(),
    row(
        "dora.art8.1",
        "8",
        "Art. 8(1)",
        "Business functions and their ICT assets classified and documented, reviewed at least yearly",
        2,
        Manual,
        Selector::FunctionAssessed,
    )
    .full(),
    row(
        "dora.art8.2",
        "8",
        "Art. 8(2)",
        "Sources of ICT risk, cyber threats and vulnerabilities identified; risk scenarios reviewed at least yearly",
        2,
        Manual,
        Selector::Attestation,
    )
    .full(),
    row(
        "dora.art8.3",
        "8",
        "Art. 8(3)",
        "Risk assessed upon each major change in the network and information systems or the processes",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .micro(MicroRule::Exempt),
    row(
        "dora.art8.4",
        "8",
        "Art. 8(4)",
        "Links and interdependencies of the ICT assets mapped from the observed topology",
        2,
        TelemetryClass,
        Selector::Topology,
    )
    .full()
    .window(TELEMETRY),
    // A provider is a party to a contract. An external peer of the Star
    // Map is a technical endpoint, so the row is attested until the
    // register of information names the providers.
    row(
        "dora.art8.5",
        "8",
        "Art. 8(5)",
        "Processes dependent on ICT third-party service providers identified and documented; \
         interconnections with ICT third-party service providers that support critical or \
         important functions identified",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .house_scope()
    .help(
        "The external peers on the Star Map (databases, brokers and vendor APIs seen in client \
         spans) can help you find these interconnections. A peer is a technical endpoint, not an \
         ICT third-party service provider, and it is not counted as evidence. A verified record \
         that cites this row is the evidence.",
    ),
    row(
        "dora.art8.6",
        "8",
        "Art. 8(6)",
        "Inventories of functions and assets updated periodically and upon each major change",
        2,
        Manual,
        Selector::Attestation,
    )
    .full(),
    row(
        "dora.art8.7",
        "8",
        "Art. 8(7)",
        "Legacy ICT systems risk-assessed at least yearly and before and after each new connection",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .micro(MicroRule::Exempt),
    row(
        "dora.art9.1",
        "9",
        "Art. 9(1)",
        "ICT systems supporting the function are continuously monitored",
        2,
        TelemetryClass,
        Selector::Telemetry,
    )
    .full()
    .window(TELEMETRY),
    row(
        "dora.art10.1",
        "10",
        "Art. 10(1)",
        "Single points of failure identified from the observed topology",
        2,
        TelemetryClass,
        Selector::Topology,
    )
    .full()
    .window(TELEMETRY),
    row(
        "dora.art10.2",
        "10",
        "Art. 10(2)",
        "Alert thresholds and criteria defined for the function",
        2,
        TelemetryClass,
        Selector::Feed(Feed::Slo),
    )
    .full()
    .window(SLO)
    .help(SLO_HELP),
    row(
        "dora.art11.4",
        "11",
        "Art. 11(4)",
        "Business continuity and response plans tested periodically",
        3,
        Test,
        Selector::Run { kinds: CONTINUITY },
    )
    .full(),
    row(
        "dora.art11.6.a",
        "11",
        "Art. 11(6)(a)",
        "Continuity and recovery plans tested at least yearly",
        3,
        Test,
        Selector::Run { kinds: CONTINUITY },
    )
    .full(),
    // The clause of 11(6)(a) on substantive changes binds critical or
    // important functions only, so it is a row of its own.
    row(
        "dora.art11.6.a.change",
        "11",
        "Art. 11(6)(a), substantive changes",
        "Continuity and recovery plans tested after a substantive change",
        2,
        Test,
        Selector::AfterChange { kinds: CONTINUITY },
    )
    .full()
    .critical_important()
    .help(
        "A change is a new version of a service of the function. The house counts a new major \
         or minor version, any change of a version that is not a semantic version, and a \
         change recorded as substantive. A dr or chaos test after the change answers it: in \
         the same environment, or on the new version in any environment. A change counts once \
         its grace days are over, so the row drops only when a re-test is overdue. With no \
         service.version in the telemetry and no recorded change, the row is unknown.",
    ),
    row(
        "dora.art11.6.sub2",
        "11",
        "Art. 11(6), second subparagraph",
        "Switchover between primary and redundant capacity tested yearly",
        5,
        Test,
        Selector::Restore { kinds: DR },
    )
    .full()
    .micro(MicroRule::Exempt)
    .critical_important(),
    row(
        "dora.art11.6.b",
        "11",
        "Art. 11(6)(b)",
        "Crisis communication plans tested",
        2,
        Manual,
        Selector::Exercise {
            types: TABLETOP,
            cited: false,
        },
    )
    .full(),
    row(
        "dora.art11.7",
        "11",
        "Art. 11(7)",
        "Crisis management function established",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .micro(MicroRule::Exempt),
    row(
        "dora.art11.8",
        "11",
        "Art. 11(8)",
        "Records of activities kept during disruption events",
        1,
        Incident,
        Selector::Incident(IncidentFact::Records),
    )
    .full(),
    row(
        "dora.art11.9",
        "11",
        "Art. 11(9)",
        "Central securities depository: continuity test records provided to the authority",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .flagged(FlagRule::Csd),
    row(
        "dora.art12.1",
        "12",
        "Art. 12(1)",
        "Backup policies and restoration procedures documented",
        2,
        Manual,
        Selector::Attestation,
    )
    .full(),
    row(
        "dora.art12.2",
        "12",
        "Art. 12(2)",
        "Backup and restoration procedures tested periodically",
        3,
        Test,
        Selector::Restore { kinds: DR },
    )
    .full(),
    row(
        "dora.art12.3",
        "12",
        "Art. 12(3)",
        "Restoration uses segregated systems",
        2,
        Manual,
        Selector::Attestation,
    )
    .full(),
    row(
        "dora.art12.3.sub2",
        "12",
        "Art. 12(3), second subparagraph",
        "Central counterparty: recovery plans enable recovery of all transactions",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .flagged(FlagRule::Ccp),
    row(
        "dora.art12.4",
        "12",
        "Art. 12(4)",
        "Redundant ICT capacity exercised",
        2,
        Test,
        Selector::Run { kinds: CONTINUITY },
    )
    .full()
    .micro(MicroRule::Exempt),
    row(
        "dora.art12.5",
        "12",
        "Art. 12(5)",
        "Central securities depository: secondary processing site maintained",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .flagged(FlagRule::Csd),
    row(
        "dora.art12.6",
        "12",
        "Art. 12(6)",
        "Recovery time and recovery point objectives declared and met",
        5,
        Test,
        Selector::RecoveryMet,
    )
    .full()
    .critical_important(),
    row(
        "dora.art12.7",
        "12",
        "Art. 12(7)",
        "Recovered data checked against its recovery point",
        3,
        Test,
        Selector::RecoveryPoint,
    )
    .full(),
    row(
        "dora.art13.3",
        "13",
        "Art. 13(3)",
        "Lessons from incidents and threat-led tests fed into the risk assessment",
        2,
        Incident,
        Selector::Incident(IncidentFact::Lessons),
    )
    .full(),
    row(
        "dora.art13.5",
        "13",
        "Art. 13(5)",
        "Yearly report to the management body",
        2,
        Manual,
        Selector::Attestation,
    )
    .full(),
    // Load runs measure capacity and performance. Art. 9 binds every ICT
    // system; the house asks it of critical or important functions.
    row(
        "rts1774.art9",
        "rts1774",
        "RTS 2024/1774 Art. 9",
        "Capacity and performance of the ICT systems tested under load",
        2,
        Test,
        Selector::Load,
    )
    .full()
    .house_scope()
    .window(CAPACITY)
    .help(
        "A run of any kind counts when its load ran its whole plan and an objective on \
         latency, throughput or capacity was judged met or breached. A load that was cut short \
         or aborted, or whose objectives were all inconclusive, is no evidence. The procedures \
         that Art. 9 asks for, and its care for slow or resource-intensive systems in \
         paragraph 2, are not seen from a run.",
    ),
    // Art. 17(2) asks central counterparties and central securities
    // depositories to test under stress after a significant change. It
    // binds every ICT system; the house asks it of critical or important
    // functions.
    row(
        "rts1774.art17.2",
        "rts1774",
        "RTS 2024/1774 Art. 17(2)",
        "Central counterparty or securities depository: systems tested under stress after a \
         significant change",
        2,
        Test,
        Selector::AfterChange { kinds: STRESS },
    )
    .full()
    .house_scope()
    .flagged(FlagRule::CsdOrCcp)
    .help(
        "A change counts as for the row of Art. 11(6)(a) on substantive changes. A performance \
         or chaos test after the change answers it: in the same environment, or on the new \
         version in any environment. Tumult sees the load and the faults a run puts on the \
         systems, not whether they match the stressed conditions the entity plans for.",
    ),
    row(
        "rts1774.art25",
        "rts1774",
        "RTS 2024/1774 Art. 25",
        "Continuity plan tests cover the required scenarios and content",
        2,
        Manual,
        Selector::Exercise {
            types: REHEARSAL,
            cited: true,
        },
    )
    .full(),
    row(
        "rts1774.art26",
        "rts1774",
        "RTS 2024/1774 Art. 26",
        "Response and recovery plans tested against each scenario of Art. 26(2)",
        2,
        Test,
        Selector::Scenarios,
    )
    .full()
    .critical_important(),
    // ── Art. 16(1) simplified framework and RTS 2024/1774 Title III ─────
    row(
        "dora.art16.1.a",
        "16",
        "Art. 16(1)(a)",
        "Sound and documented ICT risk management framework in place",
        2,
        Manual,
        Selector::Attestation,
    )
    .simplified(),
    row(
        "dora.art16.1.f",
        "16",
        "Art. 16(1)(f)",
        "Continuity ensured through backup and restoration measures",
        3,
        Test,
        Selector::Restore { kinds: DR },
    )
    .simplified(),
    row(
        "dora.art16.1.g",
        "16",
        "Art. 16(1)(g)",
        "Plans and controls tested regularly",
        3,
        Test,
        Selector::Run { kinds: ANY_KIND },
    )
    .simplified(),
    row(
        "dora.art16.1.h",
        "16",
        "Art. 16(1)(h)",
        "Lessons from tests and incidents fed into the ICT risk assessment and into training",
        1,
        Manual,
        Selector::Attestation,
    )
    .simplified(),
    row(
        "dora.art16.2",
        "16",
        "Art. 16(2)",
        "Simplified framework reviewed and the review recorded",
        2,
        Manual,
        Selector::Attestation,
    )
    .simplified(),
    row(
        "rts1774.art39",
        "rts1774",
        "RTS 2024/1774 Art. 39",
        "Continuity plan tested against a cyber attack and a restore from backups",
        2,
        Test,
        Selector::Scenarios,
    )
    .simplified()
    .critical_important(),
    row(
        "rts1774.art40",
        "rts1774",
        "RTS 2024/1774 Art. 40",
        "Backup and restore procedures tested at least once every year",
        5,
        Test,
        Selector::Restore { kinds: DR },
    )
    .simplified(),
    // ── Chapter III: incidents (every profile) ──────────────────────────
    row(
        "dora.art17.3.a",
        "17",
        "Art. 17(3)(a)",
        "Early warning indicators in place",
        2,
        TelemetryClass,
        Selector::Feed(Feed::Slo),
    )
    .window(SLO)
    .help(SLO_HELP),
    row(
        "dora.art18.1",
        "18",
        "Art. 18(1)",
        "ICT-related incidents classified",
        2,
        Incident,
        Selector::Incident(IncidentFact::Classified),
    ),
    row(
        "dora.art19.4.a",
        "19",
        "Art. 19(4)(a)",
        "Initial notification of a major incident submitted",
        2,
        Incident,
        Selector::Incident(IncidentFact::InitialNotification),
    )
    .help(REPORT_HELP),
    row(
        "dora.art19.4.b",
        "19",
        "Art. 19(4)(b)",
        "Intermediate report of a major incident submitted",
        2,
        Incident,
        Selector::Incident(IncidentFact::IntermediateReport),
    )
    .help(REPORT_HELP),
    row(
        "dora.art19.4.c",
        "19",
        "Art. 19(4)(c)",
        "Final report of a major incident submitted",
        2,
        Incident,
        Selector::Incident(IncidentFact::FinalReport),
    )
    .help(REPORT_HELP),
    // ── Chapter IV: testing ─────────────────────────────────────────────
    row(
        "dora.art24.1",
        "24",
        "Art. 24(1)",
        "Testing programme declared for the function",
        2,
        Test,
        Selector::Programme,
    )
    .micro(MicroRule::Exempt)
    .house_scope(),
    row(
        "dora.art24.3",
        "24",
        "Art. 24(3)",
        "Criticality assessed, so testing follows a risk-based approach",
        2,
        Test,
        Selector::FunctionAssessed,
    )
    .micro(MicroRule::Exempt)
    .house_scope(),
    row(
        "dora.art24.4",
        "24",
        "Art. 24(4)",
        "Tests undertaken by independent parties",
        2,
        Manual,
        Selector::Attestation,
    )
    .micro(MicroRule::Exempt)
    .house_scope(),
    row(
        "dora.art24.5",
        "24",
        "Art. 24(5)",
        "Issues revealed by tests remediated and re-tested",
        2,
        Test,
        Selector::Remediation,
    )
    .micro(MicroRule::Exempt)
    .house_scope(),
    row(
        "dora.art24.6",
        "24",
        "Art. 24(6)",
        "Systems supporting critical or important functions tested at least yearly",
        5,
        Test,
        Selector::Run { kinds: ANY_KIND },
    )
    .micro(MicroRule::Exempt)
    .critical_important(),
    row(
        "dora.art25.1",
        "25",
        "Art. 25(1)",
        "Testing programme spans more than one kind of test",
        2,
        Test,
        Selector::Disciplines { min: 2 },
    )
    .micro(MicroRule::Exempt),
    row(
        "dora.art25.2",
        "25",
        "Art. 25(2)",
        "Central securities depository or counterparty: vulnerability assessment before deployment",
        3,
        Test,
        Selector::Run { kinds: SECURITY },
    )
    .flagged(FlagRule::CsdOrCcp),
    row(
        "dora.art25.3",
        "25",
        "Art. 25(3)",
        "Microenterprise: planned tests executed within their planned interval",
        5,
        Test,
        Selector::PlanExecuted,
    )
    .micro(MicroRule::Only),
    row(
        "dora.art26.1",
        "26",
        "Art. 26(1)",
        "Threat-led penetration test carried out at least every three years",
        5,
        Manual,
        Selector::Exercise {
            types: TLPT,
            cited: false,
        },
    )
    .full()
    .micro(MicroRule::Exempt)
    .flagged(FlagRule::TlptDesignated)
    .window(THREE_YEARS)
    .critical_important(),
    // ── Chapter V: ICT third-party risk ─────────────────────────────────
    row(
        "dora.art28.2",
        "28",
        "Art. 28(2)",
        "Strategy on ICT third-party risk adopted and reviewed",
        2,
        Manual,
        Selector::Attestation,
    )
    .full()
    .micro(MicroRule::Exempt),
    row(
        "dora.art28.3",
        "28",
        "Art. 28(3)",
        "Register of information exported and reconciled",
        2,
        Manual,
        Selector::Feed(Feed::Register),
    )
    .help(
        "Tumult reconciles the register of information in force (tumult roi import): the import \
         with B_05.01, then the latest reference date, then the one sent last. The row counts \
         the reconciliation from the import on, fresh for a year. A peer the register does not \
         cover is the risk peer_not_in_register; it does not lower the row.",
    ),
    row(
        "dora.art28.8",
        "28",
        "Art. 28(8)",
        "Exit plan tested",
        2,
        Manual,
        Selector::Exercise {
            types: REHEARSAL,
            cited: true,
        },
    )
    .critical_important(),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, flags: &[&str]) -> EntityProfile {
        let flags: Vec<String> = flags.iter().map(|f| (*f).to_string()).collect();
        EntityProfile::parse(name, &flags).expect("valid profile")
    }

    #[allow(clippy::trivially_copy_pass_by_ref)] // mirrors applicable(&EntityProfile)
    fn ids(p: &EntityProfile) -> Vec<&'static str> {
        applicable(p).map(|r| r.id).collect()
    }

    /// Numeric DORA article of a row id (`dora.art24.6` → 24); `None` for
    /// rows of other instruments.
    fn dora_article(id: &str) -> Option<u32> {
        let rest = id.strip_prefix("dora.art")?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    }

    #[test]
    fn registry_rows_are_well_formed_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for r in REQUIREMENTS {
            assert!(seen.insert(r.id), "duplicate requirement id {}", r.id);
            assert!(
                r.id.starts_with("dora.art") || r.id.starts_with("rts1774.art"),
                "unexpected id namespace: {}",
                r.id
            );
            assert!(!r.title.is_empty(), "title empty for {}", r.id);
            assert!(!r.cite.is_empty(), "cite empty for {}", r.id);
            assert!(
                matches!(r.weight, 1 | 2 | 3 | 5),
                "weight of {} must be 1, 2, 3 or 5",
                r.id
            );
            assert!(r.window_days > 0, "window missing for {}", r.id);
            assert!(
                article_title(r.article).is_some(),
                "article '{}' of {} has no title",
                r.article,
                r.id
            );
        }
    }

    #[test]
    fn golden_simplified_drops_arts_5_to_15_and_26_but_keeps_24_6() {
        let p = profile("simplified", &[]);
        let rows = ids(&p);
        for id in &rows {
            if let Some(n) = dora_article(id) {
                assert!(!(5..=15).contains(&n), "{id} must be n/a under simplified");
                assert_ne!(n, 26, "{id} must be n/a under simplified");
            }
        }
        for expected in [
            "dora.art24.6",
            "dora.art16.1.g",
            "rts1774.art40",
            "dora.art19.4.a",
            "dora.art28.8",
        ] {
            assert!(rows.contains(&expected), "{expected} must apply: {rows:?}");
        }
        assert!(
            !rows.contains(&"dora.art28.2"),
            "28(2) is n/a under simplified"
        );
    }

    #[test]
    fn golden_full_keeps_arts_5_to_15_and_drops_art_16_and_title_iii() {
        let p = profile("full", &[]);
        let rows = ids(&p);
        for expected in [
            "dora.art5.2",
            "dora.art11.6.a",
            "dora.art11.6.sub2",
            "dora.art12.6",
            "dora.art13.5",
            "dora.art24.6",
            "dora.art28.2",
            "rts1774.art25",
            "dora.art10.1",
            "dora.art28.3",
        ] {
            assert!(rows.contains(&expected), "{expected} must apply: {rows:?}");
        }
        for id in &rows {
            assert_ne!(dora_article(id), Some(16), "{id} is simplified-only");
            assert_ne!(dora_article(id), Some(26), "{id} needs designation");
        }
        assert!(!rows.contains(&"rts1774.art40"));
        assert!(
            !rows.contains(&"dora.art25.3"),
            "25(3) is microenterprise-only"
        );
    }

    #[test]
    fn golden_full_microenterprise_carve_outs() {
        let rows = ids(&profile("full", &["microenterprise"]));
        for carved in [
            "dora.art11.6.sub2",
            "dora.art11.7",
            "dora.art12.4",
            "dora.art24.1",
            "dora.art24.3",
            "dora.art24.4",
            "dora.art24.5",
            "dora.art24.6",
            "dora.art28.2",
        ] {
            assert!(!rows.contains(&carved), "{carved} is carved out: {rows:?}");
        }
        assert!(
            rows.contains(&"dora.art25.3"),
            "plan-based testing replaces 24(6)"
        );
        assert!(
            rows.contains(&"dora.art11.6.a"),
            "11(6)(a) binds every function"
        );
    }

    #[test]
    fn golden_simplified_microenterprise_also_drops_art_24_rows() {
        let rows = ids(&profile("simplified", &["microenterprise"]));
        assert!(
            rows.iter().all(|id| !id.starts_with("dora.art24.")),
            "{rows:?}"
        );
        assert!(rows.contains(&"dora.art25.3"));
        assert!(rows.contains(&"rts1774.art40"));
    }

    #[test]
    fn tlpt_rows_apply_only_when_designated_with_a_three_year_window() {
        assert!(ids(&profile("full", &[]))
            .iter()
            .all(|id| !id.starts_with("dora.art26.")));
        let designated = profile("full", &["tlpt_designated"]);
        let tlpt: Vec<&Requirement> = applicable(&designated)
            .filter(|r| r.id.starts_with("dora.art26."))
            .collect();
        assert!(!tlpt.is_empty(), "designated entities carry Art. 26 rows");
        for r in tlpt {
            assert_eq!(r.evidence, EvidenceClass::Manual, "{}", r.id);
            assert_eq!(r.window_days, 1095, "{}", r.id);
        }
        // Art. 26 never binds an Art. 16(1) entity, designated or not.
        let simplified = profile("simplified", &["tlpt_designated"]);
        assert!(ids(&simplified)
            .iter()
            .all(|id| !id.starts_with("dora.art26.")));
    }

    /// Art. 26(1) asks for a threat-led test: an ordinary penetration
    /// test record is not one, and microenterprises are outside Art. 26.
    #[test]
    fn the_tlpt_row_takes_a_tlpt_record_and_exempts_microenterprises() {
        let row = requirement("dora.art26.1").unwrap();
        assert_eq!(
            row.selector,
            Selector::Exercise {
                types: &["tlpt"],
                cited: false
            }
        );
        assert_eq!(row.micro, MicroRule::Exempt);
        let micro = profile("full", &["tlpt_designated", "microenterprise"]);
        assert!(ids(&micro).iter().all(|id| !id.starts_with("dora.art26.")));
    }

    #[test]
    fn titles_claim_no_more_and_no_less_than_the_provision() {
        let title = |id: &str| requirement(id).unwrap().title;
        // The yearly frequency belongs to point (a), not to point (b).
        assert_eq!(title("dora.art11.6.b"), "Crisis communication plans tested");
        // Art. 16(1)(h) feeds the conclusions into the risk assessment
        // first, and into training second.
        assert_eq!(
            title("dora.art16.1.h"),
            "Lessons from tests and incidents fed into the ICT risk assessment and into training"
        );
    }

    /// Art. 24(1), (3), (4) and (5) bind every function. Checking them
    /// on critical or important functions only is the house's choice,
    /// and the row says so. Art. 8(5) is the fifth such row, Art. 9 of
    /// RTS 2024/1774 the sixth and its Art. 17(2) the seventh.
    #[test]
    fn the_house_restriction_of_art_24_rows_is_marked_as_such() {
        for id in [
            "dora.art24.1",
            "dora.art24.3",
            "dora.art24.4",
            "dora.art24.5",
        ] {
            let row = requirement(id).unwrap();
            assert_eq!(row.scope, FunctionScope::CriticalImportant, "{id}");
            assert_eq!(row.scope_basis, ScopeBasis::House, "{id}");
            assert_eq!(row.scope_basis.as_str(), "house");
        }
        // Art. 24(6) names critical or important functions itself.
        let stated = requirement("dora.art24.6").unwrap();
        assert_eq!(stated.scope_basis, ScopeBasis::Regulation);
        assert_eq!(stated.scope_basis.as_str(), "regulation");
        let house: Vec<&str> = REQUIREMENTS
            .iter()
            .filter(|r| r.scope_basis == ScopeBasis::House)
            .map(|r| r.id)
            .collect();
        assert_eq!(house.len(), 7, "{house:?}");
    }

    /// Art. 6(5): at least once a year, or periodically for a
    /// microenterprise. The house sets no window where the text sets none.
    #[test]
    fn a_microenterprise_reviews_the_framework_periodically_not_yearly() {
        let row = requirement("dora.art6.5").unwrap();
        assert_eq!(row.window_for(&profile("full", &[])), Some(365));
        assert_eq!(row.window_for(&profile("full", &["microenterprise"])), None);
        // Every other row keeps its window for a microenterprise.
        let micro = profile("full", &["microenterprise"]);
        for other in REQUIREMENTS.iter().filter(|r| r.id != "dora.art6.5") {
            assert_eq!(
                other.window_for(&micro),
                Some(other.window_days),
                "{}",
                other.id
            );
        }
    }

    #[test]
    fn sector_rows_follow_their_flags() {
        let plain = ids(&profile("full", &[]));
        for id in [
            "dora.art11.9",
            "dora.art12.5",
            "dora.art12.3.sub2",
            "dora.art25.2",
        ] {
            assert!(!plain.contains(&id), "{id} needs a sector flag");
        }
        let csd = ids(&profile("full", &["csd"]));
        assert!(csd.contains(&"dora.art11.9"));
        assert!(csd.contains(&"dora.art12.5"));
        assert!(csd.contains(&"dora.art25.2"));
        assert!(!csd.contains(&"dora.art12.3.sub2"));
        let ccp = ids(&profile("full", &["ccp"]));
        assert!(ccp.contains(&"dora.art12.3.sub2"));
        assert!(ccp.contains(&"dora.art25.2"));
        assert!(!ccp.contains(&"dora.art11.9"));
    }

    /// A feed row names its feed as the legal entity declares it.
    #[test]
    fn each_feed_keeps_the_name_a_legal_entity_declares_it_by() {
        assert_eq!(
            [Feed::Slo, Feed::Register].map(Feed::as_str),
            ["slo", "register"]
        );
    }

    /// Each incident row reads one fact of an imported incident, and the
    /// fact keeps its name in the catalogue.
    #[test]
    fn each_incident_row_reads_one_fact_of_an_imported_incident() {
        let row = |id: &str| requirement(id).unwrap_or_else(|| panic!("missing row {id}"));
        let facts = [
            ("dora.art11.8", IncidentFact::Records),
            ("dora.art13.3", IncidentFact::Lessons),
            ("dora.art18.1", IncidentFact::Classified),
            ("dora.art19.4.a", IncidentFact::InitialNotification),
            ("dora.art19.4.b", IncidentFact::IntermediateReport),
            ("dora.art19.4.c", IncidentFact::FinalReport),
        ];
        for (id, fact) in facts {
            assert_eq!(row(id).selector, Selector::Incident(fact), "{id}");
        }
        let incident_rows: Vec<&str> = REQUIREMENTS
            .iter()
            .filter(|r| r.evidence == EvidenceClass::Incident)
            .map(|r| r.id)
            .collect();
        assert_eq!(incident_rows, facts.map(|(id, _)| id));
        let names = IncidentFact::ALL.map(IncidentFact::as_str);
        assert_eq!(
            names,
            [
                "records",
                "lessons",
                "classified",
                "initial_notification",
                "intermediate_report",
                "final_report"
            ]
        );
    }

    #[test]
    fn revisit_rows_carry_the_decided_class_scope_and_weight() {
        let row = |id: &str| requirement(id).unwrap_or_else(|| panic!("missing row {id}"));
        assert_eq!(row("dora.art24.6").weight, 5);
        assert_eq!(row("dora.art24.6").scope, FunctionScope::CriticalImportant);
        assert_eq!(row("dora.art24.6").window_days, 365);
        assert_eq!(row("dora.art11.6.a").scope, FunctionScope::All);
        assert_eq!(
            row("dora.art11.6.sub2").scope,
            FunctionScope::CriticalImportant
        );
        assert_eq!(row("dora.art11.6.sub2").weight, 5);
        assert_eq!(row("dora.art12.6").weight, 5);
        assert_eq!(row("rts1774.art40").weight, 5);
        assert_eq!(row("rts1774.art40").window_days, 365);
        assert_eq!(row("dora.art16.1.g").window_days, 365);
        assert_eq!(row("dora.art13.3").evidence, EvidenceClass::Incident);
        assert_eq!(row("dora.art13.5").evidence, EvidenceClass::Manual);
        assert_eq!(row("dora.art28.8").evidence, EvidenceClass::Manual);
        assert_eq!(row("dora.art10.1").selector, Selector::Topology);
        for id in ["dora.art19.4.a", "dora.art19.4.b", "dora.art19.4.c"] {
            assert_eq!(row(id).evidence, EvidenceClass::Incident, "{id}");
        }
    }

    #[test]
    fn expected_status_defaults_follow_weight_and_profile() {
        let full = profile("full", &[]);
        let micro = profile("full", &["microenterprise"]);
        let simplified = profile("simplified", &[]);
        let gating = requirement("dora.art12.6").unwrap();
        let core = requirement("dora.art11.4").unwrap();
        let normal = requirement("dora.art28.8").unwrap();
        assert_eq!(gating.expected_status(&full), EXPECTED_STATUS_OPERATING);
        assert_eq!(core.expected_status(&full), EXPECTED_STATUS_OPERATING);
        assert_eq!(normal.expected_status(&full), EXPECTED_STATUS_EXISTING);
        assert_eq!(core.expected_status(&micro), EXPECTED_STATUS_EXISTING);
        let restore = requirement("rts1774.art40").unwrap();
        assert_eq!(
            restore.expected_status(&simplified),
            EXPECTED_STATUS_EXISTING
        );
    }

    #[test]
    fn profile_parsing_rejects_unknown_names_and_flags() {
        assert!(EntityProfile::parse("partial", &[]).is_err());
        assert!(EntityProfile::parse("full", &["bank".to_string()]).is_err());
        let p = profile("simplified", &["microenterprise", "nis2"]);
        assert_eq!(p.profile, Profile::Simplified);
        assert!(p.flags.microenterprise && p.flags.nis2 && !p.flags.csd);
        assert_eq!(p.label(), "simplified, microenterprise");
        assert_eq!(profile("full", &[]).label(), "full");
        assert_eq!(p.flag_names(), vec!["microenterprise", "nis2"]);
    }

    /// The one id form, written from a cite: `Art. 11(6)(a)` is
    /// `dora.art11.6.a`, `Art. 12(3), second subparagraph` is
    /// `dora.art12.3.sub2`, `Art. 11(6)(a), substantive changes` is
    /// `dora.art11.6.a.change`, `RTS 2024/1774 Art. 25` is `rts1774.art25`
    /// and `RTS 2024/1774 Art. 17(2)` is `rts1774.art17.2`.
    fn id_of_cite(cite: &str) -> String {
        if let Some(number) = cite.strip_prefix("RTS 2024/1774 Art. ") {
            let dotted = number.replace('(', ".").replace(')', "");
            return format!("rts1774.art{dotted}");
        }
        let rest = cite
            .strip_prefix("Art. ")
            .expect("a DORA cite starts with Art.");
        let (paragraphs, sub) = match rest.split_once(", ") {
            Some((paragraphs, "second subparagraph")) => (paragraphs, ".sub2"),
            Some((paragraphs, "substantive changes")) => (paragraphs, ".change"),
            Some((_, other)) => panic!("unknown subparagraph '{other}' in {cite}"),
            None => (rest, ""),
        };
        let dotted = paragraphs.replace('(', ".").replace(')', "");
        format!("dora.art{dotted}{sub}")
    }

    #[test]
    fn every_row_id_is_written_from_its_cite_in_one_form() {
        for r in REQUIREMENTS {
            assert_eq!(r.id, id_of_cite(r.cite), "{}", r.cite);
        }
    }

    #[test]
    fn no_two_rows_share_a_cite() {
        let mut seen = std::collections::BTreeSet::new();
        for r in REQUIREMENTS {
            assert!(seen.insert(r.cite), "{} is cited twice", r.cite);
        }
    }

    #[test]
    fn a_row_is_found_by_its_id_and_by_an_old_id_of_it() {
        let id = |old: &str| requirement(old).map(|r| r.id);
        assert_eq!(id("dora.art11.6.a"), Some("dora.art11.6.a"));
        assert_eq!(id("dora.art11.6a"), Some("dora.art11.6.a"));
        assert_eq!(id("dora.art11.6.switchover"), Some("dora.art11.6.sub2"));
        assert_eq!(id("dora.art99.1"), None);
    }

    #[test]
    fn every_row_belongs_to_a_listed_article() {
        for r in REQUIREMENTS {
            assert!(
                ARTICLES.iter().any(|(key, _)| *key == r.article),
                "{}",
                r.id
            );
        }
    }

    /// RTS 2024/1774 Art. 26 (response and recovery plans, full framework)
    /// and Art. 39 (the business continuity plan of the simplified
    /// framework) are scored from the plan scenarios tested for each
    /// critical or important function.
    #[test]
    fn the_plan_scenario_rows_follow_their_articles() {
        for (id, cite, profiles) in [
            ("rts1774.art26", "RTS 2024/1774 Art. 26", ProfileSet::Full),
            (
                "rts1774.art39",
                "RTS 2024/1774 Art. 39",
                ProfileSet::Simplified,
            ),
        ] {
            let row = requirement(id).unwrap_or_else(|| panic!("missing row {id}"));
            assert_eq!(row.article, "rts1774", "{id}");
            assert_eq!(row.cite, cite);
            assert_eq!(row.selector, Selector::Scenarios, "{id}");
            assert_eq!(row.evidence, EvidenceClass::Test, "{id}");
            assert_eq!(row.profiles, profiles, "{id}");
            assert_eq!(row.scope, FunctionScope::CriticalImportant, "{id}");
            assert_eq!(row.scope_basis, ScopeBasis::Regulation, "{id}");
            assert_eq!(row.micro, MicroRule::Any, "{id}");
            assert_eq!(row.weight, 2, "{id}");
            assert_eq!(row.window_days, 365, "{id}");
            assert_eq!(row.strength, EvidenceStrength::Direct, "{id}");
        }
        let full = ids(&profile("full", &[]));
        assert!(full.contains(&"rts1774.art26") && !full.contains(&"rts1774.art39"));
        let micro = ids(&profile("full", &["microenterprise"]));
        assert!(micro.contains(&"rts1774.art26"), "Art. 26 carves none out");
        let simplified = ids(&profile("simplified", &["microenterprise"]));
        assert!(simplified.contains(&"rts1774.art39"));
        assert!(!simplified.contains(&"rts1774.art26"));
        // 55 with Art. 8(5). Tumult 3.0.8 shipped 2026.12; the one id
        // form of 3.0.9 renames five rows, so it was 2026.12.1. The row of
        // RTS 2024/1774 Art. 9 makes 56 and 2026.12.2. The two rows of a
        // re-test after a change make 58 and 2026.12.3. Three branches
        // each made a 2026.12.4 of their own: the incident rows that read
        // one fact each of an imported incident, the house reading of the
        // two SLO rows, and the note of Art. 28(3) on the reconciled
        // register. All three together make 2026.12.5.
        assert_eq!(REQUIREMENTS.len(), 58);
        assert_eq!(REQUIREMENTS_VERSION, "2026.12.5");
    }

    /// The two SLO rows read the SLO feed, and each says the house
    /// reading: what counts and what is left to pillar S.
    #[test]
    fn each_slo_row_reads_the_slo_feed_and_says_the_house_reading() {
        for id in ["dora.art10.2", "dora.art17.3.a"] {
            let row = requirement(id).unwrap_or_else(|| panic!("missing row {id}"));
            assert_eq!(row.selector, Selector::Feed(Feed::Slo), "{id}");
            assert_eq!(row.window_days, SLO, "{id}");
            assert_eq!(row.help, Some(SLO_HELP), "{id}");
        }
        assert!(SLO_HELP.contains("burn-rate alert") && SLO_HELP.contains("pillar S"));
    }

    /// Art. 28(3) reads the register of information the entity imported,
    /// reconciled with the peers its functions reach. A peer the register
    /// does not cover is a risk, not a lower value of the row.
    #[test]
    fn the_row_of_art_28_3_reads_the_register_reconciled_with_the_peers_seen() {
        let row = requirement("dora.art28.3").expect("a row for Art. 28(3)");
        assert_eq!(row.selector, Selector::Feed(Feed::Register));
        assert_eq!(row.evidence, EvidenceClass::Manual);
        assert_eq!(row.window_days, 365);
        assert_eq!(row.scope, FunctionScope::All);
        let help = row.help.unwrap_or_default();
        for words in [
            "tumult roi import",
            "peer_not_in_register",
            "does not lower the row",
        ] {
            assert!(help.contains(words), "{words}: {help}");
        }
    }

    /// DORA Art. 11(6)(a) asks for a test after any substantive change of
    /// the systems behind a critical or important function. The clause
    /// itself names those functions, so the boundary is the regulation's.
    /// Art. 11 is in Chapter II, so it binds the full framework only.
    #[test]
    fn the_change_clause_of_art_11_6_a_is_a_row_of_its_own_for_critical_or_important_functions() {
        let row = requirement("dora.art11.6.a.change").expect("a row for the change clause");
        assert_eq!(row.article, "11");
        assert_eq!(row.cite, "Art. 11(6)(a), substantive changes");
        assert_eq!(row.selector, Selector::AfterChange { kinds: CONTINUITY });
        assert_eq!(row.evidence, EvidenceClass::Test);
        assert_eq!(row.weight, 2);
        assert_eq!(row.window_days, 365);
        assert_eq!(row.profiles, ProfileSet::Full);
        assert_eq!(row.micro, MicroRule::Any);
        assert_eq!(row.flag, FlagRule::None);
        assert_eq!(row.scope, FunctionScope::CriticalImportant);
        assert_eq!(row.scope_basis, ScopeBasis::Regulation);
        assert_eq!(row.strength, EvidenceStrength::Direct);
        assert_eq!(row.source_url(), DORA_ELI);
        assert_eq!(row.law_reference(), "dora.art11.6.a");
        assert!(
            row.help.is_some_and(|text| text.contains("grace days")),
            "{:?}",
            row.help
        );
        assert_eq!(
            row.expected_status(&profile("full", &[])),
            EXPECTED_STATUS_EXISTING
        );
        assert!(row.binds(true) && !row.binds(false));
        assert!(ids(&profile("full", &[])).contains(&"dora.art11.6.a.change"));
        assert!(ids(&profile("full", &["microenterprise"])).contains(&"dora.art11.6.a.change"));
        assert!(!ids(&profile("simplified", &[])).contains(&"dora.art11.6.a.change"));
        let cited = requirement("DORA Art. 11(6)(a), substantive changes").map(|r| r.id);
        assert_eq!(cited, Some("dora.art11.6.a.change"));
        let yearly = requirement("dora.art11.6.a").map(|r| r.id);
        assert_eq!(
            yearly,
            Some("dora.art11.6.a"),
            "the yearly row keeps its id"
        );
    }

    /// RTS 2024/1774 Art. 17(2) asks a central counterparty or a central
    /// securities depository to test under stress after a significant
    /// change. It binds every ICT system: checking it on critical or
    /// important functions only is the house's choice.
    #[test]
    fn the_stress_test_after_a_change_of_rts_1774_art_17_2_binds_a_ccp_or_a_csd() {
        let row = requirement("rts1774.art17.2").expect("a row for RTS 2024/1774 Art. 17(2)");
        assert_eq!(row.article, "rts1774");
        assert_eq!(row.cite, "RTS 2024/1774 Art. 17(2)");
        assert_eq!(
            row.selector,
            Selector::AfterChange {
                kinds: &["performance", "chaos"]
            }
        );
        assert_eq!(row.evidence, EvidenceClass::Test);
        assert_eq!(row.weight, 2);
        assert_eq!(row.window_days, 365);
        assert_eq!(row.profiles, ProfileSet::Full);
        assert_eq!(row.flag, FlagRule::CsdOrCcp);
        assert_eq!(row.scope, FunctionScope::CriticalImportant);
        assert_eq!(row.scope_basis, ScopeBasis::House);
        assert_eq!(row.source_url(), super::super::scenarios::RTS_1774_ELI);
        assert_eq!(row.law_reference(), "rts1774.art17.2");
        assert!(row.help.is_some());
        assert!(!ids(&profile("full", &[])).contains(&"rts1774.art17.2"));
        assert!(ids(&profile("full", &["ccp"])).contains(&"rts1774.art17.2"));
        assert!(ids(&profile("full", &["csd"])).contains(&"rts1774.art17.2"));
        assert!(!ids(&profile("simplified", &["ccp"])).contains(&"rts1774.art17.2"));
        let cited = requirement("RTS 2024/1774 Art. 17(2)").map(|r| r.id);
        assert_eq!(cited, Some("rts1774.art17.2"));
    }

    /// RTS 2024/1774 Art. 9 asks for capacity and performance management.
    /// Load runs are direct evidence of it, so its row is scored from
    /// them. Art. 9 is in Title II of the RTS, so it binds the full
    /// framework only. It binds every ICT system: checking it on critical
    /// or important functions only is the house's choice, and so is the
    /// window of a quarter.
    #[test]
    fn the_capacity_row_of_rts_1774_art_9_is_scored_from_load_runs_under_the_full_framework() {
        let row = requirement("rts1774.art9").expect("a row for RTS 2024/1774 Art. 9");
        assert_eq!(row.article, "rts1774");
        assert_eq!(row.cite, "RTS 2024/1774 Art. 9");
        assert_eq!(row.selector, Selector::Load);
        assert_eq!(row.evidence, EvidenceClass::Test);
        assert_eq!(row.weight, 2);
        assert_eq!(row.window_days, 90);
        assert_eq!(row.profiles, ProfileSet::Full);
        assert_eq!(row.micro, MicroRule::Any);
        assert_eq!(row.flag, FlagRule::None);
        assert_eq!(row.scope, FunctionScope::CriticalImportant);
        assert_eq!(row.scope_basis, ScopeBasis::House);
        assert_eq!(row.strength, EvidenceStrength::Direct);
        assert_eq!(row.source_url(), super::super::scenarios::RTS_1774_ELI);
        assert!(
            row.help
                .is_some_and(|text| text.contains("ran its whole plan")),
            "{:?}",
            row.help
        );
        assert!(ids(&profile("full", &[])).contains(&"rts1774.art9"));
        assert!(ids(&profile("full", &["microenterprise"])).contains(&"rts1774.art9"));
        assert!(!ids(&profile("simplified", &[])).contains(&"rts1774.art9"));
        let cited = requirement("RTS 2024/1774 Art. 9").map(|r| r.id);
        assert_eq!(cited, Some("rts1774.art9"));
    }

    /// The exports date themselves by the day of the version, so a new
    /// version needs a new day.
    #[test]
    fn the_registry_date_is_a_day_in_the_month_of_its_version() {
        let mut parts = REQUIREMENTS_VERSION.split('.');
        let (year, month) = (parts.next().unwrap(), parts.next().unwrap());
        let day = format!("{year}-{month:0>2}-");
        assert!(REQUIREMENTS_DATE.starts_with(&day), "{REQUIREMENTS_DATE}");
        assert!(
            REQUIREMENTS_DATE.ends_with("T00:00:00Z"),
            "{REQUIREMENTS_DATE}"
        );
        assert_eq!(REQUIREMENTS_DATE.len(), "2026-12-05T00:00:00Z".len());
    }

    /// Art. 8 is in Chapter II, so under Art. 16(1) it binds the full
    /// framework only. Paragraphs 3 and 7 spare microenterprises. The
    /// yearly paragraphs (1, 2 and 7) take a year; the house gives 3 and
    /// 6 a year too, and 8(4) the telemetry window of the topology rows.
    /// Paragraph 5 binds fewer functions and has a test of its own.
    #[test]
    fn the_art_8_rows_cite_their_paragraphs_and_bind_the_full_framework_only() {
        use EvidenceClass::{Manual, Telemetry};
        use Selector::{Attestation, FunctionAssessed, Topology};
        for (paragraph, selector, evidence, window) in [
            (1, FunctionAssessed, Manual, 365),
            (2, Attestation, Manual, 365),
            (3, Attestation, Manual, 365),
            (4, Topology, Telemetry, 90),
            (6, Attestation, Manual, 365),
            (7, Attestation, Manual, 365),
        ] {
            let id = format!("dora.art8.{paragraph}");
            let row = requirement(&id).unwrap_or_else(|| panic!("missing row {id}"));
            let cite = format!("Art. 8({paragraph})");
            assert_eq!((row.article, row.cite), ("8", cite.as_str()), "{id}");
            assert_eq!(row.selector, selector, "{id}");
            assert_eq!(row.evidence, evidence, "{id}");
            assert_eq!(row.window_days, window, "{id}");
            assert_eq!(row.profiles, ProfileSet::Full, "{id}");
            let exempt = matches!(paragraph, 3 | 7);
            assert_eq!(row.micro == MicroRule::Exempt, exempt, "{id}");
            assert_eq!(row.flag, FlagRule::None, "{id}");
            assert_eq!(row.scope, FunctionScope::All, "{id}");
            assert_eq!(row.weight, 2, "{id}");
        }
        assert_eq!(article_title("8"), Some("Identification"));
        let art8 = |p: EntityProfile| -> Vec<&'static str> {
            applicable(&p)
                .map(|r| r.id)
                .filter(|id| id.starts_with("dora.art8."))
                .collect()
        };
        assert_eq!(
            art8(profile("full", &[])),
            [
                "dora.art8.1",
                "dora.art8.2",
                "dora.art8.3",
                "dora.art8.4",
                "dora.art8.5",
                "dora.art8.6",
                "dora.art8.7"
            ]
        );
        assert_eq!(
            art8(profile("full", &["microenterprise"])),
            [
                "dora.art8.1",
                "dora.art8.2",
                "dora.art8.4",
                "dora.art8.5",
                "dora.art8.6"
            ]
        );
        assert!(art8(profile("simplified", &[])).is_empty());
        assert!(art8(profile("simplified", &["microenterprise"])).is_empty());
    }

    /// Art. 8(5) asks to document the processes that depend on ICT
    /// third-party service providers, and the interconnections with the
    /// providers behind critical or important functions. A provider is a
    /// party to a contract, and Tumult learns who they are only from the
    /// register of information. So a verified record attests the row.
    /// The paragraph limits the interconnections to critical or important
    /// functions, not the processes, so that limit on the whole row is
    /// the house's. No microenterprise carve-out: the text has none.
    #[test]
    fn the_art_8_5_row_is_attested_on_critical_or_important_functions_of_the_full_framework() {
        let row = requirement("dora.art8.5").expect("the Art. 8(5) row");
        assert_eq!((row.article, row.cite), ("8", "Art. 8(5)"));
        assert_eq!(
            row.title,
            "Processes dependent on ICT third-party service providers identified and documented; \
             interconnections with ICT third-party service providers that support critical or \
             important functions identified"
        );
        assert_eq!(row.selector, Selector::Attestation);
        assert_eq!(row.evidence, EvidenceClass::Manual);
        assert_eq!(row.profiles, ProfileSet::Full);
        assert_eq!(row.micro, MicroRule::Any);
        assert_eq!(row.flag, FlagRule::None);
        assert_eq!(row.scope, FunctionScope::CriticalImportant);
        assert_eq!(row.scope_basis, ScopeBasis::House);
        assert!(row.binds(true) && !row.binds(false));
        assert_eq!(row.window_days, 365);
        assert_eq!(row.weight, 2);
        let help = row.help.expect("the row tells the reader where to look");
        for words in [
            "external peers on the Star Map",
            "not an ICT third-party service provider",
            "not counted as evidence",
            "A verified record that cites this row",
        ] {
            assert!(help.contains(words), "{words:?} in {help:?}");
        }
        assert_eq!(requirement("dora.art8.4").unwrap().help, None);
    }

    /// Art. 28(8) asks for exit strategies for the ICT services that
    /// support critical or important functions. The provision draws that
    /// line, not the house.
    #[test]
    fn the_exit_plan_row_binds_critical_or_important_functions_only() {
        let row = requirement("dora.art28.8").unwrap();
        assert_eq!(row.scope, FunctionScope::CriticalImportant);
        assert_eq!(row.scope_basis, ScopeBasis::Regulation);
        assert!(row.binds(true));
        assert!(!row.binds(false));
    }

    /// Each row links the act it comes from by its ELI.
    #[test]
    fn every_row_links_the_eli_of_its_act() {
        for r in REQUIREMENTS {
            let want = if r.id.starts_with("rts1774.") {
                "https://eur-lex.europa.eu/eli/reg_del/2024/1774/oj"
            } else {
                "https://eur-lex.europa.eu/eli/reg/2022/2554/oj"
            };
            assert_eq!(r.source_url(), want, "{}", r.id);
        }
    }
}
