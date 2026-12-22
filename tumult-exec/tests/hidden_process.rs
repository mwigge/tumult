//! A process of the run that hides its environment, while its run ends. It is
//! the only test of its binary, and nextest runs it alone
//! (`.config/nextest.toml`): any other run at that time in the same control
//! group would see the hidden process too.
#![cfg(target_os = "linux")]

use tumult_core::runner::{ActivityExecutor as _, NotEnded};
use tumult_core::tool_policy::ToolPolicy;

#[test]
fn a_hidden_process_that_was_left_alone_is_unclear_and_one_of_another_run_is_not() {
    const HIDES: &str = "import ctypes, sys, time\n\
        ctypes.CDLL(None).prctl(4, 0)\n\
        print('hidden', flush=True)\n\
        time.sleep(60)";
    let policy = std::sync::Arc::new(ToolPolicy::without_file());
    let executor = tumult_exec::ProviderExecutor::new(policy, std::collections::HashMap::new());
    executor.traces().expect("folders").expect("traces");
    // This process is the parent of one of them, as of a step of another run.
    // The other lost its parent, as one that a step of this run left.
    let of_another = {
        let mut child = std::process::Command::new("python3")
            .args(["-c", HIDES])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("python3");
        first_line(&mut child);
        child
    };
    let of_another_run = executor.end_own();
    let mut shell = std::process::Command::new("sh")
        .args(["-c", "python3 -c \"$0\" & echo $!", HIDES])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("a shell");
    let mut said = String::new();
    let mut lines = std::io::BufReader::new(shell.stdout.take().expect("its output"));
    for _ in 0..2 {
        std::io::BufRead::read_line(&mut lines, &mut said).expect("a line");
    }
    shell.wait().expect("the shell ends");
    let left: i32 = said
        .lines()
        .find_map(|line| line.parse().ok())
        .expect("a pid");
    let left_alone = executor.end_own();
    for pid in [left, i32::try_from(of_another.id()).expect("a pid")] {
        // SAFETY: a process this test started, by its pid.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    let mut of_another = of_another;
    of_another.wait().expect("it ends");

    assert_eq!(of_another_run, Ok(()));
    assert!(
        matches!(left_alone, Err(NotEnded::Unknown(_))),
        "{left_alone:?}"
    );
}

/// Wait for the first line of `child`.
fn first_line(child: &mut std::process::Child) {
    let mut line = String::new();
    let output = child.stdout.as_mut().expect("its output");
    std::io::BufRead::read_line(&mut std::io::BufReader::new(output), &mut line).expect("a line");
}
