//! The agent CLI that `tumult_recommend` and `tumult_agents` start: what it
//! gets of the server, where it starts and how long it may run.

use std::path::{Path, PathBuf};

use super::*;

/// A stand-in for `claude`. Each start writes down its environment, its
/// folder and what is in that folder, then `then` runs.
struct FakeAgent {
    tmp: tempfile::TempDir,
    env: tumult_test_utils::EnvGuard,
}

impl FakeAgent {
    fn new(then: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = private_home(tmp.path());
        let workspace = tmp.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::write(workspace.join("notes.txt"), "of the server").unwrap();
        drop(tumult_lake::AnalyticsStore::open(&tmp.path().join("lake.duckdb")).unwrap());
        let seen = tmp.path().join("seen");
        std::fs::create_dir(&seen).unwrap();
        let claude = tumult_test_utils::fake_bin(
            tmp.path(),
            "claude",
            &format!(
                "cd_seen='{seen}'\n\
                 kind=run; [ \"$1\" = --version ] && kind=probe\n\
                 env > \"$cd_seen/$kind.env\"\n\
                 pwd > \"$cd_seen/$kind.pwd\"\n\
                 ls -A > \"$cd_seen/$kind.files\"\n\
                 [ $kind = probe ] && {{ echo '2.0.13 (Claude Code)'; exit 0; }}\n\
                 {then}",
                seen = seen.display()
            ),
        );
        env.set("CLAUDE_CODE_BIN", claude)
            .set("CODEX_BIN", tmp.path().join("no-codex"));
        Self { tmp, env }
    }

    fn workspace(&self) -> PathBuf {
        self.tmp.path().join("workspace")
    }

    fn seen(&self, name: &str) -> String {
        let path = self.tmp.path().join("seen").join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// The environment of the start `kind`. A failed check prints the names
    /// only: the values are those of the machine that runs the tests.
    fn env_of(&self, kind: &str) -> std::collections::BTreeMap<String, String> {
        self.seen(&format!("{kind}.env"))
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    /// No variable of the start `kind` holds one of the values the tests
    /// give the secrets of the server.
    fn assert_no_secret(&self, kind: &str) {
        let held: Vec<String> = self
            .env_of(kind)
            .into_iter()
            .filter(|(_, value)| value.contains("secret-value-of"))
            .map(|(name, _)| name)
            .collect();
        assert!(held.is_empty(), "{kind} got {held:?}");
    }

    async fn call(&self, tool: &str, arguments: serde_json::Value) -> CallToolResult {
        open_handler(&self.workspace())
            .handle_call_tool_request(call_params(tool, arguments, None), stub_runtime())
            .await
            .expect("the call gives a result")
    }
}

const ANSWER: &str = r#"echo '{"type":"result","is_error":false,"result":"Test the database."}'"#;

/// Names of variables that hold a secret of the server or of a target.
const SECRETS: [&str; 6] = [
    "TUMULT_MCP_TOKEN",
    "TUMULT_DAEMON_TOKEN",
    "TUMULT_SECRET_DB_PASSWORD",
    "PGPASSWORD",
    "AWS_SECRET_ACCESS_KEY",
    "OPENAI_API_KEY",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agent_gets_no_secret_of_the_server_and_an_empty_folder_of_its_own() {
    let mut agent = FakeAgent::new(ANSWER);
    for name in SECRETS {
        agent.env.set(name, format!("secret-value-of-{name}"));
    }
    agent
        .env
        .set("ANTHROPIC_API_KEY", "key-of-the-agent")
        .set("CLAUDE_CONFIG_DIR", agent.tmp.path().join("claude-home"))
        .set("LC_ALL", "C.UTF-8")
        .set("https_proxy", "http://proxy.invalid:3128");

    let result = agent
        .call(
            "tumult_recommend",
            serde_json::json!({"agent": "claude-code"}),
        )
        .await;

    assert!(result.is_error.is_none(), "{}", result_text(&result));
    assert!(result_text(&result).contains("Test the database."));
    for kind in ["probe", "run"] {
        agent.assert_no_secret(kind);
        // What the agent needs to start and to log in is still there.
        let env = agent.env_of(kind);
        for (name, value) in [
            ("ANTHROPIC_API_KEY", "key-of-the-agent"),
            ("LC_ALL", "C.UTF-8"),
            ("https_proxy", "http://proxy.invalid:3128"),
            ("NO_COLOR", "1"),
        ] {
            assert_eq!(env.get(name).map(String::as_str), Some(value), "{kind}");
        }
        for name in ["CLAUDE_CONFIG_DIR", "HOME", "PATH"] {
            assert_eq!(env.get(name), std::env::var(name).ok().as_ref(), "{kind}");
        }
    }
    assert_eq!(agent.seen("run.files"), "", "the folder is not empty");
    let folder = PathBuf::from(agent.seen("run.pwd").trim());
    assert!(!folder.starts_with(agent.workspace().canonicalize().unwrap()));
    assert!(!folder.exists(), "{} is left behind", folder.display());
}

/// `tumult_agents` is a viewer tool that starts each agent CLI too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_version_probe_of_tumult_agents_gets_no_secret_of_the_server() {
    let mut agent = FakeAgent::new(ANSWER);
    agent
        .env
        .set("TUMULT_MCP_TOKEN", "secret-value-of-the-server");

    let result = agent.call("tumult_agents", serde_json::json!({})).await;

    assert!(result.is_error.is_none(), "{}", result_text(&result));
    agent.assert_no_secret("probe");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_time_limit_above_the_limit_of_the_server_starts_no_agent() {
    let agent = FakeAgent::new(ANSWER);

    let result = agent
        .call(
            "tumult_recommend",
            serde_json::json!({"agent": "claude-code", "agent_timeout_secs": 601}),
        )
        .await;

    let text = result_text(&result);
    assert_eq!(result.is_error, Some(true), "{text}");
    assert!(text.contains("agent_timeout_secs"), "{text}");
    assert!(text.contains("600"), "{text}");
    assert!(!agent.tmp.path().join("seen/probe.env").exists());

    let result = agent
        .call(
            "tumult_recommend",
            serde_json::json!({"agent": "claude-code", "agent_timeout_secs": 600}),
        )
        .await;
    assert!(result.is_error.is_none(), "{}", result_text(&result));
}

/// Whether the process whose id is in the file `pid` still runs.
fn runs(pid: &Path) -> bool {
    let pid = std::fs::read_to_string(pid).unwrap();
    std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// An agent starts helpers. The call ends when the agent does, and its
/// helpers end with it: at the time limit, and when one outlives the agent
/// with the output still open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_helpers_of_an_agent_end_with_it() {
    for (after, limit, because) in [("wait", 1, Some("timed out")), (ANSWER, 60, None)] {
        let agent = FakeAgent::new(&format!(
            "sleep 45 &\necho $! > \"$cd_seen/helper\"\n{after}"
        ));
        let started = std::time::Instant::now();

        let result = agent
            .call(
                "tumult_recommend",
                serde_json::json!({"agent": "claude-code", "agent_timeout_secs": limit}),
            )
            .await;

        let text = result_text(&result);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "the call waited for the helper: {text}"
        );
        assert_eq!(result.is_error, because.map(|_| true), "{text}");
        assert!(
            text.contains(because.unwrap_or("Test the database.")),
            "{text}"
        );
        let helper = agent.tmp.path().join("seen/helper");
        let waited = std::time::Instant::now();
        while runs(&helper) {
            assert!(
                waited.elapsed() < std::time::Duration::from_secs(5),
                "the helper still runs: {text}"
            );
            // sleep: interval of the bounded poll for the end of the helper
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }
}
