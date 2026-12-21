//! The workers of `tumult-timewarp` entropy-drain and rng-pressure end with
//! their run. Each leads a session of its own that the end of the run ends,
//! as it ends the worker of `tumult-rehearsal`. The tools the workers read
//! with are stand-ins that only wait.
#![cfg(target_os = "linux")]

mod bench;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bench::Bench;
use tumult_core::tool_policy::{PolicyFile, Reader, Seat, ToolPolicy};
use tumult_exec::ProviderExecutor;

/// An executor on a service whose operator lists both workers.
fn executor(bench: &Bench) -> ProviderExecutor {
    let file = PolicyFile {
        service_functions: vec![
            "tumult-timewarp/entropy-drain".into(),
            "tumult-timewarp/rng-pressure".into(),
        ],
        ..PolicyFile::default()
    };
    let path = bench.write("admin/tools.toon", &bench::with_calls(file));
    let reader = Reader::Service {
        operator: Some(path),
    };
    let policy = ToolPolicy::load(&reader)
        .expect("the policy")
        .on_seat(Seat::Service);
    ProviderExecutor::new(Arc::new(policy), HashMap::new())
}

/// The program the workers read with: a `dd` that waits. The bench links
/// `setsid` of the machine.
fn tools(bench: &Bench) {
    // The step finds only the programs its function declares: the stand-in
    // names its own.
    let sleep = ["/usr/bin/sleep", "/bin/sleep"]
        .into_iter()
        .find(|path| std::path::Path::new(path).exists())
        .expect("sleep on the machine");
    let dd = bench.write("bin/dd", &format!("#!/bin/sh\nexec {sleep} 600\n"));
    std::fs::set_permissions(&dd, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("mode");
}

/// The field `at` after the name in parentheses of `/proc/<pid>/stat`.
fn stat_field(pid: &str, at: usize) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.rsplit_once(')')?.1;
    rest.split_whitespace().nth(at).map(str::to_string)
}

fn pids() -> Vec<String> {
    std::fs::read_dir("/proc")
        .expect("proc")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.parse::<u32>().is_ok())
        .collect()
}

/// The files under `folder` named `name`, at any depth.
fn find(folder: &std::path::Path, name: &str, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && !path.is_symlink() {
            find(&path, name, found);
        } else if entry.file_name() == name {
            found.push(path);
        }
    }
}

/// The pid file of the workers of the one run of the bench.
fn pid_file(bench: &Bench) -> std::path::PathBuf {
    let mut files = Vec::new();
    find(&bench.path(""), "entropy-drain.pids", &mut files);
    assert_eq!(files.len(), 1, "{files:?}");
    files.remove(0)
}

/// The leaders a worker wrote in the pid file of its run.
fn leaders(bench: &Bench) -> Vec<String> {
    std::fs::read_to_string(pid_file(bench))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// Every process in a session whose leader a worker wrote in the pid file
/// of its run. The run is in the private copy, in the temp folder of the
/// bench.
fn workers(bench: &Bench) -> Vec<String> {
    let mut files = Vec::new();
    find(&bench.path(""), "entropy-drain.pids", &mut files);
    let leaders: Vec<String> = files
        .iter()
        .flat_map(|file| {
            std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    pids()
        .into_iter()
        .filter(|pid| stat_field(pid, 3).is_some_and(|session| leaders.contains(&session)))
        .collect()
}

/// Whether `pid` is a process that is not a zombie.
fn lives(pid: &str) -> bool {
    stat_field(pid, 0).is_some_and(|state| state != "Z")
}

fn ended_with_the_run(function: &str, arguments: &[(&str, &str)]) -> Vec<String> {
    let bench = Bench::new();
    tools(&bench);
    let executor = executor(&bench);
    let outcome = bench::script_with(&executor, "tumult-timewarp", function, arguments);
    assert!(outcome.success, "{outcome:?}");
    // sleep: the workers start in the background.
    std::thread::sleep(Duration::from_millis(300));
    let found = workers(&bench);
    assert!(
        found.len() >= 4,
        "two workers, each with its tools: {found:?}"
    );

    drop(executor);
    let dropped = Instant::now();
    while found.iter().any(|pid| lives(pid)) && dropped.elapsed() < Duration::from_secs(2) {
        // sleep: the ended processes are reaped by their parent.
        std::thread::sleep(Duration::from_millis(20));
    }
    let left: Vec<String> = found.into_iter().filter(|pid| lives(pid)).collect();
    for pid in &left {
        let pid: i32 = pid.parse().expect("a pid");
        // Safety: a process this test started, left by a failed check.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
    left
}

#[test]
fn the_end_of_a_run_ends_the_workers_of_entropy_drain() {
    let left = ended_with_the_run(
        "entropy-drain",
        &[("drain_workers", "2"), ("drain_duration", "600")],
    );
    assert!(left.is_empty(), "the end of the run left {left:?}");
}

#[test]
fn the_end_of_a_run_ends_the_workers_of_rng_pressure() {
    let left = ended_with_the_run(
        "rng-pressure",
        &[("rng_workers", "2"), ("rng_duration", "600")],
    );
    assert!(left.is_empty(), "the end of the run left {left:?}");
}

/// Whether every pid of `pids` is gone, or a zombie, within 2 s.
fn all_end(pids: &[String]) -> bool {
    let started = Instant::now();
    while pids.iter().any(|pid| lives(pid)) && started.elapsed() < Duration::from_secs(2) {
        // sleep: an ended process is reaped by its parent a moment later.
        std::thread::sleep(Duration::from_millis(20));
    }
    !pids.iter().any(|pid| lives(pid))
}

/// End what a failed check left: processes this test started.
fn end_left(pids: &[String]) {
    for pid in pids.iter().filter(|pid| lives(pid)) {
        let pid: i32 = pid.parse().expect("a pid");
        // Safety: a process this test started, left by a failed check.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[test]
fn a_reader_whose_leader_was_killed_alone_ends_with_the_run() {
    for (function, arguments) in [
        (
            "entropy-drain",
            [("drain_workers", "1"), ("drain_duration", "600")],
        ),
        (
            "rng-pressure",
            [("rng_workers", "1"), ("rng_duration", "600")],
        ),
    ] {
        let bench = Bench::new();
        tools(&bench);
        let executor = executor(&bench);
        let outcome = bench::script_with(&executor, "tumult-timewarp", function, &arguments);
        assert!(outcome.success, "{outcome:?}");
        // sleep: the workers start in the background.
        std::thread::sleep(Duration::from_millis(300));
        let leaders = leaders(&bench);
        let found = workers(&bench);
        assert!(found.len() > leaders.len(), "{function}: {found:?}");

        for leader in &leaders {
            let pid: i32 = leader.parse().expect("a pid");
            // Safety: the leader of a worker this test started, alone.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        assert!(all_end(&leaders), "{function}: a leader still runs");
        drop(executor);
        let ended = all_end(&found);
        end_left(&found);

        assert!(ended, "{function}: the end of the run left a reader");
    }
}

#[test]
fn stop_entropy_drain_signals_only_the_groups_of_its_run() {
    let bench = Bench::new();
    tools(&bench);
    let executor = executor(&bench);
    let outcome = bench::script_with(
        &executor,
        "tumult-timewarp",
        "entropy-drain",
        &[("drain_workers", "1"), ("drain_duration", "600")],
    );
    assert!(outcome.success, "{outcome:?}");
    // sleep: the workers start in the background.
    std::thread::sleep(Duration::from_millis(300));
    let found = workers(&bench);
    // A process of a session of its own, which a stale line of the pid file
    // names.
    let mut other = std::process::Command::new("setsid")
        .args(["sleep", "30"])
        .spawn()
        .expect("a sleep in a session of its own");
    // sleep: setsid execs sleep, which then leads its session.
    std::thread::sleep(Duration::from_millis(200));
    let file = pid_file(&bench);
    let mut lines = std::fs::read_to_string(&file).expect("the pid file");
    lines.push_str(&other.id().to_string());
    lines.push('\n');
    std::fs::write(&file, lines).expect("the stale line");

    let lines: Vec<String> = found
        .iter()
        .map(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline"))
                .map(|line| String::from_utf8_lossy(&line).replace('\0', " "))
                .unwrap_or_default()
        })
        .collect();
    let stop = bench::script_with(&executor, "tumult-timewarp", "stop-entropy-drain", &[]);
    let ended = all_end(&found);
    let other_lives = other.try_wait().expect("ask").is_none();
    let _ = other.kill();
    let _ = other.wait();
    end_left(&found);

    assert!(stop.success, "{stop:?}");
    assert!(
        ended,
        "stop-entropy-drain left a worker: {stop:?} {lines:?}"
    );
    assert!(
        other_lives,
        "stop-entropy-drain signalled a group of no worker"
    );
}
