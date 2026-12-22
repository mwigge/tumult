//! What a look at the processes of a run may not miss, and may not read as
//! "nothing is left".
#![cfg(target_os = "linux")]

use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Duration;

use tumult_core::runner::{ActivityExecutor as _, NotEnded, RunTraces};

fn an_executor() -> tumult_exec::ProviderExecutor {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    tumult_exec::ProviderExecutor::new(
        std::sync::Arc::new(policy),
        std::collections::HashMap::new(),
    )
}

/// The folder of the run that a step finds in `TUMULT_RUN_DIR`.
fn run_folder(traces: &RunTraces) -> PathBuf {
    traces.folder.join("0/run")
}

/// The fields of the stat of `pid` after the name.
fn stat(pid: u32) -> Vec<String> {
    let stat = std::fs::read(format!("/proc/{pid}/stat")).expect("a process");
    let stat = String::from_utf8_lossy(&stat).into_owned();
    let rest = stat.rsplit_once(')').expect("a name").1;
    rest.split_whitespace().map(str::to_string).collect()
}

fn a_moment() {
    // sleep: a started process execs a moment later.
    std::thread::sleep(Duration::from_millis(300));
}

/// End `child`, and whether it ran until now.
fn end(mut child: Child) -> bool {
    let ran = child.try_wait().expect("ask").is_none();
    child.kill().expect("end it");
    child.wait().expect("reap it");
    ran
}

/// The kernel keeps 15 bytes of the name of a program, so it can cut a letter
/// in two.
#[test]
fn a_program_whose_name_is_cut_in_a_letter_is_found() {
    let dir = tempfile::tempdir().expect("a temp dir");
    for name in ["last-generatorö", "fourteen-lettå", "mätarens-väckare"] {
        let executor = an_executor();
        let traces = executor.traces().expect("folders").expect("traces");
        let program = dir.path().join(name);
        // A link: the name of a program is the one it was started by.
        std::os::unix::fs::symlink("/usr/bin/sleep", &program).expect("a program");
        let child = tumult_core::spawn::alone(|| {
            Command::new(&program)
                .arg0("sleep")
                .arg("60")
                .env("TUMULT_RUN_DIR", run_folder(&traces))
                .spawn()
        })
        .expect("a process of the run");
        a_moment();

        let said = executor.end_own();

        assert!(end(child), "{name}: it was signalled without a claim");
        assert!(
            matches!(said, Err(NotEnded::StillRuns(_))),
            "{name}: {said:?}"
        );
    }
}

/// The main thread of a program ended, and its other threads work on.
#[test]
fn a_program_whose_main_thread_ended_is_found() {
    const WORKS_ON: &str = "import ctypes, threading, time\n\
        threading.Thread(target=lambda: time.sleep(60)).start()\n\
        time.sleep(0.1)\n\
        ctypes.CDLL(None).pthread_exit(None)";
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    let child = Command::new("python3")
        .args(["-c", WORKS_ON])
        .env("TUMULT_RUN_DIR", run_folder(&traces))
        .spawn()
        .expect("python3");
    for _ in 0..100 {
        if stat(child.id())[0] == "Z" {
            break;
        }
        // sleep: poll interval of a bounded wait for the end of the thread.
        std::thread::sleep(Duration::from_millis(50));
    }
    let seen = stat(child.id());

    let said = executor.end_own();

    assert!(end(child), "it was signalled without a claim");
    assert_eq!(seen[0], "Z", "its main thread ended: {seen:?}");
    assert!(matches!(said, Err(NotEnded::StillRuns(_))), "{said:?}");
}

/// Claims that can not be read, or that are too many to read, may name a
/// session that runs.
#[test]
fn claims_that_can_not_be_read_do_not_tell() {
    use std::os::unix::fs::PermissionsExt as _;
    for how in ["closed", "too many names", "a file"] {
        let executor = an_executor();
        let traces = executor.traces().expect("folders").expect("traces");
        let sessions = run_folder(&traces).join("sessions");
        std::fs::create_dir_all(&sessions).expect("the claims");
        match how {
            "closed" => {
                std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(0o000))
                    .expect("a mode");
            }
            "too many names" => {
                for other in 0..3000 {
                    std::fs::write(sessions.join(format!("x{other}")), "").expect("a name");
                }
            }
            _ => {
                std::fs::remove_dir(&sessions).expect("no folder");
                std::fs::write(&sessions, "").expect("a file");
            }
        }

        let said = executor.end_own();

        if how == "closed" {
            std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(0o700))
                .expect("a mode");
        }
        assert!(matches!(said, Err(NotEnded::Unknown(_))), "{how}: {said:?}");
    }
}
