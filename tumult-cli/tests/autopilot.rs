//! `tumult autopilot` as a person runs it. Only a run that started counts
//! for the cooldown and the daily budget. `approve` and `deny` take the
//! full id of a decision, or the start of it that `status` shows.
//!
//! Each test has a home and a lake of its own in a temp dir. The service
//! `ledger` has a change event, so each pass makes one decision for it. The
//! playbook of that decision only runs `echo` and `true`.
#![cfg(unix)]

mod lab;

use lab::{fatal_error, Lab};
use tumult_lake::{AnalyticsStore, DecisionRecord};

/// The service of the tests, with a tier that may enact.
const TOPOLOGY: &str = "[[service]]\nname = \"ledger\"\ntier = \"service\"\n";

/// The fault class of the playbook, trusted from the start.
const TRUSTED: &str = "\n[[autopilot.pretrusted]]\n\
     plugin = \"tumult-containers\"\naction = \"kill-container\"\ntier = \"service\"\n";

/// The playbook for the change on `ledger`.
const PLAYBOOK_ENTRY: &str = "\n[[autopilot.playbook]]\n\
     plugin = \"tumult-containers\"\naction = \"kill-container\"\nservice = \"ledger\"\n\
     experiment = \"playbook.toon\"\n";

/// A playbook whose guard probe prints `guard`. The guard sees the blast
/// only when it prints `ok`.
fn playbook(guard: &str) -> String {
    format!(
        r#"title: Ledger playbook
description: Runs only echo and true
target:
  system: ledger
  environment: test
steady_state_hypothesis:
  title: The service answers
  probes[1]:
    - name: answer
      activity_type: probe
      provider:
        type: process
        path: echo
        arguments[1]: "ok"
        timeout_s: 5
      tolerance:
        type: regex
        pattern: "^ok"
guards[1]:
  - name: watch
    probe:
      name: watch-probe
      activity_type: probe
      provider:
        type: process
        path: echo
        arguments[1]: "{guard}"
        timeout_s: 5
      tolerance:
        type: regex
        pattern: "^ok"
    min_breaches: 1
method[1]:
  - name: fault
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: "fault"
rollbacks[1]:
  - name: undo
    activity_type: action
    provider:
      type: process
      path: "true"
regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: DORA-Art25
      description: Testing of ICT tools and systems
      evidence: The journal of the run
"#
    )
}

/// A lab with the topology, the playbook, the policy and a change event on
/// `ledger`. `limits` goes into the `[autopilot]` table.
struct Autopilot {
    lab: Lab,
}

impl Autopilot {
    fn new(limits: &str, trusted: bool) -> Self {
        let lab = Lab::with_state("ok");
        std::fs::write(lab.path("topology.toml"), TOPOLOGY).expect("a topology");
        std::fs::write(lab.path("playbook.toon"), playbook("ok")).expect("a playbook");
        let autopilot = Self { lab };
        autopilot.write_policy(limits, trusted);
        autopilot.ok(&["topology", "import", "topology.toml"]);
        autopilot.ok(&[
            "autopilot",
            "notify-change",
            "--service",
            "ledger",
            "--source",
            "deploy",
        ]);
        autopilot
    }

    /// Write the policy again. `limits` goes into the `[autopilot]` table.
    fn write_policy(&self, limits: &str, trusted: bool) {
        let trust = if trusted { TRUSTED } else { "" };
        let policy = format!(
            "[autopilot]\nenabled = true\nenact_tiers = [\"service\"]\n{limits}{trust}{PLAYBOOK_ENTRY}"
        );
        std::fs::write(self.lab.path("policy.toml"), policy).expect("a policy");
    }

    fn output(&self, args: &[&str]) -> std::process::Output {
        // The admin allows the process steps of the playbook in the tool
        // policy of the home, which the CLI reads.
        self.lab.allow_the_steps_of(&["playbook.toon"]);
        self.lab
            .command(args)
            .env_remove("TUMULT_PLUGIN_PATH")
            .env_remove("TUMULT_CRITICALITY_FILE")
            .output()
            .expect("run tumult")
    }

    /// The output of a command that must succeed.
    fn ok(&self, args: &[&str]) -> String {
        let output = self.output(args);
        assert!(
            output.status.success(),
            "tumult {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// The error of a command that must fail.
    fn fails(&self, args: &[&str]) -> String {
        let output = self.output(args);
        assert!(
            !output.status.success(),
            "tumult {} must fail: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stdout)
        );
        fatal_error(&output.stderr)
    }

    /// One pass; with `execute` the enact verdicts run their playbook.
    fn pass(&self, execute: bool) -> String {
        let mut args = vec!["autopilot", "once", "--policy", "policy.toml"];
        if execute {
            args.push("--execute");
        }
        self.ok(&args)
    }

    /// Write the playbook again with a guard probe that prints `guard`.
    fn guard_prints(&self, guard: &str) {
        std::fs::write(self.lab.path("playbook.toon"), playbook(guard)).expect("a playbook");
    }

    /// The full id of the newest decision with this verdict.
    fn newest(&self, verdict: &str) -> String {
        let json = self.ok(&[
            "autopilot",
            "status",
            "--verdict",
            verdict,
            "--format",
            "json",
        ]);
        let status: serde_json::Value = serde_json::from_str(&json).expect("status json");
        status["decisions"][0]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("no {verdict} decision: {json}"))
            .to_string()
    }

    /// The id the text of `status` shows on its first line.
    fn shown_id(&self) -> String {
        let text = self.ok(&["autopilot", "status", "--limit", "1"]);
        text.split_whitespace()
            .next()
            .unwrap_or_else(|| panic!("no decision: {text}"))
            .to_string()
    }

    /// Store a decision with this id that waits for a person.
    fn waiting_decision(&self, id: &str) {
        let store = AnalyticsStore::open(&self.lab.path("lake.duckdb")).expect("the lake");
        store
            .insert_autopilot_decision(&DecisionRecord {
                id: id.into(),
                decided_at_ns: 1_000,
                trigger: "change_event".into(),
                service_id: "svc:ledger".into(),
                tier: Some("service".into()),
                plugin: "tumult-containers".into(),
                action: "kill-container".into(),
                article_id: "compliance:DORA/Art.25".into(),
                score: 1.0,
                reasons: serde_json::json!([]),
                confidence: "high".into(),
                playbook: Some("playbook.toon".into()),
                validator: serde_json::json!({}),
                verdict: "downgrade".into(),
                gate_rules: serde_json::json!([]),
                gate_detail: serde_json::json!({}),
                policy_hash: "test".into(),
                autonomy_score: None,
            })
            .expect("a decision");
    }
}

impl Autopilot {
    /// Store `count` copies of the decision `id`, each newer than it.
    fn newer_copies(&self, id: &str, count: u32) {
        let store = AnalyticsStore::open(&self.lab.path("lake.duckdb")).expect("the lake");
        store
            .__connection()
            .execute(
                "INSERT INTO autopilot_decisions
                 SELECT d.* REPLACE (? || CAST(r.i AS VARCHAR) AS id,
                                     d.decided_at_ns + 1 + r.i AS decided_at_ns)
                 FROM autopilot_decisions AS d, range(CAST(? AS BIGINT)) AS r (i)
                 WHERE d.id = ?",
                ["newer-".to_string(), count.to_string(), id.to_string()],
            )
            .expect("the copies");
    }
}

/// The line of the decision on `ledger` in the text of a pass.
fn ledger_line(pass: &str) -> &str {
    pass.lines()
        .find(|line| line.contains("svc:ledger"))
        .unwrap_or_else(|| panic!("no decision on ledger: {pass}"))
}

#[test]
fn a_pass_without_execute_does_not_start_the_cooldown() {
    let autopilot = Autopilot::new("cooldown_hours = 12\n", true);

    let dry = autopilot.pass(false);
    assert!(ledger_line(&dry).starts_with("[enact]"), "{dry}");
    assert!(
        !dry.contains("ran "),
        "a pass without --execute runs nothing: {dry}"
    );

    let first = autopilot.pass(true);
    assert!(
        ledger_line(&first).starts_with("[enact]"),
        "the pass that recorded only must not hold back the first run: {first}"
    );
    assert!(first.contains("-> completed"), "{first}");

    let second = autopilot.pass(true);
    assert!(ledger_line(&second).starts_with("[downgrade]"), "{second}");
    assert!(
        second.contains("cooldown active"),
        "the run that started holds back the next one: {second}"
    );
    assert!(!second.contains("ran "), "{second}");
}

#[test]
fn a_pass_without_execute_spends_none_of_the_daily_budget() {
    let autopilot = Autopilot::new("max_runs_per_day = 1\ncooldown_hours = 0\n", true);

    let dry = autopilot.pass(false);
    assert!(ledger_line(&dry).starts_with("[enact]"), "{dry}");

    let first = autopilot.pass(true);
    assert!(
        ledger_line(&first).starts_with("[enact]"),
        "the pass that recorded only must not spend the budget: {first}"
    );
    assert!(first.contains("-> completed"), "{first}");

    let second = autopilot.pass(true);
    assert!(
        ledger_line(&second).starts_with("[veto]"),
        "the run that started spent the budget of one: {second}"
    );
    assert!(second.contains("budget.daily_runs_remaining"), "{second}");
    assert!(!second.contains("ran "), "{second}");
}

#[test]
fn an_approved_run_starts_the_cooldown_of_its_service() {
    let autopilot = Autopilot::new("cooldown_hours = 12\n", true);
    autopilot.guard_prints("blind");
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    assert!(held.contains("guard telemetry pre-flight failed"), "{held}");
    let id = autopilot.newest("downgrade");

    autopilot.guard_prints("ok");
    let approved = autopilot.ok(&["autopilot", "approve", &id, "--policy", "policy.toml"]);
    assert!(approved.contains("-> completed"), "{approved}");

    let next = autopilot.pass(true);
    assert!(ledger_line(&next).starts_with("[downgrade]"), "{next}");
    assert!(
        next.contains("cooldown active"),
        "the approved run holds back the next one: {next}"
    );
    assert!(!next.contains("ran "), "{next}");
}

/// `TUMULT_TOOL_POLICY` names the file of a service. Autopilot on the CLI
/// reads the policy of its user only, so a file that variable names allows
/// no step of the playbook.
#[test]
fn autopilot_on_the_cli_does_not_read_the_policy_of_a_service() {
    let autopilot = Autopilot::new("", true);
    autopilot.guard_prints("blind");
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    let id = autopilot.newest("downgrade");
    autopilot.guard_prints("ok");
    autopilot.lab.allow_the_steps_of(&["playbook.toon"]);
    let service = autopilot.lab.path("service-tools.toon");
    std::fs::rename(autopilot.lab.path(".tumult/tools.toon"), &service).expect("the file");

    let output = autopilot
        .lab
        .command(&["autopilot", "approve", &id, "--policy", "policy.toml"])
        .env("TUMULT_TOOL_POLICY", &service)
        .env_remove("TUMULT_PLUGIN_PATH")
        .env_remove("TUMULT_CRITICALITY_FILE")
        .output()
        .expect("run tumult");

    let said = String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "the playbook ran: {said}");
    assert!(!said.contains("-> completed"), "{said}");
}

#[test]
fn deny_takes_the_id_that_status_shows() {
    let autopilot = Autopilot::new("", false);
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    let full = autopilot.newest("downgrade");
    let shown = autopilot.shown_id();
    assert!(
        shown.len() < full.len() && full.starts_with(&shown),
        "status shows the start of {full}: {shown}"
    );

    let denied = autopilot.ok(&["autopilot", "deny", &shown, "--reason", "not now"]);
    assert_eq!(denied.trim(), format!("human_denied: {full}"));
    let status = autopilot.ok(&["autopilot", "status", "--limit", "1"]);
    assert!(status.contains("human_denied"), "{status}");
}

#[test]
fn approve_takes_the_id_that_status_shows() {
    let autopilot = Autopilot::new("", true);
    autopilot.guard_prints("blind");
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    let full = autopilot.newest("downgrade");
    let shown = autopilot.shown_id();

    autopilot.guard_prints("ok");
    let approved = autopilot.ok(&["autopilot", "approve", &shown, "--policy", "policy.toml"]);
    assert!(
        approved.starts_with(&format!("human_approved: {full}\n")),
        "{approved}"
    );
    assert!(approved.contains("-> completed"), "{approved}");
}

#[test]
fn a_start_that_two_decisions_share_is_refused_with_both_ids() {
    let autopilot = Autopilot::new("", false);
    autopilot.waiting_decision("5a5b55b0-0001");
    autopilot.waiting_decision("5a5b55b0-0002");

    let error = autopilot.fails(&["autopilot", "deny", "5a5b55b0"]);
    assert!(error.contains("matches 2 decisions"), "{error}");
    assert!(error.contains("5a5b55b0-0001"), "{error}");
    assert!(error.contains("5a5b55b0-0002"), "{error}");

    let status = autopilot.ok(&["autopilot", "status"]);
    assert!(
        !status.contains("human_denied"),
        "a refused id records nothing: {status}"
    );
}

#[test]
fn an_id_that_names_no_decision_is_refused_as_not_found() {
    let autopilot = Autopilot::new("", false);
    autopilot.waiting_decision("5a5b55b0-0001");

    let error = autopilot.fails(&["autopilot", "deny", "0f0f"]);
    assert_eq!(
        error,
        "not found: no decision has the id or the prefix 0f0f"
    );
    let error = autopilot.fails(&["autopilot", "approve", "0f0f", "--policy", "policy.toml"]);
    assert_eq!(
        error,
        "not found: no decision has the id or the prefix 0f0f"
    );
}

#[test]
fn a_pass_without_execute_leaves_the_autonomy_ladder_as_it_was() {
    let limits = "cooldown_hours = 0\nautonomy_min_samples = 1\nautonomy_threshold = 1.0\n";
    let autopilot = Autopilot::new(limits, true);
    let run = autopilot.pass(true);
    assert!(run.contains("-> completed"), "{run}");
    for _ in 0..2 {
        let dry = autopilot.pass(false);
        assert!(ledger_line(&dry).starts_with("[enact]"), "{dry}");
    }

    // Without pretrust the class lives on its samples: one clean run.
    autopilot.write_policy(limits, false);
    let earned = autopilot.pass(false);
    assert!(
        ledger_line(&earned).starts_with("[enact]"),
        "the passes that ran nothing are no samples: {earned}"
    );
}

#[test]
fn a_class_with_only_passes_without_execute_has_no_samples() {
    let limits = "cooldown_hours = 0\nautonomy_min_samples = 1\n";
    let autopilot = Autopilot::new(limits, true);
    for _ in 0..2 {
        let dry = autopilot.pass(false);
        assert!(ledger_line(&dry).starts_with("[enact]"), "{dry}");
    }

    autopilot.write_policy(limits, false);
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    assert!(
        held.contains("no autonomy record"),
        "the passes that ran nothing are no samples: {held}"
    );
}

#[test]
fn a_decision_that_ran_takes_no_other_approve_or_deny() {
    let autopilot = Autopilot::new("cooldown_hours = 0\n", true);
    autopilot.guard_prints("blind");
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    let id = autopilot.newest("downgrade");
    autopilot.guard_prints("ok");
    let approved = autopilot.ok(&["autopilot", "approve", &id, "--policy", "policy.toml"]);
    assert!(approved.contains("-> completed"), "{approved}");

    let again = autopilot.fails(&["autopilot", "approve", &id, "--policy", "policy.toml"]);
    assert!(
        again.contains(&format!("decision {id} has run (event run_started)")),
        "{again}"
    );
    let deny = autopilot.fails(&["autopilot", "deny", &id]);
    assert!(deny.contains("has run (event run_started)"), "{deny}");

    let status = autopilot.ok(&["autopilot", "status", "--limit", "1"]);
    assert!(
        status.contains("run_completed"),
        "a refused response records nothing: {status}"
    );
}

#[test]
fn a_denied_decision_cannot_be_approved() {
    let autopilot = Autopilot::new("cooldown_hours = 0\n", true);
    autopilot.guard_prints("blind");
    let held = autopilot.pass(false);
    assert!(ledger_line(&held).starts_with("[downgrade]"), "{held}");
    let id = autopilot.newest("downgrade");
    autopilot.ok(&["autopilot", "deny", &id]);

    autopilot.guard_prints("ok");
    let error = autopilot.fails(&["autopilot", "approve", &id, "--policy", "policy.toml"]);
    assert!(error.contains("human_denied"), "{error}");
    let status = autopilot.ok(&["autopilot", "status", "--limit", "1"]);
    assert!(!status.contains("run_"), "nothing ran: {status}");
}

#[test]
fn a_decision_older_than_the_newest_ten_thousand_is_found_by_its_id() {
    let autopilot = Autopilot::new("", false);
    autopilot.waiting_decision("0ld-decision");
    autopilot.newer_copies("0ld-decision", 10_000);

    let denied = autopilot.ok(&["autopilot", "deny", "0ld-decision"]);
    assert_eq!(denied.trim(), "human_denied: 0ld-decision");
}
