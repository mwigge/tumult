//! A container ends with its process 1. When that one was a known init that
//! waited for the service, the restart took every process of the run with it.
//! Each container here is a pid space of its own, and the stand-in for an
//! init is a shell under that name.
#![cfg(target_os = "linux")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use tumult_core::runner::{ActivityExecutor as _, NotEnded, RunTraces};

/// What this test does inside a pid space: `run`, `same` or `recover`.
const PART: &str = "TUMULT_TEST_PART";
/// The file for the traces of the run.
const TRACES: &str = "TUMULT_TEST_TRACES";
/// The file for what the recovery said.
const SAID: &str = "TUMULT_TEST_SAID";

/// The service is the child that process 1 waits for, as in our images.
const DIRECT: &str = "\"$0\" \"$@\"; exit $?";
/// The child that process 1 waits for is a shell that starts the service.
const BEHIND_A_SHELL: &str = "sh -c '\"$0\" \"$@\"; exit $?' \"$0\" \"$@\"; exit $?";
/// Process 1 waits for another child, and got the service when its shell
/// ended.
const LEFT_ALONE: &str = "sh -c 'until [ -s \"$TUMULT_TEST_TRACES\" ]; do sleep 0.05; done' & \
     MAIN=$!; sh -c '\"$0\" \"$@\" & exit 0' \"$0\" \"$@\"; wait $MAIN";

fn an_executor() -> tumult_exec::ProviderExecutor {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    tumult_exec::ProviderExecutor::new(
        std::sync::Arc::new(policy),
        std::collections::HashMap::new(),
    )
}

/// The file that the variable `name` names.
fn file_of(name: &str) -> PathBuf {
    std::env::var_os(name).expect("a file").into()
}

/// Write `text` as a whole: another process waits for the file.
fn write_whole(path: &Path, text: &str) {
    let part = path.with_extension("part");
    std::fs::write(&part, text).expect("a file");
    std::fs::rename(part, path).expect("the file as a whole");
}

fn parent() -> i32 {
    // SAFETY: getppid takes nothing and can not fail.
    unsafe { libc::getppid() }
}

/// The `part` of the test that runs inside a pid space.
fn inside(part: &str) {
    let space = std::fs::read_link("/proc/self/ns/pid").expect("a pid space");
    assert_ne!(space.to_str(), Some("pid:[4026531836]"));
    let executor = an_executor();
    if part == "recover" {
        let traces = std::fs::read(file_of(TRACES)).expect("the traces");
        let traces: RunTraces = serde_json::from_slice(&traces).expect("the traces");
        let said = match executor.end_left_behind(&traces) {
            Ok(()) => "gone",
            Err(NotEnded::Unknown(_)) => "can not tell",
            Err(NotEnded::StillRuns(_)) => "still runs",
        };
        write_whole(&file_of(SAID), said);
        return;
    }
    if part == "left alone" {
        let begun = Instant::now();
        while parent() != 1 && begun.elapsed() < Duration::from_secs(10) {
            // sleep: poll interval; the shell that started this one ends.
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(parent(), 1, "process 1 got this one");
    }
    let traces = executor.traces().expect("folders").expect("traces");
    if part == "same" {
        let mut session = Command::new("setsid")
            .args(["sleep", "60"])
            .spawn()
            .expect("a session that does not show the run");
        // sleep: setsid execs sleep, which then leads its session.
        std::thread::sleep(Duration::from_millis(200));
        let claims = traces.folder.join("0/run/sessions");
        std::fs::create_dir_all(&claims).expect("the claims");
        std::fs::write(claims.join(session.id().to_string()), "").expect("a claim");
        let said = an_executor().end_left_behind(&traces);
        session.kill().expect("end it");
        session.wait().expect("reap it");
        assert!(said.is_err(), "the claims of this place count: {said:?}");
    }
    let traces = serde_json::to_string(&traces).expect("the traces");
    write_whole(&file_of(TRACES), &traces);
}

/// Run the `part` in a new pid space whose process 1 is `init`, a shell that
/// runs `script`. `None` when this machine gives no user namespace.
fn in_a_container(dir: &Path, init: &Path, script: &str, part: &str) -> Option<()> {
    let ran = Command::new("unshare")
        .args(["--user", "--map-root-user", "--pid", "--fork"])
        .arg("--mount-proc")
        .arg(init)
        .args(["-c", script])
        .arg(std::env::current_exe().expect("this test"))
        .args(["--exact", NAME, "--nocapture"])
        .env(PART, part)
        .env(TRACES, dir.join("traces"))
        .env(SAID, dir.join("said"))
        .output()
        .expect("run unshare");
    let said = String::from_utf8_lossy(&ran.stderr).into_owned();
    if !ran.status.success() && said.contains("unshare:") {
        assert!(
            std::env::var_os("CI").is_none(),
            "this runner gives no user namespace: {said}"
        );
        let _ = writeln!(std::io::stderr(), "NOT RUN: no user namespace: {said}");
        return None;
    }
    let output = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success(), "{part}: {output}{said}");
    Some(())
}

const NAME: &str = "a_restart_took_the_run_with_it_only_when_its_init_waited_for_the_service";

#[test]
fn a_restart_took_the_run_with_it_only_when_its_init_waited_for_the_service() {
    if let Ok(part) = std::env::var(PART) {
        return inside(&part);
    }
    let shell = std::fs::canonicalize("/bin/sh").expect("a shell");
    for (init, script, part, want) in [
        ("tini", DIRECT, "run", "gone"),
        ("tini", DIRECT, "same", "gone"),
        ("an-init", DIRECT, "run", "can not tell"),
        ("tini", BEHIND_A_SHELL, "run", "can not tell"),
        ("tini", LEFT_ALONE, "left alone", "can not tell"),
    ] {
        let dir = tempfile::tempdir().expect("a temp dir");
        let init = dir.path().join(init);
        std::fs::copy(&shell, &init).expect("a stand-in for an init");
        let what = format!("{} {part}: {script}", init.display());

        if in_a_container(dir.path(), &init, script, part).is_none() {
            return;
        }
        in_a_container(dir.path(), &init, DIRECT, "recover");

        let said = std::fs::read_to_string(dir.path().join("said")).expect("an answer");
        assert_eq!(said, want, "{what}");
    }
}
