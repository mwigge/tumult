//! No experiment deletes files or installs software. Each command of
//! [`FORMS`] goes through each way into Tumult of [`WAYS_IN`]: every one
//! refuses it before the first step, and names the activity and the rule.
//!
//! The CLI and the MCP server are the real binary; the daemon is the real
//! API with the run queue, the executor and the scheduler of `tumultd`.
//! No command here can do harm: the folder of the programs of a step holds
//! stand-ins only, and each one writes a mark. So the mark says whether
//! anything ran, and the last test shows that it would be there. A command
//! stands in every place of a plan ([`PLACES`]) too, and in the ways that
//! start a plan later: an approval, a rollback that is tried again and the
//! autopilot.
#![cfg(unix)]

mod served;

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;
use tumult_core::types::{
    Activity, ActivityType, Control, Experiment, Guard, Hypothesis, Provider, Tolerance,
};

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
const WAYS_IN: [(&str, Ask); 19] = [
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
    ("an approval after the policy changed", Place::approve_later),
];

/// Puts a provider in one place of an experiment.
type Put = fn(&mut Experiment, Provider);

/// Every place of a plan that starts a program. [`each_place_is_tried`]
/// does not compile without a new one.
const PLACES: [(&str, Put); 7] = [
    ("a step", |plan, runs| {
        plan.method.push(step(ActivityType::Action, runs));
    }),
    ("a step in the background", |plan, runs| {
        let mut activity = step(ActivityType::Action, runs);
        activity.background = true;
        plan.method.push(activity);
    }),
    ("a step that says it is a probe", |plan, runs| {
        plan.method.push(step(ActivityType::Probe, runs));
    }),
    ("a rollback", |plan, runs| {
        plan.rollbacks.push(step(ActivityType::Action, runs));
    }),
    ("the steady state", |plan, runs| {
        plan.steady_state_hypothesis = Some(Hypothesis {
            title: "up".into(),
            probes: vec![step(ActivityType::Probe, runs)],
        });
    }),
    ("a guard", |plan, runs| {
        plan.guards.push(Guard {
            name: STEP.into(),
            probe: step(ActivityType::Probe, runs),
            min_breaches: 1,
            back_within_s: None,
        });
    }),
    ("a control", |plan, runs| {
        plan.controls.push(Control {
            name: STEP.into(),
            provider: runs,
        });
    }),
];

/// The step under test, of the type `activity_type`.
fn step(activity_type: ActivityType, provider: Provider) -> Activity {
    let tolerance = (activity_type == ActivityType::Probe).then(|| Tolerance::Regex {
        pattern: ".*".into(),
    });
    Activity {
        name: STEP.into(),
        activity_type,
        provider,
        tolerance,
        ..Default::default()
    }
}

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

/// The provider that waits.
fn rest() -> Provider {
    Provider::Native {
        plugin: "tumult-hold".into(),
        function: "noop".into(),
        arguments: [("text".to_string(), json!("nothing"))].into(),
    }
}

/// An experiment that rests, with `command` in the place `put`.
fn experiment(command: &[String], put: Put) -> String {
    let runs = Provider::Process {
        path: command[0].clone(),
        arguments: command[1..].to_vec(),
        env: std::collections::HashMap::new(),
        timeout_s: Some(10.0),
    };
    let mut plan = Experiment {
        title: command.join(" "),
        method: vec![Activity {
            name: "rest".into(),
            activity_type: ActivityType::Action,
            provider: rest(),
            ..Default::default()
        }],
        ..Default::default()
    };
    put(&mut plan, runs);
    toon_format::encode_default(&plan).expect("the experiment as TOON")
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
        // It fails while the file `broken` is there.
        let writes = format!(
            "#!/bin/sh\necho \"$0 $*\" >> '{}'\n[ ! -e '{}' ]\n",
            mark.display(),
            dir.path().join("broken").display()
        );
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

    /// The error of the run that the schedule of the experiment makes when it
    /// is due, if that run failed before it started.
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
        self.runtime
            .block_on(tumult_ingest::schedules::fire_due_schedules(
                &self.daemon.lake,
                &self.daemon.ingest,
                &self.daemon.queue,
            ))
            .expect("the scheduler reads its lake");
        let list = self.get("schedules");
        self.write(|writer| writer.delete_schedule("due"));
        let run_id = list["schedules"][0]["last_run_id"]
            .as_str()
            .expect("a run")
            .to_string();
        let run = self.get(&format!("runs/{run_id}"))["run"].clone();
        let failed = run["state"] == "failed" && run["started_at_ns"].is_null();
        failed.then(|| run["error"].to_string())
    }

    /// The answer to the approval of a run that was asked for while the admin
    /// allowed its step.
    fn approve_later(&self) -> Option<String> {
        let ask = self.stored();
        let (status, asked) = self.while_allowed(|| self.posted("runs", &ask));
        assert_eq!(status, 202, "{asked}");
        let run = asked["run_id"].as_str().expect("a run id");
        let said = self.post(&format!("runs/{run}/approve"), &self.shown(run));
        self.post(&format!("runs/{run}/reject"), &json!({}));
        said
    }

    /// The body of a release of the run `id`, as its page shows it.
    fn shown(&self, id: &str) -> Value {
        let request = &self.get(&format!("runs/{id}"))["approval"]["request"];
        json!({"pin": request["pin_hash"], "binding": request["binding"]})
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

    fn get(&self, path: &str) -> Value {
        let url = format!("{}/api/{path}", self.daemon.base);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        self.runtime.block_on(async {
            let answer = client.get(url).send().await.unwrap();
            answer.json().await.unwrap()
        })
    }

    /// Whether the mark or a journal is there. Both are gone then.
    fn ran(&self) -> bool {
        let gone = |name| std::fs::remove_file(self.path(name)).is_ok();
        let (mark, journal) = (gone(MARK), gone("journal.toon"));
        mark || journal
    }

    /// Send the experiment of the file through every way in, and add what
    /// went wrong to `wrong`.
    fn try_every_way(&self, what: &str, wrong: &mut Vec<String>) {
        for (way, ask) in WAYS_IN {
            match ask(self) {
                None => wrong.push(format!("{way}, {what}: not refused")),
                Some(said) if !names_the_step_and_the_rule(&said) => {
                    wrong.push(format!("{way}, {what}: {said}"));
                }
                Some(_) => {}
            }
            if self.ran() {
                wrong.push(format!("{way}, {what}: IT RAN"));
            }
        }
    }
}

fn names_the_step_and_the_rule(said: &str) -> bool {
    said.contains(&format!("'{STEP}'")) && said.contains("starts a program of its own")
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
    let (_, a_step) = PLACES[0];
    for command in commands() {
        std::fs::write(place.path(FILE), experiment(&command, a_step)).expect("the experiment");
        place.try_every_way(&command.join(" "), &mut wrong);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    nothing_started(&place);
}

#[test]
fn every_way_in_refuses_such_a_command_in_every_place_of_a_plan() {
    let place = Place::new();
    let mut wrong = Vec::new();
    for (named, put) in &PLACES[1..] {
        std::fs::write(place.path(FILE), experiment(&commands()[0], *put)).expect("the experiment");
        place.try_every_way(named, &mut wrong);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    nothing_started(&place);
}

/// No run that the ways in left behind started, and none waits for a yes.
fn nothing_started(place: &Place) {
    let runs = place.get("runs");
    let runs = runs["runs"].as_array().expect("the runs");
    assert!(!runs.is_empty(), "a schedule and an approval make a run");
    for run in runs {
        assert!(run["started_at_ns"].is_null(), "{run}");
        assert!(
            ["failed", "rejected"].contains(&run["state"].as_str().unwrap()),
            "{run}"
        );
    }
}

/// A new kind of place does not compile here until [`PLACES`] tries it.
#[test]
fn each_place_is_tried() {
    use tumult_core::tool_policy::Place as Of;
    let mut tried = std::collections::BTreeSet::new();
    for (_, put) in PLACES {
        let plan = experiment(&["rm".to_string()], put);
        let plan = tumult_core::engine::parse_experiment(&plan).expect("a plan");
        for (place, provider) in Of::providers_of(&plan) {
            if !matches!(provider, Provider::Process { .. }) {
                continue;
            }
            tried.insert(match place {
                Of::Method(_) => "method",
                Of::Rollback(_) => "rollback",
                Of::SteadyStateProbe(_) => "steady state",
                Of::Guard(_) => "guard",
                Of::Control(_) => "control",
                // A load starts k6 or oha, never a command of the plan.
                Of::Load => "load",
            });
        }
    }
    assert_eq!(tried.len(), 5, "{tried:?}");
}

/// A rollback ran under an entry of the admin and failed, so its run waits.
/// The admin takes the entry back, and the retry does not start it.
#[test]
fn a_rollback_that_is_tried_again_is_refused_once_its_entry_is_gone() {
    let place = Place::new();
    let put: Put = |plan, runs| {
        plan.method.push(step(ActivityType::Action, runs.clone()));
        plan.rollbacks.push(step(ActivityType::Action, runs));
    };
    std::fs::write(place.path(FILE), experiment(&commands()[0], put)).expect("the experiment");
    std::fs::write(place.path("broken"), "").expect("the programs fail");
    let ask = place.stored();
    let run = place.while_allowed(|| {
        let (_, asked) = place.posted("runs", &ask);
        let run = asked["run_id"].as_str().expect("a run id").to_string();
        let refused = place.post(&format!("runs/{run}/approve"), &place.shown(&run));
        assert_eq!(refused, None);
        for _ in 0..600 {
            if place.get(&format!("runs/{run}"))["run"]["state"] == "rollback_pending" {
                return run;
            }
            // sleep: poll interval while the run goes on
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("{}", place.get(&format!("runs/{run}")));
    });
    assert!(place.ran(), "the command ran while it was allowed");

    let (_, answer) = place.posted(&format!("runs/{run}/retry-rollback"), &json!({}));

    let after = place.get(&format!("runs/{run}"));
    assert!(!place.ran(), "{answer}");
    assert_eq!(after["run"]["state"], "rollback_pending", "{answer}");
    assert!(names_the_step_and_the_rule(&after.to_string()), "{after}");
}

/// The playbook of the service `ledger` has the command, and a decision for
/// it waits. Neither a pass with `execute` nor the yes of a person starts it.
#[test]
fn the_autopilot_refuses_such_a_command_in_its_playbook() {
    let place = Place::new();
    std::fs::write(
        place.path("topology.toml"),
        "[[service]]\nname = \"ledger\"\ntier = \"service\"\n",
    )
    .expect("a topology");
    std::fs::write(
        place.path("policy.toml"),
        "[autopilot]\nenabled = true\nenact_tiers = [\"service\"]\ncooldown_hours = 0\n\
         max_runs_per_day = 100\n\n\
         [[autopilot.pretrusted]]\nplugin = \"tumult-containers\"\naction = \"kill-container\"\n\
         tier = \"service\"\n\n[[autopilot.playbook]]\nplugin = \"tumult-containers\"\n\
         action = \"kill-container\"\nservice = \"ledger\"\nexperiment = \"x.toon\"\n",
    )
    .expect("a policy");
    for args in [
        &["topology", "import", "topology.toml"][..],
        &[
            "autopilot",
            "notify-change",
            "--service",
            "ledger",
            "--source",
            "deploy",
        ],
    ] {
        assert_eq!(place.cli(args), None);
    }
    let looks = || Activity {
        name: "look".into(),
        provider: rest(),
        ..step(ActivityType::Probe, rest())
    };
    let playbook = |put: Option<Put>, sees: &str| {
        let whole: Put = |_, _| {};
        let text = experiment(&commands()[0], put.unwrap_or(whole));
        let mut plan = tumult_core::engine::parse_experiment(&text).expect("a plan");
        // The autopilot starts a playbook of one fault, for a requirement.
        let acts = |step: &Activity| step.activity_type == ActivityType::Action;
        if plan.method.iter().filter(|step| acts(step)).count() > 1 {
            plan.method.remove(0);
        }
        plan.regulatory = serde_json::from_value(json!({
            "frameworks": ["DORA"],
            "requirements": [{"id": "DORA-Art25", "description": "d", "evidence": "e"}],
        }))
        .expect("a requirement");
        plan.steady_state_hypothesis = Some(Hypothesis {
            title: "up".into(),
            probes: vec![looks()],
        });
        plan.guards = vec![Guard {
            name: "watch".into(),
            probe: Activity {
                tolerance: Some(Tolerance::Regex {
                    pattern: sees.into(),
                }),
                ..looks()
            },
            min_breaches: 1,
            back_within_s: None,
        }];
        plan.rollbacks.push(Activity {
            name: "undo".into(),
            ..step(ActivityType::Action, rest())
        });
        let text = toon_format::encode_default(&plan).expect("the playbook as TOON");
        std::fs::write(place.path(FILE), text).expect("the playbook");
    };

    let mut wrong = Vec::new();
    for (named, put) in PLACES {
        if ["the steady state", "a guard"].contains(&named) {
            // These two are the ones of the playbook above.
            continue;
        }
        // A guard that sees nothing leaves the decision to a person.
        playbook(Some(put), "^blind");
        let look = json!({"policy_path": "policy.toml"});
        assert_eq!(place.mcp("tumult_autopilot_run", &look), None);
        let mut status = place.tumult(&["autopilot", "status", "--limit", "1", "--format", "json"]);
        let status = status.output().expect("run tumult").stdout;
        let status: Value = serde_json::from_slice(&status).expect("the decisions");
        let yes = json!({
            "decision_id": status["decisions"][0]["id"], "approve": true,
            "policy_path": "policy.toml",
        });
        let pass = json!({"policy_path": "policy.toml", "execute": true});
        playbook(Some(put), ".*");
        for (what, tool, arguments) in [
            ("a yes", "tumult_autopilot_respond", yes),
            ("a pass", "tumult_autopilot_run", pass),
        ] {
            let said = place.mcp(tool, &arguments).unwrap_or_default();
            if !names_the_step_and_the_rule(&said) {
                wrong.push(format!("{what}, {named}: {said}"));
            }
        }
        if place.ran() {
            wrong.push(format!("{named}: IT RAN"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    playbook(None, ".*");
    let pass = json!({"policy_path": "policy.toml", "execute": true});
    let refused = place.mcp("tumult_autopilot_run", &pass);
    assert_eq!(refused, None, "the playbook runs without the command");
}

/// The mark of the tests above is a real sign: under an entry of the admin,
/// each command starts and writes it.
#[test]
fn a_command_the_admin_allows_leaves_its_mark() {
    let place = Place::new();
    let (_, a_step) = PLACES[0];
    for command in commands() {
        std::fs::write(place.path(FILE), experiment(&command, a_step)).expect("the experiment");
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
