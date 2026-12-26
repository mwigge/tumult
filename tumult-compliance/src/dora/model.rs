//! Inputs of the DORA coverage and maturity scores.
//!
//! Everything the scores read is gathered into [`Inputs`] first, so the
//! arithmetic is a pure function of one value: the lake loader fills it in
//! production and the tests build it by hand.

use std::collections::BTreeMap;

use tumult_core::compliance::{EntityProfile, IncidentFact};
use tumult_core::slo::TestAdvice;

use super::change::Changes;
use super::params::HouseParams;

/// Nanoseconds in one day.
pub const DAY_NS: i64 = 86_400_000_000_000;

/// Day number (days since 1970-01-01, UTC) of a timestamp.
#[must_use]
pub fn day_of(ns: i64) -> i64 {
    ns.div_euclid(DAY_NS)
}

/// Last nanosecond of a day.
#[must_use]
pub fn end_of_day(day: i64) -> i64 {
    (day + 1) * DAY_NS - 1
}

/// Day number of a civil date (proleptic Gregorian, UTC).
#[must_use]
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * shifted + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DD` of a day number.
#[must_use]
pub fn format_day(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Day number of a `YYYY-MM-DD` date; `None` when the text is not one or
/// names a day that does not exist.
#[must_use]
pub fn parse_day(text: &str) -> Option<i64> {
    let mut parts = text.trim().splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.get(..2)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // A day the month does not have (30 February) lands in the next
    // month, so it does not read back as written.
    let number = days_from_civil(year, month, day);
    (format_day(number) == format!("{year:04}-{month:02}-{day:02}")).then_some(number)
}

/// Criticality tier of a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    Critical,
    Important,
    Other,
}

impl Tier {
    /// Parse the stored tier name; anything that is not `critical` or
    /// `important` is `other`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "critical" => Self::Critical,
            "important" => Self::Important,
            _ => Self::Other,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::Important => "important",
            Self::Other => "other",
        }
    }

    /// Whether requirements scoped to critical and important functions
    /// bind this tier.
    #[must_use]
    pub fn is_critical_or_important(self) -> bool {
        self != Self::Other
    }

    /// Criticality weight `c_f`.
    #[must_use]
    pub fn weight(self, params: &HouseParams) -> f64 {
        match self {
            Self::Critical => params.criticality.critical,
            Self::Important => params.criticality.important,
            Self::Other => params.criticality.other,
        }
    }
}

/// One planned test of a function's own test plan (Art. 25(3)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTest {
    pub kind: String,
    pub interval_days: u32,
}

/// A registered function: the unit both scores are computed on.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// The `ict.entity.id` the function is registered under.
    pub id: String,
    pub name: String,
    pub tier: Tier,
    pub rto_s: Option<f64>,
    pub rpo_s: Option<f64>,
    /// When the criticality assessment was last done.
    pub last_assessed_ns: Option<i64>,
    /// Org-unit path the function belongs to.
    pub org_unit: Option<String>,
    /// Requirement ids the owner has declared a policy, plan or target
    /// for (the "Designed" status).
    pub declared: Vec<String>,
    pub test_plan: Vec<PlannedTest>,
    /// A recurring run is scheduled against the function.
    pub scheduled: bool,
    /// False for the synthetic function that stands in for an
    /// `ict.entity.id` nobody registered.
    pub registered: bool,
    /// `F<n>` register codes, one per licensed activity.
    pub register_codes: Vec<String>,
}

impl Function {
    /// A registered function with nothing declared.
    #[must_use]
    pub fn new(id: &str, tier: Tier) -> Self {
        Self {
            id: id.to_string(),
            name: id.to_string(),
            tier,
            rto_s: None,
            rpo_s: None,
            last_assessed_ns: None,
            org_unit: None,
            declared: Vec::new(),
            test_plan: Vec::new(),
            scheduled: false,
            registered: true,
            register_codes: Vec::new(),
        }
    }
}

/// Where a piece of evidence came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// An automated run.
    Run,
    /// A verified manual record.
    Manual,
}

impl Source {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Manual => "manual",
        }
    }
}

/// Where a record of a feed came from. The rows of incidents, of SLOs and
/// of the register of information read no run and no manual record: they
/// read these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedSource {
    /// An incident, as its imported reports give it.
    Incident,
    /// An active SLO.
    Slo,
    /// The import of the register of information in force.
    Register,
}

impl FeedSource {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Incident => "incident",
            Self::Slo => "slo",
            Self::Register => "register",
        }
    }
}

/// One record a feed row reads for a cell, and what it gives the cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeedRecord<'a> {
    pub source: FeedSource,
    /// The reference of the incident, the id of the SLO or the id of the
    /// import.
    pub id: &'a str,
    /// When the incident occurred or the register was imported. An SLO is
    /// dated by the as-of time: the end of the window it is judged over.
    pub at_ns: i64,
    pub age_days: i64,
    /// What the record shows the row: `met` or `not met` for an incident;
    /// `alerting`, `no alert` or `no events` for an SLO; `in force` for an
    /// import.
    pub outcome: &'static str,
    /// What the record gives the cell, 0 to 1.
    pub v: f64,
}

/// Outcome of a piece of evidence. Inconclusive evidence is dropped at
/// load time: it is not evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Partial,
    Failed,
}

impl Outcome {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Partial => "partial",
            Self::Failed => "failed",
        }
    }

    /// Outcome factor `o`.
    #[must_use]
    pub fn factor(self, params: &HouseParams) -> f64 {
        match self {
            Self::Passed => params.outcome.passed,
            Self::Partial => params.outcome.partial,
            Self::Failed => params.outcome.failed,
        }
    }
}

/// One dated piece of evidence: an automated run or a verified manual
/// record.
#[derive(Debug, Clone, PartialEq)]
pub struct Evidence {
    pub id: String,
    pub source: Source,
    /// Functions the evidence names. A manual record naming none speaks
    /// for the legal entity as a whole (attestations only).
    pub functions: Vec<String>,
    /// Services the evidence targeted.
    pub services: Vec<String>,
    /// Workload node ids (`wl:…`) the evidence targeted.
    pub workloads: Vec<String>,
    pub system: Option<String>,
    pub component: Option<String>,
    pub env: Option<String>,
    /// Name of the experiment; a finding is closed by a later pass of the
    /// same experiment.
    pub experiment: String,
    /// Test discipline (`chaos`, `dr`, `load`, …); `None` for a record
    /// that is not a test.
    pub kind: Option<String>,
    /// Manual exercise type (`tabletop`, `drill`, …).
    pub exercise_type: Option<String>,
    /// Requirement ids a manual record cites.
    pub cited: Vec<String>,
    pub outcome: Outcome,
    pub at_ns: i64,
    pub rto_target_s: Option<f64>,
    pub rto_measured_s: Option<f64>,
    pub rpo_target_s: Option<f64>,
    pub rpo_measured_s: Option<f64>,
    /// The run watched for recovery and its target did not come back: a
    /// failed recovery with no recovery time.
    pub unrecovered: bool,
    /// Whether the run ran a step that backs up or restores data, and
    /// whether every such step succeeded: `None` when it ran none,
    /// `Some(false)` when one failed. `None` for a manual record.
    pub restore_step: Option<bool>,
    /// The plan scenarios of RTS 2024/1774 the test names (the
    /// `scenarios` of a run's regulatory block, or of a manual record).
    pub scenarios: Vec<String>,
    /// What the load of a run measured of capacity and performance:
    /// `None` when the run ran no load, and for a manual record.
    pub load: Option<LoadFacts>,
    /// The `service.version` of its target the run recorded; `None` when
    /// it recorded none or saw more than one, and for a manual record.
    pub version: Option<String>,
    /// What the run cost each active SLO it named, in the order the run
    /// kept them. Empty for a run that named none, and for a manual
    /// record.
    pub slos: Vec<SloCost>,
    /// What is known of the approver when no other person is known to have
    /// approved the run, that an admin let it start by break-glass, or who
    /// allowed the test of a run that needed no approval
    /// ([`RunPeople::approval_in_words`]). `None` when another person
    /// approved it, and for a manual record.
    ///
    /// [`RunPeople::approval_in_words`]: tumult_core::types::RunPeople::approval_in_words
    pub approval: Option<std::borrow::Cow<'static, str>>,
}

/// What a run cost an active SLO it named, as the run kept it: the band of
/// the test advice when it started says why the test ran then, and the
/// budget it burned says what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct SloCost {
    pub slo_id: String,
    /// The name of the SLO in the version in force.
    pub name: String,
    /// The band of the test advice of the SLO when the run started:
    /// `room`, `care`, `protect` or `freeze`. `None` when the run could not
    /// read the budget, and for a run kept before the lake kept the band.
    pub band_at_start: Option<String>,
    /// The share of the error budget of one window the run burned, from 0.
    /// `None` when the run read no event of the SLO.
    pub budget_burned: Option<f64>,
}

/// What the load of a run shows of capacity and performance, the
/// evidence RTS 2024/1774 Art. 9 asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadFacts {
    /// The load ran its whole plan: it measured requests, it was not
    /// aborted and no window of its plan is missing.
    pub ran_plan: bool,
    /// An objective on latency, throughput or capacity was judged: met
    /// or breached, not inconclusive.
    pub judged: bool,
}

impl LoadFacts {
    /// Whether the load is evidence of capacity and performance: it ran
    /// its whole plan and judged an objective on them.
    #[must_use]
    pub fn counts(self) -> bool {
        self.ran_plan && self.judged
    }
}

impl Evidence {
    /// A passed automated run of `kind` against one function.
    #[must_use]
    pub fn run(id: &str, function: &str, kind: &str, at_ns: i64) -> Self {
        Self {
            id: id.to_string(),
            source: Source::Run,
            functions: vec![function.to_string()],
            services: Vec::new(),
            workloads: Vec::new(),
            system: None,
            component: None,
            env: None,
            experiment: id.to_string(),
            kind: Some(kind.to_string()),
            exercise_type: None,
            cited: Vec::new(),
            outcome: Outcome::Passed,
            at_ns,
            rto_target_s: None,
            rto_measured_s: None,
            rpo_target_s: None,
            rpo_measured_s: None,
            unrecovered: false,
            restore_step: None,
            scenarios: Vec::new(),
            load: None,
            version: None,
            slos: Vec::new(),
            approval: None,
        }
    }

    /// A passed `dr` run against one function whose backup or restore
    /// step succeeded.
    #[must_use]
    pub fn restore(id: &str, function: &str, at_ns: i64) -> Self {
        Self {
            restore_step: Some(true),
            ..Self::run(id, function, "dr", at_ns)
        }
    }

    /// A passed, verified manual record of `exercise_type`.
    #[must_use]
    pub fn manual(id: &str, functions: &[&str], exercise_type: &str, at_ns: i64) -> Self {
        Self {
            source: Source::Manual,
            functions: functions.iter().map(|f| (*f).to_string()).collect(),
            kind: None,
            exercise_type: Some(exercise_type.to_string()),
            ..Self::run(id, "", "", at_ns)
        }
    }

    /// Whether the evidence names `function`.
    #[must_use]
    pub fn names(&self, function: &str) -> bool {
        self.functions.iter().any(|f| f == function)
    }
}

/// One service, as seen in telemetry or declared in the register.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub name: String,
    /// Conformance level 0–4 of its telemetry resource.
    pub level: u8,
    /// Functions the service supports.
    pub functions: Vec<String>,
    /// Whether the service emitted telemetry inside the conformance
    /// window.
    pub observed: bool,
    /// First telemetry ever seen from the service.
    pub first_seen_ns: Option<i64>,
    pub last_seen_ns: Option<i64>,
    pub env: Option<String>,
    pub system: Option<String>,
    pub component: Option<String>,
}

impl Service {
    /// An observed service at `level` supporting `functions`.
    #[must_use]
    pub fn observed(name: &str, level: u8, functions: &[&str], last_seen_ns: i64) -> Self {
        Self {
            name: name.to_string(),
            level,
            functions: functions.iter().map(|f| (*f).to_string()).collect(),
            observed: true,
            first_seen_ns: Some(0),
            last_seen_ns: Some(last_seen_ns),
            env: None,
            system: None,
            component: None,
        }
    }

    /// A service the register declares that has emitted no telemetry.
    #[must_use]
    pub fn silent(name: &str, functions: &[&str]) -> Self {
        Self {
            observed: false,
            first_seen_ns: None,
            last_seen_ns: None,
            ..Self::observed(name, 0, functions, 0)
        }
    }
}

/// A workload from the deployment manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workload {
    /// `wl:<namespace>/<kind>/<name>`.
    pub id: String,
    /// The service whose telemetry joins the workload.
    pub service: Option<String>,
}

/// How much an SLO matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SloCriticality {
    Blocking,
    Major,
    Minor,
}

/// One active SLO of the legal entity, judged over its window at the
/// as-of time ([`super::slo`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Slo {
    pub id: String,
    /// The name of the SLO in the version in force.
    pub name: String,
    /// The function the SLO serves: the one it names, else the one
    /// function its service supports. `None` when the service supports
    /// several or none: the SLO then serves each function of its service.
    pub function: Option<String>,
    pub service: Option<String>,
    pub criticality: SloCriticality,
    /// The SLO has a burn-rate alert: its alert thresholds and early
    /// warning.
    pub alerting: bool,
    /// Whether the window met the target; `None` when the window holds no
    /// valid event.
    pub met: Option<bool>,
    /// Share of the error budget left, 0–1; `None` when the window holds
    /// no valid event.
    pub remaining: Option<f64>,
    /// Share of the valid events of the window that were good, 0 to 1;
    /// `None` when the window holds no valid event.
    pub attainment: Option<f64>,
    /// The test advice of the window at the as-of time; `None` when its
    /// budget cannot be read.
    pub advice: Option<TestAdvice>,
}

/// The SLO feed: the active SLOs of the legal entity and the days the
/// daemon counted for them.
#[derive(Debug, Clone, PartialEq)]
pub enum SloFeed {
    NotConnected,
    /// `history_days` are the days before the as-of day on which an
    /// active SLO counted a valid event.
    Connected {
        slos: Vec<Slo>,
        history_days: u32,
    },
}

/// One incident the legal entity reported to its competent authority, as
/// its imported reports give it. Whether it is closed, and whether its
/// failure mode was tested before, the score derives from its tests and
/// the evidence ([`super::incident`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incident {
    /// The reference the entity gave the incident (field 2.1).
    pub id: String,
    /// Functions affected; none means the whole legal entity.
    pub functions: Vec<String>,
    /// When the incident occurred.
    pub at_ns: i64,
    /// When the incident was over, as its reports tell. A test closes the
    /// incident only with a pass after this time.
    pub ended_ns: i64,
    /// The experiments linked to the incident, the tests of its failure
    /// mode. An incident with none never closes.
    pub tests: Vec<String>,
    /// What the incident rows ask of the incident, one obligation a fact.
    /// A fact with no obligation is not asked of it: the reports of
    /// Art. 19(4) of an incident reclassified as non-major.
    pub obligations: Vec<Obligation>,
}

impl Incident {
    /// What the incident rows ask of the incident about `fact`.
    #[must_use]
    pub fn obligation(&self, fact: IncidentFact) -> Option<&Obligation> {
        self.obligations.iter().find(|o| o.fact == fact)
    }
}

/// One fact an incident row asks of an incident, when the row asks it,
/// and when the reports of the incident first showed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Obligation {
    pub fact: IncidentFact,
    /// When the fact falls due: the deadline of a report of Art. 19(4).
    /// `None` for a fact asked from the time of the incident.
    pub due_ns: Option<i64>,
    /// When the reports first showed the fact; `None` while they do not.
    pub met_ns: Option<i64>,
    /// Whether the files give the times the lateness of a report rests
    /// on: when it was sent, and when the report its deadline counts from
    /// was sent. When one is only a time it was sent by, a report sent
    /// after its deadline is not called late.
    pub times_given: bool,
}

impl Obligation {
    /// Whether the reports showed the fact by `as_of_ns`.
    #[must_use]
    pub fn met(&self, as_of_ns: i64) -> bool {
        self.met_ns.is_some_and(|met| met <= as_of_ns)
    }

    /// Whether the row asks the fact at `as_of_ns`: a fact with no
    /// deadline at once, a report once it falls due or is submitted.
    #[must_use]
    pub fn asked(&self, as_of_ns: i64) -> bool {
        self.due_ns.is_none_or(|due| due <= as_of_ns) || self.met(as_of_ns)
    }
}

/// The incident register feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncidentFeed {
    NotConnected,
    Connected(Vec<Incident>),
}

/// Deployment-wide facts the upper gates read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // one bool per gate condition
pub struct Facts {
    pub alert_rules_exported: bool,
    pub forecasts_with_provenance: bool,
    pub posture_delta_two_quarters: bool,
    pub register_connected: bool,
    /// When the register of information was last reconciled.
    pub register_reconciled_ns: Option<i64>,
    /// The id of the import of the register of information in force.
    pub register_import: Option<String>,
    /// Whether any dependency topology has been observed.
    pub topology_observed: bool,
}

/// Stored daily values of `v(function, requirement)`, keyed by
/// `(function id, requirement id)` then day number: the rows the daily
/// job wrote on the day they describe. `None` is a day stored as unknown
/// or without events. A day with no entry was never stored. Neither
/// counts toward the Operating streak.
pub type Snapshots = BTreeMap<(String, String), BTreeMap<i64, Option<f64>>>;

/// Everything the scores read, for one legal entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Inputs {
    pub as_of_ns: i64,
    pub entity: EntityProfile,
    pub functions: Vec<Function>,
    pub evidence: Vec<Evidence>,
    pub services: Vec<Service>,
    pub workloads: Vec<Workload>,
    pub slos: SloFeed,
    pub incidents: IncidentFeed,
    pub facts: Facts,
    pub snapshots: Snapshots,
    /// The changes of the services, for the re-test after a change.
    pub changes: Changes,
}

impl Inputs {
    /// Inputs with nothing connected and nothing registered.
    #[must_use]
    pub fn empty(as_of_ns: i64, entity: EntityProfile) -> Self {
        Self {
            as_of_ns,
            entity,
            functions: Vec::new(),
            evidence: Vec::new(),
            services: Vec::new(),
            workloads: Vec::new(),
            slos: SloFeed::NotConnected,
            incidents: IncidentFeed::NotConnected,
            facts: Facts::default(),
            snapshots: Snapshots::new(),
            changes: Changes::default(),
        }
    }

    /// Whether every function comes from the register.
    #[must_use]
    pub fn functions_registered(&self) -> bool {
        !self.functions.is_empty() && self.functions.iter().all(|f| f.registered)
    }

    /// The function with this id.
    #[must_use]
    pub fn function(&self, id: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.id == id)
    }

    /// Highest criticality weight among the functions a service supports;
    /// `None` when it maps to no function.
    #[must_use]
    pub fn service_weight(&self, service: &Service, params: &HouseParams) -> Option<f64> {
        service
            .functions
            .iter()
            .filter_map(|id| self.function(id))
            .map(|f| f.tier.weight(params))
            .fold(None, |best, w| Some(best.map_or(w, |b: f64| b.max(w))))
    }
}

/// Round to two decimals, half up, tolerant of binary representation
/// error (3.825 is stored as 3.82499…).
#[must_use]
pub fn round2(value: f64) -> f64 {
    (value * 100.0 + 1e-6).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_round_trip_through_day_numbers() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(format_day(0), "1970-01-01");
        let d = parse_day("2026-11-13").unwrap();
        assert_eq!(format_day(d), "2026-11-13");
        assert_eq!(format_day(d + 30), "2026-12-13");
        assert_eq!(d - parse_day("2026-06-16").unwrap(), 150);
        assert_eq!(d - parse_day("2026-02-10").unwrap(), 276);
        assert_eq!(d - parse_day("2025-06-20").unwrap(), 511);
        assert_eq!(
            parse_day("2024-02-29").map(format_day).unwrap(),
            "2024-02-29"
        );
        assert_eq!(parse_day("2026-11-13T10:00:00Z"), Some(d));
        assert_eq!(parse_day("yesterday"), None);
        assert_eq!(parse_day("2026-13-01"), None);
        // A day the month does not have is no date.
        for impossible in [
            "2026-02-30",
            "2026-02-29",
            "2026-04-31",
            "2025-11-31",
            "2026-00-10",
        ] {
            assert_eq!(parse_day(impossible), None, "{impossible}");
        }
        assert!(parse_day("2028-02-29").is_some());
        assert!(parse_day("2026-12-31").is_some());
    }

    #[test]
    fn day_of_floors_toward_the_past() {
        assert_eq!(day_of(0), 0);
        assert_eq!(day_of(DAY_NS - 1), 0);
        assert_eq!(day_of(DAY_NS), 1);
        assert_eq!(day_of(-1), -1);
        assert_eq!(day_of(end_of_day(7)), 7);
    }

    #[test]
    fn tiers_parse_and_weigh() {
        let p = HouseParams::default();
        assert_eq!(Tier::parse("Critical"), Tier::Critical);
        assert_eq!(Tier::parse("important"), Tier::Important);
        assert_eq!(Tier::parse("standard"), Tier::Other);
        assert_eq!(Tier::Critical.weight(&p), 3.0);
        assert_eq!(Tier::Other.weight(&p), 1.5);
        assert!(!Tier::Other.is_critical_or_important());
    }

    #[test]
    fn round2_rounds_ties_up() {
        assert_eq!(round2(3.825), 3.83);
        assert_eq!(round2(3.535), 3.54);
        assert_eq!(round2(4.417_333), 4.42);
        assert_eq!(round2(3.597), 3.6);
    }
}
