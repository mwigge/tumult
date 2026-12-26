//! A service that starts with `TMPDIR=` has no temp folder by that name. It is
//! the only test of its binary, as it changes the environment.
#![cfg(target_os = "linux")]

use tumult_core::runner::ActivityExecutor as _;

#[test]
fn an_empty_tmpdir_counts_as_not_set() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TMPDIR", "");
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    let executor = tumult_exec::ProviderExecutor::new(
        std::sync::Arc::new(policy),
        std::collections::HashMap::new(),
    );

    let traces = executor.traces().expect("folders").expect("traces");
    let said = executor.end_own();
    drop(executor);

    let home = traces.home.expect("a home");
    for folder in [&traces.folder, &home] {
        assert_eq!(folder.parent(), Some(std::path::Path::new("/tmp")));
        assert!(!folder.exists(), "it goes with the run");
    }
    assert_eq!(said, Ok(()));
}
