//! What the child gets and what ends with it, when it runs for a person and
//! when it runs for the callers of a server. No real CLIs, no network.
#![cfg(unix)]

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tumult_agent_cli::{
    run, run_prompt, AdapterRegistry, AgentCliError, CliInvocation, PromptRequest, RunFor,
};
use tumult_test_utils::{fake_bin, EnvGuard};

const SERVER: RunFor = RunFor::Server { login: &[] };

/// The call of a stand-in agent CLI in `dir` that runs `script`.
fn agent(dir: &Path, script: &str, run_for: RunFor, limit: Duration) -> CliInvocation {
    CliInvocation {
        argv: vec![fake_bin(dir, "agent", script).display().to_string()],
        stdin: None,
        cwd: dir.to_path_buf(),
        env: Vec::new(),
        run_for,
        timeout: limit,
    }
}

/// The names of the variables a stand-in agent CLI wrote to `file`.
fn names_in(file: &Path) -> Vec<String> {
    let env = std::fs::read_to_string(file).expect("the agent started");
    env.lines()
        .filter_map(|line| Some(line.split_once('=')?.0.to_string()))
        .collect()
}

/// `kill <args>` of the process whose id is in `file`: whether it was there.
fn kill(args: &[&str], file: &Path) -> bool {
    let pid = std::fs::read_to_string(file).expect("the process started");
    Command::new("kill")
        .args(args)
        .arg(pid.trim())
        .stderr(Stdio::null())
        .status()
        .expect("kill runs")
        .success()
}

/// Whether the process whose id is in `file` ends within five seconds.
fn ends(file: &Path) -> bool {
    let started = Instant::now();
    while kill(&["-0"], file) {
        if started.elapsed() > Duration::from_secs(5) {
            return false;
        }
        // sleep: interval of the bounded poll for the end of the process
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Each adapter of a server starts its CLI with the login of that CLI, and
/// with no other variable that holds a secret.
#[test]
fn an_agent_of_a_server_gets_its_own_login_and_no_other_secret() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, bin_key) in [("claude", "CLAUDE_CODE_BIN"), ("codex", "CODEX_BIN")] {
        let script = format!(
            "kind=run; [ \"$1\" = --version ] && kind=probe\n\
             env > '{}/{name}.'$kind\n\
             [ $kind = probe ] && {{ echo 1.2.3; exit 0; }}\n\
             echo '{{\"type\":\"result\",\"is_error\":false,\"result\":\"answer\"}}'",
            dir.path().display()
        );
        env.set(bin_key, fake_bin(dir.path(), name, &script));
    }
    let given = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "TUMULT_MCP_TOKEN"];
    for name in given {
        env.set(name, "a secret");
    }
    let secrets = |file: String| {
        let names = names_in(&dir.path().join(file));
        given.map(|name| names.iter().any(|n| n == name))
    };

    for (adapter, bin, login) in [
        ("claude-code", "claude", [true, false, false]),
        ("codex", "codex", [false, true, false]),
    ] {
        let request = PromptRequest::new("hi", dir.path());
        let of_a_server = AdapterRegistry::for_server();
        run_prompt(of_a_server.get(adapter).expect("built in"), &request).expect("an answer");
        assert_eq!(secrets(format!("{bin}.probe")), login, "{adapter}");
        assert_eq!(secrets(format!("{bin}.run")), login, "{adapter}");

        let of_a_person = AdapterRegistry::builtin();
        run_prompt(of_a_person.get(adapter).expect("built in"), &request).expect("an answer");
        assert_eq!(secrets(format!("{bin}.run")), [true; 3], "{adapter}");
    }
}

/// At the time limit the CLI ends. What it started ends too for a server,
/// and is left alone for a person.
#[test]
fn a_cli_ends_at_its_time_limit_and_the_helpers_of_a_server_with_it() {
    for (run_for, helper_ends) in [(SERVER, true), (RunFor::Person, false)] {
        let dir = tempfile::tempdir().expect("tempdir");
        let script = "echo $$ > cli\nsleep 45 &\necho $! > helper\nwait";
        let invocation = agent(dir.path(), script, run_for, Duration::from_secs(3));

        let ended = run("stub", &invocation);

        assert!(
            matches!(ended, Err(AgentCliError::Timeout { .. })),
            "{ended:?}"
        );
        let cli_ended = ends(&dir.path().join("cli"));
        let helper = dir.path().join("helper");
        let left_behind = if helper_ends {
            !ends(&helper)
        } else {
            kill(&[], &helper)
        };
        assert!(cli_ended, "{run_for:?}: the CLI still runs");
        assert_eq!(left_behind, !helper_ends, "{run_for:?}");
    }
}

/// A helper may write after the CLI has ended. Within the time limit the run
/// of a person waits for it and keeps the whole output.
#[test]
fn the_output_of_a_helper_that_ends_in_time_is_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = "(sleep 0.5; echo late) &\necho early";
    let invocation = agent(dir.path(), script, RunFor::Person, Duration::from_secs(20));

    let raw = run("stub", &invocation).expect("the run succeeds");

    assert_eq!(raw.stdout, "early\nlate\n");
}
