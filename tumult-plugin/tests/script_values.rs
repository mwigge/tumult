//! The bundled scripts run only fixed programs on fixed files. A value of
//! the environment does not name a program, a command, a folder of
//! programs or a file that a script writes or removes, and a value that
//! names a process can not read as an option or match every process.
//!
//! Each script runs with `/bin/sh` in a temp folder of the test. `PATH`
//! holds only stand-ins that the test wrote, which write their name and
//! their arguments to a file, and links to a few text tools.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Text tools the scripts use, linked from the machine.
const TEXT_TOOLS: [&str; 17] = [
    "awk", "cat", "cut", "date", "dirname", "grep", "head", "mkdir", "rm", "rmdir", "sed",
    "setsid", "sh", "sleep", "touch", "tr", "wc",
];

/// A temp folder with a `bin` of stand-ins and a folder of the run.
struct Bench {
    dir: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        std::fs::create_dir_all(dir.path().join("run")).expect("run");
        for tool in TEXT_TOOLS {
            let found = ["/usr/bin", "/bin"]
                .iter()
                .map(|folder| Path::new(folder).join(tool))
                .find(|path| path.is_file());
            // macOS has no `setsid`: only a step that starts a worker needs it.
            if found.is_none() && tool == "setsid" && cfg!(target_os = "macos") {
                continue;
            }
            let found = found.unwrap_or_else(|| panic!("{tool} is not on this machine"));
            std::os::unix::fs::symlink(found, bin.join(tool)).expect("link a tool");
        }
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A stand-in for `name` in `bin`: it writes its name and each argument
    /// on a line of `calls`, then runs `then`.
    fn stand_in(&self, name: &str, then: &str) {
        let calls = self.path("calls");
        let body = format!(
            "#!/bin/sh\nprintf '%s\\n' '{name}' \"$@\" '--end--' >> '{}'\n{then}\n",
            calls.display()
        );
        tumult_test_utils::write_executable(self.path("bin").join(name), &body);
    }

    /// A program of the test at `name`, outside `bin`: it leaves the file
    /// `planted-ran`.
    fn plant(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).expect("a folder");
        let body = format!("#!/bin/sh\n: > '{}'\n", self.path("planted-ran").display());
        tumult_test_utils::write_executable(&path, &body);
        path
    }

    fn planted_ran(&self) -> bool {
        self.path("planted-ran").exists()
    }

    /// Each call of a stand-in: its name and its arguments.
    fn calls(&self) -> Vec<Vec<String>> {
        let text = std::fs::read_to_string(self.path("calls")).unwrap_or_default();
        let mut calls = Vec::new();
        let mut call = Vec::new();
        for line in text.lines() {
            if line == "--end--" {
                calls.push(std::mem::take(&mut call));
            } else {
                call.push(line.to_string());
            }
        }
        calls
    }

    /// Run the bundled script `relative` with only `env` and the bench.
    fn run(&self, relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../plugins")
            .join(relative);
        let output = Command::new("/bin/sh")
            .arg(script)
            .current_dir(self.dir.path())
            .env_clear()
            .env("PATH", self.path("bin"))
            .env("HOME", self.dir.path())
            .env("TMPDIR", self.dir.path())
            .env("TUMULT_RUN_DIR", self.path("run"))
            .envs(env.iter().copied())
            .output()
            .expect("run sh");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    }
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_string()).collect()
}

// ── Programs and commands ────────────────────────────────────

#[test]
fn skew_clock_runs_only_its_fixed_command_under_faketime() {
    let bench = Bench::new();
    bench.stand_in("faketime", "shift\nexec \"$@\"");
    let marker = bench.path("command-ran");
    let command = format!("touch {}", marker.display());

    let (code, _, stderr) = bench.run(
        "tumult-timewarp/actions/skew-clock.sh",
        &[
            ("TUMULT_FAKETIME_CMD", &command),
            ("TUMULT_SKEW_SECONDS", "60"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert!(!marker.exists(), "a command of the environment ran");
    assert_eq!(
        bench.calls(),
        vec![strings(&["faketime", "+60s", "date", "-u", "+%s"])]
    );
}

#[test]
fn clock_offset_runs_only_its_fixed_command_in_the_target() {
    let bench = Bench::new();
    bench.stand_in("docker", "echo 100");
    let command = format!("touch {}", bench.path("command-ran").display());

    let (code, _, stderr) = bench.run(
        "tumult-timewarp/probes/clock-offset.sh",
        &[("TUMULT_TARGET", "app"), ("TUMULT_TARGET_CMD", &command)],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        bench.calls(),
        vec![strings(&["docker", "exec", "app", "date", "-u", "+%s"])]
    );
}

// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn k6_start_runs_the_k6_of_its_path_and_no_program_the_environment_names() {
    let bench = Bench::new();
    bench.stand_in("k6", "");
    let planted = bench.plant("planted/k6");
    std::fs::write(bench.path("load.js"), "export default function () {}\n").unwrap();

    let (code, _, stderr) = bench.run(
        "tumult-loadtest/drivers/k6-start.sh",
        &[
            ("TUMULT_K6_SCRIPT", "load.js"),
            ("TUMULT_K6_BINARY", planted.to_str().unwrap()),
        ],
    );
    // k6 runs in the background: wait for its call.
    for _ in 0..50 {
        if !bench.calls().is_empty() {
            break;
        }
        // sleep: k6 runs as a child the script leaves behind, with no event
        // this test can wait on; the stand-in writes its call at once.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    assert_eq!(code, 0, "{stderr}");
    assert!(!bench.planted_ran(), "a program of the environment ran");
    assert_eq!(bench.calls()[0][0], "k6");
}

#[test]
fn the_kafka_probes_run_the_kafka_tools_of_their_path_and_no_folder_the_environment_names() {
    let bench = Bench::new();
    bench.stand_in("kafka-broker-api-versions.sh", "");
    bench.plant("kafka/bin/kafka-broker-api-versions.sh");

    let (code, stdout, stderr) = bench.run(
        "tumult-kafka/probes/broker-count.sh",
        &[("TUMULT_KAFKA_DIR", bench.path("kafka").to_str().unwrap())],
    );

    assert_eq!((code, stdout.trim()), (0, "0"), "{stderr}");
    assert!(!bench.planted_ran(), "a program of the environment ran");
    assert_eq!(bench.calls()[0][0], "kafka-broker-api-versions.sh");
}

// ── Files that a script writes or removes ───────────────────

#[test]
fn k6_stop_removes_no_pid_file_that_the_environment_names() {
    let bench = Bench::new();
    let other = bench.path("other.pid");
    std::fs::write(&other, "notanumber\nwritten by k6-start\n").unwrap();

    let (code, _, stderr) = bench.run(
        "tumult-loadtest/drivers/k6-stop.sh",
        &[("TUMULT_K6_PIDFILE", other.to_str().unwrap())],
    );

    assert_eq!(code, 0, "{stderr}");
    assert!(other.exists(), "k6-stop removed a file of another run");
}

#[test]
fn k6_stop_removes_the_pid_file_that_k6_start_of_the_same_run_wrote() {
    let bench = Bench::new();
    let own = bench.path("run/k6.pid");
    std::fs::write(&own, "notanumber\nwritten by k6-start\n").unwrap();

    let (code, _, stderr) = bench.run("tumult-loadtest/drivers/k6-stop.sh", &[]);

    assert_eq!(code, 0, "{stderr}");
    assert!(!own.exists(), "the pid file of the run stays");
}

#[test]
fn restore_clock_removes_no_file_of_a_folder_the_environment_names() {
    let bench = Bench::new();
    let folder = bench.path("elsewhere");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("timewarp.key"), "a key of somebody\n").unwrap();

    let (code, _, stderr) = bench.run(
        "tumult-timewarp/actions/restore-clock.sh",
        &[("TUMULT_TW_STATE_DIR", folder.to_str().unwrap())],
    );

    assert_eq!(code, 0, "{stderr}");
    assert!(
        folder.join("timewarp.key").exists(),
        "a file elsewhere was removed"
    );
}

#[test]
fn restore_clock_removes_the_files_of_the_clock_actions_in_the_folder_of_the_run() {
    let bench = Bench::new();
    let state = bench.path("run/timewarp");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("timewarp.key"), "key\n").unwrap();

    let (code, _, stderr) = bench.run("tumult-timewarp/actions/restore-clock.sh", &[]);

    assert_eq!(code, 0, "{stderr}");
    assert!(!state.exists(), "the folder of the clock actions stays");
}

// ── Processes ────────────────────────────────────────────────

/// The process scripts and the program each one starts for a name.
const PROCESS_SCRIPTS: [(&str, &str); 5] = [
    ("tumult-process/actions/kill-process.sh", "pgrep"),
    ("tumult-process/actions/suspend-process.sh", "pgrep"),
    ("tumult-process/actions/resume-process.sh", "pgrep"),
    ("tumult-process/probes/process-exists.sh", "pgrep"),
    ("tumult-process/probes/process-resources.sh", "pgrep"),
];

#[test]
fn a_process_name_or_pattern_that_reads_as_an_option_is_refused() {
    for (script, _) in PROCESS_SCRIPTS {
        for (variable, value) in [
            ("TUMULT_NAME", "-u0"),
            ("TUMULT_PATTERN", "-u0"),
            ("TUMULT_NAME", "--version"),
            ("TUMULT_PATTERN", "--signal=KILL"),
        ] {
            let bench = Bench::new();
            bench.stand_in("pkill", "");
            bench.stand_in("pgrep", "echo 1");

            let (code, _, stderr) = bench.run(script, &[(variable, value)]);

            assert_ne!(code, 0, "{script} {variable} {value}");
            assert!(stderr.contains(variable), "{script}: {stderr}");
            assert_eq!(bench.calls(), Vec::<Vec<String>>::new(), "{script} {value}");
        }
    }
}

#[test]
fn a_process_pattern_that_can_match_every_process_is_refused() {
    for (script, _) in PROCESS_SCRIPTS {
        for pattern in [
            ".", "...", ".*", "^", "a|", "[a-z]", "x?", "......", ".*.*.*", "[a-z]+.+",
        ] {
            let bench = Bench::new();
            bench.stand_in("pkill", "");
            bench.stand_in("pgrep", "echo 1");

            let (code, _, _) = bench.run(script, &[("TUMULT_PATTERN", pattern)]);

            assert_ne!(code, 0, "{script} {pattern}");
            assert_eq!(
                bench.calls(),
                Vec::<Vec<String>>::new(),
                "{script} {pattern}"
            );
        }
    }
}

/// A name or a pattern holds three letters or digits in a row, even when it
/// is long enough.
#[test]
fn a_process_value_without_three_letters_or_digits_in_a_row_is_refused() {
    for (script, _) in PROCESS_SCRIPTS {
        for variable in ["TUMULT_NAME", "TUMULT_PATTERN"] {
            let bench = Bench::new();
            bench.stand_in("pkill", "");
            bench.stand_in("pgrep", "echo 1");

            let (code, _, err) = bench.run(script, &[(variable, "a_b_c_d_e")]);

            assert_ne!(code, 0, "{script} {variable}");
            assert!(
                err.contains("three letters or digits in a row"),
                "{script}: {err}"
            );
            assert_eq!(bench.calls(), Vec::<Vec<String>>::new(), "{script}");
        }
    }
}

#[test]
fn a_process_name_reaches_its_program_after_the_end_of_the_options() {
    for (script, program) in PROCESS_SCRIPTS {
        let bench = Bench::new();
        bench.stand_in("pkill", "");
        bench.stand_in("pgrep", "echo 1");

        bench.run(script, &[("TUMULT_NAME", "nginx")]);

        let calls = bench.calls();
        let call = calls
            .iter()
            .find(|call| call[0] == program)
            .unwrap_or_else(|| panic!("{script} ran no {program}"));
        assert_eq!(call[0], program, "{script}");
        assert_eq!(
            call[call.len() - 2..],
            strings(&["--", "nginx"]),
            "{script}: {call:?}"
        );
    }
}

/// The variables a script needs besides the one a test tries.
type Others = &'static [(&'static str, &'static str)];

/// Scripts that pass a name or an address to a program, and the variable
/// that holds it, with the others they need.
const NAMED_TARGETS: [(&str, &str, Others); 8] = [
    (
        "tumult-containers/actions/kill-container.sh",
        "TUMULT_CONTAINER_ID",
        &[],
    ),
    (
        "tumult-containers/probes/container-status.sh",
        "TUMULT_CONTAINER_ID",
        &[],
    ),
    (
        "tumult-db-postgres/actions/stop-primary.sh",
        "TUMULT_CONTAINER_ID",
        &[],
    ),
    (
        "tumult-db-postgres/actions/start-primary.sh",
        "TUMULT_CONTAINER_ID",
        &[],
    ),
    (
        "tumult-kafka/probes/consumer-lag.sh",
        "TUMULT_CONSUMER_GROUP",
        &[],
    ),
    (
        "tumult-kafka/probes/consumer-lag.sh",
        "TUMULT_KAFKA_BOOTSTRAP",
        &[("TUMULT_CONSUMER_GROUP", "orders")],
    ),
    (
        "tumult-kafka/probes/broker-count.sh",
        "TUMULT_KAFKA_BOOTSTRAP",
        &[],
    ),
    (
        "tumult-pumba/actions/netem-delay.sh",
        "TUMULT_INTERFACE",
        &[("TUMULT_CONTAINER", "app")],
    ),
];

#[test]
fn a_name_or_an_address_that_reads_as_an_option_reaches_no_program() {
    for (script, variable, others) in NAMED_TARGETS {
        let bench = Bench::new();
        for program in [
            "docker",
            "podman",
            "pumba",
            "kafka-consumer-groups",
            "kafka-broker-api-versions",
        ] {
            bench.stand_in(program, "");
        }
        let mut env = others.to_vec();
        env.push((variable, "-v"));

        let (code, _, stderr) = bench.run(script, &env);

        assert_ne!(code, 0, "{script} {variable}");
        assert!(stderr.contains(variable), "{script}: {stderr}");
        assert_eq!(
            bench.calls(),
            Vec::<Vec<String>>::new(),
            "{script} {variable}"
        );
    }
}

/// The scripts that signal processes.
const SIGNAL_SCRIPTS: [&str; 3] = [
    "tumult-process/actions/kill-process.sh",
    "tumult-process/actions/suspend-process.sh",
    "tumult-process/actions/resume-process.sh",
];

/// A pid that no process of this machine can have.
fn no_process(offset: u32) -> u32 {
    let most: u32 = std::fs::read_to_string("/proc/sys/kernel/pid_max")
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(4_194_304);
    most + offset
}

/// A process of the test that a signal 0 may reach: it only sleeps.
struct Sleeper(std::process::Child);

impl Sleeper {
    fn start() -> Self {
        Self(
            Command::new("sleep")
                .arg("30")
                .spawn()
                .expect("start sleep"),
        )
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Bench {
    /// Stand-ins for `ps` and `pgrep`. The table of `ps` holds the test,
    /// which starts each script, as Tumult, with `parent` as its parent,
    /// `child` below it and `grandchild` below `child`. `pgrep` finds
    /// `found`.
    fn processes(&self, parent: u32, child: u32, grandchild: u32, found: &[u32]) {
        let tumult = std::process::id();
        let table = format!("{tumult} {parent}\n{child} {tumult}\n{grandchild} {child}\n");
        std::fs::write(self.path("ps-table"), table).expect("the table");
        let found: Vec<String> = found.iter().map(u32::to_string).collect();
        let found = found.join("\n") + "\n";
        std::fs::write(self.path("pgrep-found"), found).expect("the matches");
        self.stand_in("ps", &format!("cat '{}'", self.path("ps-table").display()));
        self.stand_in(
            "pgrep",
            &format!("cat '{}'", self.path("pgrep-found").display()),
        );
    }
}

/// The pids a script said it signalled.
fn signalled(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| line.split(" to PID ").nth(1))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_step_never_signals_tumult_its_parent_or_a_process_tumult_started() {
    let other = Sleeper::start();
    let (parent, child, grandchild) = (no_process(1), no_process(2), no_process(3));
    let tumult = std::process::id();
    let bench = Bench::new();
    bench.processes(
        parent,
        child,
        grandchild,
        &[tumult, parent, child, grandchild, 1, other.pid()],
    );

    let (_, stdout, stderr) = bench.run(
        "tumult-process/actions/kill-process.sh",
        &[("TUMULT_NAME", "worker"), ("TUMULT_SIGNAL", "0")],
    );

    assert_eq!(
        signalled(&stdout),
        [other.pid().to_string()],
        "{stdout}{stderr}"
    );
}

#[test]
fn a_pid_of_tumult_or_of_the_system_is_refused() {
    let (parent, child, grandchild) = (no_process(1), no_process(2), no_process(3));
    let tumult = std::process::id();
    let mut cases = vec![
        ("tumult-process/actions/kill-process.sh", 0),
        ("tumult-process/actions/kill-process.sh", tumult),
        ("tumult-process/actions/kill-process.sh", parent),
    ];
    for script in SIGNAL_SCRIPTS {
        cases.push((script, 1));
        cases.push((script, child));
        cases.push((script, grandchild));
    }
    for (script, pid) in cases {
        let bench = Bench::new();
        bench.processes(parent, child, grandchild, &[]);
        let pid = pid.to_string();

        let (code, stdout, stderr) = bench.run(
            script,
            &[("TUMULT_PID", pid.as_str()), ("TUMULT_SIGNAL", "0")],
        );

        assert_ne!(code, 0, "{script} {pid}: {stdout}");
        assert!(stderr.contains("TUMULT_PID"), "{script} {pid}: {stderr}");
        assert!(!stdout.contains("killed"), "{script} {pid}: {stdout}");
        assert!(!stdout.contains("suspended"), "{script} {pid}: {stdout}");
        assert!(!stdout.contains("resumed"), "{script} {pid}: {stdout}");
    }
}

#[test]
fn a_pattern_signals_one_process_unless_the_step_gives_a_count() {
    let (first, second) = (Sleeper::start(), Sleeper::start());
    let both = [first.pid(), second.pid()];
    let bench = Bench::new();
    bench.processes(no_process(1), no_process(2), no_process(3), &both);
    let pattern = [("TUMULT_PATTERN", "worker --queue"), ("TUMULT_SIGNAL", "0")];

    let (code, stdout, stderr) = bench.run("tumult-process/actions/kill-process.sh", &pattern);
    let mut counted = pattern.to_vec();
    counted.push(("TUMULT_COUNT", "2"));
    let (_, allowed, _) = bench.run("tumult-process/actions/kill-process.sh", &counted);

    assert_ne!(code, 0, "{stdout}");
    assert!(signalled(&stdout).is_empty(), "{stdout}");
    assert!(stderr.contains("matches 2 processes"), "{stderr}");
    assert_eq!(
        signalled(&allowed),
        both.map(|pid| pid.to_string()),
        "{allowed}"
    );
}

#[test]
fn a_pattern_shorter_than_six_characters_is_refused() {
    for script in PROCESS_SCRIPTS.map(|(script, _)| script) {
        let bench = Bench::new();
        bench.processes(no_process(1), no_process(2), no_process(3), &[]);

        let (code, _, stderr) = bench.run(script, &[("TUMULT_PATTERN", "nginx")]);

        assert_ne!(code, 0, "{script}");
        assert!(
            stderr.contains("at least 6 characters other than '.'"),
            "{script}: {stderr}"
        );
        assert!(
            !bench.calls().iter().any(|call| call[0] == "pgrep"),
            "{script}"
        );
    }
}

#[test]
fn the_json_a_script_prints_holds_each_value_as_text() {
    let traceparent = "00-\"x\"\n-\\-01";
    for (script, extra) in [
        ("tumult-pumba/actions/netem-delay.sh", &[][..]),
        ("tumult-pumba/actions/kill-container.sh", &[][..]),
        (
            "tumult-pumba/actions/netem-loss.sh",
            &[("TUMULT_TARGET_IP", "10.0.0.1")][..],
        ),
    ] {
        let bench = Bench::new();
        bench.stand_in("pumba", "");
        let mut env = vec![("TUMULT_CONTAINER", "web-1"), ("TRACEPARENT", traceparent)];
        env.extend_from_slice(extra);

        let (code, stdout, stderr) = bench.run(script, &env);

        assert_eq!(code, 0, "{script}: {stderr}");
        let document = stdout
            .lines()
            .find(|line| line.starts_with('{'))
            .unwrap_or_else(|| panic!("{script} printed no JSON: {stdout}"));
        let value: serde_json::Value = serde_json::from_str(document)
            .unwrap_or_else(|error| panic!("{script}: {error}: {document}"));
        assert_eq!(value["chaos.container"], "web-1", "{script}");
        assert_eq!(value["traceparent"], traceparent, "{script}");
    }
}

#[test]
fn a_name_signals_one_process_unless_the_step_gives_a_count() {
    let (first, second) = (Sleeper::start(), Sleeper::start());
    let both = [first.pid(), second.pid()];
    for script in SIGNAL_SCRIPTS {
        let bench = Bench::new();
        bench.processes(no_process(1), no_process(2), no_process(3), &both);
        let name = [("TUMULT_NAME", "worker"), ("TUMULT_SIGNAL", "0")];

        let (code, stdout, stderr) = bench.run(script, &name);
        let mut counted = name.to_vec();
        counted.push(("TUMULT_COUNT", "2"));
        let (_, allowed, _) = bench.run(script, &counted);

        assert_ne!(code, 0, "{script}: {stdout}");
        assert!(signalled(&stdout).is_empty(), "{script}: {stdout}");
        assert!(stderr.contains("matches 2 processes"), "{script}: {stderr}");
        assert_eq!(
            signalled(&allowed),
            both.map(|pid| pid.to_string()),
            "{script}: {allowed}"
        );
    }
}

#[test]
fn a_name_is_the_whole_name_of_a_process_and_each_sign_stands_for_itself() {
    let other = Sleeper::start();
    for (script, _) in PROCESS_SCRIPTS {
        let bench = Bench::new();
        bench.processes(no_process(1), no_process(2), no_process(3), &[other.pid()]);

        let (_, stdout, stderr) = bench.run(
            script,
            &[("TUMULT_NAME", "web.app"), ("TUMULT_SIGNAL", "0")],
        );

        let asked: Vec<Vec<String>> = bench
            .calls()
            .into_iter()
            .filter(|call| call[0] == "pgrep")
            .collect();
        assert!(!asked.is_empty(), "{script}: {stdout}{stderr}");
        for call in asked {
            assert!(call.contains(&"-x".to_string()), "{script}: {call:?}");
            assert_eq!(
                call.last().map(String::as_str),
                Some("web\\.app"),
                "{script}"
            );
        }
    }
}

#[test]
fn a_pattern_needs_six_characters_that_stand_for_themselves() {
    for (script, _) in PROCESS_SCRIPTS {
        for pattern in ["abc.......", "work.e", "nginx."] {
            let bench = Bench::new();
            bench.processes(no_process(1), no_process(2), no_process(3), &[]);

            let (code, _, stderr) = bench.run(script, &[("TUMULT_PATTERN", pattern)]);

            assert_ne!(code, 0, "{script} {pattern}");
            assert!(
                stderr.contains("at least 6 characters other than '.'"),
                "{script} {pattern}: {stderr}"
            );
            assert!(
                !bench.calls().iter().any(|call| call[0] == "pgrep"),
                "{script} {pattern}"
            );
        }
    }
}

#[test]
fn a_count_above_sixteen_is_refused() {
    let other = Sleeper::start();
    for script in SIGNAL_SCRIPTS {
        let bench = Bench::new();
        bench.processes(no_process(1), no_process(2), no_process(3), &[other.pid()]);

        let (code, stdout, stderr) = bench.run(
            script,
            &[
                ("TUMULT_PATTERN", "worker --queue"),
                ("TUMULT_COUNT", "17"),
                ("TUMULT_SIGNAL", "0"),
            ],
        );

        assert_ne!(code, 0, "{script}: {stdout}");
        assert!(stderr.contains("TUMULT_COUNT"), "{script}: {stderr}");
        assert!(signalled(&stdout).is_empty(), "{script}: {stdout}");
    }
}

#[test]
fn the_password_file_of_a_postgres_step_is_in_the_folder_of_its_run() {
    let bench = Bench::new();
    // mktemp makes the file in a folder of the bench.
    let mktemp = ["/usr/bin/mktemp", "/bin/mktemp"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .expect("mktemp is on this machine");
    std::os::unix::fs::symlink(mktemp, bench.path("bin/mktemp")).expect("link mktemp");
    let seen = bench.path("password-file");
    bench.stand_in(
        "psql",
        &format!("printf '%s' \"$PGPASSFILE\" > '{}'\necho t", seen.display()),
    );

    let (code, stdout, stderr) = bench.run(
        "tumult-db-postgres/actions/kill-connections.sh",
        &[
            ("TUMULT_PG_DATABASE", "orders"),
            ("TUMULT_PG_PASSWORD", "s:e"),
        ],
    );

    assert_eq!(code, 0, "{stdout}{stderr}");
    let file = std::fs::read_to_string(&seen).expect("psql saw a password file");
    assert!(
        Path::new(&file).starts_with(bench.path("run")),
        "{file} is outside the folder of the run"
    );
    assert!(!Path::new(&file).exists(), "the file stays after the step");
}
