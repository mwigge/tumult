//! The candidates for a set of targets: each fault that fits a target and
//! that a rule says is worth a run, with where each value of its draft came
//! from, why it is suggested, what it would prove and the tier its run gets.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use tumult_core::tool_policy::{Rule, Seat, ToolPolicy, Verdict};
use tumult_ingest::approvals::{classify, introspect, TierInput};
use tumult_plugin::discovery::DiscoveryReport;

use super::alerts::{
    no_test, not_known, seen_in, tested_at_ns, tested_since, AlertSuggestion, AlertSuggestions,
    FromAlerts, Seen, Symptom,
};
use super::causes::{TestOfCause, TestState};
use super::draft::{draft, Draft, SetArgument, Step};
use super::fit::{FitEntry, FitTable, MaySet, Property, TargetClass};
use super::knowledge::{Knowledge, Peak};
use super::load;
use super::refusal::Refusal;
use super::rules::{
    alerted_without_test, busiest_minute, fire, last_load_on, peak_without_load_test, Facts, Fired,
};
use super::summary::Summary;
use super::target::{Known, Target};

/// What a candidate would prove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proves {
    /// The hypothesis, in one sentence.
    pub hypothesis: String,
    /// The probe that checks it, `plugin::function`.
    pub probe: String,
}

/// The tier a run of the draft gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TierOf {
    /// The tier of the draft as it is: no admin has bound it, so `T3`.
    pub now: String,
    /// The tier once an admin binds it to its environment and target.
    pub bound: String,
    /// Why, in one sentence.
    pub says: String,
}

/// One suggested fault or load on one target, with its draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// The same for the same target, environment and fault, so a caller can
    /// ask for the draft of it later.
    pub id: String,
    /// What it does, in the words that every reader gets.
    pub summary: Summary,
    /// `fault` or `load`.
    pub kind: &'static str,
    /// The id of the target node.
    pub target: String,
    /// `plugin::function` of the fault, or `load::oha`.
    pub function: String,
    /// The classes of target the fault applies to and this target is of,
    /// such as `redis`.
    pub fits: Vec<&'static str>,
    /// The fault step: the arguments it sets and where each came from.
    pub fault: Step,
    /// The probe of the steady state, before and after the fault.
    pub probe: Step,
    /// The undo of the fault, when the function has one.
    pub rollback: Option<Step>,
    /// What a caller may set in the fault step: how hard or how long it
    /// acts.
    pub may_set: Vec<MaySet>,
    /// Each rule that fired, the most urgent first.
    pub why: Vec<Fired>,
    pub proves: Proves,
    pub blast_radius: String,
    /// The environment of the draft, and where it came from.
    pub environment: Known,
    pub tier: TierOf,
    /// What a service needs to run it, when it needs an operator entry.
    pub on_a_service: Option<String>,
    /// The draft experiment in TOON.
    pub draft: String,
}

impl Candidate {
    /// The arguments of the fault step.
    #[must_use]
    pub fn arguments(&self) -> &[SetArgument] {
        &self.fault.arguments
    }
}

/// A fault that fits a target and is not offered, and why.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct NotOffered {
    pub target: String,
    /// `plugin::function`, or empty when no fault fits the target at all.
    pub function: String,
    pub reason: Refusal,
}

/// How many candidates the generator builds when no limit is asked.
pub const DEFAULT_LIMIT: usize = 10;

/// The most candidates a caller may ask for.
pub const MAX_LIMIT: usize = 50;

/// The most faults not offered the generator lists.
pub const NOT_OFFERED_MAX: usize = 50;

/// The candidates, the most urgent first, and the faults not offered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Generated {
    pub candidates: Vec<Candidate>,
    pub not_offered: Vec<NotOffered>,
    /// How many faults a rule fired for: each a candidate or not offered,
    /// before the limit cut the list.
    pub candidates_total: usize,
}

/// What acts on a target.
#[derive(Clone, Copy)]
enum Acts<'a> {
    Fault(&'a FitEntry),
    /// The load that repeats a busy minute.
    Load(&'a Peak),
}

impl Acts<'_> {
    fn function(self) -> String {
        match self {
            Self::Fault(entry) => entry.id(),
            Self::Load(_) => load::LOAD.to_string(),
        }
    }
}

/// What the generator reads: which faults fit, what the lake knows, and what
/// the alerts and the incidents in it say.
struct Read<'a> {
    table: &'a FitTable,
    knowledge: &'a Knowledge,
    seen: &'a [Seen<'a>],
}

/// One fault or load on one target that a rule fired for, before its draft.
struct Ranked<'a> {
    target: &'a Target,
    acts: Acts<'a>,
    why: Vec<Fired>,
}

impl Ranked<'_> {
    fn rank(&self) -> usize {
        self.why.first().map_or(usize::MAX, Fired::rank)
    }

    /// The id of the candidate.
    fn id(&self) -> String {
        candidate_id(self.target, self.acts)
    }
}

/// The id of the candidate of `acts` on `target`: a digest, so it holds no
/// text from outside.
fn candidate_id(target: &Target, acts: Acts<'_>) -> String {
    let named = serde_json::json!([target.id, target.environment, acts.function()]).to_string();
    format!("cand-{}", &tumult_lake::definition_hash(&named)[..16])
}

/// Why there is no draft of a candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDrafted {
    /// No fault on a target the caller sees has this id, or no rule fires
    /// for it any more.
    NoSuchCandidate,
    /// The candidate gives no draft with these values. The reason.
    Refused(Refusal),
}

/// The candidates for `targets` from the faults of `table`, by what
/// `knowledge` says, with drafts checked against `plugins`: at most
/// `limit`, the most urgent first.
///
/// Every fault a rule fires for is ranked first; drafts are built in that
/// order until `limit` candidates are found, so the cost grows with the
/// limit, not with the lake. The same input gives the same output, byte
/// for byte: the targets and the knowledge are sorted first, and nothing
/// reads a clock or a random number.
#[must_use]
pub fn generate(
    targets: &[Target],
    table: &FitTable,
    knowledge: &Knowledge,
    plugins: &DiscoveryReport,
    limit: usize,
) -> Generated {
    let targets = in_order(targets);
    let knowledge = knowledge.clone().sorted();
    let seen = seen_in(table, &knowledge);
    let read = Read {
        table,
        knowledge: &knowledge,
        seen: &seen,
    };
    let mut generated = Generated::default();
    let mut ranked = Vec::new();
    for target in &targets {
        ranked_of(target, &read, &mut ranked, &mut generated);
    }
    ranked.sort_by(|a, b| {
        a.rank()
            .cmp(&b.rank())
            .then_with(|| a.target.id.cmp(&b.target.id))
            .then_with(|| a.acts.function().cmp(&b.acts.function()))
    });
    generated.candidates_total = ranked.len();
    for fault in ranked {
        if generated.candidates.len() >= limit {
            break;
        }
        let id = fault.acts.function();
        match candidate(
            fault.target,
            fault.acts,
            table,
            plugins,
            fault.why,
            &BTreeMap::new(),
        ) {
            Ok(candidate) => generated.candidates.push(candidate),
            Err(reason) => generated
                .not_offered
                .push(not_offered(fault.target, id, reason)),
        }
    }
    generated.not_offered.sort();
    generated.not_offered.truncate(NOT_OFFERED_MAX);
    generated
}

/// The candidate `id` of [`generate`], with `values` set in its fault step.
///
/// # Errors
///
/// Returns [`NotDrafted`] when there is no such candidate, or when it gives
/// no draft with these values.
pub fn draft_of(
    id: &str,
    values: &BTreeMap<String, String>,
    targets: &[Target],
    table: &FitTable,
    knowledge: &Knowledge,
    plugins: &DiscoveryReport,
) -> Result<Candidate, NotDrafted> {
    let targets = in_order(targets);
    let knowledge = knowledge.clone().sorted();
    let seen = seen_in(table, &knowledge);
    let read = Read {
        table,
        knowledge: &knowledge,
        seen: &seen,
    };
    let mut ranked = Vec::new();
    for target in &targets {
        ranked_of(target, &read, &mut ranked, &mut Generated::default());
    }
    let fault = ranked
        .into_iter()
        .find(|fault| fault.id() == id)
        .ok_or(NotDrafted::NoSuchCandidate)?;
    candidate(fault.target, fault.acts, table, plugins, fault.why, values)
        .map_err(NotDrafted::Refused)
}

/// What the alerts and the incidents of `knowledge` lead to: for each symptom on each service,
/// the first test of the table that gives a draft, or why there is none. The
/// drafts pass the checks of those of [`generate`], and have the same ids.
#[must_use]
pub fn from_alerts(
    targets: &[Target],
    table: &FitTable,
    knowledge: &Knowledge,
    plugins: &DiscoveryReport,
) -> AlertSuggestions {
    let targets = in_order(targets);
    let knowledge = knowledge.clone().sorted();
    let seen = seen_in(table, &knowledge);
    let came_of = |one: &Seen<'_>| {
        let is_it = |target: &&Target| {
            target.label == one.service
                && target.environment.as_deref() == Some(one.environment.as_str())
        };
        let its_targets: Vec<&Target> = targets.iter().filter(is_it).collect();
        // The reasons are of this symptom alone, so no other one is read.
        let read = Read {
            table,
            knowledge: &knowledge,
            seen: std::slice::from_ref(one),
        };
        came_of_it(one, &its_targets, &read, plugins)
    };
    let all = seen
        .iter()
        .map(|one| AlertSuggestion::new(one.clone(), came_of(one)))
        .collect();
    AlertSuggestions {
        all,
        symptoms: table.symptoms.clone(),
    }
}

/// What came of the alerts `seen` on `targets`, which are their service.
fn came_of_it(
    seen: &Seen<'_>,
    targets: &[&Target],
    read: &Read<'_>,
    plugins: &DiscoveryReport,
) -> FromAlerts {
    if seen.is_put_away() {
        return FromAlerts::PutAway;
    }
    if seen.is_tested() {
        return FromAlerts::NoTest(tested_since(&seen.alerted));
    }
    if targets.is_empty() {
        return FromAlerts::NoTest(not_known());
    }
    let mut ranked = Vec::new();
    let mut left_out = Generated::default();
    for target in targets {
        ranked_of(target, read, &mut ranked, &mut left_out);
    }
    let not_offered = left_out.not_offered.into_iter();
    let refused = not_offered.map(|not| not.reason).collect();
    match first_test(seen.symptom, &ranked, refused, read.table, plugins) {
        Ok(candidate) => FromAlerts::Suggested(Box::new(candidate)),
        Err(refused) => FromAlerts::NoTest(no_test(seen.symptom, &refused)),
    }
}

/// The first test of `symptom` that is in `ranked` and gives a draft. Else
/// `refused` with why the others give none.
fn first_test(
    symptom: &Symptom,
    ranked: &[Ranked<'_>],
    mut refused: BTreeSet<Refusal>,
    table: &FitTable,
    plugins: &DiscoveryReport,
) -> Result<Candidate, BTreeSet<Refusal>> {
    for test in &symptom.tests {
        for one in ranked {
            if one.acts.function() != test.function {
                continue;
            }
            let why = one.why.clone();
            match candidate(one.target, one.acts, table, plugins, why, &BTreeMap::new()) {
                Ok(candidate) => return Ok(candidate),
                Err(reason) => {
                    refused.insert(reason);
                }
            }
        }
    }
    Err(refused)
}

/// The causes of one incident: the symptoms that a person confirmed, the
/// services it was about, and when it was over. Or what is expected of a
/// service in one environment.
pub(super) struct Confirmed<'a> {
    pub(super) symptoms: &'a [String],
    pub(super) services: &'a [String],
    /// `None`: in every one.
    pub(super) environment: Option<&'a str>,
    pub(super) since_ns: i64,
}

/// The test of each symptom of `confirmed` on each of its services. The
/// drafts are those of [`generate`], with the same ids, and the reasons why
/// there is none are those of [`from_alerts`].
pub(super) fn from_causes(
    targets: &[Target],
    table: &FitTable,
    knowledge: &Knowledge,
    plugins: &DiscoveryReport,
    confirmed: &Confirmed<'_>,
) -> Vec<TestOfCause> {
    let targets = in_order(targets);
    let knowledge = knowledge.clone().sorted();
    let seen = seen_in(table, &knowledge);
    let read = Read {
        table,
        knowledge: &knowledge,
        seen: &seen,
    };
    let of_name = |id: &String| table.symptoms.iter().find(|symptom| symptom.id == *id);
    let symptoms = confirmed.symptoms.iter().filter_map(of_name);
    symptoms
        .flat_map(|symptom| confirmed.services.iter().map(move |on| (symptom, on)))
        .map(|(symptom, service)| {
            let label = crate::sanitise::lake_value(service);
            let is_there = |target: &&Target| {
                let of_it = target.environment.as_deref();
                target.label == label && confirmed.environment.is_none_or(|at| of_it == Some(at))
            };
            let its_own: Vec<&Target> = targets.iter().filter(is_there).collect();
            let tested = tested_at_ns(&knowledge, symptom, &label, confirmed.environment);
            let state = match tested.filter(|at| *at > confirmed.since_ns) {
                Some(at_ns) => TestState::Tested { at_ns },
                None => test_of_cause(symptom, &its_own, &read, plugins),
            };
            TestOfCause {
                service: service.clone(),
                symptom: symptom.id.clone(),
                says: symptom.says.clone(),
                state,
            }
        })
        .collect()
}

/// What to do about `symptom` on `targets`, which are one service, when no
/// run answered it: one test for each environment that gives a draft.
fn test_of_cause(
    symptom: &Symptom,
    targets: &[&Target],
    read: &Read<'_>,
    plugins: &DiscoveryReport,
) -> TestState {
    if targets.is_empty() {
        return TestState::NoTest(not_known());
    }
    let mut by_environment: BTreeMap<Option<&str>, Vec<&Target>> = BTreeMap::new();
    for target in targets {
        let environment = target.environment.as_deref();
        by_environment.entry(environment).or_default().push(target);
    }
    let mut to_make = Vec::new();
    let mut refused = BTreeSet::new();
    for its_own in by_environment.values() {
        let mut ranked = Vec::new();
        let mut reasons = BTreeSet::new();
        for target in its_own {
            let mut left_out = Generated::default();
            ranked_of(target, read, &mut ranked, &mut left_out);
            reasons.extend(reasons_for(symptom, target, read.knowledge, left_out));
        }
        match first_test(symptom, &ranked, reasons, read.table, plugins) {
            Ok(test) => to_make.push(test),
            Err(why) => refused.extend(why),
        }
    }
    if !to_make.is_empty() {
        return TestState::Missing(to_make);
    }
    if targets
        .iter()
        .any(|on| ran_before(symptom, on, read.knowledge))
    {
        return TestState::RunAgain;
    }
    TestState::NoTest(no_test(symptom, &refused))
}

/// Of the reasons `left_out` of `target`, those that are about `symptom`. A
/// load with no traffic to repeat has one only when an alert asks for it, so
/// this adds it.
fn reasons_for(
    symptom: &Symptom,
    target: &Target,
    knowledge: &Knowledge,
    left_out: Generated,
) -> BTreeSet<Refusal> {
    let of_no_fault = left_out.not_offered.into_iter();
    let mut reasons: BTreeSet<Refusal> = of_no_fault
        .filter(|not| not.function.is_empty())
        .map(|not| not.reason)
        .collect();
    let environment = target.environment.as_deref();
    let asks_for_a_load = symptom.tests.iter().any(|test| test.function == load::LOAD);
    if asks_for_a_load
        && target.classes().contains(&TargetClass::HttpService)
        && busiest_minute(knowledge, &target.label, environment).is_none()
    {
        reasons.insert(no_traffic(target));
    }
    reasons
}

/// Whether a run did a test of `symptom` on `target` and came to a verdict.
fn ran_before(symptom: &Symptom, target: &Target, knowledge: &Knowledge) -> bool {
    let environment = target.environment.as_deref();
    symptom.tests.iter().any(|test| {
        if test.function == load::LOAD {
            return last_load_on(knowledge, &target.label, environment).is_some();
        }
        let facts = Facts::of(knowledge, &target.label, environment, &test.function);
        !facts.runs.is_empty()
    })
}

/// Why no load is offered on `target`.
fn no_traffic(target: &Target) -> Refusal {
    Refusal::yourself(
        format!(
            "the telemetry shows no minute of {} with 60 requests or more, so there is no traffic \
             to repeat",
            target.label
        ),
        "Send the traces of the service to Tumult, or write a load test yourself",
    )
}

/// `targets`, cleaned, sorted and each once.
fn in_order(targets: &[Target]) -> Vec<Target> {
    let mut targets: Vec<Target> = targets.iter().cloned().map(Target::cleaned).collect();
    targets.sort();
    targets.dedup();
    targets
}

/// A fault of `target` that is not offered, for `reason`.
fn not_offered(target: &Target, function: String, reason: Refusal) -> NotOffered {
    NotOffered {
        target: target.id.clone(),
        function,
        reason,
    }
}

/// Add each fault and the load of `target` that a rule fires for to `ranked`, and a
/// target of no known class to the faults not offered.
fn ranked_of<'a>(
    target: &'a Target,
    read: &Read<'a>,
    ranked: &mut Vec<Ranked<'a>>,
    generated: &mut Generated,
) {
    if let Some(reason) = target.uncarried() {
        generated
            .not_offered
            .push(not_offered(target, String::new(), reason));
        return;
    }
    let mut classes = target.classes();
    // A fault on a container that is not known to be its own is not offered,
    // and the reason says so.
    if target.left_out.contains_key(&Property::Container) {
        classes.insert(TargetClass::Container);
    }
    if classes.is_empty() {
        let reason = Refusal::new(
            format!(
                "Tumult does not know what kind of system {} is",
                target.label
            ),
            "Add technology under target in its experiment, such as postgresql",
        );
        generated
            .not_offered
            .push(not_offered(target, String::new(), reason));
        return;
    }
    let environment = target.environment.as_deref();
    let by_alerts = |function: &str| -> Vec<Fired> {
        let of_it = read.seen.iter().filter(|seen| {
            seen.service == target.label
                && Some(seen.environment.as_str()) == environment
                && seen.asks_for(function, &classes)
        });
        of_it.filter_map(alerted_without_test).collect()
    };
    for entry in read.table.faults_for(&classes) {
        let function = entry.id();
        let facts = Facts::of(read.knowledge, &target.label, environment, &function);
        let mut why = by_alerts(&function);
        why.extend(fire(&facts));
        why.sort_by_key(Fired::rank);
        if why.is_empty() {
            continue;
        }
        let acts = Acts::Fault(entry);
        ranked.push(Ranked { target, acts, why });
    }
    if !classes.contains(&TargetClass::HttpService) {
        return;
    }
    let mut why = by_alerts(load::LOAD);
    let Some(peak) = busiest_minute(read.knowledge, &target.label, environment) else {
        if !why.is_empty() {
            let load = load::LOAD.to_string();
            generated
                .not_offered
                .push(not_offered(target, load, no_traffic(target)));
        }
        return;
    };
    why.extend(peak_without_load_test(read.knowledge, peak, environment));
    if !why.is_empty() {
        let acts = Acts::Load(peak);
        ranked.push(Ranked { target, acts, why });
    }
}

/// The candidate of `acts` on `target` with `values` set by a caller, or why
/// it is not offered.
fn candidate(
    target: &Target,
    acts: Acts<'_>,
    table: &FitTable,
    plugins: &DiscoveryReport,
    why: Vec<Fired>,
    values: &BTreeMap<String, String>,
) -> Result<Candidate, Refusal> {
    let Draft {
        experiment,
        fault,
        probe,
        rollback,
        summary,
    } = match acts {
        Acts::Fault(entry) => draft(entry, target, table, plugins, values)?,
        Acts::Load(peak) => load::draft(target, peak, table, plugins, values)?,
    };
    let hypothesis = experiment.description.clone().unwrap_or_default();
    let on_a_service = on_a_service(&experiment, plugins)?;
    let toon = tumult_authoring::encode_experiment(&experiment).map_err(|e| e.to_string())?;
    let environment = target.environment.clone().unwrap_or_default();
    Ok(Candidate {
        id: candidate_id(target, acts),
        summary,
        kind: match acts {
            Acts::Fault(_) => "fault",
            Acts::Load(_) => "load",
        },
        may_set: match acts {
            Acts::Fault(entry) => entry.may_set().cloned().collect(),
            Acts::Load(_) => load::may_set(),
        },
        fits: match acts {
            Acts::Fault(entry) => target
                .classes()
                .intersection(&entry.fits)
                .map(|class| class.as_str())
                .collect(),
            Acts::Load(_) => vec![TargetClass::HttpService.as_str()],
        },
        target: target.id.clone(),
        function: acts.function(),
        proves: Proves {
            hypothesis,
            probe: probe.function.clone(),
        },
        blast_radius: experiment.blast_radius.clone().unwrap_or_default(),
        tier: tier_of(&experiment, &environment, &target.source),
        environment: Known {
            value: environment,
            source: target.source.clone(),
        },
        fault,
        probe,
        rollback,
        why,
        on_a_service,
        draft: toon,
    })
}

/// The tier a run of `experiment` in `environment`, from `source`, gets:
/// `T3` while no admin has bound it, and the tier of its shape once bound.
fn tier_of(experiment: &tumult_core::types::Experiment, environment: &str, source: &str) -> TierOf {
    let bound = classify(&TierInput {
        env: environment.to_string(),
        catalog_matched: false,
        introspection: introspect(experiment),
    });
    TierOf {
        now: "T3".to_string(),
        bound: bound.as_str().to_string(),
        says: format!(
            "A draft is bound to no environment, so its run is T3 until an admin binds it; \
             bound in {environment}, the environment of {source}, its run is {}.",
            bound.as_str()
        ),
    }
}

/// What the judge of a service with no policy file says of every step of
/// `experiment`, probe, fault and rollback, and of the secrets it reads:
/// nothing when it runs them all, each step or secret and the operator entry
/// it needs, and an error when a service never runs one of them.
fn on_a_service(
    experiment: &tumult_core::types::Experiment,
    plugins: &DiscoveryReport,
) -> Result<Option<String>, String> {
    let policy = ToolPolicy::without_file().on_seat(Seat::Service);
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|h| h.probes.iter());
    let guards = experiment.guards.iter().map(|g| &g.probe);
    let steps = probes
        .chain(guards)
        .chain(experiment.method.iter())
        .chain(experiment.rollbacks.iter());
    let mut needs = std::collections::BTreeSet::new();
    for activity in steps {
        match tumult_exec::policy::judge(&policy, plugins, &activity.provider) {
            Verdict::Cleared { .. } => {}
            Verdict::Refused {
                rule: Rule::ClusterWide,
            } => {
                return Err(format!(
                    "the daemon never runs it: {}",
                    Rule::ClusterWide
                        .words()
                        .of(&format!("step '{}'", activity.name))
                ))
            }
            Verdict::Refused { rule } => {
                needs.insert(rule.words().of(&format!("step '{}'", activity.name)));
            }
        }
    }
    let reads = tumult_core::engine::host_read_of(experiment);
    needs.extend(reads.variables.iter().map(|name| {
        format!(
            "the test reads the variable {name}. Ask an admin, who can list it with: tumult tools \
             allow-env {name}"
        )
    }));
    needs.extend(reads.files.iter().map(|path| {
        format!(
            "the test reads the file {path}. Ask an admin, who can list its folder with: tumult \
             tools allow-secret-folder <folder>"
        )
    }));
    if needs.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "on the daemon an admin has to allow this first: {}",
        needs.into_iter().collect::<Vec<_>>().join("; ")
    )))
}
