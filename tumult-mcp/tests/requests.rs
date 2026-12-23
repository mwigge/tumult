//! An agent asks for a run over HTTP: it looks at it, asks for it and
//! follows it, and a person approves it. The MCP server is the real
//! process; the daemon has the real API, run queue, executor and tool
//! policy, over a lake in a temp dir.

mod support;

use serde_json::{json, Value};

use support::daemon::{Daemon, People};
use support::{is_error, text, HttpServer, Session, Setup};

const NO_RATE_LIMIT: (&str, &str) = ("TUMULT_MCP_RATE_LIMIT_RPS", "0");

/// A daemon that runs, and an experiment in the workspace of the server
/// whose one step leaves a mark.
struct Story {
    setup: Setup,
    daemon: Daemon,
    people: People,
}

impl Story {
    fn new() -> Self {
        let setup = Setup::new();
        let mark = setup.outside.join("ran");
        support::write_process_experiment(
            &setup.workspace,
            "fault.toon",
            "touch",
            &[mark.to_str().expect("a UTF-8 path")],
        );
        let policy = setup.policy_of_the_steps();
        let (daemon, people) = Daemon::that_runs(&setup.outside, &policy);
        Self {
            setup,
            daemon,
            people,
        }
    }

    fn server(&self) -> HttpServer {
        self.setup.http_server(&[
            NO_RATE_LIMIT,
            ("TUMULT_DAEMON_URL", &self.daemon.url),
            ("TUMULT_MCP_KRONIKA_URL", "https://kronika.example.org/"),
        ])
    }

    fn ran(&self) -> bool {
        self.setup.outside.join("ran").exists()
    }

    /// The runs the daemon has.
    fn runs(&self) -> usize {
        let (_, body) = self.daemon.ask(&self.people.olga_api, "/api/runs", None);
        body["runs"].as_array().expect("the runs").len()
    }

    /// The release `how` of the run `id` by `token`, as a page sends it.
    fn release(&self, token: &str, id: &str, how: &str) -> (u16, Value) {
        let path = format!("/api/runs/{id}");
        let (_, run) = self.daemon.ask(&self.people.olga_api, &path, None);
        let request = &run["approval"]["request"];
        let body = json!({"pin": request["pin_hash"], "binding": request["binding"]});
        self.daemon
            .ask(token, &format!("{path}/{how}"), Some(&body))
    }
}

/// The facts of a result that is no error.
fn facts(result: &Value) -> Value {
    assert!(!is_error(result), "{result}");
    let answer = &result["structuredContent"];
    assert!(
        answer["outside_text"]
            .as_str()
            .is_some_and(|t| !t.is_empty()),
        "{answer}"
    );
    answer["facts"].clone()
}

fn refused(result: &Value) -> String {
    assert!(is_error(result), "{result}");
    text(result)
}

fn the_run() -> Value {
    json!({"experiment_path": "fault.toon", "environment": "staging"})
}

/// The arguments that ask for the run the dry run `seen` is of.
fn asking(seen: &Value, key: &str) -> Value {
    let mut ask = the_run();
    ask["execution_hash"] = seen["execution_hash"].clone();
    ask["request_key"] = json!(key);
    ask
}

/// The state of the run `id` once it is `wanted`.
fn once(session: &Session<'_>, id: &str, wanted: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..600 {
        last = facts(&session.call("tumult_run_status", &json!({"run_id": id})));
        if last["state"] == wanted {
            return last;
        }
        // sleep: poll interval while the run goes on
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the run is not {wanted}: {last}");
}

#[test]
fn an_agent_looks_at_a_run_asks_for_it_once_and_follows_it_to_its_end() {
    let story = Story::new();
    let server = story.server();
    let olga = server.session(Some(&story.daemon.operator));

    let seen = facts(&olga.call("tumult_dry_run", &the_run()));
    assert_eq!(seen["allowed"], true, "{seen}");
    assert_eq!(seen["tier"], "T3", "{seen}");
    assert_eq!(seen["approver_role"], "admin", "{seen}");
    assert_eq!(seen["refusals"], json!([]), "{seen}");
    assert_eq!(seen["cannot_approve"], Value::Null, "{seen}");
    assert!(
        seen["tools"]["the program of method step 1"].is_string(),
        "{seen}"
    );
    assert_eq!(seen["plan"]["method"][0]["name"], "echo-action", "{seen}");
    assert_eq!(story.runs(), 0, "a dry run asks for nothing");

    let asked = facts(&olga.call("tumult_submit_run", &asking(&seen, "k-1")));
    let id = asked["run_id"].as_str().expect("a run id").to_string();
    assert_eq!(asked["state"], "pending_approval", "{asked}");
    assert_eq!(asked["requested_by"], "olga", "{asked}");
    assert_eq!(asked["already_asked"], false, "{asked}");
    assert_eq!(asked["approval"]["approver_role"], "admin", "{asked}");
    assert_eq!(asked["approval"]["binding"], 1, "{asked}");
    assert!(asked["approval"]["pin"].is_string(), "{asked}");
    assert_eq!(
        asked["page"],
        format!("https://kronika.example.org/runs/{id}")
    );
    let trail = asked["trail"].to_string();
    assert!(trail.contains("through_agent"), "{trail}");
    assert!(trail.contains("wire-test"), "the client is named: {trail}");

    // The daemon has the definition now: its id names the same run.
    let mut by_id = asking(&seen, "k-1");
    by_id["registry_id"] = seen["registry_id"].clone();
    let both = refused(&olga.call("tumult_submit_run", &by_id));
    assert!(both.contains("name one of"), "{both}");
    by_id.as_object_mut().unwrap().remove("experiment_path");
    let same = facts(&olga.call("tumult_submit_run", &by_id));
    assert_eq!(same["run_id"], id.as_str(), "{same}");

    let again = facts(&olga.call("tumult_submit_run", &asking(&seen, "k-1")));
    assert_eq!(again["run_id"], id.as_str(), "{again}");
    assert_eq!(again["already_asked"], true, "{again}");
    assert_eq!(story.runs(), 1, "one key asks once");

    // No one approves with a token for MCP, and olga not with any.
    for (token, status) in [
        (&story.daemon.operator, 401),
        (&story.people.root_mcp, 401),
        (&story.people.olga_api, 403),
    ] {
        let (refused, body) = story.release(token, &id, "approve");
        assert_eq!(refused, status, "{body}");
    }
    assert!(!story.ran());
    let (approved, body) = story.release(&story.people.root_api, &id, "approve");
    assert_eq!(approved, 200, "{body}");

    let done = once(&olga, &id, "passed");
    assert!(story.ran());
    assert_eq!(done["approved_by"], "root", "{done}");
    let evidence = done["experiment_id"].as_str().expect("the evidence");
    let found = facts(&olga.call("tumult_run_findings", &json!({"run_id": evidence})));
    assert_eq!(found["run"]["status"], "completed", "{found}");
}

/// The rule of who asked holds for an admin too: the agent of root asks, so
/// root can not approve.
#[test]
fn the_one_whose_agent_asked_can_not_approve() {
    let story = Story::new();
    let server = story.server();
    let root = server.session(Some(&story.people.root_mcp));
    let seen = facts(&root.call("tumult_dry_run", &the_run()));
    let asked = facts(&root.call("tumult_submit_run", &asking(&seen, "k-1")));
    let id = asked["run_id"].as_str().expect("a run id");

    let (status, body) = story.release(&story.people.root_api, id, "approve");

    assert_eq!(status, 403, "{body}");
    assert!(body.to_string().contains("self-approval"), "{body}");
    assert!(!story.ran());
}

#[test]
fn a_request_is_refused_for_another_plan_than_the_one_that_was_seen() {
    let story = Story::new();
    let server = story.server();
    let olga = server.session(Some(&story.daemon.operator));
    let seen = facts(&olga.call("tumult_dry_run", &the_run()));

    // The key names one request: another run under it is refused.
    facts(&olga.call("tumult_submit_run", &asking(&seen, "k-1")));
    let mut other = asking(&seen, "k-1");
    other["target"] = json!("orders");
    let said = refused(&olga.call("tumult_submit_run", &other));
    assert!(said.contains("request_key"), "{said}");

    // The file changed after the dry run.
    let mark = story.setup.outside.join("other");
    support::write_process_experiment(
        &story.setup.workspace,
        "fault.toon",
        "touch",
        &[mark.to_str().unwrap()],
    );
    let said = refused(&olga.call("tumult_submit_run", &asking(&seen, "k-2")));
    assert!(said.contains("dry-run again"), "{said}");
    assert_eq!(story.runs(), 1);
}

#[test]
fn what_the_daemon_refuses_is_told_in_its_words_and_nothing_is_asked_for() {
    let story = Story::new();
    let server = story.server();
    let olga = server.session(Some(&story.daemon.operator));
    std::fs::write(
        story.setup.workspace.join("free.toon"),
        "title: free\nmethod[1]:\n  - name: free-step\n    activity_type: action\n    \
         provider:\n      type: native\n      plugin: no-such-plugin\n      function: x\n",
    )
    .unwrap();
    let run = json!({"experiment_path": "free.toon", "environment": "staging"});

    let seen = facts(&olga.call("tumult_dry_run", &run));

    assert_eq!(seen["allowed"], false, "{seen}");
    let reason = seen["refusals"][0]["reason"].as_str().expect("a reason");
    assert!(reason.contains("no-such-plugin"), "{seen}");
    let toon = std::fs::read_to_string(story.setup.workspace.join("free.toon")).unwrap();
    let (_, daemon) = story.daemon.ask(
        &story.people.olga_api,
        "/api/runs/validate",
        Some(&json!({"toon": toon})),
    );
    let of_the_daemon = daemon["refusals"][0]["reason"].as_str().unwrap();
    assert_eq!(reason, of_the_daemon.replace('\n', " "));
    let mut ask = run;
    ask["execution_hash"] = json!("0");
    ask["request_key"] = json!("k-1");
    let said = refused(&olga.call("tumult_submit_run", &ask));
    assert!(said.contains("no-such-plugin"), "{said}");
    assert_eq!(story.runs(), 0);
}

#[test]
fn a_user_asks_for_and_sees_only_the_runs_of_their_environments() {
    let story = Story::new();
    let server = story.server();
    let scoped = server.session(Some(&story.people.sven));
    let olga = server.session(Some(&story.daemon.operator));
    let viewer = server.session(Some(&story.daemon.viewer));
    let mut prod = the_run();
    prod["environment"] = json!("prod");

    let said = refused(&scoped.call("tumult_dry_run", &prod));
    assert!(said.contains("outside the principal's scopes"), "{said}");
    let seen = facts(&olga.call("tumult_dry_run", &prod));
    let mut ask = asking(&seen, "k-1");
    ask["environment"] = json!("prod");
    let said = refused(&scoped.call("tumult_submit_run", &ask));
    assert!(said.contains("outside the principal's scopes"), "{said}");
    let asked = facts(&olga.call("tumult_submit_run", &ask));
    let id = json!({"run_id": asked["run_id"]});
    let said = refused(&scoped.call("tumult_run_status", &id));
    assert!(said.contains("unknown run id"), "{said}");
    // The same key of another user is another request.
    assert_eq!(story.runs(), 1);

    // A viewer follows a run and asks for none.
    facts(&viewer.call("tumult_run_status", &id));
    for tool in ["tumult_dry_run", "tumult_submit_run"] {
        let answer = viewer.request("tools/call", &json!({"name": tool, "arguments": ask}));
        assert!(
            answer.to_string().contains("requires the 'operator' role"),
            "{answer}"
        );
    }
}

/// Neither a file outside the workspace nor a run past the daemon.
#[test]
fn over_http_no_file_outside_the_workspace_is_read_and_no_step_runs_past_the_daemon() {
    let story = Story::new();
    let server = story.server();
    let olga = server.session(Some(&story.daemon.operator));
    std::fs::write(story.setup.outside.join("secret.toon"), "title: s3cret\n").unwrap();
    std::os::unix::fs::symlink(
        story.setup.outside.join("secret.toon"),
        story.setup.workspace.join("link.toon"),
    )
    .unwrap();
    let outside = story.setup.outside.to_str().unwrap();
    for path in ["../secret.toon", "link.toon", "missing.toon"] {
        let mut run = the_run();
        run["experiment_path"] = json!(path);
        let said = refused(&olga.call("tumult_dry_run", &run));
        assert!(!said.contains("s3cret"), "{said}");
        assert!(!said.contains(outside), "{said}");
    }

    for arguments in [
        json!({"experiment_path": "fault.toon"}),
        json!({"experiment_path": "fault.toon", "dry_run": true}),
    ] {
        let params = json!({"name": "tumult_run_experiment", "arguments": arguments});
        let answer = olga.request("tools/call", &params).to_string();
        assert!(answer.contains("tumult_submit_run"), "{answer}");
    }
    assert!(!story.ran());
    assert_eq!(story.runs(), 0);
}

/// Over HTTP without a daemon there is no one to ask, and nothing runs.
#[test]
fn a_server_over_http_without_a_daemon_checks_and_runs_nothing() {
    let story = Story::new();
    let server = story.setup.http_server(&[NO_RATE_LIMIT]);
    let open = server.session(None);

    let seen = facts(&open.call("tumult_dry_run", &the_run()));
    assert_eq!(seen["allowed"], true, "{seen}");
    let mut ask = the_run();
    ask["execution_hash"] = json!("0");
    ask["request_key"] = json!("k-1");
    let said = refused(&open.call("tumult_submit_run", &ask));
    assert!(said.contains("this server has no daemon"), "{said}");
    let params = json!({
        "name": "tumult_run_experiment", "arguments": {"experiment_path": "fault.toon"},
    });
    let answer = open.request("tools/call", &params).to_string();
    assert!(answer.contains("sets TUMULT_DAEMON_URL"), "{answer}");
    assert!(!story.ran());
}

/// On a terminal without a daemon the check is the one of the CLI, in its
/// words, and the run stays what it was.
#[test]
fn over_stdio_the_dry_run_checks_as_the_cli_and_the_run_still_runs_here() {
    let story = Story::new();
    let mut server = story.setup.server_with(&[NO_RATE_LIMIT]);

    let seen = facts(&server.call("tumult_dry_run", json!({"experiment_path": "fault.toon"})));
    let lines = seen["plan"].as_array().expect("the lines of the plan");
    assert_eq!(lines[0], "=== DRY RUN ===", "{seen}");
    assert!(
        lines.contains(&json!("  1. echo-action (Action)")),
        "{seen}"
    );
    assert!(!story.ran());
    let asked = server.request(
        "tools/call",
        json!({
            "name": "tumult_run_experiment",
            "arguments": {"experiment_path": "fault.toon", "dry_run": true},
        }),
    );
    assert!(
        asked.to_string().contains("unknown field `dry_run`"),
        "{asked}"
    );
    assert!(!story.ran(), "an argument no tool has starts nothing");

    let ran = server.call(
        "tumult_run_experiment",
        json!({"experiment_path": "fault.toon", "no_ingest": true}),
    );
    assert!(!is_error(&ran), "{ran}");
    assert!(story.ran());
}
