//! What a release of a waiting run holds to when a file of the host, the
//! tool policy or another admin changes something at the wrong moment. The
//! server has the executor and the checks of the daemon, on a real lake.

use std::path::Path;

use serde_json::{json, Value};
use tumult_core::tool_policy::{AllowedStep, PolicyFile};
use tumult_lake::Store;

use crate::approval_binding::{
    detail_of, events, let_the_worker_go, run_that_holds_the_worker, waiting_run, waits_again,
    write, Tools, PLUGIN_TOON,
};
use crate::common::*;
use crate::one_approver::{approve, ask_t3, detail, ended, people, register, shown_with, People};

/// Change the policy file of `tools`.
pub(crate) fn change_policy(tools: &Tools, change: impl FnOnce(&mut PolicyFile)) {
    let bytes = std::fs::read(tools.policy_file()).expect("the policy file");
    let mut file = PolicyFile::from_bytes(&bytes).expect("a policy");
    change(&mut file);
    std::fs::write(tools.policy_file(), file.to_toon().expect("TOON")).expect("the policy file");
}

/// Let the policy of `tools` start the process steps of `toon`.
pub(crate) fn allow_steps_of(tools: &Tools, toon: &str) {
    let experiment = tumult_core::engine::parse_experiment(toon).expect("a definition");
    let providers = tumult_test_utils::providers_of(&experiment);
    change_policy(tools, |file| {
        file.allow_steps = providers.iter().filter_map(AllowedStep::exactly).collect();
    });
}

/// A server under the policy of `tools`, and a run of `toon` in `dev` that
/// olga asked for.
pub(crate) async fn asked(tools: &Tools, toon: &str) -> (People, String) {
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let registry_id = register(&p.srv.base, &p.olga, toon).await;
    let run_id = ask_t3(&p.srv.base, &p.olga, &registry_id, "dev").await;
    (p, run_id)
}

async fn release(p: &People, token: &str, run_id: &str, how: &str, body: Value) -> (u16, Value) {
    post_auth(
        &p.srv.base,
        &format!("/api/runs/{run_id}/{how}"),
        token,
        body,
    )
    .await
}

const WHY: &str = "orders are down, restore now";

pub(crate) async fn break_glass(p: &People, token: &str, run_id: &str) -> (u16, Value) {
    let body = json!({"justification": WHY});
    let body = shown_with(&p.srv.base, token, run_id, body).await;
    release(p, token, run_id, "break-glass", body).await
}

fn assert_changed(status: u16, body: &Value, what: &str) {
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "changed", "{body}");
    assert!(body["changed"].to_string().contains(what), "{body}");
}

// ── 2. The old page ──

/// root2 opened the page before the approval of root was voided. What the
/// page sends is what it showed, so the changed tool does not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_opened_before_the_request_changed_releases_nothing() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let root2 = add_scoped_token(&p.srv, "root2", "admin", &[]).await;
    let old_page = shown_with(base, &root2, &run_id, json!({})).await;
    tools.write("second");
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_changed(status, &body, "the tool admin-plugin");
    assert_eq!(body["binding"], 2, "{body}");

    let mut old_glass = old_page.clone();
    old_glass["justification"] = json!(WHY);
    for (how, sent) in [("approve", old_page), ("break-glass", old_glass)] {
        let (status, body) = release(&p, &root2, &run_id, how, sent).await;

        assert_eq!(status, 409, "{how}: {body}");
        assert_eq!(body["reason"], "read_again", "{how}: {body}");
        let waiting = detail(base, &p.olga, &run_id).await;
        let request = &waiting["approval"]["request"];
        assert_eq!(body["pin"], request["pin_hash"], "{how}: {body}");
        assert_eq!(body["binding"], request["binding"], "{how}: {body}");
        assert_eq!(body["tools"], request["tools"], "{how}: {body}");
        assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
        assert_eq!(waiting["approval"]["decisions"], json!([]), "{waiting}");
        assert_eq!(request["break_glass"], false, "{waiting}");
    }
    assert_eq!(tools.said(), "", "no step ran");

    let (status, body) = approve(base, &root2, &run_id).await;
    assert_eq!(status, 200, "the page of now releases it: {body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_that_does_not_say_what_it_saw_gets_the_values_to_read() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let shown = shown_with(&p.srv.base, &p.root, &run_id, json!({})).await;
    for (how, sent) in [
        ("approve", json!({})),
        ("approve", json!({"pin": shown["pin"]})),
        ("approve", json!({"binding": shown["binding"]})),
        ("break-glass", json!({"justification": WHY})),
    ] {
        let (status, body) = release(&p, &p.root, &run_id, how, sent).await;

        assert_eq!(status, 409, "{how}: {body}");
        assert_eq!(body["reason"], "read_again", "{how}: {body}");
        assert_eq!(body["pin"], shown["pin"], "{how}: {body}");
        assert_eq!(body["binding"], 1, "{how}: {body}");
    }
}

/// A secret changes no pin, so only the number of the binding tells the old
/// page from the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_secret_keeps_the_pin_and_raises_the_number_of_the_binding() {
    let tools = Tools::new();
    let secrets = tools.secret_folder("one");
    tools.list_secrets(&secrets);
    let toon = with_secret(&secrets);
    let (p, run_id) = asked(&tools, &toon).await;
    let base = &p.srv.base;
    let old_page = shown_with(base, &p.root, &run_id, json!({})).await;
    write(&secrets.join("token"), "two");

    let (status, body) = release(&p, &p.root, &run_id, "approve", old_page.clone()).await;
    assert_changed(status, &body, "a configuration or secret value");
    assert_eq!(body["pin"], old_page["pin"], "{body}");
    assert_eq!(body["binding"], 2, "{body}");
    let (status, body) = release(&p, &p.root, &run_id, "approve", old_page).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "read_again", "{body}");
}

/// [`PLUGIN_TOON`] that names the secret file `token` of `folder`.
pub(crate) fn with_secret(folder: &Path) -> String {
    format!(
        "secrets:\n  account:\n    token:\n      type: file\n      path: {}\n{PLUGIN_TOON}",
        folder.join("token").display()
    )
}

// ── 1. The k6 scripts ──

/// A k6 load of `script` and one step.
fn k6_toon(script: &Path) -> String {
    PLUGIN_TOON.replace(
        "method[1]:",
        &format!(
            "load:\n  tool: k6\n  script: \"{}\"\n  vus: 1\n  duration_s: 1.0\nmethod[1]:",
            script.display()
        ),
    )
}

fn mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("a mode");
}

/// The script imports a module; the module changes, the script does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_module_of_a_k6_script_refuses_the_approval() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let tools = Tools::new();
    let place = tempfile::tempdir().unwrap();
    let k6 = place.path().join("k6");
    tumult_test_utils::write_executable(&k6, "#!/bin/sh\nexit 0\n");
    env.set("TUMULT_K6_BINARY", &k6);
    let folder = place.path().join("load");
    let module = folder.join("lib/x.js");
    write(
        &folder.join("orders.js"),
        "import { x } from './lib/x.js';\n",
    );
    write(&module, "export const x = 1;\n");
    let close = || {
        mode(&folder.join("orders.js"), 0o444);
        mode(&module, 0o444);
        mode(&folder.join("lib"), 0o555);
        mode(&folder, 0o555);
    };
    close();
    change_policy(&tools, |file| file.load_scripts = vec![folder.clone()]);
    let (p, run_id) = asked(&tools, &k6_toon(&folder.join("orders.js"))).await;
    mode(&module, 0o644);
    write(&module, "export const x = 2;\n");
    close();

    let (status, body) = approve(&p.srv.base, &p.root, &run_id).await;

    mode(&folder, 0o755);
    mode(&folder.join("lib"), 0o755);
    assert_changed(status, &body, "k6 scripts of the load");
}

// ── 4. The evidence of a run of the daemon ──

/// olga reads the id of the running run and sends a journal with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_import_takes_the_place_of_the_journal_of_a_run_of_the_daemon() {
    let tools = Tools::new();
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let base = &p.srv.base;
    let run_id = run_that_holds_the_worker(&p).await;
    let running = detail(base, &p.olga, &run_id).await;
    let id = running["run"]["experiment_id"]
        .as_str()
        .unwrap_or_else(|| panic!("a running run has the id of its evidence: {running}"));
    let mut forged = tumult_lake::duckdb_store::sample_journal(
        id,
        tumult_core::types::ExperimentStatus::Completed,
    );
    forged.experiment_title = "forged".into();
    let import = json!({"journal": forged});

    let path = "/api/import/journal";
    let (while_it_ran, body) = post_auth(base, path, &p.olga, import.clone()).await;
    let done = let_the_worker_go(&p, &run_id).await;
    let (after, _) = post_auth(base, path, &p.olga, import).await;

    assert_eq!((while_it_ran, after), (409, 409), "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("the daemon"),
        "{body}"
    );
    assert_eq!(done["run"]["state"], "aborted", "{done}");
    assert_eq!(done["run"]["experiment_id"], id, "{done}");
    let rows = Store::at(&p.srv.db_path)
        .read_only()
        .unwrap()
        .query_json_rows("SELECT title, requested_by, approved_by FROM experiments WHERE requested_by IS NOT NULL")
        .unwrap();
    assert_eq!(
        rows,
        [json!({"title": "a step that waits", "requested_by": "olga", "approved_by": "root"})]
    );

    // Another journal still comes in, once.
    let other = tumult_lake::duckdb_store::sample_journal(
        "from-a-laptop",
        tumult_core::types::ExperimentStatus::Completed,
    );
    for ingested in [true, false] {
        let sent = json!({"journal": other});
        let (status, body) = post_auth(base, path, &p.olga, sent).await;
        assert_eq!(
            (status, &body["ingested"]),
            (200, &json!(ingested)),
            "{body}"
        );
    }
}

// ── 5. A process step ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_script_of_a_process_step_refuses_the_approval() {
    let tools = Tools::new();
    let script = tools.policy_file().with_file_name("fault.sh");
    write(&script, "echo one\n");
    let toon = format!(
        "
title: a script of the admin
method[1]:
  - name: fault
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[1]: \"{}\"
",
        script.display()
    );
    allow_steps_of(&tools, &toon);
    let (p, run_id) = asked(&tools, &toon).await;
    write(&script, "echo two\n");

    let (status, body) = approve(&p.srv.base, &p.root, &run_id).await;

    assert_changed(status, &body, "fault.sh' of step 'fault'");
}

// ── 6. An admin with environment scopes ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_admin_with_scopes_breaks_no_glass_for_an_unbound_run() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let petra = add_scoped_token(&p.srv, "petra", "admin", &["dev"]).await;

    let (status, body) = break_glass(&p, &petra, &run_id).await;

    assert_eq!(status, 403, "{body}");
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("every environment"), "{body}");
    let waiting = detail(&p.srv.base, &p.olga, &run_id).await;
    assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
    assert_eq!(tools.said(), "");
}

/// The emergency way: an admin starts the run they asked for, and the trail
/// says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_admin_breaks_the_glass_on_their_own_request_and_it_is_logged() {
    let tools = Tools::new();
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.root, PLUGIN_TOON).await;
    let run_id = ask_t3(base, &p.root, &registry_id, "dev").await;

    let (status, body) = break_glass(&p, &p.root, &run_id).await;

    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["requested_by"], "root", "{done}");
    assert_eq!(done["run"]["break_glass_by"], "root", "{done}");
    let words = "an admin let it start without an approval (break-glass)";
    assert_eq!(done["approval"]["note"], words, "{done}");
    assert_eq!(
        detail_of(&done, "overridden"),
        format!("{words}; note: {WHY}")
    );
}

// ── 7. A plan that can not be read any more ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_secret_that_can_not_be_read_any_more_refuses_the_approval_with_the_reason() {
    let tools = Tools::new();
    let secrets = tools.secret_folder("one");
    tools.list_secrets(&secrets);
    let (p, run_id) = asked(&tools, &with_secret(&secrets)).await;
    change_policy(&tools, |file| file.secret_sources = vec![]);

    let (unlisted, body) = approve(&p.srv.base, &p.root, &run_id).await;
    assert_eq!(unlisted, 422, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("sources:"),
        "{body}"
    );
    tools.list_secrets(&secrets);
    std::fs::remove_file(secrets.join("token")).unwrap();
    let (gone, body) = approve(&p.srv.base, &p.root, &run_id).await;

    assert_eq!(gone, 422, "{body}");
    let waiting = detail(&p.srv.base, &p.olga, &run_id).await;
    assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
}

// ── 8. Two releases at one moment ──

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_releases_at_one_moment_the_loser_is_told_so() {
    let p = people(spawn_server().await).await;
    let base = &p.srv.base;
    let root2 = add_scoped_token(&p.srv, "root2", "admin", &[]).await;
    let registry_id = register(base, &p.olga, RUN_TOON).await;
    for how in ["approve", "reject"].repeat(6) {
        let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;
        let sent = shown_with(base, &p.root, &run_id, json!({})).await;
        let other = if how == "reject" {
            json!({})
        } else {
            sent.clone()
        };

        let (one, two) = tokio::join!(
            release(&p, &p.root, &run_id, "approve", sent),
            release(&p, &root2, &run_id, how, other),
        );

        for (status, body) in [&one, &two] {
            assert!([200, 409].contains(status), "{how}: {body}");
        }
        assert!([one.0, two.0].contains(&200), "{how}: one of them wins");
        ended(base, &p.olga, &run_id).await;
    }
}

// ── 10. A changed plugin that is not listed yet ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_changed_after_the_approval_and_not_listed_yet_makes_the_run_wait() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let ahead = run_that_holds_the_worker(&p).await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    write(&tools.plugin().join("actions/say.sh"), "echo other\n");

    let_the_worker_go(&p, &ahead).await;
    let waiting = waits_again(base, &p.olga, &run_id).await;

    assert!(events(&waiting).contains(&"approval_voided"), "{waiting}");
    assert_eq!(waiting["run"]["error"], Value::Null, "{waiting}");
}

// ── 11. The parts of the tool policy that choose what runs ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_path_of_the_programs_voids_and_a_new_host_does_not() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    change_policy(&tools, |file| {
        file.http_hosts = vec!["orders.example".into()]
    });
    let (_, run) = post_auth(
        base,
        "/api/runs/dry-run",
        &p.olga,
        json!({"registry_id": detail(base, &p.olga, &run_id).await["run"]["registry_id"]}),
    )
    .await;
    let bound = detail(base, &p.olga, &run_id).await;
    assert_eq!(run["tools"], bound["approval"]["request"]["tools"]);
    let programs = tools.policy_file().with_file_name("programs");
    std::fs::create_dir(&programs).unwrap();
    change_policy(&tools, |file| {
        file.step_path = vec![
            programs.display().to_string(),
            "/usr/bin".into(),
            "/bin".into(),
        ];
    });

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_changed(status, &body, "the settings of the tool policy");
}

// ── 12. Who released it ──

/// The queue is full, so the approval stands and the run still waits.
#[tokio::test]
async fn no_glass_is_broken_where_an_approval_stands() {
    let (srv, hold) = spawn_server_with_held_activity().await;
    let p = people(srv).await;
    let base = &p.srv.base;
    let registry_id = register(base, &p.olga, RUN_TOON).await;
    let run_id = ask_t3(base, &p.olga, &registry_id, "prod").await;
    let reads = register(base, &p.olga, crate::runs::PROBE_ONLY_TOON).await;
    let mut waiting = Vec::new();
    loop {
        let ask = json!({"registry_id": reads});
        let (status, body) = post_auth(base, "/api/runs", &p.olga, ask).await;
        if status == 429 {
            break;
        }
        assert_eq!(status, 202, "{body}");
        waiting.push(body["run_id"].as_str().unwrap().to_string());
        assert!(waiting.len() < 20, "the queue never fills");
        if waiting.len() == 1 {
            hold.wait_until_entered().await;
        }
    }
    let (status, _) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 429);

    let (status, body) = break_glass(&p, &p.root, &run_id).await;

    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("can start already"),
        "{body}"
    );
    hold.release();
    for id in &waiting {
        ended(base, &p.olga, id).await;
    }
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["approved_by"], "root", "{done}");
    assert_eq!(done["run"]["break_glass_by"], Value::Null, "{done}");
}

// ── 14. The build of the daemon ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_native_plugin_is_bound_by_the_binary_of_the_daemon() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;

    let waiting = detail(&p.srv.base, &p.olga, &run_id).await;

    let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let bound = &waiting["approval"]["request"]["tools"]["tumult-hold"];
    let digest: String =
        sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(&exe))
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    let expected = format!("built in, sha256 {digest}");
    assert_eq!(bound, &json!(expected), "{waiting}");
}
