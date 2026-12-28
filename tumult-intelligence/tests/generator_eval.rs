//! The eval set of the generator: every shipped example and demo
//! experiment with a single fault on a known kind of target. For each, the
//! test builds the node the experiment targets from what the experiment
//! names, asks the generator, and checks that a candidate has the same
//! function, and that its draft aims at the same target and checks the
//! steady state with a probe of the same plugin. Each file has a kept row:
//! a match, a reasoned miss, or out of the set with a reason. The score is
//! printed and can not drop below its floor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use tumult_core::engine::parse_experiment;
use tumult_core::types::{ActivityType, Experiment, LoadTool, Provider};
use tumult_intelligence::generator::{
    generate, target_of_definition, FitTable, Knowledge, Peak, Property, Target,
};

/// The folders of the shipped examples and demo experiments.
const DIRS: [&str; 3] = ["examples", "demo/experiments", "demo/kronika/experiments"];

/// The fewest matches the generator may give. Raise it when a change adds
/// a match. It went down from 15 to 10 when faults that act on the machine
/// that runs Tumult left the offer and a probe had to aim at what its fault
/// aims at, and to 6 when the Pumba faults left it: a killed step leaves
/// them in place. It went up to 7 when `mysql-chaos` moved to a tool.
const FLOOR: usize = 7;

/// What the eval expects of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    /// A candidate has the function, the target arguments and the probe
    /// plugin of the shipped step.
    Match,
    /// The file is in the set, and the generator does not match it, for
    /// the reason given.
    Miss(&'static str),
    /// The file has no single fault on a known kind of target.
    Out(&'static str),
}

/// The kept row of each shipped file.
const KEPT: &[(&str, Kept)] = &[
    ("demo/experiments/demo-agentic-trajectory.toon", Kept::Miss("an agentic pack is picked by a person, never offered")),
    ("demo/experiments/demo-agentic.toon", Kept::Miss("an agentic pack is picked by a person, never offered")),
    ("demo/experiments/demo-container.toon", Kept::Match),
    ("demo/experiments/demo-guard-halt.toon", Kept::Miss("the shipped probe reads the service URL; the draft probe reads the container the fault acts on")),
    ("demo/experiments/demo-net.toon", Kept::Miss("a fault of the tumult-net proxy needs a client set to use the proxy, never offered")),
    ("demo/experiments/demo-postgres.toon", Kept::Match),
    ("demo/experiments/demo-process.toon", Kept::Miss("the shipped probe reads the service URL; the draft probe reads the container the fault acts on")),
    ("demo/experiments/demo-ssh.toon", Kept::Miss("an SSH command is written by a person, never offered")),
    ("demo/experiments/demo-stress.toon", Kept::Miss("a stress fault acts on the machine that runs Tumult, never offered")),
    ("demo/experiments/demo-timewarp-clock.toon", Kept::Miss("token-ttl tests a token of the demo app with a secret of its own, never offered")),
    ("demo/experiments/demo-timewarp-entropy.toon", Kept::Miss("an entropy fault acts on the machine that runs Tumult, never offered")),
    ("demo/experiments/demo-topo-blind.toon", Kept::Match),
    ("demo/experiments/demo-topo-lock.toon", Kept::Miss("a table lock needs a table name, which the Star Map does not record")),
    ("demo/experiments/demo-topo-recommended.toon", Kept::Match),
    ("demo/kronika/experiments/api-worker-freeze.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/api-worker-jobs-slo.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/batch-worker-pool.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/config-corruption.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/disk-pressure.toon", Kept::Out("process steps only")),
    ("demo/kronika/experiments/host-cpu-burn.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/queue-dependency-loss.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/service-partition.toon", Kept::Miss("a rehearsal fault acts in the folder of the run on the machine that runs Tumult, never offered")),
    ("demo/kronika/experiments/worker-process-kill.toon", Kept::Out("process steps only")),
    ("examples/api-malformed-input.toon", Kept::Out("load only, no fault step")),
    ("examples/api-saturation.toon", Kept::Miss("a Pumba fault stays in place when its step is killed, and the plugin has no undo, never offered")),
    ("examples/aws-fis-experiment.toon", Kept::Miss("a cloud experiment needs a cloud id the Star Map does not record")),
    ("examples/azure-chaos.toon", Kept::Miss("a cloud experiment needs a cloud id the Star Map does not record")),
    ("examples/checkout-ramp-k6.toon", Kept::Miss("a Pumba fault stays in place when its step is killed, and the plugin has no undo, never offered")),
    ("examples/checkout-soak-oha.toon", Kept::Out("load only, no fault step")),
    ("examples/checkout-spike-oha.toon", Kept::Out("load only, no fault step")),
    ("examples/container-pause-recovery.toon", Kept::Match),
    ("examples/cpu-stress.toon", Kept::Miss("a stress fault acts on the machine that runs Tumult, never offered")),
    ("examples/dns-redirect-chaos.toon", Kept::Miss("a person picks the name and the address of a redirect, never offered")),
    ("examples/k8s-pod-chaos.toon", Kept::Miss("the shipped steady state is a noop of tumult-hold; the draft reads the deployment")),
    ("examples/k8s-pod-latency.toon", Kept::Miss("a pod fault needs a pod or a label selector the Star Map does not record")),
    ("examples/k8s-pod-stress.toon", Kept::Miss("a pod fault needs a pod or a label selector the Star Map does not record")),
    ("examples/k8s-zone-failover.toon", Kept::Out("two faults: a cordon and a drain")),
    ("examples/kafka-broker-chaos.toon", Kept::Miss("a Pumba fault stays in place when its step is killed, and the plugin has no undo, never offered")),
    ("examples/mysql-chaos.toon", Kept::Match),
    ("examples/net-chaos.toon", Kept::Miss("a fault of the tumult-net proxy needs a client set to use the proxy, never offered")),
    ("examples/network-latency.toon", Kept::Miss("a tc fault acts on the machine that runs Tumult, never offered")),
    ("examples/pg-load-chaos.toon", Kept::Miss("a Pumba fault stays in place when its step is killed, and the plugin has no undo, never offered")),
    ("examples/pg-under-load.toon", Kept::Miss("a Pumba fault stays in place when its step is killed, and the plugin has no undo, never offered")),
    ("examples/postgres-failover.toon", Kept::Miss("stopping the primary needs a person to say which server leads, never offered")),
    ("examples/postgres-restore-rpo.toon", Kept::Out("a recovery drill: backup, markers, drop-database and restore, no fault the generator offers")),
    ("examples/process-kill.toon", Kept::Out("process steps only")),
    ("examples/pumba-latency.toon", Kept::Miss("a Pumba fault stays in place when its step is killed, and the plugin has no undo, never offered")),
    ("examples/redis-chaos.toon", Kept::Match),
    ("examples/ssh-remote.toon", Kept::Miss("an SSH command is written by a person, never offered")),
];

/// The words of a reason never to offer a function that make the
/// function no fault: an undo, a step of a test or of a drill.
const ASIDE: [&str; 3] = ["it undoes", "it is no fault", "drill"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits in the workspace")
        .to_path_buf()
}

/// Every shipped experiment file, by its path from the workspace.
fn shipped() -> Vec<String> {
    let mut files = Vec::new();
    for dir in DIRS {
        for entry in std::fs::read_dir(root().join(dir)).expect("the folder reads") {
            let name = entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .to_string();
            // Shipped files are named in lower case.
            let other = name.ends_with(".gameday.toon") || name.ends_with(".journal.toon");
            let toon = Path::new(&name).extension().is_some_and(|e| e == "toon");
            if toon && !other {
                files.push(format!("{dir}/{name}"));
            }
        }
    }
    files.sort();
    files
}

/// `plugin`, `function` and the arguments of a provider, as text.
fn parts(provider: &Provider) -> Option<(&str, &str, BTreeMap<String, String>)> {
    let (plugin, function, arguments) = match provider {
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
        } => (plugin, function, arguments),
        Provider::Process { .. } => return None,
    };
    let text = arguments
        .iter()
        .map(|(name, value)| {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_string);
            (name.clone(), value)
        })
        .collect();
    Some((plugin.as_str(), function.as_str(), text))
}

/// The property each argument of `plugin::function` takes, from the fit
/// table, else from the declarations of its manifest.
fn properties(table: &FitTable, plugin: &str, function: &str) -> BTreeMap<String, Property> {
    if let Some(entry) = table.entry(plugin, function) {
        return entry
            .arguments
            .iter()
            .filter_map(|a| a.from.map(|p| (a.name.clone(), p)))
            .collect();
    }
    let Some(found) = tumult_plugin::discovery::bundled().find(plugin).cloned() else {
        return BTreeMap::new();
    };
    let Some(declared) = found.manifest.function(function) else {
        return BTreeMap::new();
    };
    declared
        .arguments
        .iter()
        .filter_map(|a| {
            a.target
                .map(|kind| (a.name.clone(), Property::of_target(kind)))
        })
        .collect()
}

/// The arguments of `step` that name its target.
fn aims(
    table: &FitTable,
    plugin: &str,
    function: &str,
    step: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let properties = properties(table, plugin, function);
    step.iter()
        .filter(|(name, _)| properties.get(*name).is_some_and(|p| p.names_the_target()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// The single fault of `experiment`: the one function of its method that
/// is a plugin action and is no undo, no step of a test and no step of a
/// drill. `None` when it has none or more than one.
fn single_fault(
    table: &FitTable,
    experiment: &Experiment,
) -> Option<(String, String, BTreeMap<String, String>)> {
    let mut faults: BTreeMap<String, (String, String, BTreeMap<String, String>)> = BTreeMap::new();
    let undoes: BTreeSet<&str> = experiment
        .method
        .iter()
        .filter_map(|step| parts(&step.provider))
        .filter_map(|(plugin, function, _)| tumult_authoring::rollback_action(plugin, function))
        .collect();
    for step in &experiment.method {
        if step.activity_type != ActivityType::Action {
            continue;
        }
        let Some((plugin, function, arguments)) = parts(&step.provider) else {
            continue;
        };
        let aside = table
            .never_offered(plugin, function)
            .is_some_and(|reason| ASIDE.iter().any(|word| reason.contains(word)));
        if aside || undoes.contains(function) {
            continue;
        }
        faults.entry(format!("{plugin}::{function}")).or_insert((
            plugin.to_string(),
            function.to_string(),
            arguments,
        ));
    }
    if faults.len() != 1 {
        return None;
    }
    faults.into_values().next()
}

/// The node the experiment targets: its system, technology and
/// environment, and each value its fault step and its steady-state probe
/// aim at.
fn node(
    table: &FitTable,
    file: &str,
    experiment: &Experiment,
    fault: &(String, String, BTreeMap<String, String>),
) -> Target {
    let declared = experiment
        .target
        .as_ref()
        .expect("a shipped file names its target");
    let mut target = Target::new(format!("eval:{file}"), &declared.system, "ext");
    target.technology.clone_from(&declared.technology);
    target.environment.clone_from(&declared.environment);
    let probe = experiment
        .steady_state_hypothesis
        .as_ref()
        .and_then(|h| h.probes.first())
        .and_then(|p| parts(&p.provider));
    let steps = std::iter::once((fault.0.as_str(), fault.1.as_str(), fault.2.clone())).chain(probe);
    for (plugin, function, arguments) in steps {
        let properties = properties(table, plugin, function);
        for (name, value) in arguments {
            if let Some(property) = properties.get(&name) {
                target = target.with(*property, &value, "the shipped step");
            }
        }
    }
    target
}

/// What the generator does with `file`: a match, or why not.
fn outcome(table: &FitTable, file: &str) -> Result<Kept, String> {
    let text = std::fs::read_to_string(root().join(file)).expect("the file reads");
    let experiment = parse_experiment(&text).map_err(|e| format!("does not parse: {e}"))?;
    let Some(fault) = single_fault(table, &experiment) else {
        return Ok(Kept::Out(""));
    };
    let target = node(table, file, &experiment, &fault);
    if target.classes().is_empty() {
        return Err(format!(
            "{}::{} on a node of no known kind",
            fault.0, fault.1
        ));
    }
    let generated = generate(
        std::slice::from_ref(&target),
        table,
        &Knowledge::default(),
        &tumult_plugin::discovery::bundled(),
        usize::MAX,
    );
    let function = format!("{}::{}", fault.0, fault.1);
    let Some(candidate) = generated.candidates.iter().find(|c| c.function == function) else {
        let why = generated
            .not_offered
            .iter()
            .find(|n| n.function == function)
            .map(|n| n.reason.to_string())
            .or_else(|| table.never_offered(&fault.0, &fault.1).map(str::to_string))
            .unwrap_or_else(|| "no candidate".to_string());
        return Err(format!("{function} not offered: {why}"));
    };
    let shipped_aims = aims(table, &fault.0, &fault.1, &fault.2);
    let drafted: BTreeMap<String, String> = candidate
        .arguments()
        .iter()
        .map(|a| (a.name.clone(), a.value.clone()))
        .collect();
    let drafted_aims = aims(table, &fault.0, &fault.1, &drafted);
    if shipped_aims != drafted_aims {
        return Err(format!(
            "aims at {drafted_aims:?}, the shipped step at {shipped_aims:?}"
        ));
    }
    let shipped_probe = experiment
        .steady_state_hypothesis
        .as_ref()
        .and_then(|h| h.probes.first())
        .and_then(|p| parts(&p.provider))
        .map(|(plugin, _, _)| plugin.to_string())
        .unwrap_or_default();
    let drafted_probe = candidate
        .probe
        .function
        .split("::")
        .next()
        .unwrap_or_default();
    if drafted_probe != shipped_probe {
        return Err(format!(
            "probes with {drafted_probe}, the shipped file with {shipped_probe}"
        ));
    }
    Ok(Kept::Match)
}

#[test]
fn the_generator_matches_the_shipped_examples_it_is_kept_to_and_the_score_holds_its_floor() {
    let table = FitTable::bundled().unwrap();
    let kept: BTreeMap<&str, Kept> = KEPT.iter().copied().collect();
    let mut wrong = Vec::new();
    let mut matched = 0;
    let mut in_set = 0;
    for file in shipped() {
        let Some(expected) = kept.get(file.as_str()) else {
            wrong.push(format!("{file} has no kept row"));
            continue;
        };
        let got = outcome(&table, &file);
        let fits = matches!(
            (expected, &got),
            (Kept::Match, Ok(Kept::Match))
                | (Kept::Miss(_), Err(_))
                | (Kept::Out(_), Ok(Kept::Out(_)))
        );
        if !matches!(expected, Kept::Out(_)) {
            in_set += 1;
        }
        if matches!(got, Ok(Kept::Match)) {
            matched += 1;
        }
        println!("{file}: kept {expected:?}, got {got:?}");
        if !fits {
            wrong.push(format!("{file}: kept {expected:?}, got {got:?}"));
        }
    }
    for (file, _) in KEPT {
        if !shipped().iter().any(|f| f == file) {
            wrong.push(format!("{file} is kept and not shipped"));
        }
    }
    println!("eval score: {matched} of {in_set} files in the set match");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        matched >= FLOOR,
        "the score {matched} is under its floor {FLOOR}"
    );
}

/// The kind `load`: each shipped load of an HTTP service. The telemetry
/// shows a minute with the traffic of its users, and the candidate puts as
/// many users on the same address, with the same tool, and watches the
/// service with the same probe plugin.
#[test]
fn a_busy_minute_gives_the_load_that_the_shipped_examples_put_on_a_service() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let mut seen = Vec::new();
    for file in shipped() {
        let text = std::fs::read_to_string(root().join(&file)).expect("the file reads");
        // An example runs on the machine that reads it: a draft never does.
        let Ok(experiment) = parse_experiment(&text.replace("127.0.0.1", "checkout.shop")) else {
            continue;
        };
        let Some(load) = experiment.load.as_ref().filter(|l| l.tool == LoadTool::Oha) else {
            continue;
        };
        let target = target_of_definition(&file, &experiment, &table, &plugins, "the file")
            .expect("a shipped file names its target");
        let users = load.vus.expect("a shipped load says its users");
        let knowledge = Knowledge {
            peaks: vec![Peak {
                service: target.label.clone(),
                requests: i64::from(users) * 60,
                at_ns: 1,
                mean_ms: 1_000.0,
                p95_ms: 1_000.0,
                environment: target.environment.clone(),
            }],
            ..Knowledge::default()
        };
        let generated = generate(&[target], &table, &knowledge, &plugins, 10);
        let candidate = generated
            .candidates
            .iter()
            .find(|candidate| candidate.kind == "load")
            .unwrap_or_else(|| panic!("{file}: {generated:#?}"));
        let drafted = parse_experiment(&candidate.draft).expect("a draft parses");
        let made = drafted.load.expect("a load");
        assert_eq!(
            (made.tool, &made.script),
            (LoadTool::Oha, &load.script),
            "{file}"
        );
        // A draft stops at 200 users; one shipped load has 400.
        assert_eq!(made.vus, Some(users.min(200)), "{file}");
        assert_eq!(made.max_rps, Some(users), "{file}: the rate of the minute");
        assert_eq!(candidate.probe.function, "tumult-http::check", "{file}");
        assert_eq!(
            drafted.target.expect("a target").system,
            experiment.target.expect("a target").system
        );
        seen.push(file);
    }
    assert_eq!(
        seen,
        [
            "examples/api-malformed-input.toon",
            "examples/api-saturation.toon",
            "examples/checkout-soak-oha.toon",
            "examples/checkout-spike-oha.toon",
        ]
    );
}
