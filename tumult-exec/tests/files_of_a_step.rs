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

const FILE_STEPS: [FileStep; 8] = [
    (
        "tumult-loadtest",
        "k6-start",
        "k6_pidfile",
        "{}",
        &[("k6_script", "load.js")],
    ),
    (
        "tumult-loadtest",
        "k6-start",
        "k6_out",
        "json={}",
        &[("k6_script", "load.js")],
    ),
    (
        "tumult-loadtest",
        "k6-start",
        "k6_out",
        "csv={}",
        &[("k6_script", "load.js")],
    ),
    ("tumult-loadtest", "k6-stop", "k6_pidfile", "{}", &[]),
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

#[test]
fn a_state_folder_outside_the_folder_for_files_is_refused_and_keeps_its_files() {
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
        // No worker: the step only opens its files.
        let none = [("drain_workers", "0"), ("rng_workers", "0")];
        let arguments = [none[0], none[1], ("tw_state_dir", folder.as_str())];

        let outcome = bench::script("tumult-timewarp", function, &arguments);

        for file in theirs {
            if std::fs::read_to_string(bench.path(file)).unwrap_or_default() != KEPT {
                holes.push(format!("{function}: {file} is gone or changed"));
            }
        }
        let why = not_refused(&outcome, "tw_state_dir");
        holes.extend(why.map(|why| format!("{function}: {why}")));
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

#[test]
fn k6_stop_removes_the_pid_file_of_k6_start() {
    let bench = Bench::new();
    bench.write("load.js", "");
    let pidfile = ("k6_pidfile", "load.pid");

    let start = bench::script(
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "load.js"), pidfile],
    );
    let written = bench.path(".tumult/files/load.pid").exists();
    let stop = bench::script("tumult-loadtest", "k6-stop", &[pidfile]);

    assert!(start.success && written, "{start:?}");
    assert!(stop.success, "{stop:?}");
    assert!(!bench.path(".tumult/files/load.pid").exists(), "{stop:?}");
}

#[test]
fn k6_stop_keeps_a_pid_file_that_k6_start_did_not_write() {
    let bench = Bench::new();
    // A text, the id of a process that is gone, and one that is no k6.
    let mut other = std::process::Command::new("sleep")
        .arg("20")
        .spawn()
        .unwrap();
    let ours = other.id().to_string();
    for text in ["not a process id\n", "4194304999\n", &ours, ""] {
        let file = bench.write(".tumult/files/other.pid", text);

        let outcome = bench::script("tumult-loadtest", "k6-stop", &[("k6_pidfile", "other.pid")]);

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
        let arguments = [("k6_script", "load.js"), ("k6_out", output)];

        let outcome = bench::script("tumult-loadtest", "k6-start", &arguments);

        assert!(!outcome.success, "{output}: {outcome:?}");
        let error = outcome.error.unwrap_or_default();
        assert!(error.contains("k6_out"), "{output}: {error}");
        assert!(bench.calls().is_empty(), "{output} started k6");
    }
}

#[test]
fn an_output_of_k6_that_writes_no_file_still_reaches_k6() {
    let bench = Bench::new();
    bench.write("load.js", "");
    for output in [
        "cloud",
        "influxdb=http://localhost:8086/k6",
        "experimental-prometheus-rw",
    ] {
        let arguments = [("k6_script", "load.js"), ("k6_out", output)];

        let outcome = bench::script("tumult-loadtest", "k6-start", &arguments);

        assert!(outcome.success, "{output}: {outcome:?}");
        let calls = bench.calls();
        assert!(calls[0].contains(&format!("--out {output} ")), "{calls:?}");
    }
}
