//! Grafana: what the key may read, what an answer becomes, and the mark of a
//! run. The forms of the answers are those of the source and the API
//! documents of Grafana and Prometheus.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tumult_test_utils::{Reply, StandIn};

use super::{quick, Names, Operator, KEY};
use crate::{
    open_with, Access, Answer, Facts, Feed, HourOfSeries, Problem, RunMark, SeenCall, Source,
    Window,
};

const EVERY_FEED: &str = r#"read = ["alerts", "services", "calls", "metrics"]"#;
const WRITES: &str = "read = [\"alerts\"]\nwrite_back = true\n\
                      kronika_url = \"https://kronika.example/base\"";
const SOURCES: &str = "/api/datasources";
const ALERTS: &str = "/api/alertmanager/grafana/api/v2/alerts";
const MARKS: &str = "/api/annotations";
const RIGHTS: &str = "/api/access-control/user/permissions";
const QUERY: &str = "/api/datasources/proxy/uid/prom/api/v1/query";
const RANGE: &str = "/api/datasources/proxy/uid/prom/api/v1/query_range";
const SPANS: &str = "traces_spanmetrics_calls_total";
const CALLS: &str = "traces_service_graph_request_total";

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

/// The source for `server`, with the lines `more` in its entry.
fn source_of(operator: &Operator, server: &StandIn, more: &str) -> Box<dyn Source> {
    let more = format!("private_address = true\n{more}");
    let connector = operator.connector_of("grafana", &server.url(""), &more);
    open_with(&connector, quick(), Names::default())
}

/// What a source of `server` reads of `feed`.
async fn read(server: &StandIn, feed: Feed, services: &[&str]) -> Result<Answer, Problem> {
    let operator = Operator::new();
    let services: Vec<String> = services.iter().map(|name| (*name).into()).collect();
    source_of(&operator, server, EVERY_FEED)
        .read(feed, window(), &services)
        .await
}

/// The fields of the form that `request` sent.
fn form_of(request: &str) -> Vec<(String, String)> {
    let body = request.split("\r\n\r\n").nth(1).unwrap();
    url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect()
}

/// The field `name` of each form that `server` got.
fn sent(server: &StandIn, name: &str) -> Vec<String> {
    let requests = server.requests();
    let forms = requests.iter().filter(|r| r.contains("/api/v1/query"));
    forms
        .flat_map(|request| form_of(request))
        .filter(|(field, _)| field == name)
        .map(|(_, value)| value)
        .collect()
}

/// An answer to a query with `result`, of the kind `kind`.
fn result_of(kind: &str, result: &Value) -> Reply {
    let body = json!({"status": "success", "data": {"resultType": kind, "result": result}});
    Reply::json(200, &body.to_string())
}

fn vector(result: &Value) -> Reply {
    result_of("vector", result)
}

/// The question for the p99 of `counters` by the labels `by`. A time in the
/// lowest bucket is not known, so it is no answer: a call of 5 ms read as
/// 99 ms on a real Tempo.
fn p99_question(by: &str, counters: &str) -> String {
    let buckets = format!("sum by ({by}, le) (rate({counters}))");
    format!(
        "histogram_quantile(0.99, {buckets}) and on ({by}) count by ({by}) \
         ({buckets} < on ({by}) group_left () 0.99 * max by ({by}) ({buckets}))"
    )
}

#[tokio::test]
async fn a_key_of_a_viewer_may_read_every_feed_and_a_check_writes_nothing() {
    let server = StandIn::grafana(KEY);

    let operator = Operator::new();
    let checked = source_of(&operator, &server, EVERY_FEED)
        .check()
        .await
        .unwrap();

    assert_eq!(checked.signed_in_as.as_str(), "tumult-reader");
    let all = [Feed::Alerts, Feed::Services, Feed::Calls, Feed::Metrics];
    assert_eq!(checked.feeds, all.map(|feed| (feed, Access::Yes)));
    assert_eq!(checked.write_back, None);
    // A rate needs some values, so a check asks for five minutes.
    let queries = sent(&server, "query");
    assert!(queries.iter().all(|q| q.contains("[300s]")), "{queries:?}");
    let writes = |r: &String| r.starts_with("POST") && !r.contains("/api/v1/query ");
    assert!(!server.requests().iter().any(writes));
}

#[tokio::test]
async fn a_service_has_the_numbers_of_the_requests_it_took() {
    let server = StandIn::grafana(KEY);

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    let Facts::Services(services) = answer.facts else {
        panic!("{answer:?}");
    };
    let seen: Vec<_> = services
        .iter()
        .map(|s| {
            let n = s.numbers;
            (s.name.as_str(), n.calls_per_s, n.error_share, n.p99_ns)
        })
        .collect();
    // The nine calls a second that the shop made are none that it took.
    assert_eq!(
        seen,
        [
            ("shop", Some(1.5), Some(0.25), Some(125_000_000.0)),
            ("mail", Some(0.2), Some(0.0), None),
        ]
    );
    assert!(!answer.partial);
    assert_eq!(sent(&server, "time"), ["1798437600", "1798437600"]);
    assert_eq!(
        sent(&server, "query"),
        [
            "sum by (service, span_kind, status_code) \
             (rate(traces_spanmetrics_calls_total[7200s]))",
            &p99_question(
                "service",
                "traces_spanmetrics_latency_bucket\
                 {span_kind=~\"SPAN_KIND_SERVER|SPAN_KIND_CONSUMER\"}[7200s]",
            ),
        ]
    );
}

#[tokio::test]
async fn a_service_that_only_calls_others_is_seen_and_one_that_is_still_is_not() {
    let server = StandIn::grafana(KEY);
    let row = |service: &str, kind: &str, rate: &str| {
        json!({"metric": {"service": service, "span_kind": kind,
            "status_code": "STATUS_CODE_UNSET"}, "value": [1_798_437_600.5, rate]})
    };
    let rows = json!([
        row("worker", "SPAN_KIND_CLIENT", "2"),
        row("queue", "SPAN_KIND_CONSUMER", "1"),
        row("still", "SPAN_KIND_SERVER", "0"),
        row("", "SPAN_KIND_SERVER", "1"),
        row("odd", "SPAN_KIND_SERVER", "+Inf"),
    ]);
    server.teach_for(SPANS, "POST", QUERY, [vector(&rows)]);

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    let Facts::Services(services) = answer.facts else {
        panic!("{answer:?}");
    };
    let seen: Vec<_> = services
        .iter()
        .map(|s| {
            (
                s.name.as_str(),
                s.numbers.calls_per_s,
                s.numbers.error_share,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [("queue", Some(1.0), Some(0.0)), ("worker", None, None)]
    );

    let still = json!([row("still", "SPAN_KIND_SERVER", "0")]);
    server.teach_for(SPANS, "POST", QUERY, [vector(&still)]);
    let answer = read(&server, Feed::Services, &[]).await.unwrap();
    assert_eq!(answer.facts, Facts::Services(Vec::new()));
}

/// The two ends of each call, with its numbers and whether the called end is
/// a service.
fn ends(calls: &[SeenCall]) -> Vec<(&str, &str, Option<f64>, Option<bool>)> {
    calls
        .iter()
        .map(|c| {
            let share = c.numbers.error_share;
            (
                c.client.as_str(),
                c.server.as_str(),
                share,
                c.server_is_service,
            )
        })
        .collect()
}

#[tokio::test]
async fn a_call_says_what_kind_of_end_it_has_and_nobody_is_a_service_named_user() {
    let server = StandIn::grafana(KEY);

    let answer = read(&server, Feed::Calls, &[]).await.unwrap();

    let Facts::Calls(calls) = answer.facts else {
        panic!("{answer:?}");
    };
    assert_eq!(
        ends(&calls),
        [
            ("shop", "postgresql", Some(0.0), Some(false)),
            ("shop", "mail", Some(0.5), Some(true)),
        ]
    );
    assert_eq!(calls[0].numbers.calls_per_s, Some(1.5));
    assert_eq!(calls[0].numbers.p99_ns, Some(250_000_000.0));
    assert_eq!(calls[1].numbers.p99_ns, None);
    assert_eq!(
        sent(&server, "query"),
        [
            "sum by (client, server, connection_type) \
             (rate(traces_service_graph_request_total[7200s]))",
            "sum by (client, server, connection_type) \
             (rate(traces_service_graph_request_failed_total[7200s]))",
            &p99_question(
                "client, server, connection_type",
                "traces_service_graph_request_server_seconds_bucket[7200s]",
            ),
        ]
    );
}

#[tokio::test]
async fn an_end_without_spans_is_not_said_to_be_a_service() {
    let server = StandIn::grafana(KEY);
    let row = |client: &str, server: &str, kind: &str, rate: &str| {
        json!({"metric": {"client": client, "server": server, "connection_type": kind},
            "value": [1_798_437_600, rate]})
    };
    let rows = json!([
        row("shop", "bank", "virtual_node", "4"),
        row("shop", "mail", "messaging_system", "3"),
        row("user", "admin", "", "2"),
        row("shop", "", "", "1"),
        row("", "shop", "", "1"),
        row("shop", "still", "", "0"),
    ]);
    server.teach_for(CALLS, "POST", QUERY, [vector(&rows)]);

    let answer = read(&server, Feed::Calls, &[]).await.unwrap();

    let Facts::Calls(calls) = answer.facts else {
        panic!("{answer:?}");
    };
    let kinds: Vec<_> = ends(&calls).iter().map(|c| (c.0, c.1, c.3)).collect();
    assert_eq!(
        kinds,
        [
            ("shop", "bank", None),
            ("shop", "mail", Some(true)),
            ("user", "admin", Some(true)),
        ]
    );
}

#[tokio::test]
async fn a_grafana_without_tempo_counters_is_a_note_and_no_failure() {
    let server = StandIn::grafana(KEY);
    server.teach("POST", QUERY, [vector(&json!([]))]);

    for (feed, word) in [
        (Feed::Services, "span-metrics"),
        (Feed::Calls, "service-graphs"),
        (Feed::Metrics, "span-metrics"),
    ] {
        let answer = read(&server, feed, &["shop"]).await.unwrap();
        let Facts::Nothing(of, why) = answer.facts else {
            panic!("{answer:?}");
        };
        assert_eq!(of, feed);
        assert!(why.contains(word), "{why}");
    }

    let operator = Operator::new();
    let checked = source_of(&operator, &server, EVERY_FEED).check().await;
    let feeds = checked.unwrap().feeds;
    assert_eq!(feeds[0], (Feed::Alerts, Access::Yes));
    for (feed, access) in &feeds[1..] {
        assert!(matches!(access, Access::Nothing(_)), "{feed:?}: {access:?}");
    }
}

/// A data source in the list of Grafana.
fn data_source(uid: &str, kind: &str, is_default: bool, settings: &Value) -> Value {
    json!({"id": 1, "uid": uid, "name": uid, "type": kind, "isDefault": is_default,
        "jsonData": settings})
}

#[tokio::test]
async fn the_metrics_come_from_the_named_source_or_from_the_one_that_grafana_uses() {
    let prometheus = |uid, is_default| data_source(uid, "prometheus", is_default, &json!({}));
    let tempo = |uid: &str| {
        let map = json!({"serviceMap": {"datasourceUid": uid}});
        data_source("tempo", "tempo", false, &map)
    };
    let loki = data_source("loki", "loki", true, &json!({}));
    let bare = data_source("bare", "tempo", true, &Value::Null);
    let outside = tempo("../../admin");
    let found = |uid: &str| Ok(Some(uid.to_owned()));
    for (list, named, expected) in [
        // The file wins, whatever its kind: Mimir has kinds of its own.
        (
            json!([prometheus("a", true), loki, tempo("a")]),
            "loki",
            found("loki"),
        ),
        (
            json!([prometheus("a", true), tempo("b"), prometheus("b", false)]),
            "",
            found("b"),
        ),
        (
            json!([prometheus("a", false), prometheus("b", true), bare]),
            "",
            found("b"),
        ),
        (json!([loki, prometheus("a", false)]), "", found("a")),
        // A uid that would leave its place in the path is none.
        (json!([outside, prometheus("a", false)]), "", found("a")),
        (json!([prometheus("../x", true)]), "", Ok(None)),
        (
            json!([prometheus("a", false), prometheus("b", false)]),
            "",
            Ok(None),
        ),
        (json!([loki]), "", Ok(None)),
        (json!([]), "", Ok(None)),
        (json!([loki]), "gone", Err(Problem::NoSuchSource)),
        (json!({}), "", Err(Problem::OtherForm)),
    ] {
        let server = StandIn::grafana(KEY);
        server.teach("GET", SOURCES, [Reply::json(200, &list.to_string())]);
        for uid in ["a", "b", "loki"] {
            let path = format!("/api/datasources/proxy/uid/{uid}/api/v1/query");
            let row = json!([{"metric": {"service": "shop"}, "value": [1, "1"]}]);
            server.teach("POST", &path, [vector(&row)]);
        }
        let more = if named.is_empty() {
            EVERY_FEED.to_owned()
        } else {
            format!("{EVERY_FEED}\nmetrics_source = \"{named}\"")
        };
        let operator = Operator::new();
        let source = source_of(&operator, &server, &more);

        let answer = source.read(Feed::Services, window(), &[]).await;

        let asked = server.requests().get(1).map(|request| {
            let path = request.split('/').nth(5).unwrap();
            path.to_owned()
        });
        let used = answer.map(|answer| match answer.facts {
            Facts::Nothing(Feed::Services, why) => {
                assert!(why.contains("Prometheus"), "{why}");
                None
            }
            _ => asked,
        });
        assert_eq!(used, expected, "{list}");
    }
}

#[tokio::test]
async fn an_open_alert_has_no_private_label_and_a_link_by_the_address_of_the_file() {
    let server = StandIn::grafana(KEY);
    let body = r#"[{
        "labels":{"__alert_rule_namespace_uid__":"f1","__alert_rule_uid__":"ab c",
            "alertname":"Slow","grafana_folder":"Shop","service_name":"shop","__half":"x"},
        "annotations":{"__orgId__":"1","__value_string__":"[ var='A' ]","summary":"slow"},
        "startsAt":"2026-12-28T05:00:00.389Z","endsAt":"2026-12-28T06:03:00.389Z",
        "updatedAt":"2026-12-28T05:59:00.401Z",
        "generatorURL":"http://localhost:3000/alerting/grafana/abc/view?orgId=1",
        "status":{"state":"active","silencedBy":[],"inhibitedBy":[],"mutedBy":[]},
        "receivers":[{"name":"tumult"}],"fingerprint":"57c6d9296de2ad39"},
        {"annotations":{},"labels":{},"fingerprint":"b","startsAt":"x"}]"#;
    server.teach("GET", ALERTS, [Reply::json(200, body)]);

    let answer = read(&server, Feed::Alerts, &[]).await.unwrap();

    let Facts::Alerts(alerts) = answer.facts else {
        panic!("{answer:?}");
    };
    assert!(!answer.partial);
    let first = &alerts[0];
    assert_eq!(first.fingerprint, "57c6d9296de2ad39");
    assert_eq!(first.starts_at, "2026-12-28T05:00:00.389Z");
    let names = |texts: &Option<std::collections::BTreeMap<String, String>>| -> Vec<String> {
        texts.as_ref().unwrap().keys().cloned().collect()
    };
    assert_eq!(
        names(&first.labels),
        ["__half", "alertname", "grafana_folder", "service_name"]
    );
    assert_eq!(names(&first.annotations), ["summary"]);
    let page = server.url("/alerting/grafana/ab%20c/view");
    assert_eq!(first.link.as_ref(), Some(&page));
    assert!(!format!("{alerts:?}").contains("localhost:3000"));
    assert_eq!(alerts[1].link, None);
}

#[tokio::test]
async fn a_series_becomes_whole_hours_of_the_services_that_tumult_names() {
    let server = StandIn::grafana(KEY);
    let four = 1_798_430_400_i64;
    // A value at 05:00 is the rate of the five minutes before it.
    let spans = json!([{"metric": {"service": "shop"}, "values": [
        [four + 300, "1"], [four + 600, "4"], [four + 3_600, "1"],
        [four + 3_900, "7.5"], [four + 4_200, "NaN"]]}]);
    let p99 = json!([{"metric": {"service": "shop"}, "values": [[four + 300, "0.2375"]]},
        {"metric": {}, "values": [[four + 300, "9"]]}]);
    server.teach(
        "POST",
        RANGE,
        [result_of("matrix", &spans), result_of("matrix", &p99)],
    );

    let answer = read(&server, Feed::Metrics, &["shop", "o\"dd", "mail.eu"]).await;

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
            hour("spans_per_s", "2026-12-28T04:00:00Z", [1.0, 2.0, 4.0], 3),
            hour("spans_per_s", "2026-12-28T05:00:00Z", [7.5, 7.5, 7.5], 1),
            hour("p99_ns", "2026-12-28T04:00:00Z", [237_500_000.0; 3], 1),
        ])
    );
    let first = |name: &str| sent(&server, name)[0].clone();
    assert_eq!(first("start"), (four + 300).to_string());
    assert_eq!(first("end"), (four + 7_200).to_string());
    assert_eq!(first("step"), "300");
    // A name that could end the text of the filter is not asked for, and a
    // dot is only a dot.
    let only = r#"service=~"shop|mail\\.eu""#;
    assert_eq!(
        sent(&server, "query"),
        [
            format!("sum by (service) (rate(traces_spanmetrics_calls_total{{{only}}}[5m]))"),
            p99_question(
                "service",
                &format!(
                    "traces_spanmetrics_latency_bucket\
                     {{span_kind=~\"SPAN_KIND_SERVER|SPAN_KIND_CONSUMER\",{only}}}[5m]"
                ),
            ),
        ]
    );
}

#[tokio::test]
async fn no_series_is_asked_for_when_no_name_can_be() {
    let server = StandIn::grafana(KEY);
    for services in [&[][..], &["o\"dd"][..]] {
        let answer = read(&server, Feed::Metrics, services).await.unwrap();
        assert_eq!(answer.facts, Facts::Metrics(Vec::new()));
    }
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn a_warning_of_any_query_makes_the_answer_a_part() {
    let row = json!([{"metric": {"client": "a", "server": "b", "service": "a"},
        "value": [1, "1"]}]);
    for (warnings, partial) in [
        (json!(["results may be incomplete"]), true),
        (json!([]), false),
        (Value::Null, false),
    ] {
        for (feed, last) in [
            (Feed::Services, "traces_spanmetrics_latency_bucket"),
            (
                Feed::Calls,
                "traces_service_graph_request_server_seconds_bucket",
            ),
            (Feed::Calls, "traces_service_graph_request_failed_total"),
            (Feed::Calls, CALLS),
        ] {
            let server = StandIn::grafana(KEY);
            let body = json!({"status": "success", "warnings": warnings,
                "data": {"resultType": "vector", "result": row}});
            let reply = Reply::json(200, &body.to_string());
            server.teach_for(last, "POST", QUERY, [reply]);
            let answer = read(&server, feed, &[]).await.unwrap();
            assert_eq!(answer.partial, partial, "{last} {warnings}");
            let operator = Operator::new();
            let checked = source_of(&operator, &server, EVERY_FEED).check().await;
            let feeds = checked.unwrap().feeds;
            let access = &feeds.iter().find(|(name, _)| *name == feed).unwrap().1;
            assert_eq!(*access == Access::Partial, partial, "{access:?}");
        }
        // The answer to the second question has no warning.
        let server = StandIn::grafana(KEY);
        let body = json!({"status": "success", "warnings": warnings,
            "data": {"resultType": "matrix", "result": []}});
        let first = Reply::json(200, &body.to_string());
        let series = json!([{"metric": {"service": "shop"}, "values": [[1_798_430_700, "1"]]}]);
        server.teach("POST", RANGE, [first, result_of("matrix", &series)]);
        let answer = read(&server, Feed::Metrics, &["shop"]).await.unwrap();
        assert_eq!(answer.partial, partial, "{warnings}");
    }
}

#[tokio::test]
async fn a_feed_the_key_may_not_read_does_not_hide_the_others() {
    let server = StandIn::grafana(KEY);
    server.teach("GET", ALERTS, [Reply::json(403, "{}")]);
    let error = r#"{"status":"error","errorType":"execution","error":"x"}"#;
    server.teach_for(SPANS, "POST", QUERY, [Reply::json(200, error)]);

    let operator = Operator::new();
    let checked = source_of(&operator, &server, EVERY_FEED).check().await;

    let access: Vec<Access> = checked.unwrap().feeds.into_iter().map(|f| f.1).collect();
    assert_eq!(
        access,
        [
            Access::No(Problem::NotAllowed),
            Access::No(Problem::OtherForm),
            Access::Yes,
            Access::No(Problem::OtherForm),
        ]
    );
}

fn run() -> RunMark {
    RunMark {
        run_id: "0f0e7a52-run".into(),
        title: "Stop <b>the</b> cache".into(),
        target: Some("checkout".into()),
        environment: "test".into(),
        fault: None,
        started_at: at("2026-12-28T05:00:00Z"),
        ended_at: at("2026-12-28T05:01:00Z"),
        outcome: "completed".into(),
    }
}

/// The bodies of the marks that `server` got.
fn marks(server: &StandIn) -> Vec<Value> {
    let requests = server.requests();
    let posts = requests.iter().filter(|r| r.starts_with("POST"));
    posts
        .map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap())
        .collect()
}

#[tokio::test]
async fn a_run_becomes_one_mark_with_its_times_its_tags_and_its_page() {
    let server = StandIn::grafana(KEY);
    let operator = Operator::new();

    source_of(&operator, &server, WRITES)
        .write_back(&run())
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    // It first asks whether the mark is there.
    let search = "GET /api/annotations?from=1798434000000&to=1798434060000&\
                  tags=tumult-run%3A0f0e7a52-run&limit=1 HTTP/1.1";
    assert_eq!(requests[0].lines().next(), Some(search));
    assert_eq!(
        marks(&server),
        [json!({
            "time": 1_798_434_000_000_i64,
            "timeEnd": 1_798_434_060_000_i64,
            "tags": ["tumult", "tumult-run:0f0e7a52-run", "environment:test",
                "service:checkout", "outcome:completed"],
            "text": "Tumult: Stop &lt;b&gt;the&lt;/b&gt; cache\n\
                Environment: test\nService: checkout\nOutcome: completed\n\
                <a href=\"https://kronika.example/base/experiments/0f0e7a52-run\">\
                Open the run in Krönika</a>",
        })]
    );
}

#[tokio::test]
async fn a_mark_whose_answer_was_lost_is_found_and_not_made_twice() {
    let server = StandIn::grafana(KEY);
    let kept = Reply::json(200, r#"{"message":"Annotation added","id":7}"#);
    server.teach("POST", MARKS, [kept.claiming_length(500)]);
    let there = Reply::json(200, r#"[{"id":7,"tags":["tumult"],"text":"x"}]"#);
    server.teach("GET", MARKS, [Reply::json(200, "[]"), there]);
    let operator = Operator::new();
    let source = source_of(&operator, &server, WRITES);

    assert_eq!(source.write_back(&run()).await, Err(Problem::CutOff));
    assert_eq!(source.write_back(&run()).await, Ok(()));

    assert_eq!(marks(&server).len(), 1);
}

#[tokio::test]
async fn a_text_of_others_can_not_break_a_tag_or_leave_the_text_of_a_mark() {
    let server = StandIn::grafana(KEY);
    let operator = Operator::new();
    let source = source_of(&operator, &server, WRITES);
    let odd = RunMark {
        run_id: "a:b:c".into(),
        title: "\"'&\u{202e}".into(),
        target: Some(" eu:shop\n".into()),
        fault: Some("é".repeat(300)),
        ..run()
    };
    let other = RunMark {
        run_id: "a:b:d".into(),
        target: Some("\u{0}".into()),
        ..odd.clone()
    };
    let long = RunMark {
        run_id: "r".repeat(65),
        ..run()
    };

    for run in [&odd, &other, &long] {
        source.write_back(run).await.unwrap();
    }

    let marks = marks(&server);
    let tags = |n: usize| -> Vec<&str> {
        let all = marks[n]["tags"].as_array().unwrap().iter();
        all.map(|tag| tag.as_str().unwrap()).collect()
    };
    // Grafana cuts a tag at its second colon: two runs would be one.
    let first = tags(0);
    assert_eq!(first[1].len(), "tumult-run:".len() + 32);
    assert_ne!(first[1], tags(1)[1]);
    assert_eq!(first[3], "service:eu-shop");
    assert_eq!(first[4], format!("fault:{}", "é".repeat(64)));
    assert!(!tags(1).iter().any(|tag| tag.starts_with("service")));
    assert_eq!(tags(2)[1].len(), "tumult-run:".len() + 32);
    for n in 0..3 {
        assert!(tags(n).iter().all(|tag| tag.matches(':').count() <= 1));
    }
    let text = marks[0]["text"].as_str().unwrap();
    assert!(text.starts_with("Tumult: &quot;&#39;&amp;\n"), "{text}");
}

#[tokio::test]
async fn a_mark_that_grafana_did_not_keep_is_told() {
    let operator = Operator::new();
    for (path, reply, problem) in [
        ("POST", Reply::json(200, "{}"), Problem::NotKept),
        ("POST", Reply::json(200, r#"{"id":0}"#), Problem::NotKept),
        ("POST", Reply::json(400, "{}"), Problem::NotTaken(400)),
        ("POST", Reply::json(403, "{}"), Problem::MayNotWrite),
        ("GET", Reply::json(403, "{}"), Problem::MayNotWrite),
        ("GET", Reply::json(200, "{}"), Problem::OtherForm),
    ] {
        let server = StandIn::grafana(KEY);
        server.teach(path, MARKS, [reply]);
        let source = source_of(&operator, &server, WRITES);
        assert_eq!(source.write_back(&run()).await, Err(problem));
        assert_eq!(marks(&server).len(), usize::from(path == "POST"));
    }
}

#[tokio::test]
async fn a_check_says_whether_the_key_may_make_a_mark_and_makes_none() {
    let all = "annotations:type:organization";
    for (rights, expected) in [
        (
            json!({"annotations:create": [all], "annotations:read": ["annotations:*"]}),
            Access::Yes,
        ),
        (
            json!({"annotations:create": ["*"], "annotations:read": ["annotations:type:*"]}),
            Access::Yes,
        ),
        (
            json!({"annotations:read": [all]}),
            Access::No(Problem::MayNotWrite),
        ),
        (
            json!({"annotations:create": [all]}),
            Access::No(Problem::MayNotWrite),
        ),
        (
            json!({"annotations:create": ["dashboards:*"], "annotations:read": [all]}),
            Access::No(Problem::MayNotWrite),
        ),
        (json!([]), Access::No(Problem::OtherForm)),
    ] {
        let server = StandIn::grafana(KEY);
        server.teach("GET", RIGHTS, [Reply::json(200, &rights.to_string())]);
        let operator = Operator::new();

        let checked = source_of(&operator, &server, WRITES).check().await.unwrap();

        assert_eq!(checked.write_back, Some(expected), "{rights}");
        assert!(marks(&server).is_empty());
    }
}

#[tokio::test]
async fn the_key_that_reads_makes_no_mark_when_there_is_another_one_for_that() {
    const WRITE_KEY: &str = "wr1te-only-key";
    let server = StandIn::grafana(WRITE_KEY);
    let operator = Operator::new();
    let write_key = operator.key_file().with_file_name("write-key");
    super::write_private(&write_key, WRITE_KEY);
    let more = format!("{WRITES}\nwrite_key_file = \"{}\"", write_key.display());
    let source = source_of(&operator, &server, &more);

    source.write_back(&run()).await.unwrap();

    assert_eq!(marks(&server).len(), 1);
    assert!(server.requests().iter().all(|r| !r.contains(KEY)));
    assert_eq!(source.check().await, Err(Problem::SignInRefused));
}

#[tokio::test]
async fn a_grafana_that_may_not_write_gets_no_mark() {
    let server = StandIn::grafana(KEY);
    let operator = Operator::new();

    source_of(&operator, &server, EVERY_FEED)
        .write_back(&run())
        .await
        .unwrap();

    assert!(server.requests().is_empty());
}
