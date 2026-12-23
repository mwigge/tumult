//! What a clean run may not remove with its folders, and what it says when a
//! part of them stays.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use tumult_core::runner::{ActivityExecutor as _, RunTraces};
use tumult_core::tool_policy::SERVICE_ONLY;
use tumult_test_utils::{bind, in_a_mount_space};

fn an_executor() -> tumult_exec::ProviderExecutor {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    tumult_exec::ProviderExecutor::new(
        std::sync::Arc::new(policy),
        std::collections::HashMap::new(),
    )
}

/// A folder in each of the two folders of a run: the private one, and the one
/// with the `HOME` of the steps.
fn a_folder_in_each(traces: &RunTraces) -> [PathBuf; 2] {
    let home = traces.home.as_ref().expect("a home");
    [traces.folder.join("0/run/x"), home.join("home/x")].map(|folder| {
        std::fs::create_dir_all(&folder).expect("a folder");
        folder
    })
}

/// The end of a run that left nothing: what the log says of its two folders,
/// which both stay.
fn end_with_both_left(executor: tumult_exec::ProviderExecutor, traces: &RunTraces) -> Vec<String> {
    let logs = tumult_otel::logging::testing::capture_json(tracing::Level::DEBUG, || {
        assert_eq!(executor.end_own(), Ok(()));
        drop(executor);
    });
    let said = logs.named("run.folder.not_removed");
    let home = traces.home.as_ref().expect("a home");
    assert_eq!(said.len(), 2, "one line for each folder: {}", logs.raw);
    for folder in [&traces.folder, home] {
        let named = folder.display().to_string();
        assert!(folder.exists());
        assert!(
            said.iter().any(|event| event["file.path"] == named),
            "{}",
            logs.raw
        );
    }
    said.iter()
        .map(|event| {
            assert_eq!(event["target"], SERVICE_ONLY);
            event["error.message"].as_str().expect("why").to_string()
        })
        .collect()
}

/// A step mounted something in the folders of its run and did not unmount it.
/// A bind mount of the same file system is one too.
#[test]
fn the_end_of_a_run_never_empties_what_a_step_mounted() {
    if !in_a_mount_space("the_end_of_a_run_never_empties_what_a_step_mounted") {
        return;
    }
    let outside = tempfile::tempdir().expect("a folder of somebody else");
    std::fs::create_dir(outside.path().join("deep")).expect("a folder");
    let file = outside.path().join("deep/a");
    std::fs::write(&file, "data").expect("a file");
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    for at in a_folder_in_each(&traces) {
        bind(outside.path(), &at);
    }

    let said = end_with_both_left(executor, &traces);

    assert!(file.exists(), "the mounted folder was emptied: {said:?}");
    for why in said {
        assert!(why.contains("something is mounted at \"x\""), "{why}");
    }
}

/// A step can leave a folder that nobody may write, as the module cache of Go.
#[test]
fn a_folder_that_a_clean_run_can_not_remove_is_in_the_log() {
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    let mode = |mode: u32| std::fs::Permissions::from_mode(mode);
    let locked = a_folder_in_each(&traces);
    for folder in &locked {
        std::fs::write(folder.join("a"), "x").expect("a file");
        std::fs::set_permissions(folder, mode(0o555)).expect("a mode");
    }

    let said = end_with_both_left(executor, &traces);

    for folder in &locked {
        std::fs::set_permissions(folder, mode(0o755)).expect("a mode");
    }
    std::fs::remove_dir_all(&traces.folder).expect("it goes");
    std::fs::remove_dir_all(traces.home.expect("a home")).expect("it goes");
    assert!(said[0].contains("Permission denied"), "{said:?}");
}
