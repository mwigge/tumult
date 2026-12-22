//! The stand-in worker of `tumult-rehearsal` ends with its run. When the
//! executor of the run is dropped, at every end of a run, Tumult ends each
//! session a bundled script of the run started, even one whose processes
//! are all stopped and so can not end on their own.
#![cfg(target_os = "linux")]

mod policy;

use std::time::{Duration, Instant};

use tumult_core::engine::parse_experiment;
use tumult_core::runner::ActivityExecutor;

const AREA: &str = "reaped-at-run-end";

const EXPERIMENT: &str = r#"version: v1
title: A worker that ends with its run
description: Starts the stand-in worker
method[1]:
  - name: start
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: start-worker
      arguments:
        area: reaped-at-run-end
        beat_ms: "1000"
        life_s: "600"
      timeout_s: 10.0
"#;

/// The pids of the stand-in workers of the area `AREA` of a run whose
/// private copy is in `temp`: its watchdog and its beat.
fn workers(temp: &std::path::Path) -> Vec<String> {
    let needle = format!("/rehearsal/{AREA}");
    let own = format!("{}/", temp.display());
    std::fs::read_dir("/proc")
        .expect("proc")
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.parse::<u32>().ok()?;
            let line = std::fs::read(format!("/proc/{name}/cmdline")).ok()?;
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            let ours = line
                .split(' ')
                .any(|word| word.starts_with(&own) && word.ends_with(&needle));
            (line.contains("rehearsal-worker.sh") && ours).then_some(name)
        })
        .collect()
}

/// Whether `pid` is a process that is not a zombie.
fn lives(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            let state = stat.rsplit_once(')')?.1.trim_start().chars().next()?;
            Some(state != 'Z')
        })
        .unwrap_or(false)
}

fn signal(pid: &str, name: &str) {
    let _ = std::process::Command::new("kill")
        .args([name, pid])
        .status();
}

#[test]
fn the_end_of_a_run_ends_a_worker_that_is_stopped_whole() {
    // The private copy of the run goes to the temp folder: one of this test
    // alone, so it finds the processes of its own run by their full path.
    let mut env = tumult_test_utils::EnvGuard::lock();
    let temp = tempfile::tempdir().expect("a temp folder");
    env.set("TMPDIR", temp.path());
    let experiment = parse_experiment(EXPERIMENT).expect("parse");
    let executor = policy::experiment_executor(&experiment);
    let outcome = executor.execute(&experiment.method[0]);
    assert!(outcome.success, "{outcome:?}");
    let found = workers(temp.path());
    assert_eq!(found.len(), 2, "a watchdog and a beat: {found:?}");
    // Both stopped: neither can see its area go.
    for pid in &found {
        signal(pid, "-STOP");
    }

    drop(executor);
    let dropped = Instant::now();
    while found.iter().any(|pid| lives(pid)) && dropped.elapsed() < Duration::from_secs(2) {
        // sleep: the ended processes are reaped by their parent.
        std::thread::sleep(Duration::from_millis(20));
    }
    let left: Vec<&String> = found.iter().filter(|pid| lives(pid)).collect();
    for pid in &left {
        signal(pid, "-CONT");
        signal(pid, "-KILL");
    }

    assert!(left.is_empty(), "the end of the run left {left:?}");
}
