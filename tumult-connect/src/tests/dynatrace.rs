//! Dynatrace: how Tumult asks it, what an answer becomes, and what goes back.
//! The stand-in gives answers that we wrote from public pages. Nothing here
//! was seen from a real Dynatrace.

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tumult_test_utils::{Reply, StandIn};

use super::{asked, quick, write_private, Names, Operator};
use crate::{
    open_with, Access, Answer, Connectors, Facts, Feed, HourOfSeries, Numbers, Problem, RunMark,
    Source, Window,
};

const KEY: &str = "dt0s16.OURTEST.read-key-that-nobody-may-see";
const EVENTS_KEY: &str = "dt0c01.OURTEST.events-key-that-nobody-may-see";

const SERVICES: &str = r#"smartscapeNodes "SERVICE""#;
const NODES: &str = r#"smartscapeNodes "*""#;
const CALLS: &str = r#"smartscapeEdges "calls""#;
const PROBLEMS: &str = "fetch dt.davis.problems";
const SERIES: &str = "timeseries";

const EXECUTE: &str = "/platform/storage/query/v1/query:execute";
const POLL: &str = "/platform/storage/query/v1/query:poll";
const CANCEL: &str = "/platform/storage/query/v1/query:cancel";
const EVENTS: &str = "/api/v2/events/ingest";

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text).unwrap().to_utc()
}

/// Two hours.
fn window() -> Window {
    Window {
        from: at("2026-12-28T04:00:00Z"),
        to: at("2026-12-28T06:00:00Z"),
    }
}

fn stand_in() -> StandIn {
    StandIn::dynatrace(KEY, EVENTS_KEY)
}

/// The source of `server`, with the lines `more` in its entry.
fn source_with(operator: &Operator, server: &StandIn, more: &str) -> Box<dyn Source> {
    write_private(&operator.key_file(), KEY);
    let path = operator.0.path().join("connectors.toml");
    let text = format!(
        "[[connector]]\nname = \"lab\"\nkind = \"dynatrace\"\nurl = \"{}\"\n\
         private_address = true\nenvironment = \"test\"\nkey_file = \"{}\"\n{more}\n",
        server.url(""),
        operator.key_file().display()
    );
    write_private(&path, &text);
    let connectors = Connectors::read(&path).unwrap();
    open_with(&connectors.all()[0], quick(), Names::default())
}

const EVERY_FEED: &str = r#"read = ["alerts", "services", "calls", "metrics"]"#;

async fn read(server: &StandIn, feed: Feed, services: &[&str]) -> Result<Answer, Problem> {
    let operator = Operator::new();
    let source = source_with(&operator, server, EVERY_FEED);
    let services: Vec<String> = services.iter().map(|name| (*name).into()).collect();
    source.read(feed, window(), &services).await
}

/// The JSON bodies of the requests that `server` got on `path`.
fn bodies(server: &StandIn, path: &str) -> Vec<Value> {
    let requests = server.requests();
    let on_path = requests
        .iter()
        .filter(|request| request.split_whitespace().nth(1) == Some(path));
    on_path
        .map(|request| serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap())
        .collect()
}

/// The questions that `server` got, in order.
fn questions(server: &StandIn) -> Vec<String> {
    let text = |body: Value| body["query"].as_str().unwrap().to_string();
    bodies(server, EXECUTE).into_iter().map(text).collect()
}

/// The name, the id and the numbers of each service.
fn services_of(answer: Answer) -> Vec<(String, Option<String>, Numbers)> {
    let Facts::Services(services) = answer.facts else {
        panic!("{answer:?}");
    };
    let row = |s: crate::SeenService| {
        let id = s.remote_id.map(|id| id.to_string());
        (s.name.to_string(), id, s.numbers)
    };
    services.into_iter().map(row).collect()
}

fn calls_of(answer: &Answer) -> Vec<(&str, &str, Option<bool>)> {
    let Facts::Calls(calls) = &answer.facts else {
        panic!("{answer:?}");
    };
    calls
        .iter()
        .map(|c| (c.client.as_str(), c.server.as_str(), c.server_is_service))
        .collect()
}

#[tokio::test]
async fn a_service_comes_with_the_stable_id_that_the_tool_has_for_it() {
    let server = stand_in();

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    assert!(!answer.partial);
    let none = Numbers::default();
    assert_eq!(
        services_of(answer),
        [
            ("mail".into(), Some("SERVICE-02".into()), none),
            ("shop".into(), Some("SERVICE-01".into()), none),
        ]
    );
    let asked = bodies(&server, EXECUTE);
    assert_eq!(
        asked,
        [json!({
            "query": "smartscapeNodes \"SERVICE\", from:\"2026-12-28T04:00:00.000Z\", \
                      to:\"2026-12-28T06:00:00.000Z\"\n| fields id, name",
            "maxResultRecords": 5_001,
            "defaultScanLimitGbytes": 1,
        })]
    );
}

#[tokio::test]
async fn two_services_with_one_name_are_one_name_with_no_id() {
    let server = stand_in();
    let twice = r#"[{"id":"SERVICE-01","name":"shop"},{"id":"SERVICE-09","name":"shop"},
        {"id":"SERVICE-02","name":"\u0000"},{"id":"SERVICE-03"},{"name":"no id"}]"#;
    server.teach("DQL", SERVICES, [StandIn::records(twice)]);

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    assert_eq!(
        services_of(answer),
        [("shop".into(), None, Numbers::default())]
    );
}

#[tokio::test]
async fn a_call_names_both_ends_and_says_whether_the_called_one_is_a_service() {
    let server = stand_in();

    let answer = read(&server, Feed::Calls, &[]).await.unwrap();

    assert_eq!(
        calls_of(&answer),
        [
            ("shop", "mail", Some(true)),
            ("shop", "orders", Some(false))
        ]
    );
    let asked = questions(&server);
    assert_eq!(asked.len(), 2);
    assert!(asked[0].starts_with(NODES));
    assert!(asked[0]
        .contains("| filter type == \"SERVICE\" or startsWith(type, \"DB_\")\n| fields id, name"));
    assert!(asked[1].starts_with(CALLS));
    assert!(asked[1].contains("| filter source_type == \"SERVICE\""));
}

#[tokio::test]
async fn a_call_to_something_with_no_name_is_left_out_and_a_doubtful_end_is_said_to_be_so() {
    let server = stand_in();
    let nodes = r#"[{"id":"SERVICE-01","name":"shop"},{"id":"SERVICE-02","name":"orders"},
        {"id":"DB_DATABASE_POSTGRESQL-03","name":"orders"}]"#;
    server.teach("DQL", NODES, [StandIn::records(nodes)]);
    let edges = r#"[{"source_id":"SERVICE-01","target_id":"SERVICE-02","target_type":"SERVICE"},
        {"source_id":"SERVICE-01","target_id":"DB_DATABASE_POSTGRESQL-03","target_type":"DB_DATABASE_POSTGRESQL"},
        {"source_id":"SERVICE-01","target_id":"SERVICE-02","target_type":"SERVICE"},
        {"source_id":"SERVICE-01","target_id":"SERVICE-88","target_type":"SERVICE"},
        {"source_id":"SERVICE-77","target_id":"SERVICE-01","target_type":"SERVICE"}]"#;
    server.teach("DQL", CALLS, [StandIn::records(edges)]);

    let answer = read(&server, Feed::Calls, &[]).await.unwrap();

    assert_eq!(calls_of(&answer), [("shop", "orders", None)]);
}

/// The alerts of `records`.
async fn alerts_of(records: &str) -> Vec<crate::OpenAlert> {
    let server = stand_in();
    server.teach("DQL", PROBLEMS, [StandIn::records(records)]);
    let answer = read(&server, Feed::Alerts, &[]).await.unwrap();
    let Facts::Alerts(alerts) = answer.facts else {
        panic!("{answer:?}");
    };
    alerts
}

#[tokio::test]
async fn an_open_problem_is_an_alert_on_the_service_that_the_tool_names() {
    let server = stand_in();

    let answer = read(&server, Feed::Alerts, &[]).await.unwrap();

    let Facts::Alerts(alerts) = answer.facts else {
        panic!("{answer:?}");
    };
    let [alert] = &alerts[..] else {
        panic!("{alerts:?}");
    };
    let labels = alert.labels.as_ref().unwrap();
    let labels: Vec<_> = labels.iter().map(|(k, v)| (&k[..], &v[..])).collect();
    assert_eq!(
        labels,
        [
            ("alertname", "Shop is slow"),
            ("category", "SLOWDOWN"),
            ("problem", "P-1"),
            ("service.name", "shop"),
        ]
    );
    assert_eq!(
        alert.annotations.as_ref().unwrap()["summary"],
        "Problem P-1, category SLOWDOWN. Its source names shop as the root cause"
    );
    assert_eq!(alert.starts_at, "2026-12-28T05:30:00.000000000Z");
    // Letters and digits only, as the lake asks for.
    assert_eq!(alert.fingerprint.len(), 32);
    assert!(alert.fingerprint.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(alert.link, None);
    let asked = questions(&server);
    assert_eq!(asked.len(), 2);
    // Problems are looked for over a week, whatever the window. An open one
    // that began before it could be missing, so its end is asked for too.
    assert!(asked[1].starts_with(
        "fetch dt.davis.problems, from:\"2026-12-21T06:00:00.000Z\", \
         to:\"2026-12-28T06:00:00.000Z\"\n\
         | filter not(dt.davis.is_duplicate) and (event.status == \"ACTIVE\" \
         or event.start < toTimestamp(\"2026-12-21T06:00:00.000Z\"))\n"
    ));
    assert!(!asked[1].contains("mute"), "it can hold a person");
}

#[tokio::test]
async fn a_problem_has_ended_only_when_the_tool_says_that_it_is_closed() {
    let alerts = alerts_of(
        r#"[{"event.id":"a","event.status":"CLOSED","event.end":"2026-12-28T05:45:00Z"},
            {"event.id":"b","event.status":"CLOSED"},
            {"event.id":"c","event.status":"ACTIVE","event.end":"2026-12-28T05:45:00Z"},
            {"event.id":"d"}]"#,
    )
    .await;

    let ends: Vec<_> = alerts.iter().map(|a| a.ended_at.as_deref()).collect();
    assert_eq!(ends, [Some("2026-12-28T05:45:00Z"), Some(""), None, None]);
}

#[tokio::test]
async fn an_alert_names_a_service_only_when_the_tool_leaves_no_doubt() {
    let with = |more: &str| {
        format!(
            r#"[{{"event.id":"a","event.name":"x","event.start":"2026-12-28T05:30:00Z"{more}}}]"#
        )
    };
    for (more, service) in [
        (
            r#","root_cause.smartscape_entity":"SERVICE-02""#,
            Some("mail"),
        ),
        (
            r#","root_cause.smartscape_entity":{"id":"SERVICE-02","type":"SERVICE"}"#,
            Some("mail"),
        ),
        // The cause is no service, and one service is affected.
        (
            r#","root_cause.smartscape_entity":"HOST-5","smartscape.affected_entities":["HOST-5","SERVICE-01"]"#,
            Some("shop"),
        ),
        (
            r#","smartscape.affected_entities":"SERVICE-01""#,
            Some("shop"),
        ),
        (
            r#","smartscape.affected_entities":["SERVICE-01","SERVICE-02"]"#,
            None,
        ),
        (r#","smartscape.affected_entities":7"#, None),
        ("", None),
    ] {
        let alerts = alerts_of(&with(more)).await;

        let labels = alerts[0].labels.as_ref().unwrap();
        let named = labels.get("service.name").map(String::as_str);
        assert_eq!(named, service, "{more}");
    }
}

#[tokio::test]
async fn a_problem_in_a_maintenance_window_says_so_and_one_with_nothing_is_kept_apart() {
    let alerts = alerts_of(
        r#"[{"event.id":"a","event.name":"x","maintenance.is_under_maintenance":true},
            {"event.id":"b"},{}]"#,
    )
    .await;

    assert_eq!(
        alerts[0].labels.as_ref().unwrap()["under_maintenance"],
        "true"
    );
    assert!(!alerts[1].labels.as_ref().unwrap().contains_key("alertname"));
    assert_ne!(alerts[0].fingerprint, alerts[1].fingerprint);
    // Who keeps alerts leaves out one with no fingerprint, and says so.
    assert_eq!(alerts[2].fingerprint, "");
}

#[tokio::test]
async fn the_series_of_known_services_become_the_low_the_mean_and_the_high_of_each_hour() {
    let server = stand_in();
    let mut requests = vec![json!(null); 30];
    (requests[0], requests[1], requests[11]) = (json!(1.0), json!(4.0), json!(1.0));
    // The second hour, and one after the window.
    (requests[12], requests[24]) = (json!(7.5), json!(99.0));
    let record = json!([
        {"dt.smartscape.service": "SERVICE-01", "interval": "300000000000",
         "timeframe": {"start": "2026-12-28T04:00:00.000000000Z",
                       "end": "2026-12-28T06:30:00.000000000Z"},
         "requests": requests, "p99": [237.5]},
        {"dt.smartscape.service": "SERVICE-77", "interval": "300000000000",
         "timeframe": {"start": "2026-12-28T04:00:00Z"}, "requests": [1.0], "p99": null},
    ]);
    let reply = StandIn::records(&record.to_string());
    server.teach("DQL", SERIES, [reply]);

    let answer = read(&server, Feed::Metrics, &["shop", "not there"]).await;

    let hour = |series, hour, [low, mean, high]: [f64; 3], points| HourOfSeries {
        service: "shop".into(),
        series,
        hour: at(hour),
        low,
        mean,
        high,
        points,
    };
    assert_eq!(
        answer.unwrap().facts,
        Facts::Metrics(vec![
            hour("requests_per_s", "2026-12-28T04:00:00Z", [1.0, 2.0, 4.0], 3),
            hour("requests_per_s", "2026-12-28T05:00:00Z", [7.5; 3], 1),
            hour("p99_ns", "2026-12-28T04:00:00Z", [237_500.0; 3], 1),
        ])
    );
    let asked = questions(&server);
    assert!(asked[1].contains("sum(dt.service.request.count, rate:1s)"));
    assert!(asked[1].contains("percentile(dt.service.request.response_time, 99)"));
    assert!(asked[1].contains("interval:5m"));
    assert!(asked[1].ends_with("| filter toString(dt.smartscape.service) == \"SERVICE-01\""));
}

#[tokio::test]
async fn no_series_is_asked_for_when_no_service_has_one_id_that_can_go_into_the_question() {
    let server = stand_in();
    let nodes = r#"[{"id":"SERVICE-01","name":"twice"},{"id":"SERVICE-02","name":"twice"},
        {"id":"S\" or true or \"","name":"hostile"}]"#;
    server.teach("DQL", SERVICES, [StandIn::records(nodes)]);

    let answer = read(&server, Feed::Metrics, &["twice", "hostile", "gone"]).await;

    assert_eq!(answer.unwrap().facts, Facts::Metrics(Vec::new()));
    assert_eq!(questions(&server).len(), 1);
}

#[tokio::test]
async fn an_answer_is_a_part_when_it_warns_or_does_not_say_that_it_is_whole() {
    let one = r#"[{"id":"SERVICE-01","name":"shop"}]"#;
    let info = r#"[{"severity":"INFO","message":"x"}]"#;
    let warning = r#"[{"severity":"INFO"},{"severity":"WARNING","message":"scan limit"}]"#;
    let silent = r#"{"state":"SUCCEEDED","result":{"records":[],"metadata":{}}}"#;
    for (reply, partial) in [
        (StandIn::records(one), false),
        (StandIn::records_with(one, info), false),
        (StandIn::records_with(one, warning), true),
        (StandIn::records_with(one, r#"[{"message":"x"}]"#), true),
        (Reply::json(200, silent), true),
    ] {
        let server = stand_in();
        let said = String::from_utf8(reply.body.clone()).unwrap();
        server.teach("DQL", SERVICES, [reply]);

        let answer = read(&server, Feed::Services, &[]).await.unwrap();

        assert_eq!(answer.partial, partial, "{said}");
    }
}

#[tokio::test]
async fn an_answer_that_is_as_long_as_it_may_be_is_a_part() {
    let server = stand_in();
    let problems: Vec<Value> = (0..1_001)
        .map(|n| json!({"event.id": n.to_string()}))
        .collect();
    let full = StandIn::records(&json!(problems).to_string());
    let less = StandIn::records(&json!(problems[1..]).to_string());
    server.teach("DQL", PROBLEMS, [full, less]);

    assert!(read(&server, Feed::Alerts, &[]).await.unwrap().partial);
    assert!(!read(&server, Feed::Alerts, &[]).await.unwrap().partial);
}

#[tokio::test]
async fn a_warning_on_one_of_two_questions_makes_the_whole_a_part() {
    let part = || StandIn::records_with("[]", r#"[{"severity":"WARNING"}]"#);
    let shop = r#"[{"id":"SERVICE-01","name":"shop"}]"#;
    let cut = StandIn::records_with(shop, r#"[{"severity":"WARNING"}]"#);
    for (feed, question, reply) in [
        (Feed::Calls, NODES, part()),
        (Feed::Calls, CALLS, part()),
        (Feed::Metrics, SERVICES, cut),
        (Feed::Metrics, SERIES, part()),
    ] {
        let server = stand_in();
        server.teach("DQL", question, [reply]);

        let answer = read(&server, feed, &["shop"]).await.unwrap();

        assert!(answer.partial, "{feed:?} {question}");
        assert_eq!(questions(&server).len(), 2);
    }
}

#[tokio::test]
async fn a_call_that_is_twice_in_an_answer_is_one_call() {
    let server = stand_in();
    let edge = r#"{"source_id":"SERVICE-01","target_id":"SERVICE-02","target_type":"SERVICE"}"#;
    let twice = StandIn::records(&format!("[{edge},{edge}]"));
    server.teach("DQL", CALLS, [twice]);

    let answer = read(&server, Feed::Calls, &[]).await.unwrap();

    assert_eq!(calls_of(&answer), [("shop", "mail", Some(true))]);
}

fn running(token: &str) -> Reply {
    let body = json!({"state": "RUNNING", "requestToken": token, "progress": 5});
    Reply::json(202, &body.to_string())
}

#[tokio::test]
async fn a_question_that_takes_longer_is_asked_after_with_its_token() {
    let server = stand_in();
    server.teach("DQL", SERVICES, [running("a+b/c")]);
    let done = StandIn::records(r#"[{"id":"SERVICE-01","name":"shop"}]"#);
    // The token is said once only.
    let waits = Reply::json(200, r#"{"state":"NOT_STARTED"}"#);
    server.teach("GET", POLL, [waits, done]);

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    assert_eq!(services_of(answer).len(), 1);
    assert_eq!(asked(&server, EXECUTE), 1);
    assert_eq!(asked(&server, POLL), 2);
    assert!(server.requests()[1].starts_with(&format!("GET {POLL}?request-token=a%2Bb%2Fc ")));
    assert_eq!(asked(&server, CANCEL), 0);
}

#[tokio::test]
async fn a_question_that_does_not_end_is_stopped_so_that_it_costs_no_more() {
    for (polled, words) in [
        (running("t"), "did not give its whole answer within"),
        (Reply::json(500, "{}"), "the server failed on the request"),
    ] {
        let server = stand_in();
        server.teach("DQL", SERVICES, [running("t")]);
        server.teach("GET", POLL, [polled]);

        let problem = read(&server, Feed::Services, &[]).await.unwrap_err();

        assert!(problem.to_string().contains(words), "{problem}");
        if let Problem::TooSlow(waited) = problem {
            // 30 times the pause of 1 ms.
            assert_eq!(waited, Duration::from_millis(30));
            assert_eq!(asked(&server, POLL), 30);
        }
        assert_eq!(asked(&server, CANCEL), 1);
        let last = server.requests().pop().unwrap();
        assert!(last.starts_with(&format!("POST {CANCEL}?request-token=t ")));
    }
}

#[tokio::test]
async fn a_question_is_sent_once_as_each_one_can_cost_money() {
    for reply in [
        Reply::json(503, "{}"),
        Reply::json(429, "{}").with_header("retry-after", "1"),
        Reply::json(200, "{}").claiming_length(9),
    ] {
        let server = stand_in();
        server.teach("DQL", SERVICES, [reply]);

        assert!(read(&server, Feed::Services, &[]).await.is_err());

        assert_eq!(server.requests().len(), 1);
    }
}

#[tokio::test]
async fn an_answer_with_no_result_says_what_to_do() {
    for (body, words) in [
        (
            r#"{"state":"FAILED"}"#,
            "took the question and gave no result",
        ),
        (r#"{"state":"RUNNING"}"#, "another form than Tumult knows"),
        (r#"{"state":"SUCCEEDED"}"#, "another form than Tumult knows"),
        ("[]", "another form than Tumult knows"),
    ] {
        let server = stand_in();
        server.teach("DQL", SERVICES, [Reply::json(200, body)]);

        let problem = read(&server, Feed::Services, &[]).await.unwrap_err();

        assert!(problem.to_string().contains(words), "{body}: {problem}");
    }
}

#[tokio::test]
async fn a_check_says_of_each_feed_whether_the_token_may_read_it() {
    let server = stand_in();
    server.teach("DQL", PROBLEMS, [Reply::json(403, "{}")]);
    server.teach("DQL", CALLS, [StandIn::records_with("[]", "[{}]")]);

    let operator = Operator::new();
    let source = source_with(&operator, &server, EVERY_FEED);
    let checked = source.check().await.unwrap();

    assert_eq!(checked.signed_in_as.as_str(), "the user of the token");
    assert!(checked.roles.is_empty());
    assert_eq!(
        checked.feeds,
        [
            (Feed::Alerts, Access::No(Problem::NotAllowed)),
            (Feed::Services, Access::Yes),
            (Feed::Calls, Access::Partial),
            (Feed::Metrics, Access::Yes),
        ]
    );
    assert_eq!(checked.write_back, None);
    assert_eq!(asked(&server, EVENTS), 0);
}

#[tokio::test]
async fn a_check_asks_for_the_series_of_no_service_and_for_one_minute() {
    let server = stand_in();
    server.teach("DQL", SERIES, [Reply::json(403, "{}")]);
    let operator = Operator::new();

    let source = source_with(&operator, &server, r#"read = ["metrics"]"#);
    let checked = source.check().await.unwrap();

    let refused = Access::No(Problem::NotAllowed);
    assert_eq!(checked.feeds, [(Feed::Metrics, refused)]);
    let asked = questions(&server);
    assert!(asked[2].contains("\"SERVICE-0\""));
    let time = |nth: usize| at(asked[0].split('"').nth(nth).unwrap());
    // The start and the end are the second and the third text in quotes.
    assert_eq!((time(5) - time(3)).num_seconds(), 60);
}

#[tokio::test]
async fn a_token_that_may_not_read_the_topology_is_still_a_good_token() {
    let server = stand_in();
    server.teach("DQL", SERVICES, [Reply::json(403, "{}")]);
    let operator = Operator::new();

    let source = source_with(&operator, &server, r#"read = ["services"]"#);
    let checked = source.check().await.unwrap();

    assert_eq!(
        checked.feeds,
        [(Feed::Services, Access::No(Problem::NotAllowed))]
    );
}

#[tokio::test]
async fn a_token_that_the_tool_does_not_take_fails_the_check_and_is_in_no_message() {
    let server = StandIn::dynatrace("dt0s16.OTHER.token", EVENTS_KEY);
    let operator = Operator::new();

    let problem = source_with(&operator, &server, EVERY_FEED)
        .check()
        .await
        .unwrap_err();

    assert_eq!(problem, Problem::SignInRefused);
    assert!(!format!("{problem} {problem:?}").contains("dt0"));
    assert_eq!(server.requests().len(), 1);
}

/// The value of the header `authorization` of `request`.
fn signed(request: &str) -> &str {
    let mut lines = request.lines();
    lines
        .find_map(|line| line.strip_prefix("authorization: "))
        .unwrap()
}

/// The lines that turn write back on, with the key `key` for events.
fn sends(operator: &Operator, key: &str) -> String {
    let file = operator.0.path().join("events-key");
    write_private(&file, key);
    format!(
        "read = [\"services\"]\nwrite_back = true\nwrite_key_file = \"{}\"\n\
         kronika_url = \"https://tumult.example.com\"",
        file.display()
    )
}

#[tokio::test]
async fn a_platform_token_and_a_classic_one_each_go_out_in_their_own_way() {
    for (events_key, header) in [
        (EVENTS_KEY, format!("Api-Token {EVENTS_KEY}")),
        ("dt0s16.EVENTS.key", "Bearer dt0s16.EVENTS.key".to_string()),
    ] {
        let server = StandIn::dynatrace(KEY, events_key);
        let operator = Operator::new();
        let source = source_with(&operator, &server, &sends(&operator, events_key));

        source.read(Feed::Services, window(), &[]).await.unwrap();
        source.write_back(&run()).await.unwrap();

        let requests = server.requests();
        assert_eq!(signed(&requests[0]), format!("Bearer {KEY}"));
        assert_eq!(signed(&requests[1]), header);
    }
}

fn run() -> RunMark {
    RunMark {
        run_id: "run-1".into(),
        title: "Stop the cache".into(),
        target: Some("shop".into()),
        environment: "test".into(),
        fault: Some("process-kill".into()),
        started_at: at("2026-12-28T05:00:00Z"),
        ended_at: at("2026-12-28T05:01:30.250Z"),
        outcome: "completed".into(),
    }
}

/// What `run` becomes in a stand-in that answers `replies`.
async fn sent(run: &RunMark, replies: Vec<Reply>) -> (Result<(), Problem>, Vec<Value>) {
    let server = stand_in();
    if !replies.is_empty() {
        server.teach("POST", EVENTS, replies);
    }
    let operator = Operator::new();
    let source = source_with(&operator, &server, &sends(&operator, EVENTS_KEY));
    let done = source.write_back(run).await;
    (done, bodies(&server, EVENTS))
}

#[tokio::test]
async fn a_run_goes_back_as_one_event_that_opens_no_problem() {
    let (done, events) = sent(&run(), Vec::new()).await;

    assert_eq!(done, Ok(()));
    assert_eq!(
        events,
        [json!({
            "eventType": "CUSTOM_INFO",
            "title": "Tumult: Stop the cache, completed",
            "startTime": 1_798_434_000_000_i64,
            "endTime": 1_798_434_090_250_i64,
            "entitySelector": "type(SERVICE),entityName.equals(\"shop\")",
            "properties": {
                "tumult.run.id": "run-1",
                "tumult.experiment": "Stop the cache",
                "tumult.environment": "test",
                "tumult.target": "shop",
                "tumult.fault": "process-kill",
                "tumult.outcome": "completed",
                "tumult.run.url": "https://tumult.example.com/experiments/run-1",
            },
        })]
    );
}

#[tokio::test]
async fn a_run_on_nothing_that_a_selector_can_name_goes_to_the_whole_environment() {
    let hostile = "a\"),type(HOST";
    for target in [None, Some(hostile), Some("tilde~name"), Some("")] {
        let run = RunMark {
            target: target.map(Into::into),
            fault: None,
            title: "x".repeat(300),
            ..run()
        };

        let (done, events) = sent(&run, Vec::new()).await;

        assert_eq!(done, Ok(()));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].get("entitySelector"), None, "{target:?}");
        assert_eq!(events[0]["properties"].get("tumult.fault"), None);
        let title = events[0]["title"].as_str().unwrap();
        assert!(title.ends_with("x, completed"), "{title}");
        assert!(title.len() < 230);
    }
}

fn refused(status: &str) -> Reply {
    let body = json!({"reportCount": 1, "eventIngestResults": [{"status": status}]});
    Reply::json(201, &body.to_string())
}

#[tokio::test]
async fn a_run_on_a_service_that_the_tool_does_not_know_is_an_event_on_the_environment() {
    let nobody = Reply::json(201, r#"{"reportCount":0,"eventIngestResults":[]}"#);
    let kept = refused("OK");
    for first in [
        nobody,
        refused("INVALID_ENTITY_TYPE"),
        Reply::json(400, "{}"),
    ] {
        let (done, events) = sent(&run(), vec![first, kept.clone()]).await;

        assert_eq!(done, Ok(()));
        assert_eq!(events.len(), 2);
        assert!(events[0].get("entitySelector").is_some());
        assert!(events[1].get("entitySelector").is_none());
    }
}

#[tokio::test]
async fn a_run_that_one_of_two_services_took_is_not_sent_again() {
    let mixed = r#"{"reportCount":2,"eventIngestResults":[{"status":"INVALID_METADATA"},
        {"status":"OK"}]}"#;

    let (done, events) = sent(&run(), vec![Reply::json(201, mixed)]).await;

    assert_eq!(done, Ok(()));
    assert_eq!(events.len(), 1);
}

#[tokio::test]
async fn a_run_that_the_tool_did_not_keep_is_told() {
    let (done, events) = sent(&run(), vec![refused("INVALID_TIMESTAMPS")]).await;
    assert_eq!(done, Err(Problem::NotKept));
    assert_eq!(events.len(), 2);

    // The answer is lost: nobody knows whether the event is there.
    for lost in [
        Reply::json(201, "{}").claiming_length(9),
        Reply::json(503, "{}"),
    ] {
        let (done, events) = sent(&run(), vec![lost]).await;
        assert!(done.is_err());
        assert_eq!(events.len(), 1);
    }
}

#[tokio::test]
async fn a_check_of_the_way_back_sends_an_event_with_nothing_in_it() {
    for (reply, access) in [
        (Reply::json(400, "{}"), Access::Yes),
        (Reply::json(403, "{}"), Access::No(Problem::NotAllowed)),
        (Reply::json(404, "{}"), Access::No(Problem::NotThere)),
    ] {
        let server = stand_in();
        server.teach("POST", EVENTS, [reply]);
        let operator = Operator::new();
        let source = source_with(&operator, &server, &sends(&operator, EVENTS_KEY));

        let checked = source.check().await.unwrap();

        assert_eq!(checked.write_back, Some(access));
        assert_eq!(bodies(&server, EVENTS), [json!({})]);
    }
}

#[tokio::test]
async fn a_source_that_may_not_write_sends_nothing() {
    let server = stand_in();
    let operator = Operator::new();
    let source = source_with(&operator, &server, EVERY_FEED);

    assert_eq!(source.write_back(&run()).await, Ok(()));

    assert!(server.requests().is_empty());
}

const ENTRY: &str = r#"[[connector]]
name = "dynatrace"
kind = "dynatrace"
url = "https://abc12345.apps.dynatrace.com"
environment = "production"
key_file = "/etc/tumult/keys/dynatrace"
read = ["alerts"]
"#;

fn file(text: &str) -> Result<Connectors, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connectors.toml");
    write_private(&path, text);
    Connectors::read(&path).map_err(|error| error.to_string())
}

#[test]
fn an_entry_reads_each_quarter_of_an_hour_and_sends_events_to_the_same_environment() {
    let back = "write_back = true\nwrite_key_file = \"/etc/tumult/keys/events\"\n";
    let connectors = file(&format!("{ENTRY}{back}")).unwrap();

    let connector = &connectors.all()[0];
    assert_eq!(connector.title(), "Dynatrace");
    assert_eq!(connector.every, Duration::from_secs(15 * 60));
    let back = connector.write_back.as_ref().unwrap();
    assert_eq!(back.url.as_str(), "https://abc12345.live.dynatrace.com/");
    assert_eq!(
        back.key_file.as_deref(),
        Some(Path::new("/etc/tumult/keys/events"))
    );
    assert_eq!(file(ENTRY).unwrap().all()[0].write_back, None);
    let often = file(&format!("{ENTRY}every_minutes = 5\n")).unwrap();
    assert_eq!(often.all()[0].every, Duration::from_secs(300));
}

#[test]
fn a_token_goes_only_to_an_environment_of_dynatrace_or_into_your_own_network() {
    for url in [
        "https://dynatrace.example.com",
        "https://abc12345.live.dynatrace.com",
        "https://abc12345.apps.dynatrace.com.example.com",
        "https://abc12345.apps.dynatrace.com:8443",
        "https://abc12345.apps.dynatrace.com/ui/",
        "https://a.b.apps.dynatrace.com",
        "https://.apps.dynatrace.com",
        "https://apps.dynatrace.com",
    ] {
        let told = file(&ENTRY.replace("https://abc12345.apps.dynatrace.com", url)).unwrap_err();
        assert!(told.contains("url is not"), "{url}: {told}");
    }
    let http = ENTRY.replace("https://", "http://");
    assert!(file(&http).unwrap_err().contains("Use https"));
    let own = ENTRY.replace("abc12345.apps.dynatrace.com", "stand-in:8443");
    let own = file(&format!(
        "{own}private_address = true\nwrite_back = true\nwrite_key_file = \"/k\"\n"
    ))
    .unwrap();
    let back = own.all()[0].write_back.as_ref().unwrap();
    assert_eq!(back.url.as_str(), "https://stand-in:8443/");
    // Only Dynatrace is called so.
    assert_eq!(own.all()[0].title(), "Dynatrace stand-in");
}

#[test]
fn a_field_of_another_tool_is_refused_with_the_one_to_write() {
    for (line, words) in [
        ("write_back = true", "write_key_file is not there"),
        (
            "write_key_file = \"key\"",
            "write_key_file must be the full path",
        ),
        (
            "otlp_url = \"https://a.example.com\"",
            "otlp_url is not for Dynatrace",
        ),
        (
            "metrics_source = \"prom\"",
            "metrics_source is not for Dynatrace",
        ),
        (
            "browser_url = \"https://a.example.com\"",
            "browser_url is not for Dynatrace",
        ),
    ] {
        let told = file(&format!("{ENTRY}{line}\n")).unwrap_err();
        assert!(told.contains(words), "{line}: {told}");
    }
}
