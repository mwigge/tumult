//! On a service, a bundled function its manifest marks runs only under a
//! `service_functions` entry of the operator, and the refusal reaches the
//! step before its script starts. The CLI runs it with no entry. The
//! scripts are the real ones of `tumult-rehearsal`.
#![cfg(unix)]

mod bench;

use std::collections::HashMap;
use std::sync::Arc;

use bench::Bench;
use tumult_core::tool_policy::{PolicyFile, Reader, Seat, ToolPolicy};
use tumult_exec::ProviderExecutor;

fn executor(bench: &Bench, seat: Seat, listed: &[&str]) -> ProviderExecutor {
    let file = PolicyFile {
        service_functions: listed.iter().map(|name| (*name).to_string()).collect(),
        ..PolicyFile::default()
    };
    let path = bench.write("admin/tools.toon", &bench::with_calls(file));
    let reader = Reader::Service {
        operator: Some(path),
    };
    let policy = ToolPolicy::load(&reader).expect("the policy").on_seat(seat);
    ProviderExecutor::new(Arc::new(policy), HashMap::new())
}

fn make_files(executor: &ProviderExecutor) -> (bool, String) {
    let outcome = bench::script_with(
        executor,
        "tumult-rehearsal",
        "make-files",
        &[("area", "disk"), ("prefix", "job"), ("count", "2")],
    );
    (outcome.success, outcome.error.unwrap_or_default())
}

#[test]
fn a_marked_function_runs_on_a_service_only_under_its_entry() {
    let bench = Bench::new();
    let bare = executor(&bench, Seat::Service, &[]);
    let listed = executor(&bench, Seat::Service, &["tumult-rehearsal/make-files"]);
    let cli = executor(&bench, Seat::Cli, &[]);

    let (refused, error) = make_files(&bare);
    let (taken, taken_error) = make_files(&listed);
    let (on_the_cli, cli_error) = make_files(&cli);
    let (plain, plain_error) = {
        let outcome = bench::script_with(
            &bare,
            "tumult-rehearsal",
            "write-file",
            &[("area", "disk"), ("name", "small")],
        );
        (outcome.success, outcome.error.unwrap_or_default())
    };

    assert!(!refused, "a marked function ran with no entry");
    assert!(
        error.contains("tumult tools allow-function tumult-rehearsal/make-files"),
        "{error}"
    );
    assert!(taken, "{taken_error}");
    assert!(on_the_cli, "{cli_error}");
    assert!(plain, "{plain_error}");
}
