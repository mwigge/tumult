//! The candidates for a set of targets: each fault that fits a target and
//! that a rule says is worth a run, with where each value of its draft came
//! from, why it is suggested, what it would prove and the tier its run gets.

use std::collections::BTreeMap;

use serde::Serialize;
use tumult_core::tool_policy::{Rule, Seat, ToolPolicy, Verdict};
use tumult_ingest::approvals::{classify, introspect, TierInput};
use tumult_plugin::discovery::DiscoveryReport;

use super::draft::{draft, planned, Draft, SetArgument, Step};
use super::fit::{FitEntry, FitTable, MaySet, TargetClass};
use super::knowledge::{Knowledge, Peak};
use super::load;
use super::rules::{fire, peak_without_load_test, Facts, Fired};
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
    pub reason: String,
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
    Refused(String),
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
    let mut generated = Generated::default();
    let mut ranked = Vec::new();
    for target in &targets {
        ranked_of(target, table, &knowledge, &mut ranked, &mut generated);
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
                .push(not_offered(fault.target, id, &reason)),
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
    let mut ranked = Vec::new();
    for target in &targets {
        ranked_of(
            target,
            table,
            &knowledge,
            &mut ranked,
            &mut Generated::default(),
        );
    }
    let fault = ranked
        .into_iter()
        .find(|fault| fault.id() == id)
        .ok_or(NotDrafted::NoSuchCandidate)?;
    candidate(fault.target, fault.acts, table, plugins, fault.why, values)
        .map_err(NotDrafted::Refused)
}

/// `targets`, cleaned, sorted and each once.
fn in_order(targets: &[Target]) -> Vec<Target> {
    let mut targets: Vec<Target> = targets.iter().cloned().map(Target::cleaned).collect();
    targets.sort();
    targets.dedup();
    targets
}

/// A fault of `target` that is not offered, for `reason`.
fn not_offered(target: &Target, function: String, reason: &str) -> NotOffered {
    NotOffered {
        target: target.id.clone(),
        function,
        reason: reason.to_string(),
    }
}

/// Add each fault and the load of `target` that a rule fires for to `ranked`, and a
/// target of no known class to the faults not offered.
fn ranked_of<'a>(
    target: &'a Target,
    table: &'a FitTable,
    knowledge: &'a Knowledge,
    ranked: &mut Vec<Ranked<'a>>,
    generated: &mut Generated,
) {
    if let Some(reason) = target.uncarried() {
        generated
            .not_offered
            .push(not_offered(target, String::new(), &reason));
        return;
    }
    let classes = target.classes();
    if classes.is_empty() {
        let reason = format!(
            "Tumult does not know what kind of system {} is. Add technology under target in its \
             experiment, such as postgresql",
            target.label
        );
        generated
            .not_offered
            .push(not_offered(target, String::new(), &reason));
        return;
    }
    for entry in table.faults_for(&classes) {
        let why = fire(&Facts::of(
            knowledge,
            &target.label,
            target.environment.as_deref(),
            &entry.id(),
        ));
        if why.is_empty() {
            continue;
        }
        let acts = Acts::Fault(entry);
        ranked.push(Ranked { target, acts, why });
    }
    if !classes.contains(&TargetClass::HttpService) {
        return;
    }
    let environment = target.environment.as_deref();
    if let Some((peak, fired)) = peak_without_load_test(knowledge, &target.label, environment) {
        ranked.push(Ranked {
            target,
            acts: Acts::Load(peak),
            why: vec![fired],
        });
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
) -> Result<Candidate, String> {
    let hypothesis = match acts {
        Acts::Fault(entry) => match planned(entry, values) {
            Some(planned) => format!(
                "{} is healthy again, back within {} seconds of the start of {}, which takes it \
                 down for {} seconds.",
                target.label,
                planned.back_within_s,
                entry.id(),
                planned.down_s
            ),
            None => format!(
                "{} stays healthy while {} acts on it, and is healthy again after.",
                target.label,
                entry.id()
            ),
        },
        Acts::Load(_) => format!(
            "{} answers its busiest minute again, in time and with few errors.",
            target.label
        ),
    };
    let Draft {
        experiment,
        fault,
        probe,
        rollback,
    } = match acts {
        Acts::Fault(entry) => draft(entry, target, table, plugins, &hypothesis, values)?,
        Acts::Load(peak) => load::draft(target, peak, table, plugins, &hypothesis, values)?,
    };
    let on_a_service = on_a_service(&experiment, plugins)?;
    let toon = tumult_authoring::encode_experiment(&experiment).map_err(|e| e.to_string())?;
    let environment = target.environment.clone().unwrap_or_default();
    Ok(Candidate {
        id: candidate_id(target, acts),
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
/// `experiment`, probe, fault and rollback: nothing when it runs them all,
/// each step and the operator entry it needs, and an error when a service
/// never runs one of them.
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
    if needs.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "on the daemon an admin has to allow this first: {}",
        needs.into_iter().collect::<Vec<_>>().join("; ")
    )))
}
