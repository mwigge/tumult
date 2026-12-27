//! `SigNoz`: what the key may read.

use chrono::Utc;
use tumult_test_utils::{Reply, StandIn};

use super::{asked, quick, signs_in_with, Operator, KEY, ME};
use crate::{Access, Feed, OutsideText, Problem, RunMark};

const EVERY_FEED: &str = r#"read = ["alerts", "services", "calls", "metrics"]"#;
const SPANS: &str = "/api/v5/query_range";
const METRICS: &str = "/prometheus/api/v1/query_range";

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
    assert_eq!(asked(&server, SPANS), 2);
}

#[tokio::test]
async fn a_check_asks_for_one_minute_and_reads_no_data_of_the_team() {
    let server = StandIn::signoz(KEY);
    let read = r#"read = ["services", "metrics"]"#;

    let source = Operator::new();
    let source = source.source_that_reads(&server, quick(), read);
    source.check().await.unwrap();

    let requests = server.requests();
    let body = requests[1].split("\r\n\r\n").nth(1).unwrap();
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    let time = |name: &str| body[name].as_i64().unwrap();
    assert_eq!(time("end") - time("start"), 60_000);
    let query = &body["compositeQuery"]["queries"][0]["spec"];
    assert_eq!(query["signal"], "traces");
    assert_eq!(query["aggregations"][0]["expression"], "count()");
    let line = requests[2].lines().next().unwrap();
    assert!(line.contains("query=vector%281%29"), "{line}");
    let seconds = |name: &str| -> i64 {
        let value = line.split(&format!("&{name}=")).nth(1).unwrap();
        let digits = value.split(['&', ' ']).next().unwrap();
        digits.parse().unwrap()
    };
    assert_eq!(seconds("end") - seconds("start"), 60);
}

#[tokio::test]
async fn a_feed_the_key_may_not_read_does_not_hide_the_others() {
    let server = StandIn::signoz(KEY);
    server.teach("POST", SPANS, [Reply::json(403, "{}")]);
    server.teach("GET", METRICS, [Reply::json(200, r#"{"status":"error"}"#)]);

    let checked = Operator::new()
        .source_that_reads(&server, quick(), EVERY_FEED)
        .check()
        .await
        .unwrap();

    let access: Vec<Access> = checked
        .feeds
        .into_iter()
        .map(|(_, access)| access)
        .collect();
    assert_eq!(
        access,
        [
            Access::Yes,
            Access::No(Problem::NotAllowed),
            Access::No(Problem::NotAllowed),
            Access::No(Problem::OtherForm),
        ]
    );
}

#[tokio::test]
async fn an_answer_with_a_warning_is_a_partial_one() {
    let spans = r#"{"status":"success","data":{"data":{"results":[]},
        "warning":{"message":"only 3 of 4 parts answered"}}}"#;
    let metrics = r#"{"status":"success","warnings":["one store is off"],"data":{}}"#;
    for (spans, metrics, expected) in [
        (spans, metrics, Access::Partial),
        (
            r#"{"status":"success","data":{"warning":null}}"#,
            r#"{"status":"success","warnings":[]}"#,
            Access::Yes,
        ),
        (
            r#"{"status":"success","data":{"warning":{}}}"#,
            r#"{"status":"success"}"#,
            Access::Yes,
        ),
    ] {
        let server = StandIn::signoz(KEY);
        server.teach("POST", SPANS, [Reply::json(200, spans)]);
        server.teach("GET", METRICS, [Reply::json(200, metrics)]);
        let read = r#"read = ["calls", "metrics"]"#;

        let checked = Operator::new()
            .source_that_reads(&server, quick(), read)
            .check()
            .await
            .unwrap();

        assert_eq!(checked.feeds[0], (Feed::Calls, expected.clone()));
        assert_eq!(checked.feeds[1], (Feed::Metrics, expected));
    }
}

#[tokio::test]
async fn the_name_and_the_roles_of_a_user_are_short_and_show_every_character() {
    let role = r#"{"role":{"name":"r\u202e\u0000ole"}}"#;
    let roles = vec![role; 12].join(",");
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
async fn a_source_that_only_checks_says_that_it_can_not_read_or_write() {
    let server = StandIn::signoz(KEY);
    let operator = Operator::new();
    let source = operator.source(&server, quick());
    let now = Utc::now();
    let run = RunMark {
        run_id: "run-1".into(),
        title: "cache restart".into(),
        target: "checkout".into(),
        environment: "test".into(),
        fault: "tumult-containers/restart".into(),
        started_at: now,
        ended_at: now,
        outcome: "completed".into(),
        link: None,
    };

    let read = source.read(Feed::Alerts, now).await.unwrap_err();
    let written = source.write_back(&run).await.unwrap_err();

    assert!(!source.can_write_back());
    assert!(read.to_string().contains("can not read from"), "{read}");
    assert!(
        written.to_string().contains("can not write to"),
        "{written}"
    );
    assert!(server.requests().is_empty());
    assert_eq!(asked(&server, ME), 0);
}
