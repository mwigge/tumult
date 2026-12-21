//! The fit table of the generator over the bundled plugins: every function
//! either fits a class of target or is on the list of functions the
//! generator never offers, with a reason.

use std::collections::BTreeSet;

use tumult_intelligence::generator::{FitEntry, FitTable, FunctionKind, TargetClass};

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

/// The classes with no fault of their own: a replica takes the faults of a
/// `PostgreSQL` server, and an HTTP service those of its container or its
/// workload.
const NO_FAULT_OF_THEIR_OWN: [TargetClass; 2] =
    [TargetClass::PostgresReplica, TargetClass::HttpService];

#[test]
fn every_class_has_a_probe_and_each_but_two_a_fault() {
    let table = table();

    for class in TargetClass::ALL {
        let classes = BTreeSet::from([class]);
        assert_eq!(
            table.faults_for(&classes).next().is_some(),
            !NO_FAULT_OF_THEIR_OWN.contains(&class),
            "no fault fits {}",
            class.as_str()
        );
        assert!(
            !table.probes_for(&classes).is_empty(),
            "no probe fits {}",
            class.as_str()
        );
    }
}
