//! What an approval binds: the plan, its environment, its target and the
//! tools it uses. Each test runs the executor of the daemon on a real lake,
//! under a tool policy file that allows one plugin of the admin. The admin
//! changes the plugin and lists its new digest, so the policy lets it run:
//! only the approval says that it is another tool now.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tumult_lake::Store;

use crate::common::*;
use crate::one_approver::{approve, ask_t3, detail, ended, people, register, shown_with, People};

/// A run of the one action of the plugin of the admin.
pub(crate) const PLUGIN_TOON: &str = "
title: one step of a plugin of the admin
method[1]:
  - name: say-it
    activity_type: action
    provider:
      type: script
      plugin: admin-plugin
      function: say
rollbacks[1]:
  - name: rest
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: noop
      arguments:
        text: nothing to undo
";

/// The plugin of the admin and the policy file that lists it.
pub(crate) struct Tools {
    dir: tempfile::TempDir,
}

impl Tools {
    pub(crate) fn new() -> Self {
        let tools = Self {
            dir: tempfile::tempdir().expect("a folder for the tools"),
        };
        tools.write("first");
        tools
    }

    pub(crate) fn plugin(&self) -> PathBuf {
        self.dir.path().join("admin-plugin")
    }

    pub(crate) fn policy_file(&self) -> PathBuf {
        self.dir.path().join("policy").join("tools.toon")
    }

    /// The file the action writes when it runs.
    fn mark(&self) -> PathBuf {
        self.dir.path().join("mark")
    }

    /// Write the plugin so that its action writes `word`, and list the tree
    /// it has now.
    pub(crate) fn write(&self, word: &str) {
        let folder = self.plugin();
        write(
            &folder.join("plugin.toon"),
            "name: admin-plugin\nversion: 0.1.0\ndescription: A plugin of the admin\n\
             actions[1]:\n  - name: say\n    script: actions/say.sh\n    \
             description: Write a word\nprobes[0]:\n",
        );
        let script = format!("echo {word} >> '{}'\n", self.mark().display());
        write(&folder.join("actions/say.sh"), &script);
        self.list();
    }

    /// Allow the plugin with the tree it has now.
    fn list(&self) {
        let folder = self.plugin();
        let policy = self.dir.path().join("policy");
        std::fs::create_dir_all(&policy).expect("the folder of the policy");
        let _listed = tumult_test_utils::tool_policy_allowing_plugins(&policy, &[&folder], []);
    }

    /// List the plugin with a program that no machine has.
    pub(crate) fn need_a_missing_program(&self) {
        let manifest = self.plugin().join("plugin.toon");
        let text = std::fs::read_to_string(&manifest).expect("the manifest");
        let needs = text.replace(
            "    description: Write a word\n",
            "    description: Write a word\n    programs[1]: no-such-program\n",
        );
        assert_ne!(needs, text);
        write(&manifest, &needs);
        self.list();
    }

    /// Mark the action as one that gives the Docker socket to a container,
    /// and let the steps have `DOCKER_HOST`.
    pub(crate) fn need_the_docker_socket(&self) {
        let manifest = self.plugin().join("plugin.toon");
        let text = std::fs::read_to_string(&manifest).expect("the manifest");
        let needs = text.replace(
            "    description: Write a word\n",
            "    description: Write a word\n    programs[1]: docker\n    docker_socket: true\n",
        );
        assert_ne!(needs, text);
        write(&manifest, &needs);
        self.list();
        let bytes = std::fs::read(self.policy_file()).expect("the policy file");
        let mut file = tumult_core::tool_policy::PolicyFile::from_bytes(&bytes).expect("a policy");
        file.step_env = vec!["DOCKER_HOST".into()];
        std::fs::write(self.policy_file(), file.to_toon().expect("TOON")).expect("the policy file");
    }

    /// Withdraw the entry of the plugin.
    pub(crate) fn unlist(&self) {
        let policy = self.dir.path().join("policy");
        let _none = tumult_test_utils::tool_policy_allowing_plugins(&policy, &[], []);
    }

    /// The folder of the host that no answer may name.
    pub(crate) fn folder(&self) -> &str {
        self.dir.path().to_str().expect("a UTF-8 folder")
    }

    /// A folder with the secret file `token`, which holds `value`.
    pub(crate) fn secret_folder(&self, value: &str) -> PathBuf {
        let folder = self.dir.path().join("secrets");
        write(&folder.join("token"), value);
        folder
    }

    /// Let a run read the files of `folder` too.
    pub(crate) fn list_secrets(&self, folder: &Path) {
        let bytes = std::fs::read(self.policy_file()).expect("the policy file");
        let mut file = tumult_core::tool_policy::PolicyFile::from_bytes(&bytes).expect("a policy");
        file.secret_sources = vec![folder.display().to_string()];
        std::fs::write(self.policy_file(), file.to_toon().expect("TOON")).expect("the policy file");
    }

    /// The words the action wrote, one for each time it ran.
    pub(crate) fn said(&self) -> String {
        std::fs::read_to_string(self.mark()).unwrap_or_default()
    }
}

pub(crate) fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    std::fs::write(path, text).expect("the file");
}

pub(crate) async fn waiting_run(tools: &Tools) -> (People, String) {
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let registry_id = register(&p.srv.base, &p.olga, PLUGIN_TOON).await;
    let run_id = ask_t3(&p.srv.base, &p.olga, &registry_id, "dev").await;
    (p, run_id)
}

/// The events of the audit trail of the run `body`, in order.
pub(crate) fn events(body: &Value) -> Vec<&str> {
    body["audit"]
        .as_array()
        .expect("the audit trail")
        .iter()
        .filter_map(|event| event["event"].as_str())
        .collect()
}

/// The detail of the first `event` in the trail of the run `body`.
pub(crate) fn detail_of<'a>(body: &'a Value, event: &str) -> &'a str {
    body["audit"]
        .as_array()
        .expect("the audit trail")
        .iter()
        .find(|row| row["event"] == event)
        .and_then(|row| row["detail"].as_str())
        .unwrap_or_else(|| panic!("no {event} in {body}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_that_changed_since_the_request_refuses_the_approval_and_the_run_waits() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    tools.write("second");

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "changed", "{body}");
    assert_eq!(body["changed"], json!(["the tool admin-plugin"]), "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("the tool admin-plugin changed"), "{body}");
    assert!(!error.contains(tools.folder()), "{body}");
    let waiting = detail(base, &p.olga, &run_id).await;
    assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
    assert_eq!(waiting["approval"]["decisions"], json!([]), "{waiting}");
    assert!(events(&waiting).contains(&"request_changed"), "{waiting}");
    assert_eq!(tools.said(), "", "no step ran");

    // A new approval binds the tool as it is now, and the run starts.
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(tools.said(), "second\n");
}

/// The approval is on record and the run is queued behind another one when
/// the tool changes, so only the check at the start can see it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_that_changed_after_the_approval_voids_it_when_the_run_starts() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let ahead = run_that_holds_the_worker(&p).await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    tools.write("second");

    let_the_worker_go(&p, &ahead).await;
    let waiting = waits_again(base, &p.olga, &run_id).await;

    assert_eq!(tools.said(), "", "no step ran");
    assert_eq!(waiting["run"]["error"], Value::Null, "{waiting}");
    let voided = detail_of(&waiting, "approval_voided");
    assert!(voided.contains("the tool admin-plugin changed"), "{voided}");
    assert_eq!(waiting["approval"]["decisions"][0]["approver"], "root");
    assert_eq!(waiting["approval"]["decisions"][0]["decision"], "voided");
    assert_eq!(waiting["approval"]["request"]["approved_count"], 0);

    // The same admin may give the new approval.
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(tools.said(), "second\n");
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    assert!(reader.verify_run_audit_chain(&run_id).unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn break_glass_starts_no_tool_that_changed_since_the_request() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    tools.write("second");
    let path = format!("/api/runs/{run_id}/break-glass");
    let why = json!({"justification": "orders are down, restore now"});

    let (status, body) = post_auth(
        base,
        &path,
        &p.root,
        shown_with(base, &p.root, &run_id, why.clone()).await,
    )
    .await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "changed", "{body}");
    let waiting = detail(base, &p.olga, &run_id).await;
    assert_eq!(waiting["approval"]["request"]["break_glass"], false);

    let (status, body) = post_auth(
        base,
        &path,
        &p.root,
        shown_with(base, &p.root, &run_id, why).await,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert!(events(&done).contains(&"overridden"), "{done}");
    assert_eq!(done["run"]["requested_by"], "olga", "{done}");
    assert_eq!(done["run"]["approved_by"], Value::Null, "{done}");
    assert_eq!(done["run"]["break_glass_by"], "root", "{done}");
}

/// The admin withdrew the entry of the plugin while the run waited: no one
/// is asked to approve a run that can not start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_run_that_can_not_start_any_more_is_not_approved_and_keeps_waiting() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    tools.unlist();

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 422, "{body}");
    assert_eq!(body["refusals"][0]["rule"], "definition", "{body}");
    assert!(body["error"].as_str().unwrap().contains("admin-plugin"));
    let waiting = detail(base, &p.olga, &run_id).await;
    assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
    assert_eq!(waiting["approval"]["decisions"], json!([]), "{waiting}");
    assert!(!events(&waiting).contains(&"request_changed"), "{waiting}");

    tools.write("first");
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "the entry is back: {body}");
}

/// The request says which tools the approval binds, and no folder of the
/// host.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_request_names_its_tools_with_their_digests() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;

    let waiting = detail(&p.srv.base, &p.olga, &run_id).await;

    let digest = tumult_plugin::tree::folder_digest(&tools.plugin()).unwrap();
    let bound = &waiting["approval"]["request"]["tools"];
    assert_eq!(bound["admin-plugin"], digest, "{waiting}");
    assert!(bound["tumult-hold"].is_string(), "{waiting}");
    assert!(!waiting.to_string().contains(tools.folder()), "{waiting}");
}

/// The run record and the lake row of its journal say who asked for the
/// run and who approved it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_run_and_its_journal_name_who_asked_and_who_approved() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");

    let done = ended(base, &p.olga, &run_id).await;

    assert_eq!(done["run"]["requested_by"], "olga", "{done}");
    assert_eq!(done["run"]["approved_by"], "root", "{done}");
    assert_eq!(done["run"]["break_glass_by"], Value::Null, "{done}");
    let id = done["run"]["experiment_id"].as_str().unwrap();
    let rows = Store::at(&p.srv.db_path)
        .read_only()
        .unwrap()
        .query_json_rows_bound(
            "SELECT requested_by, approved_by, break_glass_by FROM experiments \
             WHERE experiment_id = ?",
            &[id],
        )
        .unwrap();
    assert_eq!(
        rows,
        [json!({"requested_by": "olga", "approved_by": "root", "break_glass_by": null})]
    );
}

/// An agent is its user: the token for MCP of an admin asks for a run, and
/// no token for MCP approves one or breaks the glass.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_for_mcp_neither_approves_a_run_nor_breaks_the_glass() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let ask = json!({"name": "agent of root", "kind": "mcp"});
    let (status, made) = post_auth(base, "/api/tokens", &p.root, ask).await;
    assert_eq!(status, 201, "{made}");
    let agent = made["token"].as_str().unwrap();

    let (approved, _) = approve(base, agent, &run_id).await;
    let path = format!("/api/runs/{run_id}/break-glass");
    let why = json!({"justification": "orders are down, restore now"});
    let (broken, _) = post_auth(base, &path, agent, why).await;

    assert_eq!((approved, broken), (401, 401));
    let waiting = detail(base, &p.olga, &run_id).await;
    assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
    assert_eq!(waiting["approval"]["decisions"], json!([]), "{waiting}");
}

/// A request that an older version stored knows no tools. It keeps its pin
/// over the plan, and its approval binds the tools of now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_approval_of_a_request_of_an_older_version_binds_the_tools_it_finds() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let old_pin = tumult_lake::approval_pin(&tumult_lake::CanonicalPin {
        definition_toon: PLUGIN_TOON,
        params: &std::collections::BTreeMap::new(),
        env: "dev",
        target: None,
        tools: None,
    });
    let id = run_id.clone();
    exec_write(&p.srv, move |writer| {
        let sql = format!(
            "UPDATE approval_requests SET tools = NULL, pin_hash = '{old_pin}' \
             WHERE run_id = '{id}'"
        );
        writer
            .execute(&sql, [])
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    let digest = tumult_plugin::tree::folder_digest(&tools.plugin()).unwrap();
    let request = &done["approval"]["request"];
    assert_eq!(request["tools"]["admin-plugin"], digest, "{done}");
    let pin = request["pin_hash"].as_str().unwrap();
    assert!(detail_of(&done, "approved").contains(pin), "{done}");
}

/// A run of one step that holds the one worker of the test server until
/// [`let_the_worker_go`], asked for by olga and approved by root.
pub(crate) async fn run_that_holds_the_worker(p: &People) -> String {
    let toon = "
title: a step that waits
method[1]:
  - name: wait
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 600
";
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, toon).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "dev").await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    for _ in 0..1200 {
        if detail(base, &p.olga, &run_id).await["run"]["state"] == "running" {
            return run_id;
        }
        // sleep: poll interval while the worker takes the run
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the run did not start");
}

/// Stop the run of [`run_that_holds_the_worker`], and give its detail once
/// it ended.
pub(crate) async fn let_the_worker_go(p: &People, run_id: &str) -> Value {
    let path = format!("/api/runs/{run_id}/stop");
    // The answer is not looked at: the run may end before the stop is on
    // record. That it ended is what counts.
    let _answer = post_auth(&p.srv.base, &path, &p.olga, json!({})).await;
    ended(&p.srv.base, &p.olga, run_id).await
}

/// The detail of the run once it waits for an approval again.
pub(crate) async fn waits_again(base: &str, token: &str, run_id: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..1200 {
        last = detail(base, token, run_id).await;
        if last["run"]["state"] == "pending_approval" {
            return last;
        }
        // sleep: poll interval while the worker looks at the run
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the run does not wait again: {last}");
}
