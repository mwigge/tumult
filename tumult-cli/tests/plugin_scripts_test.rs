//! Tests for the bundled script plugins.
//!
//! Validates that:
//! 1. Plugin manifests parse correctly as TOON
//! 2. Probe scripts execute and produce output on the current platform
//! 3. Scripts validate required environment variables
//! 4. Scripts that query a service fail when the query fails

mod lab;

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;

use lab::{result, step, Lab};
use tumult_core::types::{ActivityStatus, ExperimentStatus};

/// Get workspace root (parent of tumult-cli/).
fn ws() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn plugin_path(relative: &str) -> String {
    ws().join("plugins")
        .join(relative)
        .to_str()
        .unwrap()
        .to_string()
}

/// Parse a plugin.toon manifest and verify it has expected fields.
fn assert_manifest_valid(plugin_dir: &str) {
    let path = plugin_path(&format!("{plugin_dir}/plugin.toon"));
    let content =
        std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("manifest not found: {path}"));
    assert!(content.contains("name:"), "manifest missing name field");
    assert!(
        content.contains("version:"),
        "manifest missing version field"
    );
    assert!(
        content.contains("actions") || content.contains("probes"),
        "manifest missing actions/probes"
    );
}

fn assert_script_executable(relative: &str) {
    let path = plugin_path(relative);
    let metadata = std::fs::metadata(&path).unwrap_or_else(|_| panic!("script not found: {path}"));
    let mode = metadata.permissions().mode();
    assert!(
        mode & 0o111 != 0,
        "script not executable: {path} (mode: {mode:o})"
    );
}

fn run_script(relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
    let path = plugin_path(relative);
    let mut cmd = Command::new("sh");
    cmd.arg(&path);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let output = cmd
        .output()
        .unwrap_or_else(|e| panic!("failed to run {path}: {e}"));
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

// ═══════════════════════════════════════════════════════════════
// tumult-stress
// ═══════════════════════════════════════════════════════════════

#[test]
fn stress_manifest_parses() {
    assert_manifest_valid("tumult-stress");
}

#[test]
fn stress_scripts_are_executable() {
    for script in &[
        "tumult-stress/actions/cpu-stress.sh",
        "tumult-stress/actions/memory-stress.sh",
        "tumult-stress/actions/io-stress.sh",
        "tumult-stress/actions/combined-stress.sh",
        "tumult-stress/probes/cpu-utilization.sh",
        "tumult-stress/probes/memory-utilization.sh",
        "tumult-stress/probes/io-utilization.sh",
    ] {
        assert_script_executable(script);
    }
}

#[test]
fn cpu_utilization_probe_produces_number() {
    let (code, stdout, _) = run_script("tumult-stress/probes/cpu-utilization.sh", &[]);
    assert_eq!(code, 0, "cpu-utilization probe failed");
    let value: f64 = stdout
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("cpu-utilization output not a number: '{}'", stdout.trim()));
    assert!(
        (0.0..=100.0).contains(&value),
        "cpu value out of range: {value}"
    );
}

#[test]
fn memory_utilization_probe_produces_number() {
    let (code, stdout, _) = run_script("tumult-stress/probes/memory-utilization.sh", &[]);
    assert_eq!(code, 0, "memory-utilization probe failed");
    let value: f64 = stdout.trim().parse().unwrap_or_else(|_| {
        panic!(
            "memory-utilization output not a number: '{}'",
            stdout.trim()
        )
    });
    assert!(
        (0.0..=100.0).contains(&value),
        "memory value out of range: {value}"
    );
}

#[test]
fn stress_action_fails_without_stressng() {
    let (code, _, stderr) = run_script(
        "tumult-stress/actions/cpu-stress.sh",
        &[("TUMULT_TIMEOUT", "1")],
    );
    if code != 0 {
        assert!(
            stderr.contains("stress-ng not found"),
            "expected stress-ng not found error, got: {stderr}"
        );
    }
}

// ═══════════════════════════════════════════════════════════════
// tumult-containers
// ═══════════════════════════════════════════════════════════════

#[test]
fn containers_manifest_parses() {
    assert_manifest_valid("tumult-containers");
}

#[test]
fn containers_scripts_are_executable() {
    for script in &[
        "tumult-containers/actions/kill-container.sh",
        "tumult-containers/actions/stop-container.sh",
        "tumult-containers/actions/pause-container.sh",
        "tumult-containers/actions/unpause-container.sh",
        "tumult-containers/actions/limit-cpu.sh",
        "tumult-containers/actions/limit-memory.sh",
        "tumult-containers/probes/container-status.sh",
        "tumult-containers/probes/container-health.sh",
    ] {
        assert_script_executable(script);
    }
}

#[test]
fn container_action_requires_container_id() {
    let (code, _, stderr) = run_script("tumult-containers/actions/kill-container.sh", &[]);
    assert_ne!(code, 0, "should fail without TUMULT_CONTAINER_ID");
    assert!(
        stderr.contains("TUMULT_CONTAINER_ID"),
        "error should mention missing var, got: {stderr}"
    );
}

// ═══════════════════════════════════════════════════════════════
// tumult-process
// ═══════════════════════════════════════════════════════════════

#[test]
fn process_manifest_parses() {
    assert_manifest_valid("tumult-process");
}

#[test]
fn process_scripts_are_executable() {
    for script in &[
        "tumult-process/actions/kill-process.sh",
        "tumult-process/actions/suspend-process.sh",
        "tumult-process/actions/resume-process.sh",
        "tumult-process/probes/process-exists.sh",
        "tumult-process/probes/process-resources.sh",
    ] {
        assert_script_executable(script);
    }
}

#[test]
fn process_exists_probe_detects_current_shell() {
    let pid = std::process::id();
    let (code, stdout, _) = run_script(
        "tumult-process/probes/process-exists.sh",
        &[("TUMULT_PID", &pid.to_string())],
    );
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "true");
}

#[test]
fn process_exists_probe_detects_missing_pid() {
    let (code, stdout, _) = run_script(
        "tumult-process/probes/process-exists.sh",
        &[("TUMULT_PID", "999999999")],
    );
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "false");
}

#[test]
fn process_resources_probe_returns_json() {
    let pid = std::process::id();
    let (code, stdout, _) = run_script(
        "tumult-process/probes/process-resources.sh",
        &[("TUMULT_PID", &pid.to_string())],
    );
    assert_eq!(code, 0);
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|_| panic!("not valid JSON: '{}'", stdout.trim()));
    assert!(parsed.get("cpu_percent").is_some());
    assert!(parsed.get("mem_percent").is_some());
    assert!(parsed.get("running").is_some());
}

#[test]
fn process_action_requires_target() {
    let (code, _, stderr) = run_script("tumult-process/actions/kill-process.sh", &[]);
    assert_ne!(code, 0);
    assert!(
        stderr.contains("TUMULT_PID") || stderr.contains("required"),
        "error should mention missing target, got: {stderr}"
    );
}

// ═══════════════════════════════════════════════════════════════
// Scripts that call a service or a tool of the machine, run against stand-ins
//
// The service tools these scripts call (the Kafka tools, docker, mysql, psql
// and redis-cli), the tools that read or change the machine (tc, ping, top)
// and uname are stand-ins this file writes into a temp dir, and every test
// checks that its stand-ins ran. No such tool of the machine is started.
// ═══════════════════════════════════════════════════════════════

const CONSUMER_LAG: &str = "tumult-kafka/probes/consumer-lag.sh";
const UNDER_REPLICATED: &str = "tumult-kafka/probes/under-replicated.sh";
const BROKER_COUNT: &str = "tumult-kafka/probes/broker-count.sh";
const CLOCK_OFFSET: &str = "tumult-timewarp/probes/clock-offset.sh";
const REDIS_INFO: &str = "tumult-db-redis/probes/redis-info.sh";
const MYSQL_KILL_CONNECTIONS: &str = "tumult-db-mysql/actions/kill-connections.sh";
const POSTGRES_KILL_CONNECTIONS: &str = "tumult-db-postgres/actions/kill-connections.sh";
const POSTGRES_BACKUP: &str = "tumult-db-postgres/actions/backup.sh";
const POSTGRES_RESTORE: &str = "tumult-db-postgres/actions/restore.sh";
const POSTGRES_STOP_PRIMARY: &str = "tumult-db-postgres/actions/stop-primary.sh";
const POSTGRES_START_PRIMARY: &str = "tumult-db-postgres/actions/start-primary.sh";
const POSTGRES_PROMOTE_REPLICA: &str = "tumult-db-postgres/actions/promote-replica.sh";
const POSTGRES_WRITE_MARKERS: &str = "tumult-db-postgres/actions/write-markers.sh";
const POSTGRES_MARKERS_LOST: &str = "tumult-db-postgres/probes/markers-lost.sh";
const POSTGRES_DROP_DATABASE: &str = "tumult-db-postgres/actions/drop-database.sh";

/// The service tools the scripts look for on `PATH`, and the tools of the
/// machine they read or change.
const SERVICE_TOOLS: [&str; 21] = [
    "docker",
    "ip",
    "iptables",
    "getent",
    "podman",
    "pg_isready",
    "mysql",
    "psql",
    "pg_dump",
    "pg_restore",
    "redis-cli",
    "kafka-topics",
    "kafka-topics.sh",
    "kafka-consumer-groups",
    "kafka-consumer-groups.sh",
    "kafka-broker-api-versions",
    "kafka-broker-api-versions.sh",
    "tc",
    "ping",
    "top",
    "uname",
];

/// The shell, and the tools of the machine a script needs to run at all.
const SHELL_TOOLS: [&str; 7] = ["sh", "cat", "dirname", "grep", "sed", "awk", "tr"];

/// The tool `name` on the `PATH` of this test.
fn tool_of_the_machine(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|tool| tool.is_file())
        .unwrap_or_else(|| panic!("{name} is not on PATH"))
}

/// What a service tool does until a test gives it an answer.
const NO_STAND_IN: &str = "echo \"$0: this test gave the tool no answer\" >&2\nexit 97";

/// Stand-ins for the tools of a script, in a temp dir. A stand-in writes
/// its name and its arguments to `calls` before it answers, so a test sees
/// that the stand-in ran and not a tool of the machine.
struct Stubs {
    dir: tempfile::TempDir,
}

impl Stubs {
    /// Every service tool starts as a stand-in that refuses, so a test that
    /// forgets one cannot start a tool of the machine.
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("bin")).expect("bin dir");
        let stubs = Self { dir };
        for name in SERVICE_TOOLS {
            stubs.tool(&format!("bin/{name}"), NO_STAND_IN);
        }
        stubs
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A stand-in at `relative` that leaves its call in `calls`, then runs
    /// `answer`. Tools that a script finds on `PATH` go in `bin`.
    fn tool(&self, relative: &str, answer: &str) {
        let path = self.path(relative);
        let dir = path.parent().expect("a tool has a dir");
        let name = path
            .file_name()
            .expect("a tool has a name")
            .to_string_lossy();
        std::fs::create_dir_all(dir).expect("tool dir");
        let calls = self.path("calls");
        let record = format!(r#"printf '%s\n' "{name} $*" >> '{}'"#, calls.display());
        tumult_test_utils::fake_bin(dir, &name, &format!("{record}\n{answer}"));
    }

    /// The `PATH` of a run of `tumult` whose process step runs a plugin
    /// script: the stand-ins of `bin`, then the tools of the machine.
    fn system_path(&self) -> String {
        format!("{}:/usr/bin:/bin", self.path("bin").display())
    }

    /// The text of the file `name` of the temp dir.
    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).expect("a file")
    }

    /// The calls of the stand-ins, one line each: the name and the arguments.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.path("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Run the plugin script at `relative` with `sh`: `bin` comes first on
    /// `PATH`, and the temp dir is `HOME`, `TMPDIR` and the working dir.
    fn run(&self, relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
        let path = format!(
            "{}:{}",
            self.path("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        self.run_on(&path, relative, env)
    }

    /// Run the plugin script at `relative` as `run` does, with only `bin`
    /// and links to the shell tools of the machine on `PATH`. A tool the
    /// script looks for first, such as `pumba`, is then not found unless
    /// the test made a stand-in for it.
    fn run_alone(&self, relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
        let tools = self.path("tools");
        std::fs::create_dir(&tools).expect("tools dir");
        for name in SHELL_TOOLS {
            std::os::unix::fs::symlink(tool_of_the_machine(name), tools.join(name))
                .expect("link a shell tool");
        }
        let path = format!("{}:{}", self.path("bin").display(), tools.display());
        self.run_on(&path, relative, env)
    }

    fn run_on(&self, path: &str, relative: &str, env: &[(&str, &str)]) -> (i32, String, String) {
        let output = Command::new("sh")
            .arg(plugin_path(relative))
            .current_dir(self.dir.path())
            .env("PATH", path)
            .env("HOME", self.dir.path())
            .env("TMPDIR", self.dir.path())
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

/// The probe failed, printed no reading, and passed on `message`, the
/// line its tool wrote on stderr.
fn assert_failed_with(run: &(i32, String, String), message: &str) {
    let (code, stdout, stderr) = run;
    assert_ne!(*code, 0, "a query that failed is not a reading: {stdout}");
    assert_eq!(stdout, "", "no reading on stdout");
    assert!(
        stderr.contains(message),
        "the message of the tool: {stderr}"
    );
}

/// A script whose tool got no answer from the test reaches the refusing
/// stand-in, not a tool of the machine.
#[test]
fn a_tool_the_test_gave_no_answer_refuses_and_no_tool_of_the_machine_runs() {
    let stubs = Stubs::new();

    let run = stubs.run(REDIS_INFO, &[]);

    assert_eq!(stubs.calls(), ["redis-cli -h localhost -p 6379 INFO"]);
    assert_eq!(run.0, 97, "{}", run.2);
    assert_failed_with(&run, "this test gave the tool no answer");
}

// ── tumult-kafka ──────────────────────────────────────────────

/// What a Kafka tool writes when no broker answers.
const KAFKA_DOWN: &str =
    "org.apache.kafka.common.errors.TimeoutException: Timed out waiting for a node assignment.";

/// A Kafka tool that finds no broker.
fn kafka_down() -> String {
    format!("echo '{KAFKA_DOWN}' >&2\nexit 1")
}

const DESCRIBE_GROUP: &str =
    "kafka-consumer-groups --bootstrap-server localhost:9092 --group orders --describe";
const DESCRIBE_UNDER_REPLICATED: &str =
    "kafka-topics --bootstrap-server localhost:9092 --describe --under-replicated-partitions";

/// `kafka-consumer-groups --describe` for a group of two partitions whose
/// lags are `first` and `second`.
fn group_with_lag(first: u32, second: u32) -> String {
    format!(
        "cat <<'EOF'

GROUP   TOPIC   PARTITION  CURRENT-OFFSET  LOG-END-OFFSET  LAG  CONSUMER-ID  HOST       CLIENT-ID
orders  orders  0          120             {}             {first}    c-1          /10.0.0.4  c-1
orders  orders  1          300             {}             {second}    c-1          /10.0.0.4  c-1
EOF",
        120 + first,
        300 + second
    )
}

#[test]
fn consumer_lag_probe_fails_with_the_message_of_the_tool_when_the_query_fails() {
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-consumer-groups", &kafka_down());

    let run = stubs.run(CONSUMER_LAG, &[("TUMULT_CONSUMER_GROUP", "orders")]);

    assert_eq!(stubs.calls(), [DESCRIBE_GROUP]);
    assert_failed_with(&run, KAFKA_DOWN);
}

#[test]
fn consumer_lag_probe_reads_zero_when_every_partition_is_caught_up() {
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-consumer-groups", &group_with_lag(0, 0));

    let (code, stdout, stderr) = stubs.run(CONSUMER_LAG, &[("TUMULT_CONSUMER_GROUP", "orders")]);

    assert_eq!(stubs.calls(), [DESCRIBE_GROUP]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn consumer_lag_probe_sums_the_lag_of_every_partition() {
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-consumer-groups", &group_with_lag(5, 7));

    let (code, stdout, stderr) = stubs.run(CONSUMER_LAG, &[("TUMULT_CONSUMER_GROUP", "orders")]);

    assert_eq!(stubs.calls(), [DESCRIBE_GROUP]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "12\n");
}

#[test]
fn under_replicated_probe_fails_with_the_message_of_the_tool_when_the_query_fails() {
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-topics", &kafka_down());

    let run = stubs.run(UNDER_REPLICATED, &[]);

    assert_eq!(stubs.calls(), [DESCRIBE_UNDER_REPLICATED]);
    assert_failed_with(&run, KAFKA_DOWN);
}

#[test]
fn under_replicated_probe_runs_the_tool_of_an_apache_kafka_install_when_only_it_is_found() {
    let stubs = Stubs::new();
    std::fs::remove_file(stubs.path("bin/kafka-topics")).expect("remove a stand-in");
    stubs.tool("bin/kafka-topics.sh", "exit 0");

    let (code, stdout, stderr) = stubs.run_alone(UNDER_REPLICATED, &[]);

    assert_eq!(
        stubs.calls(),
        [format!(
            "kafka-topics.sh{}",
            &DESCRIBE_UNDER_REPLICATED["kafka-topics".len()..]
        )]
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn under_replicated_probe_prints_one_zero_for_a_healthy_cluster() {
    let stubs = Stubs::new();
    // A healthy cluster has no partition to list.
    stubs.tool("bin/kafka-topics", "exit 0");

    let (code, stdout, stderr) = stubs.run(UNDER_REPLICATED, &[]);

    assert_eq!(stubs.calls(), [DESCRIBE_UNDER_REPLICATED]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn under_replicated_probe_counts_each_partition_that_lacks_a_replica() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/kafka-topics",
        "cat <<'EOF'
\tTopic: orders\tPartition: 1\tLeader: 1\tReplicas: 1,2,3\tIsr: 1,3
\tTopic: orders\tPartition: 2\tLeader: 3\tReplicas: 3,1,2\tIsr: 3,1
EOF",
    );

    let (code, stdout, stderr) = stubs.run(UNDER_REPLICATED, &[]);

    assert_eq!(stubs.calls(), [DESCRIBE_UNDER_REPLICATED]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "2\n");
}

#[test]
fn broker_count_probe_fails_with_the_message_of_the_tool_when_the_query_fails() {
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-broker-api-versions", &kafka_down());

    let run = stubs.run(BROKER_COUNT, &[]);

    assert_eq!(
        stubs.calls(),
        ["kafka-broker-api-versions --bootstrap-server localhost:9092"]
    );
    assert_failed_with(&run, KAFKA_DOWN);
}

#[test]
fn broker_count_probe_prints_one_zero_when_no_broker_is_listed() {
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-broker-api-versions", "exit 0");

    let (code, stdout, stderr) = stubs.run(BROKER_COUNT, &[]);

    assert_eq!(
        stubs.calls(),
        ["kafka-broker-api-versions --bootstrap-server localhost:9092"]
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn broker_count_probe_counts_every_broker_of_the_cluster() {
    let stubs = Stubs::new();
    // Each broker is one line with its id, then the API versions it serves.
    stubs.tool(
        "bin/kafka-broker-api-versions",
        "cat <<'EOF'
kafka-1:9092 (id: 1 rack: null) -> (
\tProduce(0): 0 to 11 [usable: 11],
\tFetch(1): 0 to 16 [usable: 16]
)
kafka-2:9092 (id: 2 rack: null) -> (
\tProduce(0): 0 to 11 [usable: 11],
\tFetch(1): 0 to 16 [usable: 16]
)
kafka-3:9092 (id: 3 rack: null) -> (
\tProduce(0): 0 to 11 [usable: 11],
\tFetch(1): 0 to 16 [usable: 16]
)
EOF",
    );

    let (code, stdout, stderr) =
        stubs.run(BROKER_COUNT, &[("TUMULT_KAFKA_BOOTSTRAP", "kafka-1:9092")]);

    assert_eq!(
        stubs.calls(),
        ["kafka-broker-api-versions --bootstrap-server kafka-1:9092"]
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "3\n");
}

/// The check of the steady state in the example of
/// `docs/plugins/tumult-kafka.md`.
const DOCUMENTED_REPLICA_CHECK: &str = "    - name: check-replicas
      activity_type: probe
      provider:
        type: script
        plugin: tumult-kafka
        function: under-replicated
        arguments:
          kafka_bootstrap: \"broker-1:9092\"
      tolerance:
        type: exact
        value: 0
";

/// The lag check of the example in `docs/blog/05-experiment-format.md`,
/// with its configuration filled in.
const DOCUMENTED_LAG_CHECK: &str = "    - name: consumer-lag
      activity_type: probe
      provider:
        type: script
        plugin: tumult-kafka
        function: consumer-lag
        arguments:
          kafka_bootstrap: \"broker-1:9092\"
          consumer_group: orders
      tolerance:
        type: range
        from: 0
        to: 100
";

/// An experiment whose steady state is `probe` and whose method does
/// nothing. A script step takes the bundled plugin.
fn guarded_by(probe: &str) -> String {
    format!(
        "title: A plugin probe guards the steady state
description: The method does nothing

steady_state_hypothesis:
  title: The cluster is healthy
  probes[1]:
{probe}
method[1]:
{}",
        step("no-op", "action", "true")
    )
}

/// Every call of the stand-ins is `expected`, and there was one at least.
/// `output` is the run, for the message.
fn assert_only_calls(stubs: &Stubs, expected: &str, output: &std::process::Output) {
    let calls = stubs.calls();
    assert!(
        !calls.is_empty(),
        "the stand-in never ran: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(calls.iter().all(|call| call == expected), "{calls:?}");
}

#[test]
fn the_documented_kafka_check_passes_on_a_healthy_cluster() {
    let lab = Lab::with_state("ok");
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-topics", "exit 0");

    let output = lab
        .run_command(&guarded_by(DOCUMENTED_REPLICA_CHECK))
        .env("TUMULT_TEST_SYSTEM_PATH", stubs.system_path())
        .env("PATH", stubs.system_path())
        .output()
        .expect("run tumult");

    assert_only_calls(
        &stubs,
        "kafka-topics --bootstrap-server broker-1:9092 --describe --under-replicated-partitions",
        &output,
    );
    let journal = lab.journal(&output);
    assert_eq!(
        journal.status,
        ExperimentStatus::Completed,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
    let before = journal.steady_state_before.expect("the check ran");
    let check = result(&before.probe_results, "check-replicas");
    assert_eq!(check.output.as_deref(), Some("0"));
}

#[test]
fn a_consumer_lag_check_aborts_the_run_when_the_kafka_tool_is_down() {
    let lab = Lab::with_state("ok");
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-consumer-groups", &kafka_down());

    let output = lab
        .run_command(&guarded_by(DOCUMENTED_LAG_CHECK))
        .env("TUMULT_TEST_SYSTEM_PATH", stubs.system_path())
        .env("PATH", stubs.system_path())
        .output()
        .expect("run tumult");

    assert_only_calls(
        &stubs,
        "kafka-consumer-groups --bootstrap-server broker-1:9092 --group orders --describe",
        &output,
    );
    let journal = lab.journal(&output);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(journal.status, ExperimentStatus::Aborted);
    assert!(journal.method_results.is_empty(), "the method did not run");
    let before = journal.steady_state_before.expect("the check ran");
    let lag = result(&before.probe_results, "consumer-lag");
    assert_eq!(lag.status, ActivityStatus::Failed);
    let error = lag.error.unwrap_or_default();
    assert!(error.contains(KAFKA_DOWN), "{error}");
}

// ── tumult-timewarp ───────────────────────────────────────────

/// The epoch the stand-in for `date` gives the runner.
const RUNNER_EPOCH: &str = "1700000000";
const DATE_CALL: &str = "date -u +%s";
const EXEC_CALL: &str = "docker exec app date -u +%s";

/// Stand-ins for `date`, which tells the runner `RUNNER_EPOCH`, and for
/// `docker`, which runs `answer` for the target.
fn clock_stubs(answer: &str) -> Stubs {
    let stubs = Stubs::new();
    stubs.tool("bin/date", &format!("echo {RUNNER_EPOCH}"));
    stubs.tool("bin/docker", answer);
    stubs
}

const TOKEN_RESULT: &str = "tumult-timewarp/probes/token-result.sh";

#[test]
fn token_result_reads_what_token_ttl_wrote_in_the_folder_of_the_run() {
    let stubs = Stubs::new();
    let run_dir = stubs.path("run");
    std::fs::create_dir_all(run_dir.join("timewarp")).expect("the folder of the run");
    let run_dir = run_dir.display().to_string();

    let action = stubs.run(
        "tumult-timewarp/actions/token-ttl.sh",
        &[("TUMULT_RUN_DIR", &run_dir)],
    );
    let (code, stdout, stderr) = stubs.run(TOKEN_RESULT, &[("TUMULT_RUN_DIR", &run_dir)]);

    assert_eq!(action.0, 0, "{}", action.2);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.starts_with("REJECTED_UNDER_SKEW skew=3600 ttl=2 "),
        "{stdout}"
    );
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
}

#[test]
fn token_result_fails_when_no_token_check_ran_in_the_run() {
    let stubs = Stubs::new();
    let run_dir = stubs.path("run");
    std::fs::create_dir_all(&run_dir).expect("the folder of the run");

    let run = stubs.run(
        TOKEN_RESULT,
        &[("TUMULT_RUN_DIR", &run_dir.display().to_string())],
    );

    assert_failed_with(&run, "no token-ttl result in the folder of this run");
}

#[test]
fn clock_offset_probe_fails_with_the_message_of_docker_when_exec_fails() {
    let stubs =
        clock_stubs("echo 'Error response from daemon: No such container: app' >&2\nexit 1");

    let run = stubs.run(CLOCK_OFFSET, &[("TUMULT_TARGET", "app")]);

    assert_eq!(stubs.calls(), [DATE_CALL, EXEC_CALL]);
    assert_failed_with(&run, "No such container: app");
}

#[test]
fn clock_offset_probe_fails_when_the_target_answers_no_number() {
    let stubs = clock_stubs("echo 'Thu Nov 19 12:00:00 UTC 2026'");

    let run = stubs.run(CLOCK_OFFSET, &[("TUMULT_TARGET", "app")]);

    assert_eq!(stubs.calls(), [DATE_CALL, EXEC_CALL]);
    assert_failed_with(&run, "Thu Nov 19 12:00:00 UTC 2026");
}

#[test]
fn clock_offset_probe_reads_zero_when_the_clocks_agree() {
    let stubs = clock_stubs(&format!("echo {RUNNER_EPOCH}"));

    let (code, stdout, stderr) = stubs.run(CLOCK_OFFSET, &[("TUMULT_TARGET", "app")]);

    assert_eq!(stubs.calls(), [DATE_CALL, EXEC_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn clock_offset_probe_reads_how_far_the_target_clock_is_ahead() {
    let stubs = clock_stubs("echo 1700003600");

    let (code, stdout, stderr) = stubs.run(CLOCK_OFFSET, &[("TUMULT_TARGET", "app")]);

    assert_eq!(stubs.calls(), [DATE_CALL, EXEC_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "3600\n");
}

#[test]
fn clock_offset_probe_reads_zero_without_a_target_and_asks_no_container() {
    let stubs = clock_stubs("exit 1");

    let (code, stdout, stderr) = stubs.run(CLOCK_OFFSET, &[("TUMULT_TARGET", "")]);

    assert_eq!(stubs.calls(), [DATE_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0\n");
}

// ── tumult-db-redis ───────────────────────────────────────────

const REDIS_DOWN: &str = "Could not connect to Redis at localhost:6379: Connection refused";
const INFO_CALL: &str = "redis-cli -h localhost -p 6379 INFO";

#[test]
fn redis_info_probe_fails_with_the_message_of_redis_cli_when_it_fails() {
    let stubs = Stubs::new();
    stubs.tool("bin/redis-cli", &format!("echo '{REDIS_DOWN}' >&2\nexit 1"));

    let run = stubs.run(REDIS_INFO, &[]);

    assert_eq!(stubs.calls(), [INFO_CALL]);
    assert_failed_with(&run, REDIS_DOWN);
}

#[test]
fn redis_info_probe_fails_on_an_error_reply_that_exits_zero() {
    let stubs = Stubs::new();
    stubs.tool("bin/redis-cli", "echo 'NOAUTH Authentication required.'");

    let run = stubs.run(REDIS_INFO, &[]);

    assert_eq!(stubs.calls(), [INFO_CALL]);
    assert_failed_with(&run, "NOAUTH Authentication required.");
}

const REDIS_SIMULATE_HANG: &str = "tumult-db-redis/actions/simulate-hang.sh";
const REDIS_SIMULATE_FAILOVER: &str = "tumult-db-redis/actions/simulate-failover.sh";
const REDIS_BLOCK: &str = "tumult-db-redis/actions/block-clients.sh";
const REDIS_FLUSH_ALL: &str = "tumult-db-redis/actions/flush-all.sh";
const PG_EXHAUST: &str = "tumult-db-postgres/actions/exhaust-connections.sh";
const SLEEP_CALL: &str = "redis-cli -h localhost -p 6379 DEBUG SLEEP 5";
const HANG_STARTED: &str =
    "making Redis hang for 5s with DEBUG SLEEP\nRedis hung for 5s and answers again\n";

#[test]
fn redis_simulate_hang_makes_redis_sleep_and_returns_at_once() {
    let stubs = Stubs::new();
    stubs.tool("bin/redis-cli", "echo OK");

    let (code, stdout, stderr) = stubs.run(REDIS_SIMULATE_HANG, &[]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), [SLEEP_CALL]);
    assert_eq!(stdout, HANG_STARTED);
    assert_eq!(stderr, "");
}

/// redis-cli prints an error reply and exits 0. Redis 7 refuses `DEBUG` unless
/// its configuration allows it.
#[test]
fn a_redis_fault_that_the_server_refuses_fails_with_its_words() {
    const REFUSED: &str = "ERR DEBUG command not allowed";
    for (script, tool, said) in [
        (REDIS_SIMULATE_HANG, format!("echo '{REFUSED}'"), REFUSED),
        (
            REDIS_SIMULATE_FAILOVER,
            format!("echo '{REFUSED}'"),
            REFUSED,
        ),
        (
            REDIS_SIMULATE_HANG,
            "echo 'Could not connect' >&2; exit 1".into(),
            "Could not connect",
        ),
        (REDIS_BLOCK, "echo 'NOPERM no permission'".into(), "NOPERM"),
        (
            REDIS_FLUSH_ALL,
            "echo 'NOAUTH Authentication required.'".into(),
            "NOAUTH",
        ),
        (
            REDIS_FLUSH_DB,
            "echo 'READONLY a replica'".into(),
            "READONLY",
        ),
        (REDIS_SET, "echo 'READONLY a replica'".into(), "READONLY"),
        (REDIS_DELETE, "echo 'READONLY a replica'".into(), "READONLY"),
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/redis-cli", &tool);
        let (code, stdout, stderr) = stubs.run(
            script,
            &[
                ("TUMULT_KEY", "tumult:a"),
                ("TUMULT_VALUE", "b"),
                ("TUMULT_CONFIRM", "true"),
                ("TUMULT_REDIS_DB", "2"),
            ],
        );
        assert_ne!(code, 0, "{script}: {stdout}");
        assert!(stderr.contains(said), "{script}: {stderr}");
    }
}

/// These four act on a server by its address. Their functions declare no
/// container, so a variable that names one is not read.
#[test]
fn a_redis_fault_by_address_reaches_no_container() {
    for script in [
        REDIS_SIMULATE_HANG,
        REDIS_SIMULATE_FAILOVER,
        REDIS_BLOCK,
        REDIS_FLUSH_ALL,
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/redis-cli", "echo OK");
        stubs.tool("bin/docker", "echo OK");
        let (code, _, stderr) = stubs.run(
            script,
            &[
                ("TUMULT_CONTAINER_ID", "orders-1"),
                ("TUMULT_REDIS_DB", "3"),
            ],
        );
        assert_eq!(code, 0, "{script}: {stderr}");
        let calls = stubs.calls().join("\n");
        assert!(
            calls.starts_with("redis-cli -h localhost -p 6379 "),
            "{script}: {calls}"
        );
        assert!(
            !calls.contains("docker") && !calls.contains("-n 3"),
            "{calls}"
        );
    }
}

/// The script does not wait for the end of the hang, and what it started says
/// nothing on the output of the step any more.
#[test]
fn a_redis_hang_returns_long_before_it_ends() {
    let stubs = Stubs::new();
    stubs.tool("bin/redis-cli", "sleep 20\necho OK");
    let started = std::time::Instant::now();
    let (code, _, stderr) = stubs.run(REDIS_SIMULATE_HANG, &[("TUMULT_DURATION", "20")]);
    assert_eq!(code, 0, "{stderr}");
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
}

#[test]
fn connections_that_postgres_refuses_all_fail_the_step() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo 'FATAL: role does not exist' >&2\nexit 2");
    let given = [
        ("TUMULT_PG_DATABASE", "orders"),
        ("TUMULT_CONNECTION_COUNT", "3"),
        ("TUMULT_DURATION", "1"),
    ];
    let (code, stdout, stderr) = stubs.run(PG_EXHAUST, &given);
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("role does not exist"), "{stderr}");
    // At the limit some are refused: that is the fault.
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        "mkdir \"$(dirname \"$0\")/first\" 2>/dev/null && exit 0\nexit 2",
    );
    let (code, _, stderr) = stubs.run(PG_EXHAUST, &given);
    assert_eq!(code, 0, "{stderr}");
}

/// A step that is stopped says what the server told it, and not that it took
/// no connection: the script ended them itself.
#[test]
fn a_stopped_exhaustion_says_what_postgres_said_and_no_more() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        "echo 'FATAL: too many clients' >&2\nkill -TERM $PPID\nexec sleep 5",
    );
    let given = [
        ("TUMULT_PG_DATABASE", "orders"),
        ("TUMULT_CONNECTION_COUNT", "1"),
        ("TUMULT_DURATION", "5"),
    ];
    let (code, stdout, stderr) = stubs.run(PG_EXHAUST, &given);
    assert_eq!(code, 143, "{stdout}{stderr}");
    assert!(stderr.contains("too many clients"), "{stderr}");
    assert!(!stderr.contains("took none"), "{stderr}");
    assert!(!stderr.contains("No such file"), "{stderr}");
}

#[test]
fn redis_simulate_failover_is_the_old_name_of_simulate_hang_and_warns() {
    let stubs = Stubs::new();
    stubs.tool("bin/redis-cli", "echo OK");

    let (code, stdout, stderr) = stubs.run(REDIS_SIMULATE_FAILOVER, &[]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), [SLEEP_CALL]);
    assert_eq!(stdout, HANG_STARTED);
    assert_eq!(
        stderr,
        "warning: simulate-failover is deprecated, use simulate-hang: it makes Redis hang, it fails nothing over\n"
    );
}

#[test]
fn redis_manifest_names_the_hang_and_keeps_the_old_name() {
    let manifest =
        std::fs::read_to_string(plugin_path("tumult-db-redis/plugin.toon")).expect("the manifest");

    assert!(
        manifest.contains("  - name: simulate-hang\n    script: actions/simulate-hang.sh\n"),
        "{manifest}"
    );
    assert!(
        manifest.contains(
            "  - name: simulate-failover\n    script: actions/simulate-failover.sh\n    description: Deprecated name of simulate-hang"
        ),
        "{manifest}"
    );
    assert_script_executable(REDIS_SIMULATE_HANG);
}

#[test]
fn redis_info_probe_reads_the_stats_of_a_healthy_server() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/redis-cli",
        r"printf '# Server\r\nuptime_in_seconds:3600\r\n\r\n# Clients\r\nconnected_clients:3\r\n'
printf '\r\n# Memory\r\nused_memory:1048576\r\nused_memory_human:1.00M\r\n'
printf '\r\n# Stats\r\ninstantaneous_ops_per_sec:12\r\nkeyspace_hits:40\r\nkeyspace_misses:2\r\n'",
    );

    let (code, stdout, stderr) = stubs.run(REDIS_INFO, &[]);

    assert_eq!(stubs.calls(), [INFO_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout,
        r#"{"connected_clients": 3, "used_memory_bytes": 1048576, "used_memory_human": "1.00M", "ops_per_sec": 12, "keyspace_hits": 40, "keyspace_misses": 2, "uptime_seconds": 3600}"#
    );
}

// ── tumult-db-mysql ───────────────────────────────────────────

const PROCESSLIST_CALL: &str = "mysql -h localhost -P 3306 -u root -N -e SELECT id FROM information_schema.processlist WHERE db = 'app' AND id <> CONNECTION_ID();";

fn kill_call(id: u32) -> String {
    format!("mysql -h localhost -P 3306 -u root -e KILL {id};")
}

#[test]
fn mysql_kill_connections_counts_only_the_connections_it_killed() {
    let stubs = Stubs::new();
    // Connection 12 ends on its own between the list and its KILL.
    stubs.tool(
        "bin/mysql",
        r#"case "$*" in
    *SELECT*) printf '11\n12\n13\n' ;;
    *"KILL 12;"*) echo 'ERROR 1094 (HY000) at line 1: Unknown thread id: 12' >&2; exit 1 ;;
esac"#,
    );

    let (code, stdout, stderr) =
        stubs.run(MYSQL_KILL_CONNECTIONS, &[("TUMULT_MYSQL_DATABASE", "app")]);

    assert_eq!(
        stubs.calls(),
        [
            PROCESSLIST_CALL.to_string(),
            kill_call(11),
            kill_call(12),
            kill_call(13)
        ]
    );
    assert_eq!(
        code, 0,
        "a connection that went away is no failure: {stderr}"
    );
    assert_eq!(
        stdout,
        "killing connections to app\nkilled 2 connections to app\n"
    );
    assert!(stderr.contains("Unknown thread id: 12"), "{stderr}");
}

#[test]
fn mysql_kill_connections_fails_with_the_message_of_mysql_when_the_list_fails() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/mysql",
        r#"echo "ERROR 2003 (HY000): Can't connect to MySQL server on 'localhost:3306' (111)" >&2
exit 1"#,
    );

    let (code, stdout, stderr) =
        stubs.run(MYSQL_KILL_CONNECTIONS, &[("TUMULT_MYSQL_DATABASE", "app")]);

    assert_eq!(stubs.calls(), [PROCESSLIST_CALL]);
    assert_ne!(code, 0, "{stdout}");
    assert!(!stdout.contains("killed"), "{stdout}");
    assert!(stderr.contains("ERROR 2003 (HY000)"), "{stderr}");
}

const MYSQL_CONNECTION_COUNT: &str = "tumult-db-mysql/probes/connection-count.sh";

#[test]
fn mysql_kill_connections_in_a_container_ends_only_the_idle_ones_and_shows_no_password() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/docker",
        r#"[ "$MYSQL_PWD" = lab-password ] || { echo "no password" >&2; exit 1; }
case "$*" in *SELECT*) printf '11\n12\n' ;; esac"#,
    );

    let (code, stdout, stderr) = stubs.run(
        MYSQL_KILL_CONNECTIONS,
        &[
            ("TUMULT_CONTAINER_ID", "db"),
            ("TUMULT_MYSQL_DATABASE", "app"),
            ("TUMULT_MYSQL_PASSWORD", "lab-password"),
            ("TUMULT_ONLY_IDLE", "true"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout,
        "killing connections to app\nkilled 2 connections to app\n"
    );
    let client = "docker exec -e MYSQL_PWD db mysql -u root";
    assert_eq!(
        stubs.calls(),
        [
            format!(
                "{client} -N -e SELECT id FROM information_schema.processlist WHERE db = 'app' \
                 AND id <> CONNECTION_ID() AND command = 'Sleep';"
            ),
            format!("{client} -e KILL 11;"),
            format!("{client} -e KILL 12;"),
        ]
    );
}

#[test]
fn mysql_connection_count_asks_the_host_or_the_container_and_never_both() {
    let query = "-N -e SELECT count(*) FROM information_schema.processlist;";
    for (env, call) in [
        (
            &[("TUMULT_MYSQL_HOST", "db.test")][..],
            format!("mysql -h db.test -P 3306 -u root {query}"),
        ),
        (
            &[("TUMULT_CONTAINER_ID", "db"), ("TUMULT_RUNTIME", "podman")][..],
            format!("podman exec -e MYSQL_PWD db mysql -u root {query}"),
        ),
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/mysql", "echo 3");
        stubs.tool("bin/podman", "echo 3");

        let (code, stdout, stderr) = stubs.run(MYSQL_CONNECTION_COUNT, env);

        assert_eq!((code, stdout.as_str()), (0, "3\n"), "{stderr}");
        assert_eq!(stubs.calls(), [call]);
    }

    for (name, value) in [
        ("TUMULT_MYSQL_HOST", "db.test"),
        ("TUMULT_MYSQL_PORT", "3307"),
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/docker", "echo 3");

        let (code, _, stderr) = stubs.run(
            MYSQL_CONNECTION_COUNT,
            &[("TUMULT_CONTAINER_ID", "db"), (name, value)],
        );

        assert_ne!(code, 0);
        assert!(stderr.contains("takes no mysql_host"), "{stderr}");
        assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    }
}

// ── tumult-db-postgres ────────────────────────────────────────

const TERMINATE_CALL: &str = "psql -h localhost -p 5432 -U postgres -d postgres -t -c SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $$app$$ AND pid <> pg_backend_pid();";

#[test]
fn postgres_kill_connections_prints_one_zero_when_no_connection_is_open() {
    let stubs = Stubs::new();
    stubs.tool("bin/psql", "echo ''");

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_KILL_CONNECTIONS, &[("TUMULT_PG_DATABASE", "app")]);

    assert_eq!(stubs.calls(), [TERMINATE_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "terminated 0 connections to app\n");
}

#[test]
fn postgres_kill_connections_counts_only_the_rows_that_say_t() {
    let stubs = Stubs::new();
    // Backend 4242 ended on its own: the server warns and answers f.
    stubs.tool(
        "bin/psql",
        r"printf ' t\n t\n f\n\n'
echo 'WARNING:  PID 4242 is not a PostgreSQL backend process' >&2",
    );

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_KILL_CONNECTIONS, &[("TUMULT_PG_DATABASE", "app")]);

    assert_eq!(stubs.calls(), [TERMINATE_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "terminated 2 connections to app\n");
}

#[test]
fn postgres_kill_connections_fails_with_the_message_of_psql() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/psql",
        r#"echo 'psql: error: connection to server at "localhost" (::1), port 5432 failed: Connection refused' >&2
exit 2"#,
    );

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_KILL_CONNECTIONS, &[("TUMULT_PG_DATABASE", "app")]);

    assert_eq!(stubs.calls(), [TERMINATE_CALL]);
    assert_ne!(code, 0, "{stdout}");
    assert!(!stdout.contains("terminated"), "{stdout}");
    assert!(
        stderr.contains("port 5432 failed: Connection refused"),
        "{stderr}"
    );
}

#[test]
fn postgres_kill_connections_ends_the_idle_connections_of_every_database_when_asked_for_all() {
    let stubs = Stubs::new();
    stubs.tool("bin/psql", "printf ' t\\n t\\n'");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_KILL_CONNECTIONS,
        &[("TUMULT_ALL", "true"), ("TUMULT_ONLY_IDLE", "true")],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "terminated 2 connections to every database\n");
    assert_eq!(
        stubs.calls(),
        [
            "psql -h localhost -p 5432 -U postgres -d postgres -t -c SELECT \
          pg_terminate_backend(pid) FROM pg_stat_activity WHERE \
          pid <> pg_backend_pid() AND state = 'idle';"
        ]
    );
}

#[test]
fn postgres_kill_connections_takes_one_database_or_all_but_not_both_and_not_neither() {
    for (env, message) in [
        (
            vec![("TUMULT_ALL", "true"), ("TUMULT_PG_DATABASE", "app")],
            "TUMULT_ALL and TUMULT_PG_DATABASE do not go together",
        ),
        (vec![], "TUMULT_PG_DATABASE is required"),
        (vec![("TUMULT_ALL", "yes")], "TUMULT_ALL must be one of"),
        (
            vec![("TUMULT_ALL", "true")],
            "TUMULT_ALL ends idle connections only: set TUMULT_ONLY_IDLE=true",
        ),
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/psql", "echo ''");

        let (code, _, stderr) = stubs.run(POSTGRES_KILL_CONNECTIONS, &env);

        assert_ne!(code, 0, "{env:?}");
        assert!(stderr.contains(message), "{env:?}: {stderr}");
        assert!(stubs.calls().is_empty(), "{env:?}");
    }
}

// ── tumult-db-postgres: disaster recovery ─────────────────────

/// The connection flags the DR scripts give every client tool. `-w`: a
/// tool never waits for a password on a prompt.
const PG_CONNECTION: &str = "-h localhost -p 5432 -U postgres -w";
/// How the scripts ask `date` for the time, and the time the stand-in tells.
const NOW_CALL: &str = "date +%s.%N";
const NOW: &str = "1700000000.250";

/// Stand-ins with a `date` that tells the time `NOW`, to the nanosecond.
fn pg_stubs() -> Stubs {
    let stubs = Stubs::new();
    stubs.tool("bin/date", "echo 1700000000.250000000");
    stubs
}

/// A call of `psql` that reads rows from `database`.
fn query_call(database: &str, sql: &str) -> String {
    format!("psql {PG_CONNECTION} -d {database} -t -A -c {sql}")
}

/// A call of `psql` that runs a command in `database`.
fn command_call(database: &str, sql: &str) -> String {
    format!("psql {PG_CONNECTION} -d {database} -c {sql}")
}

/// A path as the text of an environment variable.
fn text(path: &std::path::Path) -> &str {
    path.to_str().expect("a temp path is text")
}

/// A stand-in for `pg_dump` that writes a small archive to the file of `-f`.
const PG_DUMP_WRITES: &str = r#"while [ "$#" -gt 1 ]; do
    [ "$1" = -f ] && printf 'PGDMP' > "$2"
    shift
done"#;

/// The call of `pg_dump` that backs up `app` to a file beside `backup`.
fn dump_call(backup: &std::path::Path) -> String {
    format!(
        "pg_dump {PG_CONNECTION} -d app -Fc -f {}.partial",
        backup.display()
    )
}

#[test]
fn postgres_backup_writes_the_dump_to_the_path_and_prints_its_size_and_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/pg_dump", PG_DUMP_WRITES);
    let backup = stubs.path("app.dump");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_BACKUP,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), [dump_call(&backup), NOW_CALL.to_string()]);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "PGDMP");
    assert!(!stubs.path("app.dump.partial").exists());
    assert_eq!(
        stdout,
        format!(
            "{{\"database\":\"app\",\"path\":\"{}\",\"size_bytes\":5,\"finished_at\":{NOW}}}\n",
            backup.display()
        )
    );
}

#[test]
fn postgres_backup_that_fails_keeps_the_older_backup_and_prints_no_time() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/pg_dump",
        &format!(
            "{PG_DUMP_WRITES}\necho 'pg_dump: error: connection to server at \"localhost\" (::1), port 5432 failed: Connection refused' >&2\nexit 1"
        ),
    );
    let backup = stubs.path("app.dump");
    std::fs::write(&backup, "OLDER").unwrap();

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_BACKUP,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
        ],
    );

    assert_eq!(stubs.calls(), [dump_call(&backup)]);
    assert_eq!(code, 1, "the status of pg_dump: {stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("port 5432 failed"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "OLDER");
    assert!(!stubs.path("app.dump.partial").exists());
}

#[test]
fn postgres_backup_refuses_a_path_with_a_quote_and_runs_no_tool() {
    let stubs = pg_stubs();

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_BACKUP,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", "/backups/app\".dump"),
        ],
    );

    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("TUMULT_BACKUP_PATH"), "{stderr}");
}

/// The calls of a restore of `backup` into `app`, before the time.
fn restore_calls(backup: &std::path::Path) -> Vec<String> {
    vec![
        format!("pg_restore -l {}", backup.display()),
        command_call("postgres", "DROP DATABASE IF EXISTS \"app\" WITH (FORCE);"),
        command_call("postgres", "CREATE DATABASE \"app\" TEMPLATE template0;"),
        format!(
            "pg_restore {PG_CONNECTION} -d app --single-transaction {}",
            backup.display()
        ),
    ]
}

#[test]
fn postgres_restore_makes_the_database_again_from_the_backup_and_prints_its_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "exit 0");
    stubs.tool("bin/pg_restore", "exit 0");
    let backup = stubs.path("app.dump");
    std::fs::write(&backup, "PGDMP").unwrap();

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_RESTORE,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    let mut expected = restore_calls(&backup);
    expected.push(NOW_CALL.to_string());
    assert_eq!(stubs.calls(), expected);
    assert_eq!(
        stdout,
        format!(
            "{{\"database\":\"app\",\"path\":\"{}\",\"finished_at\":{NOW}}}\n",
            backup.display()
        )
    );
}

#[test]
fn postgres_restore_drops_nothing_when_there_is_no_backup() {
    let stubs = pg_stubs();
    let backup = stubs.path("app.dump");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_RESTORE,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
        ],
    );

    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("no backup at"), "{stderr}");
}

#[test]
fn postgres_restore_drops_nothing_when_the_file_is_no_archive() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/pg_restore",
        "echo 'pg_restore: error: input file appears to be a text format dump. Please use psql.' >&2\nexit 1",
    );
    let backup = stubs.path("app.sql");
    std::fs::write(&backup, "CREATE TABLE orders ();").unwrap();

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_RESTORE,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
        ],
    );

    assert_eq!(
        stubs.calls(),
        [format!("pg_restore -l {}", backup.display())]
    );
    assert_ne!(code, 0, "{stdout}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("text format dump"), "{stderr}");
}

#[test]
fn postgres_restore_that_fails_prints_no_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "exit 0");
    stubs.tool(
        "bin/pg_restore",
        r#"[ "$1" = -l ] && exit 0
echo 'pg_restore: error: could not execute query: ERROR:  role "shop" does not exist' >&2
exit 1"#,
    );
    let backup = stubs.path("app.dump");
    std::fs::write(&backup, "PGDMP").unwrap();

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_RESTORE,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
        ],
    );

    assert_eq!(stubs.calls(), restore_calls(&backup));
    assert_eq!(code, 1, "the status of pg_restore: {stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("role \"shop\" does not exist"), "{stderr}");
}

/// The call of `psql` that drops `sql` names, with the flags of the line
/// the DR lab ran before: `ON_ERROR_STOP`, so a failed drop fails.
fn drop_call(sql: &str) -> String {
    format!("psql {PG_CONNECTION} -d postgres -v ON_ERROR_STOP=1 -c {sql}")
}

#[test]
fn postgres_drop_database_drops_the_named_database_with_force_and_prints_it() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo 'DROP DATABASE'");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_DROP_DATABASE,
        &[
            ("TUMULT_PG_DATABASE", "orders"),
            ("TUMULT_CONFIRM", "true"),
            ("TUMULT_FORCE", "true"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [
            drop_call("DROP DATABASE orders WITH (FORCE)"),
            NOW_CALL.to_string()
        ]
    );
    assert_eq!(
        stdout,
        format!("{{\"database\":\"orders\",\"dropped_at\":{NOW},\"force\":true}}\n")
    );
}

#[test]
fn postgres_drop_database_without_force_waits_for_no_session_to_end() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo 'DROP DATABASE'");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_DROP_DATABASE,
        &[("TUMULT_PG_DATABASE", "shop_2"), ("TUMULT_CONFIRM", "true")],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [drop_call("DROP DATABASE shop_2"), NOW_CALL.to_string()]
    );
    assert!(stdout.ends_with(",\"force\":false}\n"), "{stdout}");
}

#[test]
fn postgres_drop_database_drops_nothing_without_confirm_true() {
    for confirm in [None, Some(""), Some("false"), Some("yes"), Some("TRUE")] {
        let stubs = pg_stubs();
        let mut env = vec![("TUMULT_PG_DATABASE", "orders")];
        if let Some(confirm) = confirm {
            env.push(("TUMULT_CONFIRM", confirm));
        }

        let (code, stdout, stderr) = stubs.run(POSTGRES_DROP_DATABASE, &env);

        assert!(stubs.calls().is_empty(), "{confirm:?}: {:?}", stubs.calls());
        assert_ne!(code, 0, "{confirm:?}: {stdout}");
        assert_eq!(stdout, "");
        assert!(stderr.contains("TUMULT_CONFIRM"), "{confirm:?}: {stderr}");
    }
}

#[test]
fn postgres_drop_database_refuses_a_system_database_or_a_hostile_name() {
    let long = "a".repeat(64);
    for name in [
        "postgres",
        "template0",
        "template1",
        "",
        "Orders",
        "orders; DROP DATABASE shop",
        "orders WITH (FORCE)",
        "-c",
        "a b",
        "orders\nshop",
        "$(id)",
        "\"orders\"",
        "shop.orders",
        "9orders",
        long.as_str(),
    ] {
        let stubs = pg_stubs();

        let (code, stdout, stderr) = stubs.run(
            POSTGRES_DROP_DATABASE,
            &[
                ("TUMULT_PG_DATABASE", name),
                ("TUMULT_CONFIRM", "true"),
                ("TUMULT_FORCE", "true"),
            ],
        );

        assert!(stubs.calls().is_empty(), "{name:?}: {:?}", stubs.calls());
        assert_ne!(code, 0, "{name:?}: {stdout}");
        assert_eq!(stdout, "", "{name:?}");
        assert!(stderr.contains("TUMULT_PG_DATABASE"), "{name:?}: {stderr}");
    }
}

/// In a locale such as the one of macOS, `a-z` holds capitals too, and the
/// name `Orders` would drop `orders`. The script reads the name in C.
#[test]
fn postgres_drop_database_reads_the_name_in_the_c_locale() {
    let stubs = pg_stubs();
    let seen = stubs.path("locale");
    stubs.tool(
        "bin/psql",
        &format!("printf '%s' \"$LC_ALL\" > '{}'", seen.display()),
    );

    let (code, _, stderr) = stubs.run(
        POSTGRES_DROP_DATABASE,
        &[
            ("LC_ALL", "en_US.UTF-8"),
            ("TUMULT_PG_DATABASE", "orders"),
            ("TUMULT_CONFIRM", "true"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.text("locale"), "C");
}

#[test]
fn postgres_drop_database_refuses_a_force_that_is_not_true_or_false() {
    let stubs = pg_stubs();

    let (code, _, stderr) = stubs.run(
        POSTGRES_DROP_DATABASE,
        &[
            ("TUMULT_PG_DATABASE", "orders"),
            ("TUMULT_CONFIRM", "true"),
            ("TUMULT_FORCE", "yes"),
        ],
    );

    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_ne!(code, 0);
    assert!(stderr.contains("TUMULT_FORCE"), "{stderr}");
}

#[test]
fn postgres_drop_database_fails_with_the_status_and_message_of_psql() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        "echo 'ERROR:  database \"orders\" does not exist' >&2\nexit 1",
    );

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_DROP_DATABASE,
        &[("TUMULT_PG_DATABASE", "orders"), ("TUMULT_CONFIRM", "true")],
    );

    assert_eq!(stubs.calls(), [drop_call("DROP DATABASE orders")]);
    assert_eq!(code, 1, "the status of psql: {stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("does not exist"), "{stderr}");
}

const IN_RECOVERY: &str = "SELECT pg_is_in_recovery();";

#[test]
fn postgres_stop_primary_stops_the_container_of_a_primary_and_prints_the_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo f");
    stubs.tool("bin/docker", "echo pg-1");

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_STOP_PRIMARY, &[("TUMULT_CONTAINER_ID", "pg-1")]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [
            query_call("postgres", IN_RECOVERY),
            "docker stop --time 10 pg-1".to_string(),
            NOW_CALL.to_string()
        ]
    );
    assert_eq!(
        stdout,
        format!("{{\"container\":\"pg-1\",\"mode\":\"fast\",\"stopped_at\":{NOW}}}\n")
    );
}

#[test]
fn postgres_stop_primary_kills_the_container_in_kill_mode() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo f");
    stubs.tool("bin/docker", "echo pg-1");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_STOP_PRIMARY,
        &[
            ("TUMULT_CONTAINER_ID", "pg-1"),
            ("TUMULT_STOP_MODE", "kill"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [
            query_call("postgres", IN_RECOVERY),
            "docker kill --signal KILL pg-1".to_string(),
            NOW_CALL.to_string()
        ]
    );
    assert_eq!(
        stdout,
        format!("{{\"container\":\"pg-1\",\"mode\":\"kill\",\"stopped_at\":{NOW}}}\n")
    );
}

#[test]
fn postgres_stop_primary_refuses_to_stop_a_standby() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo t");

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_STOP_PRIMARY, &[("TUMULT_CONTAINER_ID", "pg-1")]);

    assert_eq!(stubs.calls(), [query_call("postgres", IN_RECOVERY)]);
    assert_ne!(code, 0, "{stdout}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("is a standby"), "{stderr}");
}

#[test]
fn postgres_stop_primary_stops_nothing_when_the_primary_does_not_answer() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        r#"echo 'psql: error: connection to server at "localhost" (::1), port 5432 failed: Connection refused' >&2
exit 2"#,
    );

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_STOP_PRIMARY, &[("TUMULT_CONTAINER_ID", "pg-1")]);

    assert_eq!(stubs.calls(), [query_call("postgres", IN_RECOVERY)]);
    assert_eq!(code, 2, "the status of psql: {stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("Connection refused"), "{stderr}");
}

#[test]
fn postgres_start_primary_starts_the_container_again_and_prints_the_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/docker", "echo pg-1");

    let (code, stdout, stderr) =
        stubs.run(POSTGRES_START_PRIMARY, &[("TUMULT_CONTAINER_ID", "pg-1")]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        ["docker start pg-1".to_string(), NOW_CALL.to_string()]
    );
    assert_eq!(
        stdout,
        format!("{{\"container\":\"pg-1\",\"started_at\":{NOW}}}\n")
    );
}

#[test]
fn postgres_dr_scripts_print_whole_seconds_where_date_prints_no_nanoseconds() {
    // busybox date prints nothing for %N, BSD date prints the letter.
    for nanoseconds in ["1700000000.", "1700000000.N"] {
        let stubs = Stubs::new();
        stubs.tool(
            "bin/date",
            &format!(r#"[ "$1" = +%s ] && echo 1700000000 || echo {nanoseconds}"#),
        );
        stubs.tool("bin/docker", "echo pg-1");

        let (code, stdout, stderr) =
            stubs.run(POSTGRES_START_PRIMARY, &[("TUMULT_CONTAINER_ID", "pg-1")]);

        assert_eq!(code, 0, "{stderr}");
        assert_eq!(
            stdout, "{\"container\":\"pg-1\",\"started_at\":1700000000}\n",
            "date said {nanoseconds}"
        );
    }
}

const PROMOTE: &str = "SELECT pg_promote(true, 60);";
const FIRST_WRITE: &str = "SELECT txid_current(), extract(epoch FROM clock_timestamp());";

#[test]
fn postgres_promote_replica_prints_the_time_the_standby_took_its_first_write() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        r#"case "$*" in
    *pg_promote*) echo t ;;
    *txid_current*) echo '748|1763869012.5' ;;
esac"#,
    );

    let (code, stdout, stderr) = stubs.run(POSTGRES_PROMOTE_REPLICA, &[]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [
            query_call("postgres", PROMOTE),
            query_call("postgres", FIRST_WRITE)
        ]
    );
    assert_eq!(stdout, "{\"writable_at\":1763869012.5}\n");
}

#[test]
fn postgres_promote_replica_fails_when_the_promotion_does_not_end_in_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", "echo f");

    let (code, stdout, stderr) = stubs.run(POSTGRES_PROMOTE_REPLICA, &[]);

    assert_eq!(stubs.calls(), [query_call("postgres", PROMOTE)]);
    assert_ne!(code, 0, "{stdout}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("within 60s"), "{stderr}");
}

#[test]
fn postgres_promote_replica_fails_with_the_message_of_psql_on_a_server_that_is_no_standby() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        "echo 'ERROR:  recovery is not in progress' >&2\nexit 1",
    );

    let (code, stdout, stderr) = stubs.run(POSTGRES_PROMOTE_REPLICA, &[]);

    assert_eq!(stubs.calls(), [query_call("postgres", PROMOTE)]);
    assert_eq!(code, 1, "the status of psql: {stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("recovery is not in progress"), "{stderr}");
}

/// The writer makes its table once. The server says nothing when the table
/// is there already: a notice on stderr would read as an error of the step.
const CREATE_MARKERS: &str = "SET client_min_messages = warning; CREATE TABLE IF NOT EXISTS tumult_markers (written_at double precision NOT NULL);";
const INSERT_MARKER: &str = "WITH marker AS (INSERT INTO tumult_markers (written_at) VALUES (extract(epoch FROM clock_timestamp())) RETURNING written_at) SELECT written_at FROM marker;";

/// A stand-in for `psql` that makes the table and answers the n-th marker
/// with the time `100.n`. The marker at `fail_at` fails, as a server that
/// goes away does. At 0 no marker fails.
fn marker_psql(stubs: &Stubs, fail_at: u32) -> String {
    format!(
        r#"case "$*" in
    *CREATE*) echo 'CREATE TABLE' ;;
    *INSERT*)
        n=$(cat '{count}' 2>/dev/null || echo 0)
        n=$((n + 1))
        echo "$n" > '{count}'
        if [ "$n" -eq {fail_at} ]; then
            echo 'FATAL:  terminating connection due to administrator command' >&2
            exit 2
        fi
        echo "100.$n" ;;
esac"#,
        count = stubs.path("inserts").display()
    )
}

#[test]
fn postgres_write_markers_adds_each_marker_the_store_confirmed_to_the_ledger() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &marker_psql(&stubs, 0));
    stubs.tool("bin/sleep", "exit 0");
    let ledger = stubs.path("ledger");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_WRITE_MARKERS,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_LEDGER_PATH", text(&ledger)),
            ("TUMULT_MARKER_COUNT", "3"),
            ("TUMULT_INTERVAL_MS", "500"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    let insert = query_call("app", INSERT_MARKER);
    assert_eq!(
        stubs.calls(),
        [
            command_call("app", CREATE_MARKERS),
            NOW_CALL.to_string(),
            insert.clone(),
            NOW_CALL.to_string(),
            "sleep 0.500".to_string(),
            insert.clone(),
            NOW_CALL.to_string(),
            "sleep 0.500".to_string(),
            insert,
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&ledger).unwrap(),
        "100.1\n100.2\n100.3\n"
    );
    assert_eq!(
        stdout,
        "{\"database\":\"app\",\"markers\":3,\"first_at\":100.1,\"last_at\":100.3}\n"
    );
}

#[test]
fn postgres_write_markers_stops_when_its_time_is_up() {
    let stubs = Stubs::new();
    // The clock reads 100.0 at the start, then 100.6, then 101.2.
    stubs.tool(
        "bin/date",
        &format!(
            r#"n=$(cat '{reads}' 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > '{reads}'
case "$n" in
    1) echo 100.000000000 ;;
    2) echo 100.600000000 ;;
    *) echo 101.200000000 ;;
esac"#,
            reads = stubs.path("clock-reads").display()
        ),
    );
    stubs.tool("bin/psql", &marker_psql(&stubs, 0));
    stubs.tool("bin/sleep", "exit 0");
    let ledger = stubs.path("ledger");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_WRITE_MARKERS,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_LEDGER_PATH", text(&ledger)),
            ("TUMULT_DURATION", "1"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs
            .calls()
            .iter()
            .filter(|c| c.starts_with("sleep"))
            .count(),
        1,
        "{:?}",
        stubs.calls()
    );
    assert_eq!(std::fs::read_to_string(&ledger).unwrap(), "100.1\n100.2\n");
    assert_eq!(
        stdout,
        "{\"database\":\"app\",\"markers\":2,\"first_at\":100.1,\"last_at\":100.2}\n"
    );
}

#[test]
fn postgres_write_markers_that_fails_keeps_the_ledger_of_the_confirmed_markers() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &marker_psql(&stubs, 3));
    stubs.tool("bin/sleep", "exit 0");
    let ledger = stubs.path("ledger");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_WRITE_MARKERS,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_LEDGER_PATH", text(&ledger)),
            ("TUMULT_MARKER_COUNT", "5"),
        ],
    );

    assert_eq!(code, 2, "the status of psql: {stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("terminating connection"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap(), "100.1\n100.2\n");
}

#[test]
fn postgres_write_markers_writes_nothing_when_it_cannot_write_the_ledger() {
    let stubs = pg_stubs();
    let ledger = stubs.path("missing/ledger");

    let (code, stdout, stderr) = stubs.run(
        POSTGRES_WRITE_MARKERS,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_LEDGER_PATH", text(&ledger)),
        ],
    );

    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("cannot write the ledger"), "{stderr}");
}

const MARKERS_TABLE: &str = "SELECT to_regclass('tumult_markers') IS NOT NULL;";
const NEWEST_MARKER: &str = "SELECT max(written_at) FROM tumult_markers;";

/// A stand-in for `psql` that says whether the table is there and answers
/// `newest` as the newest marker.
fn markers_psql(table: &str, newest: &str) -> String {
    format!(
        r#"case "$*" in
    *to_regclass*) echo {table} ;;
    *max*) echo '{newest}' ;;
esac"#
    )
}

/// Run the reader with a ledger that holds `ledger`, or no ledger.
fn markers_lost(stubs: &Stubs, ledger: Option<&str>) -> (i32, String, String) {
    let path = stubs.path("ledger");
    if let Some(times) = ledger {
        std::fs::write(&path, times).unwrap();
    }
    stubs.run(
        POSTGRES_MARKERS_LOST,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_LEDGER_PATH", text(&path)),
        ],
    )
}

#[test]
fn postgres_markers_lost_prints_zero_when_the_newest_marker_survived() {
    // A marker newer than the ledger was committed, but its writer stopped
    // before it could add it to the ledger.
    for newest in ["105.5", "106"] {
        let stubs = pg_stubs();
        stubs.tool("bin/psql", &markers_psql("t", newest));

        let (code, stdout, stderr) = markers_lost(&stubs, Some("100\n105.5\n"));

        assert_eq!(code, 0, "{stderr}");
        assert_eq!(
            stubs.calls(),
            [
                query_call("app", MARKERS_TABLE),
                query_call("app", NEWEST_MARKER)
            ]
        );
        assert_eq!(stdout, "0\n", "newest marker {newest}");
    }
}

#[test]
fn postgres_markers_lost_prints_the_newest_ledger_time_minus_the_newest_marker() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &markers_psql("t", "103.25"));

    let (code, stdout, stderr) = markers_lost(&stubs, Some("100\n103.25\n104\n105.5\n"));

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "2.25\n");
}

#[test]
fn postgres_markers_lost_prints_the_whole_ledger_when_no_marker_is_left() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &markers_psql("t", ""));

    let (code, stdout, stderr) = markers_lost(&stubs, Some("100\n103.25\n105.5\n"));

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "5.5\n");
}

#[test]
fn postgres_markers_lost_prints_the_whole_ledger_when_the_table_is_gone() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &markers_psql("f", "unused"));

    let (code, stdout, stderr) = markers_lost(&stubs, Some("100\n103.25\n105.5\n"));

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), [query_call("app", MARKERS_TABLE)]);
    assert_eq!(stdout, "5.5\n");
}

#[test]
fn postgres_markers_lost_prints_zero_before_a_marker_was_written_and_still_reads_the_store() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &markers_psql("f", "unused"));

    let (code, stdout, stderr) = markers_lost(&stubs, None);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), [query_call("app", MARKERS_TABLE)]);
    assert_eq!(stdout, "0\n");
}

#[test]
fn postgres_markers_lost_fails_with_the_message_of_psql_when_the_store_does_not_answer() {
    let stubs = pg_stubs();
    stubs.tool(
        "bin/psql",
        r#"echo 'psql: error: connection to server at "localhost" (::1), port 5432 failed: Connection refused' >&2
exit 2"#,
    );

    let run = markers_lost(&stubs, Some("100\n105.5\n"));

    assert_eq!(stubs.calls(), [query_call("app", MARKERS_TABLE)]);
    assert_eq!(run.0, 2, "the status of psql: {}", run.2);
    assert_failed_with(&run, "port 5432 failed: Connection refused");
}

#[test]
fn postgres_markers_lost_fails_on_a_ledger_line_that_is_no_time() {
    let stubs = pg_stubs();
    stubs.tool("bin/psql", &markers_psql("t", "100"));

    let run = markers_lost(&stubs, Some("100\nINSERT 0 1\n"));

    assert_ne!(run.0, 0, "{}", run.1);
    assert_failed_with(&run, "INSERT 0 1");
}

#[test]
fn postgres_dr_scripts_give_the_password_in_a_file_that_goes_when_they_end() {
    let stubs = pg_stubs();
    let seen = stubs.path("pgpass-seen");
    let file = stubs.path("pgpass-path");
    let env = stubs.path("password-env");
    stubs.tool(
        "bin/pg_dump",
        &format!(
            r#"cp "$PGPASSFILE" '{seen}'
printf '%s' "$PGPASSFILE" > '{file}'
printf '%s' "${{TUMULT_PG_PASSWORD-unset}}" > '{env}'
{PG_DUMP_WRITES}"#,
            seen = seen.display(),
            file = file.display(),
            env = env.display()
        ),
    );
    let backup = stubs.path("app.dump");

    let (code, _, stderr) = stubs.run(
        POSTGRES_BACKUP,
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
            ("TUMULT_PG_PASSWORD", r"pa:ss\word"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "*:*:*:*:pa\\:ss\\\\word\n",
        "a ':' and a '\\' are escaped as the .pgpass format asks"
    );
    assert_eq!(std::fs::read_to_string(&env).unwrap(), "unset");
    assert!(
        stubs.calls().iter().all(|call| !call.contains("word")),
        "{:?}",
        stubs.calls()
    );
    let used = std::fs::read_to_string(&file).unwrap();
    assert!(
        !std::path::Path::new(&used).exists(),
        "{used} is still there"
    );
}

#[test]
fn every_function_of_the_postgres_manifest_names_an_executable_script() {
    let manifest = std::fs::read_to_string(plugin_path("tumult-db-postgres/plugin.toon")).unwrap();
    let scripts: Vec<&str> = manifest
        .lines()
        .filter_map(|line| line.trim().strip_prefix("script: "))
        .collect();
    for name in [
        "actions/backup.sh",
        "actions/restore.sh",
        "actions/stop-primary.sh",
        "actions/start-primary.sh",
        "actions/promote-replica.sh",
        "actions/write-markers.sh",
        "probes/markers-lost.sh",
    ] {
        assert!(scripts.contains(&name), "{name} is not in the manifest");
    }
    for script in scripts {
        assert_script_executable(&format!("tumult-db-postgres/{script}"));
    }
}

/// The reader of the RPO as a steady-state probe, as the docs show it, with
/// its ledger in the lab.
const MARKERS_LOST_CHECK: &str = "    - name: data-lost
      activity_type: probe
      provider:
        type: script
        plugin: tumult-db-postgres
        function: markers-lost
        arguments:
          pg_database: app
          ledger_path: ledger
      tolerance:
        type: range
        from: 0
        to: 3600
";

/// As the admin of `lab`, name `stand_ins` first on the `PATH` of a step,
/// then the folders of the system.
fn steps_find_programs_in(lab: &Lab, stand_ins: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = lab.path(".tumult/tools.toon");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut step_path = vec![stand_ins.display().to_string()];
    step_path.extend(
        tumult_core::spawn::environment::STEP_PATH
            .iter()
            .map(ToString::to_string),
    );
    let file = tumult_core::tool_policy::PolicyFile {
        step_path,
        ..Default::default()
    };
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn a_markers_lost_check_through_tumult_reads_the_seconds_a_restore_lost() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("ledger"), "100\n103.25\n105.5\n").unwrap();
    let stubs = Stubs::new();
    stubs.tool("bin/psql", &markers_psql("t", "103.25"));
    // The other programs come from the system path, as outside a test.
    let path = format!(
        "{}:{}",
        stubs.path("bin").display(),
        tumult_core::spawn::environment::STEP_PATH.join(":")
    );
    // A step finds its programs on the PATH the operator names.
    steps_find_programs_in(&lab, &stubs.path("bin"));

    let output = lab
        .run_command(&guarded_by(MARKERS_LOST_CHECK))
        .env("TUMULT_TEST_SYSTEM_PATH", &path)
        .env("PATH", path)
        .env("TMPDIR", lab.path(""))
        .env("TUMULT_FILES_DIR", lab.path(""))
        .output()
        .expect("run tumult");

    assert!(
        stubs.calls().contains(&query_call("app", NEWEST_MARKER)),
        "{:?}",
        stubs.calls()
    );
    let journal = lab.journal(&output);
    assert_eq!(
        journal.status,
        ExperimentStatus::Completed,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let before = journal.steady_state_before.expect("the check ran");
    let lost = result(&before.probe_results, "data-lost");
    assert_eq!(lost.output.as_deref(), Some("2.25"));
}

// ── tumult-network ────────────────────────────────────────────

const ADD_LATENCY: &str = "tumult-network/actions/add-latency.sh";
const PING_LATENCY: &str = "tumult-network/probes/ping-latency.sh";

/// Stand-ins for `uname`, which names `os`, and for `tool`, which runs
/// `answer`.
fn stubs_on(os: &str, tool: &str, answer: &str) -> Stubs {
    let stubs = Stubs::new();
    stubs.tool("bin/uname", &format!("echo {os}"));
    stubs.tool(&format!("bin/{tool}"), answer);
    stubs
}

#[test]
fn add_latency_delays_the_whole_interface_when_no_target_ip_is_given() {
    let stubs = stubs_on("Linux", "tc", "exit 0");

    let (code, stdout, stderr) = stubs.run(ADD_LATENCY, &[]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [
            "uname -s",
            "tc qdisc add dev eth0 root netem delay 100ms 10ms"
        ]
    );
    assert_eq!(
        stdout,
        "adding 100ms (±10ms) latency on eth0\nlatency injection active\n"
    );
}

#[test]
fn add_latency_delays_only_the_traffic_to_the_target_ip() {
    let stubs = stubs_on("Linux", "tc", "exit 0");

    let (code, stdout, stderr) = stubs.run(
        ADD_LATENCY,
        &[
            ("TUMULT_TARGET_IP", "10.0.1.50"),
            ("TUMULT_INTERFACE", "ens3"),
            ("TUMULT_DELAY_MS", "250"),
            ("TUMULT_JITTER_MS", "0"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [
            "uname -s",
            "tc qdisc add dev ens3 root handle 1: prio",
            "tc qdisc add dev ens3 parent 1:3 handle 30: netem delay 250ms 0ms",
            "tc filter add dev ens3 parent 1:0 protocol ip u32 match ip dst 10.0.1.50/32 flowid 1:3",
        ]
    );
    assert_eq!(
        stdout,
        "adding 250ms (±0ms) latency to 10.0.1.50 on ens3\nlatency injection active\n"
    );
}

const PING_CALL: &str = "ping -c 3 -q db";

/// What `ping -c 3 -q` prints on Linux for a host that answers.
const LINUX_PING: &str = "cat <<'EOF'
PING db (10.0.1.50) 56(84) bytes of data.

--- db ping statistics ---
3 packets transmitted, 3 received, 0% packet loss, time 2003ms
rtt min/avg/max/mdev = 0.045/0.052/0.061/0.007 ms
EOF";

/// What `ping -c 3 -q` prints on macOS for a host that answers.
const DARWIN_PING: &str = "cat <<'EOF'
PING db (10.0.1.50): 56 data bytes

--- db ping statistics ---
3 packets transmitted, 3 packets received, 0.0% packet loss
round-trip min/avg/max/stddev = 0.045/0.052/0.061/0.007 ms
EOF";

/// The line of the summary of Linux `ping` for a host that does not answer.
const NO_REPLY: &str = "3 packets transmitted, 0 received, 100% packet loss, time 2052ms";

#[test]
fn ping_latency_probe_reads_the_average_round_trip_on_linux() {
    let stubs = stubs_on("Linux", "ping", LINUX_PING);

    let (code, stdout, stderr) = stubs.run(PING_LATENCY, &[("TUMULT_TARGET_HOST", "db")]);

    assert_eq!(stubs.calls(), ["uname -s", PING_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0.052\n");
}

#[test]
fn ping_latency_probe_waits_for_an_answer_as_long_as_it_is_told_on_each_system() {
    for (system, answer, wait) in [
        ("Linux", LINUX_PING, "-W 2"),
        ("Darwin", DARWIN_PING, "-W 2000"),
    ] {
        let stubs = stubs_on(system, "ping", answer);

        let (code, _, stderr) = stubs.run(
            PING_LATENCY,
            &[("TUMULT_TARGET_HOST", "db"), ("TUMULT_WAIT_S", "2")],
        );

        assert_eq!(code, 0, "{system}: {stderr}");
        assert_eq!(
            stubs.calls(),
            ["uname -s".to_string(), format!("ping -c 3 {wait} -q db")],
            "{system}"
        );
    }
    for wait in ["0", "61", "2s", "-1"] {
        let stubs = stubs_on("Linux", "ping", LINUX_PING);

        let (code, _, stderr) = stubs.run(
            PING_LATENCY,
            &[("TUMULT_TARGET_HOST", "db"), ("TUMULT_WAIT_S", wait)],
        );

        assert_ne!(code, 0, "{wait}");
        assert!(stderr.contains("TUMULT_WAIT_S"), "{wait}: {stderr}");
        assert!(
            !stubs.calls().iter().any(|c| c.starts_with("ping")),
            "{wait}"
        );
    }
}

#[test]
fn ping_latency_probe_fails_with_the_message_of_ping_when_the_host_does_not_answer() {
    // Linux ping writes its summary on stdout, also for a host that is down.
    let stubs = stubs_on(
        "Linux",
        "ping",
        &format!(
            "printf 'PING db (10.0.1.50) 56(84) bytes of data.\\n\\n--- db ping statistics ---\\n%s\\n' '{NO_REPLY}'\nexit 1"
        ),
    );

    let run = stubs.run(PING_LATENCY, &[("TUMULT_TARGET_HOST", "db")]);

    assert_eq!(stubs.calls(), ["uname -s", PING_CALL]);
    assert_eq!(run.0, 1, "the status of ping: {}", run.2);
    assert_failed_with(&run, NO_REPLY);
}

#[test]
fn ping_latency_probe_fails_when_ping_prints_no_round_trip_time_on_linux() {
    let stubs = stubs_on(
        "Linux",
        "ping",
        "echo 'PING db (10.0.1.50) 56(84) bytes of data.'",
    );

    let run = stubs.run(PING_LATENCY, &[("TUMULT_TARGET_HOST", "db")]);

    assert_eq!(stubs.calls(), ["uname -s", PING_CALL]);
    assert_failed_with(&run, "PING db (10.0.1.50) 56(84) bytes of data.");
}

#[test]
fn ping_latency_probe_reads_the_average_round_trip_on_macos() {
    let stubs = stubs_on("Darwin", "ping", DARWIN_PING);

    let (code, stdout, stderr) = stubs.run(PING_LATENCY, &[("TUMULT_TARGET_HOST", "db")]);

    assert_eq!(stubs.calls(), ["uname -s", PING_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "0.052\n");
}

#[test]
fn ping_latency_probe_fails_with_the_message_of_ping_when_the_name_is_unknown_on_macos() {
    let stubs = stubs_on(
        "Darwin",
        "ping",
        "echo 'ping: cannot resolve db: Unknown host' >&2\nexit 68",
    );

    let run = stubs.run(PING_LATENCY, &[("TUMULT_TARGET_HOST", "db")]);

    assert_eq!(stubs.calls(), ["uname -s", PING_CALL]);
    assert_eq!(run.0, 68, "the status of ping: {}", run.2);
    assert_failed_with(&run, "ping: cannot resolve db: Unknown host");
}

#[test]
fn ping_latency_probe_fails_when_ping_prints_no_round_trip_time_on_macos() {
    let stubs = stubs_on(
        "Darwin",
        "ping",
        "echo 'PING db (10.0.1.50): 56 data bytes'",
    );

    let run = stubs.run(PING_LATENCY, &[("TUMULT_TARGET_HOST", "db")]);

    assert_eq!(stubs.calls(), ["uname -s", PING_CALL]);
    assert_failed_with(&run, "PING db (10.0.1.50): 56 data bytes");
}

const DNS_LATENCY: &str = "tumult-network/probes/dns-latency.sh";

/// What the probe says on stderr when the lookup of `db.internal` fails.
const DNS_LOOKUP_FAILED: &str = "error: the DNS lookup of db.internal failed";

#[test]
fn dns_latency_probe_reads_the_query_time_of_dig() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/dig",
        "echo ';; Query time: 12 msec'\necho ';; SERVER: 10.0.0.53#53(10.0.0.53) (UDP)'",
    );

    let (code, stdout, stderr) = stubs.run(DNS_LATENCY, &[("TUMULT_TARGET_HOST", "db.internal")]);

    assert_eq!(stubs.calls(), ["dig +noall +stats db.internal"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "12\n");
}

#[test]
fn dns_latency_probe_fails_with_no_reading_when_dig_gets_no_reply() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/dig",
        "echo ';; connection timed out; no servers could be reached'\nexit 9",
    );

    let run = stubs.run(DNS_LATENCY, &[("TUMULT_TARGET_HOST", "db.internal")]);

    assert_eq!(stubs.calls(), ["dig +noall +stats db.internal"]);
    assert_failed_with(&run, DNS_LOOKUP_FAILED);
}

#[test]
fn dns_latency_probe_fails_with_a_message_when_nslookup_finds_no_answer() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/nslookup",
        "echo \"** server can't find $1: NXDOMAIN\"\nexit 1",
    );

    // Without `dig` on `PATH`, the probe times `nslookup`.
    let run = stubs.run_alone(DNS_LATENCY, &[("TUMULT_TARGET_HOST", "db.internal")]);

    assert_eq!(stubs.calls(), ["nslookup db.internal"]);
    assert_failed_with(&run, DNS_LOOKUP_FAILED);
}

#[test]
fn dns_latency_probe_times_a_lookup_by_nslookup_when_there_is_no_dig() {
    let stubs = Stubs::new();
    stubs.tool("bin/nslookup", "echo 'Name: db.internal'");
    // The clock reads 12 ms later the second time.
    stubs.tool(
        "bin/date",
        "if [ -e \"$TMPDIR/started\" ]; then echo 1700000000017000000; \
         else : > \"$TMPDIR/started\"; echo 1700000000005000000; fi",
    );

    let (code, stdout, stderr) =
        stubs.run_alone(DNS_LATENCY, &[("TUMULT_TARGET_HOST", "db.internal")]);

    assert_eq!(
        stubs.calls(),
        ["date +%s%N", "nslookup db.internal", "date +%s%N"]
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "12\n");
}

// ── tumult-process ────────────────────────────────────────────

const PROCESS_RESOURCES: &str = "tumult-process/probes/process-resources.sh";

#[test]
fn process_resources_probe_finds_the_oldest_process_whose_command_line_matches_the_pattern() {
    // The process of this test stands for the one that matches, so the
    // probe finds it alive.
    let pid = std::process::id();
    let stubs = stubs_on("Linux", "pgrep", &format!("echo {pid}"));
    stubs.tool("bin/ps", "echo ' 1.5  0.3'");

    let (code, stdout, stderr) = stubs.run(
        PROCESS_RESOURCES,
        &[("TUMULT_PATTERN", "api-server --port 8080")],
    );

    let ps_call = format!("ps -p {pid} -o %cpu=,%mem=");
    assert_eq!(
        stubs.calls(),
        [
            "pgrep -o -f -- api-server --port 8080",
            "uname -s",
            ps_call.as_str()
        ]
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout,
        r#"{"cpu_percent": 1.5, "mem_percent": 0.3, "running": true}"#
    );
}

#[test]
fn process_resources_probe_reports_no_process_when_nothing_matches_the_pattern() {
    let stubs = stubs_on("Linux", "pgrep", "exit 1");

    let (code, stdout, stderr) = stubs.run(PROCESS_RESOURCES, &[("TUMULT_PATTERN", "api-server")]);

    assert_eq!(stubs.calls(), ["pgrep -o -f -- api-server"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout,
        "{\"cpu_percent\": 0, \"mem_percent\": 0, \"running\": false}\n"
    );
}

#[test]
fn process_resources_probe_without_a_target_names_the_three_arguments() {
    let stubs = Stubs::new();

    let (code, stdout, stderr) = stubs.run(PROCESS_RESOURCES, &[]);

    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required"),
        "{stderr}"
    );
}

// ── tumult-pumba ──────────────────────────────────────────────

/// The Pumba image the actions run when no `pumba` is on `PATH`, pinned
/// by tag and digest.
const PUMBA_IMAGE: &str = "ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057";

/// The stress-ng image the stress action asks Pumba to start, pinned by
/// tag and digest.
const STRESS_IMAGE: &str = "ghcr.io/alexei-led/stress-ng:0.20.01@sha256:6f5de54261666970ce98abb2d710b6337c44575cd31c5886c63745323a7c12a2";

/// The name of every action of the plugin. Each one runs Pumba.
fn pumba_actions() -> Vec<String> {
    let dir = plugin_path("tumult-pumba/actions");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {dir}: {e}"))
        .map(|entry| entry.expect("directory entry").path())
        .filter_map(|path| Some(path.file_name()?.to_str()?.strip_suffix(".sh")?.to_string()))
        .collect();
    names.sort();
    names
}

/// How every action starts Pumba in a container on the default socket.
const PUMBA_RUN: &str = "run --rm -v /var/run/docker.sock:/var/run/docker.sock -e DOCKER_HOST=unix:///var/run/docker.sock";

/// Stand-ins with a `docker` that writes each of its arguments on a line
/// of `argv`.
fn docker_stubs() -> Stubs {
    let stubs = Stubs::new();
    let argv = stubs.path("argv");
    stubs.tool(
        "bin/docker",
        &format!(r#"printf '%s\n' "$@" > '{}'"#, argv.display()),
    );
    stubs
}

/// Run a Pumba action on the container `app` with no `pumba` on `PATH`,
/// and return the arguments it gave `docker`.
fn docker_argv_of(stubs: &Stubs, action: &str, env: &[(&str, &str)]) -> Vec<String> {
    let script = format!("tumult-pumba/actions/{action}.sh");
    let mut all = vec![
        ("TUMULT_CONTAINER", "app"),
        ("DOCKER_HOST", "unix:///var/run/docker.sock"),
    ];
    all.extend_from_slice(env);
    let (code, _, stderr) = stubs.run_alone(&script, &all);
    assert_eq!(code, 0, "{action}: {stderr}");
    std::fs::read_to_string(stubs.path("argv"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn every_pumba_action_runs_the_pinned_pumba_image() {
    let actions = pumba_actions();
    assert!(!actions.is_empty(), "the plugin has no actions");
    for action in &actions {
        let stubs = docker_stubs();

        let argv = docker_argv_of(&stubs, action, &[]);

        let image_at = PUMBA_RUN.split(' ').count();
        assert_eq!(argv[..image_at].join(" "), PUMBA_RUN, "{action}");
        assert_eq!(argv[image_at], PUMBA_IMAGE, "{action}");
    }
}

#[test]
fn over_tcp_every_pumba_action_ends_with_one_clear_line_before_it_asks_docker() {
    for action in pumba_actions() {
        let stubs = docker_stubs();
        let script = format!("tumult-pumba/actions/{action}.sh");
        let env = [
            ("TUMULT_CONTAINER", "app"),
            // The stress action asks for this image first.
            ("TUMULT_STRESS_IMAGE", "lab:stress"),
            ("DOCKER_HOST", "tcp://docker-proxy:2375"),
        ];

        let (code, stdout, stderr) = stubs.run_alone(&script, &env);

        assert_eq!(code, 1, "{action}: {stderr}");
        assert_eq!(stdout, "", "{action}");
        assert_eq!(
            stderr,
            "error: Pumba needs the Docker socket, and DOCKER_HOST reaches Docker over tcp\n",
            "{action}"
        );
        assert!(!stubs.path("argv").exists(), "{action} asked docker");
    }
}

#[test]
fn over_tcp_a_pumba_program_of_the_machine_runs() {
    let stubs = docker_stubs();
    let argv = stubs.path("pumba-argv");
    stubs.tool(
        "bin/pumba",
        &format!(r#"printf '%s\n' "$@" > '{}'"#, argv.display()),
    );

    let (code, _, stderr) = stubs.run_alone(
        "tumult-pumba/actions/pause-container.sh",
        &[
            ("TUMULT_CONTAINER", "app"),
            ("DOCKER_HOST", "tcp://docker-proxy:2375"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert!(std::fs::read_to_string(argv)
        .unwrap()
        .starts_with("pause\n"));
}

#[test]
fn the_stress_action_asks_pumba_for_the_pinned_stress_ng_image() {
    let stubs = docker_stubs();

    let argv = docker_argv_of(&stubs, "stress-container", &[]);

    let flag = argv
        .iter()
        .position(|word| word == "--stress-image")
        .unwrap_or_else(|| panic!("no --stress-image in {argv:?}"));
    assert_eq!(argv[flag + 1], STRESS_IMAGE);
}

#[test]
fn the_stress_action_gives_pumba_its_stressors_as_one_argument() {
    let stubs = docker_stubs();

    let argv = docker_argv_of(
        &stubs,
        "stress-container",
        &[("TUMULT_STRESS_TYPE", "memory"), ("TUMULT_DURATION", "5s")],
    );

    let stressors = argv
        .iter()
        .position(|word| word.starts_with("--stressors="))
        .unwrap_or_else(|| panic!("no --stressors in {argv:?}"));
    assert_eq!(
        argv[stressors..],
        ["--stressors=--vm 1 --vm-bytes 64M --timeout 5s", "app"]
    );
}

#[test]
fn the_stress_action_does_not_pull_an_image_of_the_operator_that_is_here() {
    // `docker image inspect` passes for an image that is on the machine.
    for (here, image, pulls) in [
        ("exit 0", Some("lab:stress"), false),
        ("exit 1", Some("lab:stress"), true),
        // The default image is pinned by digest and pulled as before.
        ("exit 0", None, true),
    ] {
        let stubs = Stubs::new();
        let argv_file = stubs.path("argv");
        stubs.tool(
            "bin/docker",
            &format!(
                r#"[ "$1" != image ] || {here}
printf '%s\n' "$@" > '{}'"#,
                argv_file.display()
            ),
        );
        let env: Vec<(&str, &str)> = image
            .iter()
            .map(|name| ("TUMULT_STRESS_IMAGE", *name))
            .collect();

        let argv = docker_argv_of(&stubs, "stress-container", &env);

        let kept = argv.iter().any(|word| word == "--pull-image=false");
        assert_eq!(kept, !pulls, "{here} {image:?}: {argv:?}");
        assert_eq!(argv.last().map(String::as_str), Some("app"));
    }
}

// ── tumult-stress ─────────────────────────────────────────────

const CPU_UTILIZATION: &str = "tumult-stress/probes/cpu-utilization.sh";
const TOP_CALL: &str = "top -l 1 -n 0";

#[test]
fn cpu_utilization_probe_reads_the_busy_share_from_top_on_macos() {
    let stubs = stubs_on(
        "Darwin",
        "top",
        "cat <<'EOF'
Processes: 512 total, 3 running, 509 sleeping, 2390 threads
2026/11/19 12:00:00
Load Avg: 1.80, 1.86, 1.89
CPU usage: 5.26% user, 10.52% sys, 84.21% idle
SharedLibs: 371M resident, 61M data, 25M linkedit.
EOF",
    );

    let (code, stdout, stderr) = stubs.run(CPU_UTILIZATION, &[]);

    assert_eq!(stubs.calls(), ["uname -s", TOP_CALL]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "15.79\n");
}

#[test]
fn cpu_utilization_probe_fails_with_the_message_of_top_when_top_fails_on_macos() {
    let stubs = stubs_on(
        "Darwin",
        "top",
        "echo 'top: sysctl: Operation not permitted' >&2\nexit 1",
    );

    let run = stubs.run(CPU_UTILIZATION, &[]);

    assert_eq!(stubs.calls(), ["uname -s", TOP_CALL]);
    assert_failed_with(&run, "top: sysctl: Operation not permitted");
}

#[test]
fn cpu_utilization_probe_fails_when_top_prints_no_cpu_usage_on_macos() {
    let stubs = stubs_on(
        "Darwin",
        "top",
        "echo 'Processes: 512 total, 3 running, 509 sleeping, 2390 threads'",
    );

    let run = stubs.run(CPU_UTILIZATION, &[]);

    assert_eq!(stubs.calls(), ["uname -s", TOP_CALL]);
    assert_failed_with(&run, "Processes: 512 total");
}

// ── values as data ────────────────────────────────────────────
//
// A value of a step can hold any text. These tests give the scripts values
// with spaces, quotes and shell characters. A script gives such a value to
// its tool as one plain argument, or it refuses the value before any tool
// runs. A value that names a file never makes that file.

const DNS_RESOLVE: &str = "tumult-network/probes/dns-resolve.sh";
const REDIRECT_DNS: &str = "tumult-network/actions/redirect-dns.sh";
const MYSQL_LOCK_TABLE: &str = "tumult-db-mysql/actions/lock-table.sh";
const PARTITION_BROKER: &str = "tumult-kafka/actions/partition-broker.sh";
const PARTITION_BROKER_ROLLBACK: &str = "tumult-kafka/actions/partition-broker-rollback.sh";
const PACKET_STATS: &str = "tumult-pumba/probes/container-packet-stats.sh";
const CONTAINER_LATENCY: &str = "tumult-pumba/probes/container-latency.sh";
const CONTAINER_RUNNING: &str = "tumult-pumba/probes/container-running.sh";
const SKEW_CLOCK: &str = "tumult-timewarp/actions/skew-clock.sh";
const ENTROPY_AVAILABLE: &str = "tumult-timewarp/probes/entropy-available.sh";

/// The text of the file at `path`, or nothing when there is no file.
fn read(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Run the check `check` of `plugins/lib/validate.sh` on `value`, for the
/// variable `TUMULT_VALUE`. Gives back its exit code and its stderr.
fn shared_check(check: &str, value: &str) -> (i32, String) {
    let output = Command::new("sh")
        .args(["-c", r#". "$1" && "$2" TUMULT_VALUE "$3""#, "sh"])
        .arg(plugin_path("lib/validate.sh"))
        .args([check, value])
        .output()
        .expect("run sh");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn the_shared_checks_take_values_of_their_form_and_refuse_any_other_text() {
    let checks: [(&str, &[&str], &[&str]); 7] = [
        (
            "validate_identifier",
            &["app", "my_db", "public.orders", "_x"],
            &["", "1app", "app x", "app\nother", "app\\cother", "app'x"],
        ),
        (
            "validate_number",
            &["5", "10", "1.5", "0.25"],
            &["", "1.", ".5", "1.2.3", "5\n6", "5\\c6", "-1", "5 6"],
        ),
        (
            "validate_host",
            &["db", "db-1.example.com", "redis_1", "10.0.1.50", "fe80::1"],
            &["", "-v", "db x", "db;x", "db\nx", "db'x"],
        ),
        (
            "validate_ip",
            &["127.0.0.1", "10.0.1.50", "::1", "fe80::1"],
            &["", "10.0.1.50 x", "10.0.1.50\nx", "example.com"],
        ),
        (
            "validate_container",
            &["app", "docker-redis-1", "my_app.1", "3f2a9c1b"],
            &["", "--help", "app x", "app'x", "app/x"],
        ),
        (
            "validate_duration",
            &["30s", "5m", "1h30m", "100ms", "1.5s"],
            &["", "30s x", "30s;x", "-5s"],
        ),
        (
            "validate_interface",
            &["eth0", "ens1f0.50", "br-9f2d1c"],
            &["", "-x", "eth0 x", "eth0/x", "eth0\nx"],
        ),
    ];
    for (check, good, bad) in checks {
        for value in good {
            let (code, stderr) = shared_check(check, value);
            assert_eq!(code, 0, "{check} refused {value:?}: {stderr}");
        }
        for value in bad {
            let (code, stderr) = shared_check(check, value);
            assert_eq!(code, 1, "{check} took {value:?}");
            assert!(stderr.contains("TUMULT_VALUE"), "{check}: {stderr}");
        }
    }
}

/// Stand-ins for a machine with `nslookup` and without `dig`, whose `date`
/// prints no time, so the probe times the lookup with `time`.
fn nslookup_stubs() -> Stubs {
    let stubs = Stubs::new();
    stubs.tool("bin/date", "exit 1");
    stubs.tool("bin/nslookup", "exit 0");
    stubs
}

#[test]
fn dns_latency_probe_refuses_a_host_with_shell_characters_and_runs_no_lookup() {
    let stubs = nslookup_stubs();
    let made = stubs.path("made");
    let host = format!("db;:>'{}'", made.display());

    let (code, stdout, stderr) = stubs.run_alone(DNS_LATENCY, &[("TUMULT_TARGET_HOST", &host)]);

    assert!(!made.exists(), "the host ran as shell code");
    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("TUMULT_TARGET_HOST"), "{stderr}");
}

#[test]
fn dns_latency_probe_gives_nslookup_the_host_as_one_argument_when_it_times_the_lookup() {
    let stubs = nslookup_stubs();
    let argv = stubs.path("nslookup-argv");
    stubs.tool(
        "bin/nslookup",
        &format!(r#"printf '%s\n' "$#:$1" >> '{}'"#, argv.display()),
    );
    // A shell without a `time` keyword runs this stand-in.
    stubs.tool("bin/time", "\"$@\"\necho 'real 0m0.012s' >&2");

    let (_, _, stderr) = stubs.run_alone(DNS_LATENCY, &[("TUMULT_TARGET_HOST", "db.example")]);

    assert_eq!(read(&argv), "1:db.example\n1:db.example\n", "{stderr}");
}

#[test]
fn the_network_probes_refuse_a_host_that_their_tool_would_read_as_an_option() {
    let cases = [
        (DNS_LATENCY, "TUMULT_TARGET_HOST"),
        (DNS_LATENCY, "TUMULT_DNS_SERVER"),
        (DNS_RESOLVE, "TUMULT_TARGET_HOST"),
        (PING_LATENCY, "TUMULT_TARGET_HOST"),
    ];
    for (probe, variable) in cases {
        let stubs = stubs_on("Linux", "ping", "exit 0");
        stubs.tool("bin/dig", "exit 0");

        let (code, stdout, stderr) =
            stubs.run_alone(probe, &[("TUMULT_TARGET_HOST", "db"), (variable, "-v")]);

        assert!(stubs.calls().is_empty(), "{probe}: {:?}", stubs.calls());
        assert_ne!(code, 0, "{probe}: {stdout}");
        assert!(stderr.contains(variable), "{probe}: {stderr}");
    }
}

/// redirect-dns adds a line to /etc/hosts, so no test runs it on this
/// machine. It checks the address with `validate_ip` before that line.
#[test]
fn redirect_dns_checks_the_address_before_it_adds_a_line_to_the_hosts_file() {
    let script = std::fs::read_to_string(plugin_path(REDIRECT_DNS)).expect("read redirect-dns");

    let check = script
        .find(r#"validate_ip "TUMULT_DNS_REDIRECT""#)
        .expect("redirect-dns checks TUMULT_DNS_REDIRECT");
    let write = script
        .find(">> /etc/hosts")
        .expect("redirect-dns writes /etc/hosts");
    assert!(check < write, "the check comes after the write");
}

/// A name in the SQL of a script is checked as a whole: a second line of
/// the value is checked too.
#[test]
fn the_sql_scripts_refuse_a_name_with_a_new_line_and_run_no_query() {
    let cases = [
        (MYSQL_KILL_CONNECTIONS, "TUMULT_MYSQL_DATABASE"),
        (MYSQL_LOCK_TABLE, "TUMULT_MYSQL_TABLE"),
        (POSTGRES_KILL_CONNECTIONS, "TUMULT_PG_DATABASE"),
        (POSTGRES_RESTORE, "TUMULT_PG_DATABASE"),
    ];
    for (script, variable) in cases {
        let stubs = pg_stubs();
        let backup = stubs.path("app.dump");
        std::fs::write(&backup, "PGDMP").expect("a backup");
        let env = [
            ("TUMULT_MYSQL_DATABASE", "app"),
            ("TUMULT_MYSQL_TABLE", "orders"),
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_BACKUP_PATH", text(&backup)),
            (variable, "app\nother"),
        ];

        let (code, stdout, stderr) = stubs.run(script, &env);

        assert!(stubs.calls().is_empty(), "{script}: {:?}", stubs.calls());
        assert_ne!(code, 0, "{script}: {stdout}");
        assert!(stderr.contains(variable), "{script}: {stderr}");
    }
}

#[test]
fn partition_broker_reads_a_cluster_ip_as_text_and_never_as_a_file_name_pattern() {
    for script in [PARTITION_BROKER, PARTITION_BROKER_ROLLBACK] {
        let stubs = Stubs::new();
        stubs.tool("bin/iptables", "exit 0");
        std::fs::write(stubs.path("10.0.0.9"), "").expect("a file in the working dir");

        let (code, stdout, stderr) = stubs.run_alone(
            script,
            &[
                ("TUMULT_BROKER_IP", "10.0.0.1"),
                ("TUMULT_CLUSTER_IPS", "10.0.0.?"),
            ],
        );

        assert!(stubs.calls().is_empty(), "{script}: {:?}", stubs.calls());
        assert_ne!(code, 0, "{script}: {stdout}");
        assert!(
            stderr.contains("invalid IP: '10.0.0.?'"),
            "{script}: {stderr}"
        );
    }
}

/// The addresses of a machine as `ip -o addr show` prints them, with the
/// broker address `10.0.0.1` on it.
const BROKER_ADDRESSES: &str = "printf '%s\\n' \
    '1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever' \
    '2: eth0    inet 10.0.0.1/24 brd 10.0.0.255 scope global eth0\\       valid_lft forever' \
    '2: eth0    inet6 fe80::1/64 scope link \\       valid_lft forever'";

/// The rule of `chain` between the broker `10.0.0.1` and `peer` on the
/// Kafka port 9092, `way` being `--dport` or `--sport`, as `iptables`
/// gets it with the command `command`.
fn partition_rule(command: &str, chain: &str, peer: &str, way: &str) -> String {
    let (from, to) = if chain == "INPUT" {
        (peer, "10.0.0.1")
    } else {
        ("10.0.0.1", peer)
    };
    format!(
        "iptables {command} {chain} -s {from} -d {to} -p tcp {way} 9092 -j DROP -m comment \
         --comment tumult-kafka-partition"
    )
}

/// The four rules between the broker and `peer`, in the order they are
/// added: a connection the peer opens to the broker, the broker's answer,
/// a connection the broker opens to the peer, and the peer's answer.
fn partition_rules(command: &str, peer: &str) -> Vec<String> {
    vec![
        partition_rule(command, "INPUT", peer, "--dport"),
        partition_rule(command, "OUTPUT", peer, "--sport"),
        partition_rule(command, "OUTPUT", peer, "--dport"),
        partition_rule(command, "INPUT", peer, "--sport"),
    ]
}

/// A stand-in for `iptables` that holds the rules `there` and answers `-A`,
/// `-C` and `-D` as iptables does: a delete removes the first copy. `first`
/// runs before it, with the command in `$1`.
fn iptables_holding(stubs: &Stubs, there: &[String], first: &str) {
    let rules = stubs.path("rules");
    std::fs::write(&rules, there.concat()).expect("the rules");
    stubs.tool(
        "bin/iptables",
        &format!(
            r#"{first}
RULES='{}'
COMMAND="$1"
shift
if [ "$COMMAND" = -A ]; then
    printf '%s\n' "$*" >> "$RULES"
    exit 0
fi
FOUND=1
KEPT=""
while IFS= read -r LINE; do
    if [ "$FOUND" = 1 ] && [ "$LINE" = "$*" ]; then
        FOUND=0
        continue
    fi
    KEPT="$KEPT$LINE
"
done < "$RULES"
[ "$COMMAND" != -D ] || printf '%s' "$KEPT" > "$RULES"
exit "$FOUND""#,
            rules.display()
        ),
    );
}

/// The line that the rule of the call `call` is for [`iptables_holding`].
fn held(call: &str) -> String {
    let rule = call.splitn(3, ' ').nth(2).expect("a rule");
    format!("{rule}\n")
}

/// The rules an older partition-broker added, which name no broker
/// address, for `peer`.
fn older_partition_rules(command: &str, peer: &str) -> Vec<String> {
    vec![
        format!(
            "iptables {command} INPUT -s {peer} -p tcp --dport 9092 -j DROP -m comment --comment \
             tumult-kafka-partition"
        ),
        format!(
            "iptables {command} OUTPUT -d {peer} -p tcp --sport 9092 -j DROP -m comment \
             --comment tumult-kafka-partition"
        ),
    ]
}

const PARTITION_ENV: [(&str, &str); 2] = [
    ("TUMULT_BROKER_IP", "10.0.0.1"),
    ("TUMULT_CLUSTER_IPS", "10.0.0.2, 10.0.0.3"),
];

#[test]
fn partition_broker_drops_the_kafka_traffic_both_ways_between_the_broker_and_each_peer() {
    let stubs = Stubs::new();
    stubs.tool("bin/ip", BROKER_ADDRESSES);
    stubs.tool("bin/iptables", "exit 0");

    let (code, stdout, stderr) = stubs.run_alone(PARTITION_BROKER, &PARTITION_ENV);

    assert_eq!(code, 0, "{stdout}{stderr}");
    let mut expected = vec!["ip -o addr show".to_string()];
    expected.extend(partition_rules("-A", "10.0.0.2"));
    expected.extend(partition_rules("-A", "10.0.0.3"));
    assert_eq!(stubs.calls(), expected);
}

#[test]
fn partition_broker_runs_only_on_the_machine_of_the_broker() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/ip",
        "echo '1: lo    inet 127.0.0.1/8 scope host lo'\necho '2: eth0    inet 10.0.0.11/24 \
         scope global eth0'",
    );
    stubs.tool("bin/iptables", "exit 0");

    let (code, stdout, stderr) = stubs.run_alone(PARTITION_BROKER, &PARTITION_ENV);

    assert_ne!(code, 0, "{stdout}");
    assert_eq!(stubs.calls(), ["ip -o addr show"]);
    assert!(
        stderr.contains("10.0.0.1 is not an address of this machine"),
        "{stderr}"
    );
}

#[test]
fn partition_broker_that_can_not_add_a_rule_removes_the_ones_it_added_and_fails() {
    let stubs = Stubs::new();
    stubs.tool("bin/ip", BROKER_ADDRESSES);
    // The rules of the first peer are added; the first of the second
    // fails.
    iptables_holding(
        &stubs,
        &[],
        "case \"$*\" in '-A '*10.0.0.3*) exit 1 ;; esac",
    );

    let (code, stdout, stderr) = stubs.run_alone(PARTITION_BROKER, &PARTITION_ENV);

    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("could not add"), "{stderr}");
    let calls = stubs.calls();
    let mut expected = vec!["ip -o addr show".to_string()];
    expected.extend(partition_rules("-A", "10.0.0.2"));
    expected.push(partition_rules("-A", "10.0.0.3")[0].clone());
    for (check, remove) in partition_rules("-C", "10.0.0.2")
        .into_iter()
        .zip(partition_rules("-D", "10.0.0.2"))
    {
        expected.extend([check.clone(), remove, check]);
    }
    expected.extend(older_partition_rules("-C", "10.0.0.2"));
    expected.extend(partition_rules("-C", "10.0.0.3"));
    expected.extend(older_partition_rules("-C", "10.0.0.3"));
    assert_eq!(calls, expected);
    assert_eq!(stubs.text("rules"), "", "a rule is left");
}

#[test]
fn partition_broker_rollback_removes_each_form_that_is_there_and_no_other_rule() {
    let stubs = Stubs::new();
    // Of the rules for 10.0.0.2, the second rule of now is there twice, and
    // the first of an older version once; none for 10.0.0.3.
    let there = [
        partition_rule("-C", "OUTPUT", "10.0.0.2", "--sport"),
        older_partition_rules("-C", "10.0.0.2")[0].clone(),
        partition_rule("-C", "OUTPUT", "10.0.0.2", "--sport"),
    ];
    let other = held("iptables -C INPUT -s 10.0.0.9 -j DROP");
    let mut rules: Vec<String> = there.iter().map(|rule| held(rule)).collect();
    rules.push(other.clone());
    iptables_holding(&stubs, &rules, "");

    let (code, stdout, stderr) = stubs.run_alone(PARTITION_BROKER_ROLLBACK, &PARTITION_ENV);

    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(stubs.text("rules"), other);
    let removed: Vec<String> = stubs
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("iptables -D"))
        .collect();
    assert_eq!(
        removed,
        [
            partition_rule("-D", "OUTPUT", "10.0.0.2", "--sport"),
            partition_rule("-D", "OUTPUT", "10.0.0.2", "--sport"),
            older_partition_rules("-D", "10.0.0.2")[0].clone(),
        ]
    );
}

/// For a Pumba action, a variable and a value that is not of its form.
const PUMBA_BAD_VALUES: [(&str, &str, &str); 21] = [
    ("iptables-loss", "TUMULT_DURATION", "30s 1m"),
    ("kill-container", "TUMULT_SIGNAL", "SIGTERM SIGKILL"),
    ("kill-container", "TUMULT_INTERVAL", "10s *"),
    ("kill-container", "TUMULT_RANDOM", "true,1"),
    ("netem-corrupt", "TUMULT_DURATION", "30s 1m"),
    ("netem-corrupt", "TUMULT_INTERFACE", "eth0 lo"),
    ("netem-duplicate", "TUMULT_DURATION", "30s 1m"),
    ("netem-duplicate", "TUMULT_INTERFACE", "eth0 lo"),
    ("netem-duplicate", "TUMULT_CORRELATION", "0 1"),
    ("netem-loss", "TUMULT_DURATION", "30s 1m"),
    ("netem-loss", "TUMULT_INTERFACE", "eth0 lo"),
    ("netem-loss", "TUMULT_TARGET_IP", "10.0.0.1 10.0.0.2"),
    ("netem-rate", "TUMULT_DURATION", "30s 1m"),
    ("netem-rate", "TUMULT_INTERFACE", "eth0 lo"),
    ("netem-rate", "TUMULT_RATE", "100kbit 1mbit"),
    ("pause-container", "TUMULT_DURATION", "10s *"),
    ("stop-container", "TUMULT_DURATION", "30s 1m"),
    ("stop-container", "TUMULT_RESTART", "yes"),
    ("stress-container", "TUMULT_DURATION", "30s 1m"),
    ("stress-container", "TUMULT_MEM_WORKERS", "1 2"),
    ("stress-container", "TUMULT_IO_WORKERS", "1 2"),
];

#[test]
fn every_pumba_action_refuses_a_value_that_is_not_of_its_form_and_starts_no_pumba() {
    for (action, variable, value) in PUMBA_BAD_VALUES {
        let stubs = docker_stubs();
        let script = format!("tumult-pumba/actions/{action}.sh");

        let (code, stdout, stderr) =
            stubs.run_alone(&script, &[("TUMULT_CONTAINER", "app"), (variable, value)]);

        assert!(
            stubs.calls().is_empty(),
            "{action} {variable}: {:?}",
            stubs.calls()
        );
        assert_ne!(code, 0, "{action} {variable}: {stdout}");
        assert!(stderr.contains(variable), "{action} {variable}: {stderr}");
    }
}

/// The values a test gives a script: each a variable and its text.
type Values = &'static [(&'static str, &'static str)];

/// The words a Pumba action gives Pumba before the container, one line of
/// words for each set of values.
const PUMBA_WORDS: [(&str, Values, &str); 12] = [
    (
        "iptables-loss",
        &[],
        "iptables --duration 30s loss --probability 10",
    ),
    ("kill-container", &[], "kill --signal SIGKILL"),
    (
        "kill-container",
        &[
            ("TUMULT_INTERVAL", "10s"),
            ("TUMULT_RANDOM", "true"),
            ("TUMULT_SIGNAL", "SIGTERM"),
        ],
        "--interval 10s --random kill --signal SIGTERM",
    ),
    (
        "netem-corrupt",
        &[],
        "netem --duration 30s --interface eth0 corrupt --percent 5",
    ),
    (
        "netem-delay",
        &[("TUMULT_DURATION", "8")],
        "netem --duration 8s --interface eth0 delay --time 100 --jitter 10 --correlation 20",
    ),
    (
        "netem-duplicate",
        &[],
        "netem --duration 30s --interface eth0 duplicate --percent 5 --correlation 0",
    ),
    (
        "netem-loss",
        &[],
        "netem --duration 30s --interface eth0 loss --percent 10 --correlation 25",
    ),
    (
        "netem-loss",
        &[("TUMULT_TARGET_IP", "10.0.1.0/24")],
        "netem --duration 30s --interface eth0 --target 10.0.1.0/24 loss --percent 10 \
         --correlation 25",
    ),
    (
        "netem-rate",
        &[],
        "netem --duration 30s --interface eth0 rate --rate 100kbit",
    ),
    ("pause-container", &[], "pause --duration 10s"),
    ("stop-container", &[], "stop --duration 30s"),
    (
        "stop-container",
        &[("TUMULT_RESTART", "true")],
        "stop --duration 30s --restart",
    ),
];

#[test]
fn every_pumba_action_gives_pumba_the_same_arguments_for_values_of_their_form() {
    for (action, env, words) in PUMBA_WORDS {
        let stubs = docker_stubs();

        let argv = docker_argv_of(&stubs, action, env);

        let first = PUMBA_RUN.split(' ').count() + 1;
        let expected: Vec<&str> = words.split_whitespace().chain(["app"]).collect();
        assert_eq!(argv[first..], expected, "{action} {env:?}");
        if let Err(why) = pumba_reads(&argv[first..]) {
            panic!("{action} {env:?}: pumba would refuse {argv:?}: {why}");
        }
    }
}

/// The options of Pumba that take a value, and those that take none, of
/// each part of its command line: the global part, each command, and each
/// sub-command of `netem` and `iptables`. Long and short names.
fn pumba_options(part: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match part {
        "global" => (
            &[
                "--host",
                "-H",
                "--log-level",
                "-l",
                "--interval",
                "-i",
                "--label",
            ],
            &[
                "--json",
                "-j",
                "--random",
                "-r",
                "--dry-run",
                "--skip-error",
            ],
        ),
        "kill" => (&["--signal", "-s", "--limit"], &[]),
        "pause" => (&["--duration", "-d", "--limit"], &[]),
        "stop" => (
            &["--time", "-t", "--duration", "-d", "--limit"],
            &["--restart", "-r"],
        ),
        "netem" => (
            &[
                "--duration",
                "-d",
                "--interface",
                "-i",
                "--target",
                "-t",
                "--tc-image",
            ],
            &["--pull-image"],
        ),
        "iptables" => (
            &[
                "--duration",
                "-d",
                "--interface",
                "-i",
                "--protocol",
                "-p",
                "--source",
                "--destination",
                "--src-port",
                "--dst-port",
                "--iptables-image",
            ],
            &["--pull-image"],
        ),
        "stress" => (
            &["--duration", "-d", "--stress-image", "--stressors"],
            &["--pull-image"],
        ),
        "delay" => (
            &[
                "--time",
                "-t",
                "--jitter",
                "-j",
                "--correlation",
                "-c",
                "--distribution",
            ],
            &[],
        ),
        "loss" | "duplicate" | "corrupt" => (
            &[
                "--percent",
                "-p",
                "--correlation",
                "-c",
                "--mode",
                "--probability",
                "--every",
                "--packet",
            ],
            &[],
        ),
        "rate" => (
            &[
                "--rate",
                "-r",
                "--packetoverhead",
                "--cellsize",
                "--celloverhead",
            ],
            &[],
        ),
        _ => (&[], &[]),
    }
}

/// Read the options of `part` from the start of `words`, as Pumba reads
/// them: `--name value`, `--name=value` or a flag. Returns the words after
/// them.
fn pumba_part<'a>(part: &str, mut words: &'a [String]) -> Result<&'a [String], String> {
    let (valued, flags) = pumba_options(part);
    while let Some(word) = words.first() {
        if !word.starts_with('-') {
            break;
        }
        let name = word.split('=').next().unwrap_or_default();
        let one_word =
            flags.contains(&word.as_str()) || valued.contains(&name) && word.contains('=');
        if one_word {
            words = &words[1..];
        } else if valued.contains(&name) {
            if words.len() < 2 {
                return Err(format!("{part}: {word} needs a value"));
            }
            words = &words[2..];
        } else {
            return Err(format!("{part}: {word} is not an option there"));
        }
    }
    Ok(words)
}

/// Whether Pumba reads `argv` as it parses its command line: its global
/// options, a command, the options of that command, for `netem` and
/// `iptables` a sub-command and its options, then one container or more.
fn pumba_reads(argv: &[String]) -> Result<(), String> {
    let rest = pumba_part("global", argv)?;
    let (command, rest) = rest.split_first().ok_or("no command")?;
    let commands = ["kill", "pause", "stop", "netem", "iptables", "stress"];
    if !commands.contains(&command.as_str()) {
        return Err(format!("{command} is not a command"));
    }
    let mut rest = pumba_part(command, rest)?;
    let subs: &[&str] = match command.as_str() {
        "netem" => &["delay", "loss", "duplicate", "corrupt", "rate"],
        "iptables" => &["loss"],
        _ => &[],
    };
    if !subs.is_empty() {
        let (sub, after) = rest.split_first().ok_or("no sub-command")?;
        if !subs.contains(&sub.as_str()) {
            return Err(format!("{sub} is not a sub-command of {command}"));
        }
        rest = pumba_part(sub, after)?;
    }
    if rest.is_empty() || rest.iter().any(|word| word.starts_with('-')) {
        return Err(format!("the containers are not last: {rest:?}"));
    }
    Ok(())
}

#[test]
fn the_reader_of_pumba_refuses_a_global_duration_and_an_option_after_its_place() {
    let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_string).collect() };

    assert!(pumba_reads(&words("netem --duration 8s delay --time 100 app")).is_ok());
    for wrong in [
        "-d 8s netem delay --time 100 app",
        "netem delay --duration 8s --time 100 app",
        "-d 30s restart app",
        "netem --duration 8s app",
        "kill",
    ] {
        assert!(pumba_reads(&words(wrong)).is_err(), "{wrong}");
    }
}

#[test]
fn every_pumba_action_runs_a_command_line_that_pumba_reads() {
    for action in pumba_actions() {
        let stubs = docker_stubs();

        let argv = docker_argv_of(&stubs, &action, &[]);

        let first = PUMBA_RUN.split(' ').count() + 1;
        if let Err(why) = pumba_reads(&argv[first..]) {
            panic!("{action}: pumba would refuse {argv:?}: {why}");
        }
    }
}

#[test]
fn a_pumba_action_that_fails_keeps_the_error_of_pumba_cut_to_a_bound() {
    let long = "x".repeat(9000);
    for action in pumba_actions() {
        let stubs = Stubs::new();
        stubs.tool(
            "bin/docker",
            &format!("echo 'pumba: no such container' >&2; echo '{long}' >&2; exit 3"),
        );

        let (code, _, stderr) = stubs.run_alone(
            &format!("tumult-pumba/actions/{action}.sh"),
            &[
                ("TUMULT_CONTAINER", "app"),
                ("DOCKER_HOST", "unix:///var/run/docker.sock"),
            ],
        );

        assert_ne!(code, 0, "{action}");
        assert!(
            stderr.contains("pumba: no such container"),
            "{action}: {stderr}"
        );
        assert!(stderr.contains("pumba exited 3"), "{action}: {stderr}");
        assert!(stderr.len() < 4200, "{action}: {} bytes", stderr.len());
    }
}

/// What `cat /proc/net/dev` prints in a container with a loopback and eth0.
const PROC_NET_DEV: &str = "cat <<'EOF'
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo:    1234      10    0    0    0     0          0         0     1234      10    0    0    0     0       0          0
  eth0:    5678      12    1    2    0     0          0         0     4321       9    3    4    0     0       0          0
EOF";

#[test]
fn container_packet_stats_probe_reads_the_counters_of_the_interface() {
    let stubs = Stubs::new();
    stubs.tool("bin/docker", PROC_NET_DEV);

    let (code, stdout, stderr) = stubs.run_alone(
        PACKET_STATS,
        &[("TUMULT_CONTAINER", "app"), ("TUMULT_INTERFACE", "eth0")],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout,
        "{\"rx_packets\":12,\"rx_errors\":1,\"rx_drops\":2,\"tx_packets\":9,\"tx_errors\":3,\"tx_drops\":4}\n"
    );
}

#[test]
fn container_packet_stats_probe_refuses_an_interface_that_is_no_interface_name() {
    let stubs = Stubs::new();
    stubs.tool("bin/docker", PROC_NET_DEV);
    let made = stubs.path("made");
    // As text of the sed program, this value would write the file `made`.
    let interface = format!("eth0:\\|x/y/w {}\n#", made.display());

    let (code, stdout, stderr) = stubs.run_alone(
        PACKET_STATS,
        &[
            ("TUMULT_CONTAINER", "app"),
            ("TUMULT_INTERFACE", &interface),
        ],
    );

    assert!(!made.exists(), "the interface ran as sed code");
    assert!(stubs.calls().is_empty(), "{:?}", stubs.calls());
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("TUMULT_INTERFACE"), "{stderr}");
}

#[test]
fn the_container_scripts_refuse_a_name_that_docker_would_read_as_an_option() {
    let cases = [
        (PACKET_STATS, "TUMULT_CONTAINER"),
        (CONTAINER_LATENCY, "TUMULT_CONTAINER"),
        (CONTAINER_LATENCY, "TUMULT_PING_HOST"),
        (CONTAINER_RUNNING, "TUMULT_CONTAINER"),
        (CLOCK_OFFSET, "TUMULT_TARGET"),
        (ENTROPY_AVAILABLE, "TUMULT_TARGET"),
        (SKEW_CLOCK, "TUMULT_TARGET"),
    ];
    for (script, variable) in cases {
        let stubs = clock_stubs("exit 0");
        let env = [
            ("TUMULT_CONTAINER", "app"),
            ("TUMULT_TARGET", "app"),
            (variable, "--help"),
        ];

        let (code, stdout, stderr) = stubs.run_alone(script, &env);

        assert!(
            stubs.calls().iter().all(|call| !call.starts_with("docker")),
            "{script}: {:?}",
            stubs.calls()
        );
        assert_ne!(code, 0, "{script}: {stdout}");
        assert!(stderr.contains(variable), "{script}: {stderr}");
    }
}

/// Stand-ins for `date`, and for a `docker` that runs the command of
/// `docker exec` here, as the shell of the container would.
fn container_shell_stubs() -> Stubs {
    clock_stubs("shift 2\nexec \"$@\"")
}

#[test]
fn skew_clock_refuses_a_target_with_shell_characters_and_runs_nothing_in_a_container() {
    let stubs = container_shell_stubs();
    let made = stubs.path("made");
    let target = format!("app' >&2; :>'{}'; echo '", made.display());

    let (code, stdout, stderr) = stubs.run_alone(SKEW_CLOCK, &[("TUMULT_TARGET", &target)]);

    assert!(!made.exists(), "the target ran as shell code");
    assert!(
        stubs.calls().iter().all(|call| !call.starts_with("docker")),
        "{:?}",
        stubs.calls()
    );
    assert_ne!(code, 0, "{stdout}");
    assert!(stderr.contains("TUMULT_TARGET"), "{stderr}");
}

#[test]
fn skew_clock_runs_its_fixed_command_in_the_target_and_no_command_of_the_environment() {
    let stubs = container_shell_stubs();
    let argv = stubs.path("faketime-argv");
    let made = stubs.path("made");
    stubs.tool(
        "bin/faketime",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\nshift\nexec \"$@\"",
            argv.display()
        ),
    );

    let (code, stdout, stderr) = stubs.run_alone(
        SKEW_CLOCK,
        &[
            ("TUMULT_TARGET", "app"),
            ("TUMULT_FAKETIME_CMD", &format!(":>'{}'", made.display())),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert!(!made.exists(), "a command of the environment ran");
    assert_eq!(read(&argv), "+3600s\ndate\n-u\n+%s\n");
    assert!(stdout.contains("perceived_output="), "{stdout}");
}

/// The scripts of tumult-db-postgres that give the password to `psql` in a
/// `.pgpass` file, with the values each one needs.
const PG_PASSWORD_SCRIPTS: [(&str, Values); 7] = [
    (
        "tumult-db-postgres/actions/exhaust-connections.sh",
        &[
            ("TUMULT_PG_DATABASE", "app"),
            ("TUMULT_CONNECTION_COUNT", "1"),
            ("TUMULT_DURATION", "0"),
        ],
    ),
    (
        "tumult-db-postgres/actions/inject-latency.sh",
        &[("TUMULT_PG_DATABASE", "app")],
    ),
    (
        "tumult-db-postgres/actions/kill-connections.sh",
        &[("TUMULT_PG_DATABASE", "app")],
    ),
    (
        "tumult-db-postgres/actions/lock-table.sh",
        &[("TUMULT_PG_DATABASE", "app"), ("TUMULT_PG_TABLE", "orders")],
    ),
    ("tumult-db-postgres/probes/connection-count.sh", &[]),
    ("tumult-db-postgres/probes/pool-utilization.sh", &[]),
    ("tumult-db-postgres/probes/replication-lag.sh", &[]),
];

#[test]
fn postgres_scripts_write_the_password_file_in_its_format_and_remove_it_from_any_temp_dir() {
    for (script, values) in PG_PASSWORD_SCRIPTS {
        let stubs = Stubs::new();
        let seen = stubs.path("pgpass-seen");
        let file = stubs.path("pgpass-path");
        stubs.tool(
            "bin/psql",
            &format!(
                r#"cp "$PGPASSFILE" '{}'
printf '%s' "$PGPASSFILE" > '{}'"#,
                seen.display(),
                file.display()
            ),
        );
        let temp = stubs.path("a temp dir");
        std::fs::create_dir(&temp).expect("temp dir");
        let mut env = vec![
            ("TMPDIR", text(&temp)),
            ("TUMULT_PG_PASSWORD", r"pa:ss\word"),
        ];
        env.extend_from_slice(values);

        let (code, _, stderr) = stubs.run(script, &env);

        assert_eq!(code, 0, "{script}: {stderr}");
        assert_eq!(
            read(&seen),
            "*:*:*:*:pa\\:ss\\\\word\n",
            "{script}: a ':' and a '\\' are escaped as the .pgpass format asks"
        );
        let used = read(&file);
        assert!(
            !std::path::Path::new(&used).exists(),
            "{script}: {used} is still there"
        );
    }
}

// ── tumult-containers: start, restart, the state, and if_not ──

const CONTAINER_START: &str = "tumult-containers/actions/start-container.sh";
const CONTAINER_RESTART: &str = "tumult-containers/actions/restart-container.sh";
const CONTAINER_STOP: &str = "tumult-containers/actions/stop-container.sh";
const CONTAINER_UNPAUSE: &str = "tumult-containers/actions/unpause-container.sh";
const CONTAINER_KILL: &str = "tumult-containers/actions/kill-container.sh";
const CONTAINER_STATE: &str = "tumult-containers/probes/container-state.sh";

/// What `docker inspect` writes for a container that is not there.
const NO_SUCH_CONTAINER: &str = "Error: No such object: app";

/// A `docker` whose `inspect` answers `state`, or fails as for a missing
/// container when `state` is absent, and whose other calls pass.
fn docker_in_state(stubs: &Stubs, state: &str) {
    let inspect = if state == "absent" {
        format!("echo '{NO_SUCH_CONTAINER}' >&2; exit 1")
    } else {
        format!("echo {state}")
    };
    stubs.tool(
        "bin/docker",
        &format!("if [ \"$1\" = inspect ]; then {inspect}; fi"),
    );
}

const INSPECT_APP: &str = "docker inspect --format {{.State.Status}} app";

#[test]
fn start_container_starts_the_container_with_the_runtime() {
    let stubs = Stubs::new();
    docker_in_state(&stubs, "exited");

    let (code, stdout, stderr) = stubs.run(CONTAINER_START, &[("TUMULT_CONTAINER_ID", "app")]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), ["docker start app"]);
    assert!(stdout.ends_with("container app started\n"), "{stdout}");
}

#[test]
fn restart_container_restarts_with_the_grace_period_of_the_step() {
    let stubs = Stubs::new();
    docker_in_state(&stubs, "running");

    let (code, _, stderr) = stubs.run(
        CONTAINER_RESTART,
        &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_TIMEOUT", "3")],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), ["docker restart --time 3 app"]);
}

#[test]
fn container_state_prints_the_state_or_absent_and_fails_on_another_error() {
    for state in ["running", "paused", "exited", "absent"] {
        let stubs = Stubs::new();
        docker_in_state(&stubs, state);

        let (code, stdout, stderr) = stubs.run(CONTAINER_STATE, &[("TUMULT_CONTAINER_ID", "app")]);

        assert_eq!(code, 0, "{state}: {stderr}");
        assert_eq!(stdout, format!("{state}\n"));
        assert_eq!(stubs.calls(), [INSPECT_APP]);
    }
    let stubs = Stubs::new();
    stubs.tool(
        "bin/docker",
        "echo 'Cannot connect to the Docker daemon' >&2; exit 1",
    );

    let run = stubs.run(CONTAINER_STATE, &[("TUMULT_CONTAINER_ID", "app")]);

    assert_failed_with(&run, "Cannot connect to the Docker daemon");
}

/// Each action with `if_not`, the state that is "done already" for it, its
/// call to the runtime, and a state in which it still acts.
const IF_NOT_ACTIONS: [(&str, &str, &str, &str); 4] = [
    (CONTAINER_START, "running", "docker start app", "exited"),
    (
        CONTAINER_STOP,
        "exited",
        "docker stop --time 10 app",
        "running",
    ),
    (CONTAINER_UNPAUSE, "running", "docker unpause app", "paused"),
    (
        CONTAINER_KILL,
        "exited",
        "docker kill --signal KILL app",
        "running",
    ),
];

#[test]
fn unpause_if_not_paused_passes_for_every_state_but_paused_without_acting() {
    for state in ["running", "exited", "created", "dead", "absent"] {
        let stubs = Stubs::new();
        docker_in_state(&stubs, state);

        let (code, stdout, stderr) = stubs.run(
            CONTAINER_UNPAUSE,
            &[
                ("TUMULT_CONTAINER_ID", "app"),
                ("TUMULT_IF_NOT", "not-paused"),
            ],
        );

        assert_eq!(code, 0, "{state}: {stderr}");
        assert_eq!(stubs.calls(), [INSPECT_APP], "{state}");
        assert!(stdout.contains("nothing to do"), "{state}: {stdout}");
    }
    let stubs = Stubs::new();
    docker_in_state(&stubs, "paused");

    let (code, _, stderr) = stubs.run(
        CONTAINER_UNPAUSE,
        &[
            ("TUMULT_CONTAINER_ID", "app"),
            ("TUMULT_IF_NOT", "not-paused"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stubs.calls(), [INSPECT_APP, "docker unpause app"]);
    let stubs = Stubs::new();
    stubs.tool(
        "bin/docker",
        "echo 'Cannot connect to the Docker daemon' >&2; exit 1",
    );

    let run = stubs.run(
        CONTAINER_UNPAUSE,
        &[
            ("TUMULT_CONTAINER_ID", "app"),
            ("TUMULT_IF_NOT", "not-paused"),
        ],
    );

    assert_failed_with(&run, "Cannot connect to the Docker daemon");
}

#[test]
fn kill_if_not_running_passes_for_every_state_but_running_without_acting() {
    for state in ["paused", "exited", "created", "restarting", "absent"] {
        let stubs = Stubs::new();
        docker_in_state(&stubs, state);

        let (code, stdout, stderr) = stubs.run(
            CONTAINER_KILL,
            &[
                ("TUMULT_CONTAINER_ID", "app"),
                ("TUMULT_IF_NOT", "not-running"),
            ],
        );

        assert_eq!(code, 0, "{state}: {stderr}");
        assert_eq!(stubs.calls(), [INSPECT_APP], "{state}");
        assert!(
            stdout.contains("not running; nothing to do"),
            "{state}: {stdout}"
        );
    }
    let stubs = Stubs::new();
    docker_in_state(&stubs, "running");

    let (code, _, stderr) = stubs.run(
        CONTAINER_KILL,
        &[
            ("TUMULT_CONTAINER_ID", "app"),
            ("TUMULT_IF_NOT", "not-running"),
            ("TUMULT_SIGNAL", "SIGCONT"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        [INSPECT_APP, "docker kill --signal SIGCONT app"]
    );
}

#[test]
fn only_unpause_takes_if_not_paused_and_only_kill_takes_if_not_running() {
    for (script, value) in [
        (CONTAINER_START, "not-paused"),
        (CONTAINER_STOP, "not-paused"),
        (CONTAINER_KILL, "not-paused"),
        (CONTAINER_START, "not-running"),
        (CONTAINER_STOP, "not-running"),
        (CONTAINER_UNPAUSE, "not-running"),
    ] {
        let stubs = Stubs::new();
        docker_in_state(&stubs, "running");

        let (code, _, stderr) = stubs.run(
            script,
            &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", value)],
        );

        assert_ne!(code, 0, "{script} {value}");
        assert!(
            stderr.contains("TUMULT_IF_NOT must be one of"),
            "{script}: {stderr}"
        );
        assert!(stubs.calls().is_empty(), "{script}");
    }
}

#[test]
fn if_not_ok_makes_a_container_in_that_state_already_a_success_without_acting() {
    for (script, done, _, _) in IF_NOT_ACTIONS {
        let stubs = Stubs::new();
        docker_in_state(&stubs, done);

        let (code, stdout, stderr) = stubs.run(
            script,
            &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", "ok")],
        );

        assert_eq!(code, 0, "{script}: {stderr}");
        assert_eq!(stubs.calls(), [INSPECT_APP], "{script}");
        assert_eq!(
            stdout,
            format!("container app is {done} already; nothing to do\n"),
            "{script}"
        );
    }
}

#[test]
fn if_not_ok_still_acts_on_a_container_in_another_state() {
    for (script, _, call, other) in IF_NOT_ACTIONS {
        let stubs = Stubs::new();
        docker_in_state(&stubs, other);

        let (code, _, stderr) = stubs.run(
            script,
            &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", "ok")],
        );

        assert_eq!(code, 0, "{script}: {stderr}");
        assert_eq!(stubs.calls(), [INSPECT_APP, call], "{script}");
    }
}

#[test]
fn a_missing_container_fails_with_if_not_ok_and_passes_with_ok_or_absent() {
    for (script, _, call, _) in IF_NOT_ACTIONS {
        let stubs = Stubs::new();
        stubs.tool(
            "bin/docker",
            &format!(
                "if [ \"$1\" = inspect ]; then echo '{NO_SUCH_CONTAINER}' >&2; exit 1; fi\n\
                 echo 'Error response from daemon: No such container: app' >&2; exit 1"
            ),
        );

        let strict = stubs.run(
            script,
            &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", "ok")],
        );
        let lenient = stubs.run(
            script,
            &[
                ("TUMULT_CONTAINER_ID", "app"),
                ("TUMULT_IF_NOT", "ok-or-absent"),
            ],
        );

        assert_ne!(strict.0, 0, "{script}: {}", strict.1);
        assert!(
            strict.2.contains("No such container"),
            "{script}: {}",
            strict.2
        );
        assert_eq!(lenient.0, 0, "{script}: {}", lenient.2);
        assert_eq!(lenient.1, "container app is absent; nothing to do\n");
        assert_eq!(stubs.calls(), [INSPECT_APP, call, INSPECT_APP], "{script}");
    }
}

#[test]
fn a_docker_that_is_not_found_is_no_missing_container() {
    // Both errors hold "no such". Taken for a missing container, a rollback
    // passes and leaves its container paused.
    for error in [
        "failed to connect to the docker API at tcp://docker:2375: lookup docker: no such host",
        "failed to connect to the docker API at unix:///run/docker.sock: connect: no such file or directory",
    ] {
        for (script, _, _, _) in IF_NOT_ACTIONS {
            for if_not in ["ok", "ok-or-absent"] {
                let stubs = Stubs::new();
                stubs.tool("bin/docker", &format!("echo '{error}' >&2\nexit 1"));

                let (code, stdout, stderr) = stubs.run(
                    script,
                    &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", if_not)],
                );

                assert_ne!(code, 0, "{script} {if_not}: {stdout}");
                assert!(stderr.contains(error), "{script} {if_not}: {stderr}");
                assert_eq!(stubs.calls(), [INSPECT_APP], "{script} {if_not}");
            }
        }
        for (script, if_not) in [
            (CONTAINER_UNPAUSE, "not-paused"),
            (CONTAINER_KILL, "not-running"),
        ] {
            let stubs = Stubs::new();
            stubs.tool("bin/docker", &format!("echo '{error}' >&2\nexit 1"));

            let (code, stdout, stderr) = stubs.run(
                script,
                &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", if_not)],
            );

            assert_ne!(code, 0, "{script} {if_not}: {stdout}");
            assert!(stderr.contains(error), "{script} {if_not}: {stderr}");
            assert_eq!(stubs.calls(), [INSPECT_APP], "{script} {if_not}");
        }
    }
}

#[test]
fn if_not_fails_on_an_error_of_the_runtime_and_by_default_asks_nothing_first() {
    for (script, _, call, _) in IF_NOT_ACTIONS {
        let stubs = Stubs::new();
        stubs.tool(
            "bin/docker",
            "if [ \"$1\" = inspect ]; then echo 'Cannot connect to the Docker daemon' >&2; exit 1; fi",
        );

        let broken = stubs.run(
            script,
            &[
                ("TUMULT_CONTAINER_ID", "app"),
                ("TUMULT_IF_NOT", "ok-or-absent"),
            ],
        );
        let plain = stubs.run(script, &[("TUMULT_CONTAINER_ID", "app")]);
        let wrong = stubs.run(
            script,
            &[("TUMULT_CONTAINER_ID", "app"), ("TUMULT_IF_NOT", "always")],
        );

        assert_ne!(broken.0, 0, "{script}");
        assert!(
            broken.2.contains("Cannot connect to the Docker daemon"),
            "{script}: {}",
            broken.2
        );
        assert_eq!(plain.0, 0, "{script}: {}", plain.2);
        assert_ne!(wrong.0, 0, "{script}");
        assert!(
            wrong.2.contains("TUMULT_IF_NOT must be one of"),
            "{}",
            wrong.2
        );
        assert_eq!(stubs.calls(), [INSPECT_APP, call], "{script}");
    }
}

// ── tumult-db-postgres: ready, version, named questions, a container ──

const POSTGRES_READY: &str = "tumult-db-postgres/probes/ready.sh";
const POSTGRES_VERSION: &str = "tumult-db-postgres/probes/server-version.sh";
const POSTGRES_QUESTION: &str = "tumult-db-postgres/probes/query-scalar.sh";
const POSTGRES_RESTART_IF_DOWN: &str = "tumult-db-postgres/actions/restart-if-down.sh";

/// The values of a step that reaches the server inside the container `db`
/// as the user `demo`, in the database `orders`.
const IN_CONTAINER: [(&str, &str); 3] = [
    ("TUMULT_CONTAINER_ID", "db"),
    ("TUMULT_PG_USER", "demo"),
    ("TUMULT_PG_DATABASE", "orders"),
];

#[test]
fn postgres_ready_asks_pg_isready_over_the_network_and_passes_its_line_on() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/pg_isready",
        "echo 'localhost:5432 - accepting connections'",
    );

    let (code, stdout, stderr) = stubs.run(POSTGRES_READY, &[]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        ["pg_isready -h localhost -p 5432 -U postgres -d postgres"]
    );
    assert_eq!(stdout, "localhost:5432 - accepting connections\n");
}

#[test]
fn postgres_ready_asks_inside_the_container_and_fails_with_pg_isready() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/docker",
        "echo '/var/run/postgresql:5432 - no response'; exit 2",
    );

    let (code, stdout, _) = stubs.run(POSTGRES_READY, &IN_CONTAINER);

    assert_eq!(code, 2, "the status of pg_isready");
    assert_eq!(
        stubs.calls(),
        ["docker exec db pg_isready -U demo -d orders"]
    );
    assert_eq!(stdout, "/var/run/postgresql:5432 - no response\n");
}

#[test]
fn postgres_version_reads_select_version_over_the_network_and_in_a_container() {
    let stubs = Stubs::new();
    stubs.tool("bin/psql", "echo 'PostgreSQL 16.4 on x86_64'");
    stubs.tool("bin/podman", "echo 'PostgreSQL 16.4 on x86_64'");

    let network = stubs.run(POSTGRES_VERSION, &[]);
    let mut env = IN_CONTAINER.to_vec();
    env.push(("TUMULT_RUNTIME", "podman"));
    let container = stubs.run(POSTGRES_VERSION, &env);

    assert_eq!(network.0, 0, "{}", network.2);
    assert_eq!(container.0, 0, "{}", container.2);
    assert_eq!(network.1, "PostgreSQL 16.4 on x86_64\n");
    assert_eq!(
        stubs.calls(),
        [
            "psql -h localhost -p 5432 -U postgres -d postgres -t -A -c SELECT version();",
            "podman exec db psql -U demo -d orders -t -A -c SELECT version();"
        ]
    );
}

#[test]
fn postgres_question_asks_each_named_question_and_nothing_else() {
    for (question, sql, extra) in [
        ("select-one", "SELECT 1;", None),
        (
            "connection-count",
            "SELECT count(*) FROM pg_stat_activity;",
            None,
        ),
        ("in-recovery", "SELECT pg_is_in_recovery();", None),
        (
            "row-count",
            "SELECT count(*) FROM shop.orders;",
            Some("shop.orders"),
        ),
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/docker", "echo 1");
        let mut env = IN_CONTAINER.to_vec();
        env.push(("TUMULT_QUESTION", question));
        if let Some(table) = extra {
            env.push(("TUMULT_PG_TABLE", table));
        }

        let (code, stdout, stderr) = stubs.run(POSTGRES_QUESTION, &env);

        assert_eq!(code, 0, "{question}: {stderr}");
        assert_eq!(stdout, "1\n", "{question}");
        assert_eq!(
            stubs.calls(),
            [format!(
                "docker exec db psql -U demo -d orders -t -A -c {sql}"
            )],
            "{question}"
        );
    }
}

#[test]
fn postgres_question_refuses_free_sql_a_table_out_of_place_and_another_question() {
    for (env, message) in [
        (
            vec![("TUMULT_QUESTION", "DROP TABLE orders")],
            "TUMULT_QUESTION must be one of",
        ),
        (
            vec![
                ("TUMULT_QUESTION", "row-count"),
                ("TUMULT_PG_TABLE", "orders; DROP TABLE orders"),
            ],
            "TUMULT_PG_TABLE contains invalid characters",
        ),
        (
            vec![("TUMULT_QUESTION", "row-count")],
            "TUMULT_PG_TABLE is required for row-count",
        ),
        (
            vec![
                ("TUMULT_QUESTION", "select-one"),
                ("TUMULT_PG_TABLE", "orders"),
            ],
            "TUMULT_PG_TABLE is for the question row-count only",
        ),
    ] {
        let stubs = Stubs::new();

        let (code, _, stderr) = stubs.run(POSTGRES_QUESTION, &env);

        assert_ne!(code, 0, "{env:?}");
        assert!(stderr.contains(message), "{env:?}: {stderr}");
        assert!(stubs.calls().is_empty(), "{env:?}: {:?}", stubs.calls());
    }
}

#[test]
fn postgres_row_count_refuses_a_table_of_the_system_catalog() {
    for table in [
        "pg_authid",
        "PG_Shadow",
        "pg_catalog.pg_user",
        "information_schema.tables",
        "INFORMATION_SCHEMA.columns",
    ] {
        let stubs = Stubs::new();
        let mut env = IN_CONTAINER.to_vec();
        env.extend([("TUMULT_QUESTION", "row-count"), ("TUMULT_PG_TABLE", table)]);

        let (code, _, stderr) = stubs.run(POSTGRES_QUESTION, &env);

        assert_ne!(code, 0, "{table}");
        assert!(
            stderr.contains("names a table of the system catalog"),
            "{table}: {stderr}"
        );
        assert!(stubs.calls().is_empty(), "{table}");
    }
}

#[test]
fn postgres_checks_its_host_and_user_itself_before_any_program_runs() {
    for (given, value, message) in [
        (
            "TUMULT_PG_HOST",
            "-oProxyCommand=x",
            "TUMULT_PG_HOST must be a host name",
        ),
        (
            "TUMULT_PG_HOST",
            "db host",
            "TUMULT_PG_HOST must be a host name",
        ),
        (
            "TUMULT_PG_USER",
            "-W",
            "TUMULT_PG_USER contains invalid characters",
        ),
        (
            "TUMULT_PG_USER",
            "a;b",
            "TUMULT_PG_USER contains invalid characters",
        ),
        ("TUMULT_PG_PORT", "54x", "TUMULT_PG_PORT"),
    ] {
        for script in [POSTGRES_READY, POSTGRES_VERSION, POSTGRES_KILL_CONNECTIONS] {
            let stubs = Stubs::new();
            stubs.tool("bin/psql", "echo 1");
            stubs.tool("bin/pg_isready", "echo ok");

            let (code, _, stderr) =
                stubs.run(script, &[(given, value), ("TUMULT_PG_DATABASE", "orders")]);

            assert_ne!(code, 0, "{script} {given}={value}");
            assert!(stderr.contains(message), "{script} {given}: {stderr}");
            assert!(stubs.calls().is_empty(), "{script} {given}");
        }
    }
}

#[test]
fn postgres_in_a_container_takes_no_host_port_or_password() {
    for given in ["TUMULT_PG_HOST", "TUMULT_PG_PORT", "TUMULT_PG_PASSWORD"] {
        for script in [POSTGRES_READY, POSTGRES_VERSION, POSTGRES_KILL_CONNECTIONS] {
            let stubs = Stubs::new();
            let mut env = IN_CONTAINER.to_vec();
            env.push((given, "5433"));

            let (code, _, stderr) = stubs.run(script, &env);

            assert_ne!(code, 0, "{script} {given}");
            assert!(
                stderr.contains("it takes no pg_host, pg_port or pg_password"),
                "{script} {given}: {stderr}"
            );
            assert!(stubs.calls().is_empty(), "{script} {given}");
        }
    }
}

#[test]
fn postgres_kill_connections_ends_the_idle_connections_only_when_asked_inside_a_container() {
    let stubs = Stubs::new();
    stubs.tool("bin/docker", "printf ' t\\n t\\n'");
    let mut env = IN_CONTAINER.to_vec();
    env.push(("TUMULT_ONLY_IDLE", "true"));

    let (code, stdout, stderr) = stubs.run(POSTGRES_KILL_CONNECTIONS, &env);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "terminated 2 connections to orders\n");
    assert_eq!(
        stubs.calls(),
        [
            "docker exec db psql -U demo -d postgres -t -c SELECT pg_terminate_backend(pid) \
          FROM pg_stat_activity WHERE datname = $$orders$$ AND pid <> pg_backend_pid() \
          AND state = 'idle';"
        ]
    );
}

#[test]
fn postgres_restart_if_down_does_nothing_while_the_server_answers() {
    let stubs = Stubs::new();
    stubs.tool("bin/docker", "echo 1");

    let (code, stdout, stderr) = stubs.run(POSTGRES_RESTART_IF_DOWN, &IN_CONTAINER);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stubs.calls(),
        ["docker exec db psql -U demo -d orders -c SELECT 1;"]
    );
    assert!(
        stdout.ends_with("the server in db answers; nothing to do\n"),
        "{stdout}"
    );
}

#[test]
fn postgres_restart_if_down_restarts_the_container_when_the_query_fails() {
    for (restart, status) in [("echo db", 0), ("exit 1", 1)] {
        let stubs = Stubs::new();
        stubs.tool(
            "bin/docker",
            &format!("if [ \"$1\" = exec ]; then exit 2; fi\n{restart}"),
        );

        let (code, _, stderr) = stubs.run(POSTGRES_RESTART_IF_DOWN, &IN_CONTAINER);

        assert_eq!(code, status, "{restart}: {stderr}");
        assert_eq!(
            stubs.calls(),
            [
                "docker exec db psql -U demo -d orders -c SELECT 1;",
                "docker restart db"
            ]
        );
    }
}

// ── tumult-db-redis: keys a test owns, a test database, a container ──

const REDIS_PING: &str = "tumult-db-redis/probes/redis-ping.sh";
const REDIS_SET: &str = "tumult-db-redis/actions/set-key.sh";
const REDIS_DELETE: &str = "tumult-db-redis/actions/delete-key.sh";
const REDIS_FLUSH_DB: &str = "tumult-db-redis/actions/flush-db.sh";
const REDIS_GET: &str = "tumult-db-redis/probes/get-key.sh";
const REDIS_EXISTS: &str = "tumult-db-redis/probes/key-exists.sh";
const REDIS_DBSIZE: &str = "tumult-db-redis/probes/dbsize.sh";

#[test]
fn redis_ping_runs_redis_cli_inside_the_container_as_the_old_steps_did() {
    let stubs = Stubs::new();
    stubs.tool("bin/docker", "echo PONG");

    let (code, stdout, stderr) =
        stubs.run(REDIS_PING, &[("TUMULT_CONTAINER_ID", "docker-redis-1")]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "PONG\n");
    assert_eq!(stubs.calls(), ["docker exec docker-redis-1 redis-cli PING"]);
}

#[test]
fn redis_key_functions_send_their_one_command_on_the_named_database() {
    for (script, env, call) in [
        (
            REDIS_SET,
            vec![
                ("TUMULT_KEY", "tumult:test"),
                ("TUMULT_VALUE", "chaos-was-here"),
            ],
            "SET tumult:test chaos-was-here",
        ),
        (
            REDIS_DELETE,
            vec![("TUMULT_KEY", "tumult:test")],
            "DEL tumult:test",
        ),
        (
            REDIS_GET,
            vec![("TUMULT_KEY", "tumult:orders:1")],
            "GET tumult:orders:1",
        ),
        (
            REDIS_EXISTS,
            vec![("TUMULT_KEY", "tumult:orders:1")],
            "EXISTS tumult:orders:1",
        ),
        (REDIS_DBSIZE, vec![], "DBSIZE"),
    ] {
        let stubs = Stubs::new();
        stubs.tool("bin/docker", "echo OK");
        stubs.tool("bin/redis-cli", "echo OK");
        let mut in_container = env.clone();
        in_container.extend([("TUMULT_CONTAINER_ID", "cache"), ("TUMULT_REDIS_DB", "2")]);

        let network = stubs.run(script, &env);
        let container = stubs.run(script, &in_container);

        assert_eq!(network.0, 0, "{script}: {}", network.2);
        assert_eq!(container.0, 0, "{script}: {}", container.2);
        assert_eq!(container.1, "OK\n", "{script}");
        assert_eq!(
            stubs.calls(),
            [
                format!("redis-cli -h localhost -p 6379 {call}"),
                format!("docker exec cache redis-cli -n 2 {call}")
            ],
            "{script}"
        );
    }
}

#[test]
fn redis_set_get_exists_and_delete_touch_only_a_key_that_starts_with_tumult() {
    for (script, key, message) in [
        (REDIS_SET, "cache:warm", "must start with tumult:"),
        (REDIS_DELETE, "session:1", "must start with tumult:"),
        (REDIS_GET, "orders:1", "must start with tumult:"),
        (REDIS_EXISTS, "orders:1", "must start with tumult:"),
        (REDIS_DELETE, "tumult:*", "contains invalid characters"),
        (REDIS_GET, "-a", "must start with tumult:"),
        (REDIS_GET, "tumult:a b", "contains invalid characters"),
    ] {
        let stubs = Stubs::new();

        let (code, _, stderr) = stubs.run(script, &[("TUMULT_KEY", key), ("TUMULT_VALUE", "1")]);

        assert_ne!(code, 0, "{script} {key}");
        assert!(stderr.contains(message), "{script} {key}: {stderr}");
        assert!(stubs.calls().is_empty(), "{script} {key}");
    }
    let stubs = Stubs::new();
    let (code, _, stderr) = stubs.run(
        REDIS_SET,
        &[("TUMULT_KEY", "tumult:a"), ("TUMULT_VALUE", "a;b")],
    );
    assert_ne!(code, 0);
    assert!(
        stderr.contains("TUMULT_VALUE contains invalid characters"),
        "{stderr}"
    );
    assert!(stubs.calls().is_empty());
}

#[test]
fn redis_flush_db_flushes_a_numbered_test_database_only_with_confirm() {
    let stubs = Stubs::new();
    stubs.tool("bin/redis-cli", "echo OK");

    let flushed = stubs.run(
        REDIS_FLUSH_DB,
        &[("TUMULT_REDIS_DB", "3"), ("TUMULT_CONFIRM", "true")],
    );

    assert_eq!(flushed.0, 0, "{}", flushed.2);
    assert_eq!(flushed.1, "OK\n");
    assert_eq!(
        stubs.calls(),
        ["redis-cli -h localhost -p 6379 -n 3 FLUSHDB"]
    );
    for (env, message) in [
        (
            vec![("TUMULT_REDIS_DB", "0"), ("TUMULT_CONFIRM", "true")],
            "never flushes database 0",
        ),
        (
            vec![("TUMULT_CONFIRM", "true")],
            "TUMULT_REDIS_DB is required",
        ),
        (vec![("TUMULT_REDIS_DB", "3")], "give confirm true"),
        (
            vec![("TUMULT_REDIS_DB", "3"), ("TUMULT_CONFIRM", "yes")],
            "give confirm true",
        ),
    ] {
        let refused = Stubs::new();

        let (code, _, stderr) = refused.run(REDIS_FLUSH_DB, &env);

        assert_ne!(code, 0, "{env:?}");
        assert!(stderr.contains(message), "{env:?}: {stderr}");
        assert!(refused.calls().is_empty(), "{env:?}");
    }
}

#[test]
fn redis_in_a_container_takes_no_host_port_or_password() {
    for given in [
        "TUMULT_REDIS_HOST",
        "TUMULT_REDIS_PORT",
        "TUMULT_REDIS_AUTH",
    ] {
        let stubs = Stubs::new();

        let (code, _, stderr) = stubs.run(
            REDIS_PING,
            &[("TUMULT_CONTAINER_ID", "cache"), (given, "6380")],
        );

        assert_ne!(code, 0, "{given}");
        assert!(
            stderr.contains("it takes no redis_host, redis_port or redis_auth"),
            "{given}: {stderr}"
        );
        assert!(stubs.calls().is_empty(), "{given}");
    }
}

// ── tumult-kafka: topics, and the tools inside a container ──

const KAFKA_TOPIC_EXISTS: &str = "tumult-kafka/probes/topic-exists.sh";
const KAFKA_WAIT_TOPIC: &str = "tumult-kafka/probes/wait-topic.sh";
const KAFKA_CREATE_TOPIC: &str = "tumult-kafka/actions/create-topic.sh";

const LIST_TOPICS: &str = "kafka-topics --bootstrap-server localhost:9092 --list";

#[test]
fn broker_count_runs_the_tool_of_the_kafka_image_inside_the_container() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/docker",
        "echo 'localhost:9092 (id: 1 rack: null) -> ('",
    );

    let (code, stdout, stderr) =
        stubs.run(BROKER_COUNT, &[("TUMULT_CONTAINER_ID", "docker-kafka-1")]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "1\n");
    assert_eq!(
        stubs.calls(),
        [
            "docker exec docker-kafka-1 /opt/kafka/bin/kafka-broker-api-versions.sh \
          --bootstrap-server localhost:9092"
        ]
    );
}

#[test]
fn topic_exists_reads_the_list_of_topics_whole_names_only() {
    for (topic, answer) in [("orders", "true"), ("order", "false"), ("o.ders", "false")] {
        let stubs = Stubs::new();
        stubs.tool("bin/kafka-topics", "printf 'orders\\npayments\\n'");

        let (code, stdout, stderr) = stubs.run(KAFKA_TOPIC_EXISTS, &[("TUMULT_TOPIC", topic)]);

        assert_eq!(code, 0, "{topic}: {stderr}");
        assert_eq!(stdout, format!("{answer}\n"), "{topic}");
        assert_eq!(stubs.calls(), [LIST_TOPICS]);
    }
    let stubs = Stubs::new();
    stubs.tool("bin/kafka-topics", &kafka_down());
    let run = stubs.run(KAFKA_TOPIC_EXISTS, &[("TUMULT_TOPIC", "orders")]);
    assert_failed_with(&run, KAFKA_DOWN);
}

#[test]
fn wait_topic_asks_until_the_topic_is_there_and_fails_at_its_deadline_of_wall_clock_time() {
    // A clock that moves 10 seconds at each reading: the deadline counts
    // the time the queries take, not the questions.
    let clock = |stubs: &Stubs| {
        let read = stubs.path("clock");
        stubs.tool(
            "bin/date",
            &format!(
                "n=$(cat '{0}' 2>/dev/null || echo 0); echo $((n+1)) > '{0}'; echo $((1000 + n*10))",
                read.display()
            ),
        );
        stubs.tool("bin/sleep", "exit 0");
    };
    let found_stubs = Stubs::new();
    clock(&found_stubs);
    let count = found_stubs.path("asked");
    found_stubs.tool(
        "bin/kafka-topics",
        &format!(
            "n=$(cat '{0}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{0}'\n\
             [ $n -ge 2 ] && echo orders; exit 0",
            count.display()
        ),
    );
    let missing_stubs = Stubs::new();
    clock(&missing_stubs);
    missing_stubs.tool("bin/kafka-topics", "exit 0");

    let found = found_stubs.run(KAFKA_WAIT_TOPIC, &[("TUMULT_TOPIC", "orders")]);
    let missing = missing_stubs.run(
        KAFKA_WAIT_TOPIC,
        &[("TUMULT_TOPIC", "payments"), ("TUMULT_DEADLINE_S", "30")],
    );

    assert_eq!(found.0, 0, "{}", found.2);
    assert_eq!(found.1, "true\n");
    assert_eq!(
        found_stubs.calls(),
        ["date +%s", LIST_TOPICS, "date +%s", "sleep 1", LIST_TOPICS]
    );
    assert_ne!(missing.0, 0);
    assert!(
        missing
            .2
            .contains("topic payments does not exist after 30 seconds"),
        "{}",
        missing.2
    );
    assert_eq!(
        missing_stubs.calls(),
        [
            "date +%s",
            LIST_TOPICS,
            "date +%s",
            "sleep 1",
            LIST_TOPICS,
            "date +%s",
            "sleep 1",
            LIST_TOPICS,
            "date +%s"
        ]
    );
}

#[test]
fn create_topic_creates_only_a_topic_whose_name_says_a_test_owns_it() {
    let stubs = Stubs::new();
    stubs.tool("bin/docker", "echo 'Created topic tumult-orders.'");

    let (code, stdout, stderr) = stubs.run(
        KAFKA_CREATE_TOPIC,
        &[
            ("TUMULT_TOPIC", "tumult-orders"),
            ("TUMULT_PARTITIONS", "3"),
            ("TUMULT_CONTAINER_ID", "docker-kafka-1"),
        ],
    );

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "Created topic tumult-orders.\n");
    assert_eq!(
        stubs.calls(),
        [
            "docker exec docker-kafka-1 /opt/kafka/bin/kafka-topics.sh --bootstrap-server \
          localhost:9092 --create --if-not-exists --topic tumult-orders --partitions 3 \
          --replication-factor 1"
        ]
    );
    for topic in [
        "orders",
        "tumultorders",
        "tumult-",
        "tumult-a;b",
        "-tumult-a",
    ] {
        let refused = Stubs::new();

        let (code, _, stderr) = refused.run(KAFKA_CREATE_TOPIC, &[("TUMULT_TOPIC", topic)]);

        assert_ne!(code, 0, "{topic}");
        assert!(stderr.contains("TUMULT_TOPIC"), "{topic}: {stderr}");
        assert!(refused.calls().is_empty(), "{topic}");
    }
}

// ── tumult-network host-lookup and tumult-stress spawn-latency ──

const HOST_LOOKUP: &str = "tumult-network/probes/host-lookup.sh";
const SPAWN_LATENCY: &str = "tumult-stress/probes/spawn-latency.sh";

#[test]
fn host_lookup_prints_the_first_address_getent_gives_and_fails_when_none() {
    let stubs = Stubs::new();
    stubs.tool(
        "bin/getent",
        "[ \"$2\" = shop.test ] || exit 2\nprintf '127.0.0.1       shop.test\\n10.0.0.2 shop.test\\n'",
    );

    let found = stubs.run(HOST_LOOKUP, &[("TUMULT_TARGET_HOST", "shop.test")]);
    let missing = stubs.run(HOST_LOOKUP, &[("TUMULT_TARGET_HOST", "nowhere.test")]);

    assert_eq!(found.0, 0, "{}", found.2);
    assert_eq!(found.1, "127.0.0.1\n");
    assert_eq!(missing.0, 2);
    assert_eq!(missing.1, "");
    assert!(
        missing.2.contains("nowhere.test does not resolve"),
        "{}",
        missing.2
    );
    assert_eq!(
        stubs.calls(),
        ["getent hosts shop.test", "getent hosts nowhere.test"]
    );
}

#[test]
fn spawn_latency_prints_the_milliseconds_a_shell_took_to_start() {
    let stubs = Stubs::new();
    let count = stubs.path("dates");
    stubs.tool(
        "bin/date",
        &format!(
            "n=$(cat '{0}' 2>/dev/null || echo 0); echo $((n+1)) > '{0}'\n\
             [ $n = 0 ] && echo 1700000000000000000 || echo 1700000000003900000",
            count.display()
        ),
    );

    let (code, stdout, stderr) = stubs.run(SPAWN_LATENCY, &[]);

    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "3\n");
    assert_eq!(stubs.calls(), ["date +%s%N", "date +%s%N"]);
}

// ── Each target argument reaches a program ───────────────────────────────

/// The tools of the machine a script needs to run at all, linked into the
/// path of the run. Every other program a function declares is a stand-in
/// that records what it got, but `uname`: it says Linux on each machine, as
/// the scripts of `tc` and `iptables` refuse to act on any other system.
const BASIC_TOOLS: [&str; 21] = [
    "sh", "cat", "dirname", "basename", "grep", "sed", "awk", "tr", "head", "tail", "cut", "date",
    "mktemp", "rm", "rmdir", "mkdir", "touch", "sleep", "wc", "sort", "env",
];

/// The target arguments this test does not try, each with why. A function
/// whose target arguments are all here never runs.
const NOT_TRIED: [(&str, &str, &str, &str); 3] = [
    (
        "tumult-network",
        "block-dns",
        "dns_domain",
        "written into the hosts file of the machine, which a test never changes",
    ),
    (
        "tumult-network",
        "redirect-dns",
        "dns_domain",
        "written into the hosts file of the machine, which a test never changes",
    ),
    (
        "tumult-network",
        "redirect-dns",
        "dns_redirect",
        "written into the hosts file of the machine, which a test never changes",
    ),
];

/// What a stand-in answers for one function, where the script needs an
/// answer to go on to the program that gets the target.
const ANSWERS: [(&str, &str, &str, &str); 2] = [
    (
        "tumult-db-postgres",
        "stop-primary",
        "psql",
        // The server is a primary, so the action stops it.
        "echo f",
    ),
    (
        "tumult-kafka",
        "partition-broker",
        "ip",
        // The broker address is an address of this machine.
        "echo '2: eth0    inet 10.77.0.9/24 scope global eth0'",
    ),
];

/// A value that a required argument takes, for an argument that is not a
/// target; the script takes its own default for the others. A path names
/// `out.file`, which the run has in its working dir.
fn fitting_value(argument: &tumult_plugin::manifest::ScriptArgument) -> Option<String> {
    use tumult_plugin::manifest::ArgumentType;
    // `pg_database` is needed unless `all`, which the manifest cannot say.
    let needed = argument.required || argument.name == "pg_database";
    if !needed || argument.default.is_some() {
        return None;
    }
    Some(match argument.kind {
        ArgumentType::Integer | ArgumentType::Number => {
            argument.min.unwrap_or(1).max(1).to_string()
        }
        ArgumentType::Duration => "1".into(),
        // A function that asks for a yes, such as flush-db, gets it.
        ArgumentType::Boolean => "true".into(),
        ArgumentType::Choice => argument.values[0].clone(),
        ArgumentType::Path => "out.file".into(),
        ArgumentType::Text => match argument.name.as_str() {
            "key" => "tumult:sentinel".into(),
            "topic" => "tumult-sentinel".into(),
            "k6_script" => "out.file".into(),
            _ => "app".into(),
        },
    })
}

/// The sentinel of the target argument number `n` of kind `kind`, and the
/// texts of it that programs get: each address of a list.
fn sentinel(kind: tumult_plugin::manifest::TargetKind, n: usize) -> (String, Vec<String>) {
    use tumult_plugin::manifest::TargetKind;
    match kind {
        TargetKind::Host => (
            format!("sentinel{n}.test"),
            vec![format!("sentinel{n}.test")],
        ),
        TargetKind::HostPort => (
            format!("sentinel{n}.test:9092"),
            vec![format!("sentinel{n}.test")],
        ),
        TargetKind::Address => (format!("10.77.{n}.9"), vec![format!("10.77.{n}.9")]),
        TargetKind::AddressList => (
            format!("10.77.{n}.9,10.77.{n}.10"),
            vec![format!("10.77.{n}.9"), format!("10.77.{n}.10")],
        ),
        TargetKind::Container => (format!("sentinel{n}-box"), vec![format!("sentinel{n}-box")]),
        TargetKind::Url => (
            format!("http://sentinel{n}.test:8080/"),
            vec![format!("sentinel{n}.test")],
        ),
        TargetKind::Namespace => (format!("sentinel{n}"), vec![format!("sentinel{n}")]),
    }
}

/// The sentinel of the port argument number `n`: a port no default is.
fn port_sentinel(n: usize) -> String {
    format!("{}", 47_100 + n)
}

/// Run the script of `function` of `plugin` with `env`, with stand-ins for
/// the programs it declares. What the stand-ins got (their arguments, their
/// input and their environment but the `TUMULT_*` values), and apart from
/// it what the script wrote on stderr, which no program got.
fn what_programs_got(
    plugin: &str,
    function: &str,
    script: &std::path::Path,
    programs: &[String],
    env: &[(String, String)],
) -> (String, String) {
    let dir = tempfile::tempdir().expect("temp dir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("bin");
    let got = dir.path().join("got");
    std::fs::write(dir.path().join("out.file"), "").expect("out.file");
    for name in BASIC_TOOLS {
        let _ = std::os::unix::fs::symlink(tool_of_the_machine(name), bin.join(name));
    }
    tumult_test_utils::fake_bin(&bin, "uname", "echo Linux");
    // `iptables -C` finds no rule: a rollback removes each copy it finds.
    let record = format!(
        "{{ printf 'ARGV %s\\n' \"$0 $*\"; env | grep -v '^TUMULT_'; printf 'STDIN\\n'; cat; \
         printf '\\n'; }} >> '{}'\n[ \"$1\" != -C ]",
        got.display()
    );
    for program in programs {
        for name in program.trim_end_matches('?').split('|') {
            if name != "uname" && !BASIC_TOOLS.contains(&name) {
                let answer = ANSWERS
                    .iter()
                    .find(|(p, f, n, _)| *p == plugin && *f == function && *n == name)
                    .map_or("", |answer| answer.3);
                let _ = std::fs::remove_file(bin.join(name));
                tumult_test_utils::fake_bin(&bin, name, &format!("{answer}\n{record}"));
            }
        }
    }
    // The run ends when the script and every program it started, in the
    // background too, have closed its output: reading both pipes to their
    // end waits on that. The whole process group of a run that hangs is
    // ended after ten seconds, without `timeout`, which macOS does not have.
    let script = Command::new(tool_of_the_machine("sh"))
        .process_group(0)
        .arg(plugin_path(&format!("{plugin}/{}", script.display())))
        .current_dir(dir.path())
        .env_clear()
        .env("PATH", &bin)
        .env("HOME", dir.path())
        .env("TMPDIR", dir.path())
        .env("TUMULT_RUN_DIR", dir.path())
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run sh");
    let group = libc::pid_t::try_from(script.id()).expect("a pid");
    let (over, is_over) = std::sync::mpsc::channel::<()>();
    let watch = std::thread::spawn(move || {
        let waited = is_over.recv_timeout(std::time::Duration::from_secs(10));
        if waited == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            // SAFETY: the group of the script, whose leader nobody waited
            // for yet, so its number is not given again.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
    });
    let run = script.wait_with_output().expect("the output of sh");
    drop(over);
    watch.join().expect("the watch of the run");
    (
        std::fs::read_to_string(&got).unwrap_or_default(),
        String::from_utf8_lossy(&run.stderr).into_owned(),
    )
}

/// Every target argument of every bundled function, each address of a
/// list and each port argument reaches a program: its value is in the
/// arguments, the input or the environment of a program the script starts.
/// What the script itself writes, such as a message on stderr, does not
/// count. An argument that names a target but reaches nothing would look
/// like a target the policy judges while the function acts on something
/// else.
#[test]
fn every_target_argument_of_a_bundled_function_reaches_a_program() {
    let mut missed = Vec::new();
    let mut tried = 0;
    let mut used = [false; NOT_TRIED.len()];
    let folders = std::fs::read_dir(ws().join("plugins")).expect("plugins");
    for folder in folders {
        let folder = folder.expect("an entry").path();
        let manifest = folder.join("plugin.toon");
        if !manifest.is_file() {
            continue;
        }
        let manifest: tumult_plugin::manifest::ScriptPluginManifest =
            toon_format::decode_default(&std::fs::read_to_string(&manifest).expect("read"))
                .expect("a manifest");
        let functions = manifest
            .actions
            .iter()
            .map(|a| (&a.name, &a.script, &a.arguments, &a.programs))
            .chain(
                manifest
                    .probes
                    .iter()
                    .map(|p| (&p.name, &p.script, &p.arguments, &p.programs)),
            );
        for (function, script, arguments, programs) in functions {
            for (n, tried_argument) in arguments.iter().enumerate() {
                let port = tried_argument.port_of.is_some();
                if tried_argument.target.is_none() && !port {
                    continue;
                }
                let skipped = NOT_TRIED.iter().position(|(p, f, a, _)| {
                    *p == manifest.name && *f == function.as_str() && *a == tried_argument.name
                });
                if let Some(entry) = skipped {
                    used[entry] = true;
                    continue;
                }
                let seen = match tried_argument.target {
                    Some(kind) => sentinel(kind, n).1,
                    None => vec![port_sentinel(n)],
                };
                // The tried argument, each other required target and the
                // host of a tried port get their sentinels; an optional
                // target is left out, as one may exclude another, such as a
                // container and a host.
                let host_of_port = tried_argument.port_of.as_deref();
                let env: Vec<(String, String)> = arguments
                    .iter()
                    .enumerate()
                    .filter_map(|(m, a)| match a.target {
                        Some(kind)
                            if m == n || a.required || host_of_port == Some(a.name.as_str()) =>
                        {
                            Some((a.name.clone(), sentinel(kind, m).0))
                        }
                        Some(_) => None,
                        None if m == n => Some((a.name.clone(), port_sentinel(n))),
                        None => fitting_value(a).map(|v| (a.name.clone(), v)),
                    })
                    .map(|(name, v)| (format!("TUMULT_{}", name.to_uppercase()), v))
                    .collect();
                tried += 1;
                let (got, err) =
                    what_programs_got(&manifest.name, function, script, programs, &env);
                for value in seen.iter().filter(|value| !got.contains(value.as_str())) {
                    missed.push(format!(
                        "{}::{function} {}: no program got {value}\n{got}STDERR {err}",
                        manifest.name, tried_argument.name
                    ));
                }
            }
        }
    }
    assert!(tried > 40, "only {tried} target arguments were tried");
    for (entry, (plugin, function, argument, _)) in NOT_TRIED.iter().enumerate() {
        assert!(
            used[entry],
            "{plugin}::{function} has no target argument {argument}"
        );
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

// ── undo functions tell what they left ────────────────────────

const RESET_TC: &str = "tumult-network/actions/reset-tc.sh";
const PARTITION_HOST_ROLLBACK: &str = "tumult-network/actions/partition-host-rollback.sh";
const BLOCK_DNS_ROLLBACK: &str = "tumult-network/actions/block-dns-rollback.sh";
const REDIRECT_DNS_ROLLBACK: &str = "tumult-network/actions/redirect-dns-rollback.sh";

/// What `tc` and `iptables` say to a user without the rights.
const TC_DENIED: &str = "RTNETLINK answers: Operation not permitted";
const IPTABLES_DENIED: &str = "Permission denied (you must be root)";

/// A stand-in for `tc` with the rule of `add-latency` on the interface,
/// that answers a delete with `delete`. `rm "$RULE"` in it removes the rule.
fn tc_with_a_rule(delete: &str) -> Stubs {
    let stubs = Stubs::new();
    stubs.tool("bin/uname", "echo Linux");
    let rule = stubs.path("rule");
    std::fs::write(&rule, "").expect("the rule");
    stubs.tool(
        "bin/tc",
        &format!(
            "RULE='{}'\ncase \"$2\" in\n  show) if [ -e \"$RULE\" ]; then\n    echo 'qdisc netem \
             8001: root refcnt 2 limit 1000 delay 100ms  10ms'\n  else\n    echo 'qdisc noqueue \
             0: root refcnt 2'\n  fi ;;\n  del) {delete} ;;\nesac",
            rule.display()
        ),
    );
    stubs
}

/// The undo failed with `message`, and did not say that it is done.
fn assert_undo_failed(run: &(i32, String, String), message: &str) {
    let (code, stdout, stderr) = run;
    assert_ne!(*code, 0, "a fault may be left: {stdout}{stderr}");
    assert!(stderr.contains(message), "{stderr}");
    for done in ["cleared", "complete", "removed", "no redirect entries"] {
        assert!(!stdout.contains(done), "{stdout}");
    }
}

#[test]
fn reset_tc_removes_the_rule_and_looks_again() {
    let stubs = tc_with_a_rule("rm \"$RULE\"");

    let (code, stdout, stderr) = stubs.run(RESET_TC, &[("TUMULT_INTERFACE", "ens3")]);

    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("tc rules cleared on ens3"), "{stdout}");
    assert_eq!(
        stubs.calls(),
        [
            "uname -s",
            "tc qdisc show dev ens3",
            "tc qdisc del dev ens3 root",
            "tc qdisc show dev ens3"
        ]
    );
}

#[test]
fn reset_tc_succeeds_when_there_is_no_rule_to_remove() {
    let stubs = stubs_on(
        "Linux",
        "tc",
        "echo 'qdisc mq 0: root'\necho 'qdisc fq_codel 0: parent :1 limit 10240p'",
    );

    let (code, stdout, stderr) = stubs.run(RESET_TC, &[]);

    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(stubs.calls(), ["uname -s", "tc qdisc show dev eth0"]);
}

#[test]
fn reset_tc_fails_with_the_words_of_tc_when_the_rule_stays_or_can_not_be_read() {
    let denied = tc_with_a_rule(&format!("echo '{TC_DENIED}' >&2; exit 2"));
    assert_undo_failed(&denied.run(RESET_TC, &[]), TC_DENIED);

    let stays = tc_with_a_rule("exit 0");
    assert_undo_failed(&stays.run(RESET_TC, &[]), "8001: root");

    let unread = stubs_on(
        "Linux",
        "tc",
        "echo 'Cannot find device \"eth0\"' >&2\nexit 1",
    );
    assert_undo_failed(&unread.run(RESET_TC, &[]), "Cannot find device");
}

/// The answers of `iptables` that do not say whether a rule is there.
fn iptables_that_can_not_tell() -> [String; 2] {
    [4, 1].map(|code| format!("echo 'iptables: {IPTABLES_DENIED}' >&2\nexit {code}"))
}

/// The answer of `iptables -C` for a rule that is not there.
const NO_RULE: &str =
    "echo 'iptables: Bad rule (does a matching rule exist in that chain?).' >&2\nexit 1";

#[test]
fn partition_rollbacks_fail_when_iptables_can_not_tell_or_can_not_remove() {
    let host: &[(&str, &str)] = &[("TUMULT_TARGET_IP", "10.0.0.2")];
    for (script, env) in [
        (PARTITION_HOST_ROLLBACK, host),
        (PARTITION_BROKER_ROLLBACK, &PARTITION_ENV),
    ] {
        for answer in iptables_that_can_not_tell() {
            let stubs = stubs_on("Linux", "iptables", &answer);
            assert_undo_failed(&stubs.run(script, env), IPTABLES_DENIED);
        }
        let stays = format!("[ \"$1\" = -C ] && exit 0\necho '{IPTABLES_DENIED}' >&2\nexit 4");
        let stubs = stubs_on("Linux", "iptables", &stays);
        assert_undo_failed(&stubs.run(script, env), IPTABLES_DENIED);

        let stubs = stubs_on("Linux", "iptables", NO_RULE);
        let (code, stdout, stderr) = stubs.run(script, env);
        assert_eq!(code, 0, "{script}: {stdout}{stderr}");
    }
}

#[test]
fn partition_host_rollback_removes_each_copy_of_the_rules_of_its_direction() {
    let rule = |chain: &str| {
        held(&format!(
            "iptables -C {chain} 10.0.0.2 -j DROP -m comment --comment tumult-partition"
        ))
    };
    let (ingress, egress) = (rule("INPUT -s"), rule("OUTPUT -d"));
    // The fault was added twice.
    let there = [&ingress, &egress, &ingress, &egress].map(Clone::clone);
    for (direction, left) in [
        ("both", String::new()),
        ("ingress", egress.repeat(2)),
        ("egress", ingress.repeat(2)),
    ] {
        let stubs = stubs_on("Linux", "iptables", "exit 0");
        iptables_holding(&stubs, &there, "");

        let (code, stdout, stderr) = stubs.run(
            PARTITION_HOST_ROLLBACK,
            &[
                ("TUMULT_TARGET_IP", "10.0.0.2"),
                ("TUMULT_DIRECTION", direction),
            ],
        );

        assert_eq!(code, 0, "{stdout}{stderr}");
        assert_eq!(stubs.text("rules"), left, "{direction}");
    }
}

/// A rule that a delete does not remove is no reason to go on for good.
#[test]
fn partition_rollbacks_end_when_a_rule_stays_after_each_removal() {
    let host: &[(&str, &str)] = &[("TUMULT_TARGET_IP", "10.0.0.2")];
    for (script, env) in [
        (PARTITION_HOST_ROLLBACK, host),
        (PARTITION_BROKER_ROLLBACK, &PARTITION_ENV),
    ] {
        let stubs = stubs_on("Linux", "iptables", "exit 0");
        assert_undo_failed(&stubs.run(script, env), "still there after 100 removals");
    }
}

/// Stand-ins for a rollback that reads `/etc/hosts`: `grep` exits with
/// `found`, and `sed -i` and `rm` do nothing, so no test edits the file of
/// this machine.
fn hosts_stubs(found: i32) -> Stubs {
    let stubs = Stubs::new();
    stubs.tool("bin/uname", "echo Linux");
    stubs.tool(
        "bin/grep",
        &format!(
            "[ {found} -lt 2 ] || echo 'grep: /etc/hosts: Permission denied' >&2\nexit {found}"
        ),
    );
    let sed = tool_of_the_machine("sed");
    stubs.tool(
        "bin/sed",
        &format!(
            "case \"$1\" in -i*) exit 0 ;; esac\nexec '{}' \"$@\"",
            sed.display()
        ),
    );
    stubs.tool("bin/rm", "exit 0");
    stubs
}

#[test]
fn the_dns_rollbacks_fail_when_the_hosts_file_can_not_be_read() {
    for script in [BLOCK_DNS_ROLLBACK, REDIRECT_DNS_ROLLBACK] {
        let stubs = hosts_stubs(2);
        stubs.tool("bin/iptables", "exit 0");

        assert_undo_failed(&stubs.run(script, &[]), "/etc/hosts: Permission denied");
    }
}

#[test]
fn block_dns_rollback_removes_its_rules_on_any_port_and_no_other_rule() {
    let stubs = hosts_stubs(1);
    stubs.tool(
        "bin/iptables",
        "[ \"$1\" = -S ] || exit 0\ncat <<'EOF'
-P OUTPUT ACCEPT
-A OUTPUT -p tcp -m tcp --dport 443 -m comment --comment other -j DROP
-A OUTPUT -p udp -m udp --dport 5353 -m comment --comment tumult-dns-block -j DROP
-A OUTPUT -p tcp -m tcp --dport 53 -m comment --comment \"tumult-dns-block\" -j DROP
EOF",
    );

    let (code, stdout, stderr) = stubs.run(BLOCK_DNS_ROLLBACK, &[]);

    assert_eq!(code, 0, "{stdout}{stderr}");
    let calls: Vec<String> = stubs
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("iptables"))
        .collect();
    let removed = |proto: &str, port: u32| {
        format!(
            "iptables -D OUTPUT -p {proto} --dport {port} -j DROP -m comment --comment \
             tumult-dns-block"
        )
    };
    assert_eq!(
        calls,
        [
            "iptables -S OUTPUT".to_string(),
            removed("udp", 5353),
            removed("tcp", 53)
        ]
    );
}

#[test]
fn block_dns_rollback_fails_when_a_rule_stays_or_the_rules_can_not_be_read() {
    let denied = format!("echo '{IPTABLES_DENIED}' >&2\nexit 4");
    let stays = format!(
        "[ \"$1\" = -S ] || {{ {}; }}\necho '-A OUTPUT -p udp -m udp --dport 53 -m comment \
         --comment tumult-dns-block -j DROP'",
        denied.replace('\n', "; ")
    );
    for answer in [&denied, &stays] {
        let stubs = hosts_stubs(1);
        stubs.tool("bin/iptables", answer);
        assert_undo_failed(&stubs.run(BLOCK_DNS_ROLLBACK, &[]), IPTABLES_DENIED);
    }
}

/// The entry of one name goes, and nothing shows whether a rule is left.
#[test]
fn block_dns_rollback_of_one_name_fails_when_the_rules_can_not_be_read() {
    let stubs = hosts_stubs(0);
    stubs.tool(
        "bin/iptables",
        &format!("echo '{IPTABLES_DENIED}' >&2\nexit 4"),
    );

    let (code, stdout, stderr) = stubs.run(BLOCK_DNS_ROLLBACK, &[]);

    assert_eq!(code, 1, "{stdout}{stderr}");
    assert!(stderr.contains(IPTABLES_DENIED), "{stderr}");
    assert!(
        stdout.contains("removed from /etc/hosts") && !stdout.contains("complete"),
        "{stdout}"
    );
}
