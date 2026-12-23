//! What the facts say when there is little, too much or nothing to say, and
//! what a slow, a full or an old source does to an answer. Each test speaks
//! to the real server, over a lake in a temp dir or beside a daemon.

mod support;

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tumult_core::types::{
    ActivityResult, ActivityStatus, ActivityType, Experiment, ExperimentStatus, ExperimentTarget,
    Journal,
};
use tumult_lake::{SpanRow, Store, Writer};

use support::daemon::Daemon;
use support::facts_lake;
use support::{is_error, text, HttpServer, Setup};

const NO_RATE_LIMIT: (&str, &str) = ("TUMULT_MCP_RATE_LIMIT_RPS", "0");
const SECOND: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * SECOND;

/// The article the runs of [`facts_lake`] count for.
const ARTICLE: &str = "25";

fn now() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock after 1970");
    i64::try_from(since.as_nanos()).expect("a time that fits")
}

fn definition(title: &str, place: &str) -> Experiment {
    Experiment {
        title: title.into(),
        target: Some(ExperimentTarget {
            system: format!("db-{place}"),
            technology: None,
            environment: Some(place.into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    }
}

/// The run `id` of `title` at `at_ns`, with `steps` as its method: each a
/// name and whether it succeeded.
fn journal(
    id: &str,
    title: &str,
    at_ns: i64,
    status: ExperimentStatus,
    steps: &[(String, bool)],
) -> Journal {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.experiment_title = title.into();
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = at_ns + 60 * SECOND;
    journal.duration_ms = 60_000;
    journal.method_results = steps
        .iter()
        .zip(0_i64..)
        .map(|((name, ok), n)| ActivityResult {
            name: name.clone(),
            activity_type: ActivityType::Action,
            status: if *ok {
                ActivityStatus::Succeeded
            } else {
                ActivityStatus::Failed
            },
            started_at_ns: at_ns + n,
            duration_ms: 1,
            output: None,
            error: (!ok).then(|| "it did not work".into()),
            trace_id: "t".into(),
            span_id: format!("s{n}").as_str().into(),
        })
        .collect();
    journal
}

/// One step that succeeded.
fn one_step() -> Vec<(String, bool)> {
    vec![("step".to_string(), true)]
}

/// Write to the lake of `setup`, made when it is not there.
fn write(setup: &Setup, with: impl FnOnce(&Writer)) {
    let store = Store::open(&setup.lake).unwrap();
    with(&store.writer().unwrap());
}

fn store(writer: &Writer, journal: &Journal, place: &str) {
    let experiment = definition(&journal.experiment_title, place);
    writer.ingest_journal(journal, Some(&experiment)).unwrap();
}

fn answer_of(result: &Value) -> Value {
    assert!(!is_error(result), "{result}");
    result["structuredContent"].clone()
}

/// The JSON of a resource that was read, or the message of the refusal.
fn read(answer: &Value) -> Result<Value, String> {
    let Some(said) = answer["result"]["contents"][0]["text"].as_str() else {
        return Err(answer["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_string());
    };
    Ok(serde_json::from_str(said).expect("JSON"))
}

fn cut_says(answer: &Value, what: &str) -> bool {
    answer["cut"]
        .as_array()
        .expect("what was cut")
        .iter()
        .any(|line| line.as_str().is_some_and(|line| line.contains(what)))
}

/// A daemon that answers as `routes` do, and names every token as a viewer
/// of its own.
struct StandIn {
    url: String,
    _runtime: tokio::runtime::Runtime,
}

impl StandIn {
    fn with(routes: axum::Router) -> Self {
        async fn who(headers: axum::http::HeaderMap) -> axum::Json<Value> {
            let token = headers["authorization"]
                .to_str()
                .unwrap()
                .replace("Bearer ", "");
            axum::Json(json!({
                "user_id": token, "username": token, "role": "viewer", "environments": [],
            }))
        }
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let url = runtime.block_on(async {
            let app = routes.route("/api/mcp/principal", axum::routing::get(who));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await });
            url
        });
        Self {
            url,
            _runtime: runtime,
        }
    }

    fn server(&self, setup: &Setup) -> HttpServer {
        setup.http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &self.url)])
    }
}

/// Call `tool` as the user of `token` and give the answer and its time.
fn timed(http: &HttpServer, token: &str, tool: &str) -> (Value, Duration) {
    let started = Instant::now();
    let params = json!({ "name": tool, "arguments": {} });
    let reply = http.ask(Some(token), &[], "tools/call", &params);
    let answer = reply
        .message(&json!(1))
        .unwrap_or_else(|| panic!("no answer: {} {}", reply.status, reply.body));
    (answer["result"].clone(), started.elapsed())
}

#[test]
fn a_run_that_could_not_be_stored_says_so_in_words_and_how_to_store_it() {
    let setup = Setup::new();
    write(&setup, |_| {});
    support::write_process_experiment(&setup.workspace, "exp.toon", "echo", &["hello"]);
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    // This process reads the lake for longer than a run waits for it.
    let reader = Store::at(&setup.lake).read_only().unwrap();
    let run = json!({ "experiment_path": "exp.toon" });
    let ran = server.call("tumult_run_experiment", run);
    drop(reader);

    let said = text(&ran);
    let first = said.lines().next().unwrap_or_default();
    assert!(first.starts_with("The run was not stored: "), "{said}");
    let journal = setup.workspace.canonicalize().unwrap().join("journal.toon");
    for part in [
        journal.to_str().unwrap(),
        "tumult export",
        "tumultd import",
        setup.lake.to_str().unwrap(),
    ] {
        assert!(first.contains(part), "{part}: {first}");
    }
    assert!(ran["structuredContent"]["ingestion"]
        .as_str()
        .is_some_and(|told| told.starts_with("failed: ")));

    let again = json!({ "experiment_path": "exp.toon", "journal_path": "second.toon" });
    let stored = server.call("tumult_run_experiment", again);
    assert_eq!(stored["structuredContent"]["ingestion"], "ingested");
    assert!(!text(&stored).contains("not stored"), "{stored}");
}

#[test]
fn a_run_ends_beside_reads_of_the_facts_and_is_stored() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    support::write_process_experiment(&setup.workspace, "exp.toon", "echo", &["hello"]);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut reader = setup.server_with(&[NO_RATE_LIMIT]);
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let told: Vec<Value> = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                reader.call("tumult_due", json!({}));
            }
        });
        let told = (0..5)
            .map(|n| {
                let run = json!({
                    "experiment_path": "exp.toon", "journal_path": format!("j{n}.toon"),
                });
                server.call("tumult_run_experiment", run)
            })
            .collect();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        told
    });
    for run in &told {
        assert_eq!(run["structuredContent"]["ingestion"], "ingested", "{run}");
    }
}

#[test]
fn a_run_of_one_environment_is_found_behind_500_newer_ones_of_another() {
    let setup = Setup::new();
    let start = now() - DAY;
    write(&setup, |writer| {
        let old = journal(
            "behind",
            "Old",
            start - DAY,
            ExperimentStatus::Deviated,
            &one_step(),
        );
        store(writer, &old, "staging");
        for n in 0..500_i64 {
            let run = journal(
                &format!("p{n}"),
                "New",
                start + n * SECOND,
                ExperimentStatus::Completed,
                &one_step(),
            );
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);

    let staging = json!({ "environment": "staging" });
    let found = answer_of(&server.call("tumult_run_findings", staging));
    assert_eq!(found["facts"]["runs"][0]["id"], "behind", "{found}");
    assert_eq!(found["cut"], json!([]), "{found}");
    let every = answer_of(&server.call("tumult_run_findings", json!({})));
    assert!(cut_says(&every, "the first 20 of 500 or more"), "{every}");
    let none = json!({ "environment": "nowhere" });
    let none = answer_of(&server.call("tumult_run_findings", none));
    assert_eq!(none["facts"]["runs"], json!([]), "{none}");
}

#[test]
fn an_article_that_nothing_was_judged_for_is_not_one_with_nothing_missing() {
    let setup = Setup::new();
    write(&setup, |writer| {
        let run = journal(
            "r",
            "One",
            now() - DAY,
            ExperimentStatus::Deviated,
            &one_step(),
        );
        store(writer, &run, "prod");
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let answer = answer_of(&server.call("tumult_evidence", json!({ "article": ARTICLE })));
    let judged = &answer["facts"]["judged"];
    assert_eq!(judged["state"], "not_judged", "{answer}");
    assert!(
        judged["reason"]
            .as_str()
            .is_some_and(|why| why.contains("no function")),
        "{answer}"
    );
    assert_eq!(answer["facts"]["missing"], Value::Null, "{answer}");
    drop(server);

    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let mut article = |n: &str| answer_of(&server.call("tumult_evidence", json!({ "article": n })));
    // The firm of the lake has the full profile: Art. 16 is for the others.
    let other = article("16");
    assert_eq!(
        other["facts"]["judged"]["state"], "not_applicable",
        "{other}"
    );
    assert!(
        other["facts"]["judged"]["reason"]
            .as_str()
            .is_some_and(|why| why.contains("full")),
        "{other}"
    );
    assert_eq!(other["facts"]["missing"], Value::Null, "{other}");
    let judged = article("12");
    assert_eq!(judged["facts"]["judged"]["state"], "judged", "{judged}");
    assert!(judged["facts"]["missing"].is_array(), "{judged}");
}

/// Each list of the facts that is empty has its meaning in `empty`.
fn assert_each_empty_list_is_explained(answer: &Value, what: &str) {
    let facts = answer["facts"].as_object().expect("the facts");
    for (name, value) in facts {
        if value.as_array().is_some_and(Vec::is_empty) {
            assert!(
                answer["empty"][name]
                    .as_str()
                    .is_some_and(|why| !why.is_empty()),
                "{what}: {name} is empty and nothing says why: {answer}"
            );
        }
    }
}

#[test]
fn an_empty_list_says_whether_there_is_none_or_it_is_not_known() {
    let setup = Setup::new();
    write(&setup, |_| {});
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    for (tool, arguments, list) in [
        ("tumult_risks", json!({}), "risks"),
        ("tumult_due", json!({}), "dr_tests"),
        ("tumult_due", json!({}), "slo_tests"),
        ("tumult_due", json!({}), "evidence"),
        ("tumult_suggest_experiments", json!({}), "candidates"),
    ] {
        let answer = answer_of(&server.call(tool, arguments));
        assert!(
            answer["empty"][list]
                .as_str()
                .is_some_and(|why| why.starts_with("not known: ")),
            "{tool} {list}: {answer}"
        );
        assert_each_empty_list_is_explained(&answer, tool);
    }
    // The lake is the only place of a run and of a draft: no row means none.
    for (tool, list) in [
        ("tumult_run_findings", "runs"),
        ("tumult_backlog", "drafts"),
    ] {
        let answer = answer_of(&server.call(tool, json!({})));
        assert!(
            answer["empty"][list]
                .as_str()
                .is_some_and(|why| why.starts_with("none: ")),
            "{tool}: {answer}"
        );
        assert_each_empty_list_is_explained(&answer, tool);
    }
    for uri in ["tumult://dr-due", "tumult://gameday-board"] {
        let answer = read(&server.request("resources/read", json!({ "uri": uri }))).unwrap();
        assert_each_empty_list_is_explained(&answer, uri);
    }
    drop(server);

    // With facts, an empty list is a finding.
    let setup = Setup::new();
    let days = facts_lake::make(&setup.lake);
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let same = facts_lake::held("prod");
    let compared = json!({ "before": same, "after": same });
    let compared = answer_of(&server.call("tumult_compare_runs", compared));
    assert_eq!(compared["facts"]["changes"], json!([]));
    assert!(compared["empty"]["changes"]
        .as_str()
        .is_some_and(|why| why.starts_with("none: ")));
    let risks = answer_of(&server.call("tumult_risks", json!({})));
    assert_eq!(
        risks["empty"],
        json!({ "suppressed": "none: no risk that you may see is accepted" })
    );
    // The lake holds runs, and none for one of these.
    for asked in [
        json!({ "outcome": "aborted" }),
        json!({ "target": "nowhere" }),
        json!({ "environment": "nowhere" }),
    ] {
        let runs = answer_of(&server.call("tumult_run_findings", asked.clone()));
        assert_eq!(
            runs["empty"],
            json!({ "runs": "none: no run that you may see matches" }),
            "{asked}"
        );
    }
    let nowhere = json!({ "environment": "nowhere" });
    let nowhere = answer_of(&server.call("tumult_due", nowhere));
    assert_each_empty_list_is_explained(&nowhere, "tumult_due nowhere");
    for uri in [
        format!("tumult://gameday-scoreboard/{}", days[0]),
        format!("tumult://run/{same}"),
        "tumult://starmap/svc%3Adb-prod".to_string(),
    ] {
        let answer = read(&server.request("resources/read", json!({ "uri": uri }))).unwrap();
        assert_each_empty_list_is_explained(&answer, &uri);
    }
}

#[test]
fn the_steps_past_the_cap_are_not_said_to_be_read_and_give_no_digest() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    let at = now() - DAY;
    let steps = |bad: Option<usize>| -> Vec<(String, bool)> {
        (0..2100)
            .map(|n| (format!("s{n}"), Some(n) != bad))
            .collect()
    };
    write(&setup, |writer| {
        for (id, bad) in [("long-a", None), ("long-b", Some(2050))] {
            let run = journal(id, "Long", at, ExperimentStatus::Completed, &steps(bad));
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);

    let found = answer_of(&server.call("tumult_run_findings", json!({ "run_id": "long-b" })));
    assert!(
        cut_says(&found, "the first 2000 of 2000 or more"),
        "{found}"
    );
    assert!(
        found["empty"]["steps_not_succeeded"]
            .as_str()
            .is_some_and(|why| why.starts_with("not known: ")),
        "{found}"
    );
    let pair = json!({ "before": "long-a", "after": "long-b" });
    let compared = answer_of(&server.call("tumult_compare_runs", pair));
    assert!(cut_says(&compared, "steps"), "{compared}");
    assert!(
        compared["empty"]["changes"]
            .as_str()
            .is_some_and(|why| why.starts_with("not known: ")),
        "{compared}"
    );

    let evidence = answer_of(&server.call("tumult_evidence", json!({ "article": ARTICLE })));
    let runs = evidence["facts"]["runs"].as_array().unwrap();
    let long = runs.iter().find(|run| run["run_id"] == "long-b").unwrap();
    assert_eq!(long["facts_sha256"], Value::Null, "{long}");
    assert!(
        long["no_sha256"]
            .as_str()
            .is_some_and(|why| why.contains("2000")),
        "{long}"
    );
    let short = runs
        .iter()
        .find(|run| run["run_id"] == facts_lake::held("prod"))
        .unwrap();
    assert_eq!(short["no_sha256"], Value::Null, "{short}");
    assert!(short["facts_sha256"].is_string(), "{short}");
}

#[test]
fn only_the_newest_20_runs_of_an_article_get_a_digest_and_the_others_say_why() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    write(&setup, |writer| {
        for n in 0..20_i64 {
            let run = journal(
                &format!("new-{n}"),
                "Many",
                now() - DAY + n * SECOND,
                ExperimentStatus::Completed,
                &one_step(),
            );
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let answer = answer_of(&server.call("tumult_evidence", json!({ "article": ARTICLE })));
    let runs = answer["facts"]["runs"].as_array().unwrap();
    assert!(runs.len() > 20, "{answer}");
    for (at, run) in runs.iter().enumerate() {
        assert_eq!(run["facts_sha256"].is_string(), at < 20, "{at}: {run}");
        let why = run["no_sha256"].as_str().unwrap_or_default();
        assert_eq!(why.contains("newest 20"), at >= 20, "{at}: {run}");
    }
    let said = format!("runs with facts_sha256: the first 20 of {}", runs.len());
    assert!(cut_says(&answer, &said), "{answer}");
}

#[test]
fn a_run_with_another_ending_or_title_has_another_digest() {
    let at = now() - DAY;
    let digest = |title: &str, status: ExperimentStatus| {
        let setup = Setup::new();
        facts_lake::make(&setup.lake);
        write(&setup, |writer| {
            store(
                writer,
                &journal("same", title, at, status, &one_step()),
                "prod",
            );
        });
        let mut server = setup.server_with(&[NO_RATE_LIMIT]);
        let answer = answer_of(&server.call("tumult_evidence", json!({ "article": ARTICLE })));
        let runs = answer["facts"]["runs"].as_array().unwrap().clone();
        let run = runs.iter().find(|run| run["run_id"] == "same").unwrap();
        run["facts_sha256"].as_str().unwrap().to_string()
    };
    let first = digest("One", ExperimentStatus::Completed);
    assert_eq!(first, digest("One", ExperimentStatus::Completed));
    assert_ne!(first, digest("One", ExperimentStatus::Failed));
    assert_ne!(first, digest("Two", ExperimentStatus::Completed));
}

#[test]
fn the_second_of_two_steps_with_one_name_is_compared_too() {
    let setup = Setup::new();
    write(&setup, |writer| {
        for (id, second) in [("a", true), ("b", false)] {
            let steps = [("kill".to_string(), true), ("kill".to_string(), second)];
            let run = journal(
                id,
                "Twice",
                now() - DAY,
                ExperimentStatus::Completed,
                &steps,
            );
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let pair = json!({ "before": "a", "after": "b" });
    let compared = answer_of(&server.call("tumult_compare_runs", pair));
    assert_eq!(
        compared["facts"]["changes"],
        json!([{
            "what": "step method/kill (2).status", "before": "succeeded", "after": "failed",
        }]),
        "{compared}"
    );
}

/// 1,700 services that each call `hub`.
fn a_hub(writer: &Writer) {
    let at = now() - 3600 * SECOND;
    let span =
        |service: String, id: String, parent: Option<String>, kind: &str, n: usize| SpanRow {
            ts_ns: at,
            trace_id: format!("t{n}"),
            span_id: id,
            parent_span_id: parent,
            span_name: "q".into(),
            span_kind: kind.into(),
            service_name: service,
            target_environment: Some("prod".into()),
            resource_attrs: vec![("deployment.environment.name".into(), "prod".into())],
            events: "[]".into(),
            ..SpanRow::default()
        };
    let spans: Vec<SpanRow> = (0..1700)
        .flat_map(|n| {
            [
                span(format!("c{n}"), format!("a{n}"), None, "Client", n),
                span(
                    "hub".into(),
                    format!("b{n}"),
                    Some(format!("a{n}")),
                    "Server",
                    n,
                ),
            ]
        })
        .collect();
    writer.insert_spans(&spans).unwrap();
}

#[test]
fn a_node_with_many_neighbours_is_found() {
    let setup = Setup::new();
    write(&setup, a_hub);
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let uri = json!({ "uri": "tumult://starmap/svc%3Ahub" });
    let node = read(&server.request("resources/read", uri)).expect("the node is there");
    assert_eq!(node["facts"]["node"]["id"], "svc:hub");
    assert!(cut_says(&node, "of 1700"), "{}", node["cut"]);
}

#[test]
fn a_map_that_folds_or_cuts_says_so() {
    let map = |focus: &str| {
        let hub = json!({ "id": "svc:hub", "kind": "service", "label": "hub", "env": null });
        let folded = focus == "svc:folded";
        json!({
            "as_of_ns": 1, "range": "7d", "focus_found": focus != "svc:gone", "truncated": true,
            "counts": { "clustered": 7 }, "edges": [], "nodes": if folded { json!([]) } else { json!([hub]) },
        })
    };
    let daemon = StandIn::with(axum::Router::new().route(
        "/api/starmap",
        axum::routing::get(
            move |axum::extract::Query(asked): axum::extract::Query<
                std::collections::HashMap<String, String>,
            >| async move { axum::Json(map(&asked["focus"])) },
        ),
    ));
    let setup = Setup::new();
    let http = daemon.server(&setup);
    let session = http.session(Some("kro_a"));
    let node = |id: &str| {
        let uri = format!("tumult://starmap/{}", id.replace(':', "%3A"));
        read(&session.request("resources/read", &json!({ "uri": uri })))
    };
    let hub = node("svc:hub").unwrap();
    assert!(cut_says(&hub, "7 nodes"), "{hub}");
    assert!(cut_says(&hub, "row limit"), "{hub}");
    let folded = node("svc:folded").unwrap_err();
    assert!(folded.contains("too many neighbours"), "{folded}");
    let gone = node("svc:gone").unwrap_err();
    assert!(gone.contains("no node with this id"), "{gone}");
}

/// A daemon whose every read of the runs of an SLO takes 2 s.
fn a_slow_daemon() -> StandIn {
    use axum::routing::get;
    let slos: Vec<Value> = (0..30)
        .map(|n| json!({ "id": format!("s{n}"), "status": "active" }))
        .collect();
    let given = |body: Value| get(move || async move { axum::Json(body) });
    StandIn::with(
        axum::Router::new()
            .route(
                "/api/dr",
                given(json!({ "as_of_ns": 1, "targets": [], "summary": { "states": {} } })),
            )
            .route("/api/slos", given(json!({ "slos": slos })))
            .route("/api/risks", given(json!({ "risks": [] })))
            .route(
                "/api/slos/{id}/runs",
                get(|| async {
                    // sleep: this daemon is slow
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    axum::Json(json!({ "runs": [] }))
                }),
            ),
    )
}

#[test]
fn a_slow_daemon_ends_a_call_in_time_and_holds_up_no_other_user() {
    let daemon = a_slow_daemon();
    let setup = Setup::new();
    let http = daemon.server(&setup);
    std::thread::scope(|scope| {
        let calls: Vec<_> = (0..12)
            .map(|n| {
                let http = &http;
                scope.spawn(move || timed(http, &format!("kro_u{}", n % 2), "tumult_due"))
            })
            .collect();
        // sleep: the calls are under way
        std::thread::sleep(Duration::from_secs(3));
        let (found, took) = timed(&http, "kro_other", "tumult_discover");
        assert!(!is_error(&found), "{found}");
        assert!(
            took < Duration::from_secs(5),
            "another tool waited {took:?}"
        );
        let (due, took) = timed(&http, "kro_other", "tumult_risks");
        assert!(!is_error(&due), "{due}");
        assert!(
            took < Duration::from_secs(5),
            "the facts of another user waited {took:?}"
        );
        let mut answered = 0;
        for call in calls {
            let (due, took) = call.join().unwrap();
            assert!(took < Duration::from_secs(45), "a call took {took:?}");
            if is_error(&due) {
                assert!(text(&due).contains("30 s"), "{due}");
                continue;
            }
            answered += 1;
            assert!(cut_says(&answer_of(&due), "within 30 s"), "{due}");
        }
        assert!(answered >= 2, "a slow daemon still answers in part");
    });
}

#[test]
fn a_run_too_large_to_read_is_told_and_stops_no_other() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    write(&setup, |writer| {
        let steps: Vec<(String, bool)> = (0..1900).map(|n| (format!("s{n}"), false)).collect();
        let mut run = journal(
            "huge",
            "Huge",
            now() - DAY,
            ExperimentStatus::Failed,
            &steps,
        );
        for step in &mut run.method_results {
            step.output = Some("o".repeat(10_000));
        }
        store(writer, &run, "prod");
    });
    std::fs::copy(&setup.lake, setup.outside.join("daemon.duckdb")).unwrap();
    let daemon = Daemon::start(&setup.outside);
    let http = setup.http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &daemon.url)]);
    let session = http.session(Some(&daemon.viewer));
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let mut both = |tool: &str, arguments: Value| {
        [
            server.call(tool, arguments.clone()),
            session.call(tool, &arguments),
        ]
    };
    for refused in both("tumult_run_findings", json!({ "run_id": "huge" })) {
        assert!(is_error(&refused), "{refused}");
        assert!(text(&refused).contains("too large"), "{}", text(&refused));
    }
    for answer in both("tumult_evidence", json!({ "article": ARTICLE })) {
        let answer = answer_of(&answer);
        let runs = answer["facts"]["runs"].as_array().unwrap();
        let huge = runs.iter().find(|run| run["run_id"] == "huge").unwrap();
        assert_eq!(huge["facts_sha256"], Value::Null, "{huge}");
        assert!(huge["no_sha256"]
            .as_str()
            .is_some_and(|why| why.contains("too large")));
        assert!(
            runs.iter().any(|run| run["facts_sha256"].is_string()),
            "{answer}"
        );
    }
}

#[test]
fn a_run_that_was_aborted_is_no_test_of_an_slo() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    write(&setup, |writer| {
        for (id, slo) in [("cut-1", "slo-prod-untested"), ("cut-2", "slo-prod-old")] {
            let mut run = journal(
                id,
                "Cut short",
                now() - DAY,
                ExperimentStatus::Aborted,
                &one_step(),
            );
            run.slo_impacts = vec![tumult_core::slo::SloImpact {
                slo_id: slo.into(),
                objectives: vec!["errors".into()],
                target: 0.99,
                window_days: 28,
                probes: vec![],
                valid_events: 0,
                bad_events: 0,
                burn_rate: None,
                budget_burned: None,
                downtime_seen_s: None,
                recovered: None,
                rts: None,
                advice_at_start: None,
            }];
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let due = answer_of(&server.call("tumult_due", json!({ "environment": "prod" })));
    let late: Vec<_> = due["facts"]["slo_tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|slo| ["id", "state", "age_days"].map(|key| slo[key].clone()))
        .collect();
    assert_eq!(
        late,
        [
            [json!("slo-prod-old"), json!("stale"), json!(40)],
            [
                json!("slo-prod-untested"),
                json!("never_tested"),
                Value::Null
            ],
        ],
        "{due}"
    );
}

#[test]
fn an_slo_whose_newest_50_runs_prove_nothing_is_not_known() {
    use axum::routing::get;
    let given = |body: Value| get(move || async move { axum::Json(body) });
    let runs = |count: usize| {
        let run = json!({ "run_id": "r", "started_at_ns": 1, "verdict": "no_evidence" });
        json!({ "runs": vec![run; count] })
    };
    let slo = |id: &str| json!({ "id": id, "status": "active" });
    let daemon = StandIn::with(
        axum::Router::new()
            .route(
                "/api/dr",
                given(json!({ "as_of_ns": 2, "targets": [], "summary": { "states": {} } })),
            )
            .route("/api/slos", given(json!({ "slos": [slo("a"), slo("b")] })))
            .route("/api/risks", given(json!({ "risks": [] })))
            .route("/api/slos/a/runs", given(runs(50)))
            .route("/api/slos/b/runs", given(runs(49))),
    );
    let setup = Setup::new();
    let http = daemon.server(&setup);
    let due = answer_of(&http.session(Some("kro_a")).call("tumult_due", &json!({})));
    let states: Vec<_> = due["facts"]["slo_tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|slo| slo["state"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(states, ["not_known", "never_tested"], "{due}");
}

#[test]
fn an_answer_is_at_most_32_kb_whatever_its_text_holds() {
    let setup = Setup::new();
    write(&setup, |writer| {
        for n in 0..25_i64 {
            let title = format!("{}{n}", "<".repeat(900));
            let run = journal(
                &format!("lt{n}"),
                &title,
                now() - DAY + n * SECOND,
                ExperimentStatus::Failed,
                &one_step(),
            );
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    for tool in ["tumult_run_findings", "tumult_risks"] {
        let answer = server.call(tool, json!({}));
        let said = text(&answer);
        assert!(said.len() <= 32_768, "{tool}: {}", said.len());
        assert!(said.len() > 16_000, "{tool}: no more is cut than it takes");
        assert!(cut_says(&answer_of(&answer), "the first"), "{tool}");
    }
}

#[test]
fn an_old_lake_says_that_it_is_old_and_stays_as_it_is() {
    let setup = Setup::new();
    let shape = |name: &str| {
        let shapes = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(shapes.join(format!("../tumult-lake/tests/shapes/{name}.sql")))
            .unwrap()
    };
    let old = shape("v26-3.0.4");
    let storage = old
        .lines()
        .find_map(|line| line.strip_prefix("-- storage_compatibility_version = "))
        .unwrap();
    let config = duckdb::Config::default()
        .with("storage_compatibility_version", storage)
        .unwrap();
    let conn = duckdb::Connection::open_with_flags(&setup.lake, config).unwrap();
    conn.execute_batch(&old).unwrap();
    drop(conn);
    let before = std::fs::read(&setup.lake).unwrap();
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    for tool in ["tumult_risks", "tumult_due", "tumult_run_findings"] {
        let refused = server.call(tool, json!({}));
        assert!(is_error(&refused), "{refused}");
        let said = text(&refused);
        assert!(said.contains("schema 26"), "{said}");
        assert!(said.contains("once for writing"), "{said}");
        assert!(!said.contains("TUMULT_DAEMON_URL"), "{said}");
    }
    assert_eq!(before, std::fs::read(&setup.lake).unwrap());
}

#[test]
fn a_daemon_that_refuses_is_told_in_words_a_person_can_act_on() {
    use axum::http::StatusCode;
    let body = |status: u16, said: &'static str| {
        let status = StatusCode::from_u16(status).unwrap();
        axum::routing::get(move || async move { (status, axum::Json(json!({ "error": said }))) })
    };
    let outside = "environment prod is outside the principal's scopes";
    let daemon = StandIn::with(
        axum::Router::new()
            .route("/api/risks", body(500, "at /srv/private/lake.duckdb"))
            .route("/api/dr", body(429, "at /srv/private/lake.duckdb"))
            .route("/api/experiments", body(403, outside)),
    );
    let setup = Setup::new();
    let http = daemon.server(&setup);
    let session = http.session(Some("kro_a"));
    let told = |tool: &str| {
        let refused = session.call(tool, &json!({}));
        assert!(is_error(&refused), "{refused}");
        text(&refused)
    };
    let failed = told("tumult_risks");
    assert!(failed.contains("the log of the daemon"), "{failed}");
    assert!(!failed.contains("/srv"), "{failed}");
    let busy = told("tumult_due");
    assert!(busy.contains("busy") && !busy.contains("/srv"), "{busy}");
    // A 403 is of the request, and the daemon says why.
    assert!(told("tumult_run_findings").contains(outside));
}

#[test]
fn the_local_lake_is_read_while_a_daemon_writes_it() {
    let setup = Setup::new();
    facts_lake::make(&setup.outside.join("daemon.duckdb"));
    let _daemon = Daemon::start(&setup.outside);
    let held = setup.outside.join("daemon.duckdb");
    let mut server =
        setup.server_with(&[NO_RATE_LIMIT, ("TUMULT_LAKE_PATH", held.to_str().unwrap())]);
    let answer = answer_of(&server.call("tumult_risks", json!({})));
    assert!(answer["facts"]["risks"]
        .as_array()
        .is_some_and(|risks| !risks.is_empty()));
}

#[test]
fn what_is_due_does_not_depend_on_the_time_zone_of_the_server() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    let due = |zone: &str| {
        let mut server = setup.server_with(&[NO_RATE_LIMIT, ("TZ", zone)]);
        let mut facts = answer_of(&server.call("tumult_due", json!({})))["facts"].clone();
        facts.as_object_mut().unwrap().remove("as_of_ns");
        facts
    };
    let utc = due("UTC");
    assert!(utc["dr_tests"][0]["next_due_at_ns"].is_i64(), "{utc}");
    assert_eq!(utc, due("Pacific/Kiritimati"));
    assert_eq!(utc, due("America/Los_Angeles"));
}

/// `count` runs of `db-prod`, the first with the number `from`.
fn many_runs(writer: &Writer, from: i64, count: i64) {
    for n in from..from + count {
        let at = now() - (n % 20) * DAY - n * SECOND;
        let title = format!("Exp {n}");
        let run = journal(
            &format!("m{n}"),
            &title,
            at,
            ExperimentStatus::Completed,
            &one_step(),
        );
        store(writer, &run, "prod");
    }
}

#[test]
fn an_article_keeps_its_facts_however_many_runs_count_for_it() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    let mut held = 0;
    for total in [200, 300, 3000] {
        write(&setup, |writer| many_runs(writer, held, total - held));
        held = total;
        let mut server = setup.server_with(&[NO_RATE_LIMIT]);
        for article in [ARTICLE, "11"] {
            let result = server.call("tumult_evidence", json!({ "article": article }));
            let answer = answer_of(&result);
            let size = text(&result).len();
            assert!(size <= 32_768, "Art. {article}, {total} runs: {size}");
            let runs = answer["facts"]["runs"].as_array().map_or(0, Vec::len);
            assert!(runs > 0, "Art. {article}, {total} runs: {}", answer["cut"]);
            assert!(cut_says(&answer, "runs: the first "), "{}", answer["cut"]);
        }
    }
}

#[test]
fn long_names_neither_empty_an_answer_nor_make_it_too_long() {
    let setup = Setup::new();
    facts_lake::make(&setup.lake);
    let at = now() - 3600 * SECOND;
    write(&setup, |writer| {
        let span = |service: String, id: String, parent: Option<String>, kind: &str| SpanRow {
            ts_ns: at,
            trace_id: "calls".into(),
            span_id: id,
            parent_span_id: parent,
            span_name: "q".into(),
            span_kind: kind.into(),
            service_name: service,
            target_environment: Some("prod".into()),
            resource_attrs: vec![("deployment.environment.name".into(), "prod".into())],
            events: "[]".into(),
            ..SpanRow::default()
        };
        let mut spans = Vec::new();
        for n in 0..60 {
            let caller = format!("{n}{}", "\u{4e00}".repeat(300));
            spans.push(span(caller, format!("a{n}"), None, "Client"));
            let hub = span(
                "hub".into(),
                format!("b{n}"),
                Some(format!("a{n}")),
                "Server",
            );
            spans.push(hub);
        }
        writer.insert_spans(&spans).unwrap();
        for n in 0..25 {
            // The API takes an id of 100 characters, and the lake a longer one.
            let id = format!("{n:02}{}", "\u{4e00}".repeat(if n < 5 { 193 } else { 98 }));
            let run = journal(
                &id,
                &format!("Long {n}"),
                now() - DAY + n * SECOND,
                ExperimentStatus::Failed,
                &one_step(),
            );
            store(writer, &run, "prod");
        }
    });
    let mut server = setup.server_with(&[NO_RATE_LIMIT]);
    let hub = json!({ "uri": "tumult://starmap/svc%3Ahub" });
    let read_hub = server.request("resources/read", hub);
    let said = read_hub["result"]["contents"][0]["text"]
        .as_str()
        .expect("the node");
    let answer: Value = serde_json::from_str(said).unwrap();
    assert!(said.len() <= 32_768, "{}", said.len());
    assert_eq!(
        answer["facts"]["node"]["id"], "svc:hub",
        "{}",
        answer["cut"]
    );
    assert!(!answer["facts"]["near"].as_array().unwrap().is_empty());
    assert!(
        !answer["links"].to_string().contains("%E4%B8%80"),
        "no name of these can be read: {}",
        answer["links"]
    );
    assert!(
        cut_says(&answer, "links: 60 left out, their names are too long"),
        "{}",
        answer["cut"]
    );

    for (tool, arguments, list) in [
        ("tumult_run_findings", json!({}), "runs"),
        ("tumult_evidence", json!({ "article": ARTICLE }), "runs"),
        ("tumult_risks", json!({}), "risks"),
    ] {
        let result = server.call(tool, arguments);
        let answer = answer_of(&result);
        assert!(text(&result).len() <= 32_768, "{tool}");
        let rows = answer["facts"][list].as_array().map_or(0, Vec::len);
        assert!(rows > 0, "{tool}: {}", answer["cut"]);
        assert!(cut_says(&answer, "links: the first "), "{tool}");
        for link in answer["links"].as_array().unwrap() {
            let seen = server.request("resources/read", json!({ "uri": link }));
            assert!(seen.get("error").is_none(), "{tool}: {seen}");
        }
    }
}

/// A user of an environment with nothing in it learns nothing of the lake,
/// which is full.
#[test]
fn a_user_who_sees_no_environment_reads_that_it_is_not_known() {
    let setup = Setup::new();
    let lake = setup.outside.join("daemon.duckdb");
    let days = facts_lake::make(&lake);
    let daemon = Daemon::start(&setup.outside);
    write_scopes(&lake);
    let http = setup.http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &daemon.url)]);
    let user = http.session(Some(&daemon.of_staging));
    let not_known = |answer: &Value, list: &str, what: &str| {
        let said = answer["empty"][list].as_str().unwrap_or_default();
        assert!(
            said.starts_with("not known: you see no environment"),
            "{what} {list}: {said}"
        );
        assert!(
            !answer["empty"].to_string().contains("the lake"),
            "{answer}"
        );
    };
    for (tool, lists) in [
        ("tumult_risks", &["risks", "suppressed"][..]),
        ("tumult_due", &["dr_tests", "slo_tests", "evidence"][..]),
        ("tumult_run_findings", &["runs"][..]),
    ] {
        let answer = answer_of(&user.call(tool, &json!({})));
        for list in lists {
            not_known(&answer, list, tool);
        }
    }
    let read_as = |uri: &str| read(&user.request("resources/read", &json!({ "uri": uri })));
    not_known(&read_as("tumult://dr-due").unwrap(), "dr_tests", "dr-due");
    let day = format!("tumult://gameday-scoreboard/{}", days[0]);
    not_known(&read_as(&day).unwrap(), "campaigns", "scoreboard");
    not_known(
        &read_as("tumult://gameday-board").unwrap(),
        "teams",
        "gameday-board",
    );
    let evidence = answer_of(&user.call("tumult_evidence", &json!({ "article": ARTICLE })));
    assert_eq!(evidence["facts"]["judged"]["state"], "not_judged");
    assert!(!evidence["facts"]["judged"]
        .to_string()
        .contains("the lake holds"));
    for uri in [
        "tumult://risk/x",
        "tumult://run/x",
        "tumult://starmap/svc%3Adb-prod",
    ] {
        let refused = read_as(uri).unwrap_err();
        assert!(refused.contains("that you may see"), "{uri}: {refused}");
    }
}

/// Give the user of staging an environment with nothing in it.
fn write_scopes(lake: &std::path::Path) {
    let writer = Store::at(lake).writer().unwrap();
    let island = ["island".to_string()];
    writer.set_user_env_scopes("u-sam", &island).unwrap();
}
