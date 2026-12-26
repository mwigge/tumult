//! Why the tool policy refuses a plan, as a structure: the place of each
//! refused step and the rule. It holds no value of the plan, so a caller
//! text is made from it and the experiment as written, never by editing a
//! text that held a filled-in value.

use crate::types::Experiment;

use super::{AdminEntry, HttpRule, Rule};

/// How an admin allows one exact `process` step.
pub const HOW_TO_ALLOW: &str =
    "An admin allows one exact process step with: tumult tools allow-step <experiment file> <step name>";

/// The command of [`HOW_TO_ALLOW`], after `tumult tools`, in the next step
/// of a rule. [`PlanRefusal`] puts the name of the step in it.
pub(super) const HOW_TO_ALLOW_STEP: &str = "allow-step <experiment file> <step name>";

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

    /// The host and the port of the `url` of the step here, as the entry of
    /// `http_hosts` names them. `None` when `experiment` does not write them
    /// out, or when they hold a character that a shell reads.
    fn host_in(self, experiment: &Experiment) -> Option<String> {
        let (_, provider) = Self::providers_of(experiment)
            .into_iter()
            .find(|(place, _)| *place == self)?;
        let crate::types::Provider::Native { arguments, .. } = provider else {
            return None;
        };
        let text = arguments.get("url")?.as_str()?;
        let url = url::Url::parse(text).ok()?;
        let named = format!("{}:{}", url.host_str()?, url.port_or_known_default()?);
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':');
        named.chars().all(plain).then_some(named)
    }

    /// The provider at this place, named as `experiment` names it, such as
    /// `step 'name'`. A place `experiment` does not have is named by
    /// its position.
    #[must_use]
    pub fn owner_in(self, experiment: &Experiment) -> String {
        let name = match self {
            Self::Method(at) => experiment.method.get(at).map(|a| ("step", &a.name)),
            Self::Rollback(at) => experiment.rollbacks.get(at).map(|a| ("step", &a.name)),
            Self::SteadyStateProbe(at) => experiment
                .steady_state_hypothesis
                .as_ref()
                .and_then(|h| h.probes.get(at))
                .map(|a| ("step", &a.name)),
            Self::Guard(at) => experiment.guards.get(at).map(|g| ("guard", &g.name)),
            Self::Control(at) => experiment.controls.get(at).map(|c| ("control", &c.name)),
            Self::Load => return "the load".to_string(),
        };
        match name {
            Some((kind, name)) => format!("{kind} '{name}'"),
            None => self.to_string(),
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
        self.render(Some(experiment))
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
                .map(|step| (step.rule.id(), line_of(step, Some(experiment))))
                .collect(),
        }
    }

    /// The refusal with each step named as `experiment` names it, or by its
    /// place when there is none.
    fn render(&self, experiment: Option<&Experiment>) -> String {
        let steps = match self {
            Self::NotTaken(reason) => return reason.clone(),
            Self::Steps(steps) => steps,
        };
        let lines: Vec<String> = steps.iter().map(|step| line_of(step, experiment)).collect();
        let head = if lines.len() == 1 {
            "1 step may not run".to_string()
        } else {
            format!("{} steps may not run", lines.len())
        };
        format!(
            "Tumult starts nothing, because {head}:\n  {}",
            lines.join("\n  ")
        )
    }
}

/// The refusal of `step`, named as `experiment` names it, with the name of
/// the step and the host it calls in a command that asks for them. A name of
/// words goes there in quotes. Any other name could carry more than a name
/// into the shell of an admin, so it is left out.
fn line_of(step: &RefusedStep, experiment: Option<&Experiment>) -> String {
    let (place, rule) = (step.place, &step.rule);
    let owner = experiment.map_or_else(|| place.to_string(), |e| place.owner_in(e));
    let mut line = rule.words().of(&owner);
    // Not for a metadata address: an admin lists none by a copied command.
    let of_a_host = matches!(
        rule,
        Rule::Http(
            HttpRule::LocalAddress | HttpRule::HostNotListed | HttpRule::ServiceHostNotListed
        )
    );
    let host = experiment.filter(|_| of_a_host);
    if let Some(host) = host.and_then(|e| place.host_in(e)) {
        line = line.replace("<host>", &host);
    }
    let name = owner
        .split_once(" '")
        .and_then(|(_, rest)| rest.strip_suffix('\''));
    match name {
        Some(name) if crate::engine::is_a_plain_name(name) => line.replace("<step name>", name),
        Some(name) if name.split(' ').all(crate::engine::is_a_plain_name) => {
            line.replace("<step name>", &format!("'{name}'"))
        }
        _ => line,
    }
}

/// The words for the file in a command of the admin.
const THE_FILE: &str = "<file>";

/// The refusals `reasons` of a run of the service with the tool policy
/// `policy`, with the file of that service in each command of the admin.
/// Without it `tumult tools` writes the file of the CLI, which no service
/// reads. The caller learns no folder of the host: only the system file,
/// which has the same name on every host, is named. For any other one, the
/// last reason with a command says once which file is meant.
#[must_use]
pub fn for_the_service(reasons: Vec<String>, policy: &super::ToolPolicy) -> Vec<String> {
    const COMMAND: &str = "tumult tools allow-";
    let system = policy
        .path()
        .filter(|path| super::is_the_system_file(path))
        .map(|path| path.display().to_string());
    let file = system.as_deref().unwrap_or(THE_FILE);
    let last = reasons.iter().rposition(|reason| reason.contains(COMMAND));
    let mut reasons: Vec<String> = reasons
        .into_iter()
        .map(|reason| {
            let lines: Vec<String> = reason
                .split('\n')
                .map(|line| {
                    if line.contains(COMMAND) {
                        return format!("{line} --policy {file}");
                    }
                    line.to_string()
                })
                .collect();
            lines.join("\n")
        })
        .collect();
    let Some(last) = last.filter(|_| system.is_none()) else {
        return reasons;
    };
    reasons[last].push_str(if policy.path().is_some() {
        THE_FILE_IS_THERE
    } else {
        THE_FILE_IS_NEW
    });
    reasons
}

/// Which file is meant by [`THE_FILE`] on a service that reads one.
const THE_FILE_IS_THERE: &str =
    ". <file> is the tool policy file of this server: its log names it at the start";

/// Which file is meant by [`THE_FILE`] on a service that reads none.
const THE_FILE_IS_NEW: &str = ". This server has no tool policy file yet, so <file> is a new one, \
     such as tools.toon. Then the admin starts the server again with TUMULT_TOOL_POLICY=<file>";

/// The refusal with each step named by its place only.
impl std::fmt::Display for PlanRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render(None))
    }
}

impl std::error::Error for PlanRefusal {}

#[cfg(test)]
mod tests {
    use super::super::ToolPolicy;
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
        assert_eq!(
            lines[0].1,
            Rule::ProcessNotListed
                .words()
                .of(&owner)
                .replace("<step name>", "first")
        );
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
            "step 'second' runs under an allow_steps entry of the tool policy, added by \
             ops-admin"
        );
        assert_eq!(
            step.public_line_in(&odd),
            "step 'two lines' runs under an allow_steps entry of the tool policy"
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
        assert_eq!(Place::Method(1).owner_in(&plan()), "step 'second'");
        assert_eq!(Place::Method(4).owner_in(&plan()), "method step 5");
        assert_eq!(Place::Load.owner_in(&plan()), "the load");
    }

    #[test]
    fn one_refused_process_step_says_how_to_allow_it() {
        let refusal = PlanRefusal::Steps(vec![step(0, Rule::ProcessNotListed)]);
        assert_eq!(
            refusal.named_in(&plan()),
            "Tumult starts nothing, because 1 step may not run:\n  step 'first' starts a program \
             of its own. Tumult runs only the tools it provides and the programs an admin \
             allowed. Use a tool of Tumult, such as tumult-http for a health check. tumult \
             discover lists them. Or ask an admin, who can allow this step with: tumult tools \
             allow-step <experiment file> first"
        );
    }

    #[test]
    fn a_step_name_that_is_not_plain_stays_out_of_the_command_of_the_admin() {
        let refusal = PlanRefusal::Steps(vec![step(0, Rule::ProcessNotListed)]);
        for name in ["x; echo hi", "$(id)", "it's", "-h", "a -h", "a  b", ""] {
            let mut odd = plan();
            odd.method[0].name = name.into();
            let said = refusal.named_in(&odd);
            assert!(
                said.ends_with("allow-step <experiment file> <step name>"),
                "{said}"
            );
        }
    }

    #[test]
    fn a_step_name_of_words_goes_into_the_command_in_quotes() {
        let refusal = PlanRefusal::Steps(vec![step(0, Rule::RemoteNotListed)]);
        let mut words = plan();
        words.method[0].name = "look on the host".into();
        let said = refusal.named_in(&words);
        assert!(
            said.ends_with("tumult tools allow-step <experiment file> 'look on the host'"),
            "{said}"
        );
    }

    /// A plan with one HTTP step that calls `url`, and the line of `rule` for
    /// it.
    fn calling(url: &str, rule: HttpRule) -> String {
        let mut plan = plan();
        plan.method[0].provider = crate::types::Provider::Native {
            plugin: "tumult-http".into(),
            function: "check".into(),
            arguments: [("url".to_string(), serde_json::json!(url))].into(),
        };
        let refusal = PlanRefusal::Steps(vec![step(0, Rule::Http(rule))]);
        refusal.lines_in(&plan).remove(0).1
    }

    #[test]
    fn the_command_for_a_host_names_the_host_and_the_port_of_the_step() {
        for (url, named) in [
            ("http://localhost:8080/health", "localhost:8080"),
            ("https://shop.example.com/", "shop.example.com:443"),
            ("http://${shop}/", "<host>"),
            ("http://a;id/", "<host>"),
            ("http://[::1]:8080/", "<host>"),
            ("${shop}/health", "<host>"),
        ] {
            let said = calling(url, HttpRule::ServiceHostNotListed);
            assert!(
                said.ends_with(&format!("with: tumult tools allow-host {named}")),
                "{url}: {said}"
            );
        }
        // The keys of the machine are no thing to list by a copied command.
        let said = calling("http://169.254.169.254/", HttpRule::MetadataAddress);
        assert!(said.ends_with("allow-host <host>"), "{said}");
    }

    #[test]
    fn a_service_names_its_own_file_in_each_command_of_the_admin_and_explains_it_once() {
        let ask = "Ask an admin, who can list it with: tumult tools allow-host shop:80";
        let other = "step 'a' has no url that Tumult can call.";
        let reasons = || vec![ask.to_string(), ask.to_string(), other.to_string()];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        let with_file = format!("{ask} --policy <file>");

        assert_eq!(
            for_the_service(reasons(), &ToolPolicy::without_file()),
            [
                with_file.clone(),
                format!(
                    "{with_file}. This server has no tool policy file yet, so <file> is a new \
                     one, such as tools.toon. Then the admin starts the server again with \
                     TUMULT_TOOL_POLICY=<file>"
                ),
                other.to_string(),
            ]
        );

        std::fs::write(&path, "http_hosts[1]: other:80\n").unwrap();
        let policy = ToolPolicy::load_first(std::slice::from_ref(&path)).unwrap();
        assert_eq!(
            for_the_service(reasons(), &policy),
            [
                with_file.clone(),
                format!(
                    "{with_file}. <file> is the tool policy file of this server: its log names \
                     it at the start"
                ),
                other.to_string(),
            ]
        );
        let two = "1 value is refused:\nAn admin lists one with: tumult tools allow-env <NAME>";
        let two = for_the_service(vec![two.to_string()], &policy).remove(0);
        assert!(
            two.starts_with(
                "1 value is refused:\nAn admin lists one with: tumult tools allow-env <NAME> \
                 --policy <file>. "
            ),
            "{two}"
        );
        assert_eq!(for_the_service(vec![other.into()], &policy), [other]);

        // The system file has the same name on every host.
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set(super::super::TEST_SYSTEM_POLICY_VARIABLE, &path);
        assert_eq!(
            for_the_service(vec![ask.into()], &policy),
            [format!("{ask} --policy {}", path.display())]
        );
    }

    #[test]
    fn many_refused_steps_are_each_told_on_a_line_of_their_own() {
        let expired = Rule::EntryExpired {
            on: "2026-12-19".into(),
        };
        let refusal = PlanRefusal::Steps(vec![step(0, expired.clone()), step(1, expired)]);

        let said = refusal.named_in(&plan());

        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 3, "{said}");
        assert_eq!(
            lines[0],
            "Tumult starts nothing, because 2 steps may not run:"
        );
        assert!(lines[1].starts_with(
            "  step 'first' may not run any more: its permission ended on 2026-12-19. "
        ));
        assert!(lines[2].starts_with("  step 'second' may not run any more: "));
        assert!(refusal
            .to_string()
            .contains("\n  method step 2 may not run"));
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
            "the file of the argument '${log}' of step 'look'"
        );
        assert!(named.contains_key("file 1 of method step 1"), "{named:?}");
    }
}
