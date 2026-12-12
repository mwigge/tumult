//! One writer per lake: while the daemon holds the lake, every command
//! that writes it is refused at once with a clear error, and every command
//! that only reads it still works.
//!
//! A second process stands in for the daemon. It opens the lake as the
//! daemon does, a writer it keeps and a reader per request, and holds it
//! until the test lets go. The commands run as the real `tumult` binary.
#![cfg(unix)]

mod lab;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Output, Stdio};

use lab::{experiment, fatal_error, heal, inject, leave_marker, step, Lab};
use tumult_lake::{AnalyticsStore, Store};

/// Env var that makes [`daemon_stand_in`] hold the lake at its path.
const HOLD_LAKE: &str = "TUMULT_LAKE_LOCK_HOLD";
/// What the stand-in prints when it holds the lake.
const HELD: &str = "LAKE_LOCK_STAND_IN::HELD";
/// What the error of a refused write says.
const IN_USE: &str = "in use by another Tumult process";

/// Not a test of its own: the stand-in for the daemon. Run without
/// [`HOLD_LAKE`] it does nothing. With it, it opens the lake at that path
/// as the daemon does and holds it until its stdin closes.
#[test]
fn daemon_stand_in() {
    let Some(lake) = std::env::var_os(HOLD_LAKE) else {
        return;
    };
    let store = Store::open(Path::new(&lake)).expect("the stand-in opens the lake");
    let writer = store.writer().expect("the stand-in writes the lake");
    drop(store.read_only().expect("the stand-in reads the lake"));
    println!("{HELD}");
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).expect("read stdin");
    assert!(
        writer.schema_version().is_ok(),
        "the stand-in held the lake"
    );
}

/// The stand-in, running.
struct Daemon {
    process: Child,
    _stdout: BufReader<ChildStdout>,
}

impl Daemon {
    fn hold(lake: &Path) -> Self {
        let mut process = Command::new(std::env::current_exe().expect("current test exe"))
            .args(["--exact", "daemon_stand_in", "--nocapture"])
            .env(HOLD_LAKE, lake)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn the stand-in");
        let mut stdout = BufReader::new(process.stdout.take().expect("stand-in stdout"));
        let held = (&mut stdout)
            .lines()
            .map(|line| line.expect("stand-in stdout"))
            .any(|line| line.contains(HELD));
        assert!(held, "the stand-in holds the lake");
        Self {
            process,
            _stdout: stdout,
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Closing stdin lets the stand-in go; a kill is the fallback for a
        // stand-in that does not end. Cleanup of a test: nothing to report.
        drop(self.process.stdin.take());
        if self.process.wait().is_err() {
            let _ = self.process.kill();
        }
    }
}

/// A lab whose lake holds one run, and a Parquet export of it.
fn seeded_lab() -> Lab {
    let lab = Lab::with_state("ok");
    let store = AnalyticsStore::open(&lab.path("lake.duckdb")).expect("the lake");
    let journal = tumult_lake::duckdb_store::sample_journal(
        "run-1",
        tumult_core::types::ExperimentStatus::Completed,
    );
    store.ingest_journal(&journal).expect("a run in the lake");
    drop(store);
    let exported = lab.tumult(&["store", "export", "--output", "export"]);
    assert!(exported.status.success(), "{}", stderr(&exported));
    drop(AnalyticsStore::open(&lab.path("legacy.duckdb")).expect("a legacy store"));
    std::fs::write(
        lab.path("topology.toml"),
        "[[service]]\nname = \"api\"\ndepends_on = [\"db\"]\n\n[[service]]\nname = \"db\"\n",
    )
    .expect("a topology");
    std::fs::write(lab.path("policy.toml"), "[autopilot]\nenabled = true\n").expect("a policy");
    std::fs::write(
        lab.path("experiment.toon"),
        experiment(&[inject(), heal()].concat(), &leave_marker()),
    )
    .expect("an experiment");
    // A GameDay whose one step leaves the file `ran`.
    std::fs::write(
        lab.path("marks.toon"),
        experiment(&step("mark", "action", "touch ran"), &leave_marker()),
    )
    .expect("an experiment that marks");
    std::fs::write(
        lab.path("lab.gameday.toon"),
        "title: Marks\ndescription: One step that leaves a file\n\n\
         experiments[1]:\n  - path: marks.toon\n",
    )
    .expect("a GameDay");
    lab
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The commands that write the lake.
const WRITES: &[&[&str]] = &[
    &["run", "experiment.toon", "--journal-path", "journal.toon"],
    &["gameday", "run", "lab.gameday.toon"],
    &["import", "export"],
    &["topology", "import", "topology.toml"],
    &["chaosgraph", "coverage-gaps", "--refresh"],
    &["store", "purge", "--older-than-days", "3650"],
    &["store", "import-legacy", "--analytics-db", "legacy.duckdb"],
    &["store", "backup", "--output", "backup"],
    &["autopilot", "once", "--policy", "policy.toml"],
    &["autopilot", "notify-change", "--service", "api"],
    &["autopilot", "deny", "no-such-decision"],
    &["agentic", "smoke", "--journal", "agentic.toon"],
];

#[test]
fn every_write_command_is_refused_while_the_daemon_holds_the_lake() {
    let lab = seeded_lab();
    let lake = lab.path("lake.duckdb");
    let daemon = Daemon::hold(&lake);

    let not_refused: Vec<String> = WRITES
        .iter()
        .filter_map(|args| {
            let output = lab.tumult(args);
            let error = fatal_error(&output.stderr);
            let refused = !output.status.success()
                && error.contains(IN_USE)
                && error.contains(&lake.display().to_string());
            (!refused).then(|| {
                format!(
                    "tumult {}: exit {:?}, error {error:?}",
                    args.join(" "),
                    output.status.code()
                )
            })
        })
        .collect();
    assert!(
        not_refused.is_empty(),
        "every write is refused with an error that names the lake:\n{}",
        not_refused.join("\n")
    );
    assert!(
        !lab.path("backup").exists(),
        "a refused backup leaves no bundle"
    );
    assert!(
        !lab.path("journal.toon").exists(),
        "a refused run writes no journal"
    );
    assert!(!lab.path("ran").exists(), "a refused GameDay runs no step");
    assert!(
        !lab.path("lab.gameday.journal.toon").exists(),
        "a refused GameDay writes no journal"
    );
    assert!(
        lab.path("agentic.toon").exists(),
        "a refused agentic smoke has written its journal first"
    );
    let reference = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/guides/cli-reference.md"),
    )
    .expect("the CLI reference");
    let reference = reference.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        reference.contains("Only the `agentic` commands have written their journal file by then"),
        "the CLI reference says so"
    );
    assert_eq!(
        std::fs::read_to_string(lab.path("state")).unwrap(),
        "ok\n",
        "a refused run touches no target"
    );

    drop(daemon);
}

#[test]
fn a_refused_run_names_the_way_through_the_daemon() {
    let lab = seeded_lab();
    let daemon = Daemon::hold(&lab.path("lake.duckdb"));

    for args in [
        &["run", "experiment.toon", "--journal-path", "journal.toon"][..],
        &["gameday", "run", "lab.gameday.toon"],
    ] {
        let output = lab.tumult(args);

        let error = fatal_error(&output.stderr);
        assert!(error.contains("TUMULT_DAEMON_URL"), "{args:?}: {error}");
        assert!(
            error.contains("POST /api/import/journal"),
            "{args:?}: {error}"
        );
        assert!(error.contains("--no-ingest"), "{args:?}: {error}");
    }
    drop(daemon);
}

/// A change is recorded through the daemon, and autopilot reads it only
/// in a pass that opens the lake itself. So the guides that promise
/// autopilot reads recorded changes say to stop the daemon for the pass.
#[test]
fn the_guides_say_an_autopilot_pass_reads_recorded_changes_only_with_the_daemon_stopped() {
    let lab = seeded_lab();
    let daemon = Daemon::hold(&lab.path("lake.duckdb"));
    let output = lab.tumult(&["autopilot", "once", "--policy", "policy.toml"]);
    drop(daemon);
    assert!(
        fatal_error(&output.stderr).contains(IN_USE),
        "{}",
        stderr(&output)
    );

    for page in ["autopilot.md", "retest-after-change.md"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../docs/guides")
            .join(page);
        let text = std::fs::read_to_string(&path).expect("the guide");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            text.contains("stop tumultd")
                && text.contains("start tumultd again")
                && text.contains("(cli-reference.md#one-writer-per-lake)"),
            "{page} says to stop tumultd for the pass"
        );
    }
}

#[test]
fn a_run_that_does_not_write_the_lake_itself_starts_beside_the_daemon() {
    let lab = seeded_lab();
    let daemon = Daemon::hold(&lab.path("lake.duckdb"));
    let run = |journal: &str, more: &[&str]| {
        let mut args = vec!["run", "experiment.toon", "--journal-path", journal];
        args.extend_from_slice(more);
        lab.command(&args)
    };

    let no_ingest = run("no-ingest.toon", &["--no-ingest"]).output().unwrap();
    assert!(no_ingest.status.success(), "{}", stderr(&no_ingest));
    let baseline = run("baseline.toon", &["--baseline-mode", "only"])
        .output()
        .unwrap();
    assert!(baseline.status.success(), "{}", stderr(&baseline));
    let gameday = lab.tumult(&["gameday", "run", "lab.gameday.toon", "--no-ingest"]);
    assert!(gameday.status.success(), "{}", stderr(&gameday));
    assert!(lab.path("ran").exists(), "the GameDay ran its step");
    drop(daemon);
}

#[test]
fn a_run_whose_daemon_does_not_answer_and_whose_lake_is_held_exits_1_and_says_it_was_not_stored() {
    let lab = seeded_lab();
    let lake = lab.path("lake.duckdb");
    let daemon = Daemon::hold(&lake);
    // A closed loopback port: no daemon answers there. The run starts, and
    // its fallback write into the lake is refused.
    let nobody = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap();

    let output = lab
        .command(&["run", "experiment.toon", "--journal-path", "journal.toon"])
        .env("TUMULT_DAEMON_URL", format!("http://{nobody}"))
        .output()
        .unwrap();

    let said = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{said}");
    let line = said
        .lines()
        .find(|line| line.starts_with("the run was not stored"))
        .unwrap_or_else(|| panic!("no line says the run was not stored: {said}"));
    assert!(line.contains(&format!("http://{nobody}")), "{line}");
    assert!(line.contains(IN_USE), "{line}");
    assert!(line.contains(&lake.display().to_string()), "{line}");
    assert!(line.ends_with("Its journal is at journal.toon"), "{line}");
    assert!(lab.path("journal.toon").is_file(), "the journal is written");
    drop(daemon);
}

#[test]
fn store_restore_is_refused_while_the_daemon_holds_its_destination() {
    let lab = seeded_lab();
    let backed_up = lab.tumult(&["store", "backup", "--output", "backup"]);
    assert!(backed_up.status.success(), "{}", stderr(&backed_up));
    // The daemon holds a lake whose file was removed under it: the path is
    // free on disk and still has a writer.
    let destination = lab.path("restored.duckdb");
    let daemon = Daemon::hold(&destination);
    std::fs::remove_file(&destination).unwrap();
    let wal = lab.path("restored.duckdb.wal");
    if wal.exists() {
        std::fs::remove_file(&wal).unwrap();
    }

    let output = lab.tumult(&[
        "store",
        "restore",
        "--input",
        "backup",
        "--output",
        "restored.duckdb",
    ]);

    let error = fatal_error(&output.stderr);
    assert!(
        !output.status.success() && error.contains(IN_USE),
        "{}",
        stderr(&output)
    );
    assert!(!destination.exists(), "a refused restore writes no lake");
    drop(daemon);
}

#[test]
fn a_suggestion_beside_the_daemon_names_the_way_through_it() {
    let lab = seeded_lab();
    let lake = lab.path("lake.duckdb");
    let daemon = Daemon::hold(&lake);

    let output = lab.tumult(&["topology", "suggest"]);

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{}", stderr(&output));
    assert!(error.contains(IN_USE), "{error}");
    assert!(error.contains(&lake.display().to_string()), "{error}");
    assert!(error.contains("TUMULT_DAEMON_URL"), "{error}");
    assert!(error.contains("GET /api/topology/suggest"), "{error}");
    assert!(output.stdout.is_empty(), "nothing is suggested");
    drop(daemon);
}

/// The commands that only read the lake.
const READS: &[&[&str]] = &[
    &["store", "stats"],
    &["store", "export", "--output", "export-beside"],
    &["store", "path"],
    &["analyze"],
    &["analyze", "--query", "SELECT count(*) FROM experiments"],
    &["chaosgraph", "query", "--kind", "experiment"],
    &["chaosgraph", "coverage-gaps"],
    &["topology", "map"],
    &["topology", "lineage"],
    &["topology", "recommend"],
    &["autopilot", "status"],
    &["autopilot", "export", "autopilot-export"],
    &["recommend"],
];

#[test]
fn every_read_command_works_beside_the_daemon() {
    let lab = seeded_lab();
    let daemon = Daemon::hold(&lab.path("lake.duckdb"));

    let failed: Vec<String> = READS
        .iter()
        .filter_map(|args| {
            let output = lab.tumult(args);
            (!output.status.success())
                .then(|| format!("tumult {}: {}", args.join(" "), stderr(&output)))
        })
        .collect();
    assert!(
        failed.is_empty(),
        "every read works beside the daemon:\n{}",
        failed.join("\n")
    );
    for written in [
        "export-beside/experiments.parquet",
        "autopilot-export/autopilot_decisions.parquet",
    ] {
        assert!(
            lab.path(written).is_file(),
            "an export beside the daemon wrote {written}"
        );
    }
    drop(daemon);
}
