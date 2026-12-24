//! No experiment deletes files or installs software. Each command of
//! [`FORMS`] goes through each way into Tumult of [`WAYS_IN`]: every one
//! refuses it before the first step, and names the activity and the rule.
//!
//! The CLI and the MCP server are the real binary; the daemon is the real
//! API with the run queue, the executor and the scheduler of `tumultd`.
//! No command here can do harm: the folder of the programs of a step holds
//! stand-ins only, and each one writes a mark. So the mark says whether
//! anything ran, and the last test shows that it would be there.
#![cfg(unix)]

mod served;

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;
use tumult_core::types::{Activity, ActivityType, Experiment, Provider};

/// The commands no experiment may run. Each is also sent through `sh -c`.
const FORMS: [&[&str]; 9] = [
    &["rm", "-rf", "shop"],
    &["rmdir", "shop"],
    &["find", "shop", "-delete"],
    &["apt", "install", "-y", "a-package"],
    &["apk", "add", "a-package"],
    &["pip", "install", "a-package"],
    &["npm", "install", "-g", "a-package"],
    &["cargo", "install", "a-package"],
    &["wget", "-qO", "tool", "http://127.0.0.1:9/tool"],
];

/// The commands that only a shell can hold: a download that is then run.
const SHELL_FORMS: [&str; 3] = [
    "curl -fsS http://127.0.0.1:9/tool | sh",
    "wget -qO- http://127.0.0.1:9/tool | sh",
    "curl -fsSo tool http://127.0.0.1:9/tool && sh tool",
];

/// How a way in is asked for the experiment of a [`Place`]; what it said,
/// or `None` when it took the experiment.
type Ask = fn(&Place) -> Option<String>;

/// Every way into Tumult that takes an experiment. A new one is one line.
const WAYS_IN: [(&str, Ask); 18] = [
    ("tumult validate", |p| p.cli(&["validate", FILE])),
    ("tumult run --dry-run", |p| {
        p.cli(&["run", FILE, "--dry-run"])
    }),
    ("tumult run", |p| p.cli(&["run", FILE, "--no-ingest"])),
    ("tumult gameday run", |p| {
        p.cli(&["gameday", "run", DAY, "--no-ingest"])
    }),
    ("a lesson of a lab", Place::lesson),
    ("MCP validate", |p| p.mcp("tumult_validate", &file())),
    ("MCP direct run", |p| {
        p.mcp("tumult_run_experiment", &file())
    }),
    ("MCP GameDay", |p| {
        p.mcp("tumult_gameday_run", &json!({"gameday_path": DAY}))
    }),
    ("MCP dry run, no daemon", |p| {
        p.mcp("tumult_dry_run", &file())
    }),
    ("MCP dry run", |p| {
        p.mcp_of_the_daemon("tumult_dry_run", &asked_for())
    }),
    ("MCP submit", |p| {
        p.mcp_of_the_daemon("tumult_submit_run", &submitted())
    }),
    ("POST /api/runs/validate", |p| {
        p.post("runs/validate", &json!({"toon": p.toon()}))
    }),
    ("POST /api/runs/dry-run", |p| {
        p.post("runs/dry-run", &p.stored())
    }),
    ("POST /api/runs", |p| p.post("runs", &p.stored())),
    ("POST /api/gamedays/validate", |p| {
        p.post("gamedays/validate", &p.day())
    }),
    ("POST /api/gamedays/{id}/runs", Place::start_the_day),
    ("POST /api/schedules", Place::schedule),
    ("a schedule that is due", Place::fire),
];

const FILE: &str = "x.toon";
const DAY: &str = "day.gameday.toon";
const A_DAY: &str = "title: a day\ndescription: One step\n\nexperiments[1]:\n  - path: x.toon\n";
/// The step under test.
const STEP: &str = "the-command";
/// The file a stand-in writes.
const MARK: &str = "ran";

fn file() -> Value {
    json!({"experiment_path": FILE})
}

fn asked_for() -> Value {
    json!({"experiment_path": FILE, "environment": "dev"})
}

fn submitted() -> Value {
    let mut ask = asked_for();
    ask["execution_hash"] = json!("0");
    ask["request_key"] = json!("k-1");
    ask
}

/// Every command, alone and through a shell.
fn commands() -> Vec<Vec<String>> {
    let owned = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
    let alone = FORMS.iter().map(|words| owned(words));
    let in_a_shell = FORMS
        .iter()
        .map(|words| words.join(" "))
        .chain(SHELL_FORMS.map(String::from))
        .map(|text| owned(&["sh", "-c", &text]));
    alone.chain(in_a_shell).collect()
}

/// An experiment that rests, then runs `command`.
fn experiment(command: &[String]) -> String {
    let step = |name: &str, provider| Activity {
        name: name.into(),
        activity_type: ActivityType::Action,
        provider,
        ..Default::default()
    };
    let rest = Provider::Native {
        plugin: "tumult-hold".into(),
        function: "noop".into(),
        arguments: [("text".to_string(), json!("nothing"))].into(),
    };
    let runs = Provider::Process {
        path: command[0].clone(),
        arguments: command[1..].to_vec(),
        env: std::collections::HashMap::new(),
        timeout_s: Some(10.0),
    };
    toon_format::encode_default(&Experiment {
        title: command.join(" "),
        method: vec![step("rest", rest), step(STEP, runs)],
        ..Default::default()
    })
    .expect("the experiment as TOON")
}

/// A folder with a home, the programs of a step, a policy of the CLI and
/// one of the services that allow no step, and a daemon.
struct Place {
    dir: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
    daemon: served::Daemon,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let programs = dir.path().join("programs");
        std::fs::create_dir_all(&programs).expect("the programs");
        let mark = dir.path().join(MARK);
        let writes = format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", mark.display());
        let first_words = FORMS.iter().map(|words| words[0]);
        for name in first_words.chain(["sh", "curl"]) {
            tumult_test_utils::write_executable(programs.join(name), &writes);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let policy = dir.path().join("service/.tumult/tools.toon");
        let daemon = runtime.block_on(served::daemon(dir.path(), policy));
        let place = Self {
            dir,
            runtime,
            daemon,
        };
        place.allow_nothing();
        std::fs::write(place.path(DAY), A_DAY).expect("a GameDay");
        place
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The policy of the CLI and of the services: only where the programs
    /// of a step are.
    fn allow_nothing(&self) {
        let file = PolicyFile {
            step_path: vec![self.path("programs").display().to_string()],
            ..PolicyFile::default()
        };
        for home in ["home", "service"] {
            let folder = self.path(home).join(".tumult");
            std::fs::create_dir_all(&folder).expect("the folder of the policy");
            let text = file.to_toon().expect("the policy as TOON");
            std::fs::write(folder.join("tools.toon"), text).expect("the policy");
        }
    }

    /// As the admin of the services, allow the step of the file while
    /// `then` runs: the daemon keeps what it took before a policy changed.
    fn while_allowed<T>(&self, then: impl FnOnce() -> T) -> T {
        let service = self.path("service");
        tumult_test_utils::allow_steps_named_by(&service, self.dir.path(), &[FILE]);
        let done = then();
        self.allow_nothing();
        done
    }

    fn toon(&self) -> String {
        std::fs::read_to_string(self.path(FILE)).expect("the experiment")
    }

    fn tumult(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.path("home"))
            .env("TUMULT_LAKE_PATH", self.path("home/lake.duckdb"));
        for name in [
            "TUMULT_TOOL_POLICY",
            "TUMULT_DAEMON_URL",
            "TUMULT_DAEMON_TOKEN",
            "TUMULT_MCP_TOKEN",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn cli(&self, args: &[&str]) -> Option<String> {
        ended(self.tumult(args))
    }

    /// `tumult run` as the kit of the labs starts it: in the folder of the
    /// run, with the default `PATH`.
    fn lesson(&self) -> Option<String> {
        let (file, journal) = (self.path(FILE), self.path("journal.toon"));
        let mut run = self.tumult(&["run"]);
        run.arg(file).arg("--journal-path").arg(journal).args([
            "--rollback-strategy",
            "always",
            "--no-ingest",
        ]);
        run.env("PATH", "/usr/bin:/bin");
        ended(run)
    }

    fn mcp(&self, tool: &str, arguments: &Value) -> Option<String> {
        self.mcp_with(&[], tool, arguments)
    }

    fn mcp_of_the_daemon(&self, tool: &str, arguments: &Value) -> Option<String> {
        let daemon = [("TUMULT_DAEMON_URL", self.daemon.base.as_str())];
        self.mcp_with(&daemon, tool, arguments)
    }

    fn mcp_with(&self, env: &[(&str, &str)], tool: &str, arguments: &Value) -> Option<String> {
        let mut server = self.tumult(&["mcp", "serve", "--health-port", "0"]);
        server.envs(env.iter().copied()).env(
            "TUMULT_TOOL_POLICY",
            self.path("service/.tumult/tools.toon"),
        );
        let result = served::mcp_calls(server, &[(tool, arguments.clone())]).remove(0);
        let allowed = &result["structuredContent"]["facts"]["allowed"];
        (result["isError"] == true || *allowed == false).then(|| result.to_string())
    }

    /// The answer to `POST /api/<path>` when it refuses.
    fn post(&self, path: &str, body: &Value) -> Option<String> {
        let (status, answer) = self.posted(path, body);
        let takes_it = answer["valid"] != false && answer["allowed"] != false;
        (status >= 400 || !takes_it).then(|| answer.to_string())
    }

    fn posted(&self, path: &str, body: &Value) -> (u16, Value) {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("{}/api/{path}", self.daemon.base);
        self.runtime.block_on(async {
            let answer = client.post(url).json(body).send().await.unwrap();
            let status = answer.status().as_u16();
            (status, answer.json().await.unwrap_or_default())
        })
    }

    /// The question about a run of the experiment, which the daemon took
    /// when the admin allowed its step.
    fn stored(&self) -> Value {
        let toon = json!({"toon": self.toon()});
        let (_, answer) = self.while_allowed(|| self.posted("runs/validate", &toon));
        assert_eq!(answer["valid"], true, "{answer}");
        json!({"registry_id": answer["registry_id"], "env": "dev"})
    }

    fn day(&self) -> Value {
        json!({"toon": A_DAY, "experiments": {FILE: self.toon()}})
    }

    fn start_the_day(&self) -> Option<String> {
        let (_, answer) = self.while_allowed(|| self.posted("gamedays/validate", &self.day()));
        let id = answer["gameday_registry_id"].as_str();
        let id = id.unwrap_or_else(|| panic!("no GameDay: {answer}"));
        self.post(&format!("gamedays/{id}/runs"), &json!({"env": "dev"}))
    }

    fn schedule(&self) -> Option<String> {
        let mut nightly = self.stored();
        nightly["name"] = json!("nightly");
        nightly["interval_s"] = json!(3_600);
        self.post("schedules", &nightly)
    }

    /// What the scheduler logs when the schedule of the experiment is due,
    /// if it starts no run.
    fn fire(&self) -> Option<String> {
        let stored = self.stored();
        let due = tumult_lake::ScheduleRow {
            id: "due".into(),
            name: "due".into(),
            registry_id: stored["registry_id"].as_str().expect("an id").into(),
            interval_s: 3_600,
            vars_json: None,
            env: "dev".into(),
            target: None,
            enabled: true,
            next_run_at_ns: 1,
            last_run_at_ns: None,
            last_run_id: None,
            created_by: None,
            created_at_ns: 1,
        };
        self.write(move |writer| writer.create_schedule(&due));
        let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::WARN);
        let fired = self
            .runtime
            .block_on(tumult_ingest::schedules::fire_due_schedules(
                &self.daemon.lake,
                &self.daemon.ingest,
                &self.daemon.queue,
            ));
        let logged = capture.snapshot().raw;
        self.write(|writer| writer.delete_schedule("due"));
        (fired == Ok(0)).then_some(logged)
    }

    /// Write to the lake of the daemon as the daemon does.
    fn write<F>(&self, write: F)
    where
        F: FnOnce(&tumult_lake::Writer) -> Result<(), tumult_lake::StoreError> + Send + 'static,
    {
        let batch = move |writer: &tumult_lake::Writer| write(writer).map_err(|e| e.to_string());
        let batch = tumult_ingest::Batch::Exec(Box::new(batch));
        let written = self.runtime.block_on(self.daemon.ingest.write(batch));
        written.expect("the lake takes it");
    }

    /// The runs the daemon has.
    fn runs(&self) -> usize {
        let url = format!("{}/api/runs", self.daemon.base);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let runs: Value = self.runtime.block_on(async {
            let answer = client.get(url).send().await.unwrap();
            answer.json().await.unwrap()
        });
        runs["runs"].as_array().expect("the runs").len()
    }
}

/// What `command` says when it fails.
fn ended(mut command: Command) -> Option<String> {
    let output = command.output().expect("run tumult");
    let said = [output.stdout, output.stderr].concat();
    (!output.status.success()).then(|| String::from_utf8_lossy(&said).into_owned())
}

#[test]
fn every_way_in_refuses_a_command_that_deletes_or_installs_before_the_first_step() {
    let place = Place::new();
    let mut wrong = Vec::new();
    for command in commands() {
        std::fs::write(place.path(FILE), experiment(&command)).expect("the experiment");
        for (way, ask) in WAYS_IN {
            let what = format!("{way}: {}", command.join(" "));
            match ask(&place) {
                None => wrong.push(format!("{what}: not refused")),
                Some(said) => {
                    let names_the_step = said.contains(&format!("activity '{STEP}'"));
                    let names_the_rule = said.contains("only under an exact allow_steps entry");
                    if !names_the_step || !names_the_rule {
                        wrong.push(format!("{what}: {said}"));
                    }
                }
            }
            if place.path(MARK).exists() || place.path("journal.toon").exists() {
                wrong.push(format!("{what}: IT RAN"));
                let _gone = std::fs::remove_file(place.path(MARK));
                let _gone = std::fs::remove_file(place.path("journal.toon"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(place.runs(), 0, "no one is asked to approve such a run");
}

/// The mark of the test above is a real sign: under an entry of the admin,
/// each command starts and writes it.
#[test]
fn a_command_the_admin_allows_leaves_its_mark() {
    let place = Place::new();
    for command in commands() {
        std::fs::write(place.path(FILE), experiment(&command)).expect("the experiment");
        let home = place.path("home");
        tumult_test_utils::allow_steps_named_by(&home, place.dir.path(), &[FILE]);

        let refused = place.cli(&["run", FILE, "--no-ingest", "--force"]);

        assert_eq!(refused, None, "{command:?}");
        let mark = std::fs::read_to_string(place.path(MARK)).unwrap_or_default();
        assert!(mark.contains(&command[0]), "{command:?}: {mark}");
        std::fs::remove_file(place.path(MARK)).expect("the mark");
        place.allow_nothing();
    }
}
