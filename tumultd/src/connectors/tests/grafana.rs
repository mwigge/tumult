//! The connector job with a Grafana.

use super::*;

const QUERY: &str = "/api/datasources/proxy/uid/prom/api/v1/query";
const RANGE: &str = "/api/datasources/proxy/uid/prom/api/v1/query_range";
const OPEN: &str = "/api/alertmanager/grafana/api/v2/alerts";
const MARKS: &str = "/api/annotations";
const WRITES: &str = "read = [\"alerts\"]\nwrite_back = true";

/// A stand-in with an open alert, and series of shop for the two hours
/// before `NOW`.
fn busy_grafana() -> StandIn {
    let server = StandIn::grafana(KEY);
    let alert = json!([{
        "labels": {"alertname": "Shop is slow", "severity": "critical", "service_name": "shop",
            "__alert_rule_uid__": "abc"},
        "annotations": {"summary": "p99 over 1 s"},
        "startsAt": "2026-12-28T05:30:00.389Z",
        "endsAt": "2026-12-28T06:34:00.389Z",
        "fingerprint": "57c6d9296de2ad39",
        "receivers": [{"name": "tumult"}],
        "status": {"state": "active", "silencedBy": [], "inhibitedBy": []},
    }]);
    server.teach("GET", OPEN, [Reply::json(200, &alert.to_string())]);
    let first = 1_798_430_400_i64;
    let values: Vec<Value> = (1..=24).map(|n| json!([first + n * 300, "2"])).collect();
    let body = json!({"status": "success", "data": {"resultType": "matrix", "result": [
        {"metric": {"service": "shop"}, "values": values}]}});
    server.teach("POST", RANGE, [Reply::json(200, &body.to_string())]);
    server
}

/// The job that reads the Grafana `server`, with the lines `more` in its
/// entry.
fn lab_of(server: &StandIn, more: &str) -> Lab {
    Lab::of(|dir| connector_of("grafana", dir, server, more))
}

/// How many requests with `method` `server` got on `path`.
fn count(server: &StandIn, method: &str, path: &str) -> usize {
    let to = |request: &String| {
        let mut line = request.split([' ', '?']);
        line.next() == Some(method) && line.next() == Some(path)
    };
    server.requests().iter().filter(|r| to(r)).count()
}

#[tokio::test]
async fn each_feed_of_a_grafana_reaches_the_lake() {
    let server = busy_grafana();
    let mut lab = lab_of(&server, EVERYTHING);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);

    lab.turn(0).await;

    let services = lab.rows("outside_services");
    assert_eq!(services.len(), 2);
    assert_eq!(services[1]["service"], "shop");
    assert_eq!(services[1]["calls_per_s"], 1.5);
    let calls = lab.rows("outside_calls");
    let ends = |n: usize| (calls[n]["server"].clone(), calls[n]["server_kind"].clone());
    assert_eq!(ends(0), (json!("mail"), json!("service")));
    assert_eq!(ends(1), (json!("postgresql"), json!("peer")));
    let hours = lab.rows("outside_series_hourly");
    assert_eq!(hours.len(), 4, "two series of two hours: {hours:?}");
    assert!(hours.iter().all(|hour| hour["points"] == 12), "{hours:?}");
    let alerts = lab.reader().alerts(&AlertFilter::default(), 9).unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].source, AlertSource::Grafana);
    assert_eq!(alerts[0].service.as_deref(), Some("shop"));
    assert_eq!(alerts[0].connector.as_deref(), Some("lab"));
    for (feed, facts) in [("services", 2), ("calls", 2), ("alerts", 1), ("metrics", 4)] {
        let feed = lab.feed(feed);
        assert_eq!(feed.facts, facts, "{feed:?}");
        assert_eq!((&feed.problem, &feed.note), (&None, &None));
    }
}

#[tokio::test]
async fn a_grafana_without_a_service_graph_works_and_says_what_is_missing() {
    let server = StandIn::grafana(KEY);
    let mut lab = lab_of(&server, EVERYTHING);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(0).await;
    let known = lab.rows("outside_calls");
    let nothing = r#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;
    server.teach("POST", QUERY, [Reply::json(200, nothing)]);

    lab.turn(HOUR_NS).await;

    for (name, words) in [
        ("services", "no span metrics"),
        ("calls", "no service graph"),
        (
            "metrics",
            "no span metrics of the services that Tumult knows",
        ),
    ] {
        let feed = lab.feed(name);
        assert_eq!((&feed.problem, feed.failures), (&None, 0));
        assert_eq!((feed.facts, feed.last_good_ns), (0, Some(NOW + HOUR_NS)));
        let note = feed.note.unwrap();
        assert!(note.contains(words), "{note}");
    }
    // What was known stays, with its age.
    assert_eq!(lab.rows("outside_calls"), known);
}

#[tokio::test]
async fn a_run_is_marked_once_also_when_the_daemon_stopped_before_it_noted_the_mark() {
    let server = StandIn::grafana(KEY);
    let mut lab = lab_of(&server, WRITES);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(0).await;
    lab.turn(MINUTE_NS).await;
    assert_eq!(count(&server, "POST", MARKS), 1);
    assert_eq!(lab.rows("connector_runs").len(), 1);

    // A daemon that knows nothing of the mark: Grafana has it.
    let mut other = lab_of(&server, WRITES);
    other.insert(&[run("first", "shop", -HOUR_NS)]);
    server.teach("GET", MARKS, [Reply::json(200, r#"[{"id":7}]"#)]);
    other.turn(0).await;

    assert_eq!(count(&server, "GET", MARKS), 2);
    assert_eq!(count(&server, "POST", MARKS), 1);
    assert_eq!(other.rows("connector_runs").len(), 1);
    let feed = other.feed(RUNS);
    assert_eq!((feed.facts, feed.problem), (1, None));
}

#[tokio::test]
async fn an_hour_of_a_grafana_costs_no_more_than_a_hundred_requests() {
    let server = busy_grafana();
    let mut lab = lab_of(&server, EVERYTHING);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);
    lab.turn(0).await;
    let before = server.requests().len();

    // The job looks more often than anything is due.
    for looks in 1..=120 {
        lab.turn(looks * 30 * SECOND_NS).await;
    }

    // Twelve times 1 for the alerts, 3 for the services and 4 for the
    // calls, and once 3 for the series: 99, or 2,376 a day.
    assert_eq!(server.requests().len() - before, 99);
}
