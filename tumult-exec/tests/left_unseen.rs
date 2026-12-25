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
        // A link: the name of a program is the one it was started by. Not to
        // sleep: the one of Ubuntu 26.04 refuses to run by another name.
        std::os::unix::fs::symlink("/usr/bin/python3", &program).expect("a program");
        let child = tumult_core::spawn::alone(|| {
            Command::new(&program)
                .arg0("python3")
                .args(["-c", "import time; time.sleep(60)"])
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
    // The system call ends the one thread. pthread_exit unwinds through
    // Python, and the Python 3.14 of Ubuntu 26.04 ends whole.
    const WORKS_ON: &str = "import ctypes, platform, threading, time\n\
        threading.Thread(target=lambda: time.sleep(60)).start()\n\
        time.sleep(0.1)\n\
        ctypes.CDLL(None).syscall(60 if platform.machine() == 'x86_64' else 93, 0)";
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

/// A session that the run claims and that does not show the run, so the run
/// waits.
fn a_silent_session(traces: &RunTraces) -> Child {
    let child = Command::new("setsid")
        .args(["sleep", "60"])
        .env_clear()
        .env("PATH", "/usr/bin")
        .spawn()
        .expect("a session");
    a_moment();
    let sessions = run_folder(traces).join("sessions");
    std::fs::create_dir_all(&sessions).expect("the claims");
    let start = &stat(child.id())[19];
    std::fs::write(sessions.join(child.id().to_string()), start).expect("a claim");
    child
}

/// A run that waits keeps its claims only. What a step linked from its folder
/// is not of the run: no level of the folder is a way out of it.
#[test]
fn a_run_that_waits_removes_nothing_outside_its_folder() {
    let outside = tempfile::tempdir().expect("a folder of somebody else");
    let data = outside.path().join("data");
    std::fs::create_dir_all(data.join("run/sessions")).expect("data");
    let files = [
        data.join("a"),
        data.join("run/b"),
        data.join("run/sessions/c"),
    ];
    for file in &files {
        std::fs::write(file, "data".repeat(100)).expect("a file");
    }
    let file = outside.path().join("4242");
    std::fs::write(&file, "9".repeat(5000)).expect("a file");
    let link = |to: &std::path::Path, at: PathBuf| {
        std::fs::create_dir_all(at.parent().expect("a folder")).expect("a folder");
        std::os::unix::fs::symlink(to, at).expect("a link");
    };
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    let session = a_silent_session(&traces);
    link(&data, traces.folder.join("elsewhere"));
    link(&data.join("run"), traces.folder.join("1/run"));
    link(
        &data.join("run/sessions"),
        traces.folder.join("2/run/sessions"),
    );
    link(&data, traces.folder.join("0/run/work"));
    link(&file, run_folder(&traces).join("sessions/4243"));
    std::fs::hard_link(&file, run_folder(&traces).join("sessions/4242")).expect("a second name");

    let said = executor.end_own();
    drop(executor);
    let kept = traces.folder.exists();
    an_executor().forget(&traces);

    end(session);
    assert!(said.is_err() && kept, "the run waits: {said:?}");
    for file in &files {
        let length = std::fs::metadata(file).map(|found| found.len());
        assert_eq!(length.ok(), Some(400), "{}", file.display());
    }
    assert_eq!(std::fs::metadata(&file).expect("the file").len(), 5000);
    assert!(!traces.folder.exists(), "the folder of the run goes");
}

/// The claims of a run that waits counted. When a cleaner took one, some or
/// all of them, nothing tells what is left.
#[test]
fn a_claim_that_is_gone_while_the_run_waits_does_not_tell() {
    for gone in [
        "one of two",
        "the claims",
        "sessions",
        "the parts",
        "the folder",
    ] {
        let executor = an_executor();
        let traces = executor.traces().expect("folders").expect("traces");
        let session = a_silent_session(&traces);
        let sessions = run_folder(&traces).join("sessions");
        // A session that is over has no process, and its claim counts too.
        std::fs::write(sessions.join("3999999"), "5\n").expect("a claim");
        let first = executor.end_own();
        let marked = executor.traces().expect("folders").expect("traces");
        drop(executor);
        let claim = sessions.join(session.id().to_string());
        match gone {
            "one of two" => std::fs::remove_file(&claim).expect("gone"),
            "the claims" => {
                std::fs::remove_file(&claim).expect("gone");
                std::fs::remove_file(sessions.join("3999999")).expect("gone");
            }
            "sessions" => std::fs::remove_dir_all(&sessions).expect("gone"),
            "the parts" => std::fs::remove_dir_all(traces.folder.join("0")).expect("gone"),
            _ => std::fs::remove_dir_all(&traces.folder).expect("gone"),
        }

        let later = an_executor().end_left_behind(&marked);

        an_executor().forget(&marked);
        assert!(end(session), "{gone}: a silent session was signalled");
        assert!(first.is_err(), "{gone}: {first:?}");
        assert!(
            matches!(later, Err(NotEnded::Unknown(_))),
            "{gone}: {later:?}"
        );
    }
}

/// Each process starts the next one and ends 20 ms later, until `sys.argv[1]`
/// is there or 20 seconds are over.
const A_CHAIN: &str = "import os, sys, time
end = time.time() + 20
if os.fork(): os._exit(0)
os.setsid()
while time.time() < end and not os.path.exists(sys.argv[1]):
    time.sleep(0.02)
    if os.fork(): os._exit(0)
";

/// The newest process of a chain starts after the pids were listed, and the
/// ones of the list are gone when they are read.
#[test]
fn a_chain_of_processes_that_end_is_found() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let stop = dir.path().join("stop");
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    let begun = Command::new("python3")
        .args(["-c", A_CHAIN])
        .arg(&stop)
        .env("TUMULT_RUN_DIR", run_folder(&traces))
        .status()
        .expect("python3");
    assert!(begun.success());
    a_moment();

    let said = executor.end_own();

    std::fs::write(&stop, "").expect("the chain ends");
    assert!(matches!(said, Err(NotEnded::StillRuns(_))), "{said:?}");
}

/// The folders of a clean run go too, and what a step linked from them stays.
#[test]
fn a_clean_run_removes_nothing_outside_its_folders() {
    let outside = tempfile::tempdir().expect("a folder of somebody else");
    let file = outside.path().join("deep/a");
    std::fs::create_dir(outside.path().join("deep")).expect("a folder");
    std::fs::write(&file, "data").expect("a file");
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    let home = traces.home.clone().expect("a home");
    std::fs::create_dir_all(run_folder(&traces)).expect("a folder");
    for at in [
        traces.folder.join("0/link"),
        run_folder(&traces).join("link"),
        home.join("link"),
    ] {
        std::os::unix::fs::symlink(outside.path(), at).expect("a link");
    }

    assert_eq!(executor.end_own(), Ok(()));
    drop(executor);

    assert!(!traces.folder.exists() && !home.exists());
    assert!(file.exists(), "a link was followed");
}
