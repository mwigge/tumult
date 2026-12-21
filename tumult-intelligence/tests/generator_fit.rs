//! The fit table of the generator over the bundled plugins: every function
//! either fits a class of target or is on the list of functions the
//! generator never offers, with a reason.

use std::collections::BTreeSet;

use tumult_intelligence::generator::{
    Ending, FitEntry, FitTable, FunctionKind, Property, TargetClass,
};

fn table() -> FitTable {
    FitTable::bundled().expect("the fit table of the bundled plugins reads")
}

#[test]
fn every_bundled_function_fits_a_class_or_has_a_reason_it_is_never_offered() {
    let table = table();

    assert_eq!(table.unplaced, Vec::<String>::new());
    for entry in &table.entries {
        assert!(
            table
                .never_offered(&entry.plugin, &entry.function)
                .is_none(),
            "{} fits a class and is never offered",
            entry.id()
        );
    }
    for never in &table.never {
        assert!(!never.reason.trim().is_empty(), "{never:?}");
    }
}

#[test]
fn every_probe_that_fits_a_class_has_a_healthy_answer() {
    let table = table();

    for entry in &table.entries {
        let probe = entry.kind == FunctionKind::Probe;
        assert_eq!(probe, entry.healthy.is_some(), "{}", entry.id());
    }
}

#[test]
fn a_redis_node_is_offered_redis_faults_and_no_fault_of_another_database() {
    let table = table();
    let redis = BTreeSet::from([TargetClass::Redis]);

    let offered: Vec<String> = table.faults_for(&redis).map(FitEntry::id).collect();

    assert_eq!(
        offered,
        [
            "tumult-db-redis::block-clients",
            "tumult-db-redis::simulate-hang"
        ]
    );
    let probes: Vec<String> = table.probes_for(&redis).iter().map(|e| e.id()).collect();
    assert_eq!(probes, ["tumult-db-redis::redis-ping"]);
}

/// The classes with no fault the generator offers: an HTTP service takes
/// the faults of its container; a Kafka broker, a workload and a host have
/// faults only a person runs.
const NO_FAULT_OF_THEIR_OWN: [TargetClass; 4] = [
    TargetClass::HttpService,
    TargetClass::KafkaBroker,
    TargetClass::K8sWorkload,
    TargetClass::Host,
];

#[test]
fn every_class_has_a_probe_and_some_a_fault() {
    let table = table();

    for class in TargetClass::ALL {
        let classes = BTreeSet::from([class]);
        assert_eq!(
            table.faults_for(&classes).next().is_some(),
            !NO_FAULT_OF_THEIR_OWN.contains(&class),
            "faults of {}",
            class.as_str()
        );
        assert!(
            !table.probes_for(&classes).is_empty(),
            "no probe fits {}",
            class.as_str()
        );
    }
}

#[test]
fn every_function_offered_names_its_target_so_none_acts_where_tumult_runs() {
    let table = table();

    for entry in &table.entries {
        let aims = entry
            .arguments
            .iter()
            .any(|a| a.from.is_some_and(Property::names_the_target));
        assert!(aims, "{} names no target", entry.id());
    }
}

#[test]
fn every_fault_offered_ends_by_itself_or_by_an_undo_its_plugin_has() {
    let table = table();
    let plugins = tumult_plugin::discovery::bundled();

    for entry in table
        .entries
        .iter()
        .filter(|e| e.kind == FunctionKind::Action)
    {
        match &entry.ending {
            Some(Ending::Itself { after, killed }) => {
                assert!(!after.is_empty(), "{}", entry.id());
                assert!(
                    !killed.is_empty(),
                    "{} says not why it ends when killed",
                    entry.id()
                );
            }
            Some(Ending::Rollback { undo, set }) => {
                let declared = plugins
                    .find(&entry.plugin)
                    .and_then(|found| found.manifest.function(undo))
                    .unwrap_or_else(|| panic!("{} has no undo {undo}", entry.id()));
                let aims = |arguments: &[tumult_plugin::manifest::ScriptArgument]| {
                    arguments
                        .iter()
                        .filter(|a| a.target.is_some())
                        .map(|a| a.name.clone())
                        .collect::<BTreeSet<_>>()
                };
                let fault = plugins
                    .find(&entry.plugin)
                    .and_then(|found| found.manifest.function(&entry.function))
                    .unwrap();
                assert_eq!(
                    aims(declared.arguments),
                    aims(fault.arguments),
                    "{undo} aims as {} does",
                    entry.id()
                );
                for value in set {
                    assert!(
                        declared.arguments.iter().any(|a| a.name == value.name),
                        "{undo} declares no {}",
                        value.name
                    );
                }
            }
            None => panic!("{} says not how it ends", entry.id()),
        }
    }
}

#[test]
fn a_failover_and_a_change_with_no_way_back_are_never_offered() {
    let table = table();
    let cases = [
        ("tumult-db-postgres", "stop-primary", "a person"),
        ("tumult-kubernetes", "scale_deployment", "a person"),
        ("tumult-containers", "limit-cpu", "a person"),
        ("tumult-containers", "limit-memory", "a person"),
        ("tumult-pumba", "kill-container", "a person"),
        ("tumult-pumba", "stop-container", "a person"),
        (
            "tumult-kafka",
            "partition-broker",
            "the machine that runs Tumult",
        ),
        (
            "tumult-stress",
            "cpu-stress",
            "the machine that runs Tumult",
        ),
        (
            "tumult-network",
            "add-packet-loss",
            "the machine that runs Tumult",
        ),
        ("tumult-pumba", "pause-container", "when its step is killed"),
        ("tumult-pumba", "netem-delay", "when its step is killed"),
        ("tumult-pumba", "iptables-loss", "when its step is killed"),
        (
            "tumult-pumba",
            "stress-container",
            "when its step is killed",
        ),
        ("tumult-timewarp", "skew-clock", "changes no clock"),
        (
            "tumult-containers",
            "stop-container",
            "the undo can not tell",
        ),
        (
            "tumult-containers",
            "restart-container",
            "the undo can not tell",
        ),
    ];

    for (plugin, function, says) in cases {
        let reason = table
            .never_offered(plugin, function)
            .unwrap_or_else(|| panic!("{plugin}::{function} is offered"));
        assert!(reason.contains(says), "{plugin}::{function}: {reason}");
    }
}
