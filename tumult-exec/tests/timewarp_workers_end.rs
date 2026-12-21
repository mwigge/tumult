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

/// The programs the workers start: `setsid` of the machine,
/// and a `dd` that waits.
fn tools(bench: &Bench) {
    for tool in ["setsid"] {
        let found = ["/usr/bin", "/bin"]
            .iter()
            .map(|folder| std::path::Path::new(folder).join(tool))
            .find(|path| path.exists())
            .expect("the tool on the machine");
        std::os::unix::fs::symlink(found, bench.path("bin").join(tool)).expect("link");
    }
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
