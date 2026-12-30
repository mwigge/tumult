//! Which plan may start with no approval once its test is allowed: a rule of
//! its own, stricter than the tier. The tier says who approves a run. This
//! says whether one that nobody approves is over when it ends.
//!
//! What a step does is not judged here: `tumult_intelligence::agent_policy`
//! knows it from the manifests, and the API hands it to the run queue
//! ([`crate::RunQueue::knows_effects`]). Until then nothing starts alone.
//!
//! Each reason names a place of the plan and no value: it goes to a page.

use std::sync::Arc;

use tumult_core::runner::ActivityExecutor;
use tumult_core::tool_policy::Place;
use tumult_core::types::{Activity, ActivityType, Experiment, Provider};

use crate::runs::Tools;

/// What a step does to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    NoFault,
    /// A fault that is over without an undo.
    Ends,
    /// A fault that stays until something undoes it.
    Stays,
}

/// What an action of the method does besides a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Any other step: it counts as one of the faults of the test.
    Counts,
    /// It only waits.
    Waits,
    /// It undoes the fault of the method step `fault`, an earlier one.
    /// `in_rollbacks` is whether a rollback undoes that fault too: when a
    /// run stops early, only the rollbacks run.
    Undoes { fault: usize, in_rollbacks: bool },
}

/// What is known of the step at `place`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepEffect {
    pub place: Place,
    /// What it does there. A rollback that undoes a fault is none.
    pub effect: Effect,
    /// What it would do in the method.
    pub in_the_method: Effect,
    /// A rollback that undoes a fault: it does more than look or wait.
    pub undoes: bool,
    /// Whether a manifest has its function. No one knows what a program does.
    pub is_known: bool,
    /// What it does besides a fault, when it is a step of the method.
    pub part: Part,
}

/// What each step of a plan does, the load left out.
pub type EffectsOf = Arc<dyn Fn(&Experiment) -> Vec<StepEffect> + Send + Sync>;

/// What the plan alone does not tell.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// What each step does; `None` when nobody can tell.
    pub steps: Option<Vec<StepEffect>>,
    /// The tools of the plan with their digests; `None` when they can not be
    /// known.
    pub tools: Option<Tools>,
}

impl Known {
    /// What `executor`, which runs the steps, and `effects` know of `plan`.
    #[must_use]
    pub fn of(
        executor: &dyn ActivityExecutor,
        effects: Option<&EffectsOf>,
        plan: &Experiment,
    ) -> Self {
        Self {
            steps: effects.map(|effects| effects(plan)),
            tools: executor.tools_of(plan).ok(),
        }
    }

    /// Whether nothing in `plan` acts, whatever its steps say of themselves.
    #[must_use]
    pub fn only_measures(&self, plan: &Experiment) -> bool {
        plan.only_measures() && self.not_as_labelled(plan).is_empty()
    }

    /// Each step of `plan` that says it is a probe and acts, or that nobody
    /// can tell of.
    fn not_as_labelled(&self, plan: &Experiment) -> Vec<String> {
        let Some(steps) = &self.steps else {
            return vec!["nobody can tell what its steps do on this server".into()];
        };
        steps
            .iter()
            .filter(|step| step.effect != Effect::NoFault && says_it_is_a_probe(step.place, plan))
            .map(|step| {
                format!(
                    "the {} says that it is a probe, and its function acts. Write activity_type: \
                     action for it",
                    step.place
                )
            })
            .collect()
    }

    /// Why an admin can not allow `plan` in `env`, each with what to change:
    /// the plan says something that is not so. Empty when they can.
    #[must_use]
    pub fn not_as_it_says(&self, plan: &Experiment, env: &str) -> Vec<String> {
        let mut found = Vec::new();
        if plan.is_for_another_environment(env) {
            found.push(format!(
                "the plan names another environment under target than {env:?}. Use the one that \
                 it names, or write a plan for {env:?}"
            ));
        }
        found.extend(self.not_as_labelled(plan));
        found
    }

    /// Why a run of `plan`, which does more than measure, may not start with
    /// no approval, each with what to change; else how its fault ends.
    pub(crate) fn how_it_ends(&self, plan: &Experiment) -> Result<Ending, Vec<String>> {
        let steps = self.steps.as_deref().unwrap_or_default();
        let faults: Vec<&StepEffect> = steps
            .iter()
            .filter(|step| matches!(step.place, Place::Method(_)) && step.effect != Effect::NoFault)
            .collect();
        let rollbacks = || {
            steps
                .iter()
                .filter(|s| matches!(s.place, Place::Rollback(_)))
        };
        let undone = rollbacks().any(|step| step.undoes);
        let stays = faults.iter().find(|step| step.effect == Effect::Stays);
        let counted = self.without_waits_and_undos(plan);

        let mut stops = Vec::new();
        if let Some(fault) = stays.filter(|_| !undone) {
            stops.push(format!(
                "the fault of the {} stays, and no rollback undoes it. Add the action that does \
                 under rollbacks: a probe and a step of tumult-hold undo nothing",
                fault.place
            ));
        } else if plan.rollbacks.is_empty() && counted.method.iter().any(is_an_action) {
            stops.push(
                "it has no rollbacks. Add one: when its fault ends by itself, a step of \
                 tumult-hold is enough"
                    .into(),
            );
        }
        if stops.is_empty() {
            stops.extend(self.not_undone_too());
        }
        for step in rollbacks() {
            let fault = step.effect != Effect::NoFault;
            let for_nothing = faults.is_empty() && step.in_the_method != Effect::NoFault;
            if fault || for_nothing {
                stops.push(format!(
                    "the {} acts, and undoes no fault of the method. Move a fault to the method",
                    step.place
                ));
            }
        }
        for step in steps
            .iter()
            .filter(|step| stands_around_the_method(step.place))
        {
            if step.effect != Effect::NoFault || !step.is_known {
                stops.push(format!(
                    "the {} is no probe of a tool of Tumult, so it may act around the method. Use \
                     such a probe there",
                    step.place
                ));
            }
        }
        let faults_at = faults.iter().map(|step| step.place);
        let actions_at = plan.method.iter().enumerate();
        let actions_at =
            actions_at.filter(|(at, step)| is_an_action(step) && self.part_of(*at) == Part::Counts);
        let actions_at = actions_at.map(|(at, _)| Place::Method(at));
        if let Some(places) = more_than_one_kind(faults_at, plan) {
            stops.push(format!(
                "it has more than one kind of fault, in {places}. Write one test for each"
            ));
        } else if crate::approvals::introspect(&counted).fault_kinds > 1 {
            // An action that is no undo of an earlier fault counts, whatever
            // it does.
            let places = more_than_one_kind(actions_at, plan).unwrap_or_default();
            stops.push(format!(
                "its method has more than one kind of action, in {places}. Put the one that \
                 undoes the fault under rollbacks. Tumult knows an undo in the method only when it \
                 comes after its fault, for the same target, and neither runs in the background"
            ));
        }
        if !stops.is_empty() {
            return Err(stops);
        }
        Ok(match (faults.is_empty(), stays) {
            (true, _) => Ending::NoFault,
            (false, None) => Ending::ByItself,
            (false, Some(_)) => Ending::Undone,
        })
    }
}

impl Known {
    /// What the action at `at` of the method does besides a fault.
    fn part_of(&self, at: usize) -> Part {
        let steps = self.steps.as_deref().unwrap_or_default();
        steps
            .iter()
            .find(|step| step.place == Place::Method(at))
            .map_or(Part::Counts, |step| step.part)
    }

    /// `plan` with only the steps of its method that count as its fault: no
    /// step that waits or undoes an earlier one.
    pub(crate) fn without_waits_and_undos(&self, plan: &Experiment) -> Experiment {
        let mut counted = plan.clone();
        let mut at = 0..;
        counted
            .method
            .retain(|_| at.next().is_some_and(|at| self.part_of(at) == Part::Counts));
        counted
    }

    /// Why an undo in the method is not enough, each with what to change:
    /// one that no rollback has too, and a fault that stays next to it.
    /// Empty for a plan with no undo in its method.
    fn not_undone_too(&self) -> Vec<String> {
        let steps = self.steps.as_deref().unwrap_or_default();
        let undos: Vec<(Place, usize, bool)> = steps
            .iter()
            .filter_map(|step| match step.part {
                Part::Undoes {
                    fault,
                    in_rollbacks,
                } => Some((step.place, fault, in_rollbacks)),
                Part::Counts | Part::Waits => None,
            })
            .collect();
        if undos.is_empty() {
            return Vec::new();
        }
        let only_there = undos.iter().filter(|(_, _, in_rollbacks)| !in_rollbacks);
        let only_there = only_there.map(|(undo, fault, _)| {
            format!(
                "the {undo} undoes the fault of the {}, and no rollback does the same. When a run \
                 stops early only its rollbacks run, so add that action under rollbacks too",
                Place::Method(*fault)
            )
        });
        let left = steps.iter().filter(|step| {
            step.effect == Effect::Stays
                && matches!(step.place, Place::Method(at)
                    if !undos.iter().any(|(_, fault, _)| *fault == at))
        });
        let left = left.map(|step| {
            format!(
                "the fault of the {} is not undone in the method, and another one is. Undo each \
                 fault there, or undo all of them only under rollbacks",
                step.place
            )
        });
        only_there.chain(left).collect()
    }
}

/// How the fault of a plan that starts alone ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    NoFault,
    ByItself,
    Undone,
}

impl Ending {
    #[must_use]
    pub fn in_words(self) -> &'static str {
        match self {
            Self::NoFault => "the test has no fault that stays or reaches another system",
            Self::ByItself => "the fault of the test ends by itself",
            Self::Undone => "the test undoes its fault",
        }
    }
}

fn is_an_action(step: &Activity) -> bool {
    step.activity_type == ActivityType::Action
}

fn stands_around_the_method(place: Place) -> bool {
    matches!(
        place,
        Place::SteadyStateProbe(_) | Place::Guard(_) | Place::Control(_)
    )
}

/// Whether the step at `place` says that it only looks. A control says
/// nothing of the kind.
fn says_it_is_a_probe(place: Place, plan: &Experiment) -> bool {
    let step = match place {
        Place::Method(at) => plan.method.get(at),
        Place::Rollback(at) => plan.rollbacks.get(at),
        Place::SteadyStateProbe(at) => {
            let hypothesis = plan.steady_state_hypothesis.as_ref();
            hypothesis.and_then(|hypothesis| hypothesis.probes.get(at))
        }
        Place::Guard(at) => plan.guards.get(at).map(|guard| &guard.probe),
        Place::Control(_) | Place::Load => None,
    };
    step.is_some_and(|step| step.activity_type == ActivityType::Probe)
}

/// The first step of each kind of `actions`, when they are more than one kind.
fn more_than_one_kind(actions: impl Iterator<Item = Place>, plan: &Experiment) -> Option<String> {
    let mut seen = std::collections::BTreeSet::new();
    let provider = |place| match place {
        Place::Method(at) => plan.method.get(at).map(|step| &step.provider),
        _ => None,
    };
    let first_of_each: Vec<String> = actions
        .filter(|place| seen.insert(provider(*place).map(kind_of)))
        .map(|place| place.to_string())
        .collect();
    (first_of_each.len() > 1).then(|| first_of_each.join(", "))
}

/// What makes two faults one kind: the same function, for a program the same
/// arguments, and for `run_tool` the same tool on the other host.
fn kind_of(provider: &Provider) -> Vec<String> {
    match provider {
        Provider::Native {
            plugin,
            function,
            arguments,
        }
        | Provider::Script {
            plugin,
            function,
            arguments,
            ..
        } => {
            let mut kind = vec![plugin.clone(), function.clone()];
            if plugin == "tumult-ssh" && function == "run_tool" {
                let inner = ["plugin", "function"].map(|name| arguments.get(name));
                kind.extend(inner.into_iter().flatten().map(ToString::to_string));
            }
            kind
        }
        Provider::Process {
            path, arguments, ..
        } => std::iter::once(path).chain(arguments).cloned().collect(),
    }
}

/// The rule on plans whose steps do what the test says. What the shipped
/// files and the real manifests give is in
/// `tumult-intelligence/tests/starts_alone.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use Effect::{Ends, NoFault, Stays};

    fn native(plugin: &str, arguments: serde_json::Value) -> Activity {
        serde_json::from_value(serde_json::json!({
            "name": "s", "activity_type": "action",
            "provider": {"type": "native", "plugin": plugin, "function": "run_tool",
                         "arguments": arguments},
        }))
        .unwrap()
    }

    /// A plan with `faults` steps of one kind in its method and `rollbacks`
    /// rollbacks, each an action.
    fn plan(faults: usize, rollbacks: usize) -> Experiment {
        Experiment {
            method: vec![Activity::default(); faults],
            rollbacks: vec![Activity::default(); rollbacks],
            ..Experiment::default()
        }
    }

    fn step(place: Place, effect: Effect) -> StepEffect {
        StepEffect {
            place,
            effect,
            in_the_method: effect,
            undoes: false,
            is_known: true,
            part: Part::Counts,
        }
    }

    /// A rollback that undoes a fault, and that would be one in the method.
    fn undo(at: usize) -> StepEffect {
        StepEffect {
            in_the_method: Stays,
            undoes: true,
            ..step(Place::Rollback(at), NoFault)
        }
    }

    /// How `plan` ends when its steps do `steps`, or what stops it.
    fn ends(plan: &Experiment, steps: &[StepEffect]) -> Result<Ending, String> {
        let known = Known {
            steps: Some(steps.to_vec()),
            tools: None,
        };
        known.how_it_ends(plan).map_err(|stops| stops.join("; "))
    }

    #[track_caller]
    fn assert_stops(plan: &Experiment, steps: &[StepEffect], why: &str) {
        let said = ends(plan, steps).unwrap_err();
        assert!(said.contains(why), "{why}: {said}");
        assert_eq!(said.matches("; ").count(), 0, "one reason: {said}");
    }

    #[test]
    fn a_fault_that_stays_needs_an_undo_and_one_that_ends_needs_any_rollback() {
        let method = Place::Method(0);
        let rest = step(Place::Rollback(0), NoFault);
        for (steps, ending) in [
            ([step(method, Stays), undo(0)], Ending::Undone),
            ([step(method, Ends), rest], Ending::ByItself),
            ([step(method, NoFault), rest], Ending::NoFault),
        ] {
            assert_eq!(ends(&plan(1, 1), &steps), Ok(ending));
        }
        assert_stops(
            &plan(1, 1),
            &[step(method, Stays), rest],
            "the fault of the method step 1 stays",
        );
        assert_stops(&plan(1, 0), &[step(method, Ends)], "it has no rollbacks");
        // A plan that has no action in its method needs none.
        assert_eq!(ends(&plan(0, 0), &[]), Ok(Ending::NoFault));
        let mut looks = plan(1, 0);
        looks.method[0].activity_type = ActivityType::Probe;
        assert_eq!(ends(&looks, &[step(method, NoFault)]), Ok(Ending::NoFault));
        // The words of each differ.
        let words = [Ending::NoFault, Ending::ByItself, Ending::Undone].map(Ending::in_words);
        assert_eq!(std::collections::BTreeSet::from(words).len(), 3);
    }

    #[test]
    fn a_rollback_that_is_a_fault_or_that_has_none_to_undo_stops_it() {
        let fault = step(Place::Method(0), Stays);
        let bad = step(Place::Rollback(1), Ends);
        assert_stops(&plan(1, 2), &[fault, undo(0), bad], "the rollback 2 acts");
        assert_stops(&plan(0, 1), &[undo(0)], "the rollback 1 acts");
        // One that only cleans up is no fault anywhere.
        let harmless = step(Place::Rollback(0), NoFault);
        assert_eq!(ends(&plan(0, 1), &[harmless]), Ok(Ending::NoFault));
    }

    #[test]
    fn a_step_around_the_method_has_to_be_known_as_harmless() {
        let fault = [step(Place::Method(0), Stays), undo(0)];
        for place in [
            Place::SteadyStateProbe(0),
            Place::Guard(0),
            Place::Control(0),
        ] {
            let with = |around| [fault[0], fault[1], around];
            let harmless = step(place, NoFault);
            assert_eq!(ends(&plan(1, 1), &with(harmless)), Ok(Ending::Undone));
            let unknown = StepEffect {
                is_known: false,
                ..harmless
            };
            let words = format!("the {place} is no probe");
            assert_stops(&plan(1, 1), &with(unknown), &words);
            assert_stops(&plan(1, 1), &with(step(place, Ends)), &words);
        }
        // What a program of the method does is what its step says.
        let program = StepEffect {
            is_known: false,
            ..fault[0]
        };
        assert_eq!(ends(&plan(1, 1), &[program, undo(0)]), Ok(Ending::Undone));
    }

    #[test]
    fn two_kinds_of_fault_stop_it_and_the_same_one_twice_does_not() {
        let steps = [
            step(Place::Method(0), Stays),
            step(Place::Method(1), Stays),
            undo(0),
        ];
        assert_eq!(ends(&plan(2, 1), &steps), Ok(Ending::Undone));
        let of = |one: Activity, other: Activity| Experiment {
            method: vec![one, other],
            ..plan(0, 1)
        };
        let tool = |name| {
            native(
                "tumult-ssh",
                serde_json::json!({"plugin": "p", "function": name}),
            )
        };
        let same = of(tool("a"), tool("a"));
        assert_eq!(ends(&same, &steps), Ok(Ending::Undone));
        let kinds = "more than one kind of fault, in method step 1, method step 2";
        assert_stops(&of(tool("a"), tool("b")), &steps, kinds);
        // The arguments of any other function do not make another kind.
        let other = |name| native("own", serde_json::json!({"plugin": "p", "function": name}));
        assert_eq!(
            ends(&of(other("a"), other("b")), &steps),
            Ok(Ending::Undone)
        );
        assert_stops(&of(other("a"), tool("a")), &steps, kinds);
        // The second one undoes the first, and the tier counts it.
        let undone_there = [
            step(Place::Method(0), Ends),
            step(Place::Method(1), NoFault),
        ];
        assert_stops(
            &of(other("a"), native("another", serde_json::json!({}))),
            &undone_there,
            "more than one kind of action, in method step 1, method step 2",
        );
    }

    /// A step of the method that undoes the step `fault`.
    fn undo_there(at: usize, fault: usize, in_rollbacks: bool) -> StepEffect {
        let part = Part::Undoes {
            fault,
            in_rollbacks,
        };
        StepEffect {
            part,
            ..step(Place::Method(at), NoFault)
        }
    }

    /// A plan whose method has `steps` actions, each of another kind.
    fn of_kinds(steps: usize, rollbacks: usize) -> Experiment {
        let kinds = (0..steps).map(|at| native(&format!("own-{at}"), serde_json::json!({})));
        Experiment {
            method: kinds.collect(),
            ..plan(0, rollbacks)
        }
    }

    #[test]
    fn an_undo_in_the_method_is_no_other_kind_once_the_rollbacks_have_it_too() {
        let fault = step(Place::Method(0), Stays);
        let there = |in_rollbacks| undo_there(1, 0, in_rollbacks);
        let two = of_kinds(2, 1);
        let ended = ends(&two, &[fault, there(true), undo(0)]);
        assert_eq!(ended, Ok(Ending::Undone));
        let too = "the method step 2 undoes the fault of the method step 1, and no rollback does \
                   the same";
        assert_stops(&two, &[fault, there(false), undo(0)], too);
        // What nothing undoes when the run stops early has the older reason.
        let rest = step(Place::Rollback(0), NoFault);
        let stays = "the fault of the method step 1 stays, and no rollback undoes it";
        assert_stops(&two, &[fault, there(false), rest], stays);
        // A fault that is over by itself, or that reaches nothing, too.
        for effect in [Ends, NoFault] {
            let fault = step(Place::Method(0), effect);
            assert_stops(&two, &[fault, there(false), rest], too);
        }
        // Another action next to them is another kind.
        let other = step(Place::Method(2), NoFault);
        let steps = [fault, there(true), other, undo(0)];
        let kinds = "more than one kind of action, in method step 1, method step 3";
        assert_stops(&of_kinds(3, 1), &steps, kinds);
    }

    #[test]
    fn a_method_that_undoes_one_fault_undoes_each_that_stays() {
        let of = |second: Effect, undone: usize| {
            let steps = [
                step(Place::Method(0), Stays),
                step(Place::Method(1), second),
                undo_there(2, undone, true),
                undo(0),
            ];
            let mut plan = plan(3, 1);
            plan.method[2] = native("the-undo", serde_json::json!({}));
            ends(&plan, &steps)
        };
        for (undone, left) in [(0, 2), (1, 1)] {
            let said = of(Stays, undone).unwrap_err();
            let why = format!("the fault of the method step {left} is not undone in the method");
            assert!(said.starts_with(&why), "{said}");
        }
        assert_eq!(of(Ends, 0), Ok(Ending::Undone));
        assert_eq!(of(NoFault, 0), Ok(Ending::Undone));
    }

    #[test]
    fn a_step_that_only_waits_counts_for_nothing() {
        let waits = |at| StepEffect {
            part: Part::Waits,
            ..step(Place::Method(at), NoFault)
        };
        assert_eq!(
            ends(&of_kinds(2, 0), &[waits(0), waits(1)]),
            Ok(Ending::NoFault)
        );
        let steps = [step(Place::Method(0), Stays), waits(1), undo(0)];
        assert_eq!(ends(&of_kinds(2, 1), &steps), Ok(Ending::Undone));
        let steps = [step(Place::Method(0), Ends), waits(1)];
        assert_stops(&of_kinds(2, 0), &steps, "it has no rollbacks");
    }

    #[test]
    fn a_probe_that_acts_is_named_wherever_it_stands() {
        let mut plan = plan(1, 1);
        plan.method[0].activity_type = ActivityType::Probe;
        plan.rollbacks[0].activity_type = ActivityType::Probe;
        let probe = plan.method[0].clone();
        plan.guards =
            vec![
                serde_json::from_value(serde_json::json!({"name": "g", "probe": probe.clone()}))
                    .unwrap(),
            ];
        plan.steady_state_hypothesis = Some(tumult_core::types::Hypothesis {
            title: "h".into(),
            probes: vec![probe],
        });
        let places = [
            Place::Method(0),
            Place::Rollback(0),
            Place::SteadyStateProbe(0),
            Place::Guard(0),
        ];
        let known = |effect| Known {
            steps: Some(places.map(|place| step(place, effect)).to_vec()),
            tools: None,
        };
        let named = known(Ends).not_as_it_says(&plan, "dev");
        assert_eq!(named.len(), 4, "{named:?}");
        assert!(!known(Ends).only_measures(&plan));
        assert!(known(NoFault).only_measures(&plan));
        assert!(known(NoFault).not_as_it_says(&plan, "dev").is_empty());
        // An action says that it acts.
        plan.method[0].activity_type = ActivityType::Action;
        assert_eq!(known(Ends).not_as_it_says(&plan, "dev").len(), 3);
        assert!(!known(NoFault).only_measures(&plan));
    }
}
