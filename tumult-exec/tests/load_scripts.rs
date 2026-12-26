//! The k6 script of a `k6-start` step follows the rule of the `load:`
//! block: on a service a bundled script or a file in a folder of the
//! `load_scripts` list, on the CLI a file in the working folder of the run
//! or the folder for files. The bundled script is the real one, and k6 is
//! a stand-in.
#![cfg(unix)]

mod bench;

use std::collections::HashMap;
use std::sync::Arc;

use bench::Bench;
use tumult_core::tool_policy::{PolicyFile, Reader, Seat, ToolPolicy};
use tumult_exec::ProviderExecutor;

/// An executor of `seat` whose policy file lists the folders `listed`, and
/// `k6-start` and `k6-stop` as functions a run on a service may start.
fn executor(bench: &Bench, seat: Seat, listed: &[&str]) -> ProviderExecutor {
    let file = PolicyFile {
        load_scripts: listed.iter().map(|name| bench.path(name)).collect(),
        service_functions: vec![
            "tumult-loadtest/k6-start".into(),
            "tumult-loadtest/k6-stop".into(),
        ],
        ..PolicyFile::default()
    };
    // The steps get `CALLS`, where the stand-in of k6 writes its calls.
    let path = bench.write("admin/tools.toon", &bench::with_calls(file));
    let reader = Reader::Service {
        operator: Some(path),
    };
    let policy = ToolPolicy::load(&reader).expect("the policy").on_seat(seat);
    ProviderExecutor::new(Arc::new(policy), HashMap::new())
}

/// Start k6 with the script `script`, and give the outcome and the calls
/// of k6.
#[cfg(target_os = "linux")]
fn start(bench: &Bench, executor: &ProviderExecutor, script: &str) -> (bool, String, Vec<String>) {
    let outcome = bench::script_with(
        executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", script)],
    );
    let _ = bench::script_with(executor, "tumult-loadtest", "k6-stop", &[]);
    let calls = bench
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("k6 "))
        .collect();
    (outcome.success, outcome.error.unwrap_or_default(), calls)
}

// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn on_a_service_a_k6_step_starts_a_bundled_script_or_one_in_a_listed_folder() {
    let bench = Bench::new();
    let listed = bench.write("listed/load.js", "");
    bench.write("other.js", "");
    let service = executor(&bench, Seat::Service, &["listed"]);

    let (bundled, error, calls) = start(&bench, &service, "examples/http-api.js");
    assert!(bundled, "{error}");
    assert!(calls[0].ends_with("/examples/http-api.js"), "{calls:?}");

    // The service could change the script: refused.
    let (writable, error, _) = start(&bench, &service, &listed.display().to_string());
    assert!(!writable && error.contains("read-only"), "{error}");
    let mode = |mode: u32| std::os::unix::fs::PermissionsExt::from_mode(mode);
    let folder = listed.parent().expect("the listed folder");
    std::fs::set_permissions(&listed, mode(0o444)).unwrap();
    std::fs::set_permissions(folder, mode(0o555)).unwrap();
    let (taken, error, calls) = start(&bench, &service, &listed.display().to_string());
    std::fs::set_permissions(folder, mode(0o755)).unwrap();
    assert!(taken, "{error}");
    // From the private copy of the listed folder, not from its source.
    assert!(calls[0].ends_with("/load/load.js"), "{calls:?}");
    let source = bench.text("listed");
    assert!(!calls[0].contains(&source), "{calls:?}");

    let out_of_listed = format!("{}/../other.js", bench.text("listed"));
    for refused in ["other.js", out_of_listed.as_str(), "/etc/hostname"] {
        let (ran, error, calls) = start(&bench, &service, refused);
        assert!(!ran, "{refused}");
        assert!(
            error.contains("tumult tools allow-load-folder <folder>"),
            "{refused}: {error}"
        );
        assert_eq!(calls, Vec::<String>::new(), "{refused}");
    }
}

// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn on_the_cli_a_k6_step_starts_a_file_in_the_working_folder_or_the_files_folder() {
    let bench = Bench::new();
    bench.write("work/load.js", "");
    bench.write(".tumult/files/kept.js", "");
    bench.write("other.js", "");
    std::env::set_current_dir(bench.path("work")).expect("the working folder");
    let cli = executor(&bench, Seat::Cli, &[]);

    for taken in ["load.js", "kept.js"] {
        let (ran, error, calls) = start(&bench, &cli, taken);
        assert!(ran, "{taken}: {error}");
        assert_eq!(calls.len(), 1, "{taken}: {calls:?}");
    }
    let outside = bench.text("other.js");
    for refused in ["../other.js", outside.as_str()] {
        let (ran, error, calls) = start(&bench, &cli, refused);
        assert!(!ran, "{refused}");
        assert!(
            error.contains("the working folder of the run or the folder for files"),
            "{refused}: {error}"
        );
        assert_eq!(calls, Vec::<String>::new(), "{refused}");
    }
}

#[test]
fn a_run_looks_for_a_bundled_k6_script_in_the_copy_of_the_load_plugin() {
    use tumult_core::runner::ActivityExecutor as _;
    let bench = Bench::new();
    let service = executor(&bench, Seat::Service, &[]);

    let places = service.load_places();

    assert_eq!(places.bundled.len(), 1, "{places:?}");
    assert!(
        places.bundled[0].join("examples/http-api.js").is_file(),
        "{places:?}"
    );
    let policy = service.tool_policy();
    assert_eq!(policy.digest(), service.policy().digest());
    assert_eq!(policy.seat(), Seat::Service);
}
