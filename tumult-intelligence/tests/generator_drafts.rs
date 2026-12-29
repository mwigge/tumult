//! The drafts of the generator: for every target of a generated graph,
//! each draft it offers passes `tumult validate`, the argument checks
//! before a run and the tool policy of the CLI with no policy file, names
//! only declared arguments, sets every required one, holds no `process`
//! step and no secret, and has a guard, an environment, a blast radius,
//! bounded timeouts and the rollback its function has.

use std::collections::HashMap;

use tumult_core::engine::{parse_experiment, validate_experiment};
use tumult_core::tool_policy::{Place, Seat, ToolPolicy};
use tumult_core::types::{Experiment, Provider};
use tumult_intelligence::generator::{
    generate, Candidate, Ending, FitEntry, FitTable, Knowledge, Property, Target, FAULT_TIMEOUT_S,
};

/// The values of `step` that name its target, by the property each takes.
fn aims_of(
    table: &FitTable,
    step: &tumult_intelligence::generator::Step,
) -> Vec<(Property, String)> {
    let (plugin, function) = step.function.split_once("::").unwrap();
    let entry = table.entry(plugin, function).unwrap();
    step.arguments
        .iter()
        .filter_map(|set| {
            let argument = entry.arguments.iter().find(|a| a.name == set.name)?;
            let property = argument.from.filter(|p| p.names_the_target())?;
            Some((property, set.value.clone()))
        })
        .collect()
}

/// Where the probe of `candidate` aims at something its fault does not.
fn aims_apart(candidate: &Candidate, table: &FitTable) -> Vec<String> {
    let fault = aims_of(table, &candidate.fault);
    let probe = aims_of(table, &candidate.probe);
    let mut apart = Vec::new();
    if probe.is_empty() || fault.is_empty() {
        apart.push(format!(
            "the probe aims at {probe:?}, the fault at {fault:?}"
        ));
    }
    for aim in &probe {
        if !fault.contains(aim) {
            apart.push(format!("the probe aims at {aim:?}, the fault does not"));
        }
    }
    apart
}

/// The technologies of the generated nodes.
const TECHNOLOGIES: [Option<&str>; 8] = [
    None,
    Some("postgresql"),
    Some("mysql"),
    Some("redis"),
    Some("kafka"),
    Some("kubernetes"),
    Some("http"),
    Some("linux"),
];

/// The kinds of the generated nodes.
const KINDS: [&str; 4] = ["ext", "service", "workload", "host"];

/// A value of each property, of the form its arguments take.
const VALUES: [(Property, &str); 12] = [
    (Property::Host, "db.lab.test"),
    (Property::Port, "5432"),
    (Property::HostPort, "db.lab.test:9092"),
    (Property::Address, "10.0.0.5"),
    (Property::AddressList, "10.0.0.5,10.0.0.6"),
    (Property::Container, "app-1"),
    (Property::Url, "http://app.lab.test:8080/"),
    (Property::Namespace, "shop"),
    (Property::Database, "orders"),
    (Property::Name, "web"),
    (Property::Selector, "app=web"),
    (Property::Table, "lines"),
];

/// The sets of properties a generated node holds, by their place in
/// [`VALUES`].
const BUNDLES: [&[usize]; 10] = [
    &[],
    &[5],
    &[0, 1],
    &[0, 1, 5, 8],
    &[3, 4],
    &[2],
    &[6],
    &[7, 9],
    &[7, 10],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
];

/// Every node of the generated graph.
fn graph() -> Vec<Target> {
    let mut targets = Vec::new();
    for (t, technology) in TECHNOLOGIES.iter().enumerate() {
        for kind in KINDS {
            for (b, bundle) in BUNDLES.iter().enumerate() {
                let id = format!("{kind}:n{t}-{b}");
                let mut target = Target::new(&id, &id, kind);
                target.technology = technology.map(String::from);
                target.environment = Some("staging".into());
                for at in *bundle {
                    let (property, value) = VALUES[*at];
                    target = target.with(property, value, "a generated node");
                }
                targets.push(target);
            }
        }
    }
    targets
}

/// The names `provider` may take: those its function declares.
fn declared(provider: &Provider) -> Vec<(String, bool)> {
    match provider {
        Provider::Native {
            plugin, function, ..
        } => tumult_exec::native_registry()
            .get(plugin)
            .map(|executor| {
                executor
                    .arguments(function)
                    .iter()
                    .map(|a| (a.name.to_string(), a.required))
                    .collect()
            })
            .unwrap_or_default(),
        Provider::Script {
            plugin, function, ..
        } => tumult_plugin::discovery::bundled()
            .find(plugin)
            .and_then(|found| found.manifest.function(function))
            .map(|f| {
                f.arguments
                    .iter()
                    .map(|a| (a.name.clone(), a.required))
                    .collect()
            })
            .unwrap_or_default(),
        Provider::Process { .. } => Vec::new(),
    }
}

/// What is wrong with the draft `toon` of the fault `entry`, one line each.
fn faults_of(toon: &str, entry: &FitEntry) -> Vec<String> {
    let mut faults = Vec::new();
    let experiment: Experiment = match parse_experiment(toon) {
        Ok(experiment) => experiment,
        Err(e) => return vec![format!("does not parse: {e}")],
    };
    if let Err(e) = validate_experiment(&experiment) {
        faults.push(format!("does not validate: {e}"));
    }
    let plugins = tumult_plugin::discovery::bundled();
    if let Err(e) = tumult_exec::check::check_experiment(&experiment, &HashMap::new(), &plugins) {
        faults.push(format!("fails the check before a run: {e}"));
    }
    let cli = ToolPolicy::without_file().on_seat(Seat::Cli);
    if let Err(e) = tumult_exec::check::clear_plan(&experiment, &cli) {
        faults.push(format!("the judge refuses it: {e}"));
    }
    for (place, provider) in Place::providers_of(&experiment) {
        let named = place.owner_in(&experiment).clone();
        let arguments = match provider {
            Provider::Process { .. } => {
                faults.push(format!("{named} is a process step"));
                continue;
            }
            Provider::Native { arguments, .. } => arguments,
            Provider::Script {
                arguments,
                timeout_s,
                ..
            } => {
                if timeout_s.is_none_or(|t| t <= 0.0 || t > FAULT_TIMEOUT_S) {
                    faults.push(format!("{named} has no bounded timeout"));
                }
                arguments
            }
        };
        let declared = declared(provider);
        for name in arguments.keys() {
            if !declared.iter().any(|(d, _)| d == name) {
                faults.push(format!("{named} names {name}, which it does not declare"));
            }
            let lower = name.to_ascii_lowercase();
            if ["password", "auth", "secret", "token"]
                .iter()
                .any(|w| lower.contains(w))
            {
                faults.push(format!("{named} sets the secret {name}"));
            }
        }
        for (name, required) in declared {
            if required && !arguments.contains_key(&name) {
                faults.push(format!("{named} leaves out the required {name}"));
            }
        }
    }
    if experiment.guards.is_empty() {
        faults.push("has no guard".into());
    }
    if !experiment.rollbacks_only_after_method {
        faults.push("runs its rollbacks though its method never started".into());
    }
    let environment = experiment
        .target
        .as_ref()
        .and_then(|t| t.environment.as_deref());
    if environment.is_none() {
        faults.push("names no environment".into());
    }
    if experiment.blast_radius.as_deref().is_none_or(str::is_empty) {
        faults.push("has no blast radius".into());
    }
    let steps: Vec<&str> = experiment
        .method
        .iter()
        .map(|step| step.name.as_str())
        .collect();
    let rollbacks: Vec<&str> = experiment
        .rollbacks
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    // A fault that lasts is undone in the method, and once more by the
    // rollback of a run that stops early.
    let (expected, net) = match &entry.ending {
        Some(Ending::Rollback { undo, .. }) => (
            vec![entry.function.as_str(), undo.as_str()],
            vec![format!("ensure-{undo}")],
        ),
        _ => (vec![entry.function.as_str()], Vec::new()),
    };
    if steps != expected || rollbacks != net {
        faults.push(format!(
            "its method is {steps:?} and its rollbacks are {rollbacks:?}"
        ));
    }
    faults
}

/// A reader sees the title in every list of runs, and reads the rest before a
/// click. The steps keep their names: a reviewer needs them.
#[test]
fn every_draft_says_in_plain_words_what_it_does_and_names_no_function() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let knowledge = Knowledge::default();
    let made = generate(&graph(), &table, &knowledge, &plugins, usize::MAX);
    assert!(made.candidates.len() > 200);
    for candidate in &made.candidates {
        let experiment = parse_experiment(&candidate.draft).unwrap();
        assert_eq!(experiment.title, candidate.summary.does);
        let hypothesis = experiment.steady_state_hypothesis.as_ref().unwrap();
        let words = [
            &experiment.title,
            &hypothesis.title,
            experiment.description.as_ref().unwrap(),
            experiment.blast_radius.as_ref().unwrap(),
            &candidate.proves.hypothesis,
        ];
        let functions = [Some(&candidate.fault), candidate.rollback.as_ref()];
        for function in functions.into_iter().flatten().map(|step| &step.function) {
            let (plugin, name) = function.split_once("::").unwrap();
            for text in words {
                assert!(!text.contains("::"), "{function}: {text}");
                assert!(!text.contains(plugin), "{function}: {text}");
                assert!(!text.contains(name), "{function}: {text}");
            }
        }
    }
}

#[test]
fn every_draft_of_a_generated_graph_passes_every_check_and_holds_what_a_run_needs() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();

    let generated = generate(
        &graph(),
        &table,
        &Knowledge::default(),
        &plugins,
        usize::MAX,
    );

    assert!(
        generated.candidates.len() > 200,
        "only {} drafts",
        generated.candidates.len()
    );
    let mut wrong = Vec::new();
    for candidate in &generated.candidates {
        let (plugin, function) = candidate.function.split_once("::").unwrap();
        let entry = table.entry(plugin, function).unwrap();
        let mut found = faults_of(&candidate.draft, entry);
        found.extend(aims_apart(candidate, &table));
        // What the daemon asks of a run of an agent, the draft has.
        let experiment = tumult_core::engine::parse_experiment(&candidate.draft).unwrap();
        let lacks = tumult_intelligence::agent_policy::lacks(
            &experiment,
            tumult_intelligence::agent_policy::Asked::default(),
        );
        found.extend(lacks.into_iter().map(|lack| lack.reason));
        for fault in found {
            wrong.push(format!(
                "{} on {}: {fault}",
                candidate.function, candidate.target
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} faults:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let offered: std::collections::BTreeSet<&str> = generated
        .candidates
        .iter()
        .map(|c| c.function.as_str())
        .collect();
    let fits: Vec<String> = table
        .entries
        .iter()
        .filter(|e| e.kind == tumult_intelligence::generator::FunctionKind::Action)
        .map(FitEntry::id)
        .collect();
    let never_drafted: Vec<&String> = fits
        .iter()
        .filter(|f| !offered.contains(f.as_str()))
        .collect();
    assert!(never_drafted.is_empty(), "no draft of {never_drafted:?}");
}

#[test]
fn a_node_with_no_environment_gets_no_draft_and_the_reason_says_so() {
    let mut target =
        Target::new("ext:cache", "cache", "ext").with(Property::Host, "cache.shop", "a test");
    target.technology = Some("redis".into());

    let generated = generate(
        &[target],
        &FitTable::bundled().unwrap(),
        &Knowledge::default(),
        &tumult_plugin::discovery::bundled(),
        usize::MAX,
    );

    assert!(generated.candidates.is_empty());
    assert!(!generated.not_offered.is_empty());
    for not_offered in &generated.not_offered {
        assert_eq!(
            not_offered.reason.to_string(),
            "cache names no environment. Add environment under target in its experiment"
        );
    }
}

#[test]
fn a_value_its_tool_refuses_is_not_offered_and_the_reason_says_so() {
    let mut target = Target::new("svc:web", "web", "service")
        .with(Property::Url, "http://web.shop/", "a test")
        .with(Property::Container, "-web-1", "a test");
    target.environment = Some("staging".into());
    let generated = generate(
        &[target],
        &FitTable::bundled().unwrap(),
        &Knowledge::default(),
        &tumult_plugin::discovery::bundled(),
        usize::MAX,
    );
    let offered: Vec<&str> = generated
        .candidates
        .iter()
        .map(|c| c.function.as_str())
        .collect();
    assert!(offered.is_empty(), "{offered:?}");
    let pause = generated
        .not_offered
        .iter()
        .find(|n| n.function == "tumult-containers::pause-container")
        .expect("pause-container is named");
    assert!(
        pause.reason.why.contains("container_id"),
        "{}",
        pause.reason
    );
}

/// The kept draft of the worked example of the docs page.
const KEPT_DRAFT: &str = "tests/golden/generator-draft.toon";

#[test]
fn the_draft_of_the_worked_example_is_the_one_kept() {
    let mut target = Target::new("ext:orders-db", "orders-db", "ext").with(
        Property::Container,
        "orders-db-1",
        "the Star Map detail container",
    );
    target.technology = Some("postgresql".into());
    target.environment = Some("staging".into());

    let generated = generate(
        &[target],
        &FitTable::bundled().unwrap(),
        &Knowledge::default(),
        &tumult_plugin::discovery::bundled(),
        usize::MAX,
    );

    let pause = generated
        .candidates
        .iter()
        .find(|c| c.function == "tumult-containers::pause-container")
        .expect("pause-container is offered");
    let kept = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(KEPT_DRAFT);
    if std::env::var_os("TUMULT_BLESS").is_some() {
        std::fs::write(&kept, &pause.draft).expect("the kept draft is written");
    }
    let want = std::fs::read_to_string(&kept).expect("the kept draft reads");
    assert!(
        pause.draft == want,
        "the draft differs from {KEPT_DRAFT}; TUMULT_BLESS=1 writes it again:\n{}",
        pause.draft
    );
}

/// A stand-in for a container that was already down: every probe answers
/// `exited`, and each step it runs is kept.
#[derive(Default)]
struct AlreadyDown {
    ran: std::sync::Mutex<Vec<String>>,
}

impl tumult_core::runner::ActivityExecutor for AlreadyDown {
    fn execute(
        &self,
        activity: &tumult_core::types::Activity,
    ) -> tumult_core::runner::ActivityOutcome {
        self.ran.lock().unwrap().push(activity.name.clone());
        tumult_core::runner::ActivityOutcome {
            success: true,
            output: Some("exited".into()),
            error: None,
            duration_ms: 1,
        }
    }
}

#[test]
fn a_draft_run_on_a_target_already_down_runs_no_rollback() {
    let mut target = Target::new("ext:orders-db", "orders-db", "ext").with(
        Property::Container,
        "orders-db-1",
        "a test",
    );
    target.technology = Some("postgresql".into());
    target.environment = Some("staging".into());
    let generated = generate(
        &[target],
        &FitTable::bundled().unwrap(),
        &Knowledge::default(),
        &tumult_plugin::discovery::bundled(),
        usize::MAX,
    );
    let with_undo: Vec<_> = generated
        .candidates
        .iter()
        .filter(|c| c.rollback.is_some())
        .collect();
    assert!(!with_undo.is_empty());

    for candidate in with_undo {
        let experiment = parse_experiment(&candidate.draft).unwrap();
        let down = std::sync::Arc::new(AlreadyDown::default());
        let executor: std::sync::Arc<dyn tumult_core::runner::ActivityExecutor> = down.clone();
        let controls = std::sync::Arc::new(tumult_core::controls::ControlRegistry::new());
        let config = tumult_core::runner::RunConfig {
            rollback_strategy: tumult_core::execution::RollbackStrategy::Always,
            ..tumult_core::runner::RunConfig::without_policy_file()
        };

        let journal =
            tumult_core::runner::run_experiment(&experiment, &executor, &controls, &config)
                .unwrap();

        let id = &candidate.function;
        assert_eq!(
            journal.status,
            tumult_core::types::ExperimentStatus::Aborted,
            "{id}"
        );
        assert!(journal.rollback_results.is_empty(), "{id}");
        let undo = &candidate.rollback.as_ref().unwrap().function;
        let undo = undo.split("::").nth(1).unwrap();
        assert!(
            !down
                .ran
                .lock()
                .unwrap()
                .iter()
                .any(|name| name.ends_with(undo)),
            "{id}: {undo} ran"
        );
    }
}
