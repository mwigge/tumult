//! What a claim may never do, run where a wrong signal harms nobody: each
//! test starts itself again in a pid space of its own, where it also says
//! which pid the next process gets.
#![cfg(target_os = "linux")]

mod bench;

use std::collections::HashMap;
use std::io::Write as _;
use std::process::Command;
use std::time::Duration;

use bench::Bench;
use tumult_core::runner::ActivityExecutor as _;
use tumult_core::types::{Activity, Provider};

/// Set for the test that runs in its own pid space.
const INSIDE: &str = "TUMULT_TEST_OWN_PID_SPACE";

/// Set for a process that names a run in its environment: the traces of it.
const NAMES_THE_RUN: &str = "TUMULT_TEST_NAMES_THE_RUN";

/// Run the test `name` of this file again in a pid space of its own, where
/// `true` comes back. Outside, `false` comes back once that run passed. A
/// machine that gives no user namespace fails in CI, and says so elsewhere.
fn in_its_own_pid_space(name: &str) -> bool {
    if std::env::var_os(INSIDE).is_some() {
        let space = std::fs::read_link("/proc/self/ns/pid").expect("a pid space");
        assert_ne!(space.to_str(), Some("pid:[4026531836]"));
        return true;
    }
    let unshare = |script: &str| {
        let mut command = Command::new("unshare");
        command
            .args(["--user", "--map-root-user", "--pid", "--fork"])
            .args(["--mount-proc", "sh", "-c", script])
            .arg(std::env::current_exe().expect("this test"))
            .args(["--exact", name, "--nocapture"])
            .env(INSIDE, "1");
        command
    };
    let given = unshare("exit 0").output().expect("run unshare");
    if !given.status.success() {
        let said = String::from_utf8_lossy(&given.stderr).into_owned();
        assert!(
            std::env::var_os("CI").is_none(),
            "this runner gives no user namespace, so {name} can not run: {said}"
        );
        let _ = writeln!(
            std::io::stderr(),
            "NOT RUN: {name} needs a user namespace: {said}"
        );
        return false;
    }
    // The shell is pid 1. The test leads a session of its own beside it.
    let ran = unshare("setsid -w \"$0\" \"$@\"; exit $?")
        .output()
        .expect("run unshare");
    assert!(
        ran.status.success(),
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    false
}

/// An executor without a policy file: here the folders on the way to one
/// belong to nobody.
fn an_executor() -> tumult_exec::ProviderExecutor {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    tumult_exec::ProviderExecutor::new(std::sync::Arc::new(policy), HashMap::new())
}

/// The next process of this pid space gets `pid`.
fn next_is(pid: u32) {
    std::fs::write("/proc/sys/kernel/ns_last_pid", (pid - 1).to_string()).expect("the next pid");
}

fn stat(pid: u32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.rsplit_once(')')?.1;
    Some(rest.split_whitespace().map(str::to_string).collect())
}

fn lives(pid: u32) -> bool {
    stat(pid).is_some_and(|fields| fields[0] != "Z")
}

fn a_moment() {
    // sleep: a started process execs, and a signalled one ends, a moment later.
    std::thread::sleep(Duration::from_millis(200));
}

/// Claim the session `pid` with `start` in the private folder of the run.
fn claim(traces: &tumult_core::runner::RunTraces, pid: u32, start: &str) {
    let claims = traces.folder.join("0/run/sessions");
    std::fs::create_dir_all(&claims).expect("the claims");
    std::fs::write(claims.join(pid.to_string()), format!("{start}\n")).expect("a claim");
}

/// The session of the run ended with its claim left behind. Its pid was
/// given to a session of somebody else, whose leader ended too.
#[test]
fn the_members_of_a_session_whose_pid_was_given_again_are_not_signalled() {
    if !in_its_own_pid_space("the_members_of_a_session_whose_pid_was_given_again_are_not_signalled")
    {
        return;
    }
    let bench = Bench::new();
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    next_is(5001);
    let mut own = Command::new("/usr/bin/setsid")
        .args(["/usr/bin/sleep", "600"])
        .spawn()
        .expect("the session of the run");
    a_moment();
    let pid = own.id();
    let start = stat(pid).expect("it runs")[19].clone();
    claim(&traces, pid, &start);
    own.kill().expect("end it");
    own.wait().expect("reap it");

    let seen = bench.path("somebody");
    next_is(pid);
    let mut leader = Command::new("/usr/bin/setsid")
        .args(["/bin/sh", "-c", "/usr/bin/sleep 600 & echo $! > $0"])
        .arg(&seen)
        .spawn()
        .expect("a session of somebody else");
    assert_eq!(leader.id(), pid, "the pid was given again");
    leader.wait().expect("its leader ends");
    let somebody: u32 = std::fs::read_to_string(&seen)
        .expect("a pid")
        .trim()
        .parse()
        .expect("a pid");
    assert!(lives(somebody));

    let said = executor.end_left_behind(&traces);
    a_moment();

    assert!(lives(somebody), "a process of somebody else was ended");
    assert!(said.is_err(), "a claimed session has a process: {said:?}");
}

/// A shell that ended leaves a process that holds the output of its step.
/// Its pid is given to somebody else before the time of the step is up.
#[test]
fn a_process_step_holds_the_pid_of_its_shell_until_its_output_ends() {
    let bench = Bench::new();
    let seen = bench.path("shell");
    let provider = Provider::Process {
        path: "/bin/sh".into(),
        arguments: vec![
            "-c".into(),
            format!(
                "echo $$ > {}; /usr/bin/setsid /usr/bin/sleep 8 & exit 0",
                seen.display()
            ),
        ],
        env: HashMap::new(),
        timeout_s: Some(4.0),
    };
    let file = tumult_core::tool_policy::PolicyFile {
        allow_steps: vec![
            tumult_core::tool_policy::AllowedStep::exactly(&provider).expect("an entry")
        ],
        ..bench::local_targets()
    };
    let path = bench.write("allowed.toon", &bench::with_calls(file));
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
        .expect("mode");
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = tumult_core::tool_policy::ToolPolicy::load(&reader).expect("the policy");
    let executor = tumult_exec::ProviderExecutor::new(std::sync::Arc::new(policy), HashMap::new());
    let step = Activity {
        name: "leaves".into(),
        provider,
        ..Activity::default()
    };
    let (shell, state, outcome) = std::thread::scope(|scope| {
        let ran = scope.spawn(|| executor.execute(&step));
        // sleep: the shell ends well within this time, and its helper holds
        // the output of the step until the timeout.
        std::thread::sleep(Duration::from_millis(1500));
        let shell: u32 = std::fs::read_to_string(&seen)
            .expect("the shell ran")
            .trim()
            .parse()
            .expect("a pid");
        let state = stat(shell).map(|fields| fields[0].clone());
        (shell, state, ran.join().expect("the step"))
    });

    assert!(!outcome.success, "{outcome:?}");
    assert_eq!(
        state.as_deref(),
        Some("Z"),
        "the pid {shell} may be given to somebody else before the timeout signals its group"
    );
}

/// Claims of the session of this process and of pid 1, with their true
/// start times, and claims that name no process.
#[test]
fn a_claim_of_the_caller_or_of_its_parents_signals_nobody() {
    if !in_its_own_pid_space("a_claim_of_the_caller_or_of_its_parents_signals_nobody") {
        return;
    }
    // The second time, this process names the folder of the run itself.
    if let Ok(traces) = std::env::var(NAMES_THE_RUN) {
        let traces = serde_json::from_str(&traces).expect("the traces");
        let said = an_executor().end_left_behind(&traces);
        assert!(said.is_err(), "this process names the run: {said:?}");
        return;
    }
    let _bench = Bench::new();
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    let me = std::process::id();
    let one = stat(1).expect("pid 1")[19].clone();
    claim(&traces, 1, &one);
    let claims = traces.folder.join("0/run/sessions");
    for odd in ["0", "-1", "+1", "99999999999", "word", " 1"] {
        std::fs::write(claims.join(odd), format!("{one}\n")).expect("a claim");
    }
    assert_eq!(executor.end_left_behind(&traces), Ok(()), "odd claims");
    std::fs::create_dir(claims.join("77777")).expect("a folder");
    let said = executor.end_left_behind(&traces);
    assert!(said.is_err(), "a claim that is no file: {said:?}");
    std::fs::remove_dir(claims.join("77777")).expect("it goes");

    claim(&traces, me, &stat(me).expect("this process")[19]);
    let said = executor.end_left_behind(&traces);

    // It still runs, or it would not say so.
    assert!(said.is_err(), "the session of this process lives: {said:?}");
    assert!(lives(1));

    let again = Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "a_claim_of_the_caller_or_of_its_parents_signals_nobody",
        ])
        .env("TUMULT_RUN_DIR", traces.folder.join("0/run"))
        .env(NAMES_THE_RUN, serde_json::json!(traces).to_string())
        .output()
        .expect("this test again");
    assert!(again.status.success(), "it signalled itself: {again:?}");
}

/// A claim of 1 GiB is not read to its end.
#[test]
fn a_huge_claim_is_not_read() {
    if !in_its_own_pid_space("a_huge_claim_is_not_read") {
        return;
    }
    let _bench = Bench::new();
    let executor = an_executor();
    let traces = executor.traces().expect("folders").expect("traces");
    claim(&traces, 4242, "1");
    std::fs::File::options()
        .write(true)
        .open(traces.folder.join("0/run/sessions/4242"))
        .and_then(|file| file.set_len(1 << 30))
        .expect("a huge claim");
    let most = || -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .expect("the status")
            .lines()
            .find(|line| line.starts_with("VmHWM"))
            .and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
            .expect("the most memory")
    };
    let before = most();

    let _ = executor.end_left_behind(&traces);

    assert!(most() - before < 100_000, "{} kB more", most() - before);
}
