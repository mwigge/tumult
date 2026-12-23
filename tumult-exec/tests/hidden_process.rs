//! A process of the run that hides its environment, while its run ends. It is
//! the only test of its binary, and nextest runs it alone
//! (`.config/nextest.toml`): any other run at that time in the same control
//! group would see the hidden process too.
#![cfg(target_os = "linux")]

use std::os::unix::process::CommandExt as _;

use tumult_core::runner::{ActivityExecutor as _, NotEnded};
use tumult_core::tool_policy::ToolPolicy;

const HIDES: &str = "import ctypes, sys, time\n\
    ctypes.CDLL(None).prctl(4, 0)\n\
    print('hidden', flush=True)\n\
    time.sleep(60)";

/// A shell in a session of its own that does not come from this process, and
/// starts a hidden program when it is told to.
struct OrphanShell {
    file: std::path::PathBuf,
}

impl OrphanShell {
    fn start(dir: &std::path::Path, name: &str, run: Option<&str>) -> Self {
        let file = dir.join(name);
        let waits = "echo $$ > \"$1.pid\"; until [ -e \"$1.go\" ]; do sleep 0.05; done; \
                     python3 -c \"$0\" > \"$1.said\" & wait";
        let mut first = std::process::Command::new("setsid");
        first
            .args(["-f", "sh", "-c", waits, HIDES])
            .arg(&file)
            .stdout(std::process::Stdio::null());
        if let Some(run) = run {
            first.env("TUMULT_RUN_DIR", run);
        }
        assert!(first.status().expect("setsid").success());
        let shell = Self { file };
        shell.said("pid");
        shell
    }

    /// What is in the file `kind` once it is written.
    fn said(&self, kind: &str) -> String {
        let file = self.file.with_extension(kind);
        let read = || std::fs::read_to_string(&file).unwrap_or_default();
        assert!(
            tumult_test_utils::until(|| read().ends_with('\n')),
            "{kind}"
        );
        read()
    }

    fn start_the_hidden_one(&self) {
        std::fs::write(self.file.with_extension("go"), "").expect("a file");
        self.said("said");
    }

    fn end(&self) {
        let pid: i32 = self.said("pid").trim().parse().expect("a pid");
        // SAFETY: the group of a shell that this test started and that waits.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
}

#[test]
fn a_hidden_process_that_was_left_alone_is_unclear_and_one_of_another_run_is_not() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let old_shell = OrphanShell::start(dir.path(), "old", None);
    // sleep: a run begins at least one clock tick later than the shell.
    std::thread::sleep(std::time::Duration::from_millis(100));
    let policy = std::sync::Arc::new(ToolPolicy::without_file());
    let executor = tumult_exec::ProviderExecutor::new(policy, std::collections::HashMap::new());
    let traces = executor.traces().expect("folders").expect("traces");
    // Of a shell that was there before the run, and of a step of another run.
    // Neither comes from this process.
    let another = Some("/tmp/tumult-run-plugins-of-another/0/run");
    let new_shell = OrphanShell::start(dir.path(), "new", another);
    let of_shells = [old_shell, new_shell].map(|shell| {
        shell.start_the_hidden_one();
        let said = executor.end_own();
        shell.end();
        said
    });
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
    // As `sudo` of another run and the program it starts: both hide.
    let nested = HIDES.replace("print(", "import os; os.fork(); print(");
    let mut another_shell = std::process::Command::new("sh")
        .args(["-c", "python3 -c \"$0\" & wait", &nested])
        .env("TUMULT_RUN_DIR", "/tmp/another/0/run")
        .process_group(0)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("a shell");
    first_line(&mut another_shell);
    // sleep: the second of the two prints a moment later.
    std::thread::sleep(std::time::Duration::from_millis(200));
    let of_a_hidden_one = executor.end_own();
    let group = i32::try_from(another_shell.id()).expect("a pid");
    // SAFETY: the group of a shell that this test started and did not reap.
    unsafe { libc::kill(-group, libc::SIGKILL) };
    another_shell.wait().expect("the shell ends");
    // A step of this run starts a shell with a small environment, which names
    // no run, and that one starts the hidden program.
    let script = "env -i PATH=/usr/bin sh -c 'python3 -c \"$0\" & echo $!; wait' \"$0\"";
    let mut a_step = std::process::Command::new("sh")
        .args(["-c", &format!("{script} & wait"), HIDES])
        .env("TUMULT_RUN_DIR", traces.folder.join("0/run"))
        .process_group(0)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("a step");
    let mut of_a_step = std::io::BufReader::new(a_step.stdout.take().expect("its output"));
    let mut words = String::new();
    for _ in 0..2 {
        std::io::BufRead::read_line(&mut of_a_step, &mut words).expect("a line");
    }
    let step = i32::try_from(a_step.id()).expect("a pid");
    // SAFETY: a shell that this test started, by its pid. The rest lives on.
    unsafe { libc::kill(step, libc::SIGKILL) };
    a_step.wait().expect("the step ends");
    let behind_a_small_environment = executor.end_own();
    // SAFETY: its group: the group lasts while it has a process.
    unsafe { libc::kill(-step, libc::SIGKILL) };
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

    assert_eq!(
        of_shells,
        [Ok(()), Ok(())],
        "of an old shell, of another run"
    );
    assert_eq!(of_another_run, Ok(()));
    assert_eq!(
        of_a_hidden_one,
        Ok(()),
        "a hidden child of a hidden process"
    );
    assert!(
        matches!(behind_a_small_environment, Err(NotEnded::Unknown(_))),
        "{behind_a_small_environment:?}"
    );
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
