//! One verdict and one pass rate for the same runs, read from their
//! journals and read from the lake.
//!
//! Six runs end in each way a run can end: one passed, one failed, one
//! deviated because its hypothesis did not hold, one was halted, one
//! aborted and one interrupted. Their journals are in a folder, and the
//! same journals are in a lake in a temp dir. The core reads the journals:
//! the verdict of each run, the pass rate of `tumult compliance` and of a
//! game day. The lake reads its rows: `tumult_lake::run_verdict`, its SQL
//! twin, and the run tally of the web and of `tumult analyze`. On both
//! sides an aborted or interrupted run proves nothing, so one run passed
//! of the four judged: 25%.

use std::path::{Path, PathBuf};
use std::process::Command;

use tumult_core::compliance::ComplianceSignals;
use tumult_core::types::{ExperimentStatus, HypothesisResult, Journal, RunTally, RunVerdict};
use tumult_lake::AnalyticsStore;

/// Each run: its id and the status it ended with.
fn endings() -> [(&'static str, ExperimentStatus); 6] {
    [
        ("run-1-passed", ExperimentStatus::Completed),
        ("run-2-failed", ExperimentStatus::Failed),
        ("run-3-not-held", ExperimentStatus::Deviated),
        ("run-4-halted", ExperimentStatus::Halted),
        ("run-5-aborted", ExperimentStatus::Aborted),
        ("run-6-interrupted", ExperimentStatus::Interrupted),
    ]
}

/// A folder in `dir` with the journal of each run, and the journals as
/// the core reads them back, in the order of their ids.
fn journals_in(dir: &Path) -> (PathBuf, Vec<Journal>) {
    let folder = dir.join("journals");
    std::fs::create_dir_all(&folder).expect("a journals folder");
    let mut journals = Vec::new();
    for (id, status) in endings() {
        let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
        if journal.status == ExperimentStatus::Deviated {
            journal.steady_state_after = Some(HypothesisResult {
                title: "the service answers".into(),
                met: false,
                probe_results: vec![],
            });
        }
        let path = folder.join(format!("{id}.toon"));
        tumult_core::journal::write_journal(&journal, &path).expect("a written journal");
        journals.push(tumult_core::journal::read_journal(&path).expect("a journal read back"));
    }
    (folder, journals)
}

/// A lake in `dir` that holds `journals`.
fn lake_of(dir: &Path, journals: &[Journal]) -> AnalyticsStore {
    let store = AnalyticsStore::open(&dir.join("lake.duckdb")).expect("a new lake");
    for journal in journals {
        store.ingest_journal(journal).expect("a stored run");
    }
    store
}

/// The core verdict in the terms of the lake.
fn in_lake_terms(verdict: RunVerdict) -> tumult_lake::RunVerdict {
    match verdict {
        RunVerdict::Pass => tumult_lake::RunVerdict::Pass,
        RunVerdict::Fail => tumult_lake::RunVerdict::Fail,
        RunVerdict::NoEvidence => tumult_lake::RunVerdict::NoEvidence,
    }
}

#[test]
fn the_core_and_the_lake_give_one_verdict_for_every_run() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let (_, journals) = journals_in(dir.path());
    let store = lake_of(dir.path(), &journals);

    let rows = store
        .query(&format!(
            "SELECT experiment_id, status, {} FROM experiments ORDER BY experiment_id",
            tumult_lake::run_verdict_sql("status")
        ))
        .expect("the stored runs");

    assert_eq!(rows.len(), journals.len(), "{rows:?}");
    for (journal, row) in journals.iter().zip(&rows) {
        assert_eq!(row[0], journal.experiment_id);
        let core = in_lake_terms(journal.status.verdict());
        assert_eq!(tumult_lake::run_verdict(&row[1]), Some(core), "{}", row[0]);
        assert_eq!(row[2], core.as_str(), "{}", row[0]);
    }
}

#[test]
fn the_pass_rates_of_the_journals_are_the_pass_rate_of_the_lake() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let (_, journals) = journals_in(dir.path());
    let store = lake_of(dir.path(), &journals);
    let mut signals = ComplianceSignals::default();
    for journal in &journals {
        signals.accumulate(journal);
    }
    // The tally a game day scores its pass rate with.
    let gameday: RunTally = journals.iter().map(|j| j.status.verdict()).collect();

    let lake = store.run_tally().expect("the tally of the lake");

    assert_eq!(lake.pass_rate, Some(0.25), "{lake:?}");
    for core in [signals.runs, gameday] {
        assert_eq!(
            (core.passed, core.failed, core.no_evidence),
            (lake.passed, lake.failed, lake.no_evidence),
            "{core:?}"
        );
        assert_eq!(core.pass_rate(), lake.pass_rate, "{core:?}");
    }
    assert_eq!(signals.pass_rate(), lake.pass_rate);
}

#[test]
fn tumult_compliance_gives_the_pass_rate_of_the_lake() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let (folder, journals) = journals_in(dir.path());
    let lake = lake_of(dir.path(), &journals)
        .run_tally()
        .expect("the tally of the lake");

    let output = Command::new(env!("CARGO_BIN_EXE_tumult"))
        .arg("compliance")
        .arg(&folder)
        .args(["--framework", "dora"])
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env_remove("TUMULT_LAKE_PATH")
        .env_remove("TUMULT_ANALYTICS_PATH")
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .output()
        .expect("run tumult");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "exit {:?}\nstdout: {stdout}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let rate = lake.pass_rate.expect("a pass rate") * 100.0;
    let line = format!(
        "  Pass rate: {rate:.1}% ({} passed, {} failed, {} with no evidence)\n",
        lake.passed, lake.failed, lake.no_evidence
    );
    assert!(stdout.contains(&line), "want {line:?} in:\n{stdout}");
}
