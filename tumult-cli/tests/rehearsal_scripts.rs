//! The scripts of the bundled plugin tumult-rehearsal, run with `sh` as a
//! step runs them, in a temp folder that stands for the folder of the run
//! (`TUMULT_RUN_DIR`). They work only inside it: a name that is not a
//! plain name fails, and nothing is written outside the folder. The only
//! program a worker step starts is the bundled stand-in worker, which ends
//! when its area goes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn script(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace")
        .join("plugins/tumult-rehearsal")
        .join(relative)
}

/// A temp folder with the folder of the run in it, and a folder beside it
/// that a step must never reach.
struct Run {
    dir: tempfile::TempDir,
}

impl Run {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("run")).expect("run dir");
        std::fs::create_dir(dir.path().join("outside")).expect("outside dir");
        Self { dir }
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("run")
    }

    fn area(&self, area: &str) -> PathBuf {
        self.folder().join("rehearsal").join(area)
    }

    /// Run `relative` with `env` as `TUMULT_*` values; the exit code, stdout
    /// and stderr.
    fn run(&self, relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
        let mut command = Command::new("sh");
        command
            .arg(script(relative))
            .current_dir(self.dir.path())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TUMULT_RUN_DIR", self.folder());
        for (name, value) in env {
            command.env(name, value);
        }
        let output = command.output().expect("run sh");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    }

    /// Run `relative`, which must pass; its stdout.
    fn ok(&self, relative: &str, env: &[(&str, &str)]) -> String {
        let (code, stdout, stderr) = self.run(relative, env);
        assert_eq!(code, 0, "{relative}: {stderr}");
        stdout
    }

    /// Every file under the folder beside the run: none, ever.
    fn outside(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.dir.path().join("outside"))
            .expect("outside")
            .map(|entry| entry.expect("entry").path())
            .collect()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // A worker a test left stops when its area goes.
        let _ = std::fs::remove_dir_all(self.folder());
    }
}

#[test]
fn a_file_is_written_read_copied_corrupted_and_restored_in_its_area() {
    let run = Run::new();
    let area = [("TUMULT_AREA", "cfg")];
    let file = |name| [area[0], ("TUMULT_NAME", name)];

    let written = run.ok(
        "actions/write-file.sh",
        &[
            area[0],
            ("TUMULT_NAME", "app.conf"),
            ("TUMULT_TEXT", "workers=4\ntimeout=30"),
        ],
    );
    let copied = run.ok(
        "actions/copy-file.sh",
        &[
            area[0],
            ("TUMULT_FROM", "app.conf"),
            ("TUMULT_TO", "app.conf.bak"),
        ],
    );
    let before = run.ok(
        "probes/line-value.sh",
        &[
            area[0],
            ("TUMULT_NAME", "app.conf"),
            ("TUMULT_KEY", "timeout"),
        ],
    );
    run.ok(
        "actions/set-line.sh",
        &[
            area[0],
            ("TUMULT_NAME", "app.conf"),
            ("TUMULT_KEY", "timeout"),
            ("TUMULT_VALUE", "0"),
        ],
    );
    let corrupted = run.ok(
        "probes/line-value.sh",
        &[
            area[0],
            ("TUMULT_NAME", "app.conf"),
            ("TUMULT_KEY", "timeout"),
        ],
    );
    run.ok(
        "actions/copy-file.sh",
        &[
            area[0],
            ("TUMULT_FROM", "app.conf.bak"),
            ("TUMULT_TO", "app.conf"),
        ],
    );

    assert_eq!(
        (written.as_str(), copied.as_str()),
        ("written\n", "copied\n")
    );
    assert_eq!((before.as_str(), corrupted.as_str()), ("30\n", "0\n"));
    assert_eq!(
        run.ok("probes/read-file.sh", &file("app.conf")),
        "workers=4\ntimeout=30\n"
    );
    assert_eq!(
        std::fs::read_to_string(run.area("cfg").join("app.conf")).expect("the file"),
        "workers=4\ntimeout=30\n"
    );
    assert_eq!(
        run.ok("probes/read-file.sh", &file("gone.conf")),
        "missing\n"
    );
    assert!(run.outside().is_empty());
}

#[test]
fn an_endpoint_moves_out_of_reach_and_back_and_a_second_move_back_is_no_error() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "svc");
    run.ok(
        "actions/write-file.sh",
        &[
            area,
            ("TUMULT_NAME", "endpoint"),
            ("TUMULT_TEXT", "addr=:8080"),
        ],
    );
    let state = |run: &Run| run.ok("probes/file-state.sh", &[area, ("TUMULT_NAME", "endpoint")]);

    let moved = run.ok(
        "actions/move-file.sh",
        &[
            area,
            ("TUMULT_FROM", "endpoint"),
            ("TUMULT_TO", "endpoint.partitioned"),
        ],
    );
    let away = state(&run);
    let again = run.run(
        "actions/move-file.sh",
        &[
            area,
            ("TUMULT_FROM", "endpoint"),
            ("TUMULT_TO", "endpoint.partitioned"),
        ],
    );
    run.ok(
        "actions/move-file.sh",
        &[
            area,
            ("TUMULT_FROM", "endpoint.partitioned"),
            ("TUMULT_TO", "endpoint"),
        ],
    );
    let back = state(&run);
    let rollback = run.ok(
        "actions/move-file.sh",
        &[
            area,
            ("TUMULT_FROM", "endpoint.partitioned"),
            ("TUMULT_TO", "endpoint"),
            ("TUMULT_IF_PRESENT", "true"),
        ],
    );

    assert_eq!((moved.as_str(), away.as_str()), ("moved\n", "missing\n"));
    assert_ne!(again.0, 0, "a move of a file that is not there fails");
    assert_eq!(
        (back.as_str(), rollback.as_str()),
        ("present\n", "absent\n")
    );
}

#[test]
fn a_folder_goes_away_and_comes_back_and_a_failed_restart_fails_after_the_removal() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "queue");
    let state = |run: &Run| {
        run.ok(
            "probes/file-state.sh",
            &[area, ("TUMULT_NAME", "data"), ("TUMULT_KIND", "folder")],
        )
    };
    run.ok("actions/make-folder.sh", &[area, ("TUMULT_NAME", "data")]);
    let made = state(&run);

    let (code, stdout, stderr) = run.run(
        "actions/remove.sh",
        &[area, ("TUMULT_NAME", "data"), ("TUMULT_FAIL_AFTER", "true")],
    );
    let gone = state(&run);
    run.ok("actions/make-folder.sh", &[area, ("TUMULT_NAME", "data")]);

    assert_eq!(made, "present\n");
    assert_eq!((code, stdout.as_str()), (1, "removed\n"));
    assert!(stderr.contains("does not come back"), "{stderr}");
    assert_eq!(gone, "missing\n");
    assert_eq!(state(&run), "present\n");
}

#[test]
fn a_batch_makes_its_files_and_a_clear_removes_only_its_prefix() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "batch");
    run.ok(
        "actions/write-file.sh",
        &[area, ("TUMULT_NAME", "keep"), ("TUMULT_TEXT", "")],
    );
    run.ok("actions/make-folder.sh", &[area, ("TUMULT_NAME", "jobs")]);
    let ready = run.ok(
        "probes/file-state.sh",
        &[
            area,
            ("TUMULT_NAME", "jobs"),
            ("TUMULT_KIND", "folder"),
            ("TUMULT_WRITABLE", "true"),
        ],
    );

    run.ok(
        "actions/make-files.sh",
        &[
            area,
            ("TUMULT_PREFIX", "done-"),
            ("TUMULT_COUNT", "10"),
            ("TUMULT_DELAY_MS", "200"),
        ],
    );
    let done = run.ok("probes/count-files.sh", &[area, ("TUMULT_PREFIX", "done-")]);
    run.ok(
        "actions/clear-files.sh",
        &[area, ("TUMULT_PREFIX", "done-")],
    );
    let cleared = run.ok("probes/count-files.sh", &[area, ("TUMULT_PREFIX", "done-")]);

    assert_eq!(ready, "present\n");
    assert_eq!((done.as_str(), cleared.as_str()), ("10\n", "0\n"));
    assert!(run.area("batch").join("keep").is_file());
}

#[test]
fn a_fill_writes_its_mebibytes_and_the_disk_use_is_a_percent() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "disk");

    run.ok(
        "actions/fill.sh",
        &[area, ("TUMULT_NAME", "fill.bin"), ("TUMULT_MEBIBYTES", "2")],
    );
    let used: u32 = run
        .ok("probes/disk-used.sh", &[area])
        .trim()
        .parse()
        .expect("a whole number");
    let refused = run.run(
        "actions/fill.sh",
        &[
            area,
            ("TUMULT_NAME", "fill.bin"),
            ("TUMULT_MEBIBYTES", "513"),
        ],
    );

    let size = std::fs::metadata(run.area("disk").join("fill.bin")).expect("the fill");
    assert_eq!(size.len(), 2 * 1024 * 1024);
    assert!(used <= 100);
    assert_ne!(refused.0, 0);
}

#[test]
fn no_name_reaches_a_file_outside_its_area() {
    let run = Run::new();
    let hostile = [
        "../outside/x",
        "../../outside/x",
        "/tmp/x",
        "a/b",
        ".hidden",
        "..",
        "Big",
        "$(id)",
        "a b",
        "x\ny",
        "",
    ];
    run.ok(
        "actions/write-file.sh",
        &[
            ("TUMULT_AREA", "a"),
            ("TUMULT_NAME", "a"),
            ("TUMULT_TEXT", "x"),
        ],
    );
    for name in hostile {
        for (relative, key) in [
            ("actions/write-file.sh", "TUMULT_NAME"),
            ("actions/fill.sh", "TUMULT_NAME"),
            ("actions/make-folder.sh", "TUMULT_NAME"),
            ("actions/remove.sh", "TUMULT_NAME"),
            ("actions/copy-file.sh", "TUMULT_TO"),
            ("actions/clear-files.sh", "TUMULT_PREFIX"),
            ("probes/read-file.sh", "TUMULT_NAME"),
        ] {
            let (code, stdout, _) = run.run(
                relative,
                &[
                    ("TUMULT_AREA", "a"),
                    (key, name),
                    ("TUMULT_FROM", "a"),
                    ("TUMULT_MEBIBYTES", "1"),
                    ("TUMULT_TEXT", "x"),
                ],
            );
            assert_ne!(code, 0, "{relative} took the name {name:?}: {stdout}");
        }
        let (code, _, _) = run.run(
            "actions/write-file.sh",
            &[("TUMULT_AREA", name), ("TUMULT_NAME", "x")],
        );
        assert_ne!(code, 0, "an area {name:?} was taken");
    }
    assert!(run.outside().is_empty());
}

#[test]
fn a_step_out_of_a_run_or_with_a_bad_value_does_nothing() {
    let run = Run::new();
    let mut command = Command::new("sh");
    let no_run = command
        .arg(script("actions/write-file.sh"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TUMULT_AREA", "a")
        .env("TUMULT_NAME", "x")
        .output()
        .expect("sh");
    run.ok(
        "actions/write-file.sh",
        &[
            ("TUMULT_AREA", "a"),
            ("TUMULT_NAME", "x"),
            ("TUMULT_TEXT", "timeout=1"),
        ],
    );
    let bad_value = run.run(
        "actions/set-line.sh",
        &[
            ("TUMULT_AREA", "a"),
            ("TUMULT_NAME", "x"),
            ("TUMULT_KEY", "timeout"),
            ("TUMULT_VALUE", "0; rm x"),
        ],
    );
    let bad_key = run.run(
        "probes/line-value.sh",
        &[
            ("TUMULT_AREA", "a"),
            ("TUMULT_NAME", "x"),
            ("TUMULT_KEY", "a=b"),
        ],
    );

    assert!(!no_run.status.success());
    assert!(String::from_utf8_lossy(&no_run.stderr).contains("TUMULT_RUN_DIR"));
    assert!(!run.area("a").join("x.new").exists());
    assert_ne!(bad_value.0, 0, "{}", bad_value.1);
    assert!(bad_value.2.contains("TUMULT_VALUE"), "{}", bad_value.2);
    assert_eq!(
        std::fs::read_to_string(run.area("a").join("x")).expect("the file"),
        "timeout=1\n"
    );
    assert_ne!(bad_key.0, 0, "{}", bad_key.1);
}

#[test]
fn a_control_acts_only_at_the_event_it_names() {
    let run = Run::new();
    let write = |event: &str, at: &str, name: &str| {
        run.run(
            "actions/write-file.sh",
            &[
                ("TUMULT_AREA", "c"),
                ("TUMULT_NAME", name),
                ("TUMULT_TEXT", "x"),
                ("TUMULT_CONTROL_EVENT", event),
                ("TUMULT_AT", at),
            ],
        )
    };

    let other_event = write("before_activity", "before_experiment", "one");
    let other_end = write("before_experiment", "after_experiment", "two");
    let named = write("after_experiment", "after_experiment", "three");
    let both = write("before_experiment", "both", "four");
    let bad = write("before_experiment", "sometimes", "five");

    assert_eq!((other_event.0, other_event.1.as_str()), (0, ""));
    assert_eq!((other_end.0, other_end.1.as_str()), (0, ""));
    assert_eq!(named.1, "written\n");
    assert_eq!(both.1, "written\n");
    assert_ne!(bad.0, 0);
    let made: Vec<String> = std::fs::read_dir(run.area("c"))
        .expect("the area")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let mut made = made;
    made.sort();
    assert_eq!(made, ["four", "three"]);
}

/// Wait up to 5 s until `done` holds.
#[cfg(target_os = "linux")]
fn eventually(done: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if done() {
            return true;
        }
        // sleep: the worker is another process; poll until it is gone.
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "linux")]
#[test]
fn the_worker_beats_freezes_dies_and_comes_back() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "jobs");
    let state = |run: &Run| run.ok("probes/worker-state.sh", &[area]);
    let age_ms = |run: &Run| -> i64 {
        run.ok("probes/heartbeat-age.sh", &[area, ("TUMULT_UNIT", "ms")])
            .trim()
            .parse()
            .expect("milliseconds")
    };
    let none = state(&run);

    let started = run.ok(
        "actions/start-worker.sh",
        &[area, ("TUMULT_BEAT_MS", "50"), ("TUMULT_LIFE_S", "30")],
    );
    let running = state(&run);
    let fresh = age_ms(&run);
    // The age while the worker is frozen, from a second thread.
    let (froze, frozen) = std::thread::scope(|scope| {
        let freeze =
            scope.spawn(|| run.ok("actions/freeze-worker.sh", &[area, ("TUMULT_SECONDS", "2")]));
        // sleep: read the age well inside the 2 s freeze, after the last beat.
        std::thread::sleep(Duration::from_millis(1300));
        let frozen = age_ms(&run);
        (freeze.join().expect("the freeze"), frozen)
    });
    let waited: i64 = run
        .ok(
            "probes/heartbeat-age.sh",
            &[
                area,
                ("TUMULT_UNIT", "ms"),
                ("TUMULT_WITHIN", "500"),
                ("TUMULT_TRIES", "40"),
                ("TUMULT_INTERVAL_MS", "50"),
            ],
        )
        .trim()
        .parse()
        .expect("milliseconds");
    let pid = std::fs::read_to_string(run.area("jobs").join("worker.pid")).expect("the pid");
    let killed = run.ok("actions/kill-worker.sh", &[area]);
    let gone = state(&run);
    let again = run.run("actions/kill-worker.sh", &[area]);
    run.ok("actions/start-worker.sh", &[area, ("TUMULT_BEAT_MS", "50")]);
    let back = state(&run);
    run.ok("actions/stop-worker.sh", &[area]);

    assert_eq!(none, "missing\n");
    assert_eq!(
        (started.as_str(), running.as_str()),
        ("started\n", "running\n")
    );
    assert!(fresh <= 1000, "{fresh}");
    assert_eq!(froze, "froze\n");
    assert!(frozen >= 900, "a frozen worker does not beat: {frozen}");
    assert!(waited <= 500, "{waited}");
    assert_eq!((killed.as_str(), gone.as_str()), ("killed\n", "missing\n"));
    assert!(!alive(pid.trim()));
    assert_ne!(again.0, 0, "a kill with no worker fails");
    assert_eq!(back, "running\n");
    assert_eq!(state(&run), "missing\n");
}

#[cfg(target_os = "linux")]
#[test]
fn a_worker_ends_on_its_own_when_its_run_folder_goes() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "proc");
    run.ok("actions/start-worker.sh", &[area, ("TUMULT_BEAT_MS", "50")]);
    let pid = std::fs::read_to_string(run.area("proc").join("worker.pid")).expect("the pid");
    let pid = pid.trim().to_string();
    assert!(alive(&pid));

    // The worker still writes its beat, so a file can come back meanwhile.
    let folder = run.folder();
    let gone = eventually(|| std::fs::remove_dir_all(&folder).is_ok() || !folder.exists());
    assert!(gone, "the run folder goes");

    assert!(eventually(|| !alive(&pid)), "the worker {pid} lives on");
}

#[test]
fn a_pid_file_that_names_another_process_is_no_worker() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "proc");
    std::fs::create_dir_all(run.area("proc")).expect("area");
    // This test process: a step must never signal it.
    std::fs::write(
        run.area("proc").join("worker.pid"),
        std::process::id().to_string(),
    )
    .expect("pid file");

    let state = run.ok("probes/worker-state.sh", &[area]);
    let kill = run.run("actions/kill-worker.sh", &[area, ("TUMULT_SIGNAL", "kill")]);
    let freeze = run.run("actions/freeze-worker.sh", &[area, ("TUMULT_SECONDS", "1")]);
    let stop = run.ok("actions/stop-worker.sh", &[area]);

    assert_eq!(state, "missing\n");
    assert_ne!(kill.0, 0);
    assert_ne!(freeze.0, 0);
    assert_eq!(stop, "stopped\n");
    assert!(alive(&std::process::id().to_string()));
}

#[test]
fn a_cpu_burn_ends_after_its_seconds_and_refuses_a_longer_one() {
    let run = Run::new();
    let started = Instant::now();

    let burned = run.ok("actions/burn-cpu.sh", &[("TUMULT_SECONDS", "1")]);
    let refused = run.run("actions/burn-cpu.sh", &[("TUMULT_SECONDS", "31")]);

    assert_eq!(burned, "burned\n");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_ne!(refused.0, 0);
}

#[test]
fn markers_kept_in_a_store_and_a_ledger_measure_the_seconds_a_restore_lost() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "config");
    let store = [area, ("TUMULT_NAME", "store"), ("TUMULT_LEDGER", "ledger")];
    let write = |count: &str| {
        run.ok(
            "actions/write-markers.sh",
            &[
                store[0],
                store[1],
                store[2],
                ("TUMULT_MARKER_COUNT", count),
                ("TUMULT_INTERVAL_MS", "200"),
            ],
        )
    };
    let lost = |run: &Run| run.run("probes/markers-lost.sh", &store);

    let first = write("1");
    let none = lost(&run);
    run.ok(
        "actions/copy-file.sh",
        &[area, ("TUMULT_FROM", "store"), ("TUMULT_TO", "backup")],
    );
    write("6");
    run.ok("actions/remove.sh", &[area, ("TUMULT_NAME", "store")]);
    let gone = lost(&run);
    run.ok(
        "actions/copy-file.sh",
        &[area, ("TUMULT_FROM", "backup"), ("TUMULT_TO", "store")],
    );
    let after = lost(&run);

    assert_eq!(first, "wrote 1 markers\n");
    assert_eq!((none.0, none.1.as_str()), (0, "0.00\n"));
    assert_ne!(gone.0, 0, "a lost store cannot be read: {}", gone.1);
    assert_eq!(after.0, 0, "{}", after.2);
    let ledger = std::fs::read_to_string(run.area("config").join("ledger")).expect("the ledger");
    let markers: Vec<u64> = ledger
        .lines()
        .map(|line| line.parse().expect("a time in milliseconds"))
        .collect();
    assert_eq!(markers.len(), 7);
    // The backup holds the first marker, so the restore lost the time from it
    // to the newest one. The ledger says how long that took: a busy machine
    // writes slower.
    let millis = markers[6] - markers[0];
    assert!(millis >= 1000, "five pauses of 200 ms: {millis}");
    assert_eq!(
        after.1,
        format!("{}.{:02}\n", millis / 1000, millis % 1000 / 10)
    );
}

#[test]
fn a_marker_writer_refuses_a_count_or_a_pace_out_of_bounds_and_a_path_as_ledger() {
    let run = Run::new();
    for (key, value) in [
        ("TUMULT_MARKER_COUNT", "0"),
        ("TUMULT_MARKER_COUNT", "121"),
        ("TUMULT_INTERVAL_MS", "99"),
        ("TUMULT_INTERVAL_MS", "1001"),
        ("TUMULT_LEDGER", "../../../outside/ledger"),
    ] {
        let mut env = vec![
            ("TUMULT_AREA", "config"),
            ("TUMULT_NAME", "store"),
            ("TUMULT_LEDGER", "ledger"),
            ("TUMULT_MARKER_COUNT", "1"),
        ];
        env.retain(|(name, _)| *name != key);
        env.push((key, value));
        let (code, stdout, _) = run.run("actions/write-markers.sh", &env);
        assert_ne!(code, 0, "{key}={value} was taken: {stdout}");
    }
    let (code, _, _) = run.run(
        "probes/markers-lost.sh",
        &[
            ("TUMULT_AREA", "config"),
            ("TUMULT_NAME", "store"),
            ("TUMULT_LEDGER", "/etc/passwd"),
        ],
    );
    assert_ne!(code, 0);
    assert!(run.outside().is_empty());
}

/// The state letter of the process `pid` (`T` when it is stopped), or
/// `None` when it is gone or a zombie.
#[cfg(target_os = "linux")]
fn state_of(pid: &str) -> Option<char> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let state = stat.rsplit_once(')')?.1.trim_start().chars().next()?;
    (state != 'Z').then_some(state)
}

#[cfg(target_os = "linux")]
#[test]
fn a_worker_whose_freeze_step_was_killed_ends_within_two_beats_of_its_area_going() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "held");
    run.ok(
        "actions/start-worker.sh",
        &[area, ("TUMULT_BEAT_MS", "200"), ("TUMULT_LIFE_S", "600")],
    );
    let pid = std::fs::read_to_string(run.area("held").join("worker.pid")).expect("the pid");
    let pid = pid.trim().to_string();
    let mut freeze = Command::new("sh")
        .arg(script("actions/freeze-worker.sh"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TUMULT_RUN_DIR", run.folder())
        .env("TUMULT_AREA", "held")
        .env("TUMULT_SECONDS", "30")
        .spawn()
        .expect("the freeze");
    assert!(eventually(|| state_of(&pid) == Some('T')), "never frozen");

    // As a step timeout ends a step: SIGKILL, so no trap of the step runs.
    freeze.kill().expect("kill the freeze");
    freeze.wait().expect("the freeze ends");
    let stopped = state_of(&pid);
    std::fs::remove_dir_all(run.area("held")).expect("the area goes");
    let gone_at = Instant::now();
    let gone = eventually(|| state_of(&pid).is_none());

    assert_eq!(stopped, Some('T'), "the kill left the worker stopped");
    assert!(gone, "the stopped worker {pid} lives on");
    assert!(
        gone_at.elapsed() <= Duration::from_millis(400 + 300),
        "{:?}",
        gone_at.elapsed()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_freeze_step_that_is_stopped_lets_the_worker_go_on() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "held");
    run.ok(
        "actions/start-worker.sh",
        &[area, ("TUMULT_BEAT_MS", "100")],
    );
    let pid = std::fs::read_to_string(run.area("held").join("worker.pid")).expect("the pid");
    let pid = pid.trim().to_string();
    let mut freeze = Command::new("sh")
        .arg(script("actions/freeze-worker.sh"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TUMULT_RUN_DIR", run.folder())
        .env("TUMULT_AREA", "held")
        .env("TUMULT_SECONDS", "30")
        .spawn()
        .expect("the freeze");
    assert!(eventually(|| state_of(&pid) == Some('T')), "never frozen");

    let term = Command::new("kill")
        .args(["-TERM", &freeze.id().to_string()])
        .status()
        .expect("send TERM");
    freeze.wait().expect("the freeze ends");

    assert!(term.success());
    assert!(
        eventually(|| matches!(state_of(&pid), Some(state) if state != 'T')),
        "the worker {pid} stays stopped"
    );
    run.ok("actions/stop-worker.sh", &[area]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_worker_of_one_area_is_no_worker_of_an_area_whose_name_it_starts_with() {
    let run = Run::new();
    run.ok(
        "actions/start-worker.sh",
        &[("TUMULT_AREA", "ab"), ("TUMULT_BEAT_MS", "100")],
    );
    let pid = std::fs::read_to_string(run.area("ab").join("worker.pid")).expect("the pid");
    std::fs::create_dir_all(run.area("a")).expect("area a");
    std::fs::write(run.area("a").join("worker.pid"), &pid).expect("a forged pid file");

    let state = run.ok("probes/worker-state.sh", &[("TUMULT_AREA", "a")]);
    let kill = run.run(
        "actions/kill-worker.sh",
        &[("TUMULT_AREA", "a"), ("TUMULT_SIGNAL", "kill")],
    );

    assert_eq!(state, "missing\n");
    assert_ne!(kill.0, 0);
    assert!(alive(pid.trim()), "the worker of ab was signalled");
    run.ok("actions/stop-worker.sh", &[("TUMULT_AREA", "ab")]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_step_can_not_write_or_remove_a_file_the_worker_keeps() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "jobs");
    run.ok(
        "actions/start-worker.sh",
        &[area, ("TUMULT_BEAT_MS", "100")],
    );
    run.ok("actions/write-file.sh", &[area, ("TUMULT_NAME", "plain")]);
    let pid_file = run.area("jobs").join("worker.pid");
    let pid = std::fs::read_to_string(&pid_file).expect("the pid");

    let mut refused = Vec::new();
    for reserved in ["worker.pid", "beat", "worker.pid.new", "beat.new"] {
        let steps: [(&str, Vec<(&str, &str)>); 7] = [
            (
                "actions/write-file.sh",
                vec![area, ("TUMULT_NAME", reserved), ("TUMULT_TEXT", "1")],
            ),
            (
                "actions/copy-file.sh",
                vec![area, ("TUMULT_FROM", "plain"), ("TUMULT_TO", reserved)],
            ),
            (
                "actions/move-file.sh",
                vec![area, ("TUMULT_FROM", "plain"), ("TUMULT_TO", reserved)],
            ),
            (
                "actions/move-file.sh",
                vec![area, ("TUMULT_FROM", reserved), ("TUMULT_TO", "taken")],
            ),
            (
                "actions/set-line.sh",
                vec![
                    area,
                    ("TUMULT_NAME", reserved),
                    ("TUMULT_KEY", "k"),
                    ("TUMULT_VALUE", "1"),
                ],
            ),
            ("actions/remove.sh", vec![area, ("TUMULT_NAME", reserved)]),
            (
                "actions/clear-files.sh",
                vec![area, ("TUMULT_PREFIX", &reserved[..1])],
            ),
        ];
        for (relative, env) in steps {
            let (code, _, _) = run.run(relative, &env);
            if code == 0 {
                refused.push(format!("{relative} took {reserved}"));
            }
        }
    }

    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(std::fs::read_to_string(&pid_file).expect("the pid"), pid);
    assert!(run.area("jobs").join("beat").exists());
    assert_eq!(run.ok("probes/worker-state.sh", &[area]), "running\n");
    run.ok("actions/stop-worker.sh", &[area]);
}

#[test]
fn the_fills_of_a_run_hold_at_most_one_gibibyte_in_all() {
    let run = Run::new();
    std::fs::create_dir_all(run.area("old")).expect("an area");
    // Sparse: it holds 1023 MiB as a file size, and no disk.
    let held = std::fs::File::create(run.area("old").join("held")).expect("a file");
    held.set_len(1023 * 1_048_576).expect("its size");
    let fill = |mebibytes: &str| {
        run.run(
            "actions/fill.sh",
            &[
                ("TUMULT_AREA", "disk"),
                ("TUMULT_NAME", "zeros"),
                ("TUMULT_MEBIBYTES", mebibytes),
            ],
        )
    };

    let over = fill("2");
    let at_the_bound = fill("1");

    assert_ne!(over.0, 0, "a fill past 1024 MiB was taken");
    assert!(over.2.contains("1024 MiB"), "{}", over.2);
    assert_eq!(at_the_bound.0, 0, "{}", at_the_bound.2);
}

#[cfg(target_os = "linux")]
#[test]
fn a_run_has_at_most_four_workers_and_a_worker_may_start_again_in_its_area() {
    let run = Run::new();
    let start = |area: &str| {
        run.run(
            "actions/start-worker.sh",
            &[("TUMULT_AREA", area), ("TUMULT_BEAT_MS", "1000")],
        )
    };
    for area in ["w-one", "w-two", "w-three", "w-four"] {
        assert_eq!(start(area).0, 0, "{area}");
    }

    let fifth = start("w-five");
    let again = start("w-two");
    for area in ["w-one", "w-two", "w-three", "w-four", "w-five"] {
        run.ok("actions/stop-worker.sh", &[("TUMULT_AREA", area)]);
    }

    assert_ne!(fifth.0, 0, "a fifth worker started");
    assert!(fifth.2.contains("4 workers"), "{}", fifth.2);
    assert_eq!(again.0, 0, "{}", again.2);
}

#[test]
fn a_run_has_at_most_32_areas() {
    let run = Run::new();
    for number in 1..=32 {
        std::fs::create_dir_all(run.area(&format!("a{number}"))).expect("an area");
    }
    let write = |area: &str| {
        run.run(
            "actions/write-file.sh",
            &[("TUMULT_AREA", area), ("TUMULT_NAME", "f")],
        )
    };

    let new = write("another");
    let old = write("a7");

    assert_ne!(new.0, 0, "a 33rd area was made");
    assert!(new.2.contains("32 areas"), "{}", new.2);
    assert!(!run.area("another").exists());
    assert_eq!(old.0, 0, "{}", old.2);
}

#[test]
fn the_areas_of_a_run_hold_at_most_1000_files_from_make_files() {
    let run = Run::new();
    std::fs::create_dir_all(run.area("batch")).expect("an area");
    for number in 0..950 {
        std::fs::write(run.area("batch").join(format!("old{number}")), "").expect("a file");
    }
    let make = |count: &str| {
        run.run(
            "actions/make-files.sh",
            &[
                ("TUMULT_AREA", "batch"),
                ("TUMULT_PREFIX", "job"),
                ("TUMULT_COUNT", count),
                ("TUMULT_DELAY_MS", "0"),
            ],
        )
    };

    let over = make("51");
    let at_the_bound = make("50");

    assert_ne!(over.0, 0, "the run passed 1000 files");
    assert!(over.2.contains("1000 files"), "{}", over.2);
    assert_eq!(at_the_bound.0, 0, "{}", at_the_bound.2);
}

#[test]
fn the_files_in_a_folder_of_an_area_count_in_the_totals() {
    let run = Run::new();
    let deep = run.area("batch").join("one/two");
    std::fs::create_dir_all(&deep).expect("the folders");
    // The area holds two folders and 997 files in the deeper one: 999.
    for number in 0..997 {
        std::fs::write(deep.join(format!("old{number}")), "").expect("a file");
    }
    let make = |count: &str| {
        run.run(
            "actions/make-files.sh",
            &[
                ("TUMULT_AREA", "batch"),
                ("TUMULT_PREFIX", "job"),
                ("TUMULT_COUNT", count),
                ("TUMULT_DELAY_MS", "0"),
            ],
        )
    };

    let over = make("2");
    let at_the_bound = make("1");

    assert_ne!(over.0, 0, "the run passed 1000 files");
    assert!(over.2.contains("1000 files"), "{}", over.2);
    assert_eq!(at_the_bound.0, 0, "{}", at_the_bound.2);
}

/// Hold `mebibytes` in a sparse file at `relative` under the area `area`,
/// at any depth: its size counts, and it takes no disk.
fn hold(run: &Run, area: &str, relative: &str, mebibytes: u64) {
    let path = run.area(area).join(relative);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folders");
    let held = std::fs::File::create(&path).expect("a file");
    held.set_len(mebibytes * 1_048_576).expect("its size");
}

#[test]
fn a_file_one_folder_down_counts_in_the_totals() {
    let run = Run::new();
    hold(&run, "old", "deep/held", 1023);

    let (code, _, stderr) = run.run(
        "actions/fill.sh",
        &[
            ("TUMULT_AREA", "disk"),
            ("TUMULT_NAME", "zeros"),
            ("TUMULT_MEBIBYTES", "2"),
        ],
    );

    assert_ne!(code, 0, "a fill past 1024 MiB was taken");
    assert!(stderr.contains("1024 MiB"), "{stderr}");
}

#[test]
fn a_file_is_not_moved_into_a_folder() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "disk");
    run.ok("actions/make-folder.sh", &[area, ("TUMULT_NAME", "sub")]);
    run.ok(
        "actions/write-file.sh",
        &[area, ("TUMULT_NAME", "a"), ("TUMULT_TEXT", "x")],
    );

    let (code, _, stderr) = run.run(
        "actions/move-file.sh",
        &[area, ("TUMULT_FROM", "a"), ("TUMULT_TO", "sub")],
    );

    assert_ne!(code, 0, "a file was moved into a folder");
    assert!(stderr.contains("folder"), "{stderr}");
    assert!(run.area("disk").join("a").is_file());
    assert!(!run.area("disk").join("sub").join("a").exists());
}

#[test]
fn every_step_that_adds_bytes_checks_the_totals() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "full");
    run.ok(
        "actions/write-file.sh",
        &[area, ("TUMULT_NAME", "app.conf"), ("TUMULT_TEXT", "a=1")],
    );
    // The run holds 1024 MiB less 2 KiB: no step may add a KiB more.
    let held = run.area("full").join("held");
    let file = std::fs::File::create(&held).expect("a file");
    file.set_len(1024 * 1_048_576 - 2048).expect("its size");
    let big = "x".repeat(4000);
    let steps: Vec<(&str, Vec<(&str, &str)>)> = vec![
        (
            "actions/fill.sh",
            vec![area, ("TUMULT_NAME", "zeros"), ("TUMULT_MEBIBYTES", "1")],
        ),
        (
            "actions/copy-file.sh",
            vec![area, ("TUMULT_FROM", "held"), ("TUMULT_TO", "copy")],
        ),
        (
            "actions/write-file.sh",
            vec![area, ("TUMULT_NAME", "big"), ("TUMULT_TEXT", &big)],
        ),
        (
            "actions/write-markers.sh",
            vec![
                area,
                ("TUMULT_NAME", "store"),
                ("TUMULT_LEDGER", "ledger"),
                ("TUMULT_MARKER_COUNT", "120"),
                ("TUMULT_INTERVAL_MS", "100"),
            ],
        ),
    ];

    let mut taken = Vec::new();
    for (relative, env) in &steps {
        let (code, _, stderr) = run.run(relative, env);
        if code == 0 || !stderr.contains("1024 MiB") {
            taken.push(format!("{relative}: {stderr}"));
        }
    }

    assert!(taken.is_empty(), "{taken:?}");
    assert!(!run.area("full").join("copy").exists());
    assert!(!run.area("full").join("big").exists());
}

#[test]
fn every_step_that_adds_a_file_or_a_folder_checks_the_totals() {
    let run = Run::new();
    let area = ("TUMULT_AREA", "many");
    run.ok(
        "actions/write-file.sh",
        &[area, ("TUMULT_NAME", "app.conf"), ("TUMULT_TEXT", "a=1")],
    );
    for number in 0..999 {
        std::fs::write(run.area("many").join(format!("old{number}")), "").expect("a file");
    }
    let steps: Vec<(&str, Vec<(&str, &str)>)> = vec![
        ("actions/make-folder.sh", vec![area, ("TUMULT_NAME", "sub")]),
        (
            "actions/set-line.sh",
            vec![
                area,
                ("TUMULT_NAME", "app.conf"),
                ("TUMULT_KEY", "a"),
                ("TUMULT_VALUE", "2"),
            ],
        ),
        (
            "actions/make-files.sh",
            vec![area, ("TUMULT_PREFIX", "job"), ("TUMULT_COUNT", "1")],
        ),
        (
            "actions/copy-file.sh",
            vec![area, ("TUMULT_FROM", "app.conf"), ("TUMULT_TO", "copy")],
        ),
        (
            "actions/write-file.sh",
            vec![area, ("TUMULT_NAME", "new"), ("TUMULT_TEXT", "x")],
        ),
        (
            "actions/fill.sh",
            vec![area, ("TUMULT_NAME", "zeros"), ("TUMULT_MEBIBYTES", "1")],
        ),
        (
            "actions/write-markers.sh",
            vec![area, ("TUMULT_NAME", "store"), ("TUMULT_LEDGER", "ledger")],
        ),
    ];

    let mut taken = Vec::new();
    for (relative, env) in &steps {
        let (code, _, stderr) = run.run(relative, env);
        if code == 0 || !stderr.contains("1000 files") {
            taken.push(format!("{relative}: {stderr}"));
        }
    }

    assert!(taken.is_empty(), "{taken:?}");
}

#[test]
fn two_fills_at_once_can_not_both_pass_the_totals() {
    let run = Run::new();
    hold(&run, "old", "held", 400);
    let fills: Vec<_> = ["one", "two", "three"]
        .iter()
        .map(|area| {
            let mut command = Command::new("sh");
            command
                .arg(script("actions/fill.sh"))
                .current_dir(run.dir.path())
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("TUMULT_RUN_DIR", run.folder())
                .env("TUMULT_AREA", area)
                .env("TUMULT_NAME", "zeros")
                .env("TUMULT_MEBIBYTES", "300");
            command.spawn().expect("start a fill")
        })
        .collect();

    let passed = fills
        .into_iter()
        .map(|mut fill| fill.wait().expect("a fill ends").success())
        .filter(|passed| *passed)
        .count();

    // 400 MiB held: room for two fills of 300 MiB, not three.
    assert_eq!(passed, 2);
}

/// The arguments that name a file a rehearsal action writes, moves or
/// removes. Each one refuses a file the worker keeps. `from` of `copy-file`
/// only reads.
const WRITTEN_NAMES: [&str; 5] = ["name", "to", "from", "ledger", "prefix"];

/// Valid values for every argument of `action`, apart from the one tested.
fn valid_values(action: &str) -> Vec<(&'static str, &'static str)> {
    let mut values = vec![("TUMULT_AREA", "jobs")];
    values.extend(match action {
        "write-file" => vec![("TUMULT_NAME", "plain2"), ("TUMULT_TEXT", "1")],
        "copy-file" | "move-file" => vec![("TUMULT_FROM", "plain"), ("TUMULT_TO", "other")],
        "set-line" => vec![
            ("TUMULT_NAME", "plain"),
            ("TUMULT_KEY", "k"),
            ("TUMULT_VALUE", "1"),
        ],
        "fill" => vec![("TUMULT_NAME", "zeros"), ("TUMULT_MEBIBYTES", "1")],
        "make-files" | "clear-files" => vec![("TUMULT_PREFIX", "job"), ("TUMULT_COUNT", "1")],
        "write-markers" => vec![("TUMULT_NAME", "store"), ("TUMULT_LEDGER", "ledger")],
        _ => vec![("TUMULT_NAME", "plain3")],
    });
    values
}

#[test]
fn every_rehearsal_action_refuses_each_file_the_worker_keeps() {
    let manifests = tumult_plugin::discovery::bundled().into_manifests();
    let rehearsal = manifests
        .iter()
        .find(|manifest| manifest.name == "tumult-rehearsal")
        .expect("the rehearsal manifest");
    let run = Run::new();
    run.ok(
        "actions/write-file.sh",
        &[
            ("TUMULT_AREA", "jobs"),
            ("TUMULT_NAME", "plain"),
            ("TUMULT_TEXT", "k=0"),
        ],
    );

    let mut taken = Vec::new();
    let mut walked = Vec::new();
    for action in &rehearsal.actions {
        for argument in action
            .arguments
            .iter()
            .filter(|argument| WRITTEN_NAMES.contains(&argument.name.as_str()))
        {
            // A batch name is a prefix and a number: never a file the
            // worker keeps. A copy only reads its source.
            if (action.name == "make-files" && argument.name == "prefix")
                || (action.name == "copy-file" && argument.name == "from")
            {
                continue;
            }
            walked.push(format!("{}.{}", action.name, argument.name));
            let variable = format!("TUMULT_{}", argument.name.to_uppercase());
            let reserved: &[&str] = if argument.name == "prefix" {
                &["w", "worker.pid", "b", "beat"]
            } else {
                &["worker.pid", "worker.pid.new", "beat", "beat.new"]
            };
            for name in reserved {
                let mut env = valid_values(&action.name);
                env.retain(|(key, _)| *key != variable);
                env.push((&variable, name));
                let relative = format!("actions/{}.sh", action.name);
                let (code, _, stderr) = run.run(&relative, &env);
                if code == 0 || !stderr.contains("the worker keeps") {
                    taken.push(format!(
                        "{} {}={name}: {stderr}",
                        action.name, argument.name
                    ));
                }
            }
        }
    }

    assert!(taken.is_empty(), "{taken:#?}");
    walked.sort();
    assert_eq!(
        walked,
        [
            "clear-files.prefix",
            "copy-file.to",
            "fill.name",
            "make-folder.name",
            "move-file.from",
            "move-file.to",
            "remove.name",
            "set-line.name",
            "write-file.name",
            "write-markers.ledger",
            "write-markers.name",
        ]
    );
}

/// The program `name` of this machine.
fn program_here(name: &str) -> PathBuf {
    ["/usr/bin", "/bin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| panic!("no {name}"))
}

/// The programs a rehearsal step gets on a small system: no `flock`, and a
/// `du` with no `-b`, as that of busybox. The others are those of this
/// machine.
fn programs_of_a_small_system(folder: &Path) {
    std::fs::create_dir(folder).expect("programs");
    for name in [
        "cp", "dirname", "find", "head", "mkdir", "mv", "rm", "rmdir", "sh", "sleep", "wc",
    ] {
        std::os::unix::fs::symlink(program_here(name), folder.join(name)).expect("link");
    }
    let du = format!(
        "#!/bin/sh\ncase \"$1\" in -*b*) echo \"illegal option $1\" >&2; exit 64 ;; esac\n\
         exec {} \"$@\"\n",
        program_here("du").display()
    );
    tumult_test_utils::write_executable(folder.join("du"), &du);
}

/// Run `relative` in `run` with only the programs of `path`.
fn run_on(run: &Run, path: &Path, relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
    let mut command = Command::new("/bin/sh");
    command
        .arg(script(relative))
        .current_dir(run.dir.path())
        .env_clear()
        .env("PATH", path)
        .env("TUMULT_RUN_DIR", run.folder())
        .envs(env.iter().copied());
    let output = command.output().expect("run sh");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn on_a_small_system_a_file_is_written_moved_and_moved_back_and_no_lock_is_left() {
    let run = Run::new();
    let small = run.dir.path().join("programs");
    programs_of_a_small_system(&small);
    let step = |relative: &str, env: &[(&str, &str)]| {
        let mut all = vec![("TUMULT_AREA", "starter")];
        all.extend_from_slice(env);
        let (code, stdout, stderr) = run_on(&run, &small, relative, &all);
        assert_eq!(code, 0, "{relative}: {stderr}");
        assert!(!run.folder().join("rehearsal.held").exists(), "{relative}");
        stdout
    };
    let state = || step("probes/file-state.sh", &[("TUMULT_NAME", "service")]);
    let moved = |from: &str, to: &str| {
        step(
            "actions/move-file.sh",
            &[("TUMULT_FROM", from), ("TUMULT_TO", to)],
        )
    };

    let text = ("TUMULT_TEXT", "ready");
    assert_eq!(
        step("actions/write-file.sh", &[("TUMULT_NAME", "service"), text]),
        "written\n"
    );
    assert_eq!(state(), "present\n");
    assert_eq!(moved("service", "service.away"), "moved\n");
    assert_eq!(state(), "missing\n");
    assert_eq!(moved("service.away", "service"), "moved\n");
    assert_eq!(state(), "present\n");
    assert_eq!(
        step("probes/read-file.sh", &[("TUMULT_NAME", "service")]),
        "ready\n"
    );
}

#[test]
fn on_a_small_system_the_files_of_a_run_hold_at_most_1024_mib_and_a_refusal_gives_the_lock_back() {
    let run = Run::new();
    let small = run.dir.path().join("programs");
    programs_of_a_small_system(&small);
    std::fs::create_dir_all(run.area("disk")).expect("an area");
    // Two sparse files: their sizes count, not the blocks they take.
    for name in ["one", "two"] {
        let file = std::fs::File::create(run.area("disk").join(name)).expect("a file");
        file.set_len(512 * 1024 * 1024).expect("a size");
    }
    let env = [
        ("TUMULT_AREA", "disk"),
        ("TUMULT_NAME", "three"),
        ("TUMULT_TEXT", "x"),
    ];

    let (code, _, stderr) = run_on(&run, &small, "actions/write-file.sh", &env);

    assert_ne!(code, 0);
    assert!(stderr.contains("at most 1024 MiB"), "{stderr}");
    assert!(!run.folder().join("rehearsal.held").exists());
    std::fs::remove_file(run.area("disk").join("two")).expect("room");
    let (code, _, stderr) = run_on(&run, &small, "actions/write-file.sh", &env);
    assert_eq!(code, 0, "{stderr}");
}

#[test]
fn on_a_small_system_a_step_waits_for_the_lock_of_another_step() {
    let run = Run::new();
    let small = run.dir.path().join("programs");
    programs_of_a_small_system(&small);
    let held = run.folder().join("rehearsal.held");
    std::fs::create_dir(&held).expect("the lock of another step");
    let given_back = std::thread::spawn({
        let held = held.clone();
        move || {
            // sleep: the other step holds the lock this long.
            std::thread::sleep(Duration::from_millis(500));
            std::fs::remove_dir(held).expect("give it back");
        }
    });

    let started = Instant::now();
    let env = [("TUMULT_AREA", "cfg"), ("TUMULT_NAME", "app.conf")];
    let (code, _, stderr) = run_on(&run, &small, "actions/write-file.sh", &env);

    given_back.join().expect("the other step");
    assert_eq!(code, 0, "{stderr}");
    assert!(started.elapsed() >= Duration::from_millis(400), "no wait");
    assert!(!held.exists());
}

#[test]
fn a_step_waits_for_the_lock_with_the_flock_of_busybox_too() {
    // The flock of Alpine knows no -w.
    let run = Run::new();
    let small = run.dir.path().join("programs");
    programs_of_a_small_system(&small);
    let flock = format!(
        "#!/bin/sh\ncase \"$1\" in -*w*) echo \"unrecognized option: w\" >&2; exit 1 ;; esac\n\
         exec {} \"$@\"\n",
        program_here("flock").display()
    );
    tumult_test_utils::write_executable(small.join("flock"), &flock);
    let held = std::fs::File::create(run.folder().join("rehearsal.lock")).expect("a lock file");
    held.lock().expect("the lock of another step");
    let given_back = std::thread::spawn(move || {
        // sleep: the other step holds the lock this long.
        std::thread::sleep(Duration::from_millis(500));
        drop(held);
    });

    let started = Instant::now();
    let env = [("TUMULT_AREA", "cfg"), ("TUMULT_NAME", "app.conf")];
    let (code, _, stderr) = run_on(&run, &small, "actions/write-file.sh", &env);

    given_back.join().expect("the other step");
    assert_eq!(code, 0, "{stderr}");
    assert!(started.elapsed() >= Duration::from_millis(400), "no wait");
}
