//! The k6 that `k6-start` of `tumult-loadtest` starts leads a session the
//! run claims, as the workers of `tumult-rehearsal` do: a k6 that outlives
//! its step ends with the run. The k6 is a stand-in that leaves the output
//! of the step and waits.
#![cfg(target_os = "linux")]

mod bench;

use std::time::{Duration, Instant};

use bench::Bench;

/// Whether the process `pid` runs and is no zombie.
fn lives(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            let rest = stat.rsplit_once(')')?.1.to_string();
            rest.split_whitespace().next().map(str::to_string)
        })
        .is_some_and(|state| state != "Z")
}

/// A k6 that writes its pid in `seen`, leaves the output of the step and
/// waits 10 minutes.
fn waiting_k6(bench: &Bench) -> std::path::PathBuf {
    let seen = bench.path("k6.seen");
    let sleep = ["/usr/bin/sleep", "/bin/sleep"]
        .into_iter()
        .find(|path| std::path::Path::new(path).exists())
        .expect("sleep on the machine");
    let k6 = bench.path("bin/k6");
    std::fs::remove_file(&k6).expect("the k6 of the bench");
    std::fs::write(
        &k6,
        format!(
            "#!/bin/sh\necho $$ > {}\nexec >/dev/null 2>&1 </dev/null\nexec {sleep} 600\n",
            seen.display()
        ),
    )
    .expect("the stand-in");
    std::fs::set_permissions(&k6, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("mode");
    seen
}

#[test]
fn the_k6_of_k6_start_ends_with_the_run() {
    let bench = Bench::new();
    let seen = waiting_k6(&bench);
    let executor = bench::provided_only(std::collections::HashMap::new());

    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    assert!(start.success, "{start:?}");
    let begun = Instant::now();
    while !seen.exists() && begun.elapsed() < Duration::from_secs(2) {
        // sleep: the k6 starts in the background.
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid: i32 = std::fs::read_to_string(&seen)
        .expect("the k6 started")
        .trim()
        .parse()
        .expect("a pid");
    let ran = lives(pid);

    drop(executor);
    let dropped = Instant::now();
    while lives(pid) && dropped.elapsed() < Duration::from_secs(2) {
        // sleep: an ended process is reaped by its parent a moment later.
        std::thread::sleep(Duration::from_millis(20));
    }
    let left = lives(pid);
    if left {
        // Safety: the stand-in this test started, left by a failed check.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }

    assert!(ran, "the k6 did not run after its step");
    assert!(!left, "the end of the run left the k6");
}
