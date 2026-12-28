//! The connector job on a real lake in a temp dir, against a stand-in for
//! `SigNoz` on 127.0.0.1.

use std::cell::Cell;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Instant;

use serde_json::{json, Value};
use tumult_connect::{open_with, Connectors, Limits};
use tumult_http::SystemResolver;
use tumult_lake::{AlertFilter, SpanRow};
use tumult_otel::logging::testing::LogCapture;
use tumult_test_utils::{until, Reply, StandIn};

use super::*;

mod dynatrace;
mod grafana;
mod incidents;

const KEY: &str = "k3y-that-nobody-may-see";
/// 2026-12-28T06:30:00Z.
const NOW: i64 = 1_798_439_400 * SECOND_NS;
const MINUTE_NS: i64 = 60 * SECOND_NS;

const ALERTS: &str = "/api/v1/alerts";
const SERVICES: &str = "/api/v2/services";
const CALLS: &str = "/api/v1/dependency_graph";
const SERIES: &str = "/api/v5/query_range";
const TRACES: &str = "/v1/traces";
const EVERYTHING: &str = r#"read = ["services", "calls", "alerts", "metrics"]"#;

thread_local! {
    /// The clock of the job: a turn reads it on the thread of its test.
    static CLOCK: Cell<i64> = const { Cell::new(NOW) };
}

fn clock() -> i64 {
    CLOCK.get()
}

/// A lake with the job for one connector, `lab`, of the environment
/// `staging`.
struct Lab {
    dir: tempfile::TempDir,
    job: ConnectorJob,
    ingest: IngestWriter,
    progress: Option<Progress>,
}

impl Lab {
    /// The job that reads the `SigNoz` `server`, with the lines `more` in
    /// its entry.
    fn new(server: &StandIn, more: &str) -> Self {
        Self::of(|dir| connector_for(dir, server, more))
    }

    /// The job for the connector that `made` writes into a folder.
    fn of(made: impl FnOnce(&Path) -> Connector) -> Self {
        CLOCK.set(NOW);
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lake.duckdb");
        let writer = Store::open(&db_path).unwrap().writer().unwrap();
        let (ingest, _) = IngestWriter::spawn(writer, 8);
        let connector = made(dir.path());
        let limits = Limits {
            time: Duration::from_secs(5),
            tries: 1,
            ..Limits::default()
        };
        let source = open_with(&connector, limits, SystemResolver);
        let job = ConnectorJob {
            db_path,
            tools: vec![Tool { connector, source }],
            labels: AlertLabels::default(),
            look: LOOK,
            now: clock,
        };
        Self {
            dir,
            job,
            ingest,
            progress: None,
        }
    }

    /// One look at what is due, at `NOW` plus `after_ns`.
    async fn turn(&mut self, after_ns: i64) {
        CLOCK.set(NOW + after_ns);
        self.job
            .turn(&mut self.progress, &self.ingest)
            .await
            .unwrap();
    }

    /// The daemon starts again: the job knows only what the lake says.
    fn restart(&mut self) {
        self.progress = None;
    }

    fn reader(&self) -> tumult_lake::Reader {
        Store::at(&self.job.db_path).read_only().unwrap()
    }

    /// How far the lake says that `feed` is.
    fn feed(&self, feed: &str) -> ConnectorFeed {
        let feeds = self.reader().connector_feeds().unwrap();
        let found = feeds.into_iter().find(|one| one.feed == feed);
        found.unwrap_or_else(|| panic!("no feed {feed}"))
    }

    /// Each row of `table`, in a stable order.
    fn rows(&self, table: &str) -> Vec<Value> {
        let sql = format!("SELECT * FROM {table} ORDER BY ALL");
        self.reader().query_json_rows(&sql).unwrap()
    }

    fn insert(&self, spans: &[SpanRow]) {
        let writer = Store::at(&self.job.db_path).writer().unwrap();
        writer.insert_spans(spans).unwrap();
    }
}

fn private(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn connector_for(dir: &Path, server: &StandIn, more: &str) -> Connector {
    connector_of("signoz", dir, server, more)
}

fn connector_of(kind: &str, dir: &Path, server: &StandIn, more: &str) -> Connector {
    let key = dir.join("key");
    private(&key, KEY);
    let file = dir.join("connectors.toml");
    let text = format!(
        "[[connector]]\nname = \"lab\"\nkind = \"{kind}\"\nurl = \"{}\"\n\
         private_address = true\nenvironment = \"staging\"\nkey_file = \"{}\"\n{more}\n",
        server.url(""),
        key.display()
    );
    connector_in(&file, &text)
}

/// The one connector of the file `file` with the text `text`.
fn connector_in(file: &Path, text: &str) -> Connector {
    private(file, text);
    Connectors::read(file).unwrap().all()[0].clone()
}

/// The bodies of the questions that `server` got on `path`.
fn asked(server: &StandIn, path: &str) -> Vec<Value> {
    let requests = server.requests();
    let on_path = requests
        .iter()
        .filter(|request| request.split_whitespace().nth(1) == Some(path));
    on_path
        .map(|request| {
            let body = request.split("\r\n\r\n").nth(1).unwrap_or_default();
            serde_json::from_str(body).unwrap_or(Value::Null)
        })
        .collect()
}

/// The start and the end of a question of the older routes, as time from
/// `NOW`.
fn window_from_now(question: &Value) -> (i64, i64) {
    let at = |name: &str| question[name].as_str().unwrap().parse::<i64>().unwrap() - NOW;
    (at("start"), at("end"))
}

/// The root span of a run of `experiment` on `target` that ended a minute
/// after `NOW` plus `after_ns`.
fn run(experiment: &str, target: &str, after_ns: i64) -> SpanRow {
    SpanRow {
        ts_ns: NOW + after_ns,
        trace_id: format!("trace-{experiment}"),
        span_id: format!("span-{experiment}"),
        span_name: "resilience.experiment".into(),
        service_name: "tumult".into(),
        duration_ns: MINUTE_NS,
        experiment_id: Some(experiment.into()),
        experiment_name: Some("Stop the cache".into()),
        outcome_status: Some("completed".into()),
        target_system: Some(target.into()),
        target_environment: Some("staging".into()),
        ..SpanRow::default()
    }
}

/// An open alert of `SigNoz` on shop, since `NOW` less an hour.
fn open_alert() -> Reply {
    let alert = json!({
        "labels": {"alertname": "Shop is slow", "severity": "critical", "service.name": "shop",
            "ruleId": "01a2bb00", "ruleSource": "http://localhost:8080/alerts/overview"},
        "annotations": {"summary": "p99 over 1 s"},
        "startsAt": "2026-12-28T05:30:00.389435143Z",
        "endsAt": "2026-12-28T06:34:00.389435143Z",
        "fingerprint": "20a6f812049aa3ef",
        "generatorURL": "http://localhost:8080/alerts/overview?ruleId=01a2bb00",
        "receivers": ["default-receiver"],
        "status": {"state": "active", "silencedBy": [], "inhibitedBy": []},
    });
    Reply::json(
        200,
        &json!({"status": "success", "data": [alert]}).to_string(),
    )
}

/// The series of shop for the two hours before `NOW`.
fn two_hours() -> Reply {
    let first = 1_798_430_400_000_i64;
    let values: Vec<Value> = (0..24)
        .map(|n| json!({"timestamp": first + n * 300_000, "value": 2.0}))
        .collect();
    let series = json!({"labels": [{"key": {"name": "service.name"}, "value": "shop"}],
        "values": values});
    let body = json!({"status": "success", "data": {"type": "time_series", "data": {
        "results": [{"queryName": "A", "aggregations": [{"index": 0, "series": [series]}]}]}}});
    Reply::json(200, &body.to_string())
}

const TABLES: [&str; 4] = [
    "outside_services",
    "outside_calls",
    "outside_series_hourly",
    "alert_events",
];

/// A stand-in with something in every feed.
fn busy_signoz() -> StandIn {
    let server = StandIn::signoz(KEY);
    server.teach("GET", ALERTS, [open_alert()]);
    server.teach("POST", SERIES, [two_hours()]);
    server
}

#[tokio::test]
async fn each_feed_of_the_file_reaches_the_lake_with_its_source_and_environment() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, EVERYTHING);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);

    lab.turn(0).await;

    let services = lab.rows("outside_services");
    let names: Vec<&str> = services
        .iter()
        .map(|row| row["service"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["mail", "shop"]);
    assert_eq!(services[1]["source"], "lab");
    assert_eq!(services[1]["environment"], "staging");
    assert_eq!(services[1]["calls_per_s"], 1.5);
    assert_eq!(services[1]["error_share"], 0.25);
    assert_eq!(services[1]["last_seen_ns"], NOW);
    let calls = lab.rows("outside_calls");
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["server"], "postgresql");
    let hours = lab.rows("outside_series_hourly");
    assert_eq!(hours.len(), 4, "two series of two hours: {hours:?}");
    let alerts = lab.reader().alerts(&AlertFilter::default(), 9).unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].source, AlertSource::Signoz);
    assert_eq!(alerts[0].service.as_deref(), Some("shop"));
    assert_eq!(alerts[0].name, "Shop is slow");
    assert_eq!(alerts[0].connector.as_deref(), Some("lab"));
    for (feed, facts) in [("services", 2), ("calls", 2), ("alerts", 1), ("metrics", 4)] {
        let feed = lab.feed(feed);
        assert_eq!(feed.facts, facts, "{feed:?}");
        assert_eq!(feed.last_good_ns, Some(NOW));
        assert_eq!((&feed.problem, &feed.note), (&None, &None));
    }
    assert_eq!(lab.feed("services").next_try_ns, NOW + 5 * MINUTE_NS);
}

#[tokio::test]
async fn a_feed_that_the_file_does_not_name_is_not_asked_for() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, r#"read = ["calls", "calls"]"#);

    lab.turn(0).await;

    assert_eq!(server.requests().len(), 1);
    assert_eq!(asked(&server, CALLS).len(), 1);
}

#[tokio::test]
async fn the_same_window_twice_changes_nothing() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, EVERYTHING);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(0).await;
    let once = TABLES.map(|table| lab.rows(table));
    assert!(once.iter().all(|rows| !rows.is_empty()));

    // The lake forgets how far the job was, so it asks for all again.
    let writer = Store::at(&lab.job.db_path).writer().unwrap();
    writer.execute("DELETE FROM connector_feeds", []).unwrap();
    drop(writer);
    lab.restart();
    lab.turn(0).await;

    assert_eq!(asked(&server, SERVICES).len(), 2);
    assert_eq!(TABLES.map(|table| lab.rows(table)), once);
}

#[tokio::test]
async fn a_start_after_a_stop_in_the_middle_goes_on_where_the_lake_is() {
    let server = StandIn::signoz(KEY);
    let hangs = Reply::json(200, "[]").after(Duration::from_secs(4));
    server.teach("POST", CALLS, [hangs, Reply::json(200, "[]")]);
    let mut lab = Lab::new(&server, r#"read = ["services", "calls"]"#);

    // The daemon stops while the second question is under way.
    let stopped = tokio::time::timeout(Duration::from_secs(2), lab.turn(0)).await;
    assert!(stopped.is_err());
    assert_eq!(lab.feed("services").read_to_ns, Some(NOW));
    assert_eq!(lab.rows("connector_feeds").len(), 1);

    lab.restart();
    lab.turn(MINUTE_NS).await;

    assert_eq!(asked(&server, SERVICES).len(), 1, "it was not due again");
    assert_eq!(asked(&server, CALLS).len(), 2);
    assert_eq!(lab.feed("calls").read_to_ns, Some(NOW + MINUTE_NS));
}

#[tokio::test]
async fn a_window_starts_a_minute_before_the_end_of_the_last_one_and_is_a_day_at_most() {
    let server = StandIn::signoz(KEY);
    let mut lab = Lab::new(&server, r#"read = ["services"]"#);

    lab.turn(0).await;
    lab.turn(4 * MINUTE_NS).await;
    lab.turn(5 * MINUTE_NS).await;
    lab.restart();
    let away = 5 * MINUTE_NS + 3 * DAY_NS;
    lab.turn(away).await;

    let windows: Vec<_> = asked(&server, SERVICES)
        .iter()
        .map(window_from_now)
        .collect();
    assert_eq!(
        windows,
        [
            (-DAY_NS, 0),
            (-MINUTE_NS, 5 * MINUTE_NS),
            (away - DAY_NS, away),
        ]
    );
}

#[tokio::test]
async fn a_tool_that_is_away_for_a_day_costs_few_questions_and_loses_no_fact() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, r#"read = ["services", "alerts"]"#);
    lab.turn(0).await;
    let before = (lab.rows("outside_services"), lab.rows("alert_events"));
    let gone = Reply::json(503, "{}");
    server.teach("POST", SERVICES, [gone.clone()]);
    server.teach("GET", ALERTS, [gone]);

    // A look every minute of the day.
    for minute in 5..24 * 60 {
        lab.turn(minute * MINUTE_NS).await;
    }

    let after = (lab.rows("outside_services"), lab.rows("alert_events"));
    assert_eq!(after, before);
    let tries = asked(&server, SERVICES).len() - 1;
    assert!((90..=100).contains(&tries), "{tries} tries");
    let feed = lab.feed("services");
    assert_eq!(feed.last_good_ns, Some(NOW));
    assert_eq!(feed.read_to_ns, Some(NOW));
    assert!(feed.failures > 90);

    // It is back: one question for the whole day, and the alert is over.
    let good = r#"{"status":"success","data":[{"serviceName":"shop","callRate":3}]}"#;
    server.teach("POST", SERVICES, [Reply::json(200, good)]);
    let none = r#"{"status":"success","data":[]}"#;
    server.teach("GET", ALERTS, [Reply::json(200, none)]);
    let back = DAY_NS + HOUR_NS;
    lab.turn(back).await;

    let last = asked(&server, SERVICES).pop().unwrap();
    assert_eq!(window_from_now(&last), (back - DAY_NS, back));
    let feed = lab.feed("services");
    assert_eq!((feed.failures, feed.problem), (0, None));
    let services = lab.rows("outside_services");
    assert_eq!(services[1]["last_seen_ns"], NOW + back);
    assert_eq!(services[1]["first_seen_ns"], NOW);
    let alert = &lab.rows("alert_events")[0];
    assert_eq!(alert["resolved_at_ns"], NOW + back);
}

#[tokio::test]
async fn each_bad_answer_keeps_the_facts_and_says_in_plain_words_what_to_do() {
    let page = Reply::text(200, "<html>").with_header("content-type", "text/html");
    let too_large = format!("\"{}\"", "x".repeat(8 * 1024 * 1024));
    for (reply, words) in [
        (Reply::json(400, "{}"), "did not take the request"),
        (Reply::json(401, "{}"), "does not take the key"),
        (Reply::json(403, "{}"), "has no right to this"),
        (Reply::json(404, "{}"), "has no such page"),
        (Reply::json(429, "{}"), "too many requests"),
        (Reply::json(500, "{}"), "failed on the request"),
        (Reply::json(503, "{}"), "can not answer now"),
        (Reply::json(302, "{}"), "to another address"),
        (page, "with a web page"),
        (Reply::json(200, "{\"status\":"), "can not be read as JSON"),
        (Reply::json(200, "{\"status\":\"error\"}"), "another form"),
        (Reply::json(200, "[]").claiming_length(50), "ended before"),
        (Reply::json(200, &too_large), "larger than"),
        (
            Reply::json(200, "[]").after(Duration::from_secs(8)),
            "within 5 s",
        ),
    ] {
        let server = StandIn::signoz(KEY);
        let mut lab = Lab::new(&server, r#"read = ["services"]"#);
        lab.turn(0).await;
        let before = lab.rows("outside_services");
        server.teach("POST", SERVICES, [reply]);

        lab.turn(5 * MINUTE_NS).await;

        let feed = lab.feed("services");
        let problem = feed.problem.unwrap();
        assert!(problem.contains(words), "{words}: {problem}");
        assert!(!problem.contains(KEY), "{problem}");
        assert_eq!((feed.failures, feed.last_good_ns), (1, Some(NOW)));
        assert_eq!(lab.rows("outside_services"), before, "{words}");
    }
}

#[tokio::test]
async fn the_pause_after_a_failure_doubles_to_a_quarter_of_an_hour_or_what_the_tool_asks() {
    let server = StandIn::signoz(KEY);
    server.teach("POST", SERVICES, [Reply::json(500, "{}")]);
    let mut lab = Lab::new(&server, "read = [\"services\"]\nevery_minutes = 4");
    let mut at = 0;
    let mut pauses = Vec::new();
    for _ in 0..4 {
        lab.turn(at).await;
        let next = lab.feed("services").next_try_ns - NOW;
        pauses.push((next - at) / MINUTE_NS);
        at = next;
    }
    assert_eq!(pauses, [4, 8, 15, 15]);

    let busy = Reply::json(429, "{}").with_header("retry-after", "2400");
    server.teach("POST", SERVICES, [busy]);
    lab.turn(at).await;
    let next = lab.feed("services").next_try_ns - NOW;
    assert_eq!((next - at) / MINUTE_NS, 40);
}

#[tokio::test]
async fn a_key_that_is_not_there_yet_is_looked_for_as_often_as_a_read_and_no_restart_is_needed() {
    let server = StandIn::signoz(KEY);
    let mut lab = Lab::new(&server, "read = [\"services\"]\nevery_minutes = 1");
    let key = lab.dir.path().join("key");
    std::fs::remove_file(&key).unwrap();
    for minute in 0..5 {
        lab.turn(minute * MINUTE_NS).await;
        let feed = lab.feed("services");
        assert_eq!(feed.failures, minute + 1);
        assert!(feed.problem.unwrap().contains("key file"));
    }
    assert!(
        server.requests().is_empty(),
        "nothing goes out without a key"
    );

    private(&key, KEY);
    lab.turn(5 * MINUTE_NS).await;

    assert_eq!(lab.feed("services").problem, None);
    assert_eq!(lab.rows("outside_services").len(), 2);
}

#[tokio::test]
async fn a_feed_that_fails_does_not_stop_the_others() {
    let server = busy_signoz();
    server.teach("POST", SERVICES, [Reply::json(403, "{}")]);
    let mut lab = Lab::new(&server, EVERYTHING);

    lab.turn(0).await;

    assert!(lab.feed("services").problem.is_some());
    for feed in ["calls", "alerts", "metrics"] {
        assert_eq!(lab.feed(feed).problem, None, "{feed}");
    }
    assert_eq!(lab.rows("outside_calls").len(), 2);
}

#[tokio::test]
async fn what_tumult_sent_itself_is_no_service_of_the_team() {
    let server = StandIn::signoz(KEY);
    let services = json!({"status": "success", "data": [
        {"serviceName": "tumult"}, {"serviceName": "tumultd"}, {"serviceName": "tumult-mcp"},
        {"serviceName": "shop"}]});
    let calls = json!([{"parent": "tumult", "child": "shop"}, {"parent": "shop", "child": "db"},
        {"parent": "shop", "child": "tumultd"}]);
    server.teach("POST", SERVICES, [Reply::json(200, &services.to_string())]);
    server.teach("POST", CALLS, [Reply::json(200, &calls.to_string())]);
    let mut lab = Lab::new(&server, r#"read = ["services", "calls"]"#);

    lab.turn(0).await;

    let services = lab.rows("outside_services");
    assert_eq!(services.len(), 1);
    assert_eq!(services[0]["service"], "shop");
    let calls = lab.rows("outside_calls");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["server"], "db");
}

#[tokio::test]
async fn series_are_read_once_an_hour_and_only_of_services_that_tumult_knows() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, r#"read = ["metrics"]"#);

    lab.turn(0).await;
    assert!(server.requests().is_empty());
    let note = lab.feed("metrics").note.unwrap();
    assert!(note.contains("knows no service"), "{note}");
    // NOW is 06:30: the hour from 06:00 is read five minutes after 07:00.
    assert_eq!(lab.feed("metrics").next_try_ns, NOW + 35 * MINUTE_NS);

    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(34 * MINUTE_NS).await;
    assert!(server.requests().is_empty());
    lab.turn(35 * MINUTE_NS).await;

    let questions = asked(&server, SERIES);
    assert_eq!(questions.len(), 2, "one for each series");
    let query = &questions[0]["compositeQuery"]["queries"][0]["spec"];
    assert_eq!(query["filter"]["expression"], "service.name IN ('shop')");
    let time = |name: &str| questions[0][name].as_i64().unwrap() - NOW / 1_000_000;
    let minutes = |ms: i64| ms / 60_000;
    assert_eq!((minutes(time("start")), minutes(time("end"))), (-30, 30));
    assert_eq!(lab.feed("metrics").note, None);
}

#[tokio::test]
async fn a_finished_run_goes_back_once_also_after_a_restart() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"\n\
         kronika_url = \"http://localhost:14318\"",
        collector.url("")
    );
    let mut lab = Lab::new(&server, &more);
    let production = SpanRow {
        target_environment: Some("production".into()),
        ..run("elsewhere", "shop", -HOUR_NS)
    };
    let old = run("last-week", "shop", -7 * DAY_NS);
    lab.insert(&[run("first", "shop", -HOUR_NS), production, old]);
    let sent = || -> Vec<String> {
        let of = |body: &Value| {
            let span = &body["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
            let id = &span["attributes"][0]["value"]["stringValue"];
            id.as_str().unwrap().to_owned()
        };
        asked(&collector, TRACES).iter().map(of).collect()
    };

    lab.turn(0).await;
    lab.turn(MINUTE_NS).await;
    lab.restart();
    lab.turn(2 * MINUTE_NS).await;
    assert_eq!(sent(), ["first"]);
    let feed = lab.feed(RUNS);
    assert_eq!((feed.facts, feed.problem), (1, None));

    // The tool is away: the run waits, and goes out when it is back.
    lab.insert(&[run("second", "shop", MINUTE_NS)]);
    let gone = Reply::json(503, "{}");
    collector.teach("POST", TRACES, [gone, Reply::json(200, "{}")]);
    lab.turn(3 * MINUTE_NS).await;
    let problem = lab.feed(RUNS).problem.unwrap();
    assert!(problem.contains("can not answer now"), "{problem}");
    lab.restart();
    lab.turn(4 * MINUTE_NS).await;
    lab.turn(20 * MINUTE_NS).await;

    assert_eq!(sent(), ["first", "second", "second"]);
    assert_eq!(lab.feed(RUNS).problem, None);
    assert_eq!(lab.rows("connector_runs").len(), 2);
    // A run that reached the lake late is sent too.
    lab.insert(&[run("late", "shop", -HOUR_NS)]);
    lab.turn(21 * MINUTE_NS).await;
    assert_eq!(sent().last().unwrap(), "late");
}

#[tokio::test]
async fn a_run_that_the_tool_refuses_holds_no_other_run_back_and_is_dropped_after_a_week() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"",
        collector.url("")
    );
    let refused = r#"{"partialSuccess":{"rejectedSpans":"1"}}"#;
    for no in [Reply::json(200, refused), Reply::json(400, "{}")] {
        let mut lab = Lab::new(&server, &more);
        let before = asked(&collector, TRACES).len();
        let sent = || asked(&collector, TRACES).len() - before;
        lab.insert(&[
            run("refused", "shop", -2 * HOUR_NS),
            run("good", "shop", -HOUR_NS),
        ]);
        let good = Reply::json(200, "{}");
        collector.teach("POST", TRACES, [no.clone(), good, no]);

        lab.turn(0).await;

        assert_eq!(sent(), 2);
        let noted = lab.rows("connector_runs");
        assert_eq!(noted.len(), 1);
        assert_eq!(noted[0]["run_id"], "good");
        let feed = lab.feed(RUNS);
        assert_eq!((feed.facts, feed.failures), (1, 1));
        assert!(feed.problem.is_some());

        // It is tried again for a week, and then no more.
        lab.turn(7 * DAY_NS - 3 * HOUR_NS).await;
        assert_eq!(sent(), 3);
        lab.turn(7 * DAY_NS).await;
        lab.turn(7 * DAY_NS + HOUR_NS).await;
        assert_eq!(sent(), 4);
        assert_eq!(lab.feed(RUNS).problem, None);
    }
}

#[tokio::test]
async fn many_runs_go_back_a_few_at_a_turn_and_all_of_them() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"",
        collector.url("")
    );
    let mut lab = Lab::new(&server, &more);
    let runs: Vec<SpanRow> = (0..45)
        .map(|n| run(&format!("run-{n:02}"), "shop", -HOUR_NS + n * SECOND_NS))
        .collect();
    lab.insert(&runs);

    let mut after_each = Vec::new();
    for _ in 0..3 {
        lab.turn(0).await;
        after_each.push(asked(&collector, TRACES).len());
    }

    assert_eq!(after_each, [20, 40, 45]);
}

#[tokio::test]
async fn without_write_back_no_run_leaves() {
    let server = StandIn::signoz(KEY);
    let mut lab = Lab::new(&server, r#"read = ["alerts"]"#);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);

    lab.turn(0).await;

    assert_eq!(server.requests().len(), 1);
    assert_eq!(lab.rows("connector_feeds").len(), 1);
}

/// `count` services in the form of `SigNoz`.
fn services(count: usize) -> Reply {
    let all: Vec<Value> = (0..count)
        .map(|n| {
            json!({"serviceName": format!("service-{n:05}"), "p99": 134_904_709.2,
                "avgDuration": 38_743_255.1, "numCalls": 487, "callRate": 0.1 + n as f64,
                "numErrors": 3, "errorRate": 0.6, "num4XX": 0, "fourXXRate": 0,
                "dataWarning": {"topLevelOps": ["overflow_operation", "GET /orders"]}})
        })
        .collect();
    Reply::json(200, &json!({"status": "success", "data": all}).to_string())
}

#[tokio::test]
async fn five_thousand_services_fit_and_of_more_the_busiest_are_kept_with_a_note() {
    let server = StandIn::signoz(KEY);
    server.teach("POST", SERVICES, [services(5_000), services(5_002)]);
    let mut lab = Lab::new(&server, r#"read = ["services"]"#);

    let started = Instant::now();
    lab.turn(0).await;
    println!("5000 services: {:?}", started.elapsed());
    assert_eq!(lab.rows("outside_services").len(), 5_000);
    assert_eq!(lab.feed("services").note, None);

    lab.turn(5 * MINUTE_NS).await;

    let kept = lab.rows("outside_services");
    assert_eq!(kept.len(), 5_000);
    let has = |name: &str| kept.iter().any(|row| row["service"] == name);
    assert!(has("service-05001") && !has("service-00001"));
    let note = lab.feed("services").note.unwrap();
    assert!(note.contains("The 5000 busiest are kept, and 2 are left out"));
}

#[tokio::test]
async fn an_alert_that_can_not_be_read_or_is_of_another_environment_is_left_out_with_a_note() {
    let server = StandIn::signoz(KEY);
    let alert = |fingerprint: &str, environment: &str, start: &str| {
        json!({"fingerprint": fingerprint, "startsAt": start,
            "labels": {"alertname": "Slow", "environment": environment}})
    };
    let start = "2026-12-28T05:30:00Z";
    let all = json!([
        alert("a", "staging", start),
        alert("b", "production", start),
        alert("c", "staging", "soon")
    ]);
    let body = json!({"status": "success", "data": all});
    server.teach("GET", ALERTS, [Reply::json(200, &body.to_string())]);
    let mut lab = Lab::new(&server, r#"read = ["alerts"]"#);

    lab.turn(0).await;

    let kept = lab.rows("alert_events");
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["fingerprint"], "a");
    let note = lab.feed("alerts").note.unwrap();
    assert!(note.starts_with("2 open alerts are left out"), "{note}");
}

#[tokio::test]
async fn an_old_alert_ends_when_a_tool_that_lists_every_open_one_no_longer_has_it() {
    let start = "2026-11-01T05:30:00Z";
    let alert = json!([{"fingerprint": "a", "startsAt": start, "labels": {"alertname": "Slow"}}]);
    let signoz = |alerts: &Value| json!({"status": "success", "data": alerts}).to_string();
    let grafana = "/api/alertmanager/grafana/api/v2/alerts";
    let tools = [
        (
            "signoz",
            StandIn::signoz(KEY),
            ALERTS,
            signoz(&alert),
            signoz(&json!([])),
        ),
        (
            "grafana",
            StandIn::grafana(KEY),
            grafana,
            alert.to_string(),
            "[]".into(),
        ),
    ];
    for (kind, server, path, open, none) in tools {
        let replies = [open, none].map(|body| Reply::json(200, &body));
        server.teach("GET", path, replies);
        let mut lab = Lab::of(|dir| connector_of(kind, dir, &server, r#"read = ["alerts"]"#));

        lab.turn(0).await;
        assert!(lab.rows("alert_events")[0]["resolved_at_ns"].is_null());
        lab.turn(5 * MINUTE_NS).await;

        let ended = &lab.rows("alert_events")[0]["resolved_at_ns"];
        assert_eq!(*ended, NOW + 5 * MINUTE_NS, "{kind}");
    }
}

#[tokio::test]
async fn a_list_of_too_many_alerts_ends_none() {
    let server = StandIn::signoz(KEY);
    let mut lab = Lab::new(&server, r#"read = ["alerts"]"#);
    server.teach("GET", ALERTS, [open_alert()]);
    lab.turn(0).await;
    let many: Vec<Value> = (0..=MAX_ALERTS)
        .map(|n| json!({"fingerprint": format!("f{n}"), "startsAt": "2026-12-28T05:30:00Z"}))
        .collect();
    let body = json!({"status": "success", "data": many}).to_string();
    server.teach("GET", ALERTS, [Reply::json(200, &body)]);

    lab.turn(5 * MINUTE_NS).await;

    let alerts = lab.rows("alert_events");
    assert_eq!(alerts.len(), MAX_ALERTS + 1);
    assert!(alerts.iter().all(|row| row["resolved_at_ns"].is_null()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_job_stops_at_once_also_with_a_question_under_way() {
    let server = StandIn::signoz(KEY);
    let slow = Reply::json(200, "[]").after(Duration::from_secs(20));
    server.teach("POST", SERVICES, [slow]);
    let Lab {
        dir, job, ingest, ..
    } = Lab::new(&server, r#"read = ["services"]"#);
    let shutdown = CancellationToken::new();
    let task = spawn_connector_job(
        ConnectorJob { now: || NOW, ..job },
        ingest,
        shutdown.clone(),
    );
    assert!(until(|| !server.requests().is_empty()), "it asks at once");

    shutdown.cancel();

    let ended = tokio::time::timeout(Duration::from_secs(4), task).await;
    assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    drop(dir);
}

#[tokio::test]
async fn an_environment_that_changed_in_the_file_starts_new() {
    let server = StandIn::signoz(KEY);
    let mut lab = Lab::new(&server, r#"read = ["services"]"#);
    lab.turn(0).await;
    lab.job.tools[0].connector.environment = "test".into();
    lab.restart();

    lab.turn(MINUTE_NS).await;

    assert_eq!(asked(&server, SERVICES).len(), 2);
    assert_eq!(lab.rows("connector_feeds").len(), 2);
    assert_eq!(lab.rows("outside_services").len(), 4);
}

#[test]
fn the_api_lists_each_feed_once_and_the_runs_only_when_they_go_back() {
    let server = StandIn::signoz(KEY);
    let dir = tempfile::tempdir().unwrap();
    let reads = r#"read = ["alerts", "services", "alerts"]"#;
    let quiet = connector_for(dir.path(), &server, reads);
    let back = format!("{reads}\nwrite_back = true\notlp_url = \"http://collector:4318\"");
    let tells = connector_for(dir.path(), &server, &back);

    let ConnectorsFile::Taken(known) = as_the_api_shows(&[quiet, tells]) else {
        panic!("a file that was taken");
    };

    assert_eq!(known[0].feeds, ["alerts", "services"]);
    assert_eq!(known[1].feeds, ["alerts", "services", RUNS]);
    assert_eq!((known[0].name.as_str(), known[0].kind), ("lab", "SigNoz"));
}

#[tokio::test]
async fn what_the_lake_does_not_take_is_asked_for_again_a_minute_later() {
    let server = StandIn::signoz(KEY);
    let mut lab = Lab::new(&server, r#"read = ["services"]"#);
    let change = |lab: &Lab, sql: &str| {
        let writer = Store::at(&lab.job.db_path).writer().unwrap();
        writer.execute(sql, []).unwrap();
    };
    change(&lab, "ALTER TABLE outside_services RENAME TO away");

    lab.turn(0).await;
    lab.turn(MINUTE_NS - 1).await;
    assert_eq!(asked(&server, SERVICES).len(), 1);
    assert!(lab.rows("connector_feeds").is_empty(), "nothing is kept");

    change(&lab, "ALTER TABLE away RENAME TO outside_services");
    lab.turn(MINUTE_NS).await;
    assert_eq!(asked(&server, SERVICES).len(), 2);
    assert_eq!(lab.rows("outside_services").len(), 2);
}

#[tokio::test]
async fn an_hour_that_is_not_over_yet_is_not_asked_for() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, r#"read = ["metrics"]"#);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(0).await;
    let before = lab.feed("metrics");
    let questions = server.requests().len();
    let key = ("lab".to_owned(), "metrics");
    let held = lab.progress.as_mut().unwrap().get_mut(&key).unwrap();
    held.next_try_ns = NOW;

    lab.turn(MINUTE_NS).await;

    assert_eq!(server.requests().len(), questions);
    let held = &lab.progress.as_ref().unwrap()[&key];
    assert_eq!(held, &before);
}

#[tokio::test]
async fn a_service_that_sent_spans_in_the_last_week_is_one_that_tumult_knows() {
    let server = busy_signoz();
    let mut lab = Lab::new(&server, r#"read = ["metrics"]"#);
    let span = |service: &str, before_ns: i64| SpanRow {
        span_name: "GET /".into(),
        service_name: service.into(),
        experiment_id: None,
        ..run(service, "", -before_ns)
    };
    lab.insert(&[
        span("this-week", 7 * DAY_NS - 1),
        span("long-ago", 7 * DAY_NS + 1),
    ]);

    lab.turn(0).await;

    let question = &asked(&server, SERIES)[0]["compositeQuery"]["queries"][0]["spec"];
    let filter = &question["filter"]["expression"];
    assert_eq!(filter, "service.name IN ('this-week')");
}

#[tokio::test]
async fn finished_runs_are_looked_for_every_half_minute_and_a_late_one_for_a_week() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"",
        collector.url("")
    );
    let mut lab = Lab::new(&server, &more);
    let sent = || asked(&collector, TRACES).len();
    // Three weeks after the first look, which goes back a day.
    lab.turn(0).await;
    let later = 21 * DAY_NS;
    lab.turn(later).await;
    let ended = later - 7 * DAY_NS - MINUTE_NS;
    lab.insert(&[
        run("just-late", "shop", ended),
        run("too-late", "shop", ended - 1),
    ]);

    lab.turn(later + 30 * SECOND_NS - 1).await;
    assert_eq!(sent(), 0);
    lab.turn(later + 30 * SECOND_NS).await;

    assert_eq!(sent(), 1);
    assert_eq!(lab.rows("connector_runs")[0]["run_id"], "just-late");
    // The next look, after one that sent something, is half a minute later.
    lab.insert(&[run("fresh", "shop", later)]);
    lab.turn(later + 60 * SECOND_NS - 1).await;
    assert_eq!(sent(), 1);
    lab.turn(later + 60 * SECOND_NS).await;
    assert_eq!(sent(), 2);
    assert_eq!(lab.feed(RUNS).facts, 2);
}

#[tokio::test]
async fn a_job_with_nothing_to_send_writes_to_the_lake_as_often_as_it_reads() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"",
        collector.url("")
    );
    let mut lab = Lab::new(&server, &more);
    lab.turn(0).await;
    lab.turn(5 * MINUTE_NS - 1).await;
    assert_eq!(lab.feed(RUNS).last_try_ns, NOW);

    lab.turn(5 * MINUTE_NS + 30 * SECOND_NS).await;

    let feed = lab.feed(RUNS);
    assert_eq!(feed.last_try_ns, NOW + 5 * MINUTE_NS + 30 * SECOND_NS);
    assert_eq!(feed.last_good_ns, Some(feed.last_try_ns));
    assert!(collector.requests().is_empty());
}

#[test]
fn the_hours_of_metrics_are_whole_ones_and_a_day_at_most() {
    // NOW is 06:30, and an hour is read five minutes after its end.
    let six = NOW - 30 * MINUTE_NS;
    let window = |read_to, now| window_of(Feed::Metrics, read_to, now);
    assert_eq!(window(None, NOW), Some((six - DAY_NS, six)));
    assert_eq!(window(Some(six - HOUR_NS), NOW), Some((six - HOUR_NS, six)));
    let long_ago = Some(six - 3 * DAY_NS);
    assert_eq!(window(long_ago, NOW), Some((six - DAY_NS, six)));
    assert_eq!(window(Some(six), NOW), None);
    let settled = six + 5 * MINUTE_NS;
    assert_eq!(window(Some(six - HOUR_NS), settled - 1), None);
    assert!(window(Some(six - HOUR_NS), settled).is_some());

    let next = |now| next_read(Feed::Metrics, now, 1) - six;
    assert_eq!(next(settled - 1), 5 * MINUTE_NS);
    assert_eq!(next(settled), 65 * MINUTE_NS);
}

#[test]
fn a_clock_that_was_set_back_does_not_turn_a_window_around() {
    let ahead = Some(NOW + HOUR_NS);
    let window = window_of(Feed::Alerts, ahead, NOW);
    assert_eq!(window, Some((NOW - MINUTE_NS, NOW)));
}

#[tokio::test]
async fn each_try_says_when_it_was_and_the_failures_start_again_from_none() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"services\"]\nwrite_back = true\notlp_url = \"{}\"",
        collector.url("")
    );
    let mut lab = Lab::new(&server, &more);
    let both = |lab: &Lab| [lab.feed("services"), lab.feed(RUNS)];
    let gone = Reply::json(503, "{}");
    server.teach("POST", SERVICES, [gone.clone()]);
    collector.teach("POST", TRACES, [gone]);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(0).await;
    assert_eq!(
        both(&lab).map(|f| (f.last_try_ns, f.failures)),
        [(NOW, 1); 2]
    );

    let good = StandIn::signoz(KEY);
    let connector = connector_for(lab.dir.path(), &good, &more);
    collector.teach("POST", TRACES, [Reply::json(200, "{}")]);
    lab.job.tools[0].source = open_with(&connector, Limits::default(), SystemResolver);
    lab.turn(5 * MINUTE_NS).await;

    let at = NOW + 5 * MINUTE_NS;
    assert_eq!(
        both(&lab).map(|f| (f.last_try_ns, f.failures)),
        [(at, 0); 2]
    );
    // With nothing to send, the next look is half a minute after this one.
    let quiet = 5 * MINUTE_NS + 30 * SECOND_NS;
    lab.turn(quiet).await;
    let held = &lab.progress.as_ref().unwrap()[&("lab".to_owned(), RUNS)];
    assert_eq!(held.next_try_ns, NOW + quiet + 30 * SECOND_NS);
}

#[tokio::test]
async fn a_run_waits_as_long_as_the_tool_is_away_from_the_first_try_on() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let more = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"",
        collector.url("")
    );
    let mut lab = Lab::new(&server, &more);
    lab.insert(&[run("first", "shop", -DAY_NS)]);
    let gone = Reply::json(503, "{}");
    collector.teach("POST", TRACES, [gone, Reply::json(200, "{}")]);
    lab.turn(0).await;

    lab.turn(3 * DAY_NS).await;

    assert_eq!(asked(&collector, TRACES).len(), 2);
    assert_eq!(lab.rows("connector_runs").len(), 1);
}

#[tokio::test]
async fn the_log_says_once_that_a_feed_fails_and_once_that_it_works_again() {
    let server = StandIn::signoz(KEY);
    let gone = Reply::json(503, "{}");
    let good = Reply::json(200, r#"{"status":"success","data":[]}"#);
    server.teach("POST", SERVICES, [gone.clone(), gone, good.clone(), good]);
    let mut lab = Lab::new(&server, r#"read = ["services"]"#);
    let log = LogCapture::start(tracing::Level::INFO);

    for minute in [0, 5, 20, 30] {
        lab.turn(minute * MINUTE_NS).await;
    }
    let writer = Store::at(&lab.job.db_path).writer().unwrap();
    writer.execute("DROP TABLE outside_services", []).unwrap();
    drop(writer);
    lab.turn(HOUR_NS).await;

    assert_eq!(asked(&server, SERVICES).len(), 5);
    let told = log.snapshot();
    let count = |name: &str| told.named(name).len();
    assert_eq!(count("connectors.feed.failed"), 1);
    assert_eq!(count("connectors.feed.works_again"), 1);
    assert_eq!(count("connectors.lake_failed"), 1);
    let text = log.sink().text();
    assert!(text.contains("can not answer now"), "{text}");
    assert!(!text.contains(KEY), "{text}");
}
