//! `tumult tools allow-function` lists one bundled function its manifest
//! marks, as `plugin/function`, in `service_functions`: a run on a service
//! may then start it.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt as _;
use std::process::Output;

use lab::{fatal_error, Lab};

fn allow_function(lab: &Lab, function: &str) -> Output {
    lab.command(&["tools", "allow-function", function])
        .env("USER", "lab-admin")
        .output()
        .expect("run tumult")
}

fn listed(lab: &Lab) -> Vec<String> {
    let Ok(bytes) = std::fs::read(lab.path(".tumult/tools.toon")) else {
        return Vec::new();
    };
    tumult_core::tool_policy::PolicyFile::from_bytes(&bytes)
        .expect("the policy file parses")
        .service_functions
}

#[test]
fn allow_function_lists_a_marked_function_once() {
    let lab = Lab::with_state("ok");

    let first = allow_function(&lab, "tumult-db-postgres/drop-database");
    let again = allow_function(&lab, "tumult-db-postgres/drop-database");

    assert!(first.status.success(), "{}", fatal_error(&first.stderr));
    assert!(again.status.success(), "{}", fatal_error(&again.stderr));
    assert_eq!(listed(&lab), ["tumult-db-postgres/drop-database"]);
    let mode = std::fs::metadata(lab.path(".tumult/tools.toon"))
        .expect("the policy file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn allow_function_refuses_a_pattern_an_unknown_function_and_one_that_needs_no_entry() {
    let lab = Lab::with_state("ok");

    for (function, why) in [
        ("tumult-rehearsal/*", "plugin/function"),
        ("tumult-rehearsal", "plugin/function"),
        ("tumult-rehearsal/no-such-function", "no bundled function"),
        ("tumult-rehearsal/write-file", "needs no entry"),
        ("tumult-net/reachable", "needs no entry"),
        ("tumult-net/no-such-function", "no bundled function"),
    ] {
        let output = allow_function(&lab, function);

        assert!(!output.status.success(), "{function}");
        let said = fatal_error(&output.stderr);
        assert!(said.contains(why), "{function}: {said}");
    }
    assert!(listed(&lab).is_empty());
}

#[test]
fn allow_function_lists_a_marked_native_function() {
    let lab = Lab::with_state("ok");

    let output = allow_function(&lab, "tumult-net/inject_latency");

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert_eq!(listed(&lab), ["tumult-net/inject_latency"]);
}
