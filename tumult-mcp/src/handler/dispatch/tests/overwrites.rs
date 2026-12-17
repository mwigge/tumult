//! What a call may write over: the journal of an earlier run, with `force`.
//! No report replaces a file, and no tool writes to the lake.

use std::path::Path;

use super::*;

/// Call `tool` and give what came back, as a refusal (`Err`) or an answer.
async fn call(
    root: &Path,
    tool: &str,
    arguments: serde_json::Value,
) -> std::result::Result<String, String> {
    match open_handler(root)
        .handle_call_tool_request(call_params(tool, arguments, None), stub_runtime())
        .await
    {
        Err(error) => Err(error.to_string()),
        Ok(result) if result.is_error == Some(true) => Err(result_text(&result)),
        Ok(result) => Ok(result_text(&result)),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_is_not_written_over_a_file_that_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    crate::tools::test_support::write_run_journal(tmp.path());
    let journal = std::fs::read(tmp.path().join("journal.toon")).unwrap();
    let experiment = std::fs::read(tmp.path().join("test.toon")).unwrap();

    for (output, kept) in [("test.toon", &experiment), ("journal.toon", &journal)] {
        let refused = call(
            tmp.path(),
            "tumult_report",
            serde_json::json!({"journal_path": "journal.toon", "output_path": output}),
        )
        .await;

        assert!(
            &std::fs::read(tmp.path().join(output)).unwrap() == kept,
            "{output} was replaced"
        );
        let text = refused.expect_err("the report is refused");
        assert!(text.contains("already exists"), "{text}");
        assert!(text.contains("another output_path"), "{text}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn force_of_a_run_replaces_a_journal_and_no_other_file() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let mark = tmp.path().join("ran");
    crate::tools::test_support::write_marking_experiment(tmp.path(), &mark);
    let experiment = std::fs::read(tmp.path().join("test.toon")).unwrap();
    std::fs::write(tmp.path().join("notes.txt"), "kept by hand").unwrap();
    std::fs::write(tmp.path().join("bytes.bin"), [0xff, 0xfe, 0x00]).unwrap();
    let forced = |journal_path: &str| {
        call(
            tmp.path(),
            "tumult_run_experiment",
            serde_json::json!({
                "experiment_path": "test.toon", "journal_path": journal_path, "force": true,
            }),
        )
    };

    for other in ["test.toon", "notes.txt", "bytes.bin"] {
        let refused = forced(other).await;
        assert!(!mark.exists(), "{other}: the fault ran: {refused:?}");
        let text = refused.expect_err("the run is refused");
        assert!(text.contains("is not a journal"), "{other}: {text}");
    }
    assert_eq!(
        std::fs::read(tmp.path().join("test.toon")).unwrap(),
        experiment
    );
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("notes.txt")).unwrap(),
        "kept by hand"
    );

    for _ in 0..2 {
        forced("run.toon").await.expect("a journal is replaced");
    }
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "run\nrun\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn force_of_a_gameday_replaces_a_gameday_journal_and_no_other_file() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let mark = tmp.path().join("ran");
    crate::tools::test_support::write_marking_experiment(tmp.path(), &mark);
    std::fs::write(
        tmp.path().join("day.gameday.toon"),
        "title: A day\nexperiments[1]:\n  - path: test.toon\n    compliance_maps[0]:\n",
    )
    .unwrap();
    let journal = tmp.path().join("day.gameday.journal.toon");
    std::fs::copy(tmp.path().join("test.toon"), &journal).unwrap();
    let forced = || {
        call(
            tmp.path(),
            "tumult_gameday_run",
            serde_json::json!({"gameday_path": "day.gameday.toon", "force": true}),
        )
    };

    let refused = forced().await;
    assert!(!mark.exists(), "the fault ran: {refused:?}");
    let text = refused.expect_err("the day is refused");
    assert!(text.contains("is not a GameDay journal"), "{text}");

    std::fs::remove_file(&journal).unwrap();
    for _ in 0..2 {
        forced().await.expect("a GameDay journal is replaced");
    }
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "run\nrun\n");
}

/// Each tool that writes a file, told to write it at `output`.
fn writes_to(output: &str) -> Vec<(&'static str, serde_json::Value)> {
    vec![
        (
            "tumult_run_experiment",
            serde_json::json!({
                "experiment_path": "test.toon", "journal_path": output, "force": true,
            }),
        ),
        (
            "tumult_report",
            serde_json::json!({"journal_path": "run.toon", "output_path": output}),
        ),
        (
            "tumult_create_experiment",
            serde_json::json!({"output_path": output}),
        ),
        (
            "tumult_autopilot_export",
            serde_json::json!({"dir": output}),
        ),
    ]
}

/// The lake is in the workspace here, as a server that starts in the folder
/// of its lake has it. `DuckDB` replays a write-ahead log it finds next to
/// the lake, so that name is kept free too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_tool_writes_a_file_at_the_path_of_the_lake() {
    let tmp = tempfile::tempdir().unwrap();
    let mut env = private_home(tmp.path());
    let mark = tmp.path().join("ran");
    let journal = crate::tools::test_support::write_run_journal(tmp.path());
    std::fs::rename(journal, tmp.path().join("run.toon")).unwrap();
    crate::tools::test_support::write_marking_experiment(tmp.path(), &mark);
    let lake = tmp.path().join("store.duckdb");

    // First a lake that is not made yet, then one with rows.
    for made in [false, true] {
        env.set("TUMULT_LAKE_PATH", &lake);
        if made {
            drop(tumult_lake::AnalyticsStore::open(&lake).unwrap());
        }
        let before = std::fs::read(&lake).ok();
        assert_eq!(before.is_some(), made);
        for name in ["store.duckdb", "store.duckdb.wal"] {
            for (tool, arguments) in writes_to(name) {
                let refused = call(tmp.path(), tool, arguments).await;
                let text = refused.expect_err("the call is refused");
                assert!(text.contains("the lake"), "{tool} {name}: {text}");
                assert_eq!(std::fs::read(&lake).ok(), before, "{tool} {name}");
                assert!(!tmp.path().join("store.duckdb.wal").exists(), "{tool}");
            }
        }
    }
    assert!(!mark.exists(), "a step ran");
}

/// A guard: `DuckDB` puts a new file in the place of the link.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_export_does_not_write_through_a_link_to_the_lake() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let workspace = tmp.path().join("workspace");
    let exports = workspace.join("exports");
    std::fs::create_dir_all(&exports).unwrap();
    let lake = tmp.path().join("lake.duckdb");
    drop(tumult_lake::AnalyticsStore::open(&lake).unwrap());
    let before = std::fs::read(&lake).unwrap();
    for table in ["autopilot_decisions", "autopilot_events"] {
        std::os::unix::fs::symlink(&lake, exports.join(format!("{table}.parquet"))).unwrap();
    }

    let exported = call(
        &workspace,
        "tumult_autopilot_export",
        serde_json::json!({"dir": "exports"}),
    )
    .await;

    assert!(
        std::fs::read(&lake).unwrap() == before,
        "the lake was replaced: {exported:?}"
    );
}
