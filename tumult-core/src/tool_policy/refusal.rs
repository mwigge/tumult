//! Why the tool policy refuses a plan, as a structure: the place of each
//! refused step and the rule. It holds no value of the plan, so a caller
//! text is made from it and the experiment as written, never by editing a
//! text that held a filled-in value.

use crate::types::Experiment;

use super::{AdminEntry, Rule};

/// How an admin allows one exact `process` step.
pub const HOW_TO_ALLOW: &str =
    "An admin allows one exact process step with: tumult tools allow-step <experiment file> <activity name>";

/// How an admin lets HTTP steps reach one host.
pub const HOW_TO_ALLOW_HOST: &str =
    "An admin allows HTTP steps to one host with: tumult tools allow-host <host>";

/// The rule of [`PlanRefusal::NotTaken`] in [`PlanRefusal::lines_in`].
pub const NOT_TAKEN: &str = "tool.not_ready";

/// Where a provider stands in the plan of an experiment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The step at this index of the method.
    Method(usize),
    /// The step at this index of the rollbacks.
    Rollback(usize),
    /// The probe at this index of the steady-state hypothesis.
    SteadyStateProbe(usize),
    /// The guard at this index.
    Guard(usize),
    /// The control at this index.
    Control(usize),
    /// The declared load.
    Load,
}

/// Each argument of a `process` step of `written` by the name an approval
/// binds its file under ([`Place::file_argument`]), in the words of the
/// experiment as written: a value that is filled in is not named.
#[must_use]
pub fn file_arguments(written: &Experiment) -> std::collections::BTreeMap<String, String> {
    let mut named = std::collections::BTreeMap::new();
    for (place, provider) in Place::providers_of(written) {
        let crate::types::Provider::Process { arguments, .. } = provider else {
            continue;
        };
        for (at, argument) in arguments.iter().enumerate() {
            let owner = place.owner_in(written);
            let words = format!("the file of the argument '{argument}' of {owner}");
            named.insert(place.file_argument(at), words);
        }
    }
    named
}

impl Place {
    /// The name under which an approval binds the file that the argument at
    /// the index `at` of the `process` step here names.
    #[must_use]
    pub fn file_argument(self, at: usize) -> String {
        format!("file {} of {self}", at + 1)
    }

    /// Every provider of `experiment` in the order a check reports them:
    /// the method, the rollbacks and the probes of the steady state, then
    /// the guards and the controls. The load is not one of them.
    #[must_use]
    pub fn providers_of(experiment: &Experiment) -> Vec<(Self, &crate::types::Provider)> {
        // Each field is named, with no `..`: a new one does not compile until
        // someone says here whether it holds a step.
        let Experiment {
            method,
            rollbacks,
            steady_state_hypothesis,
            guards,
            controls,
            load: _,
            version: _,
            title: _,
            description: _,
            tags: _,
            kind: _,
            target: _,
            nfr: _,
            rto_target_s: _,
            rpo_target_s: _,
            recovery: _,
            configuration: _,
            secrets: _,
            blast_radius: _,
            max_concurrent_faults: _,
            rollbacks_only_after_method: _,
            estimate: _,
            baseline: _,
            regulatory: _,
        } = experiment;
        let method = method
            .iter()
            .enumerate()
            .map(|(at, a)| (Self::Method(at), &a.provider));
        let rollbacks = rollbacks
            .iter()
            .enumerate()
            .map(|(at, a)| (Self::Rollback(at), &a.provider));
        let probes = steady_state_hypothesis
            .iter()
            .flat_map(|h| &h.probes)
            .enumerate()
            .map(|(at, a)| (Self::SteadyStateProbe(at), &a.provider));
        let guards = guards
            .iter()
            .enumerate()
            .map(|(at, g)| (Self::Guard(at), &g.probe.provider));
        let controls = controls
            .iter()
            .enumerate()
            .map(|(at, c)| (Self::Control(at), &c.provider));
        method
            .chain(rollbacks)
            .chain(probes)
            .chain(guards)
            .chain(controls)
            .collect()
    }

    /// The provider at this place, named as `experiment` names it, such as
    /// `activity 'name'`. A place `experiment` does not have is named by
    /// its position.
    #[must_use]
    pub fn owner_in(self, experiment: &Experiment) -> String {
        let name = match self {
            Self::Method(at) => experiment.method.get(at).map(|a| ("activity", &a.name)),
            Self::Rollback(at) => experiment.rollbacks.get(at).map(|a| ("activity", &a.name)),
            Self::SteadyStateProbe(at) => experiment
                .steady_state_hypothesis
                .as_ref()
                .and_then(|h| h.probes.get(at))
                .map(|a| ("activity", &a.name)),
            Self::Guard(at) => experiment.guards.get(at).map(|g| ("guard", &g.name)),
            Self::Control(at) => experiment.controls.get(at).map(|c| ("control", &c.name)),
            Self::Load => return "the load".to_string(),
        };
        match name {
            Some((kind, name)) => format!("{kind} '{name}'"),
            None => format!("the step at {self}"),
        }
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Method(at) => write!(f, "method step {}", at + 1),
            Self::Rollback(at) => write!(f, "rollback {}", at + 1),
            Self::SteadyStateProbe(at) => write!(f, "steady-state probe {}", at + 1),
            Self::Guard(at) => write!(f, "guard {}", at + 1),
            Self::Control(at) => write!(f, "control {}", at + 1),
            Self::Load => f.write_str("the load"),
        }
    }
}

/// One step the tool policy refuses: its place and the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedStep {
    /// Where the step stands in the plan.
    pub place: Place,
    /// Why it may not run.
    pub rule: Rule,
}

/// One step that runs under an entry of the admin, not as a tool Tumult
/// provides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminStep {
    /// Where the step stands in the plan.
    pub place: Place,
    /// The entry that lets it run.
    pub entry: AdminEntry,
}

impl AdminStep {
    /// The step, named as `experiment` names it, and its entry with who
    /// added it.
    #[must_use]
    pub fn line_in(&self, experiment: &Experiment) -> String {
        format!(
            "{} runs under {}",
            self.place.owner_in(experiment),
            self.entry
        )
    }

    /// [`Self::line_in`] for a page: one line, and not who added the entry,
    /// which stands in the file of the admin.
    #[must_use]
    pub fn public_line_in(&self, experiment: &Experiment) -> String {
        let nameless = Self {
            entry: AdminEntry {
                added_by: None,
                ..self.entry.clone()
            },
            ..self.clone()
        };
        nameless.line_in(experiment).replace(char::is_control, " ")
    }
}

/// Why the tool policy refuses a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanRefusal {
    /// The policy could not be taken. The reason is fixed wording.
    NotTaken(String),
    /// These steps are refused, in the order of the plan.
    Steps(Vec<RefusedStep>),
}

impl PlanRefusal {
    /// The refusal with each step named as `experiment` names it at the
    /// same place. Given the experiment as written, it holds no value that
    /// was filled in; given the filled plan, it is the full text, for the
    /// user of the CLI and the log of a service.
    #[must_use]
    pub fn named_in(&self, experiment: &Experiment) -> String {
        self.render(|place| place.owner_in(experiment))
    }

    /// Each refused step alone: the name of its rule ([`Rule::id`]) and its
    /// line, with the step named as `experiment` names it. A policy that
    /// was not taken is one line under [`NOT_TAKEN`].
    #[must_use]
    pub fn lines_in(&self, experiment: &Experiment) -> Vec<(&'static str, String)> {
        match self {
            Self::NotTaken(reason) => vec![(NOT_TAKEN, reason.clone())],
            Self::Steps(steps) => steps
                .iter()
                .map(|step| {
                    let owner = step.place.owner_in(experiment);
                    (step.rule.id(), format!("{owner}: {}", step.rule))
                })
                .collect(),
        }
    }

    fn render(&self, owner: impl Fn(Place) -> String) -> String {
        let steps = match self {
            Self::NotTaken(reason) => return reason.clone(),
            Self::Steps(steps) => steps,
        };
        let lines: Vec<String> = steps
            .iter()
            .map(|step| format!("{}: {}", owner(step.place), step.rule))
            .collect();
        let head = if lines.len() == 1 {
            "1 step is".to_string()
        } else {
            format!("{} steps are", lines.len())
        };
        let mut text = format!(
            "{head} refused by the tool policy:\n  {}",
            lines.join("\n  ")
        );
        if steps.iter().any(|step| step.rule == Rule::ProcessNotListed) {
            text.push('\n');
            text.push_str(HOW_TO_ALLOW);
        }
        let unlisted_host = |step: &RefusedStep| {
            matches!(
                step.rule,
                Rule::Http(super::HttpRule::HostNotListed | super::HttpRule::ServiceHostNotListed)
            )
        };
        if steps.iter().any(unlisted_host) {
            text.push('\n');
            text.push_str(HOW_TO_ALLOW_HOST);
        }
        text
    }
}

/// The refusal with each step named by its place only.
impl std::fmt::Display for PlanRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render(|place| format!("the step at {place}")))
    }
}

impl std::error::Error for PlanRefusal {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refused_step_is_one_line_with_the_name_of_its_rule() {
        let refusal = PlanRefusal::Steps(vec![
            step(0, Rule::ProcessNotListed),
            step(1, Rule::ClusterWide),
        ]);

        let lines = refusal.lines_in(&plan());

        let owner = Place::Method(0).owner_in(&plan());
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].0, "tool.process_not_listed");
        assert_eq!(lines[0].1, format!("{owner}: {}", Rule::ProcessNotListed));
        assert_eq!(lines[1].0, "tool.cluster_wide");
        let not_taken = PlanRefusal::NotTaken("no policy".into());
        assert_eq!(
            not_taken.lines_in(&plan()),
            [("tool.not_ready", "no policy".to_string())]
        );
    }

    #[test]
    fn a_step_under_an_entry_is_told_with_who_added_it_and_on_a_page_without() {
        let step = AdminStep {
            place: Place::Method(1),
            entry: AdminEntry {
                list: "allow_steps",
                added_by: Some("ops-admin".into()),
            },
        };
        let mut odd = plan();
        odd.method[1].name = "two\nlines".into();

        assert_eq!(
            step.line_in(&plan()),
            "activity 'second' runs under an allow_steps entry of the tool policy, added by \
             ops-admin"
        );
        assert_eq!(
            step.public_line_in(&odd),
            "activity 'two lines' runs under an allow_steps entry of the tool policy"
        );
    }

    fn plan() -> Experiment {
        crate::engine::parse_experiment(
            "title: t\nmethod[2]:\n  - name: first\n    activity_type: action\n    provider:\n      \
             type: process\n      path: \"true\"\n  - name: second\n    activity_type: action\n    \
             provider:\n      type: process\n      path: \"true\"\nrollbacks[1]:\n  - name: back\n    \
             activity_type: action\n    provider:\n      type: process\n      path: \"true\"\n",
        )
        .unwrap()
    }

    fn step(at: usize, rule: Rule) -> RefusedStep {
        RefusedStep {
            place: Place::Method(at),
            rule,
        }
    }

    #[test]
    fn the_providers_come_in_the_order_of_the_plan() {
        let places: Vec<Place> = Place::providers_of(&plan())
            .into_iter()
            .map(|(place, _)| place)
            .collect();
        assert_eq!(
            places,
            [Place::Method(0), Place::Method(1), Place::Rollback(0)]
        );
    }

    #[test]
    fn a_place_is_named_as_the_experiment_names_it_or_by_its_position() {
        assert_eq!(Place::Method(1).owner_in(&plan()), "activity 'second'");
        assert_eq!(
            Place::Method(4).owner_in(&plan()),
            "the step at method step 5"
        );
        assert_eq!(Place::Load.owner_in(&plan()), "the load");
    }

    #[test]
    fn one_refused_process_step_says_how_to_allow_it() {
        let refusal = PlanRefusal::Steps(vec![step(0, Rule::ProcessNotListed)]);
        assert_eq!(
            refusal.named_in(&plan()),
            format!(
                "1 step is refused by the tool policy:\n  activity 'first': {}\n{HOW_TO_ALLOW}",
                Rule::ProcessNotListed
            )
        );
    }

    #[test]
    fn steps_refused_for_another_rule_get_no_way_to_allow() {
        let expired = Rule::EntryExpired {
            on: "2026-12-19".into(),
        };
        let refusal = PlanRefusal::Steps(vec![step(0, expired.clone()), step(1, expired.clone())]);
        assert_eq!(
            refusal.named_in(&plan()),
            format!(
                "2 steps are refused by the tool policy:\n  activity 'first': {expired}\n  \
                 activity 'second': {expired}"
            )
        );
        assert!(refusal.to_string().contains("the step at method step 2"));
    }

    #[test]
    fn the_file_of_an_argument_is_named_by_the_argument_as_written() {
        let written = crate::engine::parse_experiment(
            "title: x\nmethod[1]:\n  - name: look\n    activity_type: action\n    provider:\n      \
             type: process\n      path: sh\n      arguments[2]: \"-c\",\"${log}\"\n",
        )
        .unwrap();

        let named = file_arguments(&written);

        assert_eq!(named.len(), 2);
        assert_eq!(
            named[&Place::Method(0).file_argument(1)],
            "the file of the argument '${log}' of activity 'look'"
        );
        assert!(named.contains_key("file 1 of method step 1"), "{named:?}");
    }
}
