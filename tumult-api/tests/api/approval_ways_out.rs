//! Who sees the digest of a file, and that a run that waits can always be
//! released, or says what else to do. The server has the executor and the
//! checks of the daemon where a test needs them, on a real lake.

use std::path::Path;

use serde_json::{json, Value};
use tumult_lake::{ApprovalDecision, NewBinding, Refusal, Store, StoreError};

use crate::approval_binding::{
    detail_of, events, let_the_worker_go, run_that_holds_the_worker, waiting_run, waits_again,
    write, Tools, PLUGIN_TOON,
};
use crate::approval_review::{allow_steps_of, asked, break_glass, change_policy, with_secret};
use crate::auth_approvals::login;
use crate::common::*;
use crate::one_approver::{approve, ask_t3, detail, ended, people, register, shown_with, People};

/// One `process` step that runs `sh` on the file `argument`.
fn process_toon(argument: &Path) -> String {
    format!(
        "
title: a process step
method[1]:
  - name: look
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[1]: \"{}\"
",
        argument.display()
    )
}

async fn dry_run(p: &People, token: &str, body: Value) -> Value {
    let (status, body) = post_auth(&p.srv.base, "/api/runs/dry-run", token, body).await;
    assert_eq!(status, 200, "{body}");
    body
}

// ── The digest of a file ──

/// An import registers a definition that no one judged. The dry run of it
/// says the same of a file that is there and of one that is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_of_a_refused_step_tells_nothing_of_the_file_it_names() {
    let tools = Tools::new();
    let secret = tools.policy_file().with_file_name("db-pin");
    write(&secret, "4711");
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let mut answers = Vec::new();
    for (day, file) in [("c1", secret), ("c2", "/no/such/file".into())] {
        let toon = process_toon(&file);
        let import = json!({
            "toon": format!("title: {day}\nexperiments[1]:\n  - path: a.toon\n"),
            "experiments": {"a.toon": toon},
            "campaign": {
                "id": day, "started_at_ns": 1, "ended_at_ns": 2, "stopped": true, "runs": [],
            },
        });
        let (status, body) = post_auth(&p.srv.base, "/api/import/gameday", &p.olga, import).await;
        assert_eq!(status, 200, "{body}");
        let id = tumult_lake::definition_id(&tumult_lake::definition_hash(&toon));
        let body = dry_run(&p, &p.olga, json!({"registry_id": id, "env": "dev"})).await;
        assert_eq!(body["allowed"], false, "{body}");
        assert_eq!(body["refusals"][0]["rule"], "tool.process_not_listed");
        answers.push((body["tools"].clone(), body["refusals"].clone()));
    }

    assert_eq!(answers[0].0, json!({}));
    assert_eq!(answers[0], answers[1]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_digest_goes_to_one_who_could_see_a_run_of_the_plan() {
    let tools = Tools::new();
    let file = tools.policy_file().with_file_name("fault.sh");
    write(&file, "echo one\n");
    let toon = process_toon(&file);
    allow_steps_of(&tools, &toon);
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let registry_id = register(&p.srv.base, &p.olga, &toon).await;
    let pia = add_scoped_token(&p.srv, "pia", "operator", &["dev"]).await;
    let ask = json!({"registry_id": registry_id});

    let seen = dry_run(&p, &p.olga, ask.clone()).await;
    let scoped = dry_run(&p, &pia, ask.clone()).await;
    let lena = add_scoped_token(&p.srv, "lena", "operator", &["lab"]).await;
    let (status, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &lena, ask).await;

    assert!(
        seen["tools"]["file 1 of method step 1"].is_string(),
        "{seen}"
    );
    // With no environment named it is a run in `dev`, as the request of it.
    let rule = &scoped["refusals"][0]["rule"];
    assert_eq!(rule, "execution.not_bound", "{scoped}");
    assert_eq!(scoped["tools"], json!({}), "{scoped}");
    assert_eq!(status, 403, "{body}");
}

// ── A file that keeps changing ──

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_growing_log_holds_an_approval_by_its_name_and_no_break_glass() {
    let tools = Tools::new();
    let log = tools.policy_file().with_file_name("app.log");
    write(&log, "true\n");
    let toon = process_toon(&log);
    allow_steps_of(&tools, &toon);
    let (p, run_id) = asked(&tools, &toon).await;
    let base = &p.srv.base;
    let grows = |n: u32| write(&log, &format!("true # {n}\n"));

    for n in 0..2 {
        grows(n);
        let (status, body) = approve(base, &p.root, &run_id).await;
        assert_eq!(status, 409, "{body}");
        let named = format!(
            "the file of the argument '{}' of step 'look'",
            log.display()
        );
        assert_eq!(body["changed"], json!([named]), "{body}");
        let error = body["error"].as_str().unwrap();
        assert!(error.contains("let the program open it itself"), "{body}");
    }
    // It grows before the glass is broken, and again before the run starts.
    let ahead = run_that_holds_the_worker(&p).await;
    grows(2);
    let (status, body) = break_glass(&p, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let named = format!(
        "the file of the argument '{}' of step 'look'",
        log.display()
    );
    assert_eq!(body["changed"], json!([named]), "{body}");
    grows(3);
    let_the_worker_go(&p, &ahead).await;

    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(done["run"]["break_glass_by"], "root", "{done}");
    let bound = events(&done)
        .iter()
        .filter(|event| **event == "files_bound_again")
        .count();
    assert_eq!(bound, 2, "{done}");
    assert!(detail_of(&done, "files_bound_again").contains("app.log"));
}

/// Between the approval and the start, a file voids the approval as any tool
/// does, and a changed plugin voids a broken glass.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_before_the_start_stops_an_approved_file_and_a_plugin_under_broken_glass() {
    let tools = Tools::new();
    let log = tools.policy_file().with_file_name("app.log");
    write(&log, "true\n");
    let toon = process_toon(&log);
    allow_steps_of(&tools, &toon);
    let (p, approved) = asked(&tools, &toon).await;
    let base = &p.srv.base;
    let plugin = register(base, &p.olga, PLUGIN_TOON).await;
    let glass = ask_t3(base, &p.olga, &plugin, "dev").await;
    let ahead = run_that_holds_the_worker(&p).await;
    assert_eq!(approve(base, &p.root, &approved).await.0, 200);
    assert_eq!(break_glass(&p, &p.root, &glass).await.0, 200);
    write(&log, "true # more\n");
    tools.write("second");

    let_the_worker_go(&p, &ahead).await;

    for run_id in [&approved, &glass] {
        let waiting = waits_again(base, &p.olga, run_id).await;
        assert!(events(&waiting).contains(&"approval_voided"), "{waiting}");
        assert_eq!(waiting["run"]["error"], Value::Null, "{waiting}");
    }
    assert_eq!(tools.said(), "");
}

/// The entry of the step ends between the release and the start. The file
/// did not change, so the trail gives the reason of the policy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_entry_that_ended_before_the_start_is_named_and_no_file_is() {
    for glass in [false, true] {
        let tools = Tools::new();
        let log = tools.policy_file().with_file_name("app.log");
        write(&log, "true\n");
        let toon = process_toon(&log);
        allow_steps_of(&tools, &toon);
        let (p, run_id) = asked(&tools, &toon).await;
        let ahead = run_that_holds_the_worker(&p).await;
        let (status, body) = if glass {
            break_glass(&p, &p.root, &run_id).await
        } else {
            approve(&p.srv.base, &p.root, &run_id).await
        };
        assert_eq!(status, 200, "{body}");
        change_policy(&tools, |policy| {
            for entry in &mut policy.allow_steps {
                entry.expires = Some("2020-01-01".into());
            }
        });

        let_the_worker_go(&p, &ahead).await;

        let waiting = waits_again(&p.srv.base, &p.olga, &run_id).await;
        let voided = detail_of(&waiting, "approval_voided");
        assert!(voided.contains("its permission ended on"), "{voided}");
        assert!(!voided.contains("the file of"), "{voided}");
        assert!(
            voided.contains("is void, the request binds pin"),
            "{voided}"
        );
    }
}

/// Another tool still stops the run, also next to a file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_file_lets_no_changed_program_through_a_broken_glass() {
    let tools = Tools::new();
    let file = tools.policy_file().with_file_name("app.log");
    write(&file, "true\n");
    let toon = process_toon(&file);
    allow_steps_of(&tools, &toon);
    let (p, run_id) = asked(&tools, &toon).await;
    write(&file, "true # more\n");
    change_policy(&tools, |policy| policy.step_env = vec!["REGION".into()]);

    let (status, body) = break_glass(&p, &p.root, &run_id).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "changed", "{body}");
    assert_eq!(body["changed"].as_array().unwrap().len(), 2, "{body}");
}

// ── The ways out ──

/// An approval that version 3.1.1 stored for a run that asked for two.
async fn one_of_two_approvals(p: &People, run_id: &str, approver: &'static str) {
    let id = run_id.to_string();
    exec_write(&p.srv, move |writer| {
        let quorum =
            format!("UPDATE approval_requests SET quorum_required = 2 WHERE run_id = '{id}'");
        writer.execute(&quorum, []).map_err(|e| e.to_string())?;
        writer
            .insert_approval_decision(&ApprovalDecision {
                run_id: id.clone(),
                approver: approver.into(),
                decision: "approved".into(),
                note: None,
                decided_at_ns: 1,
                outside_production: false,
            })
            .map_err(|e| e.to_string())
    })
    .await;
}

/// How root gets the waiting run `run_id` going when they try the ways in
/// the order `ways`: `approve`, `break-glass`, or `neither`, when both say
/// why and neither points to the other.
async fn way_out(
    p: &People,
    run_id: &str,
    state: &str,
    ways: [&'static str; 2],
    before: &dyn Fn(),
) -> &'static str {
    let mut texts = Vec::new();
    for way in ways {
        before();
        let (status, body) = if way == "approve" {
            approve(&p.srv.base, &p.root, run_id).await
        } else {
            break_glass(p, &p.root, run_id).await
        };
        if status == 200 {
            return way;
        }
        let text = body["error"].as_str().unwrap_or_default().to_string();
        assert!(text.len() > 20, "{state}: {body}");
        texts.push((way, text));
    }
    for (way, text) in &texts {
        let other = if *way == "approve" {
            "break-glass"
        } else {
            "approve it"
        };
        assert!(!text.contains(other), "{state}: {texts:?}");
    }
    "neither"
}

const APPROVE_FIRST: [&str; 2] = ["approve", "break-glass"];
const GLASS_FIRST: [&str; 2] = ["break-glass", "approve"];

/// Walk the runs of `toon` that wait on `p`: with no approval, and with one
/// of root and one of another admin on record. The first three try an
/// approval first, the last three break-glass.
async fn walk(
    p: &People,
    toon: &str,
    state: &str,
    comes: &dyn Fn(),
    before: &dyn Fn(),
) -> Vec<&'static str> {
    let registry_id = register(&p.srv.base, &p.olga, toon).await;
    let mut runs = Vec::new();
    let approvers = [None, Some("root"), Some("root2")];
    for approver in approvers.into_iter().chain(approvers) {
        let run_id = ask_t3(&p.srv.base, &p.olga, &registry_id, "prod").await;
        if let Some(approver) = approver {
            one_of_two_approvals(p, &run_id, approver).await;
        }
        runs.push(run_id);
    }
    comes();
    let mut ways = Vec::new();
    for (n, run_id) in runs.into_iter().enumerate() {
        let order = if n < approvers.len() {
            APPROVE_FIRST
        } else {
            GLASS_FIRST
        };
        ways.push(way_out(p, &run_id, state, order, before).await);
        if ways.last() != Some(&"neither") {
            ended(&p.srv.base, &p.olga, &run_id).await;
        }
    }
    ways
}

const NOTHING: &dyn Fn() = &|| ();

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_no_rule_holds_is_approved_with_and_without_an_old_approval() {
    let p = people(spawn_server().await).await;
    let ways = walk(&p, RUN_TOON, "clear", NOTHING, NOTHING).await;
    let glass = "break-glass";
    // An approval on record can start the run, so it needs no break-glass.
    assert_eq!(
        ways,
        ["approve", "approve", "approve", glass, "approve", "approve"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_a_rule_holds_starts_by_break_glass_with_and_without_an_old_approval() {
    let off = "[autopilot]\nenabled = false\n";
    let turned_off = people(spawn_server_with_autopilot_policy(off, &[]).await).await;
    let broken = people(spawn_server_with_a_broken_autopilot_policy().await).await;
    let frozen = people(crate::slo_freeze_approvals::server_in_freeze().await).await;
    for (state, p, toon) in [
        ("turned off", &turned_off, RUN_TOON),
        ("broken", &broken, RUN_TOON),
        ("frozen", &frozen, crate::slo_freeze_approvals::NAMING),
    ] {
        let ways = walk(p, toon, state, NOTHING, NOTHING).await;
        assert_eq!(ways, ["break-glass"; 6], "{state}");
    }
}

/// No one approves their own run, so an approval of another admin on record
/// is no way out for the one who asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_admin_who_asked_for_the_run_has_break_glass_next_to_an_old_approval() {
    let p = people(spawn_server().await).await;
    let registry_id = register(&p.srv.base, &p.root, RUN_TOON).await;
    let run_id = ask_t3(&p.srv.base, &p.root, &registry_id, "prod").await;
    one_of_two_approvals(&p, &run_id, "root2").await;

    let way = way_out(&p, &run_id, "their own run", APPROVE_FIRST, NOTHING).await;

    assert_eq!(way, "break-glass");
    ended(&p.srv.base, &p.olga, &run_id).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_keeps_changing_leaves_break_glass_with_and_without_an_old_approval() {
    let tools = Tools::new();
    let log = tools.policy_file().with_file_name("app.log");
    write(&log, "true\n");
    let toon = process_toon(&log);
    allow_steps_of(&tools, &toon);
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let line = std::cell::Cell::new(0);
    let grows = || {
        line.set(line.get() + 1);
        write(&log, &format!("true # {}\n", line.get()));
    };

    let ways = walk(&p, &toon, "a growing file", NOTHING, &grows).await;

    assert_eq!(ways, ["break-glass"; 6]);
}

/// What no release can lift says what to do, and points to no other
/// release.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_that_can_not_run_says_so_to_both_ways_with_and_without_an_old_approval() {
    let tools = Tools::new();
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let refused = walk(&p, PLUGIN_TOON, "refused", &|| tools.unlist(), NOTHING).await;
    assert_eq!(refused, ["neither"; 6]);

    let tools = Tools::new();
    let secrets = tools.secret_folder("one");
    tools.list_secrets(&secrets);
    let p = people(spawn_server_under_the_policy_file(tools.policy_file()).await).await;
    let toon = with_secret(&secrets);
    let gone = || std::fs::remove_file(secrets.join("token")).unwrap();
    let unreadable = walk(&p, &toon, "no secret", &gone, NOTHING).await;
    assert_eq!(unreadable, ["neither"; 6]);
}

// ── A late rebind ──

/// What root2, who saw a tool change, binds the waiting run `run_id` to.
async fn rebind_of_root2(p: &People, run_id: &str) -> NewBinding {
    let read = detail(&p.srv.base, &p.root, run_id).await["approval"]["request"].clone();
    let reader = Store::at(&p.srv.db_path).read_only().unwrap();
    let pin = read["pin_hash"].as_str().unwrap().to_string();
    NewBinding {
        run_id: run_id.to_string(),
        old: tumult_lake::BoundTo {
            pin: pin.clone(),
            binding: read["binding"].as_i64().unwrap(),
        },
        pin_hash: pin,
        tools: serde_json::from_value(read["tools"].clone()).unwrap(),
        tier: "T3".into(),
        execution_hash: reader.run_execution_hash(run_id).unwrap().unwrap(),
        event: "request_changed",
        detail: "a tool changed".into(),
        actor: Some("root2".into()),
        by_the_worker: false,
    }
}

/// The approval of root is stored, and root2 binds the run again before it
/// is queued: the run waits, and root is told to read it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rebind_between_the_approval_and_the_queue_leaves_the_run_waiting() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let rebind = rebind_of_root2(&p, &run_id).await;
    let shown = shown_with(base, &p.root, &run_id, json!({})).await;
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let path = format!("/api/runs/{run_id}/approve");
    let approves = post_auth(base, &path, &p.root, shown);
    // One write after the other looks for the approval, so one of them is
    // next on the writer when it is there, before the run is queued.
    let rebinds = async {
        while !done.load(std::sync::atomic::Ordering::SeqCst) {
            let (rebind, id, done) = (rebind.clone(), run_id.clone(), done.clone());
            let lake = p.srv.db_path.clone();
            exec_write(&p.srv, move |writer| {
                let reader = Store::at(&lake).read_only().map_err(|e| e.to_string())?;
                let decisions = reader.approval_decisions(&id).map_err(|e| e.to_string())?;
                if decisions.is_empty() {
                    return Ok(());
                }
                tokio::task::block_in_place(|| {
                    // sleep: the dispatch reads the binding while the writer is held
                    std::thread::sleep(std::time::Duration::from_secs(3));
                });
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                writer.bind_again(&rebind).map_err(|e| e.to_string())
            })
            .await;
        }
    };
    let ((status, body), ()) = tokio::join!(approves, rebinds);

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "read_again", "{body}");
    assert_eq!(body["binding"], 2, "{body}");
    let waiting = detail(base, &p.olga, &run_id).await;
    assert_eq!(waiting["run"]["state"], "pending_approval", "{waiting}");
    assert_eq!(waiting["approval"]["decisions"][0]["decision"], "voided");
    assert!(!events(&waiting).contains(&"dispatch_queued"), "{waiting}");
    assert_eq!(approve(base, &p.root, &run_id).await.0, 200);
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
}

/// Two admins release at once and a tool changes between what they read.
/// The first queues the run; the rebind of the second comes after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_rebind_leaves_a_run_that_another_admin_released() {
    let tools = Tools::new();
    let (p, run_id) = waiting_run(&tools).await;
    let base = &p.srv.base;
    let ahead = run_that_holds_the_worker(&p).await;
    let rebind = rebind_of_root2(&p, &run_id).await;
    assert_eq!(approve(base, &p.root, &run_id).await.0, 200);

    exec_write(&p.srv, move |writer| {
        let late = writer.bind_again(&rebind);
        let refused = matches!(
            late,
            Err(StoreError::Refused {
                reason: Refusal::NotAwaitingApproval
            })
        );
        refused.then_some(()).ok_or_else(|| format!("{late:?}"))
    })
    .await;

    let queued = detail(base, &p.olga, &run_id).await;
    assert_eq!(queued["run"]["state"], "queued", "{queued}");
    let_the_worker_go(&p, &ahead).await;
    let done = ended(base, &p.olga, &run_id).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(tools.said(), "first\n");
}

// ── A stop that comes too late ──

async fn stop(p: &People, run_id: &str) -> (u16, Value) {
    let path = format!("/api/runs/{run_id}/stop");
    post_auth(&p.srv.base, &path, &p.olga, json!({})).await
}

/// The answer to a stop of the run `run_id` that is sent while a job holds the
/// single writer: it reads the state of now, and its write comes after `ends`,
/// which ends the run.
///
/// The person who stops has a `session`. A request with a token first writes
/// when the token was used, so it would wait for the job before it reads.
async fn stop_while_it_ends(
    p: &People,
    session: &str,
    run_id: &str,
    ends: impl FnOnce(&tumult_lake::Writer) -> Result<(), StoreError> + Send + 'static,
) -> (u16, Value) {
    let (entered, waits) = std::sync::mpsc::channel();
    let job = exec_write(&p.srv, move |writer| {
        entered.send(()).unwrap();
        // sleep: the stop reads the state while the writer is held
        std::thread::sleep(std::time::Duration::from_secs(3));
        ends(writer).map_err(|e| e.to_string())
    });
    let late = async {
        tokio::task::spawn_blocking(move || waits.recv().unwrap())
            .await
            .unwrap();
        let sent = reqwest::Client::new()
            .post(format!("{}/api/runs/{run_id}/stop", p.srv.base))
            .header("Cookie", format!("kro_session={session}"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        (sent.status().as_u16(), sent.json().await.unwrap())
    };
    let ((), answer) = tokio::join!(job, late);
    answer
}

/// The cookie of a person who signed in and may stop a run.
async fn session_of_an_operator(p: &People) -> String {
    add_user(&p.srv, "stan", "stan-password-1", "operator", false).await;
    let (status, body, cookie) = login(&p.srv.base, "stan", "stan-password-1").await;
    assert_eq!(status, 200, "{body}");
    cookie.expect("a session")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_of_a_run_that_ends_at_the_same_moment_says_how_it_ended() {
    let p = people(spawn_server().await).await;
    let session = session_of_an_operator(&p).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    for (state, error) in [
        (
            "passed",
            "this run ended already, so there is nothing to stop",
        ),
        (
            "rollback_pending",
            "the run ended and waits for its rollback; retry it",
        ),
        (
            "orphaned",
            "an earlier process of the daemon left the run; its rollback comes first",
        ),
    ] {
        let run_id = ask_t3(&p.srv.base, &p.olga, &registry_id, "prod").await;
        let id = run_id.clone();
        let at_once = stop_while_it_ends(&p, &session, &run_id, move |writer| {
            let sql = format!("UPDATE runs SET state = '{state}' WHERE id = '{id}'");
            writer.execute(&sql, []).map(drop)
        })
        .await;
        let after = stop(&p, &run_id).await;

        for (status, body) in [at_once, after] {
            assert_eq!(status, 409, "{body}");
            assert_eq!(body, json!({"error": error, "state": state}));
        }
    }
}

/// The run ends between the read and the write of the stop, so the write is
/// refused. That is no error of the daemon. More than one round: a stop that
/// is slower than the job that waits for it reads the end itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_that_meets_the_end_of_a_run_is_no_error_of_the_daemon() {
    let p = people(spawn_server().await).await;
    let session = session_of_an_operator(&p).await;
    let registry_id = register(&p.srv.base, &p.olga, RUN_TOON).await;
    for round in 0..3 {
        let run_id = ask_t3(&p.srv.base, &p.olga, &registry_id, "prod").await;
        let id = run_id.clone();

        let (status, body) = stop_while_it_ends(&p, &session, &run_id, move |writer| {
            writer.finish_run(&id, "expired", None, Some("not_needed"), None)
        })
        .await;

        assert_eq!(status, 409, "{round}: {body}");
        let told = json!({"error": "this run ended already, so there is nothing to stop", "state": "expired"});
        assert_eq!(body, told, "{round}");
    }
}
