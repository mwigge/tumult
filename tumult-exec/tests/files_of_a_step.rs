//! A file or a folder that an argument of an experiment names stays in the
//! folder for files: `TUMULT_FILES_DIR`, else `~/.tumult/files`. The bundled
//! scripts are the real ones, and the tools they call are stand-ins.
#![cfg(unix)]

mod bench;

use bench::Bench;
use tumult_core::runner::ActivityOutcome;

const KEPT: &str = "a file of somebody else\n";

/// A step that writes, reads or removes the file that an argument names,
/// with `{}` for the file in the value, and its other arguments.
type FileStep = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const FILE_STEPS: [FileStep; 7] = [
    (
        "tumult-loadtest",
        "k6-start",
        "k6_out",
        "json={}",
        &[("k6_script", "examples/http-api.js")],
    ),
    (
        "tumult-loadtest",
        "k6-start",
        "k6_out",
        "csv={}",
        &[("k6_script", "examples/http-api.js")],
    ),
    ("tumult-loadtest", "k6-metrics", "k6_results", "{}", &[]),
    (
        "tumult-db-postgres",
        "backup",
        "backup_path",
        "{}",
        &[("pg_database", "orders")],
    ),
    (
        "tumult-db-postgres",
        "restore",
        "backup_path",
        "{}",
        &[("pg_database", "orders")],
    ),
    (
        "tumult-db-postgres",
        "write-markers",
        "ledger_path",
        "{}",
        &[("pg_database", "orders"), ("marker_count", "1")],
    ),
    (
        "tumult-db-postgres",
        "markers-lost",
        "ledger_path",
        "{}",
        &[("pg_database", "orders")],
    ),
];

/// Why the step is not a refusal that names the argument and the variable
/// of the folder.
fn not_refused(outcome: &ActivityOutcome, argument: &str) -> Option<String> {
    let error = outcome.error.as_deref().unwrap_or_default();
    let named = error.contains(argument) && error.contains("TUMULT_FILES_DIR");
    (outcome.success || !named).then(|| format!("not refused: {:?}", outcome.error))
}

#[test]
fn a_file_outside_the_folder_for_files_is_refused_and_keeps_its_text() {
    let bench = Bench::new();
    bench.write("load.js", "");
    bench.write(".tumult/files/here", "");
    std::os::unix::fs::symlink(bench.path("theirs"), bench.path(".tumult/files/link")).unwrap();
    std::os::unix::fs::symlink(bench.path("new"), bench.path(".tumult/files/dangling")).unwrap();
    let ways = [
        bench.text("theirs"),
        "../../theirs".to_string(),
        "link".to_string(),
        bench.text(".tumult/files/link"),
        bench.text(".tumult/files/dangling"),
        bench.text(".tumult/files/none/../../../theirs"),
    ];
    let mut holes = Vec::new();
    for (plugin, function, argument, value, others) in FILE_STEPS {
        for way in &ways {
            bench.write("theirs", KEPT);
            let value = value.replace("{}", way);
            let mut arguments = others.to_vec();
            arguments.push((argument, &value));

            let outcome = bench::script(plugin, function, &arguments);

            let name = format!("{plugin}::{function} {argument} {}", short(&bench, &value));
            let text = std::fs::read_to_string(bench.path("theirs")).unwrap_or_default();
            if text != KEPT {
                holes.push(format!("{name}: the file now holds {text:?}"));
            }
            if std::fs::remove_file(bench.path("new")).is_ok() {
                holes.push(format!("{name}: a link led to a new file outside"));
            }
            holes.extend(not_refused(&outcome, argument).map(|why| format!("{name}: {why}")));
        }
    }
    assert!(holes.is_empty(), "{}", holes.join("\n"));
}

/// `value` without the temporary folder.
fn short(bench: &Bench, value: &str) -> String {
    value.replace(&bench.text(""), "<temp>/")
}

/// The clock actions keep their files in the folder of the run: a folder
/// that an experiment names is no argument of theirs.
#[test]
fn a_state_folder_an_experiment_names_is_refused_and_keeps_its_files() {
    let bench = Bench::new();
    let theirs = [
        "theirs/timewarp.key",
        "theirs/timewarp.crt",
        "theirs/cert-result.txt",
        "theirs/token-result.txt",
        "theirs/entropy-drain.pids",
    ];
    let folder = bench.text("theirs");
    let mut holes = Vec::new();
    for function in [
        "advance-clock-past-cert-expiry",
        "token-ttl",
        "entropy-drain",
        "rng-pressure",
        "stop-entropy-drain",
        "restore-clock",
    ] {
        for file in theirs {
            bench.write(file, KEPT);
        }
        let arguments = [("tw_state_dir", folder.as_str())];

        let outcome = bench::script("tumult-timewarp", function, &arguments);

        for file in theirs {
            if std::fs::read_to_string(bench.path(file)).unwrap_or_default() != KEPT {
                holes.push(format!("{function}: {file} is gone or changed"));
            }
        }
        let error = outcome.error.as_deref().unwrap_or_default();
        if outcome.success || !error.contains("`tw_state_dir`") {
            holes.push(format!("{function}: not refused: {error}"));
        }
    }
    assert!(holes.is_empty(), "{}", holes.join("\n"));
}

#[test]
fn the_files_of_a_run_are_in_the_folder_for_files_of_the_home() {
    let bench = Bench::new();
    let orders = ("pg_database", "orders");

    let backup = bench::script(
        "tumult-db-postgres",
        "backup",
        &[orders, ("backup_path", "orders.dump")],
    );
    let markers = bench::script(
        "tumult-db-postgres",
        "write-markers",
        &[
            orders,
            ("marker_count", "1"),
            ("ledger_path", "orders.ledger"),
        ],
    );
    let lost = bench::script(
        "tumult-db-postgres",
        "markers-lost",
        &[orders, ("ledger_path", "orders.ledger")],
    );

    assert!(backup.success, "{backup:?}");
    assert!(markers.success, "{markers:?}");
    assert!(lost.success, "{lost:?}");
    let read = |name: &str| std::fs::read_to_string(bench.path(name)).unwrap_or_default();
    assert_eq!(read(".tumult/files/orders.dump"), "dump\n");
    assert_eq!(read(".tumult/files/orders.ledger"), "101.5\n");
}

#[test]
fn the_operator_names_the_folder_for_files() {
    let mut bench = Bench::new();
    std::fs::create_dir(bench.path("backups")).unwrap();
    bench.env.set("TUMULT_FILES_DIR", bench.path("backups"));
    let inside = bench.text("backups/orders.dump");

    for path in [inside.as_str(), "orders.dump"] {
        let _ = std::fs::remove_file(bench.path("backups/orders.dump"));
        let arguments = [("pg_database", "orders"), ("backup_path", path)];

        let outcome = bench::script("tumult-db-postgres", "backup", &arguments);

        assert!(outcome.success, "{outcome:?}");
        let text = std::fs::read_to_string(bench.path("backups/orders.dump"));
        assert_eq!(text.unwrap_or_default(), "dump\n", "{path}");
    }
}

/// The folders of the runs of the bench, in the private folders of the
/// executors.
fn run_folders(bench: &Bench) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for private in std::fs::read_dir(bench.path("")).unwrap().flatten() {
        let name = private.file_name().to_string_lossy().to_string();
        if !name.starts_with("tumult-run-plugins-") {
            continue;
        }
        for copy in std::fs::read_dir(private.path()).unwrap().flatten() {
            let run = copy.path().join("run");
            if run.is_dir() {
                found.push(run);
            }
        }
    }
    found
}

// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn k6_stop_removes_the_pid_file_that_k6_start_of_the_same_run_wrote() {
    let bench = Bench::new();
    bench.write("load.js", "");
    let executor = bench::provided_only(std::collections::HashMap::new());

    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    let [run] = run_folders(&bench)
        .try_into()
        .expect("one folder of the run");
    let written = run.join("k6.pid").exists();
    let stop = bench::script_with(&executor, "tumult-loadtest", "k6-stop", &[]);

    assert!(start.success && written, "{start:?}");
    assert!(stop.success, "{stop:?}");
    assert!(!run.join("k6.pid").exists(), "{stop:?}");
    drop(executor);
    assert!(!run.exists(), "the folder of the run stays after the run");
}

#[test]
fn k6_stop_takes_no_pid_file_from_an_experiment() {
    let bench = Bench::new();
    let file = bench.write(".tumult/files/other.pid", "1\n");

    let outcome = bench::script("tumult-loadtest", "k6-stop", &[("k6_pidfile", "other.pid")]);

    assert!(!outcome.success, "{outcome:?}");
    let error = outcome.error.unwrap_or_default();
    assert!(error.contains("takes no argument"), "{error}");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "1\n");
}

#[test]
fn k6_stop_keeps_a_pid_file_that_k6_start_did_not_write() {
    let bench = Bench::new();
    let executor = bench::provided_only(std::collections::HashMap::new());
    // The first stop makes the folder of the run, with nothing to stop.
    let first = bench::script_with(&executor, "tumult-loadtest", "k6-stop", &[]);
    assert!(first.success, "{first:?}");
    let [run] = run_folders(&bench)
        .try_into()
        .expect("one folder of the run");
    // A text, the id of a process that is gone, and one that is no k6.
    let mut other = std::process::Command::new("sleep")
        .arg("20")
        .spawn()
        .unwrap();
    let ours = other.id().to_string();
    for text in ["not a process id\n", "4194304999\n", &ours, ""] {
        let file = run.join("k6.pid");
        std::fs::write(&file, text).unwrap();

        let outcome = bench::script_with(&executor, "tumult-loadtest", "k6-stop", &[]);

        assert_eq!(
            std::fs::read_to_string(&file).ok().as_deref(),
            Some(text),
            "{outcome:?}"
        );
        assert!(outcome.success, "nothing of ours to stop: {outcome:?}");
        let warning = outcome.error.unwrap_or_default();
        assert!(warning.contains("k6-start"), "{text:?}: {warning}");
    }
    assert_eq!(other.try_wait().unwrap(), None, "k6-stop stopped it");
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn an_output_of_k6_that_can_write_a_file_of_its_own_choice_is_refused() {
    let bench = Bench::new();
    bench.write("load.js", "");
    let page = format!("web-dashboard=export={}", bench.text("theirs"));
    for output in [page.as_str(), "csv", "some-extension=x", "JSON=x"] {
        let arguments = [("k6_script", "examples/http-api.js"), ("k6_out", output)];

        let outcome = bench::script("tumult-loadtest", "k6-start", &arguments);

        assert!(!outcome.success, "{output}: {outcome:?}");
        let error = outcome.error.unwrap_or_default();
        assert!(error.contains("k6_out"), "{output}: {error}");
        assert!(bench.calls().is_empty(), "{output} started k6");
    }
}

// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn an_output_of_k6_that_writes_no_file_still_reaches_k6() {
    let bench = Bench::new();
    bench.write("load.js", "");
    for output in ["cloud", "experimental-prometheus-rw", "json"] {
        let arguments = [("k6_script", "examples/http-api.js"), ("k6_out", output)];

        let outcome = bench::script("tumult-loadtest", "k6-start", &arguments);

        assert!(outcome.success, "{output}: {outcome:?}");
        let calls = bench.calls();
        assert!(calls[0].contains(&format!("--out {output} ")), "{calls:?}");
    }
}

/// The bench runs as a service with no `http_hosts`: an output of k6 that
/// sends to an address starts no k6.
#[test]
fn an_output_of_k6_to_a_host_the_policy_does_not_list_starts_no_k6() {
    let bench = Bench::new();
    for output in ["influxdb", "influxdb=http://metrics.example.test:8086/k6"] {
        let arguments = [("k6_script", "examples/http-api.js"), ("k6_out", output)];

        let outcome = bench::script("tumult-loadtest", "k6-start", &arguments);

        assert!(!outcome.success, "{output}: {outcome:?}");
        let error = outcome.error.unwrap_or_default();
        assert!(
            error.contains("calls a host that is not listed"),
            "{output}: {error}"
        );
        assert!(bench.calls().is_empty(), "{output} started k6");
    }
}

/// Every argument of a bundled function that names a file, by its rule or
/// its declared type, is one [`FILE_STEPS`] walks, so a new one is walked
/// too.
#[test]
fn every_argument_that_names_a_file_is_walked() {
    use tumult_plugin::arguments::{Bound, ARGUMENT_RULES};
    use tumult_plugin::manifest::ArgumentType;

    let walked: std::collections::BTreeSet<(String, String)> = FILE_STEPS
        .iter()
        .map(|(plugin, function, argument, _, _)| {
            (format!("{plugin}::{function}"), (*argument).to_string())
        })
        .collect();
    let plugins =
        tumult_exec::policy::plugins_of(&tumult_core::tool_policy::ToolPolicy::without_file());
    let mut named = std::collections::BTreeSet::new();
    for found in &plugins.plugins {
        let manifest = &found.manifest;
        let functions = manifest
            .actions
            .iter()
            .map(|action| (&action.name, &action.arguments))
            .chain(
                manifest
                    .probes
                    .iter()
                    .map(|probe| (&probe.name, &probe.arguments)),
            );
        for (function, arguments) in functions {
            for argument in arguments {
                let ruled = ARGUMENT_RULES.iter().any(|rule| {
                    rule.plugin == manifest.name
                        && rule.argument == argument.name
                        && matches!(rule.bound, Bound::File | Bound::Output { .. })
                });
                if ruled || argument.kind == ArgumentType::Path {
                    named.insert((
                        format!("{}::{function}", manifest.name),
                        argument.name.clone(),
                    ));
                }
            }
        }
    }

    let missing: Vec<_> = named.difference(&walked).collect();
    assert!(missing.is_empty(), "{missing:?}");
}
