//! The bundled scripts run only fixed programs on fixed files. A value of
//! the environment does not name a program, a command, a folder of
//! programs or a file that a script writes or removes, and a value that
//! names a process can not read as an option or match every process.
//!
//! Each script runs with `/bin/sh` in a temp folder of the test. `PATH`
//! holds only stand-ins that the test wrote, which write their name and
//! their arguments to a file, and links to a few text tools.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Text tools the scripts use, linked from the machine.
const TEXT_TOOLS: [&str; 15] = [
    "awk", "cat", "cut", "date", "dirname", "grep", "head", "mkdir", "rm", "rmdir", "sed", "sh",
    "touch", "tr", "wc",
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
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("{tool} is not on this machine"));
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
        write_executable(&self.path("bin").join(name), &body);
    }

    /// A program of the test at `name`, outside `bin`: it leaves the file
    /// `planted-ran`.
    fn plant(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).expect("a folder");
        let body = format!("#!/bin/sh\n: > '{}'\n", self.path("planted-ran").display());
        write_executable(&path, &body);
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

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write a program");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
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
    ("tumult-process/actions/kill-process.sh", "pkill"),
    ("tumult-process/actions/suspend-process.sh", "pkill"),
    ("tumult-process/actions/resume-process.sh", "pkill"),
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
        for pattern in [".", "...", ".*", "^", "a|", "[a-z]", "x?"] {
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

#[test]
fn a_process_name_reaches_its_program_after_the_end_of_the_options() {
    for (script, program) in PROCESS_SCRIPTS {
        let bench = Bench::new();
        bench.stand_in("pkill", "");
        bench.stand_in("pgrep", "echo 1");

        bench.run(script, &[("TUMULT_NAME", "nginx")]);

        let calls = bench.calls();
        let call = calls
            .first()
            .unwrap_or_else(|| panic!("{script} ran nothing"));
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
