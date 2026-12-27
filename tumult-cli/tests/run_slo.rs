//! `tumult run --slo <FILE>`: an objective of the experiment names an SLO
//! by its id, and the run reads the SLO from its file. A run that names an
//! SLO it was not given stops before its first step and says which. The
//! journal of a run that was given it says what the run cost the SLO, and
//! the band of its test advice when the run started: from the lake, or
//! from the daemon of `TUMULT_DAEMON_URL` when one is named.
//!
//! The binary runs real `sh` steps on the state file of a lab. The daemon
//! is the router of `tumultd` over a lake of its own, on loopback.
#![cfg(unix)]

mod lab;

use std::path::Path;
use std::process::Output;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use lab::{
    experiment, fatal_error, heal, hold_until_seen, inject, leave_marker, seen_by_the_probe,
    with_block, Lab,
};
use serde_json::Value;
use tumult_core::slo::{EventCounts, SloDefinition, TestAdvice, TestBand};
use tumult_lake::{last_complete_day, SloDay, SloDayKey, SloStatus, Store};

/// The SLO the objective names: the probe `steady` answers for 99 % of its
/// samples, with a page alert.
const SLO: &str = "id: lab-availability
name: The lab answers
service: lab-target
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
alerting:
  - name: page
    long: 1h
    short: 5m
    burn_rate: 14.4
";

/// An objective on the error rate of the probe `steady` that names the
/// SLO `slo`.
fn naming(slo: &str) -> String {
    format!(
        "nfr[1]:
  - id: steady-up
    kind: error_rate
    metric: probe.steady.error_rate
    operator: lte
    threshold: 0.01
    slo: {slo}
"
    )
}

/// A run that takes the target down until the probe saw it, then heals
/// it, with an objective that names `slo`.
fn outage_naming(slo: &str) -> String {
    let method = [inject(), hold_until_seen(), heal()].concat();
    with_block(
        &seen_by_the_probe(&experiment(&method, &leave_marker())),
        &naming(slo),
    )
}

#[test]
fn a_run_that_names_an_slo_it_was_not_given_stops_before_its_first_step() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("checkout-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(1));
    let error = fatal_error(&output.stderr);
    assert!(
        error.contains("objective steady-up names the SLO checkout-availability"),
        "{error}"
    );
    assert!(error.contains("--slo"), "{error}");
    let state = std::fs::read_to_string(lab.path("state")).expect("state");
    assert_eq!(state, "ok\n", "the fault ran");
    for left in ["rolled-back", "journal.toon"] {
        assert!(!lab.path(left).exists(), "{left} is there: a step ran");
    }
}

#[test]
fn an_slo_file_that_is_not_valid_stops_the_run_and_names_the_file() {
    let lab = Lab::with_state("ok");
    let broken = SLO.replace("target: 0.99", "target: 1.5");
    std::fs::write(lab.path("lab.slo.yaml"), broken).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    assert_eq!(output.status.code(), Some(1));
    let error = fatal_error(&output.stderr);
    assert!(error.contains("lab.slo.yaml is not valid"), "{error}");
    assert!(!lab.path("journal.toon").exists(), "a journal was written");
}

#[test]
fn the_journal_of_a_run_given_the_slo_says_what_the_outage_cost_it() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);

    assert_eq!(journal.slo_impacts.len(), 1, "{:?}", journal.slo_impacts);
    let impact = &journal.slo_impacts[0];
    assert_eq!(impact.slo_id, "lab-availability");
    assert_eq!(impact.objectives, ["steady-up"]);
    assert_eq!(impact.probes, ["steady"]);
    assert!(impact.bad_events > 0, "{impact:?}");
    assert!(
        impact.budget_burned.is_some_and(|share| share > 0.0),
        "{impact:?}"
    );
    assert!(
        impact.downtime_seen_s.is_some_and(|s| s > 0.0),
        "{impact:?}"
    );
    assert_eq!(impact.recovered, Some(true), "{impact:?}");
    let rts = impact.rts.as_ref().expect("an outage has a reading");
    assert_eq!(rts.detected_by.as_deref(), Some("page"), "{rts:?}");
    // The lab names no criticality, so the downtime limb may not hold. An
    // outage of seconds passes no limit, so the criterion is not met all
    // the same.
    assert_eq!(rts.critical_service, None, "{rts:?}");
    assert_eq!(rts.limbs[1].applies, None, "{rts:?}");
    assert_eq!(rts.criterion_met, Some(false), "{rts:?}");
}

#[test]
fn a_check_of_the_journal_reads_the_probes_the_run_read_for_an_slo_that_names_routes() {
    let lab = Lab::with_state("ok");
    // An SLO from Krönika names routes, and no probe of the run has one as
    // its name.
    let routes = SLO.replace(
        "  source: spans\n",
        "  source: spans\n  operations: [GET /orders]\n",
    );
    std::fs::write(lab.path("lab.slo.yaml"), routes).expect("SLO file");
    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);
    let impact = &journal.slo_impacts[0];
    assert_eq!(impact.probes, ["steady"], "{impact:?}");

    let check = lab.tumult(&["slo", "check", "lab.slo.yaml", "--journal", "journal.toon"]);

    let printed = String::from_utf8_lossy(&check.stdout);
    let valid = impact.valid_events;
    let read = format!(
        "Read {valid} samples of the probes steady\nAttainment: {}",
        percent_of(valid - impact.bad_events, valid)
    );
    assert!(printed.contains(&read), "{read}\n{printed}");
    assert_eq!(check.status.code(), Some(1), "the outage missed the target");
}

/// `good` of `valid` as `tumult slo check` prints it, with the counts.
fn percent_of(good: u64, valid: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // a few samples
    let share = good as f64 / valid as f64 * 100.0;
    let text = format!("{share:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} % ({good} good of {valid})")
}

#[test]
fn the_summary_of_a_run_given_the_slo_says_what_the_run_cost_it() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let printed = String::from_utf8_lossy(&output.stdout);
    let journal = lab.journal(&output);
    let impact = &journal.slo_impacts[0];
    let burned = impact.budget_burned.expect("the run spent some budget");
    let line = format!(
        "SLO lab-availability: {} of {} events bad, budget burned {:.2} %\n",
        impact.bad_events,
        impact.valid_events,
        burned * 100.0
    );
    assert!(printed.contains(&line), "{line}\n{printed}");
    // The objective names the SLO of the file: no notice says otherwise.
    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(!notices.contains("no objective names the SLO"), "{notices}");
}

#[test]
fn a_run_given_an_slo_that_no_objective_names_says_so() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&experiment(&heal(), &leave_marker()))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{notices}");
    assert!(
        notices.contains(
            "notice: no objective names the SLO lab-availability of --slo, so the journal \
             says nothing about it\n"
        ),
        "{notices}"
    );
    assert!(lab.journal(&output).slo_impacts.is_empty());
}

/// Keep the SLO `slo` in the lake of the lab, as Krönika saves it, with
/// `bad` of 1,000 events bad on the last complete day of its window.
fn keep_in_the_lake(lab: &Lab, slo: &str, bad: u64) {
    keep_in(&lab.path("lake.duckdb"), slo, bad);
}

/// Keep the SLO `slo` in the lake at `lake`, as Krönika saves it, with
/// `bad` of 1,000 events bad on the last complete day of its window.
fn keep_in(lake: &Path, slo: &str, bad: u64) {
    let store = Store::open(lake).expect("the lake");
    let writer = store.writer().expect("the writer of the lake");
    let slo = SloDefinition::from_yaml(slo).expect("a valid SLO");
    let version = writer
        .save_slo(&slo, SloStatus::Active, "ada", 1)
        .expect("the SLO is saved");
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("a clock after 1970")
            .as_nanos(),
    )
    .expect("a time in range");
    let key = SloDayKey {
        slo_id: slo.id().to_string(),
        version,
        environment: None,
    };
    let day = SloDay {
        day: last_complete_day(now),
        counts: EventCounts::new(1_000 - bad, 1_000).expect("good at most valid"),
    };
    writer
        .store_slo_days(&key, &[day], now)
        .expect("the days are kept");
}

#[test]
fn a_run_keeps_the_band_its_slo_had_at_its_start_and_warns_in_freeze() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");
    // 100 bad of 1,000 at a target of 99 %: the budget is spent.
    keep_in_the_lake(&lab, SLO, 100);

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(
        notices.contains(
            "warning: the SLO lab-availability is in freeze: The error budget is spent: \
             inject no fault in this environment and only verify fixes. The run starts: \
             a run you start is never held.\n"
        ),
        "{notices}"
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results.len(), 3, "the run was held");
    let advice = journal.slo_impacts[0]
        .advice_at_start
        .as_ref()
        .expect("the band at the start");
    assert_eq!(advice.band, TestBand::Freeze);
    assert!(advice.budget_left.abs() < f64::EPSILON, "{advice:?}");
}

#[test]
fn a_run_of_an_slo_with_room_keeps_its_band_and_warns_of_nothing() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");
    keep_in_the_lake(&lab, SLO, 0);

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(!notices.contains("warning:"), "{notices}");
    assert!(!notices.contains("test advice"), "{notices}");
    let journal = lab.journal(&output);
    let band = journal.slo_impacts[0]
        .advice_at_start
        .as_ref()
        .map(|advice| advice.band);
    assert_eq!(band, Some(TestBand::Room));
}

#[test]
fn a_run_without_a_lake_keeps_no_band_and_says_why() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");

    let output = lab
        .run_command(&outage_naming("lab-availability"))
        .args(["--slo", "lab.slo.yaml"])
        .output()
        .expect("run tumult");

    let notices = String::from_utf8_lossy(&output.stderr);
    assert!(
        notices.contains(
            "notice: the journal keeps no test advice for the SLO lab-availability: \
             there is no lake at "
        ),
        "{notices}"
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results.len(), 3, "the run did not run");
    assert_eq!(journal.slo_impacts[0].advice_at_start, None);
}

/// What the lake of the daemon keeps of the SLO of `lab.slo.yaml`.
enum Kept {
    /// No SLO of that id.
    Nothing,
    /// The SLO, with no event in its window.
    NoEvent,
    /// The SLO, with this many of 1,000 events bad on the last complete day.
    Bad(u64),
}

/// The router of `tumultd` over a lake of its own, with its single writer,
/// on a loopback port: the daemon a run sends its journal to, as the labs
/// of the demo stack send theirs to Krönika. It has a user, so it asks
/// for a token on every route: `token` is the token of `lab-runner`, an
/// operator of every environment, as in the labs.
struct Daemon {
    base: String,
    token: String,
    runtime: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
}

impl Daemon {
    fn keeping(kept: &Kept) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let lake = dir.path().join("lake.duckdb");
        match kept {
            Kept::Nothing => {}
            Kept::NoEvent => save_in(&lake),
            Kept::Bad(bad) => keep_in(&lake, SLO, *bad),
        }
        let token = runner_in(&lake);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let base = runtime.block_on(serve(dir.path(), &lake));
        Self {
            base,
            token,
            runtime,
            _dir: dir,
        }
    }

    /// The JSON answer of `GET {path}` with the token, which must be a 200.
    fn get(&self, path: &str) -> Value {
        let url = format!("{}{path}", self.base);
        let token = self.token.clone();
        self.runtime.block_on(async move {
            let answer = reqwest::Client::new()
                .get(&url)
                .bearer_auth(token)
                .send()
                .await
                .expect("an answer");
            assert_eq!(answer.status().as_u16(), 200, "GET {url}");
            answer.json().await.expect("a JSON answer")
        })
    }
}

/// Save the SLO of `lab.slo.yaml` in the lake at `lake`, active, with no
/// event counted.
fn save_in(lake: &Path) {
    let store = Store::open(lake).expect("the lake");
    let writer = store.writer().expect("the writer of the lake");
    let slo = SloDefinition::from_yaml(SLO).expect("a valid SLO");
    writer
        .save_slo(&slo, SloStatus::Active, "ada", 1)
        .expect("the SLO is saved");
}

/// Make the user `lab-runner`, an operator of every environment, in the
/// lake at `lake`; its token.
fn runner_in(lake: &Path) -> String {
    let store = Store::open(lake).expect("the lake");
    let writer = store.writer().expect("the writer of the lake");
    let user = tumult_lake::UserRow {
        id: "u-lab-runner".into(),
        username: "lab-runner".into(),
        password_hash: tumult_auth::hash_password("a long test password").expect("a hash"),
        role: "operator".into(),
        must_change: false,
        disabled: false,
        created_at_ns: 1,
    };
    let token = tumult_auth::new_token();
    let row = tumult_lake::TokenRow {
        id: "t-lab-runner".into(),
        user_id: user.id.clone(),
        name: "lab-runner".into(),
        token_hash: tumult_auth::sha256_hex(&token),
        created_at_ns: 1,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: tumult_lake::TOKEN_FOR_API.into(),
        environment: None,
    };
    writer.create_user(&user).expect("the user is made");
    writer.create_token(&row).expect("the token is made");
    token
}

/// Serve the API of the daemon over the lake `lake`, with its reports in
/// `dir`. Its base URL.
async fn serve(dir: &Path, lake: &Path) -> String {
    let store = Store::open(lake).expect("the lake");
    let ingest = tumult_ingest::IngestWriter::spawn(store.writer().expect("a writer"), 16).0;
    let reports = dir.join("reports");
    std::fs::create_dir_all(&reports).expect("reports dir");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        lake.to_path_buf(),
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
        Some(ingest),
        None,
        None,
        false,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        axum::serve(listener, tumult_api::router(state))
            .await
            .expect("the API serves");
    });
    format!("http://{addr}")
}

/// Run the outage of the lab that names the SLO of `lab.slo.yaml`, with
/// `more` arguments, as the labs run it: `TUMULT_DAEMON_URL` names the
/// daemon at `base`, and `TUMULT_DAEMON_TOKEN` holds `token`.
fn run_beside(lab: &Lab, base: &str, token: &str, more: &[&str]) -> Output {
    std::fs::write(lab.path("lab.slo.yaml"), SLO).expect("SLO file");
    std::fs::write(
        lab.path("experiment.toon"),
        outage_naming("lab-availability"),
    )
    .expect("experiment");
    let mut args = vec![
        "run",
        "experiment.toon",
        "--journal-path",
        "journal.toon",
        "--slo",
        "lab.slo.yaml",
    ];
    args.extend_from_slice(more);
    lab.command(&args)
        .env("TUMULT_DAEMON_URL", base)
        .env("TUMULT_DAEMON_TOKEN", token)
        .env_remove("TUMULT_DAEMON_CA_FILE")
        .env_remove("TUMULT_CLICKHOUSE_URL")
        .output()
        .expect("run tumult")
}

/// The notice of the run behind `output` about the band of the SLO of the
/// lab, or all of stderr when there is none.
fn advice_notice(output: &Output) -> String {
    let notices = String::from_utf8_lossy(&output.stderr);
    notices
        .lines()
        .find(|line| line.starts_with("notice: the journal keeps no test advice"))
        .map_or_else(|| notices.to_string(), str::to_string)
}

#[test]
fn a_run_that_sends_its_journal_to_a_daemon_keeps_the_band_the_daemon_gave_at_its_start() {
    let lab = Lab::with_state("ok");
    // 6 bad of 1,000 at a target of 99 %: 40 % of the budget is left.
    let daemon = Daemon::keeping(&Kept::Bad(6));
    let page = daemon.get("/api/slos/lab-availability");
    let given: TestAdvice =
        serde_json::from_value(page["slo"]["test_advice"].clone()).expect("the advice");
    assert_eq!(given.band, TestBand::Care, "{page}");

    let output = run_beside(&lab, &daemon.base, &daemon.token, &[]);

    let journal = lab.journal(&output);
    let kept = journal.slo_impacts[0]
        .advice_at_start
        .as_ref()
        .unwrap_or_else(|| panic!("no band: {}", advice_notice(&output)));
    assert_eq!((kept.band, &kept.reason), (given.band, &given.reason));
    assert!(
        (kept.budget_left - given.budget_left).abs() < 1e-9,
        "{kept:?}"
    );
    assert!((kept.burn_rate - given.burn_rate).abs() < 1e-9, "{kept:?}");
    // The daemon took the journal, with the band at its start.
    let runs = daemon.get("/api/slos/lab-availability/runs");
    assert_eq!(runs["runs"][0]["run_id"], journal.experiment_id.as_str());
    assert_eq!(runs["runs"][0]["band_at_start"], "care", "{runs}");
    assert!(
        !lab.path("lake.duckdb").exists(),
        "the run opened the local lake"
    );
}

#[test]
fn a_run_whose_daemon_keeps_no_such_slo_keeps_no_band_and_says_why() {
    let lab = Lab::with_state("ok");
    let daemon = Daemon::keeping(&Kept::Nothing);

    let output = run_beside(&lab, &daemon.base, &daemon.token, &[]);

    assert_eq!(
        advice_notice(&output),
        "notice: the journal keeps no test advice for the SLO lab-availability: \
         the daemon keeps no SLO of that id, or the SLO is outside the scopes of the token \
         in TUMULT_DAEMON_TOKEN"
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results.len(), 3, "the run did not run");
    assert_eq!(journal.slo_impacts[0].advice_at_start, None);
}

#[test]
fn a_run_whose_daemon_gives_no_band_keeps_none_with_the_reason_of_the_daemon() {
    let lab = Lab::with_state("ok");
    // A lab whose stack sent no traffic: the window of its SLO is empty.
    let daemon = Daemon::keeping(&Kept::NoEvent);

    let output = run_beside(&lab, &daemon.base, &daemon.token, &[]);

    assert_eq!(
        advice_notice(&output),
        "notice: the journal keeps no test advice for the SLO lab-availability: \
         the daemon gives no test advice: The window holds no event yet, so its \
         error budget cannot be read."
    );
    assert_eq!(lab.journal(&output).slo_impacts[0].advice_at_start, None);
}

#[test]
fn a_run_with_a_token_the_daemon_refuses_keeps_no_band_and_says_why() {
    let lab = Lab::with_state("ok");
    let daemon = Daemon::keeping(&Kept::Bad(6));

    let output = run_beside(
        &lab,
        &daemon.base,
        "kro_a-token-it-does-not-know",
        &["--no-ingest"],
    );

    assert_eq!(
        advice_notice(&output),
        "notice: the journal keeps no test advice for the SLO lab-availability: \
         the daemon answered HTTP 401 Unauthorized: set TUMULT_DAEMON_TOKEN to a token the \
         daemon knows"
    );
    assert_eq!(lab.journal(&output).slo_impacts[0].advice_at_start, None);
}

/// The daemon would not take the journal: that is said before the first
/// step, not after the run.
#[test]
fn a_run_the_daemon_would_not_store_stops_before_its_first_step_and_says_how_to_get_a_token() {
    let lab = Lab::with_state("ok");
    let daemon = Daemon::keeping(&Kept::Nothing);

    for (token, why) in [
        (
            "",
            "it asks who sends the run, and TUMULT_DAEMON_TOKEN is not set",
        ),
        (
            "kro_a-token-it-does-not-know",
            "it does not take the token in TUMULT_DAEMON_TOKEN",
        ),
    ] {
        let output = run_beside(&lab, &daemon.base, token, &[]);

        let error = fatal_error(&output.stderr);
        assert!(error.starts_with("the run did not start, "), "{error}");
        assert!(error.contains(why), "{error}");
        assert!(
            error.contains("An admin makes it on the page Users of Krönika"),
            "{error}"
        );
        assert!(!lab.path("journal.toon").exists(), "the run started");
    }
}

#[test]
fn a_run_whose_daemon_does_not_answer_runs_and_keeps_no_band() {
    let lab = Lab::with_state("ok");

    // Nothing listens on port 1; the journal stays with the run.
    let output = run_beside(&lab, "http://127.0.0.1:1", "kro_any", &["--no-ingest"]);

    let notice = advice_notice(&output);
    assert!(
        notice.starts_with(
            "notice: the journal keeps no test advice for the SLO lab-availability: \
             the daemon at http://127.0.0.1:1 did not answer: "
        ),
        "{notice}"
    );
    let journal = lab.journal(&output);
    assert_eq!(journal.method_results.len(), 3, "the run did not run");
    assert_eq!(journal.slo_impacts[0].advice_at_start, None);
    assert_eq!(
        output.status.code(),
        Some(0),
        "the run failed for the advice: {notice}"
    );
}
