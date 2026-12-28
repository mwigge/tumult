//! `SigNoz`: what the key may read, what an answer becomes, and what goes
//! back. The forms of the answers are those a running `SigNoz` v0.157.2
//! gave.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tumult_test_utils::{Reply, StandIn};

use super::{asked, quick, signs_in_with, Operator, KEY};
use crate::{Access, Facts, Feed, HourOfSeries, OutsideText, Problem, RunMark, Source, Window};

const EVERY_FEED: &str = r#"read = ["alerts", "services", "calls", "metrics"]"#;
const ALERTS: &str = "/api/v1/alerts";
const SERVICES: &str = "/api/v2/services";
const CALLS: &str = "/api/v1/dependency_graph";
const SERIES: &str = "/api/v5/query_range";
const TRACES: &str = "/v1/traces";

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

/// The JSON body of a request.
fn body_of(request: &str) -> Value {
    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

/// What a source of `server` reads of `feed`.
async fn read(server: &StandIn, feed: Feed, services: &[&str]) -> Result<crate::Answer, Problem> {
    let operator = Operator::new();
    let source = operator.source_that_reads(server, quick(), EVERY_FEED);
    let services: Vec<String> = services.iter().map(|name| (*name).into()).collect();
    source.read(feed, window(), &services).await
}

#[tokio::test]
async fn a_key_of_a_viewer_may_read_every_feed() {
    let server = StandIn::signoz(KEY);

    let checked = Operator::new()
        .source_that_reads(&server, quick(), EVERY_FEED)
        .check()
        .await
        .unwrap();

    assert_eq!(checked.signed_in_as.as_str(), "tumult-reader");
    assert_eq!(checked.roles, [OutsideText::new("signoz-viewer")]);
    let all = [Feed::Alerts, Feed::Services, Feed::Calls, Feed::Metrics];
    assert_eq!(checked.feeds, all.map(|feed| (feed, Access::Yes)));
    assert_eq!(checked.write_back, None);
}

#[tokio::test]
async fn a_check_asks_for_one_minute_and_for_no_series_of_the_team() {
    let server = StandIn::signoz(KEY);
    let read = r#"read = ["services", "metrics"]"#;

    let source = Operator::new();
    let source = source.source_that_reads(&server, quick(), read);
    source.check().await.unwrap();

    let requests = server.requests();
    let services = body_of(&requests[1]);
    let nanos = |name: &str| services[name].as_str().unwrap().parse::<i64>().unwrap();
    assert_eq!(nanos("end") - nanos("start"), 60_000_000_000);
    let series = body_of(&requests[2]);
    let query = &series["compositeQuery"]["queries"][0]["spec"];
    assert_eq!(query["filter"]["expression"], "service.name IN ('tumult')");
}

#[tokio::test]
async fn a_feed_the_key_may_not_read_does_not_hide_the_others() {
    let server = StandIn::signoz(KEY);
    server.teach("POST", SERVICES, [Reply::json(403, "{}")]);
    server.teach("POST", CALLS, [Reply::json(200, r#"{"status":"error"}"#)]);
    let page = Reply::text(200, "<!doctype html>").with_header("content-type", "text/html");
    server.teach("POST", SERIES, [page]);

    let checked = Operator::new()
        .source_that_reads(&server, quick(), EVERY_FEED)
        .check()
        .await
        .unwrap();

    let access: Vec<Access> = checked.feeds.into_iter().map(|(_, a)| a).collect();
    assert_eq!(
        access,
        [
            Access::Yes,
            Access::No(Problem::NotAllowed),
            Access::No(Problem::OtherForm),
            Access::No(Problem::NotData),
        ]
    );
}

#[tokio::test]
async fn an_answer_with_a_warning_is_a_partial_one() {
    let nothing = r#""data":{"results":[{"queryName":"A","aggregations":null}]}"#;
    for (warning, expected) in [
        (
            r#""warning":{"message":"","warnings":[{"message":"metric x has never been received"}]},"#,
            Access::Partial,
        ),
        (r#""warning":{},"#, Access::Yes),
        (r#""warning":null,"#, Access::Yes),
        ("", Access::Yes),
    ] {
        let server = StandIn::signoz(KEY);
        let body = format!(r#"{{"status":"success","data":{{{warning}{nothing}}}}}"#);
        server.teach("POST", SERIES, [Reply::json(200, &body)]);

        let checked = Operator::new()
            .source_that_reads(&server, quick(), r#"read = ["metrics"]"#)
            .check()
            .await
            .unwrap();

        assert_eq!(checked.feeds, [(Feed::Metrics, expected)], "{warning}");
    }
}

#[tokio::test]
async fn the_name_and_the_roles_of_a_user_are_short_and_show_every_character() {
    let role = r#"{"role":{"name":"r\u202e\u0000ole"}}"#;
    let roles = [role; 12].join(",");
    let name = r"a\u001b[31m\nb".to_string() + &"é".repeat(300);
    let me = format!(
        r#"{{"status":"success","data":{{"name":"{name}","serviceAccountRoles":[{roles}]}}}}"#
    );
    let server = signs_in_with([Reply::json(200, &me)]);

    let source = Operator::new();
    let checked = source.source(&server, quick()).check().await.unwrap();

    let name = checked.signed_in_as.to_string();
    assert!(name.starts_with("a [31m b\u{e9}"), "{name}");
    assert_eq!(name.chars().count(), 200);
    assert_eq!(checked.roles.len(), 10);
    assert_eq!(checked.roles[0].as_str(), "r ole");
}

#[tokio::test]
async fn the_services_of_the_window_come_busiest_first_with_errors_as_a_share() {
    let server = StandIn::signoz(KEY);

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    let asked = body_of(&server.requests()[0]);
    assert_eq!(
        asked,
        json!({"start": "1798430400000000000", "end": "1798437600000000000", "tags": []})
    );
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
    assert_eq!(
        seen,
        [
            ("shop", Some(1.5), Some(0.25), Some(134_904_709.2)),
            ("mail", Some(0.2), Some(0.0), Some(2_000_000.5)),
        ]
    );
    assert!(!answer.partial);
}

#[tokio::test]
async fn a_name_that_is_twice_in_an_answer_is_one_service_and_an_empty_one_is_none() {
    let server = StandIn::signoz(KEY);
    let body = r#"{"status":"success","data":[
        {"serviceName":"b","callRate":1},{"serviceName":"a\u0000","callRate":1},
        {"serviceName":"a","callRate":9},{"serviceName":"\u0000"},
        {"serviceName":"quiet","errorRate":250}]}"#;
    server.teach("POST", SERVICES, [Reply::json(200, body)]);

    let answer = read(&server, Feed::Services, &[]).await.unwrap();

    let Facts::Services(services) = answer.facts else {
        panic!("{answer:?}");
    };
    let names: Vec<&str> = services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "quiet"]);
    assert_eq!(services[0].numbers.calls_per_s, Some(9.0));
    assert_eq!(services[2].numbers.calls_per_s, None);
    assert_eq!(services[2].numbers.error_share, Some(1.0));
}

#[tokio::test]
async fn the_calls_of_the_window_name_both_ends() {
    let server = StandIn::signoz(KEY);

    let answer = read(&server, Feed::Calls, &[]).await.unwrap();

    let Facts::Calls(calls) = answer.facts else {
        panic!("{answer:?}");
    };
    let seen: Vec<_> = calls
        .iter()
        .map(|c| {
            let ends = (c.client.as_str(), c.server.as_str());
            (ends, c.numbers.error_share, c.server_is_service)
        })
        .collect();
    assert_eq!(
        seen,
        [
            (("shop", "postgresql"), Some(0.0), None),
            (("shop", "mail"), Some(0.5), None),
        ]
    );

    let half = r#"[{"parent":"shop","child":""},{"parent":"","child":"db"}]"#;
    server.teach("POST", CALLS, [Reply::json(200, half)]);
    let answer = read(&server, Feed::Calls, &[]).await.unwrap();
    assert_eq!(answer.facts, Facts::Calls(Vec::new()));
}

#[tokio::test]
async fn an_open_alert_comes_with_its_labels_its_start_and_its_fingerprint() {
    let server = StandIn::signoz(KEY);
    let body = r#"{"status":"success","data":[{
        "labels":{"alertname":"Slow","ruleId":"01 a","service.name":"shop","severity":"warning",
            "ruleSource":"http://localhost:8080/alerts/overview?ruleId=01"},
        "annotations":{"description":"value 521","summary":"slow"},
        "startsAt":"2026-12-28T05:00:00.389435143Z","endsAt":"2026-12-28T05:06:00.389435143Z",
        "generatorURL":"http://localhost:8080/alerts/overview?ruleId=01",
        "status":{"state":"active","silencedBy":[],"inhibitedBy":[]},
        "receivers":["default-receiver"],"fingerprint":"20a6f812049aa3ef"},
        {"annotations":null,"labels":null,"fingerprint":"b","startsAt":"x"}]}"#;
    server.teach("GET", ALERTS, [Reply::json(200, body)]);

    let answer = read(&server, Feed::Alerts, &[]).await.unwrap();

    let Facts::Alerts(alerts) = answer.facts else {
        panic!("{answer:?}");
    };
    assert_eq!(alerts.len(), 2);
    let first = &alerts[0];
    assert_eq!(first.fingerprint, "20a6f812049aa3ef");
    assert_eq!(first.starts_at, "2026-12-28T05:00:00.389435143Z");
    assert_eq!(first.labels.as_ref().unwrap()["service.name"], "shop");
    assert_eq!(first.annotations.as_ref().unwrap()["summary"], "slow");
    // The address that SigNoz has for itself is in no link and no label.
    let page = format!("{}/alerts/overview?ruleId=01+a", server.url(""));
    assert_eq!(first.link.as_ref(), Some(&page));
    assert!(!format!("{alerts:?}").contains("localhost:8080"));
    assert_eq!(alerts[1].link, None);
}

/// The answer of a series for `services`, each with its points.
fn series(services: &[(&str, Value)]) -> Reply {
    let series: Vec<Value> = services
        .iter()
        .map(|(name, values)| {
            json!({
                "labels": [{"key": {"name": "service.name", "signal": "", "fieldContext": "",
                    "fieldDataType": ""}, "value": name}],
                "values": values,
            })
        })
        .collect();
    let body = json!({"status": "success", "data": {"type": "time_series", "data": {"results": [
        {"queryName": "A", "aggregations": [
            {"index": 0, "alias": "__result_0", "meta": {}, "series": series}
        ]}
    ]}}});
    Reply::json(200, &body.to_string())
}

#[tokio::test]
async fn a_series_becomes_the_low_the_mean_and_the_high_of_each_hour() {
    let server = StandIn::signoz(KEY);
    let four = 1_798_430_400_000_i64;
    let step = 300_000;
    let calls = json!([
        {"timestamp": four, "value": 1.0},
        {"timestamp": four + step, "value": 4.0},
        {"timestamp": four + 11 * step, "value": 1.0},
        {"timestamp": four + 12 * step, "value": 7.5},
        {"timestamp": four + 13 * step, "partial": true, "value": 99.0},
        {"timestamp": four + 14 * step, "value": "NaN"},
    ]);
    let p99 = json!([{"timestamp": four, "value": 237.5}]);
    server.teach(
        "POST",
        SERIES,
        [series(&[("shop", calls)]), series(&[("shop", p99)])],
    );

    let answer = read(&server, Feed::Metrics, &["shop", "o'dd", "mail"]).await;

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
    let asked: Vec<Value> = server.requests().iter().map(|r| body_of(r)).collect();
    assert_eq!(asked[0]["start"], four);
    assert_eq!(asked[0]["end"], four + 24 * step);
    let query = |n: usize| &asked[n]["compositeQuery"]["queries"][0]["spec"];
    assert_eq!(query(0)["stepInterval"], 300);
    // A name that could end the text of the filter is not asked for.
    let only = "service.name IN ('shop', 'mail')";
    assert_eq!(query(0)["filter"]["expression"], only);
    let metric = |n: usize| {
        let one = &query(n)["aggregations"][0];
        let part = |name: &str| one[name].as_str().unwrap().to_owned();
        (part("metricName"), part("spaceAggregation"))
    };
    assert_eq!(metric(0), ("signoz_calls_total".into(), "sum".into()));
    assert_eq!(metric(1), ("signoz_latency.bucket".into(), "p99".into()));
}

#[tokio::test]
async fn no_series_is_asked_for_when_no_name_can_be() {
    let server = StandIn::signoz(KEY);
    for services in [&[][..], &["o'dd"][..]] {
        let answer = read(&server, Feed::Metrics, services).await.unwrap();
        assert_eq!(answer.facts, Facts::Metrics(Vec::new()));
        assert!(!answer.partial);
    }
    assert!(server.requests().is_empty());
}

fn run() -> RunMark {
    RunMark {
        run_id: "run-1".into(),
        title: "Stop the cache".into(),
        target: Some("checkout".into()),
        environment: "test".into(),
        fault: None,
        started_at: at("2026-12-28T05:00:00Z"),
        ended_at: at("2026-12-28T05:01:00Z"),
        outcome: "completed".into(),
    }
}

/// The source of `signoz` that sends its runs to `collector`.
fn that_sends(operator: &Operator, signoz: &StandIn, collector: &StandIn) -> Box<dyn Source> {
    let read = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"\n\
         kronika_url = \"https://kronika.example/base\"",
        collector.url("")
    );
    operator.source_that_reads(signoz, quick(), &read)
}

#[tokio::test]
async fn a_run_goes_back_as_one_span_with_its_name_service_times_and_page() {
    let (signoz, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let operator = Operator::new();
    let source = that_sends(&operator, &signoz, &collector);

    source.write_back(&run()).await.unwrap();
    source.write_back(&run()).await.unwrap();

    assert!(signoz.requests().is_empty());
    let requests = collector.requests();
    assert_eq!(asked(&collector, TRACES), 2);
    assert!(!requests[0].contains(KEY), "{}", requests[0]);
    let first = body_of(&requests[0]);
    let part = &first["resourceSpans"][0];
    let texts = |attributes: &Value| -> Vec<(String, String)> {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let all = attributes.as_array().unwrap().iter();
        all.map(|a| (text(&a["key"]), text(&a["value"]["stringValue"])))
            .collect()
    };
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    assert_eq!(
        texts(&part["resource"]["attributes"]),
        [
            pair("service.name", "tumult"),
            pair("deployment.environment.name", "test"),
        ]
    );
    let span = &part["scopeSpans"][0]["spans"][0];
    assert_eq!(span["name"], "tumult.run");
    assert_eq!(span["startTimeUnixNano"], "1798434000000000000");
    assert_eq!(span["endTimeUnixNano"], "1798434060000000000");
    assert_eq!(span["status"]["code"], 1);
    assert_eq!(
        texts(&span["attributes"]),
        [
            pair("resilience.experiment.id", "run-1"),
            pair("resilience.experiment.name", "Stop the cache"),
            pair("resilience.target.system", "checkout"),
            pair("resilience.target.environment", "test"),
            pair("resilience.outcome.status", "completed"),
            pair(
                "tumult.run.url",
                "https://kronika.example/base/experiments/run-1"
            ),
        ]
    );
    let id = |name: &str| span[name].as_str().unwrap().len();
    assert_eq!((id("traceId"), id("spanId")), (32, 16));
    // The same run again is the same span.
    assert_eq!(body_of(&requests[1]), first);

    let failed = RunMark {
        run_id: "run-2".into(),
        outcome: "deviated".into(),
        ..run()
    };
    source.write_back(&failed).await.unwrap();
    let other = body_of(&collector.requests()[2]);
    let other = &other["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
    assert_ne!(other["traceId"], span["traceId"]);
    assert_eq!(other["status"]["code"], 2);
}

#[tokio::test]
async fn a_run_that_the_tool_did_not_keep_is_told_and_is_not_sent_twice_at_once() {
    let (signoz, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let operator = Operator::new();
    let source = that_sends(&operator, &signoz, &collector);
    for (reply, problem) in [
        (
            Reply::json(200, r#"{"partialSuccess":{"rejectedSpans":"1"}}"#),
            Some(Problem::NotKept),
        ),
        (
            Reply::json(200, r#"{"partialSuccess":{"rejectedSpans":1}}"#),
            Some(Problem::NotKept),
        ),
        (
            Reply::json(503, "{}"),
            Some(Problem::NotNow {
                status: 503,
                retry_after: None,
            }),
        ),
        (
            Reply::json(200, r#"{"partialSuccess":{"rejectedSpans":"0"}}"#),
            None,
        ),
        (
            Reply::json(200, r#"{"partialSuccess":{"rejectedSpans":0}}"#),
            None,
        ),
        (Reply::json(200, "{}"), None),
    ] {
        collector.teach("POST", TRACES, [reply]);
        let before = asked(&collector, TRACES);
        assert_eq!(source.write_back(&run()).await.err(), problem);
        assert_eq!(asked(&collector, TRACES), before + 1);
    }
}

#[tokio::test]
async fn a_check_of_a_connector_that_writes_back_sends_no_run() {
    let (signoz, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let operator = Operator::new();
    let source = that_sends(&operator, &signoz, &collector);

    let checked = source.check().await.unwrap();

    assert_eq!(checked.write_back, Some(Access::Yes));
    let sent = body_of(&collector.requests()[0]);
    assert_eq!(sent, json!({"resourceSpans": []}));

    collector.teach("POST", TRACES, [Reply::json(404, "{}")]);
    let checked = source.check().await.unwrap();
    assert_eq!(checked.write_back, Some(Access::No(Problem::NotThere)));
}

#[tokio::test]
async fn a_source_that_may_not_write_sends_nothing() {
    let server = StandIn::signoz(KEY);
    let operator = Operator::new();
    let source = operator.source(&server, quick());

    source.write_back(&run()).await.unwrap();

    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn the_key_to_send_with_is_another_one_in_a_header_of_its_own() {
    const SEND_KEY: &str = "s3nd-only-key";
    let signoz = StandIn::signoz(KEY);
    let cloud = StandIn::signed_in_by("signoz-ingestion-key", SEND_KEY);
    cloud.teach("POST", TRACES, [Reply::json(200, "{}")]);
    let operator = Operator::new();
    let file = operator.key_file().with_file_name("send-key");
    super::write_private(&file, SEND_KEY);
    let read = format!(
        "read = [\"alerts\"]\nwrite_back = true\notlp_url = \"{}\"\nwrite_key_file = \"{}\"",
        cloud.url(""),
        file.display()
    );
    let source = operator.source_that_reads(&signoz, quick(), &read);

    source.write_back(&run()).await.unwrap();

    let sent = &cloud.requests()[0];
    assert!(!sent.contains(KEY), "{sent}");
    assert!(!sent.contains("tumult.run.url"), "{sent}");
}
