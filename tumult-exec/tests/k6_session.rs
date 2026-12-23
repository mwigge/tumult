//! The k6 that `k6-start` of `tumult-loadtest` starts leads a session the
//! run claims, as the workers of `tumult-rehearsal` do: a k6 that outlives
//! its step ends with the run. The k6 is a stand-in that leaves the output
//! of the step and waits.
#![cfg(target_os = "linux")]

mod bench;

use std::time::{Duration, Instant};

use bench::Bench;
use tumult_test_utils::until;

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
    tumult_test_utils::write_executable(
        &k6,
        &format!(
            "#!/bin/sh\necho $$ > {}\nexec >/dev/null 2>&1 </dev/null\nexec {sleep} 600\n",
            seen.display()
        ),
    );
    seen
}

/// The pid the k6 of [`waiting_k6`] writes to `seen` when it starts.
fn pid_said(seen: &std::path::Path) -> i32 {
    let mut pid = None;
    let said = until(|| {
        // The shell makes the file before it writes the line.
        let text = std::fs::read_to_string(seen).unwrap_or_default();
        pid = text.strip_suffix('\n').and_then(|pid| pid.parse().ok());
        pid.is_some()
    });
    assert!(said, "the k6 did not start");
    pid.expect("a pid")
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
    let pid = pid_said(&seen);
    let ran = lives(pid);

    drop(executor);
    let left = !until(|| !lives(pid));
    if left {
        // Safety: the stand-in this test started, left by a failed check.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }

    assert!(ran, "the k6 did not run after its step");
    assert!(!left, "the end of the run left the k6");
}

/// An executor on a service whose policy lists the load folder `listed` of
/// `bench` and every marked function.
fn listing_a_load_folder(bench: &Bench, listed: &str) -> tumult_exec::ProviderExecutor {
    let file = tumult_core::tool_policy::PolicyFile {
        load_scripts: vec![bench.path(listed)],
        service_functions: bench::marked_functions(),
        ..bench::local_targets()
    };
    let path = bench.write("admin/tools.toon", &bench::with_calls(file));
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = tumult_core::tool_policy::ToolPolicy::load(&reader).expect("the policy");
    tumult_exec::ProviderExecutor::new(
        std::sync::Arc::new(policy),
        std::collections::HashMap::new(),
    )
}

/// The session of the process `pid`.
fn session_of(pid: i32) -> i32 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("the process");
    let rest = stat.rsplit_once(')').expect("a stat line").1.to_string();
    rest.split_whitespace()
        .nth(3)
        .and_then(|session| session.parse().ok())
        .expect("a session")
}

/// The folder of the run of the one plugin copy of the bench.
fn run_folder(bench: &Bench) -> std::path::PathBuf {
    std::fs::read_dir(bench.path(""))
        .expect("the bench")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tumult-run-plugins-"))
        })
        .map(|copies| copies.join("0/run"))
        .expect("the copies of the run")
}

#[test]
fn a_k6_of_a_load_folder_ends_with_the_run_when_its_leader_was_killed_alone() {
    let mode = |mode: u32| std::os::unix::fs::PermissionsExt::from_mode(mode);
    let bench = Bench::new();
    let seen = waiting_k6(&bench);
    let script = bench.write("listed/load.js", "");
    std::fs::set_permissions(&script, mode(0o444)).expect("mode");
    std::fs::set_permissions(bench.path("listed"), mode(0o555)).expect("mode");
    let executor = listing_a_load_folder(&bench, "listed");

    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", &script.display().to_string())],
    );
    std::fs::set_permissions(bench.path("listed"), mode(0o755)).expect("mode");
    assert!(start.success, "{start:?}");
    let pid = pid_said(&seen);
    let leader = session_of(pid);
    // A process of another session, and a claim of its pid with another
    // start time, as a pid the system gave again.
    let mut other = std::process::Command::new("setsid")
        .args(["sleep", "600"])
        .spawn()
        .expect("a process of another session");
    let other_pid = other.id();
    std::fs::write(
        run_folder(&bench).join(format!("sessions/{other_pid}")),
        "1\n",
    )
    .expect("a claim of a pid given again");
    // Safety: the leader of the session of the k6 this test started.
    unsafe {
        libc::kill(leader, libc::SIGKILL);
    }
    assert!(until(|| !lives(leader)), "the killed leader still runs");

    drop(executor);
    let left = !until(|| !lives(pid));
    let other_ran = other.try_wait().expect("ask").is_none();
    let _ = other.kill();
    let _ = other.wait();
    if left {
        // Safety: the stand-in this test started, left by a failed check.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }

    assert_ne!(leader, pid, "the k6 leads its session");
    assert!(!left, "the end of the run left the k6 of a load folder");
    assert!(
        other_ran,
        "the end of the run ended a process of another session"
    );
}

/// When the process `pid` started, in clock ticks since boot.
fn start_of(pid: u32) -> String {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("a process");
    let fields = stat.rsplit_once(')').expect("a name").1;
    let ticks = fields.split_whitespace().nth(19).expect("a start time");
    ticks.to_string()
}

#[test]
fn k6_stop_signals_only_the_claimed_session_of_the_k6_of_its_run() {
    let bench = Bench::new();
    let seen = waiting_k6(&bench);
    let executor = bench::provided_only(std::collections::HashMap::new());
    // An unrelated process whose command line holds k6.
    let mut other = std::process::Command::new("setsid")
        .args(["sh", "-c", "sleep 600; true", "k6"])
        .spawn()
        .expect("a process whose command line holds k6");
    let other_pid = other.id();

    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    assert!(start.success, "{start:?}");
    let pid = pid_said(&seen);
    // A k6.pid that names the unrelated process, and a claim of it: with
    // another start time, as a stale one, and with its own, as a forged one.
    let run = run_folder(&bench);
    let written = std::fs::read_to_string(run.join("k6.pid")).expect("k6.pid");
    let its_start = start_of(other_pid);
    let mut stale = Vec::new();
    for start in ["1", its_start.as_str()] {
        std::fs::write(
            run.join("k6.pid"),
            format!("{other_pid}\nwritten by k6-start\n{other_pid}\n"),
        )
        .expect("a k6.pid of somebody else");
        std::fs::write(
            run.join(format!("sessions/{other_pid}")),
            format!("{start}\n"),
        )
        .expect("a claim");
        stale.push(bench::script_with(
            &executor,
            "tumult-loadtest",
            "k6-stop",
            &[],
        ));
    }
    // sleep: a process signalled by mistake ends a moment later; no event
    // says when.
    std::thread::sleep(Duration::from_millis(200));
    let other_ran = other.try_wait().expect("ask").is_none();

    std::fs::write(run.join("k6.pid"), written).expect("k6.pid again");
    let stop = bench::script_with(&executor, "tumult-loadtest", "k6-stop", &[]);
    let stopped = !lives(pid);
    // Safety: the group of the process this test started, which leads it.
    unsafe {
        libc::kill(-i32::try_from(other_pid).expect("a pid"), libc::SIGKILL);
    }
    let _ = other.wait();
    drop(executor);

    assert!(stale.iter().all(|stop| stop.success), "{stale:?}");
    assert!(other_ran, "k6-stop signalled a process of another session");
    assert!(stop.success, "{stop:?}");
    assert!(stopped, "k6-stop left the k6 of its run");
}

/// A k6 that writes its pid in `seen`, keeps the output of the step, writes
/// `lines` lines to it and waits 10 minutes.
fn k6_that_keeps_the_output(bench: &Bench, lines: u32) -> std::path::PathBuf {
    let seen = waiting_k6(bench);
    std::fs::write(
        bench.path("bin/k6"),
        format!(
            "#!/bin/sh\necho $$ > {}\nI=0\nwhile [ $I -lt {lines} ]; do\n  \
             echo \"line $I of the output of the stand-in for k6, on both of its streams\"\n  \
             echo \"line $I\" >&2\n  I=$(( I + 1 ))\ndone\n\
             echo written > {}\nexec sleep 600\n",
            seen.display(),
            bench.path("k6.written").display()
        ),
    )
    .expect("the stand-in");
    seen
}

/// Wait for the file `path`, at most 20 s, and read it.
fn once_written(path: &std::path::Path) -> String {
    let begun = Instant::now();
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.ends_with('\n') {
            return text;
        }
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "no {}",
            path.display()
        );
        // sleep: the k6 writes in the background.
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn k6_start_ends_at_once_and_the_output_of_k6_goes_to_a_file_with_a_limit() {
    let bench = Bench::new();
    // More than the limit of the file, and than a pipe holds.
    let seen = k6_that_keeps_the_output(&bench, 20_000);
    let executor = bench::provided_only(std::collections::HashMap::new());

    let begun = Instant::now();
    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    let took = begun.elapsed();
    let pid: i32 = once_written(&seen).trim().parse().expect("a pid");
    let ran = lives(pid);
    // The k6 is not held back by the limit: it writes all its lines.
    once_written(&bench.path("k6.written"));
    let log = std::fs::read_to_string(run_folder(&bench).join("k6.log")).unwrap_or_default();
    let stop = bench::script_with(&executor, "tumult-loadtest", "k6-stop", &[]);
    let stopped = !lives(pid);
    drop(executor);

    assert!(start.success, "{start:?}");
    assert!(took < Duration::from_secs(10), "the step took {took:?}");
    assert!(ran, "the k6 did not run after its step");
    assert!(log.starts_with("line 0 of the output"), "{log:.200}");
    assert_eq!(log.len(), 1_048_576, "the limit of the file");
    assert!(stop.success, "{stop:?}");
    assert!(stopped, "k6-stop left the k6");
}

#[test]
fn k6_start_names_no_folder_of_the_host_and_a_good_start_has_no_error() {
    let bench = Bench::new();
    let seen = waiting_k6(&bench);
    let executor = bench::provided_only(std::collections::HashMap::new());

    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    once_written(&seen);
    drop(executor);

    assert!(start.success, "{start:?}");
    assert_eq!(start.error, None);
    let output = start.output.expect("the output of the step");
    assert!(output.contains("script=http-api.js"), "{output}");
    assert!(!output.contains(&bench.text("")), "{output}");
}

/// A k6 that ends on SIGTERM writes its summary first. The end of its
/// output is still read then.
#[test]
fn k6_stop_lets_the_k6_write_its_last_words() {
    let bench = Bench::new();
    let seen = waiting_k6(&bench);
    std::fs::write(
        bench.path("bin/k6"),
        format!(
            "#!/bin/sh\ntrap 'sleep 0.3; echo summary && echo said > {}; exit 0' TERM\n\
             echo $$ > {}\nwhile :; do sleep 0.1; done\n",
            bench.path("k6.said").display(),
            seen.display()
        ),
    )
    .expect("the stand-in");
    let executor = bench::provided_only(std::collections::HashMap::new());
    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    once_written(&seen);

    let stop = bench::script_with(&executor, "tumult-loadtest", "k6-stop", &[]);
    let log = std::fs::read_to_string(run_folder(&bench).join("k6.log")).unwrap_or_default();
    drop(executor);

    assert!(start.success && stop.success, "{start:?} {stop:?}");
    assert!(bench.path("k6.said").exists(), "the k6 ended by a signal");
    assert!(log.ends_with("summary\n"), "{log}");
}

/// The executor of a service that crashed never ends its run. Another one
/// ends the k6 from the traces the first gave, also when the policy file is
/// not taken then.
#[test]
fn another_executor_ends_the_k6_of_a_run_that_never_ended() {
    use tumult_core::runner::ActivityExecutor as _;
    for policy_taken in [true, false] {
        let bench = Bench::new();
        let seen = k6_that_keeps_the_output(&bench, 1);
        let crashed = bench::provided_only(std::collections::HashMap::new());
        let start = bench::script_with(
            &crashed,
            "tumult-loadtest",
            "k6-start",
            &[("k6_script", "examples/http-api.js")],
        );
        assert!(start.success, "{start:?}");
        let pid: i32 = once_written(&seen).trim().parse().expect("a pid");
        let traces = crashed
            .traces()
            .expect("the folders of the run")
            .expect("the traces of a run");
        // A crash runs no clean-up.
        std::mem::forget(crashed);
        let next = if policy_taken {
            let policy = tumult_core::tool_policy::ToolPolicy::without_file();
            Ok(std::sync::Arc::new(policy))
        } else {
            Err("not taken".to_string())
        };

        let ran = lives(pid);
        let said = tumult_exec::executor_under(&next, std::collections::HashMap::new())
            .end_left_behind(&traces);

        let left = lives(pid);
        if left {
            // Safety: the stand-in this test started, left by a failed check.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        assert!(ran, "the k6 did not run after its step");
        assert_eq!(said, Ok(()));
        assert!(!left, "policy taken: {policy_taken}");
    }
}

/// A k6 that ends at once with an error, as for a script it can not read,
/// fails the step with its last lines. They name no folder.
#[test]
fn a_k6_that_ends_at_once_with_an_error_fails_k6_start_with_its_last_lines() {
    let bench = Bench::new();
    waiting_k6(&bench);
    std::fs::write(
        bench.path("bin/k6"),
        "#!/bin/sh\nI=0\nwhile [ $I -lt 30 ]; do echo \"early line $I\"; I=$(( I + 1 )); done\n\
         for LAST; do :; done\n\
         echo \"level=error msg=\\\"SyntaxError: file://$LAST: Line 3:1 Unexpected token\\\"\" >&2\n\
         echo \"could not write $7 for http://shop.invalid/a/b\" >&2\nexit 107\n",
    )
    .expect("the stand-in");
    let executor = bench::provided_only(std::collections::HashMap::new());

    let begun = Instant::now();
    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );
    let took = begun.elapsed();
    drop(executor);

    assert!(!start.success, "{start:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    let error = start.error.expect("the last lines of k6");
    assert!(error.contains("107"), "{error}");
    assert!(
        error.contains("SyntaxError: http-api.js: Line 3:1 Unexpected token"),
        "{error}"
    );
    assert!(error.contains("http://shop.invalid/a/b"), "{error}");
    assert!(error.contains("early line 29"), "{error}");
    assert!(
        !error.contains("early line 1\n"),
        "the last lines only: {error}"
    );
    for folder in [bench.text(""), "/tree/".into(), "examples/".into()] {
        assert!(!error.contains(&folder), "{folder}: {error}");
    }
}

/// A short k6 run that ends well within the wait is a good start.
#[test]
fn a_k6_that_ends_at_once_without_an_error_is_a_good_start() {
    let bench = Bench::new();
    waiting_k6(&bench);
    std::fs::write(bench.path("bin/k6"), "#!/bin/sh\nexit 0\n").expect("the stand-in");
    let executor = bench::provided_only(std::collections::HashMap::new());

    let start = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );

    assert!(start.success, "{start:?}");
}

/// The load of a run is claimed in the folder a service stored, and only
/// once it stored it. A run whose folder can not be made is not traced, and
/// the reason names no folder.
#[test]
fn the_load_of_a_traced_run_is_claimed_in_its_private_folder() {
    use tumult_core::runner::ActivityExecutor as _;
    let mut bench = Bench::new();
    let executor = bench::provided_only(std::collections::HashMap::new());

    let before = executor.load_claims();
    let traces = executor.traces().expect("the folders").expect("the traces");
    let claims = executor.load_claims();
    drop(executor);
    bench.env.set("TMPDIR", "/no-such-folder-of-this-test");
    let untraced = bench::provided_only(std::collections::HashMap::new()).traces();

    assert_eq!(before, Ok(None));
    assert_eq!(claims, Ok(Some(traces.folder.join("load/run/sessions"))));
    assert_ne!(traces.home.as_ref(), Some(&traces.folder));
    assert_eq!(
        untraced,
        Err("the folder of the run could not be made; the log of the service says why".into())
    );
}

/// The private copy of a load folder is in the traces of the run: the next
/// start of a service that crashed removes it with them.
#[test]
fn the_copy_of_a_load_folder_goes_with_the_traces_of_a_run_that_crashed() {
    use tumult_core::runner::ActivityExecutor as _;
    let mode = |mode: u32| std::os::unix::fs::PermissionsExt::from_mode(mode);
    let bench = Bench::new();
    let seen = waiting_k6(&bench);
    let script = bench.write("listed/load.js", "");
    std::fs::set_permissions(&script, mode(0o444)).expect("mode");
    std::fs::set_permissions(bench.path("listed"), mode(0o555)).expect("mode");
    let crashed = listing_a_load_folder(&bench, "listed");
    let traces = crashed.traces().expect("folders").expect("traces");
    let start = bench::script_with(
        &crashed,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", &script.display().to_string())],
    );
    std::fs::set_permissions(bench.path("listed"), mode(0o755)).expect("mode");
    assert!(start.success, "{start:?}");
    pid_said(&seen);
    // A crash runs no clean-up.
    std::mem::forget(crashed);

    let next = bench::provided_only(std::collections::HashMap::new());
    assert_eq!(next.end_left_behind(&traces), Ok(()));
    next.forget(&traces);

    let left: Vec<_> = std::fs::read_dir(bench.path(""))
        .expect("the bench")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("tumult-run-"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
}
