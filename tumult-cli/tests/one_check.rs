//! One check, whoever asks: the CLI, the MCP server and the daemon refuse
//! the same file with the same words. The CLI and the MCP server are the
//! real binary; the daemon is the real API with the run queue and the
//! executor of `tumultd`, over a lake in a temp dir. No step runs.
#![cfg(unix)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde_json::{json, Value};

/// A step that holds nothing, and one line more in the file.
const FINE: &str = "title: fine
method[1]:
  - name: rest
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: nothing
";

/// The files that no one may run, each with a word of its refusal.
fn refused_files() -> [(&'static str, String, &'static str); 5] {
    [
        (
            "an unknown plugin",
            FINE.replace("tumult-hold", "no-such-plugin"),
            "no-such-plugin",
        ),
        (
            "a free program",
            FINE.replace(
                "      type: native\n      plugin: tumult-hold\n      function: noop\n      \
                 arguments:\n        text: nothing\n",
                "      type: process\n      path: \"true\"\n",
            ),
            "activity 'rest'",
        ),
        (
            "a placeholder that nothing fills",
            FINE.replace("text: nothing", "text: \"${zone}\""),
            "${zone}",
        ),
        (
            "an unknown requirement",
            FINE.replace(
                "method[1]:",
                "regulatory:\n  frameworks[1]: DORA\n  requirements[1]:\n    - id: dora.art12.9\n      \
                 description: d\n      evidence: e\nmethod[1]:",
            ),
            "dora.art12.9",
        ),
        (
            "a load whose program is missing",
            FINE.replace(
                "method[1]:",
                "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/\"\n  vus: 1\n  duration_s: \
                 1.0\nmethod[1]:",
            ),
            "the load needs the program oha",
        ),
    ]
}

/// A folder with the file to check, a home and the policy of a service that
/// lists the address of the load and nothing else.
struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let place = Self { dir };
        std::fs::create_dir(place.path("home")).expect("a home");
        let policy = place.path("policy");
        std::fs::create_dir(&policy).expect("a folder of the admin");
        std::fs::write(
            place.path("policy/tools.toon"),
            "http_hosts[1]: \"127.0.0.1:9\"\n",
        )
        .expect("a policy");
        place
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The binary with `args` in this place, where oha is missing.
    fn tumult(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.path("home"))
            .env("TUMULT_LAKE_PATH", self.path("home/lake.duckdb"))
            .env("TUMULT_OHA_BINARY", missing_oha());
        for name in [
            "TUMULT_TOOL_POLICY",
            "TUMULT_DAEMON_URL",
            "TUMULT_MCP_TOKEN",
        ] {
            command.env_remove(name);
        }
        command
    }

    /// Whether `tumult run --dry-run` takes the file, and what it says.
    fn cli(&self) -> (bool, String) {
        self.said(&["run", "x.toon", "--dry-run"])
    }

    /// Whether `tumult` with `args` ends well, and what it says.
    fn said(&self, args: &[&str]) -> (bool, String) {
        let output = self.tumult(args).output().expect("run tumult");
        let said = [output.stdout, output.stderr].concat();
        (
            output.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    /// The results of the calls `calls` of the MCP server over stdio.
    fn mcp(&self, calls: &[(&str, Value)]) -> Vec<Value> {
        let mut child = self
            .tumult(&["mcp", "serve", "--health-port", "0"])
            .env("TUMULT_TOOL_POLICY", self.path("policy/tools.toon"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the MCP server");
        let mut input = child.stdin.take().expect("its input");
        let mut lines = BufReader::new(child.stdout.take().expect("its output")).lines();
        let mut ask = |id: usize, method: &str, params: Value| {
            let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(input, "{message}").expect("write a request");
            loop {
                let line = lines.next().expect("an answer").expect("a line");
                let answer: Value = serde_json::from_str(&line).unwrap_or_default();
                if answer["id"] == id {
                    return answer["result"].clone();
                }
            }
        };
        ask(
            0,
            "initialize",
            json!({
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "one-check", "version": "0"},
            }),
        );
        let results = calls
            .iter()
            .enumerate()
            .map(|(n, (tool, arguments))| {
                ask(
                    n + 1,
                    "tools/call",
                    json!({"name": tool, "arguments": arguments}),
                )
            })
            .collect();
        let _gone = child.kill();
        let _status = child.wait();
        results
    }
}

/// A path where no program is.
fn missing_oha() -> &'static str {
    "/no/such/folder/oha"
}

/// The API of a daemon under the policy file `policy`; its address.
async fn daemon(dir: &Path, policy: PathBuf) -> String {
    let lake = dir.join("daemon.duckdb");
    let writer = tumult_lake::Store::open(&lake)
        .and_then(|store| store.writer())
        .expect("a lake");
    let ingest = tumult_ingest::IngestWriter::spawn(writer, 16).0;
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(policy),
    };
    let (for_steps, for_check) = (reader.clone(), reader.clone());
    let queue = tumult_ingest::RunQueue::spawn_serving(
        ingest.clone(),
        lake.clone(),
        tumult_ingest::RunQueueConfig::default(),
        Arc::new(move |env| tumult_exec::for_service(&for_steps, env)),
        Arc::new(move |experiment, vars| {
            let policy = tumult_exec::take_policy(&for_check)?;
            tumult_exec::check::check_under(experiment, vars, &policy, |_| ())
                .map_err(|e| e.to_string())
        }),
        Arc::new(move || tumult_exec::take_policy(&reader)),
    );
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        lake,
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics"),
        dir.join("reports"),
        llm,
        tumult_compliance::OrgTree::empty(),
        Some(ingest),
        Some(queue),
        None,
        false,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move { axum::serve(listener, tumult_api::router(state)).await });
    format!("http://{addr}")
}

/// `text` as one line of words, so a line break of one answer is no
/// difference.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cli_the_mcp_server_and_the_daemon_refuse_the_same_files_with_the_same_words() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_OHA_BINARY", missing_oha());
    let place = Place::new();
    let base = daemon(place.dir.path(), place.path("policy/tools.toon")).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let file = json!({"experiment_path": "x.toon"});

    let mut files = vec![("a file with no fault", FINE.to_string(), "")];
    files.extend(refused_files());
    for (what, toon, named) in files {
        std::fs::write(place.path("x.toon"), &toon).unwrap();
        let answer: Value = client
            .post(format!("{base}/api/runs/validate"))
            .json(&json!({"toon": toon}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let (cli_takes_it, cli) = place.cli();
        let mcp = place.mcp(&[
            ("tumult_validate", file.clone()),
            ("tumult_dry_run", file.clone()),
        ]);
        let checked = words(mcp[0]["content"][0]["text"].as_str().unwrap());
        let looked = &mcp[1]["structuredContent"]["facts"];

        let takes_it = named.is_empty();
        assert_eq!(answer["valid"], takes_it, "{what}: {answer}");
        assert_eq!(cli_takes_it, takes_it, "{what}: {cli}");
        assert_eq!(mcp[0]["isError"] != true, takes_it, "{what}: {checked}");
        assert_eq!(looked["allowed"], takes_it, "{what}: {looked}");
        if takes_it {
            assert_eq!(
                looked["plan"].as_array().unwrap().len(),
                cli.lines().count()
            );
            continue;
        }
        let refusals = looked["refusals"].as_array().unwrap();
        let looked = words(
            &refusals
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        );
        // The first line says how many steps there are; the reason follows.
        let said = answer["error"].as_str().unwrap();
        let reason = said.lines().find(|line| line.contains(named));
        let reason = words(reason.unwrap_or_else(|| panic!("{what}: {said}")));
        // The daemon puts the stage in front.
        let stages = ["template: ", "validate: "];
        let without_stage = stages.iter().find_map(|stage| reason.strip_prefix(stage));
        let reason = without_stage.unwrap_or(&reason);
        for (who, text) in [
            ("cli", words(&cli)),
            ("validate", checked),
            ("dry run", looked),
        ] {
            assert!(
                text.contains(reason),
                "{what}, {who}: {text}\nnot: {reason}"
            );
        }
    }
}

/// The fault shows only once the configuration is filled in: a version of
/// more than 128 characters.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fault_of_a_filled_value_is_refused_by_each_check() {
    let place = Place::new();
    let long = "v".repeat(129);
    let toon = FINE.replace(
        "method[1]:",
        &format!(
            "target:\n  system: shop\n  version: \"${{config.v}}\"\nconfiguration:\n  v:\n    \
             type: inline\n    value: \"{long}\"\nmethod[1]:"
        ),
    );
    std::fs::write(place.path("x.toon"), &toon).unwrap();
    let base = daemon(place.dir.path(), place.path("policy/tools.toon")).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = client.post(format!("{base}/api/runs/validate"));
    let answer = request.json(&json!({"toon": toon})).send().await.unwrap();
    let daemon: Value = answer.json().await.unwrap();
    let file = json!({"experiment_path": "x.toon"});
    let mcp = place.mcp(&[("tumult_validate", file.clone()), ("tumult_dry_run", file)]);
    let (validate_takes_it, validate) = place.said(&["validate", "x.toon"]);
    let (run_takes_it, run) = place.cli();

    assert_eq!(daemon["valid"], false, "{daemon}");
    assert_eq!(mcp[0]["isError"], true, "{}", mcp[0]);
    let looked = &mcp[1]["structuredContent"]["facts"];
    assert_eq!(looked["allowed"], false, "{looked}");
    assert!(!validate_takes_it, "{validate}");
    assert!(!run_takes_it, "{run}");
}

/// A value that is not on this machine: the file may be fine, and the check
/// says what it did not look at.
#[test]
fn a_check_with_a_value_missing_says_that_it_did_not_check_the_values() {
    let place = Place::new();
    let toon = FINE
        .replace("text: nothing", "text: \"${config.v}\"")
        .replace(
            "method[1]:",
            "configuration:\n  v:\n    type: env\n    key: ACME_SHOP_ZONE_NOT_SET\nmethod[1]:",
        );
    std::fs::write(place.path("x.toon"), toon).unwrap();
    std::fs::write(
        place.path("policy/tools.toon"),
        "env_names[1]: ACME_SHOP_ZONE_NOT_SET\n",
    )
    .unwrap();
    let file = json!({"experiment_path": "x.toon"});
    let mcp = place.mcp(&[("tumult_validate", file)]);
    let (takes_it, cli) = place.said(&["validate", "x.toon"]);

    let mcp = words(mcp[0]["content"][0]["text"].as_str().unwrap());
    assert!(mcp.starts_with("Valid"), "{mcp}");
    assert!(mcp.contains("filled in with are not checked"), "{mcp}");
    assert!(takes_it, "{cli}");
    assert!(cli.contains("Filled values: WARNING"), "{cli}");

    // With every value there it has nothing to say.
    std::fs::write(place.path("x.toon"), FINE).unwrap();
    let (takes_it, cli) = place.said(&["validate", "x.toon"]);
    assert!(takes_it, "{cli}");
    assert!(!cli.contains("Filled values"), "{cli}");
}
