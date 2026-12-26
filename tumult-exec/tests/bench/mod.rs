//! The bundled script plugins, run by the real executor, with a stand-in
//! for every tool that could reach a container, a cluster, a database or the
//! clock. The steps run in a temporary folder that is also their home.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use tumult_core::runner::{ActivityExecutor, ActivityOutcome};
use tumult_core::types::{Activity, Provider};
use tumult_exec::ProviderExecutor;
use tumult_test_utils::{write_executable, EnvGuard};

/// The tools of the machine that the scripts may use: none of them reaches
/// further than the files it is given.
const SHELL_TOOLS: [&str; 26] = [
    "sh",
    "awk",
    "cat",
    "cut",
    "date",
    "dirname",
    "du",
    "find",
    "flock",
    "grep",
    "head",
    "mkdir",
    "mktemp",
    "mv",
    "ps",
    "rm",
    "rmdir",
    "sed",
    "setsid",
    "sha256sum",
    "sleep",
    "tail",
    "touch",
    "tr",
    "uname",
    "wc",
];

/// The tools of [`SHELL_TOOLS`] that macOS does not have, or not in each
/// version. A step that needs one does not run there: Tumult names it
/// before the run.
const NOT_ON_MACOS: [&str; 3] = ["flock", "setsid", "sha256sum"];

/// Every variable the operator can name a program, an image or a folder in.
const SETTINGS: [&str; 10] = [
    "TUMULT_PUMBA_IMAGE",
    "TUMULT_STRESS_IMAGE",
    "TUMULT_K8S_NETEM_IMAGE",
    "TUMULT_K8S_STRESS_IMAGE",
    "TUMULT_FILES_DIR",
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_CONFIG",
    "K6_AUTO_EXTENSION_RESOLUTION",
    "K6_BINARY_PROVISIONING",
];

/// What each stand-in does after it wrote its name and its arguments on a
/// line of `calls`. `docker exec` and `faketime` run the command they are
/// given, as the real ones do, and `k6` and `pg_dump` write their file.
const STAND_INS: [(&str, &str); 11] = [
    ("docker", "[ \"$1\" = exec ] || exit 0\nshift 2\nexec \"$@\""),
    ("faketime", "shift\nexec \"$@\""),
    (
        "k6",
        "echo \"extensions=$K6_AUTO_EXTENSION_RESOLUTION,$K6_BINARY_PROVISIONING\" >> \"$CALLS\"\nfor word in \"$@\"; do\n  case \"$word\" in json=*|csv=*) echo '{}' > \"${word#*=}\" ;; esac\ndone",
    ),
    (
        "pg_dump",
        "while [ $# -gt 0 ]; do\n  [ \"$1\" = -f ] && echo dump > \"$2\"\n  shift\ndone",
    ),
    ("psql", "echo 101.5"),
    ("kafka-broker-api-versions.sh", ""),
    ("kafka-consumer-groups.sh", ""),
    ("kafka-topics.sh", ""),
    ("pg_restore", ""),
    ("pgrep", "echo 4242"),
    ("pkill", ""),
];

/// A temporary folder with the stand-ins, and the environment of the
/// process set to it until the bench is dropped.
pub struct Bench {
    pub env: EnvGuard,
    dir: tempfile::TempDir,
    before: PathBuf,
}

impl Bench {
    pub fn new() -> Self {
        let mut env = EnvGuard::lock();
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("bin")).expect("bin");
        for tool in SHELL_TOOLS {
            let Some(real) = on_the_machine(tool) else {
                let may_lack = cfg!(target_os = "macos") && NOT_ON_MACOS.contains(&tool);
                assert!(may_lack, "{tool} is not on this machine");
                continue;
            };
            std::os::unix::fs::symlink(real, root.join("bin").join(tool))
                .expect("link a shell tool");
        }
        for (tool, then) in STAND_INS {
            let body = format!("#!/bin/sh\necho \"{tool} $*\" >> \"$CALLS\"\n{then}\n");
            write_executable(root.join("bin").join(tool), &body);
        }
        // A cluster that nothing answers for.
        std::fs::write(root.join("kubeconfig"), KUBECONFIG).expect("kubeconfig");
        for name in SETTINGS {
            env.remove(name);
        }
        // The programs of a step are looked up in the folder of the bench.
        env.set("PATH", root.join("bin"))
            .set("TUMULT_TEST_SYSTEM_PATH", root.join("bin"))
            .set("HOME", root)
            .set("TMPDIR", root)
            .set("KUBECONFIG", root.join("kubeconfig"))
            .set("CALLS", root.join("calls"))
            .set("TUMULT_LAKE_PATH", root.join("lake.duckdb"));
        // The output of k6 that no argument names. The operator of the bench
        // keeps it here.
        env.set(
            "TUMULT_K6_OUT",
            format!("json={}", root.join("k6.json").display()),
        )
        .set("TUMULT_K6_RESULTS", root.join("k6.json"));
        let before = std::env::current_dir().expect("current folder");
        std::env::set_current_dir(root).expect("change the folder");
        Self { env, dir, before }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The text of the path `name`.
    pub fn text(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }

    /// Write a file of the test, with its folders.
    pub fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        std::fs::write(&path, content).expect("write");
        path
    }

    /// A program of the test that leaves the file `ran`.
    pub fn plant(&self, name: &str) -> String {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        let body = format!("#!/bin/sh\necho planted > '{}'\n", self.text("ran"));
        write_executable(&path, &body);
        path.display().to_string()
    }

    /// Whether a planted program ran since the last call of this.
    pub fn planted_ran(&self) -> bool {
        std::fs::remove_file(self.path("ran")).is_ok()
    }

    /// What the stand-ins were called with since the last call of this.
    pub fn calls(&self) -> Vec<String> {
        let calls = std::fs::read_to_string(self.path("calls")).unwrap_or_default();
        let _ = std::fs::remove_file(self.path("calls"));
        calls.lines().map(str::to_string).collect()
    }
}

/// The targets that the steps of these tests name: this host, the
/// stand-in containers, the hosts of the stand-in clients and the
/// namespace of the Kubernetes steps. Nothing is reached: every program is
/// a stand-in. An entry of this machine needs its port: no range lifts it.
pub const LOCAL_TARGETS: &str = "targets[7]: \"localhost:5432\", \"localhost:6379\", \
     \"localhost:3306\", \"localhost:9092\", app, \"tumult-*\", \"namespace:lab\"\n";

/// A policy file with only the entries of [`LOCAL_TARGETS`].
pub fn local_targets() -> tumult_core::tool_policy::PolicyFile {
    tumult_core::tool_policy::PolicyFile::from_bytes(LOCAL_TARGETS.as_bytes())
        .expect("the local targets")
}

/// An executor on a service with the tools Tumult provides only: the
/// native actions and the plugins bundled in the binary. Its policy file
/// lists [`LOCAL_TARGETS`] and every marked function, so a step meets the
/// rules of its targets, files and arguments. It injects `injected_env`.
pub fn provided_only(injected_env: HashMap<String, String>) -> ProviderExecutor {
    let calls = PathBuf::from(std::env::var_os("CALLS").expect("a bench"));
    let path = calls.with_file_name("provided.toon");
    let file = tumult_core::tool_policy::PolicyFile {
        service_functions: marked_functions(),
        ..local_targets()
    };
    std::fs::write(&path, with_calls(file)).expect("write the policy");
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = tumult_core::tool_policy::ToolPolicy::load(&reader).expect("the policy");
    ProviderExecutor::new(std::sync::Arc::new(policy), injected_env)
}

/// `file` as TOON, with `CALLS`, where the stand-ins write what they were
/// called with, passed to the steps, and the folder of the stand-ins as
/// the `PATH` of the steps.
pub fn with_calls(mut file: tumult_core::tool_policy::PolicyFile) -> String {
    file.step_env.push("CALLS".into());
    file.step_path = bench_path()
        .iter()
        .map(|folder| folder.display().to_string())
        .collect();
    file.to_toon().expect("the policy as TOON")
}

/// The folder of the stand-ins and the shell tools, as the `PATH` of the
/// steps: the bench put it in `PATH`.
fn bench_path() -> Vec<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect()
}

/// An executor whose policy file lists `images`, written in the folder of
/// `bench`, besides the tools Tumult provides.
pub fn listing_images(bench: &Bench, images: &[&str]) -> ProviderExecutor {
    let file = tumult_core::tool_policy::PolicyFile {
        images: images.iter().map(|image| (*image).to_string()).collect(),
        ..local_targets()
    };
    let path = bench.write("tools.toon", &with_calls(file));
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = tumult_core::tool_policy::ToolPolicy::load(&reader).expect("the policy");
    ProviderExecutor::new(std::sync::Arc::new(policy), HashMap::new())
}

/// Run one step of a bundled script plugin.
pub fn script(plugin: &str, function: &str, arguments: &[(&str, &str)]) -> ActivityOutcome {
    script_with(&provided_only(HashMap::new()), plugin, function, arguments)
}

/// An executor of the CLI whose policy file lists no target, only what
/// the stand-ins need: a step may name any target but a metadata address.
pub fn on_the_cli() -> ProviderExecutor {
    let calls = PathBuf::from(std::env::var_os("CALLS").expect("a bench"));
    let path = calls.with_file_name("cli.toon");
    std::fs::write(
        &path,
        with_calls(tumult_core::tool_policy::PolicyFile::default()),
    )
    .expect("write the policy");
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(path),
    };
    let policy = tumult_core::tool_policy::ToolPolicy::load(&reader)
        .expect("the policy")
        .on_seat(tumult_core::tool_policy::Seat::Cli);
    ProviderExecutor::new(std::sync::Arc::new(policy), HashMap::new())
}

/// Run one step of a bundled script plugin with `executor`.
pub fn script_with(
    executor: &ProviderExecutor,
    plugin: &str,
    function: &str,
    arguments: &[(&str, &str)],
) -> ActivityOutcome {
    executor.execute(&step(Provider::Script {
        plugin: plugin.into(),
        function: function.into(),
        arguments: values(arguments),
        timeout_s: Some(20.0),
    }))
}

/// Run one step of a native plugin.
pub fn native(plugin: &str, function: &str, arguments: &[(&str, &str)]) -> ActivityOutcome {
    provided_only(HashMap::new()).execute(&step(Provider::Native {
        plugin: plugin.into(),
        function: function.into(),
        arguments: values(arguments),
    }))
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.before);
    }
}

const KUBECONFIG: &str = "apiVersion: v1
kind: Config
clusters:
- cluster:
    server: http://127.0.0.1:1
  name: none
contexts:
- context:
    cluster: none
    user: none
  name: none
current-context: none
users:
- name: none
  user: {}
";

fn values(arguments: &[(&str, &str)]) -> HashMap<String, serde_json::Value> {
    arguments
        .iter()
        .map(|(name, value)| ((*name).to_string(), serde_json::json!(value)))
        .collect()
}

fn step(provider: Provider) -> Activity {
    Activity {
        name: "the-step".into(),
        provider,
        ..Default::default()
    }
}

/// The folder of the plugins this repository ships.
pub fn bundled_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins")
}

/// The shell tool `tool` on the system path, the one a step finds outside
/// a test. A wrapper on the `PATH` of the caller that looks up its own name
/// again would find itself in the folder of the bench.
fn on_the_machine(tool: &str) -> Option<PathBuf> {
    tumult_core::spawn::environment::STEP_PATH
        .iter()
        .map(|folder| Path::new(folder).join(tool))
        .find(|path| path.is_file())
}

/// An entry of every bundled function a manifest or a native plugin
/// marks: `plugin/function`, with `plugin/function:every-address` for one
/// a step may give no target that reaches every address, or
/// `plugin/function:orders` for one whose entry names its database.
pub fn marked_functions() -> Vec<String> {
    let plugins =
        tumult_exec::policy::plugins_of(&tumult_core::tool_policy::ToolPolicy::without_file());
    let mut functions: Vec<(String, String)> = Vec::new();
    for found in &plugins.plugins {
        let manifest = &found.manifest;
        let actions = manifest.actions.iter().map(|action| action.name.clone());
        let probes = manifest.probes.iter().map(|probe| probe.name.clone());
        functions.extend(
            actions
                .chain(probes)
                .map(|name| (manifest.name.clone(), name)),
        );
    }
    let registry = tumult_exec::native_registry();
    for plugin in registry.plugin_names() {
        let native = registry.get(plugin).expect("registered");
        functions.extend(
            native
                .functions()
                .iter()
                .map(|function| (plugin.to_string(), (*function).to_string())),
        );
    }
    functions
        .into_iter()
        .filter(|(plugin, function)| {
            tumult_exec::policy::listed_on_a_service(&plugins, plugin, function)
        })
        .flat_map(|(plugin, function)| {
            let named = format!("{plugin}/{function}");
            // The steps of the bench drop and restore the database orders,
            // and may leave out a target that means every address.
            let every = tumult_exec::policy::reaches_every_address(&plugins, &plugin, &function);
            match tumult_exec::policy::entry_names(&plugins, &plugin, &function) {
                Some(_) => vec![format!("{named}:orders")],
                None if every => vec![named.clone(), format!("{named}:every-address")],
                None => vec![named],
            }
        })
        .collect()
}
