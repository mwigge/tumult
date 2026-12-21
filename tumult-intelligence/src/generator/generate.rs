//! The candidates for a set of targets: each fault that fits a target and
//! that a rule says is worth a run, with where each value of its draft came
//! from, why it is suggested, what it would prove and the tier its run gets.

use serde::Serialize;
use tumult_core::tool_policy::{Rule, Seat, ToolPolicy, Verdict};
use tumult_ingest::approvals::{classify, introspect, TierInput};
use tumult_plugin::discovery::DiscoveryReport;

use super::draft::{draft, Draft, SetArgument, Step};
use super::fit::{FitEntry, FitTable};
use super::knowledge::Knowledge;
use super::rules::{fire, Facts, Fired};
use super::target::Target;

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

/// One suggested fault on one target, with its draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// The id of the target node.
    pub target: String,
    /// `plugin::function` of the fault.
    pub function: String,
    /// The fault step: the arguments it sets and where each came from.
    pub fault: Step,
    /// The probe of the steady state, before and after the fault.
    pub probe: Step,
    /// The undo of the fault, when the function has one.
    pub rollback: Option<Step>,
    /// Each rule that fired, the most urgent first.
    pub why: Vec<Fired>,
    pub proves: Proves,
    pub blast_radius: String,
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

/// The candidates, the most urgent first, and the faults not offered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Generated {
    pub candidates: Vec<Candidate>,
    pub not_offered: Vec<NotOffered>,
}

/// The candidates for `targets` from the faults of `table`, by what
/// `knowledge` says, with drafts checked against `plugins`.
///
/// The same input gives the same output, byte for byte: the targets and
/// the knowledge are sorted first, and nothing reads a clock or a random
/// number.
#[must_use]
pub fn generate(
    targets: &[Target],
    table: &FitTable,
    knowledge: &Knowledge,
    plugins: &DiscoveryReport,
) -> Generated {
    let mut targets = targets.to_vec();
    targets.sort();
    targets.dedup();
    let knowledge = knowledge.clone().sorted();
    let mut generated = Generated::default();
    for target in &targets {
        candidates_of(target, table, &knowledge, plugins, &mut generated);
    }
    generated.candidates.sort_by(|a, b| {
        let rank = |c: &Candidate| c.why.first().map_or(usize::MAX, Fired::rank);
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.target.cmp(&b.target))
            .then_with(|| a.function.cmp(&b.function))
    });
    generated.not_offered.sort();
    generated
}

/// Add the candidates of `target` to `generated`.
fn candidates_of(
    target: &Target,
    table: &FitTable,
    knowledge: &Knowledge,
    plugins: &DiscoveryReport,
    generated: &mut Generated,
) {
    let classes = target.classes();
    let not_offered = |function: String, reason: String| NotOffered {
        target: target.id.clone(),
        function,
        reason,
    };
    if classes.is_empty() {
        generated.not_offered.push(not_offered(
            String::new(),
            format!(
                "{} is of no class of target that the fit table knows",
                target.label
            ),
        ));
        return;
    }
    for entry in table.faults_for(&classes) {
        let id = entry.id();
        let why = fire(&Facts::of(knowledge, &target.label, &id));
        if why.is_empty() {
            continue;
        }
        match candidate(target, entry, table, plugins, why) {
            Ok(candidate) => generated.candidates.push(candidate),
            Err(reason) => generated.not_offered.push(not_offered(id, reason)),
        }
    }
}

/// The candidate of `entry` on `target`, or why it is not offered.
fn candidate(
    target: &Target,
    entry: &FitEntry,
    table: &FitTable,
    plugins: &DiscoveryReport,
    why: Vec<Fired>,
) -> Result<Candidate, String> {
    let on_a_service = on_a_service(entry, target, plugins)?;
    let hypothesis = format!(
        "{} stays healthy while {} acts on it, and is healthy again after.",
        target.label,
        entry.id()
    );
    let Draft {
        experiment,
        fault,
        probe,
        rollback,
    } = draft(entry, target, table, plugins, &hypothesis)?;
    let toon = tumult_authoring::encode_experiment(&experiment).map_err(|e| e.to_string())?;
    let environment = target.environment.clone().unwrap_or_default();
    Ok(Candidate {
        target: target.id.clone(),
        function: entry.id(),
        proves: Proves {
            hypothesis,
            probe: probe.function.clone(),
        },
        blast_radius: experiment.blast_radius.clone().unwrap_or_default(),
        tier: tier_of(&experiment, &environment),
        fault,
        probe,
        rollback,
        why,
        on_a_service,
        draft: toon,
    })
}

/// The tier a run of `experiment` in `environment` gets: `T3` while no
/// admin has bound it, and the tier of its shape once bound.
fn tier_of(experiment: &tumult_core::types::Experiment, environment: &str) -> TierOf {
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
             bound in {environment}, its run is {}.",
            bound.as_str()
        ),
    }
}

/// What the judge of a service with no policy file says of the fault step:
/// nothing when it runs it, the rule when it needs an operator entry, and
/// an error when a service never runs it.
fn on_a_service(
    entry: &FitEntry,
    target: &Target,
    plugins: &DiscoveryReport,
) -> Result<Option<String>, String> {
    let arguments = super::draft::aim(entry, target)?;
    let step = super::draft::fault_provider(entry, &arguments);
    let policy = ToolPolicy::without_file().on_seat(Seat::Service);
    match tumult_exec::policy::judge(&policy, plugins, &step) {
        Verdict::Cleared { .. } => Ok(None),
        Verdict::Refused {
            rule: Rule::ClusterWide,
        } => Err(format!("a service never runs it: {}", Rule::ClusterWide)),
        Verdict::Refused { rule } => Ok(Some(format!("needs an operator entry: {rule}"))),
    }
}
