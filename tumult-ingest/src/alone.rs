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

        let mut stops = Vec::new();
        if let Some(fault) = stays.filter(|_| !undone) {
            stops.push(format!(
                "the fault of the {} stays, and no rollback undoes it. Add the action that does \
                 under rollbacks: a probe and a step of tumult-hold undo nothing",
                fault.place
            ));
        } else if plan.rollbacks.is_empty() && plan.method.iter().any(is_an_action) {
            stops.push(
                "it has no rollbacks. Add one: when its fault ends by itself, a step of \
                 tumult-hold is enough"
                    .into(),
            );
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
        let actions_at = actions_at.filter(|(_, step)| is_an_action(step));
        let actions_at = actions_at.map(|(at, _)| Place::Method(at));
        if let Some(places) = more_than_one_kind(faults_at, plan) {
            stops.push(format!(
                "it has more than one kind of fault, in {places}. Write one test for each"
            ));
        } else if crate::approvals::introspect(plan).fault_kinds > 1 {
            // The tier counts each action of the method, also one that undoes.
            let places = more_than_one_kind(actions_at, plan).unwrap_or_default();
            stops.push(format!(
                "its method has more than one kind of action, in {places}. Put the one that \
                 undoes the fault under rollbacks"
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
