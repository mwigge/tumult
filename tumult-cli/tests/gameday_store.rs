//! Where `tumult gameday run` stores the runs of a game day: each run goes
//! where `tumult run` sends its run. That is the lake in a temp dir, or a
//! daemon on loopback when `TUMULT_DAEMON_URL` names one. The daemon is the
//! router of `tumultd` over a lake of its own, with its single writer. The
//! game day itself goes the same way, so that Krönika lists it with its
//! score.
//!
//! The game days are real: the binary runs `sh` steps on a state file, with
//! a private home and lake. Nothing here goes beyond loopback.
#![cfg(unix)]

mod lab;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lab::{experiment, fatal_error, leave_marker, step, Lab};
use serde_json::{json, Value};
use tumult_compliance::org::UNASSIGNED;
use tumult_core::types::GameDayJournal;

/// What the line of a run that was not stored starts with.
const NOT_STORED: &str = "the run was not stored";

/// What the line of a run that was stored says.
const STORED: &str = "Ingested into persistent analytics store";

/// What the line of a game day that was stored says.
const DAY_STORED: &str = "GameDay stored in persistent analytics store";

/// The title of the game day of [`write_gameday`].
const TITLE: &str = "Two runs";

/// Write the game day `lab.gameday.toon` of two experiments whose one step
/// changes nothing.
fn write_gameday(lab: &Lab) {
    for name in ["first", "second"] {
        std::fs::write(
            lab.path(&format!("{name}.toon")),
            experiment(&step(name, "action", "true"), &leave_marker()),
        )
        .expect("an experiment");
    }
    std::fs::write(
        lab.path("lab.gameday.toon"),
        "title: Two runs\ndescription: Two steps that change nothing\n\n\
         experiments[2]:\n  - path: first.toon\n  - path: second.toon\n",
    )
    .expect("a GameDay");
}

/// `tumult gameday run lab.gameday.toon` with `more` arguments.
fn run_gameday(lab: &Lab, more: &[&str]) -> Command {
    let mut args = vec!["gameday", "run", "lab.gameday.toon"];
    args.extend_from_slice(more);
    let mut command = lab.command(&args);
    command.env_remove("TUMULT_CLICKHOUSE_URL");
    command
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The journal of the game day.
fn journal(lab: &Lab) -> GameDayJournal {
    let toon =
        std::fs::read_to_string(lab.path("lab.gameday.journal.toon")).expect("the GameDay journal");
    toon_format::decode_default(&toon).expect("the GameDay journal is read")
}

/// The ids of the runs that the journal of the game day holds.
fn run_ids(lab: &Lab) -> BTreeSet<String> {
    journal(lab)
        .experiment_journals
        .into_iter()
        .map(|run| run.experiment_id)
        .collect()
}

fn close(value: &Value, want: f64) -> bool {
    value.as_f64().is_some_and(|got| (got - want).abs() < 1e-9)
}

/// The ids of the runs in the lake at `path`.
fn ids_in_the_lake(path: &Path) -> BTreeSet<String> {
    let store = tumult_lake::AnalyticsStore::open_read_only(path).expect("the lake");
    store
        .query("SELECT experiment_id FROM experiments")
        .expect("the runs of the lake")
        .into_iter()
        .map(|row| row[0].clone())
        .collect()
}

/// The lines of stderr that say a run was not stored and are no log
/// event: what the binary says to a person.
fn not_stored_lines(output: &Output) -> Vec<String> {
    stderr(output)
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).is_err())
        .filter(|line| line.starts_with(NOT_STORED))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_game_day_stores_each_of_its_runs_in_the_lake() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab);

    let output = run_gameday(&lab, &[]).output().expect("run tumult");

    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{printed}{}",
        stderr(&output)
    );
    let ids = run_ids(&lab);
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids_in_the_lake(&lab.path("lake.duckdb")), ids);
    assert_eq!(
        printed.matches(&format!("{STORED}\n")).count(),
        2,
        "{printed}"
    );
}

#[test]
fn a_game_day_with_no_ingest_stores_none_of_its_runs() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab);

    let output = run_gameday(&lab, &["--no-ingest"])
        .output()
        .expect("run tumult");

    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{printed}{}",
        stderr(&output)
    );
    assert_eq!(run_ids(&lab).len(), 2, "the GameDay ran both runs");
    assert!(!printed.contains(STORED), "{printed}");
    assert!(
        !lab.path("lake.duckdb").exists(),
        "a GameDay with --no-ingest made a lake"
    );
}

#[test]
fn a_game_day_whose_runs_were_not_stored_exits_1_after_it_wrote_its_journal() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab);
    // A plain file where the folder of the lake would be: no lake can be
    // made there.
    std::fs::write(lab.path("not-a-dir"), "a plain file\n").expect("a plain file");
    let lake = lab.path("not-a-dir/lake.duckdb");

    let output = run_gameday(&lab, &[])
        .env("TUMULT_LAKE_PATH", &lake)
        .output()
        .expect("run tumult");

    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{printed}{}",
        stderr(&output)
    );
    assert!(
        printed.contains("Status:  2/2 PASS (score 1.00 is at or above 0.90)\n"),
        "{printed}"
    );
    assert_eq!(run_ids(&lab).len(), 2, "the GameDay journal is written");
    let lines = not_stored_lines(&output);
    assert_eq!(lines.len(), 2, "one line for each run: {}", stderr(&output));
    for line in &lines {
        assert!(line.contains(&lake.display().to_string()), "{line}");
        assert!(
            line.ends_with("Its journal is at lab.gameday.journal.toon"),
            "{line}"
        );
    }
    assert!(
        fatal_error(&output.stderr).starts_with(NOT_STORED),
        "{}",
        stderr(&output)
    );
}

// ── Through the daemon ────────────────────────────────────────

/// The daemon of a test: its API on a loopback port, over a lake of its
/// own.
struct Daemon {
    base: String,
    _dir: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
}

impl Daemon {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let lake = dir.path().join("lake.duckdb");
        Self::serving(dir, &lake)
    }

    /// A daemon over the lake at `lake`, as tumultd opens the lake that a
    /// command wrote before it started.
    fn over(lake: &Path) -> Self {
        Self::serving(tempfile::tempdir().expect("temp dir"), lake)
    }

    fn serving(dir: tempfile::TempDir, lake: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let base = runtime.block_on(serve(dir.path(), lake));
        Self {
            base,
            _dir: dir,
            runtime,
        }
    }

    /// The JSON answer of `GET {path}`, which must be a 200.
    fn get(&self, path: &str) -> Value {
        let url = format!("{}{path}", self.base);
        self.runtime.block_on(async move {
            let answer = reqwest::get(&url).await.expect("an answer");
            assert_eq!(answer.status().as_u16(), 200, "GET {url}");
            answer.json().await.expect("a JSON answer")
        })
    }

    /// The id of the one game day that `GET /api/gamedays` lists, which
    /// must be the game day of [`write_gameday`].
    fn the_one_gameday(&self) -> String {
        let list = self.get("/api/gamedays");
        let days = list["gamedays"]
            .as_array()
            .unwrap_or_else(|| panic!("no list of GameDays: {list}"));
        assert_eq!(days.len(), 1, "{list}");
        assert_eq!(days[0]["name"], TITLE, "{list}");
        days[0]["id"].as_str().expect("an id").to_string()
    }

    /// The ids of the runs that `GET /api/experiments` lists.
    fn listed_ids(&self) -> BTreeSet<String> {
        let url = format!("{}/api/experiments", self.base);
        let list: Value = self.runtime.block_on(async move {
            reqwest::get(&url)
                .await
                .expect("an answer")
                .json()
                .await
                .expect("a JSON answer")
        });
        list["experiments"]
            .as_array()
            .unwrap_or_else(|| panic!("no list of runs: {list}"))
            .iter()
            .filter_map(|run| run["id"].as_str().map(str::to_string))
            .collect()
    }

    /// The ids the API lists, once it lists every id of `ids`.
    fn wait_for(&self, ids: &BTreeSet<String>) -> BTreeSet<String> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let listed = self.listed_ids();
            if listed.is_superset(ids) || Instant::now() >= deadline {
                return listed;
            }
            // sleep: poll interval, bounded by the deadline above
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Serve the API of the daemon over the lake `db_path`, with its single
/// writer, and its reports in `dir`. Its base URL.
async fn serve(dir: &Path, db_path: &Path) -> String {
    let db_path = db_path.to_path_buf();
    let store = tumult_lake::Store::open(&db_path).expect("the lake");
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
        db_path,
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

#[test]
fn a_game_day_beside_a_daemon_sends_each_of_its_runs_through_the_api() {
    let daemon = Daemon::start();
    let lab = Lab::with_state("ok");
    write_gameday(&lab);

    let output = run_gameday(&lab, &[])
        .env("TUMULT_DAEMON_URL", &daemon.base)
        .env_remove("TUMULT_DAEMON_TOKEN")
        .env_remove("TUMULT_DAEMON_CA_FILE")
        .output()
        .expect("run tumult");

    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{printed}{}",
        stderr(&output)
    );
    let via = format!("{STORED} via daemon ({})\n", daemon.base);
    assert_eq!(printed.matches(&via).count(), 2, "{printed}");
    let ids = run_ids(&lab);
    assert_eq!(ids.len(), 2, "{ids:?}");
    let listed = daemon.wait_for(&ids);
    assert!(listed.is_superset(&ids), "{ids:?} not in {listed:?}");
    assert!(
        !lab.path("lake.duckdb").exists(),
        "a run of the GameDay went to the local lake"
    );
}

// ── On the GameDays page ──────────────────────────────────────

#[test]
fn a_game_day_beside_a_daemon_shows_on_the_gamedays_page_and_its_boards() {
    let daemon = Daemon::start();
    let lab = Lab::with_state("ok");
    write_gameday(&lab);
    let run = |more: &[&str]| {
        let output = run_gameday(&lab, more)
            .env("TUMULT_DAEMON_URL", &daemon.base)
            .env_remove("TUMULT_DAEMON_TOKEN")
            .env_remove("TUMULT_DAEMON_CA_FILE")
            .output()
            .expect("run tumult");
        let printed = stdout(&output);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{printed}{}",
            stderr(&output)
        );
        printed
    };

    let printed = run(&[]);
    assert!(
        printed.ends_with(&format!("{DAY_STORED} via daemon ({})\n", daemon.base)),
        "{printed}"
    );
    let first = journal(&lab);
    let id = daemon.the_one_gameday();

    let scores = daemon.get(&format!("/api/gamedays/{id}/scoreboard"));
    let campaigns = scores["campaigns"].as_array().expect("campaigns");
    assert_eq!(campaigns.len(), 1, "{scores}");
    let campaign = &campaigns[0];
    assert_eq!(campaign["run_id"], first.gameday_id.as_str(), "{scores}");
    assert_eq!(campaign["source"], "cli", "{scores}");
    assert_eq!(campaign["state"], "passed", "{scores}");
    // The score that the command printed, and its medal.
    assert!(
        close(
            &campaign["score"]["overall"],
            first.resilience_score.overall
        ),
        "{scores}"
    );
    assert_eq!(campaign["tier"], "gold", "{scores}");
    let steps = campaign["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 2, "{scores}");
    assert!(steps.iter().all(|s| s["verdict"] == "pass"), "{scores}");

    let board = daemon.get("/api/gamedays/board");
    let day = &board["gamedays"][0];
    assert_eq!(day["id"], id.as_str(), "{board}");
    assert_eq!(day["campaigns"], 1, "{board}");
    assert_eq!(day["sources"], json!(["cli"]), "{board}");
    assert_eq!(
        day["latest"]["run_id"],
        first.gameday_id.as_str(),
        "{board}"
    );
    let team = &board["teams"][0];
    assert_eq!(team["team"], UNASSIGNED, "{board}");
    assert_eq!(team["steps"], 2, "{board}");
    let points = team["points"].as_u64().expect("points");

    // The same game day again: still one GameDay, now with two campaigns,
    // and each step counts once.
    run(&["--force"]);
    let second = journal(&lab);
    assert_eq!(daemon.the_one_gameday(), id);
    let scores = daemon.get(&format!("/api/gamedays/{id}/scoreboard"));
    let newest_first: Vec<&Value> = scores["campaigns"]
        .as_array()
        .expect("campaigns")
        .iter()
        .map(|c| &c["run_id"])
        .collect();
    assert_eq!(
        newest_first,
        [&json!(second.gameday_id), &json!(first.gameday_id)],
        "{scores}"
    );
    let board = daemon.get("/api/gamedays/board");
    assert_eq!(board["gamedays"][0]["campaigns"], 2, "{board}");
    assert_eq!(board["teams"][0]["steps"], 4, "{board}");
    assert_eq!(board["teams"][0]["points"], points * 2, "{board}");
}

#[test]
fn a_game_day_with_no_daemon_shows_when_the_daemon_opens_its_lake() {
    let lab = Lab::with_state("ok");
    write_gameday(&lab);

    let output = run_gameday(&lab, &[]).output().expect("run tumult");

    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{printed}{}",
        stderr(&output)
    );
    assert!(printed.ends_with(&format!("{DAY_STORED}\n")), "{printed}");
    let journal = journal(&lab);

    let daemon = Daemon::over(&lab.path("lake.duckdb"));
    let id = daemon.the_one_gameday();
    let scores = daemon.get(&format!("/api/gamedays/{id}/scoreboard"));
    let campaign = &scores["campaigns"][0];
    assert_eq!(campaign["run_id"], journal.gameday_id.as_str(), "{scores}");
    assert_eq!(campaign["source"], "cli", "{scores}");
    assert!(
        close(
            &campaign["score"]["overall"],
            journal.resilience_score.overall
        ),
        "{scores}"
    );
    assert_eq!(
        campaign["steps"].as_array().map(Vec::len),
        Some(2),
        "{scores}"
    );
    let board = daemon.get("/api/gamedays/board");
    assert_eq!(board["gamedays"][0]["campaigns"], 1, "{board}");
    assert_eq!(board["teams"][0]["steps"], 2, "{board}");
}
