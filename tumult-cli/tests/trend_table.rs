//! What `tumult trend` prints: a table that fits 100 columns and lines up,
//! and counts that leave no run out.
//!
//! Each test writes journals to a temp dir and runs the binary on them,
//! with a home of its own.

use std::path::Path;
use std::process::Command;

use tumult_core::types::{
    ExperimentStatus, Journal, NfrCriticality, NfrKind, NfrOperator, NfrState, NfrVerdict,
    ObjectiveOutcome,
};

/// A run named `title` that started `second` seconds after `day_s`, in
/// seconds since 1970.
fn run(id: &str, title: &str, day_s: i64, second: i64, status: ExperimentStatus) -> Journal {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.experiment_title = title.into();
    journal.started_at_ns = (day_s + second) * 1_000_000_000;
    journal.ended_at_ns = journal.started_at_ns + 60_000_000_000;
    journal
}

/// Write each journal as `<n>.toon` into `dir`.
fn write(dir: &Path, journals: &[Journal]) {
    for (n, journal) in journals.iter().enumerate() {
        tumult_core::journal::write_journal(journal, &dir.join(format!("{n}.toon")))
            .expect("a journal");
    }
}

/// What `tumult trend <dir> <args>` prints; the run must pass.
fn trend(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_tumult"))
        .arg("trend")
        .arg(dir)
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .output()
        .expect("run tumult");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// The verdict of the RTO of a run with a target of 10 s.
fn rto(state: NfrState, observed: f64, recovered: bool) -> NfrVerdict {
    NfrVerdict {
        nfr_id: "rto".into(),
        kind: NfrKind::Rto,
        metric: "recovery.mttr_s".into(),
        operator: NfrOperator::Lte,
        threshold: 10.0,
        observed: Some(observed),
        state,
        margin: None,
        criticality: NfrCriticality::Blocking,
        recovered: Some(recovered),
        reason: None,
    }
}

/// A run with an RTO of 10 s: back after `back_s`, or not back in the
/// 30.1 s it watched.
fn failover(id: &str, second: i64, back_s: Option<f64>) -> Journal {
    let status = if back_s.is_some() {
        ExperimentStatus::Completed
    } else {
        ExperimentStatus::Deviated
    };
    let mut journal = run(
        id,
        "failover of the orders database",
        1_700_000_000,
        second,
        status,
    );
    let verdict = match back_s {
        Some(mttr_s) => rto(NfrState::Met, mttr_s, true),
        None => rto(NfrState::Breached, 30.1, false),
    };
    journal.objectives = Some(ObjectiveOutcome {
        rto_target_s: Some(10.0),
        rto_measured_s: back_s,
        verdicts: vec![verdict],
        ..ObjectiveOutcome::default()
    });
    journal
}

#[test]
fn the_trend_table_fits_a_hundred_columns_and_its_columns_line_up() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let day_s = 1_796_400_000;
    let mut runs = [
        run(
            "0e1ba80c-2fd2-45af-815e-4201c9c79c81",
            "System information check",
            day_s,
            0,
            ExperimentStatus::Completed,
        ),
        run(
            "99ad2cc3-1e2c-4f68-a4d0-9ef86d6d10a4",
            "A run with a title that is far too long for one line of the table, so it is cut",
            day_s,
            61,
            ExperimentStatus::Deviated,
        ),
        run(
            "3b72b934-a9ae-4e1c-967e-a6d2564630c2",
            "OK run",
            day_s,
            122,
            ExperimentStatus::Interrupted,
        ),
    ];
    for (run, duration_ms) in runs.iter_mut().zip([3, 29_062, 0]) {
        run.duration_ms = duration_ms;
    }
    write(dir.path(), &runs);

    let out = trend(dir.path(), &["--metric", "duration_ms"]);

    assert_eq!(
        out,
        "Loaded 3 journal(s)\n\
         \n\
         Trend: duration_ms (3 data points)\n\
         \n\
         started (UTC)        run       status       duration_ms  title\n\
         -------------------  --------  -----------  -----------  -------------------------------------------\n\
         2026-12-04 16:00:00  0e1ba80c  completed    3            System information check\n\
         2026-12-04 16:01:01  99ad2cc3  deviated     29062        A run with a title that is far too long fo\u{2026}\n\
         2026-12-04 16:02:02  3b72b934  interrupted  0            OK run\n\
         \n\
         Summary: 3 runs, min=0, max=29062, avg=9688.3333\n"
    );
    assert!(out.lines().all(|line| line.chars().count() <= 100), "{out}");
}

#[test]
fn a_recovery_trend_table_fits_a_hundred_columns_with_its_note() {
    let dir = tempfile::tempdir().expect("a temp dir");
    write(
        dir.path(),
        &[
            failover("5c1744ee-8da0-4cb7-84ea-1f2c0de01825", 1, Some(4.0)),
            failover("7806e82e-d4c1-4e14-8146-d65b32052a5f", 3, None),
        ],
    );

    let out = trend(dir.path(), &["--metric", "rto_measured_s"]);

    assert_eq!(
        out,
        "Loaded 2 journal(s)\n\
         \n\
         Trend: rto_measured_s (2 data points)\n\
         \n\
         started (UTC)        run       status     rto_measured_s    note           title\n\
         -------------------  --------  ---------  ----------------  -------------  -------------------------\n\
         2023-11-14 22:13:21  5c1744ee  completed  4.0000                           failover of the orders d\u{2026}\n\
         2023-11-14 22:13:23  7806e82e  deviated   at least 30.1000  not recovered  failover of the orders d\u{2026}\n\
         \n\
         Summary: 1 runs, min=4.0000, max=4.0000, avg=4.0000\n\
         Not recovered: 1 run(s), each shown as a bound and left out of the summary\n"
    );
}

#[test]
fn a_recovery_trend_counts_the_runs_with_no_objective() {
    let dir = tempfile::tempdir().expect("a temp dir");
    write(
        dir.path(),
        &[
            failover("5c1744ee-8da0-4cb7-84ea-1f2c0de01825", 1, Some(4.0)),
            run(
                "plain-1",
                "plain",
                1_700_000_000,
                2,
                ExperimentStatus::Completed,
            ),
            run(
                "plain-2",
                "plain",
                1_700_000_000,
                4,
                ExperimentStatus::Failed,
            ),
        ],
    );

    for metric in ["rto_measured_s", "rto_margin_s"] {
        let out = trend(dir.path(), &["--metric", metric]);
        assert!(
            out.ends_with("\n2 run(s) have no RTO objective\n"),
            "{metric}: {out}"
        );
        let json: serde_json::Value = serde_json::from_str(&trend(
            dir.path(),
            &["--metric", metric, "--format", "json"],
        ))
        .expect("JSON");
        assert_eq!(json["runs_without_objective"], 2, "{metric}: {json}");
        assert_eq!(json["points"].as_array().map(Vec::len), Some(1), "{json}");
    }
    for metric in ["rpo_measured_s", "rpo_margin_s"] {
        let out = trend(dir.path(), &["--metric", metric]);
        assert_eq!(
            out,
            format!(
                "Loaded 3 journal(s)\n\nNo data points for metric: {metric}\n\
                 3 run(s) have no RPO objective\n"
            )
        );
    }
}
