//! Reads the lake into the score inputs of one legal entity.
//!
//! What is read, and how it is bound to a function:
//!
//! - **Runs**: every `resilience.experiment` root span up to the as-of
//!   time, with its completion status and measured recovery. A run
//!   belongs to the function its `ict.entity.id` names, else to the
//!   function whose service globs match its target. A run that ran a
//!   step backing up or restoring data ([`RESTORE_FUNCTIONS`]) carries
//!   whether that step succeeded: read from the spans of its steps when
//!   it sent its trace, else from the graph of its definition.
//! - **Manual records**: verified, conclusive rows of
//!   `manual_experiments`. A record with no target speaks for the whole
//!   legal entity; its `framework_refs` are the requirement ids it cites,
//!   an older form read as the registry id it names.
//!   Its recovery time is the measured RTO, and the RTO and RPO it planned
//!   are its targets before those of its function.
//! - **Plan scenarios**: a run carries the scenarios of RTS 2024/1774 its
//!   regulatory block names (the JSON list `experiments.dora_scenarios`), a
//!   record those it was written with (`manual_experiments.scenarios`).
//! - **Loads**: a run that ran a load carries whether the load ran its
//!   whole plan (`load_results`) and whether the run judged an objective
//!   on latency, throughput or capacity (`nfr_verdicts`), what RTS
//!   2024/1774 Art. 9 reads.
//! - **Changes**: each later `service.version` of a service of a function
//!   that the sightings rollup saw deployed, and each change recorded in
//!   `service_changes`, for the rows read after a change ([`change`]). A
//!   run carries the version of its target it recorded.
//! - **Services**: every `service.name` that emitted spans, with the
//!   conformance level its telemetry reached inside the conformance
//!   window. A service glob of the register that matches nothing becomes a
//!   silent service: declared, never seen, and scored at the floor.
//! - **Incidents**: the reports and links of the incidents the legal
//!   entity imported, as they stood at the as-of time
//!   ([`super::incident::from_lake`]). The incident feed is connected
//!   while the last import of the entity is at most
//!   [`INCIDENT_FEED_DAYS`] old. An import with no incident says there was
//!   none.
//! - **SLOs**: the active SLOs of the entity, each with the days the
//!   daemon counted for its active versions ([`super::slo`]). An SLO
//!   belongs to the entity through the function it names, else the
//!   functions its service supports. The SLO feed is connected while an
//!   active SLO has a counted day in its window.
//! - **What a run cost an SLO**: each row of `run_slo_impacts` of a run
//!   that names an active SLO of the entity: the SLO with the name of its
//!   version in force, the band of its test advice when the run started
//!   and the share of its error budget the run burned
//!   ([`super::model::SloCost`]). A row of a draft, a retired SLO or an
//!   SLO the entity does not hold is left out.
//! - **Feeds**: a feed counts only through records of it stored in the
//!   lake. The lake has no ingest path for alert rules or forecasts, so
//!   those feeds are not connected, every row that needs one is unknown,
//!   and no gate fact that depends on one holds. Listing a feed in the
//!   register is a declaration: it is reported ([`FeedState`]) and never
//!   scored.
//! - **Register of information**: the register in force of the legal
//!   entity at the as-of time (`roi::reconcile::in_force`) connects the
//!   register feed, and dates its reconciliation with the peers Tumult
//!   sees.
//! - **Snapshots**: rows of `requirement_status_daily` stored by the
//!   daily job on the day they describe. Only these count toward the
//!   Operating streak: a day without a stored row, or stored as unknown,
//!   ends it, and nothing is reconstructed from the time of the
//!   evidence. A caller scoped to some environments gets no stored rows
//!   at all (they were computed over every environment), so nothing it
//!   sees is Operating.
//!
//! Without a registered function the loader stands in one unregistered
//! function per `ict.entity.id` seen in telemetry, so an unregistered
//! deployment is scored (at the bottom) rather than hidden.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::Value;
use tumult_core::compliance::{entity_id_is_valid, requirement_id, truncated, EntityProfile, Feed};
use tumult_core::slo::WINDOW_DAYS_MAX;
use tumult_core::types::{canonical_kind, ApprovedBy, RunPeople};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{
    scope, ChangeFilter, IctFunction, IctFunctionService, IctLegalEntity, IctRegister, Reader,
    RunVerdict, ServiceChange, SloDayKey, SloStatus, StoredSlo, VersionSighting,
};

use super::change::{self, Change, ChangeOrigin, Changes};
use super::incident;
use super::model::{
    day_of, parse_day, Evidence, Facts, Function, IncidentFeed, Inputs, LoadFacts, Outcome,
    PlannedTest, Service, SloCost, SloFeed, Snapshots, Source, Tier, Workload, DAY_NS,
};
use super::params::HouseParams;
use super::register::{FEED_NAMES, MAP_ENTITY, MAP_SERVICE};
use super::roi::reconcile;
use super::slo::{self, KeptSlo};
use crate::org::glob_match;

/// Source of a status row computed on its own day.
pub const SNAPSHOT_SOURCE: &str = "snapshot";
/// Source of a day the proof tool stored for a past date. Such a day was
/// not scored on its own day, so it counts for nothing unless the daemon
/// was started with the proof opt-in, and then every response says so.
pub const PROOF_SOURCE: &str = "proof";
/// Shown with every document while proof days are in use.
pub const PROOF_DAYS_NOTE: &str =
    "proof days are in use: days the proof tool stored for past dates (source 'proof') count \
     as stored days. This is a test setting; the Operating status and the history shown here \
     are not evidence of operation.";

/// Whether a stored day of `source` counts: one the daily job stored on
/// its own day always, one of the proof tool only with the opt-in.
#[must_use]
pub fn day_counts(source: &str, proof_days: bool) -> bool {
    source == SNAPSHOT_SOURCE || (proof_days && source == PROOF_SOURCE)
}

/// What a load did with the days of the proof tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProofDays {
    /// The opt-in is set: proof days count as stored days.
    pub enabled: bool,
    /// Proof days of the Operating window that were counted.
    pub counted: usize,
    /// Proof days of the window left out because the opt-in is not set.
    pub ignored: usize,
}
/// Days of stored snapshots that count as "two quarters" of posture
/// history for the level-5 gate.
pub const TWO_QUARTERS_DAYS: i64 = 182;
/// Most status rows one load reads. A deployment of 200 functions and
/// 150 requirements stores 30 000 rows a day, so the 183-day window is
/// 5.5 million rows there; the limit keeps one request from reading
/// more than about a sixth of that. Over the limit the oldest days are
/// left out, which shortens a streak and never lengthens one.
pub const STATUS_ROW_LIMIT: usize = 1_000_000;
/// Most bytes of a value from a file or a sender that one log event
/// carries.
pub const LOG_VALUE_MAX_LEN: usize = 128;
/// Discipline of an automated run that names none.
pub const DEFAULT_RUN_KIND: &str = "chaos";
/// The plugin functions whose step backs up or restores data, or
/// promotes a standby, as `(plugin, function)`: a row that asks for a
/// backup, restore or switchover test (Art. 12(2) and the like) takes a
/// run only when it ran one. The Postgres plugin is the one plugin that
/// ships any. The
/// `restore-clock` of tumult-timewarp puts a clock back, and the
/// `simulate-failover` of tumult-db-redis hangs the server: neither
/// touches data.
pub const RESTORE_FUNCTIONS: [(&str, &str); 3] = [
    ("tumult-db-postgres", "backup"),
    ("tumult-db-postgres", "restore"),
    ("tumult-db-postgres", "promote-replica"),
];
/// Name shown for the stand-in legal entity of a deployment that has
/// registered none.
pub const UNREGISTERED_NAME: &str = "(no legal entity registered)";
/// The version source of a run that saw more than one version of its
/// target.
const MIXED_VERSIONS: &str = "mixed";
/// Most recorded changes one load reads, the newest first. Over the limit
/// the oldest changes of the look-back are left out.
pub const CHANGE_ROW_LIMIT: u32 = 100_000;
/// The name of the register feed: the register of information.
const REGISTER_FEED: &str = "register";
/// Why the register feed is not connected.
pub const FEED_NO_REGISTER_IMPORT: &str =
    "no register of information of the legal entity was imported";

/// Why a feed is not connected: nothing of it is stored in the lake.
pub const FEED_NO_INGEST: &str =
    "the lake has no ingest path for this feed, so no record of it is stored";
/// The name of the incident feed in the register.
const INCIDENT_FEED: &str = "incident";
/// Days an import of incidents keeps the incident feed connected.
pub const INCIDENT_FEED_DAYS: u32 = 365;
/// Why the incident feed is not connected.
pub const FEED_NO_INCIDENT_IMPORT: &str =
    "no file of incidents of the legal entity was imported in the year before";
/// Why the SLO feed is not connected.
pub const FEED_NO_SLO_DAYS: &str =
    "no active SLO of the legal entity has a day counted in its window";

/// Why the inputs could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// A lake query failed.
    Store(String),
    /// The requested LEI is not registered.
    UnknownLei(String),
    /// The requested profile is not a profile.
    Profile(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => write!(f, "lake: {e}"),
            Self::UnknownLei(lei) => write!(f, "legal entity '{lei}' is not registered"),
            Self::Profile(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LoadError {}

fn store(e: impl fmt::Display) -> LoadError {
    LoadError::Store(e.to_string())
}

/// What to load.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// Environments the caller may see; empty means all.
    pub envs: &'a [String],
    /// The legal entity; `None` selects the first one registered, or for a
    /// caller limited to some environments the first one it has a function
    /// of.
    pub lei: Option<&'a str>,
    /// Score under this profile instead of the registered one.
    pub profile: Option<&'a str>,
    pub as_of_ns: i64,
    /// Workloads from the deployment manifests.
    pub workloads: &'a [Workload],
    /// Count the days of the proof tool ([`PROOF_SOURCE`]) as stored
    /// days. Off unless the daemon was started with the opt-in.
    pub proof_days: bool,
}

/// The inputs of one legal entity with the register rows behind them.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The legal entity scored (a stand-in when none is registered).
    pub entity: IctLegalEntity,
    /// Every registered legal entity, for the selector.
    pub entities: Vec<IctLegalEntity>,
    /// Active register rows of the entity, one per licensed activity.
    pub register: Vec<IctFunction>,
    /// Every feed the score knows, with what the lake holds of it.
    pub feeds: Vec<FeedState>,
    /// The request scored under another profile than the registered one.
    pub profile_overridden: bool,
    /// The caller is limited to some environments: only the functions
    /// its telemetry binds to are loaded, and no register data beyond
    /// the entity scored.
    pub scoped: bool,
    /// What became of the days the proof tool stored.
    pub proof: ProofDays,
    pub inputs: Inputs,
}

/// The stored days one load read.
#[derive(Default)]
struct StoredDays {
    values: Snapshots,
    /// The first counted day inside the two-quarter look-back.
    since: Option<i64>,
    proof: ProofDays,
}

/// One evidence feed as the score reads it. `declared` is what the
/// register says; `connected` is what the lake holds, and only that is
/// scored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedState {
    pub name: &'static str,
    pub declared: bool,
    pub connected: bool,
    /// Why the feed is not connected.
    pub reason: Option<&'static str>,
}

/// The state of every feed for `entity`, whatever the register declares.
/// The incident, SLO and register feeds are connected as `inputs` hold
/// them; no other feed has an ingest path, so none is connected.
#[must_use]
pub fn feed_states(entity: &IctLegalEntity, inputs: &Inputs) -> Vec<FeedState> {
    FEED_NAMES
        .iter()
        .map(|name| {
            let (connected, reason) = feed_state(name, inputs);
            FeedState {
                name,
                declared: entity.feeds.iter().any(|feed| feed == name),
                connected,
                reason,
            }
        })
        .collect()
}

/// Whether the feed `name` is connected, and why not when it is not.
fn feed_state(name: &str, inputs: &Inputs) -> (bool, Option<&'static str>) {
    let (connected, reason) = match name {
        INCIDENT_FEED => (
            matches!(inputs.incidents, IncidentFeed::Connected(_)),
            FEED_NO_INCIDENT_IMPORT,
        ),
        slo if slo == Feed::Slo.as_str() => (
            matches!(inputs.slos, SloFeed::Connected { .. }),
            FEED_NO_SLO_DAYS,
        ),
        REGISTER_FEED => (inputs.facts.register_connected, FEED_NO_REGISTER_IMPORT),
        _ => (false, FEED_NO_INGEST),
    };
    (connected, (!connected).then_some(reason))
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn int(row: &Value, key: &str) -> Option<i64> {
    row.get(key).and_then(Value::as_i64)
}

fn num(row: &Value, key: &str) -> Option<f64> {
    row.get(key).and_then(Value::as_f64)
}

fn stand_in_entity() -> IctLegalEntity {
    IctLegalEntity {
        name: UNREGISTERED_NAME.to_string(),
        profile: "full".to_string(),
        ..IctLegalEntity::default()
    }
}

fn select_entity(register: &IctRegister, lei: Option<&str>) -> Result<IctLegalEntity, LoadError> {
    let Some(lei) = lei else {
        return Ok(register
            .legal_entities
            .first()
            .cloned()
            .unwrap_or_else(stand_in_entity));
    };
    register
        .legal_entities
        .iter()
        .find(|e| e.lei == lei)
        .cloned()
        .ok_or_else(|| LoadError::UnknownLei(lei.to_string()))
}

fn profile_of(entity: &IctLegalEntity, profile: Option<&str>) -> Result<EntityProfile, LoadError> {
    EntityProfile::parse(profile.unwrap_or(&entity.profile), &entity.flags)
        .map_err(LoadError::Profile)
}

fn plan(row: &IctFunction) -> Vec<PlannedTest> {
    row.test_plan
        .iter()
        .map(|p| PlannedTest {
            kind: canonical_kind(&p.kind).to_string(),
            interval_days: p.interval_days,
        })
        .collect()
}

/// One function per function id, in register order, carrying the
/// register code of each licensed activity.
fn registered_functions(rows: &[IctFunction]) -> Vec<Function> {
    let mut functions: Vec<Function> = Vec::new();
    for row in rows {
        if let Some(known) = functions.iter_mut().find(|f| f.id == row.function_id) {
            known.register_codes.push(row.register_code.clone());
            continue;
        }
        functions.push(Function {
            name: row.name.clone(),
            rto_s: row.rto_s,
            rpo_s: row.rpo_s,
            last_assessed_ns: row
                .last_assessed
                .as_deref()
                .and_then(parse_day)
                .map(|day| day * DAY_NS),
            org_unit: row.org_unit.clone(),
            declared: row.declared.clone(),
            test_plan: plan(row),
            register_codes: vec![row.register_code.clone()],
            ..Function::new(&row.function_id, Tier::parse(&row.tier))
        });
    }
    functions
}

/// Stand-in functions for a deployment with no register: one per
/// `ict.entity.id` seen, at the tier its telemetry claims.
fn unregistered_functions(rows: &[&Value]) -> Vec<Function> {
    let mut tiers: BTreeMap<String, Tier> = BTreeMap::new();
    for row in rows {
        let Some(id) = text(row, "entity").filter(|id| entity_id_is_valid(id)) else {
            continue;
        };
        let tier = text(row, "tier").map_or(Tier::Other, |t| Tier::parse(&t));
        let held = tiers.entry(id).or_insert(tier);
        *held = (*held).min(tier);
    }
    tiers
        .into_iter()
        .map(|(id, tier)| Function {
            registered: false,
            ..Function::new(&id, tier)
        })
        .collect()
}

/// Binds telemetry identity to functions.
#[derive(Debug, Default)]
struct Mapper {
    /// `ict.entity.id` value → function.
    entity: Vec<(String, String)>,
    /// `service.name` glob → function.
    service: Vec<(String, String)>,
}

impl Mapper {
    fn new<'f>(ids: impl Iterator<Item = &'f str>, mappings: &[IctFunctionService]) -> Self {
        let ids: BTreeSet<&str> = ids.collect();
        let mut mapper = Self::default();
        for id in &ids {
            mapper.entity.push(((*id).to_string(), (*id).to_string()));
        }
        for row in mappings
            .iter()
            .filter(|m| ids.contains(m.function_id.as_str()))
        {
            let pair = (row.pattern.clone(), row.function_id.clone());
            match row.kind.as_str() {
                MAP_ENTITY => mapper.entity.push(pair),
                MAP_SERVICE => mapper.service.push(pair),
                other => tracing::warn!(
                    "resilience.function.id" = ?truncated(&row.function_id, LOG_VALUE_MAX_LEN),
                    "resilience.mapping.kind" = ?truncated(other, LOG_VALUE_MAX_LEN),
                    "unknown function mapping kind skipped"
                ),
            }
        }
        mapper
    }

    fn by_entity(&self, id: &str) -> BTreeSet<String> {
        self.entity
            .iter()
            .filter(|(value, _)| value == id)
            .map(|(_, function)| function.clone())
            .collect()
    }

    fn by_service(&self, name: &str) -> BTreeSet<String> {
        self.service
            .iter()
            .filter(|(glob, _)| glob_match(glob, name))
            .map(|(_, function)| function.clone())
            .collect()
    }

    /// Functions behind a piece of telemetry: the one its entity id
    /// names, else those whose globs match one of its names.
    fn functions_of(&self, entity: Option<&str>, names: &[Option<&str>]) -> Vec<String> {
        let named = entity.map(|id| self.by_entity(id)).unwrap_or_default();
        if !named.is_empty() {
            return named.into_iter().collect();
        }
        let mut matched = BTreeSet::new();
        for name in names.iter().flatten() {
            matched.extend(self.by_entity(name));
            matched.extend(self.by_service(name));
        }
        matched.into_iter().collect()
    }
}

/// Outcome of a completion status; `None` for a run that proves nothing
/// either way. A run takes the outcome of its verdict
/// ([`tumult_lake::run_verdict`]), a manual record that of its outcome. A
/// run with no completion record counts as failed.
fn outcome_of(status: Option<&str>) -> Option<Outcome> {
    let status = status.map(str::to_ascii_lowercase);
    match status.as_deref() {
        Some("passed") => Some(Outcome::Passed),
        Some("partial") => Some(Outcome::Partial),
        Some("inconclusive") => None,
        run => match run.and_then(tumult_lake::run_verdict) {
            Some(RunVerdict::Pass) => Some(Outcome::Passed),
            Some(RunVerdict::NoEvidence) => None,
            Some(RunVerdict::Fail) | None => Some(Outcome::Failed),
        },
    }
}

/// SQL predicate: the run `s` did not recover. The runner marks the
/// verdict on the RTO of such a run (`rto` of kind `rto`) not recovered,
/// and the lake keeps the mark in `nfr_verdicts.recovered`, the verdict
/// the DR view reads.
const UNRECOVERED_SQL: &str = "EXISTS (SELECT 1 FROM nfr_verdicts v \
     WHERE v.experiment_id = s.experiment_id AND v.kind = 'rto' \
     AND v.nfr_id = 'rto' AND v.recovered = false)";

/// SQL expression: whether the load of the run `s` ran its whole plan. It
/// did when it measured requests, was not aborted and was not cut short
/// (`load_results`). A row that does not say how its load ran proves no
/// plan. NULL when the run ran no load.
const LOAD_RAN_PLAN_SQL: &str = "(SELECT bool_or(COALESCE(lr.total_requests > 0 \
     AND NOT lr.aborted AND NOT lr.truncated, false)) \
     FROM load_results lr WHERE lr.experiment_id = s.experiment_id)";

/// SQL predicate: the run `s` judged an objective on latency, throughput
/// or capacity: met or breached, not inconclusive.
const LOAD_JUDGED_SQL: &str = "EXISTS (SELECT 1 FROM nfr_verdicts v \
     WHERE v.experiment_id = s.experiment_id \
     AND v.kind IN ('latency', 'throughput', 'capacity') \
     AND v.state IN ('met', 'breached'))";

/// The runs up to `as_of_ns`, with or without a trace: the rows of
/// `run_roots`, as the scorecard reads them.
fn runs_sql(as_of_ns: i64, envs: &[String]) -> Bound {
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list("s.target_environment", envs, &mut binds));
    let status = tumult_lake::run_outcome_sql("s", "l");
    let completions = tumult_lake::run_completion_join_sql("s", "l", None);
    let rto_measured = tumult_lake::measured_recovery_sql("e.rto_measured_s");
    let sql = format!(
        "SELECT COALESCE(s.experiment_id, s.span_id) AS id, s.experiment_name AS name, \
         s.ts_ns AS ts, s.target_system AS system, s.target_environment AS env, \
         s.span_attrs['resilience.target.name'] AS target_name, \
         s.span_attrs['resilience.target.component'] AS component, \
         COALESCE(s.span_attrs['ict.entity.id'], s.resource_attrs['ict.entity.id']) AS entity, \
         COALESCE(s.span_attrs['ict.entity.tier'], s.resource_attrs['ict.entity.tier']) AS tier, \
         COALESCE(e.test_kind, s.span_attrs['resilience.test.kind']) AS kind, \
         {status} AS status, \
         e.rto_target_s AS rto_target_s, e.rpo_target_s AS rpo_target_s, \
         COALESCE({rto_measured}, s.recovery_time_s) AS rto_measured_s, \
         e.rpo_measured_s AS rpo_measured_s, {UNRECOVERED_SQL} AS unrecovered, \
         from_json(e.dora_scenarios, '[\"VARCHAR\"]') AS scenarios, \
         {LOAD_RAN_PLAN_SQL} AS load_ran_plan, {LOAD_JUDGED_SQL} AS load_judged, \
         e.target_version AS version, e.version_source AS version_source, \
         COALESCE(e.requested_by, a.requested_by) AS requested_by, \
         e.approved_by AS approved_by, e.break_glass_by AS break_glass_by, \
         a.break_glass AS break_glass, a.approvers AS approvers, w.allowed AS allowed \
         FROM run_roots s {completions} \
         LEFT JOIN experiments e ON e.experiment_id = s.experiment_id \
         LEFT JOIN ({APPROVALS_SQL}) a ON a.experiment_id = s.experiment_id \
         LEFT JOIN ({ALLOWED_SQL}) w ON w.experiment_id = s.experiment_id \
         WHERE s.experiment_name IS NOT NULL \
         AND s.ts_ns <= {as_of_ns}{scope} \
         ORDER BY s.ts_ns, id"
    );
    Bound { sql, binds }
}

/// The approval of each run of the daemon that needed one, by the id of its
/// evidence: who asked, whether an admin broke the glass, and who approved
/// it, in the order they did. The evidence of a run before schema v36 holds
/// no names, and these tables do.
const APPROVALS_SQL: &str = "SELECT r.experiment_id AS experiment_id, \
     any_value(q.requested_by) AS requested_by, bool_or(q.break_glass) AS break_glass, \
     list(d.approver ORDER BY d.decided_at_ns) FILTER (WHERE d.decision = 'approved') AS approvers \
     FROM runs r \
     INNER JOIN approval_requests q ON q.run_id = r.id \
     LEFT JOIN approval_decisions d ON d.run_id = r.id \
     WHERE r.experiment_id IS NOT NULL GROUP BY r.experiment_id";

/// Who allowed the test of each run that needed no approval, where and when,
/// by the id of its evidence.
const ALLOWED_SQL: &str =
    "SELECT r.experiment_id AS experiment_id, any_value(u.detail) AS allowed \
     FROM runs r INNER JOIN run_audit u ON u.run_id = r.id AND u.event = 'allowed_test' \
     WHERE r.experiment_id IS NOT NULL GROUP BY r.experiment_id";

/// What each run cost each SLO it named, in the order the run kept them:
/// the run, the SLO, the share of the error budget the run burned and the
/// band of the test advice of the SLO when the run started.
const SLO_COSTS_SQL: &str = "SELECT experiment_id AS id, slo_id, budget_burned, \
     band_at_start FROM run_slo_impacts ORDER BY experiment_id, rowid";

/// The backup and restore steps of every run, one row a step: the id of
/// the run and whether the step failed. A run that sent its trace is
/// read from the spans of its steps, in the method and the rollbacks,
/// where a step is named `plugin::function`. A run stored as its journal
/// with its definition is read from the graph: the method actions the
/// definition names (`fault:plugin::function`), and the ones its
/// deviation was caused by, which failed. The graph has no rollbacks, and
/// it names the actions of a halted run that did not get to them; a
/// halted run is a failed run either way.
fn restore_steps_sql() -> Bound {
    let mut binds = Binds::new();
    let steps = RESTORE_FUNCTIONS.iter();
    let traced: Vec<String> = steps
        .clone()
        .map(|(plugin, function)| binds.text(&format!("{plugin}::{function}")))
        .collect();
    let defined: Vec<String> = steps
        .map(|(plugin, function)| binds.text(&format!("fault:{plugin}::{function}")))
        .collect();
    let root = tumult_lake::run_root_sql("r");
    let sql = format!(
        "SELECT r.experiment_id AS id, a.status_code = 'Error' AS failed \
         FROM spans a \
         INNER JOIN spans r ON r.trace_id = a.trace_id \
         WHERE {root} AND r.experiment_id IS NOT NULL \
         AND a.span_name = 'resilience.action' \
         AND a.span_attrs['resilience.target.component'] IN ({}) \
         UNION ALL \
         SELECT i.run_id AS id, c.run_id IS NOT NULL AS failed \
         FROM graph_edges i \
         LEFT JOIN graph_edges c \
         ON c.run_id = i.run_id AND c.rel = 'caused_by' AND c.dst = i.dst \
         WHERE i.rel = 'injects' AND i.dst IN ({})",
        traced.join(", "),
        defined.join(", "),
    );
    Bound { sql, binds }
}

fn manual_sql(as_of_ns: i64, envs: &[String]) -> Bound {
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list("m.target_environment", envs, &mut binds));
    let sql = format!(
        "SELECT m.id AS id, m.experiment_name AS name, m.exercise_type AS exercise_type, \
         m.executed_at_ns AS ts, m.outcome_status AS status, m.target_system AS system, \
         m.target_environment AS env, m.recovery_time_s AS rto_measured_s, \
         m.rto_target_s AS rto_target_s, m.rpo_target_s AS rpo_target_s, \
         m.rpo_measured_s AS rpo_measured_s, m.framework_refs AS refs, \
         m.scenarios AS scenarios \
         FROM manual_experiments m \
         WHERE m.status = 'verified' AND m.outcome_status <> 'inconclusive' \
         AND m.executed_at_ns <= {as_of_ns}{scope} \
         ORDER BY m.executed_at_ns, m.id"
    );
    Bound { sql, binds }
}

/// SQL predicate: the span carries the contract key. The key comes from
/// the org file, so it is bound in `binds`.
fn carries(key: &str, binds: &mut Binds) -> String {
    let promoted = match key {
        "resilience.target.system" => Some("target_system"),
        "resilience.target.technology" => Some("target_technology"),
        "resilience.target.environment" => Some("target_environment"),
        "service.version" => Some("service_version"),
        _ => None,
    };
    if let Some(column) = promoted {
        return format!("{column} IS NOT NULL");
    }
    let key = binds.text(key);
    format!(
        "(list_contains(map_keys(resource_attrs), {key}) OR list_contains(map_keys(span_attrs), {key}))"
    )
}

/// SQL expression: the attribute `key`, from the resource or the span.
/// The key is written into the statement, so it is a compile-time name
/// of letters, digits, dots and underscores and nothing else; a value
/// that comes from a file or a request is bound instead ([`Binds`]).
fn attr(key: &'static str) -> String {
    let plain = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_');
    assert!(plain, "attribute key is not a plain name");
    format!("COALESCE(resource_attrs['{key}'], span_attrs['{key}'])")
}

/// The version of the change recorded last before `change`, for its
/// service and environment, among `recorded`. `recorded` lists the change
/// that went live last first, as `Reader::service_changes` reads them.
fn recorded_before(recorded: &[ServiceChange], change: &ServiceChange) -> Option<String> {
    recorded
        .iter()
        .find(|o| {
            o.service == change.service
                && o.environment == change.environment
                && o.changed_at_ns < change.changed_at_ns
        })
        .map(|o| o.version.clone())
}

/// The first nanosecond of a window of `days` ending at `as_of_ns`.
/// A window too long to count in nanoseconds opens at the start of time.
fn window_start(as_of_ns: i64, days: u32) -> i64 {
    i64::from(days)
        .checked_mul(DAY_NS)
        .and_then(|span| as_of_ns.checked_sub(span))
        .unwrap_or(i64::MIN)
}

/// SQL predicate on `s`, a row of `spans`: the span is telemetry of a
/// service, not a span of a run. The runner sends the root of a run, a
/// `resilience.*` span for each step and other spans of its own, such as
/// `script.execute` for a script step. Only the root carries the run id,
/// so a span of the runner is known by its trace: one that holds a span of
/// the same service that carries a run id or a `resilience.*` name. A
/// system that continues the trace of a run, as one a probe calls, sends
/// its own telemetry. An empty trace id, as a row of a CSV import has,
/// ties a span to no run.
const SERVICE_TELEMETRY: &str = "s.experiment_id IS NULL \
     AND s.span_name NOT LIKE 'resilience.%' \
     AND NOT EXISTS (SELECT 1 FROM spans AS r \
     WHERE r.trace_id = s.trace_id AND r.trace_id <> '' \
     AND r.service_name = s.service_name \
     AND (r.experiment_id IS NOT NULL OR r.span_name LIKE 'resilience.%'))";

fn services_sql(as_of_ns: i64, envs: &[String], params: &HouseParams) -> Bound {
    let mut binds = Binds::new();
    let from_ns = window_start(as_of_ns, params.conformance.window_days);
    let scope = scope::and(scope::in_list("target_environment", envs, &mut binds));
    let levels: Vec<String> = params
        .conformance
        .levels()
        .iter()
        .enumerate()
        .map(|(i, keys)| {
            let all: Vec<String> = keys.iter().map(|key| carries(key, &mut binds)).collect();
            let all = if all.is_empty() {
                "TRUE".to_string()
            } else {
                all.join(" AND ")
            };
            format!(
                "COUNT(*) FILTER (WHERE ts_ns >= {from_ns} AND {all}) AS l{}",
                i + 1
            )
        })
        .collect();
    let sql = format!(
        "SELECT service_name AS name, MIN(ts_ns) AS first_seen, MAX(ts_ns) AS last_seen, \
         COUNT(*) FILTER (WHERE ts_ns >= {from_ns}) AS spans, {levels}, \
         arg_max(target_system, ts_ns) AS system, \
         arg_max(target_environment, ts_ns) AS env, \
         arg_max({component}, ts_ns) AS component, \
         arg_max({entity}, ts_ns) AS entity, \
         arg_max({tier}, ts_ns) AS tier \
         FROM spans AS s \
         WHERE service_name <> '' AND {SERVICE_TELEMETRY} \
         AND ts_ns <= {as_of_ns}{scope} \
         GROUP BY 1 ORDER BY 1",
        levels = levels.join(", "),
        component = attr("resilience.target.component"),
        entity = attr("ict.entity.id"),
        tier = attr("ict.entity.tier"),
    );
    Bound { sql, binds }
}

fn topology_sql(as_of_ns: i64, envs: &[String], params: &HouseParams) -> Bound {
    let from_ns = window_start(as_of_ns, params.conformance.window_days);
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list("c.target_environment", envs, &mut binds));
    let sql = format!(
        "SELECT COUNT(*) AS edges FROM ( \
         SELECT 1 AS edge FROM spans c \
         INNER JOIN spans p ON p.trace_id = c.trace_id AND p.span_id = c.parent_span_id \
         WHERE c.service_name <> p.service_name \
         AND c.ts_ns >= {from_ns} AND c.ts_ns <= {as_of_ns}{scope} \
         LIMIT 1)"
    );
    Bound { sql, binds }
}

fn schedules_sql(envs: &[String]) -> Bound {
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list(
        "COALESCE(NULLIF(env, ''), 'dev')",
        envs,
        &mut binds,
    ));
    let sql = format!(
        "SELECT target AS target FROM run_schedules \
         WHERE enabled AND target IS NOT NULL{scope} ORDER BY 1"
    );
    Bound { sql, binds }
}

/// Conformance level 0–4: the highest level whose keys, and those of
/// every level below it, were on every span of the window.
fn conformance_level(row: &Value, levels: usize) -> u8 {
    let spans = int(row, "spans").unwrap_or(0);
    if spans == 0 {
        return 0;
    }
    let mut level = 0;
    for i in 1..=levels {
        if int(row, &format!("l{i}")) != Some(spans) {
            break;
        }
        level += 1;
    }
    level
}

fn service_of(row: &Value, functions: Vec<String>, params: &HouseParams) -> Option<Service> {
    let name = text(row, "name")?;
    let level = conformance_level(row, params.conformance.levels().len());
    Some(Service {
        name,
        level,
        functions,
        observed: int(row, "spans").unwrap_or(0) > 0,
        first_seen_ns: int(row, "first_seen"),
        last_seen_ns: int(row, "last_seen"),
        env: text(row, "env"),
        system: text(row, "system"),
        component: text(row, "component"),
    })
}

fn run_of(row: &Value, functions: Vec<String>) -> Option<Evidence> {
    let id = text(row, "id")?;
    let outcome = outcome_of(text(row, "status").as_deref())?;
    let system = text(row, "system");
    let target = text(row, "target_name");
    let mut services: Vec<String> = system.iter().chain(target.iter()).cloned().collect();
    services.dedup();
    Some(Evidence {
        source: Source::Run,
        functions,
        services,
        system,
        component: text(row, "component"),
        env: text(row, "env"),
        experiment: text(row, "name").unwrap_or_else(|| id.clone()),
        kind: Some(text(row, "kind").map_or_else(
            || DEFAULT_RUN_KIND.to_string(),
            |kind| canonical_kind(&kind).to_string(),
        )),
        outcome,
        rto_target_s: num(row, "rto_target_s"),
        rto_measured_s: num(row, "rto_measured_s"),
        rpo_target_s: num(row, "rpo_target_s"),
        rpo_measured_s: num(row, "rpo_measured_s"),
        unrecovered: row
            .get("unrecovered")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        scenarios: scenarios(row),
        load: load_of(row),
        version: version_of(row),
        approval: approval_of(row),
        ..Evidence::run(&id, "", "", int(row, "ts")?)
    })
}

/// The version of its target a run recorded; `None` when it recorded
/// none, or saw more than one (`mixed`), so it answers no change by its
/// version.
fn version_of(row: &Value) -> Option<String> {
    if text(row, "version_source").as_deref() == Some(MIXED_VERSIONS) {
        return None;
    }
    text(row, "version")
}

/// What is known of the approver of a run ([`Evidence::approval`]): from the
/// names its evidence holds, else from its approval request, or why it
/// needed none.
fn approval_of(row: &Value) -> Option<Cow<'static, str>> {
    if row["break_glass"] == true || !row["break_glass_by"].is_null() {
        return ApprovedBy::Nobody.in_words().map(Cow::Borrowed);
    }
    if let Some(allowed) = text(row, "allowed") {
        return Some(Cow::Owned(RunPeople::started_as_allowed(&allowed)));
    }
    let named = text(row, "approved_by");
    let asked = named.is_some() || !row["break_glass"].is_null();
    let approver = named.or_else(|| tumult_lake::approvals::approver_that_counts(row));
    let requester = text(row, "requested_by");
    RunPeople::who_approved(requester.as_deref(), approver.as_deref())
        .in_words()
        .filter(|_| asked)
        .map(Cow::Borrowed)
}

/// What the load of a run shows of capacity and performance; `None` when
/// the run ran no load.
fn load_of(row: &Value) -> Option<LoadFacts> {
    let ran_plan = row.get("load_ran_plan").and_then(Value::as_bool)?;
    Some(LoadFacts {
        ran_plan,
        judged: row
            .get("load_judged")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// The plan scenarios a run or a record names, as stored: an id the set
/// does not have matches no scenario, so it counts for nothing.
fn scenarios(row: &Value) -> Vec<String> {
    row.get("scenarios")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The framework references of a record, each DORA one read as the
/// registry id it names ([`requirement_id`]), so a record stored with
/// `DORA Art. 24(6)` cites `dora.art24.6`. A reference to another
/// framework stays as written.
fn cited(row: &Value) -> Vec<String> {
    row.get("refs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|reference| requirement_id(reference).unwrap_or_else(|| reference.to_owned()))
        .collect()
}

fn manual_of(row: &Value, functions: Vec<String>, params: &HouseParams) -> Option<Evidence> {
    let id = text(row, "id")?;
    let outcome = outcome_of(text(row, "status").as_deref())?;
    let exercise = text(row, "exercise_type").unwrap_or_default();
    let system = text(row, "system");
    Some(Evidence {
        functions,
        services: system.iter().cloned().collect(),
        system,
        env: text(row, "env"),
        experiment: text(row, "name").unwrap_or_else(|| id.clone()),
        kind: params.manual_kind(&exercise).map(str::to_owned),
        cited: cited(row),
        outcome,
        rto_target_s: num(row, "rto_target_s"),
        rto_measured_s: num(row, "rto_measured_s"),
        rpo_target_s: num(row, "rpo_target_s"),
        rpo_measured_s: num(row, "rpo_measured_s"),
        scenarios: scenarios(row),
        ..Evidence::manual(&id, &[], &exercise, int(row, "ts")?)
    })
}

/// Reads one legal entity's inputs through a lake reader.
struct Loader<'a> {
    reader: &'a Reader,
    request: Request<'a>,
    params: &'a HouseParams,
    /// Binds telemetry to the functions of the entity being scored.
    own: Mapper,
    /// Binds telemetry to the functions of the other legal entities.
    foreign: Mapper,
}

impl Loader<'_> {
    fn query(&self, statement: &Bound) -> Result<Vec<Value>, LoadError> {
        self.reader
            .query_json_rows_bound(&statement.sql, statement.binds.params())
            .map_err(store)
    }

    /// Functions of the entity behind a row; `None` when the row belongs
    /// to another legal entity.
    fn bind(&self, entity: Option<&str>, names: &[Option<&str>]) -> Option<Vec<String>> {
        let functions = self.own.functions_of(entity, names);
        if functions.is_empty() && !self.foreign.functions_of(entity, names).is_empty() {
            return None;
        }
        Some(functions)
    }

    /// For each run that ran a backup or restore step, whether every such
    /// step succeeded, by run id. A row that does not say it succeeded is
    /// taken as failed.
    fn restore_steps(&self) -> Result<BTreeMap<String, bool>, LoadError> {
        let rows = self.query(&restore_steps_sql())?;
        let mut steps = BTreeMap::new();
        for row in &rows {
            let Some(id) = text(row, "id") else {
                continue;
            };
            let succeeded = row.get("failed").and_then(Value::as_bool) == Some(false);
            let all = steps.entry(id).or_insert(true);
            *all = *all && succeeded;
        }
        Ok(steps)
    }

    fn runs(&self, rows: &[Value], restores: &BTreeMap<String, bool>) -> Vec<Evidence> {
        let mut seen = BTreeSet::new();
        let mut runs = Vec::new();
        for row in rows {
            let names = [text(row, "system"), text(row, "target_name")];
            let names = [names[0].as_deref(), names[1].as_deref()];
            let Some(functions) = self.bind(text(row, "entity").as_deref(), &names) else {
                continue;
            };
            let Some(mut run) = run_of(row, functions) else {
                continue;
            };
            run.restore_step = restores.get(&run.id).copied();
            if seen.insert(run.id.clone()) {
                runs.push(run);
            }
        }
        runs
    }

    fn manual(&self) -> Result<Vec<Evidence>, LoadError> {
        let rows = self.query(&manual_sql(self.request.as_of_ns, self.request.envs))?;
        let mut records = Vec::new();
        for row in &rows {
            let target = text(row, "system");
            let functions = match target.as_deref() {
                None => Some(Vec::new()),
                Some(name) => self
                    .bind(Some(name), &[Some(name)])
                    .filter(|functions| !functions.is_empty()),
            };
            // A record that names a target no function of the entity
            // owns says nothing about the entity.
            let Some(functions) = functions else {
                continue;
            };
            records.extend(manual_of(row, functions, self.params));
        }
        Ok(records)
    }

    fn services(&self, rows: &[Value]) -> Vec<Service> {
        let mut services = Vec::new();
        for row in rows {
            let name = text(row, "name");
            let Some(functions) = self.bind(text(row, "entity").as_deref(), &[name.as_deref()])
            else {
                continue;
            };
            services.extend(service_of(row, functions, self.params));
        }
        if !self.request.envs.is_empty() {
            // A declared name with no telemetry is register data the
            // scoped caller has no view of.
            return services;
        }
        for (glob, function) in &self.own.service {
            if services.iter().any(|s| glob_match(glob, &s.name)) {
                continue;
            }
            match services.iter_mut().find(|s| s.name == *glob) {
                Some(silent) => silent.functions.push(function.clone()),
                None => services.push(Service::silent(glob, &[function.as_str()])),
            }
        }
        services
    }

    /// Whether the caller sees an environment: every one when it is not
    /// scoped, else only those it is scoped to.
    fn sees(&self, environment: Option<&str>) -> bool {
        let envs = self.request.envs;
        envs.is_empty() || environment.is_some_and(|e| envs.iter().any(|seen| seen == e))
    }

    /// The changes of the services of the entity: each later version the
    /// sightings rollup saw deployed, and each change recorded in
    /// `service_changes` inside the look-back of the rows read after a
    /// change. A recorded change binds to functions as telemetry does, and
    /// one with no version before it given takes the version of the change
    /// recorded before it for its service and environment, else the version
    /// the rollup saw before it.
    fn changes(&self, services: &[Service]) -> Result<Changes, LoadError> {
        let as_of_ns = self.request.as_of_ns;
        let mut changes = Changes {
            backfill_running: self.reader.version_backfill_running().map_err(store)?,
            ..Changes::default()
        };
        let mut sightings_of: BTreeMap<&str, Vec<VersionSighting>> = BTreeMap::new();
        for service in services.iter().filter(|s| !s.functions.is_empty()) {
            let sightings: Vec<VersionSighting> = self
                .reader
                .version_sightings(&service.name)
                .map_err(store)?
                .into_iter()
                .filter(|s| s.first_seen_ns <= as_of_ns && self.sees(s.environment.as_deref()))
                .collect();
            if sightings.is_empty() {
                continue;
            }
            changes.versioned.extend(service.functions.iter().cloned());
            let seen = change::observed(&service.name, &service.functions, &sightings, as_of_ns);
            changes.list.extend(seen);
            sightings_of.insert(&service.name, sightings);
        }
        let filter = ChangeFilter {
            service: None,
            envs: self.request.envs.to_vec(),
            from_ns: Some(window_start(as_of_ns, change::look_back_days())),
            to_ns: Some(as_of_ns),
        };
        let recorded = self
            .reader
            .service_changes(&filter, CHANGE_ROW_LIMIT)
            .map_err(store)?;
        let earlier: Vec<Option<String>> = recorded
            .iter()
            .map(|row| recorded_before(&recorded, row))
            .collect();
        for (row, earlier) in recorded.into_iter().zip(earlier) {
            let functions = self
                .bind(None, &[Some(row.service.as_str())])
                .unwrap_or_default();
            if functions.is_empty() {
                continue;
            }
            let observed_before = || {
                let sightings = sightings_of.get(row.service.as_str())?;
                let environment = row.environment.as_deref()?;
                change::previous_version(sightings, environment, &row.version, row.changed_at_ns)
            };
            let previous = row
                .previous_version
                .clone()
                .or(earlier)
                .or_else(observed_before);
            changes.list.push(Change {
                previous,
                id: row.id,
                service: row.service,
                environment: row.environment,
                version: row.version,
                at_ns: row.changed_at_ns,
                origin: ChangeOrigin::Declared,
                substantive: row.substantive,
                reference: row.reference,
                last_seen_ns: None,
                functions,
            });
        }
        Ok(changes)
    }

    /// The incidents of the legal entity `lei` as their reports stood at
    /// the as-of time. Not connected unless the entity imported a file of
    /// incidents in the [`INCIDENT_FEED_DAYS`] before.
    fn incidents(&self, lei: &str) -> Result<IncidentFeed, LoadError> {
        let as_of_ns = self.request.as_of_ns;
        let since = window_start(as_of_ns, INCIDENT_FEED_DAYS);
        let imports = self.reader.incident_imports(lei).map_err(store)?;
        let fresh = imports
            .iter()
            .any(|i| (since..=as_of_ns).contains(&i.import.imported_at_ns));
        if !fresh {
            return Ok(IncidentFeed::NotConnected);
        }
        let versions = self.reader.incident_versions(lei).map_err(store)?;
        let links = self.reader.incident_links(lei).map_err(store)?;
        Ok(IncidentFeed::Connected(incident::from_lake(
            &versions, &links, as_of_ns,
        )))
    }

    fn scheduled(&self, functions: &mut [Function]) -> Result<(), LoadError> {
        for row in self.query(&schedules_sql(self.request.envs))? {
            let Some(target) = text(&row, "target") else {
                continue;
            };
            let bound = self.own.functions_of(Some(&target), &[Some(&target)]);
            for function in functions.iter_mut().filter(|f| bound.contains(&f.id)) {
                function.scheduled = true;
            }
        }
        Ok(())
    }

    /// The SLOs of the entity in force at the as-of time, each with the
    /// days of its active versions back to the look-back of the history
    /// gate, and at least the longest window. An SLO in force that is not
    /// active, of an environment the caller does not see, or of another
    /// legal entity is left out.
    fn slos(&self) -> Result<Vec<KeptSlo>, LoadError> {
        let as_of_ns = self.request.as_of_ns;
        let today = day_of(as_of_ns);
        let from = today - i64::from(self.params.gates.l3_slo_history_days.max(WINDOW_DAYS_MAX));
        let mut kept = Vec::new();
        for current in self.reader.current_slos().map_err(store)? {
            let versions: Vec<StoredSlo> = self
                .reader
                .slo_versions(current.definition.id())
                .map_err(store)?
                .into_iter()
                .filter(|version| version.created_at_ns <= as_of_ns)
                .collect();
            let Some(in_force) = versions.last() else {
                continue;
            };
            let definition = &in_force.definition;
            if in_force.status != SloStatus::Active || !self.sees(definition.environment()) {
                continue;
            }
            let Some(bound) = self.bind(definition.function(), &[Some(definition.service())])
            else {
                continue;
            };
            let function = slo::served(definition.function(), &bound);
            let mut active = Vec::new();
            for version in versions
                .into_iter()
                .filter(|v| v.status == SloStatus::Active)
            {
                let days = self
                    .reader
                    .slo_days(&SloDayKey::of(&version), from, today)
                    .map_err(store)?;
                active.push((version, days));
            }
            kept.push(KeptSlo {
                versions: active,
                function,
            });
        }
        Ok(kept)
    }

    /// Note on each run of `runs` what it cost each SLO of `kept` it
    /// named, in the order the run kept them. An SLO not in `kept` is left
    /// out: a draft, a retired SLO, or one the entity or the caller does
    /// not hold.
    fn cite_slos(&self, runs: &mut [Evidence], kept: &[KeptSlo]) -> Result<(), LoadError> {
        let names = slo::names(kept);
        let mut costs: BTreeMap<String, Vec<SloCost>> = BTreeMap::new();
        for row in self.reader.query_json_rows(SLO_COSTS_SQL).map_err(store)? {
            let (Some(run), Some(slo_id)) = (text(&row, "id"), text(&row, "slo_id")) else {
                continue;
            };
            let Some(name) = names.get(slo_id.as_str()) else {
                continue;
            };
            costs.entry(run).or_default().push(SloCost {
                name: (*name).to_string(),
                slo_id,
                band_at_start: text(&row, "band_at_start"),
                budget_burned: num(&row, "budget_burned"),
            });
        }
        for run in runs {
            run.slos = costs.remove(&run.id).unwrap_or_default();
        }
        Ok(())
    }

    /// Facts the gates read, each from what the lake holds. Alert
    /// rules and forecasts have no ingest path, so their facts never
    /// hold. The facts of the register of information are set by
    /// [`Self::connect_register`].
    fn facts(&self, stored_since: Option<i64>) -> Result<Facts, LoadError> {
        let request = &self.request;
        let edges = self.query(&topology_sql(request.as_of_ns, request.envs, self.params))?;
        let today = day_of(request.as_of_ns);
        Ok(Facts {
            alert_rules_exported: false,
            forecasts_with_provenance: false,
            posture_delta_two_quarters: stored_since
                .is_some_and(|first| today - first >= TWO_QUARTERS_DAYS),
            register_connected: false,
            register_reconciled_ns: None,
            register_import: None,
            topology_observed: edges
                .first()
                .and_then(|row| int(row, "edges"))
                .is_some_and(|n| n > 0),
        })
    }

    /// `facts` with the register of information of the legal entity
    /// `lei`: the register in force at the as-of time
    /// ([`reconcile::in_force`]), the one the reconciliation reads,
    /// connects the register feed. Tumult reconciles that register with
    /// the peers it sees on each read, from the time it was last sent,
    /// whatever the reconciliation finds: a peer the register does not
    /// cover is a risk, not a fault of the feed.
    fn connect_register(&self, lei: &str, facts: &mut Facts) -> Result<(), LoadError> {
        let imports = self.reader.roi_imports(Some(lei)).map_err(store)?;
        let in_force = reconcile::in_force(imports, self.request.as_of_ns);
        facts.register_connected = in_force.is_some();
        facts.register_reconciled_ns = in_force.as_ref().map(|i| i.import.imported_at_ns);
        facts.register_import = in_force.map(|i| i.import.import_id);
        Ok(())
    }

    /// Stored snapshot values of the Operating window, and the first day
    /// a snapshot was stored inside the two-quarter look-back. A day of
    /// the proof tool is read only with the opt-in, and counted either
    /// way so the response can say what was done with it.
    fn snapshots(&self) -> Result<StoredDays, LoadError> {
        let today = day_of(self.request.as_of_ns);
        let back = i64::from(self.params.operating_days).max(TWO_QUARTERS_DAYS);
        let rows = self
            .reader
            .requirement_status_between(today - back - 1, today, STATUS_ROW_LIMIT)
            .map_err(store)?;
        let enabled = self.request.proof_days;
        let mut stored = StoredDays::default();
        let mut proof_days = BTreeSet::new();
        for row in rows {
            if row.as_of_day > today {
                continue;
            }
            if row.source == PROOF_SOURCE {
                proof_days.insert(row.as_of_day);
            }
            if !day_counts(&row.source, enabled) {
                continue;
            }
            let first = stored
                .since
                .map_or(row.as_of_day, |day| day.min(row.as_of_day));
            stored.since = Some(first);
            // A day stored under an old row id is a day of the row today.
            let id = requirement_id(&row.requirement_id).unwrap_or(row.requirement_id);
            stored
                .values
                .entry((row.function_id, id))
                .or_default()
                .insert(row.as_of_day, row.value);
        }
        stored.proof = ProofDays {
            enabled,
            counted: if enabled { proof_days.len() } else { 0 },
            ignored: if enabled { 0 } else { proof_days.len() },
        };
        Ok(stored)
    }
}

/// Read the inputs of one legal entity.
///
/// A caller limited to some environments that names a legal entity it
/// has no function of gets `UnknownLei`, the answer an unregistered LEI
/// gets, whatever profile it asks for: the register is not its to probe.
/// One that names no legal entity gets the first one it has a function
/// of, and the first one registered when it has none.
///
/// # Errors
/// `UnknownLei` and `Profile` for a request that names something that
/// does not exist, `Store` when a lake query fails.
pub fn load(
    reader: &Reader,
    request: Request<'_>,
    params: &HouseParams,
) -> Result<Loaded, LoadError> {
    if request.lei.is_none() && !request.envs.is_empty() {
        return load_first_in_scope(reader, request, params);
    }
    let loaded = load_entity(reader, request, params);
    let (false, Some(lei)) = (request.envs.is_empty(), request.lei) else {
        return loaded;
    };
    let hidden = || LoadError::UnknownLei(lei.to_string());
    let in_scope = |loaded: &Loaded| !loaded.inputs.functions.is_empty();
    match loaded {
        Ok(loaded) if in_scope(&loaded) => Ok(loaded),
        Ok(_) => Err(hidden()),
        Err(LoadError::Profile(refused)) => {
            // A refused profile is said only for an entity in scope,
            // which is judged under the registered profile.
            let registered = Request {
                profile: None,
                ..request
            };
            match load_entity(reader, registered, params) {
                Ok(loaded) if in_scope(&loaded) => Err(LoadError::Profile(refused)),
                Err(LoadError::Store(e)) => Err(LoadError::Store(e)),
                _ => Err(hidden()),
            }
        }
        Err(e) => Err(e),
    }
}

/// The first registered legal entity that a caller limited to some
/// environments has a function of, else the first one registered.
fn load_first_in_scope(
    reader: &Reader,
    request: Request<'_>,
    params: &HouseParams,
) -> Result<Loaded, LoadError> {
    let register = reader.ict_register().map_err(store)?;
    for entity in &register.legal_entities {
        let one = Request {
            lei: Some(&entity.lei),
            ..request
        };
        let loaded = load_entity(reader, one, params)?;
        if !loaded.inputs.functions.is_empty() {
            return Ok(loaded);
        }
    }
    load_entity(reader, request, params)
}

fn load_entity(
    reader: &Reader,
    request: Request<'_>,
    params: &HouseParams,
) -> Result<Loaded, LoadError> {
    let register = reader.ict_register().map_err(store)?;
    let entity = select_entity(&register, request.lei)?;
    let profile = profile_of(&entity, request.profile)?;
    let rows: Vec<IctFunction> = register
        .functions
        .iter()
        .filter(|f| f.active && f.lei == entity.lei)
        .cloned()
        .collect();
    let query = |statement: &Bound| {
        reader
            .query_json_rows_bound(&statement.sql, statement.binds.params())
            .map_err(store)
    };
    let run_rows = query(&runs_sql(request.as_of_ns, request.envs))?;
    let service_rows = query(&services_sql(request.as_of_ns, request.envs, params))?;
    let mut functions = registered_functions(&rows);
    if register.functions.is_empty() {
        let seen: Vec<&Value> = run_rows.iter().chain(service_rows.iter()).collect();
        functions = unregistered_functions(&seen);
    }
    let own_ids = functions.iter().map(|f| f.id.as_str());
    let foreign_ids = register
        .functions
        .iter()
        .filter(|f| f.active && f.lei != entity.lei)
        .map(|f| f.function_id.as_str());
    let loader = Loader {
        reader,
        request,
        params,
        own: Mapper::new(own_ids, &register.services),
        foreign: Mapper::new(foreign_ids, &register.services),
    };
    loader.scheduled(&mut functions)?;
    let stored = if request.envs.is_empty() {
        loader.snapshots()?
    } else {
        StoredDays {
            proof: ProofDays {
                enabled: request.proof_days,
                ..ProofDays::default()
            },
            ..StoredDays::default()
        }
    };
    let kept_slos = loader.slos()?;
    let mut evidence = loader.runs(&run_rows, &loader.restore_steps()?);
    loader.cite_slos(&mut evidence, &kept_slos)?;
    evidence.extend(loader.manual()?);
    let services = loader.services(&service_rows);
    let mut inputs = Inputs {
        functions,
        evidence,
        changes: loader.changes(&services)?,
        services,
        workloads: request.workloads.to_vec(),
        slos: slo::feed(&kept_slos, request.as_of_ns),
        incidents: loader.incidents(&entity.lei)?,
        facts: loader.facts(stored.since)?,
        snapshots: stored.values,
        ..Inputs::empty(request.as_of_ns, profile)
    };
    loader.connect_register(&entity.lei, &mut inputs.facts)?;
    let profile_overridden = request.profile.is_some()
        && profile_of(&entity, None).map_or(true, |own| own.label() != profile.label());
    let loaded = Loaded {
        feeds: feed_states(&entity, &inputs),
        entity,
        entities: register.legal_entities,
        register: rows,
        profile_overridden,
        scoped: false,
        proof: stored.proof,
        inputs,
    };
    if request.envs.is_empty() {
        return Ok(loaded);
    }
    Ok(scoped(loaded))
}

/// What a caller limited to some environments may have of `loaded`: the
/// functions its own telemetry and evidence bind to, and of the register
/// only the entity scored, without its sign-off and register codes.
fn scoped(mut loaded: Loaded) -> Loaded {
    let inputs = &mut loaded.inputs;
    let mut visible: BTreeSet<String> = BTreeSet::new();
    for evidence in &inputs.evidence {
        visible.extend(evidence.functions.iter().cloned());
    }
    for service in &inputs.services {
        visible.extend(service.functions.iter().cloned());
    }
    inputs.functions.retain(|f| visible.contains(&f.id));
    for function in &mut inputs.functions {
        function.register_codes.clear();
    }
    inputs.workloads.clear();
    loaded.entity.registry_signed_by = None;
    loaded.entity.registry_signed_at = None;
    loaded.entities = vec![loaded.entity.clone()];
    loaded.register.clear();
    loaded.scoped = true;
    loaded
}

#[cfg(test)]
mod tests {
    use tumult_lake::{ChangeSource, LogRow, ServiceChange, SpanRow, Store};

    use super::super::register;
    use super::*;

    const LEI: &str = "529900T8BM49AURSDO55";
    const NOW: i64 = 1_800_000_000 * 1_000_000_000;

    const ORG: &str = "\
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
    feeds: [incident, register]
functions:
  - id: cif-0001
    name: Payments
    tier: critical
    org_unit: platform
    rto_s: 3600
    last_assessed: 2026-10-01
    licensed_activities: [payment-services, e-money]
    test_plan:
      - kind: dr
        interval_days: 365
    services: [\"payments-*\", \"ledger\"]
  - id: cif-0002
    name: Reporting
    tier: important
    entity_ids: [cif-0902]
";

    fn store_with(org: &str) -> (tempfile::TempDir, Store) {
        let dir = tempfile::TempDir::new().unwrap();
        let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
        let declared = register::parse(org).unwrap();
        store
            .writer()
            .unwrap()
            .sync_ict_register(&declared.ict, NOW - DAY_NS)
            .unwrap();
        (dir, store)
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    /// An application span of `service` with the given resource attributes.
    fn app_span(service: &str, ts: i64, resource: &[(&str, &str)]) -> SpanRow {
        SpanRow {
            ts_ns: ts,
            trace_id: format!("t-{service}-{ts}"),
            span_id: format!("s-{service}-{ts}"),
            span_name: "GET /".into(),
            span_kind: "Server".into(),
            service_name: service.into(),
            resource_attrs: pairs(resource),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }

    /// The root span of a run and its completion record.
    fn run(id: &str, target: &str, kind: &str, status: &str, ts: i64) -> (SpanRow, LogRow) {
        let span = SpanRow {
            ts_ns: ts,
            trace_id: format!("t-{id}"),
            span_id: format!("s-{id}"),
            span_name: "resilience.experiment".into(),
            span_kind: "Internal".into(),
            service_name: "tumult".into(),
            experiment_id: Some(id.into()),
            experiment_name: Some(format!("{target}-{kind}")),
            target_system: Some(target.into()),
            target_environment: Some("prod".into()),
            span_attrs: pairs(&[("resilience.test.kind", kind)]),
            events: "[]".into(),
            ..SpanRow::default()
        };
        let log = LogRow {
            ts_ns: ts,
            severity_text: "INFO".into(),
            body: "experiment.completed".into(),
            service_name: "tumult".into(),
            log_attrs: pairs(&[("experiment_id", id), ("status", status)]),
            ..LogRow::default()
        };
        (span, log)
    }

    fn seed(store: &Store, spans: &[SpanRow], logs: &[LogRow]) {
        let writer = store.writer().unwrap();
        writer.insert_spans(spans).unwrap();
        writer.insert_logs(logs).unwrap();
    }

    fn request<'a>(envs: &'a [String]) -> Request<'a> {
        Request {
            envs,
            lei: None,
            profile: None,
            as_of_ns: NOW,
            workloads: &[],
            proof_days: false,
        }
    }

    fn loaded(store: &Store, request: Request<'_>) -> Loaded {
        let reader = store.read_only().unwrap();
        load(&reader, request, &HouseParams::default()).unwrap()
    }

    const SPINE: [(&str, &str); 4] = [
        ("ict.schema.version", "1"),
        ("ict.entity.id", "cif-0001"),
        ("ict.entity.tier", "critical"),
        ("ict.entity.owner", "payments"),
    ];

    fn spine_span(service: &str, ts: i64) -> SpanRow {
        SpanRow {
            target_system: Some("payments".into()),
            target_technology: Some("rust".into()),
            target_environment: Some("prod".into()),
            ..app_span(service, ts, &SPINE)
        }
    }

    /// (id, functions, kind, cited rows) of one loaded evidence row.
    type Seen<'a> = (&'a str, Vec<String>, Option<&'a str>, Vec<String>);

    #[test]
    fn the_register_becomes_functions_with_their_codes() {
        let (_dir, store) = store_with(ORG);
        let loaded = loaded(&store, request(&[]));
        assert_eq!(loaded.entity.lei, LEI);
        assert_eq!(loaded.inputs.entity.label(), "simplified");
        let ids: Vec<&str> = loaded
            .inputs
            .functions
            .iter()
            .map(|f| f.id.as_str())
            .collect();
        assert_eq!(ids, ["cif-0001", "cif-0002"]);
        let payments = &loaded.inputs.functions[0];
        assert_eq!(payments.tier, Tier::Critical);
        assert_eq!(payments.register_codes, ["F1", "F2"]);
        assert_eq!(payments.org_unit.as_deref(), Some("platform"));
        assert_eq!(payments.rto_s, Some(3600.0));
        assert_eq!(
            payments.last_assessed_ns,
            parse_day("2026-10-01").map(|d| d * DAY_NS)
        );
        assert_eq!(payments.test_plan.len(), 1);
        assert!(payments.registered);
        assert_eq!(loaded.register.len(), 3, "one row per licensed activity");
    }

    #[test]
    fn a_retired_function_is_not_scored() {
        let org = ORG.replace("tier: important\n", "tier: important\n    retired: true\n");
        let (_dir, store) = store_with(&org);
        let loaded = loaded(&store, request(&[]));
        let ids: Vec<&str> = loaded
            .inputs
            .functions
            .iter()
            .map(|f| f.id.as_str())
            .collect();
        assert_eq!(ids, ["cif-0001"]);
        assert!(loaded.register.iter().all(|f| f.function_id == "cif-0001"));
        assert_eq!(loaded.register.len(), 2);
    }

    #[test]
    fn a_declared_glob_that_matches_nothing_is_a_silent_service() {
        let (_dir, store) = store_with(ORG);
        seed(&store, &[spine_span("payments-api", NOW - DAY_NS)], &[]);
        let loaded = loaded(&store, request(&[]));
        let names: Vec<(&str, bool)> = loaded
            .inputs
            .services
            .iter()
            .map(|s| (s.name.as_str(), s.observed))
            .collect();
        assert_eq!(names, [("payments-api", true), ("ledger", false)]);
        assert_eq!(loaded.inputs.services[1].functions, ["cif-0001"]);
        assert_eq!(loaded.inputs.services[1].last_seen_ns, None);
    }

    /// The services the loader reads, with whether telemetry saw each.
    fn services_seen(store: &Store) -> Vec<(String, bool)> {
        loaded(store, request(&[]))
            .inputs
            .services
            .into_iter()
            .map(|s| (s.name, s.observed))
            .collect()
    }

    fn seen(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        list.iter().map(|(n, o)| ((*n).to_string(), *o)).collect()
    }

    /// The reporting readiness of the DORA view of the legal entity.
    fn readiness_of(store: &Store) -> Value {
        let params = HouseParams::default();
        let loaded = loaded(store, request(&[]));
        let matrix = super::super::coverage::Matrix::build(&loaded.inputs, &params);
        let by = super::super::report::DoraBy::Entity;
        super::super::report::dora(&loaded, &matrix, by)["readiness"].clone()
    }

    /// A span the runner sends in the trace of the run `id`, under the
    /// span `parent`. Only the root of a run carries its id.
    fn runner_span(id: &str, name: &str, parent: &str, ts: i64) -> SpanRow {
        SpanRow {
            ts_ns: ts,
            trace_id: format!("t-{id}"),
            span_id: format!("s-{id}-{name}"),
            parent_span_id: Some(parent.to_string()),
            span_name: name.into(),
            span_kind: "Internal".into(),
            service_name: "tumult".into(),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }

    /// A run of the DR lab in the environment `lab`, as the lake stores it:
    /// its root, a probe, and the `script.execute` span the script of the
    /// probe adds, with no run id and no environment.
    fn script_run(id: &str, ts: i64) -> (Vec<SpanRow>, LogRow) {
        let (root, log) = run(id, "dr-orders", "dr", "Completed", ts);
        let root = SpanRow {
            target_environment: Some("lab".into()),
            ..root
        };
        let probe = runner_span(id, "resilience.probe", &root.span_id, ts + 1);
        let script = SpanRow {
            span_attrs: pairs(&[
                (
                    "script.path",
                    "/opt/tumult/plugins/tumult-db-postgres/probes/markers-lost.sh",
                ),
                ("script.timeout_seconds", "30"),
            ]),
            ..runner_span(id, "script.execute", &probe.span_id, ts + 2)
        };
        (vec![root, probe, script], log)
    }

    #[test]
    fn a_script_step_of_a_run_is_no_service_and_leaves_readiness_as_it_was() {
        let (_dir, store) = store_with(ORG);
        seed(&store, &[spine_span("payments-api", NOW - 2 * DAY_NS)], &[]);
        let before = readiness_of(&store);
        assert_eq!(before["unmapped_services"], serde_json::json!([]));

        let (spans, log) = script_run("r-lab", NOW - DAY_NS);
        seed(&store, &spans, &[log]);

        let expected = seen(&[("payments-api", true), ("ledger", false)]);
        assert_eq!(services_seen(&store), expected);
        assert_eq!(readiness_of(&store), before);
    }

    /// The root of a run is stored when the run ends. Until then the steps
    /// the runner sent already mark the trace as the run's.
    #[test]
    fn a_runner_span_in_the_trace_of_a_run_still_running_is_no_service() {
        let (_dir, store) = store_with(ORG);
        let (spans, _) = script_run("r-open", NOW - DAY_NS);
        seed(&store, &[spine_span("payments-api", NOW - 2 * DAY_NS)], &[]);
        seed(&store, &spans[1..], &[]);
        let expected = seen(&[("payments-api", true), ("ledger", false)]);
        assert_eq!(services_seen(&store), expected);
    }

    /// A runner that names its run span otherwise still marks the trace:
    /// that span carries the run id.
    #[test]
    fn a_span_that_carries_a_run_id_marks_its_trace_whatever_its_name() {
        let (_dir, store) = store_with(ORG);
        let (spans, _) = script_run("r-other", NOW - DAY_NS);
        let root = SpanRow {
            span_name: "chaos.run".into(),
            ..spans[0].clone()
        };
        let script = spans[2].clone();
        seed(&store, &[spine_span("payments-api", NOW - 2 * DAY_NS)], &[]);
        seed(&store, &[root, script], &[]);
        let expected = seen(&[("payments-api", true), ("ledger", false)]);
        assert_eq!(services_seen(&store), expected);
    }

    /// Only the runner's own spans belong to a run. A system that
    /// continues the trace of a run, as one a probe calls, sends its own
    /// telemetry. A span with no trace id, as a row of a CSV import, is
    /// in the trace of no run.
    #[test]
    fn a_service_in_the_trace_of_a_run_or_in_no_trace_is_still_a_service() {
        let (_dir, store) = store_with(ORG);
        let (spans, log) = script_run("r-lab", NOW - DAY_NS);
        let called = SpanRow {
            trace_id: spans[0].trace_id.clone(),
            parent_span_id: Some(spans[2].span_id.clone()),
            ..app_span("payments-api", NOW - DAY_NS + 3, &[])
        };
        let imported_run = SpanRow {
            trace_id: String::new(),
            span_id: "s-csv-run".into(),
            service_name: "ledger".into(),
            ..spans[0].clone()
        };
        let imported = SpanRow {
            trace_id: String::new(),
            ..app_span("ledger", NOW - DAY_NS, &[])
        };
        seed(&store, &spans, &[log]);
        seed(&store, &[called, imported_run, imported], &[]);
        let expected = seen(&[("ledger", true), ("payments-api", true)]);
        assert_eq!(services_seen(&store), expected);
    }

    #[test]
    fn conformance_needs_every_key_on_every_span_of_the_window() {
        let (_dir, store) = store_with(ORG);
        let mut versioned = spine_span("payments-api", NOW - DAY_NS);
        versioned.service_version = Some("1.4.0".into());
        versioned
            .resource_attrs
            .push(("resilience.target.component".into(), "api".into()));
        let bare = app_span("payments-web", NOW - DAY_NS, &[]);
        let mut half = spine_span("payments-batch", NOW - DAY_NS);
        half.span_id = "s-half".into();
        let old = spine_span("payments-old", NOW - 200 * DAY_NS);
        seed(
            &store,
            &[
                versioned,
                bare,
                spine_span("payments-batch", NOW - 2 * DAY_NS),
                SpanRow {
                    target_technology: None,
                    ..half
                },
                old,
            ],
            &[],
        );
        let loaded = loaded(&store, request(&[]));
        let level = |name: &str| {
            let service = loaded
                .inputs
                .services
                .iter()
                .find(|s| s.name == name)
                .unwrap();
            (service.level, service.observed)
        };
        assert_eq!(level("payments-api"), (2, true));
        assert_eq!(level("payments-web"), (0, true));
        assert_eq!(level("payments-batch"), (0, true), "one span lacks a key");
        assert_eq!(level("payments-old"), (0, false), "outside the window");
        let api = &loaded.inputs.services[0];
        assert_eq!(
            (
                api.system.as_deref(),
                api.component.as_deref(),
                api.env.as_deref()
            ),
            (Some("payments"), Some("api"), Some("prod"))
        );
    }

    #[test]
    fn the_status_of_a_run_is_read_in_either_spelling_and_from_its_root_span() {
        let (_dir, store) = store_with(ORG);
        let (before, before_log) = run("r1", "payments-db", "dr", "Completed", NOW - 3 * DAY_NS);
        let (mut since, _) = run("r2", "payments-db", "dr", "", NOW - 2 * DAY_NS);
        since.outcome_status = Some("completed".into());
        let (mut halted, _) = run("r3", "payments-db", "dr", "", NOW - DAY_NS);
        halted.outcome_status = Some("halted".into());
        seed(&store, &[before, since, halted], &[before_log]);

        let loaded = loaded(&store, request(&[]));

        let seen: Vec<(&str, Outcome)> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| (e.id.as_str(), e.outcome))
            .collect();
        assert_eq!(
            seen,
            [
                ("r1", Outcome::Passed),
                ("r2", Outcome::Passed),
                ("r3", Outcome::Failed),
            ]
        );
    }

    #[test]
    fn a_run_that_sent_no_trace_is_evidence_like_a_run_that_did() {
        use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal};
        let (_dir, store) = store_with(ORG);
        let (traced, traced_log) = run("r1", "payments-db", "dr", "Completed", NOW - 2 * DAY_NS);
        seed(&store, &[traced], &[traced_log]);
        // A plain `tumult run` against the same system: the lake holds its
        // journal and no span.
        let journal = Journal {
            started_at_ns: NOW - DAY_NS,
            ended_at_ns: NOW - DAY_NS + 300_000_000_000,
            ..tumult_lake::duckdb_store::sample_journal("r2", ExperimentStatus::Deviated)
        };
        let definition = Experiment {
            title: journal.experiment_title.clone(),
            target: Some(ExperimentTarget {
                system: "payments-db".into(),
                technology: None,
                environment: Some("prod".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        };
        assert!(store
            .writer()
            .unwrap()
            .ingest_journal(&journal, Some(&definition))
            .unwrap());

        let loaded = loaded(&store, request(&[]));

        let seen: Vec<(&str, Outcome, Vec<String>)> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| (e.id.as_str(), e.outcome, e.functions.clone()))
            .collect();
        let payments = vec!["cif-0001".to_string()];
        assert_eq!(
            seen,
            [
                ("r1", Outcome::Passed, payments.clone()),
                ("r2", Outcome::Failed, payments),
            ]
        );
    }

    #[test]
    fn a_run_with_two_completion_logs_is_one_piece_of_evidence() {
        let (_dir, store) = store_with(ORG);
        let (span, first) = run("r1", "payments-db", "dr", "Deviated", NOW - DAY_NS);
        let again = LogRow {
            ts_ns: first.ts_ns + 1,
            log_attrs: pairs(&[("experiment_id", "r1"), ("status", "Completed")]),
            ..first.clone()
        };
        // The later log is stored first.
        seed(&store, &[span], &[again, first]);

        let loaded = loaded(&store, request(&[]));

        let seen: Vec<(&str, Outcome)> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| (e.id.as_str(), e.outcome))
            .collect();
        assert_eq!(
            seen,
            [("r1", Outcome::Passed)],
            "the later log says how it ended"
        );
    }

    #[test]
    fn runs_bind_by_entity_id_then_by_target_glob() {
        let (_dir, store) = store_with(ORG);
        let (by_glob, glob_log) = run("r1", "payments-db", "dr", "completed", NOW - 3 * DAY_NS);
        let (mut by_id, id_log) = run("r2", "warehouse", "load", "failed", NOW - 2 * DAY_NS);
        by_id
            .span_attrs
            .push(("ict.entity.id".into(), "cif-0902".into()));
        let (nobody, nobody_log) = run("r3", "elsewhere", "chaos", "completed", NOW - DAY_NS);
        let (dropped, dropped_log) = run("r4", "ledger", "chaos", "aborted", NOW - DAY_NS);
        let (missing, _) = run("r5", "ledger", "chaos", "completed", NOW - DAY_NS);
        seed(
            &store,
            &[by_glob, by_id, nobody, dropped, missing],
            &[glob_log, id_log, nobody_log, dropped_log],
        );
        let loaded = loaded(&store, request(&[]));
        let seen: Vec<(&str, Vec<String>, Outcome, Option<&str>)> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| {
                (
                    e.id.as_str(),
                    e.functions.clone(),
                    e.outcome,
                    e.kind.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "r1",
                    vec!["cif-0001".to_string()],
                    Outcome::Passed,
                    Some("dr")
                ),
                (
                    "r2",
                    vec!["cif-0002".to_string()],
                    Outcome::Failed,
                    Some("performance")
                ),
                ("r3", Vec::new(), Outcome::Passed, Some("chaos")),
                (
                    "r5",
                    vec!["cif-0001".to_string()],
                    Outcome::Failed,
                    Some("chaos")
                ),
            ],
            "an aborted run is no evidence; a run with no completion record failed"
        );
        assert_eq!(loaded.inputs.evidence[0].services, ["payments-db"]);
        assert_eq!(loaded.inputs.evidence[0].env.as_deref(), Some("prod"));
    }

    #[test]
    fn scoped_callers_see_only_their_environments() {
        let (_dir, store) = store_with(ORG);
        let (prod, prod_log) = run("r1", "payments-db", "dr", "completed", NOW - DAY_NS);
        let (mut staging, staging_log) = run("r2", "payments-db", "dr", "completed", NOW - DAY_NS);
        staging.target_environment = Some("staging".into());
        seed(&store, &[prod, staging], &[prod_log, staging_log]);
        let envs = vec!["staging".to_string()];
        let loaded = loaded(&store, request(&envs));
        let ids: Vec<&str> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["r2"]);
    }

    #[test]
    fn a_declared_feed_with_no_ingested_record_stays_not_connected() {
        let org = ORG.replace(
            "feeds: [incident, register]",
            "feeds: [incident, slo, register, alert_rules, forecast]",
        );
        let (_dir, store) = store_with(&org);
        let loaded = loaded(&store, request(&[]));
        assert_eq!(loaded.inputs.incidents, IncidentFeed::NotConnected);
        assert_eq!(loaded.inputs.slos, SloFeed::NotConnected);
        let facts = &loaded.inputs.facts;
        assert!(!facts.register_connected);
        assert_eq!(facts.register_reconciled_ns, None);
        assert!(!facts.alert_rules_exported && !facts.forecasts_with_provenance);
        assert!(!facts.topology_observed && !facts.posture_delta_two_quarters);
        let declared: Vec<(&str, bool, bool)> = loaded
            .feeds
            .iter()
            .map(|feed| (feed.name, feed.declared, feed.connected))
            .collect();
        assert_eq!(
            declared,
            [
                ("incident", true, false),
                ("slo", true, false),
                ("register", true, false),
                ("alert_rules", true, false),
                ("forecast", true, false),
            ]
        );
        for feed in &loaded.feeds {
            let reason = match feed.name {
                "incident" => FEED_NO_INCIDENT_IMPORT,
                "slo" => FEED_NO_SLO_DAYS,
                "register" => FEED_NO_REGISTER_IMPORT,
                _ => FEED_NO_INGEST,
            };
            assert_eq!(feed.reason, Some(reason), "{}", feed.name);
        }
    }

    /// Keep an import of the register of information of `LEI` in the lake,
    /// made at `at`.
    fn import_register(store: &Store, id: &str, at: i64) {
        let import = tumult_lake::RoiImport {
            import_id: id.into(),
            file_name: format!("{id}.zip"),
            file_sha256: format!("sha-{id}"),
            imported_by: "olga".into(),
            imported_at_ns: at,
        };
        let package = tumult_lake::RoiPackage {
            lei: "529900T8BM49AURSDO55".into(),
            ..tumult_lake::RoiPackage::default()
        };
        store
            .writer()
            .unwrap()
            .record_roi_import(&import, &package)
            .unwrap();
    }

    /// Tumult reconciles the register in force with what it sees on each
    /// read, from the time the register was imported. So an import
    /// connects the register feed and dates the reconciliation, and the
    /// row of Art. 28(3) is observed. An import after the as-of time is
    /// not read.
    #[test]
    fn an_imported_register_of_information_connects_the_register_feed_from_its_import() {
        let (_dir, store) = store_with(ORG);
        import_register(&store, "older", NOW - 40 * DAY_NS);
        import_register(&store, "newer", NOW - 10 * DAY_NS);
        import_register(&store, "later", NOW + DAY_NS);

        let now = loaded(&store, request(&[]));

        let facts = &now.inputs.facts;
        assert!(facts.register_connected);
        assert_eq!(facts.register_reconciled_ns, Some(NOW - 10 * DAY_NS));
        assert_eq!(facts.register_import.as_deref(), Some("newer"));
        let feed = now.feeds.iter().find(|f| f.name == "register").unwrap();
        assert!(feed.connected && feed.declared, "{feed:?}");
        assert_eq!(feed.reason, None);
        let row = tumult_core::compliance::requirement("dora.art28.3").unwrap();
        let params = HouseParams::default();
        let ctx = super::super::coverage::Ctx::new(&now.inputs, &params);
        let cell = ctx.evaluate(row, &now.inputs.functions[0], NOW);
        assert_eq!(cell.state, super::super::coverage::CellState::Scored);
        assert!((cell.v - 1.0).abs() < f64::EPSILON, "{cell:?}");

        let before = Request {
            as_of_ns: NOW - 50 * DAY_NS,
            ..request(&[])
        };
        let then = loaded(&store, before);
        assert!(!then.inputs.facts.register_connected);
        assert_eq!(then.inputs.facts.register_reconciled_ns, None);
        assert_eq!(then.inputs.facts.register_import, None);
        let feed = then.feeds.iter().find(|f| f.name == "register").unwrap();
        assert!(!feed.connected);
        assert_eq!(feed.reason, Some(FEED_NO_REGISTER_IMPORT));
    }

    /// A window no validated file can ask for still gives a statement
    /// and not an overflow: the window opens at the start of time.
    #[test]
    fn a_window_longer_than_time_opens_at_the_start_of_time() {
        let mut params = HouseParams::default();
        params.conformance.window_days = u32::MAX;
        let sql = services_sql(NOW, &[], &params).sql;
        assert!(sql.contains(&format!("ts_ns >= {}", i64::MIN)), "{sql}");
        let sql = topology_sql(NOW, &[], &params).sql;
        assert!(sql.contains(&format!("c.ts_ns >= {}", i64::MIN)), "{sql}");
        params.conformance.window_days = 90;
        let sql = services_sql(NOW, &[], &params).sql;
        assert!(
            sql.contains(&format!("ts_ns >= {}", NOW - 90 * DAY_NS)),
            "{sql}"
        );
    }

    /// A conformance key comes from the org file. It is bound to the
    /// statement, never written into it, and is matched as it stands.
    #[test]
    fn a_conformance_key_from_the_org_file_is_bound_not_written() {
        const KEY: &str = "it's.a') OR TRUE --";
        let mut params = HouseParams::default();
        params.conformance.level1 = vec![KEY.to_string(), "service.version".to_string()];
        let sql = services_sql(NOW, &[], &params);
        assert!(!sql.sql.contains("it's"), "{}", sql.sql);
        assert!(!sql.sql.contains("it''s"), "{}", sql.sql);
        let bound = sql.binds.params();
        assert_eq!(bound.iter().filter(|b| *b == KEY).count(), 1, "{sql:?}");
        assert_eq!(bound[0], KEY, "{sql:?}");
        assert_eq!(
            sql.sql.matches("$1").count(),
            2,
            "the key is read from the resource and from the span"
        );

        let (_dir, store) = store_with(ORG);
        let mut with = app_span("payments-api", NOW - DAY_NS, &[(KEY, "1")]);
        with.service_version = Some("1.0".into());
        let mut without = app_span("ledger", NOW - DAY_NS, &[]);
        without.service_version = Some("1.0".into());
        seed(&store, &[with, without], &[]);
        let reader = store.read_only().unwrap();
        let loaded = load(&reader, request(&[]), &params).unwrap();
        let level = |name: &str| {
            let service = loaded.inputs.services.iter().find(|s| s.name == name);
            service.unwrap_or_else(|| panic!("{name} is loaded")).level
        };
        assert_eq!(level("payments-api"), 1);
        assert_eq!(level("ledger"), 0);
    }

    /// A caller limited to some environments learns nothing of a legal
    /// entity it has no telemetry of: naming its LEI gives the answer an
    /// unregistered one gives, whatever else the request asks for.
    #[test]
    fn a_scoped_request_for_an_entity_out_of_scope_is_an_unknown_lei() {
        let (_dir, store) = store_with(TWO_FIRMS);
        let mut staging = spine_span("payments-api", NOW - DAY_NS);
        staging.target_environment = Some("staging".into());
        seed(&store, &[staging], &[]);
        let reader = store.read_only().unwrap();
        let params = HouseParams::default();
        let envs = vec!["staging".to_string()];
        const OTHER: &str = "506700GE1G29325QX363";
        const NOWHERE: &str = "5493001KJTIIGC8Y1R12";
        let ask = |lei: &'static str, profile: Option<&'static str>| {
            let request = Request {
                lei: Some(lei),
                profile,
                ..request(&envs)
            };
            load(&reader, request, &params).map(|loaded| loaded.entity.lei)
        };
        for profile in [None, Some("full"), Some("no-such-profile")] {
            let unknown = ask(NOWHERE, profile).unwrap_err();
            assert_eq!(unknown, LoadError::UnknownLei(NOWHERE.into()));
            let hidden = ask(OTHER, profile).unwrap_err();
            assert_eq!(hidden, LoadError::UnknownLei(OTHER.into()), "{profile:?}");
            assert_eq!(
                hidden.to_string().replace(OTHER, "x"),
                unknown.to_string().replace(NOWHERE, "x")
            );
        }
        // Its own entity answers, and a bad profile is still said there.
        assert_eq!(ask(LEI, None), Ok(LEI.to_string()));
        assert!(matches!(ask(LEI, Some("lite")), Err(LoadError::Profile(_))));
        // An unscoped caller may ask for any registered entity.
        let open = Request {
            lei: Some(OTHER),
            ..request(&[])
        };
        assert_eq!(load(&reader, open, &params).unwrap().entity.lei, OTHER);
    }

    #[test]
    fn a_cross_service_call_is_an_observed_topology() {
        let (_dir, store) = store_with(ORG);
        let parent = app_span("payments-api", NOW - DAY_NS, &[]);
        let mut child = app_span("ledger", NOW - DAY_NS, &[]);
        child.trace_id.clone_from(&parent.trace_id);
        child.parent_span_id = Some(parent.span_id.clone());
        seed(&store, &[parent, child], &[]);
        assert!(loaded(&store, request(&[])).inputs.facts.topology_observed);
    }

    #[test]
    fn only_snapshot_rows_are_read_back() {
        let (_dir, store) = store_with(ORG);
        let today = day_of(NOW);
        let row = |day: i64, source: &str, value: f64| tumult_lake::RequirementStatusRow {
            as_of_day: day,
            function_id: "cif-0001".into(),
            requirement_id: "dora.art12.2".into(),
            status: "existing".into(),
            value: Some(value),
            source: source.into(),
            inputs: tumult_lake::ScoreInputs::default(),
        };
        store
            .writer()
            .unwrap()
            .upsert_requirement_status(
                &[
                    row(today - 1, SNAPSHOT_SOURCE, 0.9),
                    row(today - 2, "imported", 0.1),
                    row(today - TWO_QUARTERS_DAYS, SNAPSHOT_SOURCE, 0.8),
                ],
                NOW,
            )
            .unwrap();
        let loaded = loaded(&store, request(&[]));
        let key = ("cif-0001".to_string(), "dora.art12.2".to_string());
        let days: Vec<i64> = loaded.inputs.snapshots[&key].keys().copied().collect();
        assert_eq!(days, [today - TWO_QUARTERS_DAYS, today - 1]);
        assert!(loaded.inputs.facts.posture_delta_two_quarters);

        // Stored rows cover every environment: a scoped caller gets none.
        let scope = ["prod".to_string()];
        let scoped = super::load(
            &store.read_only().unwrap(),
            request(&scope),
            &HouseParams::default(),
        )
        .unwrap();
        assert!(scoped.inputs.snapshots.is_empty());
        assert!(!scoped.inputs.facts.posture_delta_two_quarters);
    }

    /// A day stored under an old row id is a day of the row it named.
    /// The stored text is not rewritten.
    #[test]
    fn a_day_stored_under_an_old_row_id_is_read_as_the_row_of_today() {
        let (_dir, store) = store_with(ORG);
        let today = day_of(NOW);
        let row = |day: i64, id: &str| tumult_lake::RequirementStatusRow {
            as_of_day: day,
            function_id: "cif-0001".into(),
            requirement_id: id.into(),
            status: "existing".into(),
            value: Some(0.9),
            source: SNAPSHOT_SOURCE.into(),
            inputs: tumult_lake::ScoreInputs::default(),
        };
        let rows = [
            row(today - 2, "dora.art11.6a"),
            row(today - 1, "dora.art11.6.a"),
        ];
        let writer = store.writer().unwrap();
        writer.upsert_requirement_status(&rows, NOW).unwrap();
        drop(writer);
        let loaded = loaded(&store, request(&[]));
        let key = ("cif-0001".to_string(), "dora.art11.6.a".to_string());
        let days: Vec<i64> = loaded.inputs.snapshots[&key].keys().copied().collect();
        assert_eq!(days, [today - 2, today - 1]);
        let old = ("cif-0001".to_string(), "dora.art11.6a".to_string());
        assert!(!loaded.inputs.snapshots.contains_key(&old));
        let stored = store
            .read_only()
            .unwrap()
            .requirement_status_between(today - 2, today - 2, 10)
            .unwrap();
        assert_eq!(stored[0].requirement_id, "dora.art11.6a");
    }

    /// A day the proof tool stored for a past date was not scored on
    /// that date. It is no stored day, for the Operating window or the
    /// two-quarter fact, unless the opt-in is set; either way the load
    /// says what it did with it.
    #[test]
    fn proof_days_never_count_without_the_opt_in() {
        let (_dir, store) = store_with(ORG);
        let today = day_of(NOW);
        let row = |day: i64, source: &str| tumult_lake::RequirementStatusRow {
            as_of_day: day,
            function_id: "cif-0001".into(),
            requirement_id: "dora.art12.2".into(),
            status: "existing".into(),
            value: Some(0.9),
            source: source.into(),
            inputs: tumult_lake::ScoreInputs::default(),
        };
        let rows = [
            row(today - 1, PROOF_SOURCE),
            row(today - 2, SNAPSHOT_SOURCE),
            row(today - TWO_QUARTERS_DAYS, PROOF_SOURCE),
        ];
        let writer = store.writer().unwrap();
        writer.upsert_requirement_status(&rows, NOW).unwrap();
        drop(writer);
        let key = ("cif-0001".to_string(), "dora.art12.2".to_string());
        let days = |loaded: &Loaded| -> Vec<i64> {
            loaded.inputs.snapshots[&key].keys().copied().collect()
        };

        let plain = loaded(&store, request(&[]));
        assert_eq!(days(&plain), [today - 2]);
        assert!(!plain.inputs.facts.posture_delta_two_quarters);
        let ignored = ProofDays {
            enabled: false,
            counted: 0,
            ignored: 2,
        };
        assert_eq!(plain.proof, ignored);

        let opted = Request {
            proof_days: true,
            ..request(&[])
        };
        let opted = loaded(&store, opted);
        assert_eq!(
            days(&opted),
            [today - TWO_QUARTERS_DAYS, today - 2, today - 1]
        );
        assert!(opted.inputs.facts.posture_delta_two_quarters);
        let counted = ProofDays {
            enabled: true,
            counted: 2,
            ignored: 0,
        };
        assert_eq!(opted.proof, counted);

        // No other source is let in by the opt-in.
        assert!(!day_counts("imported", true));
        assert!(!day_counts("", true));
        assert!(day_counts(SNAPSHOT_SOURCE, false));
    }

    #[test]
    fn an_unregistered_deployment_gets_stand_in_functions() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
        seed(&store, &[spine_span("checkout", NOW - DAY_NS)], &[]);
        let loaded = loaded(&store, request(&[]));
        assert_eq!(loaded.entity.name, UNREGISTERED_NAME);
        assert_eq!(loaded.inputs.entity.label(), "full");
        let function = &loaded.inputs.functions[0];
        assert_eq!(
            (function.id.as_str(), function.tier, function.registered),
            ("cif-0001", Tier::Critical, false)
        );
        assert_eq!(loaded.inputs.services[0].functions, ["cif-0001"]);
    }

    /// The workloads of the deployment manifests reach the inputs as the
    /// request gives them.
    #[test]
    fn the_workloads_of_the_request_reach_the_inputs() {
        let (_dir, store) = store_with(ORG);
        let workloads = [Workload {
            id: "wl:prod/deployment/payments".into(),
            service: Some("payments-api".into()),
        }];
        let request = Request {
            workloads: &workloads,
            ..request(&[])
        };
        assert_eq!(loaded(&store, request).inputs.workloads, workloads);
    }

    /// An id that is not in the canonical form is a sender's mistake or
    /// an attack, never a function: it would otherwise be shown as a row
    /// label on the page.
    /// `attr` writes its key into SQL, so it takes only a plain
    /// compile-time name and refuses anything else outright.
    #[test]
    #[should_panic(expected = "attribute key is not a plain name")]
    fn attr_refuses_a_key_that_is_not_a_plain_name() {
        let _ = attr("ict.entity.id'] OR TRUE --");
    }

    #[test]
    fn attr_reads_a_plain_key_from_both_attribute_maps() {
        assert_eq!(
            attr("ict.entity.id"),
            "COALESCE(resource_attrs['ict.entity.id'], span_attrs['ict.entity.id'])"
        );
    }

    #[test]
    fn a_malformed_entity_id_never_becomes_a_stand_in_function() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
        let with_id = |service: &str, id: &str| {
            let mut span = spine_span(service, NOW - DAY_NS);
            for (key, value) in &mut span.resource_attrs {
                if key == "ict.entity.id" {
                    *value = id.to_string();
                }
            }
            span
        };
        let long = format!(
            "a-{}",
            "0".repeat(tumult_core::compliance::ENTITY_ID_MAX_LEN)
        );
        seed(
            &store,
            &[
                with_id("checkout", "cif-0001"),
                with_id("evil", "<img src=x onerror=alert(1)>"),
                with_id("legacy", "CF-0042"),
                with_id("wordy", &long),
            ],
            &[],
        );
        let loaded = loaded(&store, request(&[]));
        let ids: Vec<&str> = loaded
            .inputs
            .functions
            .iter()
            .map(|f| f.id.as_str())
            .collect();
        assert_eq!(ids, ["cif-0001"]);
    }

    const TWO_FIRMS: &str = "
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
    registry_signed_by: Head of Compliance
    registry_signed_at: 2026-10-01
  - {lei: 506700GE1G29325QX363, name: Other Firm, profile: full}
functions:
  - id: cif-0001
    lei: 529900T8BM49AURSDO55
    name: Payments
    tier: critical
    services: [\"payments-*\", \"ledger\"]
  - {id: cif-0002, lei: 529900T8BM49AURSDO55, name: Reporting, tier: important}
  - {id: cif-0003, lei: 506700GE1G29325QX363, name: Custody, tier: critical}
";

    /// A caller scoped to some environments sees the functions its own
    /// telemetry binds to and nothing of the register beyond them.
    #[test]
    fn a_scoped_caller_gets_only_the_functions_it_can_see_and_no_register_data() {
        let (_dir, store) = store_with(TWO_FIRMS);
        let mut staging = spine_span("payments-api", NOW - DAY_NS);
        staging.target_environment = Some("staging".into());
        seed(&store, &[staging], &[]);
        let workloads = [Workload {
            id: "wl:shop/deployment/payments-api".into(),
            service: Some("payments-api".into()),
        }];

        let all = Request {
            lei: Some(LEI),
            workloads: &workloads,
            ..request(&[])
        };
        let open = loaded(&store, all);
        assert_eq!(open.inputs.functions.len(), 2);
        assert_eq!(open.entities.len(), 2);
        assert_eq!(
            open.entity.registry_signed_by.as_deref(),
            Some("Head of Compliance")
        );
        assert!(!open.scoped);

        let envs = vec!["staging".to_string()];
        let scoped = loaded(
            &store,
            Request {
                lei: Some(LEI),
                workloads: &workloads,
                ..request(&envs)
            },
        );
        assert!(scoped.scoped);
        let ids: Vec<&str> = scoped
            .inputs
            .functions
            .iter()
            .map(|f| f.id.as_str())
            .collect();
        assert_eq!(ids, ["cif-0001"], "Reporting has nothing in staging");
        assert!(scoped.inputs.functions[0].register_codes.is_empty());
        assert!(scoped.register.is_empty());
        assert_eq!(scoped.entities.len(), 1);
        assert_eq!(scoped.entities[0].lei, LEI);
        assert_eq!(scoped.entity.registry_signed_by, None);
        assert_eq!(scoped.entity.registry_signed_at, None);
        assert!(scoped.inputs.workloads.is_empty());
        let services: Vec<&str> = scoped
            .inputs
            .services
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(services, ["payments-api"], "no declared name it cannot see");

        // Nothing in the environment: no function at all, not the register.
        let none = vec!["dev".to_string()];
        let empty = loaded(&store, request(&none));
        assert!(empty.inputs.functions.is_empty());
        assert!(empty.inputs.services.is_empty());
    }

    /// A caller limited to some environments that names no legal entity
    /// gets the first one it has a function of, as the learner of the labs
    /// gets the firm of the labs and not the firm of the demo. With nothing
    /// in its environments it gets the first one registered (the register
    /// lists them by LEI, so Other Firm comes first), as an unscoped caller
    /// always does.
    #[test]
    fn a_scoped_caller_that_names_no_entity_gets_the_first_one_it_has_a_function_of() {
        const OTHER: &str = "506700GE1G29325QX363";
        let (_dir, store) = store_with(TWO_FIRMS);
        let (mut reporting, done) = run(
            "r-reporting",
            "cif-0002",
            "chaos",
            "completed",
            NOW - DAY_NS,
        );
        reporting.target_environment = Some("lab".into());
        seed(&store, &[reporting], &[done]);

        let envs = vec!["lab".to_string()];
        let lab = loaded(&store, request(&envs));
        assert_eq!(lab.entity.lei, LEI);
        let ids: Vec<&str> = lab.inputs.functions.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["cif-0002"]);
        let leis: Vec<&str> = lab.entities.iter().map(|e| e.lei.as_str()).collect();
        assert_eq!(leis, [LEI]);

        let none = vec!["dev".to_string()];
        assert_eq!(loaded(&store, request(&none)).entity.lei, OTHER);
        assert_eq!(loaded(&store, request(&[])).entity.lei, OTHER);
    }

    #[test]
    fn the_request_can_override_the_profile_and_must_name_a_known_entity() {
        let (_dir, store) = store_with(ORG);
        let reader = store.read_only().unwrap();
        let params = HouseParams::default();
        let full = Request {
            profile: Some("full"),
            ..request(&[])
        };
        let overridden = load(&reader, full, &params).unwrap();
        assert!(overridden.profile_overridden);
        let same = Request {
            profile: Some("simplified"),
            ..request(&[])
        };
        assert!(!load(&reader, same, &params).unwrap().profile_overridden);
        assert!(
            !load(&reader, request(&[]), &params)
                .unwrap()
                .profile_overridden
        );
        assert_eq!(
            load(&reader, full, &params).unwrap().inputs.entity.label(),
            "full"
        );
        let bad = Request {
            profile: Some("lite"),
            ..request(&[])
        };
        assert!(matches!(
            load(&reader, bad, &params),
            Err(LoadError::Profile(_))
        ));
        let unknown = Request {
            lei: Some("5493001KJTIIGC8Y1R12"),
            ..request(&[])
        };
        assert_eq!(
            load(&reader, unknown, &params),
            Err(LoadError::UnknownLei("5493001KJTIIGC8Y1R12".into()))
        );
    }

    #[test]
    fn manual_records_cite_rows_and_speak_for_the_entity_without_a_target() {
        let (_dir, store) = store_with(ORG);
        let writer = store.writer().unwrap();
        let record = |id: &str, exercise: &str, target: &str, refs: &str| {
            let target = if target.is_empty() {
                "NULL".to_string()
            } else {
                format!("'{target}'")
            };
            format!(
                "INSERT INTO manual_experiments (id, experiment_name, exercise_type, \
                 executed_at_ns, hypothesis, method, outcome_status, target_system, \
                 target_environment, entered_by, entered_at_ns, attestation, status, \
                 framework_refs, content_hash) VALUES ('{id}', 'name-{id}', '{exercise}', {at}, \
                 'h', 'm', 'passed', {target}, 'prod', 'ada', {at}, 'a', 'verified', \
                 CAST('{refs}' AS VARCHAR[]), 'hash')",
                at = NOW - DAY_NS
            )
        };
        for sql in [
            record("m1", "tabletop", "", "[\"dora.art11.7\"]"),
            record("m2", "drill", "ledger", "[]"),
            record("m3", "drill", "elsewhere", "[]"),
        ] {
            writer.execute(&sql, []).unwrap();
        }
        let loaded = loaded(&store, request(&[]));
        let seen: Vec<Seen<'_>> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| {
                (
                    e.id.as_str(),
                    e.functions.clone(),
                    e.kind.as_deref(),
                    e.cited.clone(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("m1", Vec::new(), None, vec!["dora.art11.7".to_string()]),
                ("m2", vec!["cif-0001".to_string()], Some("dr"), Vec::new()),
            ]
        );
        // A record is shown by its name, not by its id.
        let names: Vec<&str> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| e.experiment.as_str())
            .collect();
        assert_eq!(names, ["name-m1", "name-m2"]);
        assert!(loaded
            .inputs
            .evidence
            .iter()
            .all(|e| e.source == Source::Manual));
    }

    /// The journal of a dr run of `system` that ended `status` a day ago,
    /// with the objectives the runner wrote.
    fn dr_run(
        id: &str,
        system: &str,
        status: tumult_core::types::ExperimentStatus,
        objectives: tumult_core::types::ObjectiveOutcome,
    ) -> (tumult_core::types::Journal, tumult_core::types::Experiment) {
        use tumult_core::types::{Experiment, ExperimentTarget, Journal, TestKind};
        let journal = Journal {
            kind: TestKind::Dr,
            started_at_ns: NOW - DAY_NS,
            ended_at_ns: NOW - DAY_NS + 60_000_000_000,
            objectives: Some(objectives),
            ..tumult_lake::duckdb_store::sample_journal(id, status)
        };
        let definition = Experiment {
            title: journal.experiment_title.clone(),
            target: Some(ExperimentTarget {
                system: system.into(),
                technology: None,
                environment: Some("prod".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        };
        (journal, definition)
    }

    /// A verdict of the kind `kind` against `threshold`, as the runner
    /// writes it.
    fn verdict(
        kind: tumult_core::types::NfrKind,
        threshold: f64,
        observed: Option<f64>,
        state: tumult_core::types::NfrState,
        recovered: Option<bool>,
    ) -> tumult_core::types::NfrVerdict {
        use tumult_core::types::{NfrCriticality, NfrOperator, NfrVerdict};
        NfrVerdict {
            nfr_id: kind.to_string(),
            kind,
            metric: "recovery.mttr_s".into(),
            operator: NfrOperator::Lte,
            threshold,
            observed,
            state,
            margin: observed
                .filter(|_| recovered != Some(false))
                .map(|o| threshold - o),
            criticality: NfrCriticality::Blocking,
            recovered,
            reason: None,
        }
    }

    /// A run that did not recover fails Art. 12(6), as a run that took too
    /// long does. A run that saw no outage measured no recovery and is no
    /// row of it. A run that lost more data than its RPO allows fails
    /// Art. 12(7) and so 12(6). The journals go through the lake and the
    /// loader, as a stored run does.
    #[test]
    fn a_run_that_did_not_recover_fails_its_recovery_and_one_that_saw_no_outage_is_no_row() {
        use super::super::coverage::{recovery_met, recovery_point_met, Ctx};
        use tumult_core::compliance::requirement;
        use tumult_core::types::{ExperimentStatus, NfrKind, NfrState, ObjectiveOutcome};
        let (_dir, store) = store_with(ORG);
        let unrecovered = dr_run(
            "r-unrecovered",
            "payments-db",
            ExperimentStatus::Deviated,
            ObjectiveOutcome {
                rto_target_s: Some(2.0),
                verdicts: vec![verdict(
                    NfrKind::Rto,
                    2.0,
                    Some(29.1),
                    NfrState::Breached,
                    Some(false),
                )],
                ..ObjectiveOutcome::default()
            },
        );
        let no_outage = dr_run(
            "r-no-outage",
            "payments-api",
            ExperimentStatus::Completed,
            ObjectiveOutcome {
                rto_target_s: Some(30.0),
                verdicts: vec![verdict(
                    NfrKind::Rto,
                    30.0,
                    None,
                    NfrState::Inconclusive,
                    None,
                )],
                ..ObjectiveOutcome::default()
            },
        );
        let lossy = dr_run(
            "r-lossy",
            "ledger",
            ExperimentStatus::Deviated,
            ObjectiveOutcome {
                rto_target_s: Some(30.0),
                rto_measured_s: Some(3.0),
                rpo_target_s: Some(1.0),
                rpo_measured_s: Some(2.035),
                verdicts: vec![
                    verdict(NfrKind::Rto, 30.0, Some(3.0), NfrState::Met, Some(true)),
                    verdict(NfrKind::Rpo, 1.0, Some(2.035), NfrState::Breached, None),
                ],
            },
        );
        let writer = store.writer().unwrap();
        for (journal, definition) in [&unrecovered, &no_outage, &lossy] {
            assert!(writer.ingest_journal(journal, Some(definition)).unwrap());
        }
        drop(writer);

        let loaded = loaded(&store, request(&[]));

        let evidence = |id: &str| {
            loaded
                .inputs
                .evidence
                .iter()
                .find(|e| e.id == id)
                .unwrap_or_else(|| panic!("no evidence {id}"))
        };
        let function = &loaded.inputs.functions[0];
        assert_eq!(function.id, "cif-0001");
        assert!(evidence("r-unrecovered").unrecovered);
        assert!(!evidence("r-no-outage").unrecovered);
        assert!(!evidence("r-lossy").unrecovered);
        assert_eq!(evidence("r-unrecovered").rto_measured_s, None);
        assert_eq!(
            recovery_met(evidence("r-unrecovered"), function),
            Some(false)
        );
        assert_eq!(recovery_met(evidence("r-no-outage"), function), None);
        assert_eq!(
            recovery_point_met(evidence("r-lossy"), function),
            Some(false)
        );
        assert_eq!(recovery_met(evidence("r-lossy"), function), Some(false));

        let params = HouseParams::default();
        let ctx = Ctx::new(&loaded.inputs, &params);
        let rows = |id: &str| -> Vec<(String, f64)> {
            let req = requirement(id).unwrap();
            let mut rows: Vec<(String, f64)> = ctx
                .evidence_rows(req, function, NOW)
                .iter()
                .map(|row| (row.evidence.id.clone(), row.o))
                .collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            rows
        };
        let failed = params.outcome.failed;
        assert_eq!(
            rows("dora.art12.6"),
            [
                ("r-lossy".to_string(), failed),
                ("r-unrecovered".to_string(), failed)
            ]
        );
        assert_eq!(rows("dora.art12.7"), [("r-lossy".to_string(), failed)]);
    }

    /// A DR run of Tumult 3.0.3 wrote a recovery of 0 s for a run whose
    /// probes saw no outage. It measured no recovery, so it neither meets
    /// nor misses the RTO of its function. The journal is the one that
    /// `examples/recorded` keeps, and it goes through the lake and the
    /// loader.
    #[test]
    fn a_dr_run_of_tumult_3_0_3_with_a_recovery_of_0_s_measured_no_recovery() {
        use super::super::coverage::recovery_met;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/recorded/postgres-failover.journal.toon");
        let recorded = tumult_core::journal::read_journal(&path).unwrap();
        let (journal, definition) = dr_run(
            &recorded.experiment_id,
            "payments-db",
            recorded.status.clone(),
            recorded.objectives.clone().unwrap(),
        );
        let journal = tumult_core::types::Journal {
            post_result: recorded.post_result.clone(),
            ..journal
        };
        let (_dir, store) = store_with(ORG);
        let writer = store.writer().unwrap();
        assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
        drop(writer);

        let loaded = loaded(&store, request(&[]));

        let evidence = loaded
            .inputs
            .evidence
            .iter()
            .find(|e| e.id == recorded.experiment_id)
            .expect("the evidence of the run");
        assert_eq!(evidence.rto_measured_s, None);
        assert_eq!(recovery_met(evidence, &loaded.inputs.functions[0]), None);
    }

    /// Whether a run did not recover is the mark the lake keeps on its
    /// RTO verdict (`nfr_verdicts.recovered`), and nothing else: a margin
    /// an older writer kept does not hide it, a breach with no margin and
    /// no mark is not one, and neither is an objective of kind `rto` of
    /// its own. The journals go through the lake and the loader.
    #[test]
    fn a_run_did_not_recover_when_the_lake_marks_its_rto_verdict_so() {
        use tumult_core::types::{
            ExperimentStatus, NfrCriticality, NfrKind, NfrOperator, NfrState, NfrVerdict,
            ObjectiveOutcome,
        };
        let rto = |nfr_id: &str, state, margin, recovered| NfrVerdict {
            nfr_id: nfr_id.to_string(),
            kind: NfrKind::Rto,
            metric: "recovery.mttr_s".into(),
            operator: NfrOperator::Lte,
            threshold: 30.0,
            observed: Some(45.0),
            state,
            margin,
            criticality: NfrCriticality::Blocking,
            recovered,
            reason: None,
        };
        let run = |id: &str, verdicts: Vec<NfrVerdict>| {
            dr_run(
                id,
                "payments-db",
                ExperimentStatus::Deviated,
                ObjectiveOutcome {
                    rto_target_s: Some(30.0),
                    verdicts,
                    ..ObjectiveOutcome::default()
                },
            )
        };
        let runs = [
            run(
                "r-marked",
                vec![rto("rto", NfrState::Breached, Some(-15.0), Some(false))],
            ),
            run(
                "r-unmarked",
                vec![rto("rto", NfrState::Breached, None, None)],
            ),
            run(
                "r-own-kind",
                vec![
                    rto("rto", NfrState::Met, Some(27.0), Some(true)),
                    rto("rto-spike", NfrState::Breached, None, Some(false)),
                ],
            ),
        ];
        let (_dir, store) = store_with(ORG);
        let writer = store.writer().unwrap();
        for (journal, definition) in &runs {
            assert!(writer.ingest_journal(journal, Some(definition)).unwrap());
        }
        drop(writer);

        let loaded = loaded(&store, request(&[]));

        let mut unrecovered: Vec<(String, bool)> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| (e.id.clone(), e.unrecovered))
            .collect();
        unrecovered.sort();
        assert_eq!(
            unrecovered,
            [
                ("r-marked".to_string(), true),
                ("r-own-kind".to_string(), false),
                ("r-unmarked".to_string(), false),
            ]
        );
    }

    /// A record stored with an older form of a requirement id cites the
    /// registry id it names; another framework, and a paragraph the
    /// registry has no row of, cite no row.
    #[test]
    fn a_record_stored_with_an_old_form_cites_the_registry_row() {
        let (_dir, store) = store_with(ORG);
        let writer = store.writer().unwrap();
        writer
            .execute(
                &format!(
                    "INSERT INTO manual_experiments (id, experiment_name, exercise_type, \
                     executed_at_ns, hypothesis, method, outcome_status, target_environment, \
                     entered_by, entered_at_ns, attestation, status, framework_refs, \
                     content_hash) VALUES ('m-old', 'tabletop', 'tabletop', {at}, 'h', 'm', \
                     'passed', 'prod', 'ada', {at}, 'a', 'verified', ['DORA Art. 11(7)', \
                     'dora.art12.1', 'ISO 27001 A.5.30', 'DORA Art. 24(2)'], 'hash')",
                    at = NOW - DAY_NS
                ),
                [],
            )
            .unwrap();
        let loaded = loaded(&store, request(&[]));
        let record = loaded
            .inputs
            .evidence
            .iter()
            .find(|e| e.id == "m-old")
            .expect("the verified record is evidence");
        assert_eq!(
            record.cited,
            [
                "dora.art11.7",
                "dora.art12.1",
                "ISO 27001 A.5.30",
                "dora.art24"
            ]
        );
    }

    /// The span of one action of run `id`, as the runner sends it: a
    /// step of the Postgres plugin that ran `function`, in the method or
    /// the rollbacks. A step that failed has an error status.
    fn step(id: &str, function: &str, ok: bool, ts: i64) -> SpanRow {
        let name = format!("{function} the database");
        let component = format!("tumult-db-postgres::{function}");
        SpanRow {
            ts_ns: ts,
            trace_id: format!("t-{id}"),
            span_id: format!("s-{id}-{function}"),
            parent_span_id: Some(format!("s-{id}")),
            span_name: "resilience.action".into(),
            span_kind: "Internal".into(),
            status_code: if ok { "Unset" } else { "Error" }.into(),
            service_name: "tumult".into(),
            fault_type: Some("injection".into()),
            plugin_name: Some("tumult-db-postgres".into()),
            span_attrs: pairs(&[
                ("resilience.action.name", &name),
                ("resilience.activity.type", "action"),
                ("resilience.target.type", "script"),
                ("resilience.target.name", "tumult-db-postgres"),
                ("resilience.target.component", &component),
            ]),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }

    /// A `dr` run of payments-db stored only as its journal, with the
    /// definition it ran: one action of the Postgres plugin that ran
    /// `function`. A run whose action failed ended as failed.
    fn journal_run(store: &Store, id: &str, function: &str, ok: bool, at: i64) {
        use std::collections::HashMap;
        use tumult_core::types::{
            Activity, ActivityStatus, ActivityType, Experiment, ExperimentStatus, ExperimentTarget,
            Journal, Provider, TestKind,
        };
        let name = format!("{function} the database");
        let status = if ok {
            ExperimentStatus::Completed
        } else {
            ExperimentStatus::Failed
        };
        let mut journal = Journal {
            experiment_title: format!("payments-db {function}"),
            started_at_ns: at,
            ended_at_ns: at + 60_000_000_000,
            kind: TestKind::Dr,
            ..tumult_lake::duckdb_store::sample_journal(id, status)
        };
        journal.method_results[0].name.clone_from(&name);
        journal.method_results[0].status = if ok {
            ActivityStatus::Succeeded
        } else {
            ActivityStatus::Failed
        };
        let definition = Experiment {
            title: journal.experiment_title.clone(),
            target: Some(ExperimentTarget {
                system: "payments-db".into(),
                technology: None,
                environment: Some("prod".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            method: vec![Activity {
                name,
                activity_type: ActivityType::Action,
                provider: Provider::Script {
                    plugin: "tumult-db-postgres".into(),
                    function: function.into(),
                    arguments: HashMap::new(),
                    timeout_s: None,
                },
                ..Activity::default()
            }],
            ..Experiment::default()
        };
        assert!(store
            .writer()
            .unwrap()
            .ingest_journal(&journal, Some(&definition))
            .unwrap());
    }

    /// The evidence the requirement row `id` accepts for cif-0001 under
    /// `profile`, best first: `(id, v)`.
    fn accepted(store: &Store, profile: &str, id: &str) -> Vec<(String, f64)> {
        let request = Request {
            profile: Some(profile),
            ..request(&[])
        };
        let loaded = loaded(store, request);
        let params = HouseParams::default();
        let ctx = super::super::coverage::Ctx::new(&loaded.inputs, &params);
        let payments = loaded.inputs.function("cif-0001").unwrap();
        let row = tumult_core::compliance::requirement(id).unwrap();
        ctx.evidence_rows(row, payments, loaded.inputs.as_of_ns)
            .iter()
            .map(|scored| (scored.evidence.id.clone(), scored.v))
            .collect()
    }

    /// The evidence Art. 12(2) accepts for cif-0001, best first.
    fn art_12_2(store: &Store) -> Vec<(String, f64)> {
        accepted(store, "full", "dora.art12.2")
    }

    /// A lake with two `dr` runs of payments-db that only kill
    /// connections, one traced and one stored as its journal, and one
    /// older run stored as its journal that ran `function`.
    fn kills_and_one(function: &str) -> (tempfile::TempDir, Store) {
        let (dir, store) = store_with(ORG);
        let (traced, traced_log) = run("r1", "payments-db", "dr", "Completed", NOW - 2 * DAY_NS);
        let kill = step("r1", "kill-connections", true, NOW - 2 * DAY_NS);
        seed(&store, &[traced, kill], &[traced_log]);
        journal_run(&store, "j1", "kill-connections", true, NOW - DAY_NS);
        journal_run(&store, "j-step", function, true, NOW - 3 * DAY_NS);
        (dir, store)
    }

    #[test]
    fn a_dr_run_that_only_kills_connections_is_no_art_12_2_test() {
        let (_dir, store) = store_with(ORG);
        let (traced, traced_log) = run("r1", "payments-db", "dr", "Completed", NOW - 2 * DAY_NS);
        let kill = step("r1", "kill-connections", true, NOW - 2 * DAY_NS);
        seed(&store, &[traced, kill], &[traced_log]);
        journal_run(&store, "j1", "kill-connections", true, NOW - DAY_NS);

        assert_eq!(art_12_2(&store), [], "no step backed up or restored");
        // Both are still evidence, for the rows that take any dr run.
        let ids: Vec<String> = loaded(&store, request(&[]))
            .inputs
            .evidence
            .iter()
            .map(|e| e.id.clone())
            .collect();
        assert_eq!(ids, ["r1", "j1"]);
    }

    #[test]
    fn a_run_with_a_succeeded_backup_or_restore_step_is_an_art_12_2_test() {
        let (_dir, store) = store_with(ORG);
        let (kill, kill_log) = run("r-kill", "payments-db", "dr", "Completed", NOW - DAY_NS);
        let kill_step = step("r-kill", "kill-connections", true, NOW - DAY_NS);
        // A traced run: the trace holds the steps of the method and of
        // the rollbacks.
        let (restore, restore_log) = run(
            "r-restore",
            "payments-db",
            "dr",
            "Completed",
            NOW - 3 * DAY_NS,
        );
        let restore_step = step("r-restore", "restore", true, NOW - 3 * DAY_NS);
        seed(
            &store,
            &[kill, kill_step, restore, restore_step],
            &[kill_log, restore_log],
        );
        // A run stored only as its journal: its definition names the step.
        journal_run(&store, "j-kill", "kill-connections", true, NOW - DAY_NS);
        journal_run(&store, "j-backup", "backup", true, NOW - 4 * DAY_NS);
        journal_run(
            &store,
            "j-promote",
            "promote-replica",
            true,
            NOW - 5 * DAY_NS,
        );

        assert_eq!(
            art_12_2(&store),
            [
                ("r-restore".to_string(), 1.0),
                ("j-backup".to_string(), 1.0),
                ("j-promote".to_string(), 1.0),
            ]
        );
    }

    #[test]
    fn a_run_whose_restore_step_failed_is_a_failed_art_12_2_test() {
        let (_dir, store) = store_with(ORG);
        let (fresh, fresh_log) = run("r-kill", "payments-db", "dr", "Completed", NOW - DAY_NS);
        let fresh_step = step("r-kill", "kill-connections", true, NOW - DAY_NS);
        // The steady state held, and the restore of the rollbacks failed.
        let (held, held_log) = run("r-held", "payments-db", "dr", "Completed", NOW - 2 * DAY_NS);
        let held_step = step("r-held", "restore", false, NOW - 2 * DAY_NS);
        let (ok, ok_log) = run("r-ok", "payments-db", "dr", "Completed", NOW - 5 * DAY_NS);
        let ok_step = step("r-ok", "restore", true, NOW - 5 * DAY_NS);
        seed(
            &store,
            &[fresh, fresh_step, held, held_step, ok, ok_step],
            &[fresh_log, held_log, ok_log],
        );
        journal_run(&store, "j-failed", "restore", false, NOW - 3 * DAY_NS);

        assert_eq!(
            art_12_2(&store),
            [
                ("r-ok".to_string(), 1.0),
                ("r-held".to_string(), 0.5),
                ("j-failed".to_string(), 0.5),
            ]
        );
        // Each run says whether its steps succeeded, and keeps how it
        // ended: only Art. 12(2) reads the failed step of r-held.
        let seen: Vec<(String, Outcome, Option<bool>)> = loaded(&store, request(&[]))
            .inputs
            .evidence
            .iter()
            .map(|e| (e.id.clone(), e.outcome, e.restore_step))
            .collect();
        assert_eq!(
            seen,
            [
                ("r-ok".to_string(), Outcome::Passed, Some(true)),
                ("j-failed".to_string(), Outcome::Failed, Some(false)),
                ("r-held".to_string(), Outcome::Passed, Some(false)),
                ("r-kill".to_string(), Outcome::Passed, None),
            ]
        );
    }

    #[test]
    fn a_dr_run_that_only_kills_connections_is_no_switchover_test() {
        let (_dir, store) = kills_and_one("promote-replica");
        assert_eq!(
            accepted(&store, "full", "dora.art11.6.sub2"),
            [("j-step".to_string(), 1.0)]
        );
    }

    #[test]
    fn a_dr_run_that_only_kills_connections_is_no_art_16_1_f_test() {
        let (_dir, store) = kills_and_one("restore");
        assert_eq!(
            accepted(&store, "simplified", "dora.art16.1.f"),
            [("j-step".to_string(), 1.0)]
        );
    }

    #[test]
    fn a_dr_run_that_only_kills_connections_is_no_yearly_restore_test() {
        let (_dir, store) = kills_and_one("backup");
        assert_eq!(
            accepted(&store, "simplified", "rts1774.art40"),
            [("j-step".to_string(), 1.0)]
        );
    }

    /// A manual restore test is judged against the RTO and RPO it planned,
    /// before the targets of its function.
    #[test]
    fn a_manual_restore_carries_its_own_recovery_targets_and_point() {
        use tumult_lake::{ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment};
        let (_dir, store) = store_with(ORG);
        let writer = store.writer().unwrap();
        let restore = NewManualExperiment {
            experiment_name: "ledger-restore".into(),
            exercise_type: ExerciseType::Restore,
            executed_at_ns: NOW - DAY_NS,
            hypothesis: "The ledger restores within 40 minutes".into(),
            method: "Restored last night's backup to the standby".into(),
            outcome: ManualOutcome::Passed,
            hypothesis_met: Some(true),
            findings: None,
            action_items: vec![],
            target_system: Some("ledger".into()),
            target_environment: Some("prod".into()),
            blast_radius: None,
            recovery_time_s: Some(1800.0),
            duration_s: None,
            entered_by: "ada".into(),
            attestation: "a".into(),
            renewal_due_ns: None,
            framework_refs: vec![],
            exercise: ExerciseDetail {
                rto_target_s: Some(2400.0),
                rpo_target_s: Some(60.0),
                rpo_measured_s: Some(300.0),
                data_verified: Some(true),
                ..ExerciseDetail::default()
            },
        };
        let id = writer.create_manual_draft(&restore).unwrap();
        writer.submit_manual(&id, None, "ada").unwrap();
        writer.verify_manual(&id, "bo", None).unwrap();
        drop(writer);

        let loaded = loaded(&store, request(&[]));
        let evidence = loaded
            .inputs
            .evidence
            .iter()
            .find(|e| e.id == id)
            .expect("the verified restore is evidence");
        assert_eq!(evidence.kind.as_deref(), Some("dr"));
        assert_eq!(evidence.functions, ["cif-0001"]);
        assert_eq!(evidence.rto_target_s, Some(2400.0));
        assert_eq!(evidence.rto_measured_s, Some(1800.0));
        assert_eq!(evidence.rpo_target_s, Some(60.0));
        assert_eq!(evidence.rpo_measured_s, Some(300.0));
        // In time, but more data lost than the plan allowed.
        let function = &loaded.inputs.functions[0];
        assert_eq!(function.id, "cif-0001");
        assert_eq!(
            super::super::coverage::recovery_point_met(evidence, function),
            Some(false)
        );
        assert_eq!(
            super::super::coverage::recovery_met(evidence, function),
            Some(false)
        );
    }

    /// A run carries the plan scenarios of its regulatory block, a record
    /// those it was written with, and a test that names none carries none.
    #[test]
    fn runs_and_records_carry_the_plan_scenarios_they_name() {
        use tumult_core::types::{
            Experiment, ExperimentStatus, ExperimentTarget, Journal, RegulatoryMapping,
        };
        let (_dir, store) = store_with(ORG);
        let writer = store.writer().unwrap();
        let definition = Experiment {
            title: "payments site loss".into(),
            target: Some(ExperimentTarget {
                system: "payments-api".into(),
                technology: None,
                environment: Some("prod".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        };
        let journal = |id: &str, scenarios: &[&str]| Journal {
            experiment_title: "payments site loss".into(),
            started_at_ns: NOW - DAY_NS,
            ended_at_ns: NOW - DAY_NS + 60_000_000_000,
            regulatory: Some(RegulatoryMapping {
                frameworks: vec!["DORA".into()],
                requirements: vec![],
                tester: None,
                scenarios: scenarios.iter().map(|s| (*s).to_string()).collect(),
            }),
            ..tumult_lake::duckdb_store::sample_journal(id, ExperimentStatus::Completed)
        };
        for run in [
            journal("run-tagged", &["premises_loss", "power_outage"]),
            journal("run-plain", &[]),
        ] {
            assert!(writer.ingest_journal(&run, Some(&definition)).unwrap());
        }
        let record = |id: &str, scenarios: &str| {
            format!(
                "INSERT INTO manual_experiments (id, experiment_name, exercise_type, \
                 executed_at_ns, hypothesis, method, outcome_status, target_system, \
                 target_environment, entered_by, entered_at_ns, attestation, status, \
                 framework_refs, scenarios, content_hash) VALUES ('{id}', 'name-{id}', \
                 'tabletop', {at}, 'h', 'm', 'passed', 'ledger', 'prod', 'ada', {at}, 'a', \
                 'verified', [], {scenarios}, 'hash')",
                at = NOW - DAY_NS
            )
        };
        for sql in [
            record("m-tagged", "['insider_attack']"),
            record("m-plain", "NULL"),
        ] {
            writer.execute(&sql, []).unwrap();
        }

        let loaded = loaded(&store, request(&[]));
        let scenarios: Vec<(&str, Vec<String>)> = loaded
            .inputs
            .evidence
            .iter()
            .map(|e| (e.id.as_str(), e.scenarios.clone()))
            .collect();
        let named = |id: &str| -> Vec<String> {
            scenarios
                .iter()
                .find(|(seen, _)| *seen == id)
                .unwrap_or_else(|| panic!("no evidence {id}: {scenarios:?}"))
                .1
                .clone()
        };
        assert_eq!(named("run-tagged"), ["premises_loss", "power_outage"]);
        assert!(named("run-plain").is_empty());
        assert_eq!(named("m-tagged"), ["insider_attack"]);
        assert!(named("m-plain").is_empty());
        assert!(loaded
            .inputs
            .evidence
            .iter()
            .all(|e| e.functions == ["cif-0001"]));
    }

    /// 2026-09-21: before the wall clock, so the sightings rollup keeps
    /// the spans of this time.
    const T0: i64 = 1_790_000_000 * 1_000_000_000;
    const HOUR_NS: i64 = 3_600_000_000_000;

    /// A span of payments-api in prod that reports `version`.
    fn versioned_span(version: &str, ts: i64) -> SpanRow {
        SpanRow {
            service_version: Some(version.into()),
            target_environment: Some("prod".into()),
            ..app_span("payments-api", ts, &[])
        }
    }

    /// A passed dr run of payments-api in prod, stored as its journal,
    /// that recorded `version` of its target from `source`.
    fn run_on_version(
        store: &Store,
        id: &str,
        version: &str,
        source: tumult_core::types::VersionSource,
        at: i64,
    ) {
        use tumult_core::types::{
            Experiment, ExperimentStatus, ExperimentTarget, Journal, TargetVersion, TestKind,
        };
        let journal = Journal {
            kind: TestKind::Dr,
            started_at_ns: at,
            ended_at_ns: at + 60_000_000_000,
            target_version: Some(TargetVersion {
                version: version.into(),
                version_source: source,
                shares: Vec::new(),
            }),
            ..tumult_lake::duckdb_store::sample_journal(id, ExperimentStatus::Completed)
        };
        let definition = Experiment {
            title: journal.experiment_title.clone(),
            target: Some(ExperimentTarget {
                system: "payments-api".into(),
                technology: None,
                environment: Some("prod".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        };
        assert!(store
            .writer()
            .unwrap()
            .ingest_journal(&journal, Some(&definition))
            .unwrap());
    }

    fn recorded(id: &str, service: &str, env: &str, version: &str, at: i64) -> ServiceChange {
        ServiceChange {
            id: id.into(),
            service: service.into(),
            environment: Some(env.into()),
            version: version.into(),
            previous_version: None,
            changed_at_ns: at,
            source: ChangeSource::Ci,
            reference: Some("abc123".into()),
            substantive: None,
            recorded_by: "ci-bot".into(),
            recorded_at_ns: at,
        }
    }

    /// A lake where payments-api moved from 1.4.2 to 1.5.0 in prod, a run
    /// tested 1.5.0, and a CI job then recorded 1.6.0, plus a change of a
    /// service no function owns and one in staging, where 1.5.0 is the one
    /// version seen.
    fn changed_lake() -> (tempfile::TempDir, Store) {
        use tumult_core::types::VersionSource;
        let (dir, store) = store_with(ORG);
        let spans = [
            versioned_span("1.4.2", T0),
            versioned_span("1.4.2", T0 + 60_000_000_000),
            versioned_span("1.5.0", T0 + HOUR_NS),
            versioned_span("1.5.0", T0 + 2 * HOUR_NS),
            SpanRow {
                target_environment: Some("staging".into()),
                ..versioned_span("1.5.0", T0 + 30_000_000_000)
            },
        ];
        seed(&store, &spans, &[]);
        run_on_version(&store, "v-1", "1.5.0", VersionSource::Observed, T0 + DAY_NS);
        run_on_version(
            &store,
            "v-mixed",
            "1.4.2",
            VersionSource::Mixed,
            T0 + DAY_NS,
        );
        let writer = store.writer().unwrap();
        for change in [
            recorded("c-1", "payments-api", "prod", "1.6.0", T0 + 3 * DAY_NS),
            recorded("c-other", "search-api", "prod", "9.0.0", T0 + 3 * DAY_NS),
            recorded(
                "c-staging",
                "payments-api",
                "staging",
                "1.6.0",
                T0 + 3 * DAY_NS,
            ),
        ] {
            writer.record_service_change(&change).unwrap();
        }
        (dir, store)
    }

    /// (service, environment, version, version before, origin, time) of
    /// one loaded change.
    type ChangeSeen<'a> = (
        &'a str,
        Option<&'a str>,
        &'a str,
        Option<&'a str>,
        ChangeOrigin,
        i64,
    );

    #[test]
    fn a_version_the_rollup_saw_deployed_and_a_recorded_change_reach_the_inputs() {
        let (_dir, store) = changed_lake();
        let loaded = loaded(&store, request(&[]));
        let changes = &loaded.inputs.changes;
        assert!(!changes.backfill_running);
        assert_eq!(changes.versioned, ["cif-0001".to_string()].into());

        let summary: Vec<ChangeSeen<'_>> = changes
            .list
            .iter()
            .map(|c| {
                (
                    c.service.as_str(),
                    c.environment.as_deref(),
                    c.version.as_str(),
                    c.previous.as_deref(),
                    c.origin,
                    c.at_ns,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "payments-api",
                    Some("prod"),
                    "1.5.0",
                    Some("1.4.2"),
                    ChangeOrigin::Observed,
                    T0 + HOUR_NS
                ),
                (
                    "payments-api",
                    Some("prod"),
                    "1.6.0",
                    Some("1.5.0"),
                    ChangeOrigin::Declared,
                    T0 + 3 * DAY_NS
                ),
                (
                    "payments-api",
                    Some("staging"),
                    "1.6.0",
                    Some("1.5.0"),
                    ChangeOrigin::Declared,
                    T0 + 3 * DAY_NS
                ),
            ],
            "{:#?}",
            changes.list
        );
        assert_eq!(changes.list[0].last_seen_ns, Some(T0 + 2 * HOUR_NS));
        let declared = &changes.list[1];
        assert_eq!(declared.id, "c-1");
        assert_eq!(declared.reference.as_deref(), Some("abc123"));
        assert!(changes.list.iter().all(|c| c.functions == ["cif-0001"]));

        let version = |id: &str| {
            loaded
                .inputs
                .evidence
                .iter()
                .find(|e| e.id == id)
                .unwrap_or_else(|| panic!("no run {id}"))
                .version
                .clone()
        };
        assert_eq!(version("v-1").as_deref(), Some("1.5.0"));
        assert_eq!(
            version("v-mixed"),
            None,
            "a mixed run belongs to no version"
        );
    }

    #[test]
    fn the_runs_after_a_change_in_its_environment_answer_it_and_the_later_change_waits() {
        let (_dir, store) = changed_lake();
        let request = Request {
            profile: Some("full"),
            ..request(&[])
        };
        let loaded = loaded(&store, request);
        let params = HouseParams::default();
        let ctx = super::super::coverage::Ctx::new(&loaded.inputs, &params);
        let req = tumult_core::compliance::requirement("dora.art11.6.a.change").unwrap();
        let retests = ctx.retests(req, "cif-0001", &["dr", "chaos"], T0 + 10 * DAY_NS);
        let states: Vec<(Option<&str>, change::RetestState, Vec<&str>)> = retests
            .iter()
            .map(|r| {
                let answers = r.answers.iter().map(|e| e.id.as_str()).collect();
                (r.environment, r.state, answers)
            })
            .collect();
        assert_eq!(
            states,
            [
                (
                    Some("prod"),
                    change::RetestState::Done,
                    vec!["v-1", "v-mixed"]
                ),
                (Some("prod"), change::RetestState::Asked, vec![]),
                (Some("staging"), change::RetestState::Asked, vec![]),
            ]
        );
    }

    /// Staging has seen one version of payments-api, so the caller scoped
    /// to staging gets no observed change, and none of prod.
    #[test]
    fn a_scoped_caller_reads_only_the_changes_of_its_environments() {
        let (_dir, store) = changed_lake();
        let envs = ["staging".to_string()];
        let loaded = loaded(&store, request(&envs));
        let changes = &loaded.inputs.changes;
        assert_eq!(changes.versioned, ["cif-0001".to_string()].into());
        let ids: Vec<&str> = changes.list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["c-staging"]);
    }

    /// A CI job records each deploy with no version before it. The
    /// version of the change recorded before it, for the same service and
    /// environment, comes before the version the telemetry saw.
    #[test]
    fn a_recorded_change_with_no_version_before_it_takes_the_one_recorded_before_it() {
        let (_dir, store) = changed_lake();
        let writer = store.writer().unwrap();
        let given = ServiceChange {
            previous_version: Some("1.7.9".into()),
            ..recorded("c-given", "payments-api", "prod", "1.8.0", T0 + 5 * DAY_NS)
        };
        // ledger records its deploys with no environment named.
        let ledger = |id: &str, version: &str, at: i64| ServiceChange {
            environment: None,
            ..recorded(id, "ledger", "", version, at)
        };
        for change in [
            recorded("c-2", "payments-api", "prod", "1.6.1", T0 + 4 * DAY_NS),
            given,
            recorded("c-test", "payments-api", "test", "1.6.1", T0 + 4 * DAY_NS),
            ledger("c-ledger-1", "2.1.1", T0 + 4 * DAY_NS),
            ledger("c-ledger-2", "2.1.2", T0 + 5 * DAY_NS),
        ] {
            writer.record_service_change(&change).unwrap();
        }
        drop(writer);

        let loaded = loaded(&store, request(&[]));
        let before = |id: &str| {
            let change = loaded.inputs.changes.list.iter().find(|c| c.id == id);
            change
                .unwrap_or_else(|| panic!("no change {id}"))
                .previous
                .clone()
        };

        assert_eq!(
            before("c-2").as_deref(),
            Some("1.6.0"),
            "the change recorded before it, not the telemetry"
        );
        assert_eq!(
            before("c-1").as_deref(),
            Some("1.5.0"),
            "nothing recorded before it: the telemetry"
        );
        assert_eq!(before("c-given").as_deref(), Some("1.7.9"), "given");
        assert_eq!(before("c-test"), None, "nothing before it in test");
        assert_eq!(
            before("c-ledger-2").as_deref(),
            Some("2.1.1"),
            "both name no environment"
        );
        assert_eq!(before("c-ledger-1"), None);
    }

    /// While the rollup is read back from the spans of an older lake, the
    /// versions it holds may be incomplete, and the load says so.
    #[test]
    fn a_load_while_the_versions_are_read_back_says_so() {
        let (_dir, store) = changed_lake();
        let writer = store.writer().unwrap();
        for sql in [
            "DELETE FROM sightings_backfill",
            "INSERT INTO sightings_backfill (done, cursor_ns) VALUES (false, NULL)",
        ] {
            writer.execute(sql, []).unwrap();
        }
        drop(writer);
        let loaded = loaded(&store, request(&[]));
        assert!(loaded.inputs.changes.backfill_running);
        assert_eq!(
            loaded.inputs.changes.unknown("cif-0001", T0 + DAY_NS),
            Some(change::BACKFILL_RUNNING)
        );
    }
}
