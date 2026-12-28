//! The connector job with a stand-in for Dynatrace: what of its answers
//! reaches the lake, how often it is asked, and what goes back. The answers
//! are ours. Nothing here was seen from a real Dynatrace.

use super::*;

const TOKEN: &str = "dt0s16.OURTEST.read";
const EVENTS_TOKEN: &str = "dt0c01.OURTEST.events";
const QUESTIONS: &str = "/platform/storage/query/v1/query:execute";
const EVENTS: &str = "/api/v2/events/ingest";
const PROBLEMS: &str = "fetch dt.davis.problems";
const READS_ALERTS: &str = r#"read = ["alerts"]"#;

fn stand_in() -> StandIn {
    StandIn::dynatrace(TOKEN, EVENTS_TOKEN)
}

/// The job that reads `server`, with the lines `more` in its entry.
fn lab(server: &StandIn, more: &str) -> Lab {
    Lab::of(|dir| {
        let (key, events_key) = (dir.join("key"), dir.join("events-key"));
        private(&key, TOKEN);
        private(&events_key, EVENTS_TOKEN);
        let text = format!(
            "[[connector]]\nname = \"lab\"\nkind = \"dynatrace\"\nurl = \"{}\"\n\
             private_address = true\nenvironment = \"staging\"\nkey_file = \"{}\"\n\
             write_key_file = \"{}\"\n{more}\n",
            server.url(""),
            key.display(),
            events_key.display()
        );
        connector_in(&dir.join("connectors.toml"), &text)
    })
}

/// The questions that `server` got and that start with `start`.
fn questions(server: &StandIn, start: &str) -> Vec<Value> {
    let starts = |body: &Value| body["query"].as_str().unwrap().starts_with(start);
    asked(server, QUESTIONS)
        .into_iter()
        .filter(starts)
        .collect()
}

#[tokio::test]
async fn each_feed_reaches_the_lake_with_the_stable_id_and_the_kind_of_the_called_end() {
    let server = stand_in();
    let values = json!([{"dt.smartscape.service": "SERVICE-01", "interval": "300000000000",
        "timeframe": {"start": "2026-12-28T04:00:00Z"},
        "requests": vec![2.0; 24], "p99": vec![1_500.0; 24]}]);
    let series = StandIn::records(&values.to_string());
    server.teach("DQL", "timeseries", [series]);
    let mut lab = lab(&server, EVERYTHING);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);

    lab.turn(0).await;

    let services = lab.rows("outside_services");
    assert_eq!(services.len(), 2);
    assert_eq!(services[1]["service"], "shop");
    assert_eq!(services[1]["remote_id"], "SERVICE-01");
    assert_eq!(services[1]["calls_per_s"], Value::Null);
    let calls = lab.rows("outside_calls");
    let kinds: Vec<_> = calls
        .iter()
        .map(|call| {
            let text = |name: &str| call[name].as_str().unwrap().to_owned();
            (text("server"), text("server_kind"))
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("mail".into(), "service".into()),
            ("orders".into(), "peer".into())
        ]
    );
    let hours = lab.rows("outside_series_hourly");
    assert_eq!(hours.len(), 4, "two series of two hours: {hours:?}");
    let alerts = lab.reader().alerts(&AlertFilter::default(), 9).unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].source, AlertSource::Dynatrace);
    assert_eq!(alerts[0].name, "Shop is slow");
    assert_eq!(alerts[0].service.as_deref(), Some("shop"));
    for feed in ["services", "calls", "alerts", "metrics"] {
        let feed = lab.feed(feed);
        assert_eq!((&feed.problem, &feed.note), (&None, &None), "{feed:?}");
    }
    assert_eq!(lab.feed("services").next_try_ns, NOW + 15 * MINUTE_NS);
}

#[tokio::test]
async fn a_day_at_the_default_pace_asks_96_times_for_the_problems_and_each_has_a_limit() {
    let server = stand_in();
    let mut lab = lab(&server, EVERYTHING);

    let minutes = DAY_NS / MINUTE_NS;
    for minute in (0..minutes).step_by(5) {
        lab.turn(minute * MINUTE_NS).await;
    }

    // The docs have the sum of a day from this number.
    let problems = questions(&server, PROBLEMS);
    assert_eq!(problems.len(), 96);
    let limited = |body: &Value| body["defaultScanLimitGbytes"] == 1;
    assert!(asked(&server, QUESTIONS).iter().all(limited));
}

#[tokio::test]
async fn an_answer_that_was_cut_ends_no_alert_and_a_whole_one_does() {
    let server = stand_in();
    let cut = r#"[{"severity":"WARNING","message":"the scan limit was reached"}]"#;
    server.teach(
        "DQL",
        PROBLEMS,
        [
            StandIn::records(
                r#"[{"event.id":"p1","event.name":"Slow","event.start":"2026-12-28T05:30:00Z"}]"#,
            ),
            StandIn::records_with("[]", cut),
            StandIn::records("[]"),
        ],
    );
    let mut lab = lab(&server, READS_ALERTS);
    let ended = |lab: &Lab| {
        let alerts = lab.reader().alerts(&AlertFilter::default(), 9).unwrap();
        assert_eq!(alerts.len(), 1);
        alerts[0].resolved_at_ns
    };

    lab.turn(0).await;
    lab.turn(15 * MINUTE_NS).await;
    assert_eq!(ended(&lab), None);
    let note = lab.feed("alerts").note.unwrap();
    assert!(
        note.contains("only a part. A question may read 1 GB there"),
        "{note}"
    );
    assert!(!note.contains("scan limit was"), "a word of others: {note}");

    lab.turn(30 * MINUTE_NS).await;
    assert_eq!(ended(&lab), Some(NOW + 30 * MINUTE_NS));
}

#[tokio::test]
async fn a_server_in_the_place_of_dynatrace_is_shown_as_a_stand_in() {
    let lab = lab(&stand_in(), READS_ALERTS);
    let ours = lab.job.tools[0].connector.clone();
    let mut real = ours.clone();
    real.url = "https://abc12345.apps.dynatrace.com".parse().unwrap();

    let shown = as_the_api_shows(&[ours, real]);

    let ConnectorsFile::Taken(known) = shown else {
        panic!("{shown:?}");
    };
    let kinds: Vec<_> = known.iter().map(|one| one.kind).collect();
    assert_eq!(kinds, ["Dynatrace stand-in", "Dynatrace"]);
}

#[tokio::test]
async fn a_problem_that_began_before_the_time_asked_for_ends_only_when_the_tool_says_so() {
    let server = stand_in();
    let at = |ns: i64| DateTime::from_timestamp_nanos(ns).to_rfc3339();
    // Seven days old ten minutes after `NOW`.
    let start = NOW - 7 * DAY_NS + 10 * MINUTE_NS;
    let end = NOW + 40 * MINUTE_NS;
    let open = json!([{"event.id": "p1", "event.name": "Slow", "event.start": at(start),
        "event.status": "ACTIVE"}]);
    let ended = json!([
        {"event.id": "p1", "event.name": "Slow", "event.start": at(start),
         "event.status": "CLOSED", "event.end": at(end)},
        {"event.id": "never-seen", "event.name": "Old", "event.start": at(start),
         "event.status": "CLOSED", "event.end": at(end)},
    ]);
    server.teach(
        "DQL",
        PROBLEMS,
        [
            StandIn::records(&open.to_string()),
            StandIn::records("[]"),
            StandIn::records(&ended.to_string()),
        ],
    );
    let mut lab = lab(&server, READS_ALERTS);

    lab.turn(0).await;
    lab.turn(15 * MINUTE_NS).await;
    let row = &lab.rows("alert_events")[0];
    assert_eq!(row["resolved_at_ns"], Value::Null, "missing is not ended");

    lab.turn(45 * MINUTE_NS).await;
    let rows = lab.rows("alert_events");
    assert_eq!(rows.len(), 1, "an old problem nobody saw open is no news");
    assert_eq!(rows[0]["resolved_at_ns"], end);
    assert_eq!(lab.feed("alerts").facts, 0, "none is open");
}

#[tokio::test]
async fn a_finished_run_is_one_event_also_after_a_restart() {
    let server = stand_in();
    let back = format!("{READS_ALERTS}\nwrite_back = true");
    let mut lab = lab(&server, &back);
    lab.insert(&[run("first", "shop", -HOUR_NS)]);

    lab.turn(0).await;
    lab.turn(MINUTE_NS).await;
    lab.restart();
    lab.turn(2 * MINUTE_NS).await;

    let events = asked(&server, EVENTS);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["eventType"], "CUSTOM_INFO");
    assert_eq!(events[0]["properties"]["tumult.run.id"], "first");
    assert_eq!(lab.feed(RUNS).facts, 1);
}

#[tokio::test]
async fn of_too_many_services_with_no_numbers_the_first_by_name_are_kept_and_the_note_says_so() {
    let server = stand_in();
    let all: Vec<Value> = (0..5_001)
        .map(|n| json!({"id": format!("SERVICE-{n}"), "name": format!("service-{n:04}")}))
        .collect();
    let reply = StandIn::records(&json!(all).to_string());
    server.teach("DQL", "smartscapeNodes \"SERVICE\"", [reply]);
    let mut lab = lab(&server, r#"read = ["services"]"#);

    lab.turn(0).await;

    let note = lab.feed("services").note.unwrap();
    assert!(
        note.contains("The first 5000 by name are kept, and 1 are left out"),
        "{note}"
    );
}

#[tokio::test]
async fn a_note_says_busiest_only_of_services_and_calls_that_have_a_rate() {
    let lab = lab(&stand_in(), READS_ALERTS);
    let connector = &lab.job.tools[0].connector;
    for (calls_per_s, words) in [(Some(2.0), "The 1 busiest"), (None, "The first 1 by name")] {
        let service = OutsideService {
            calls_per_s,
            ..OutsideService::default()
        };
        let call = OutsideCall {
            calls_per_s,
            ..OutsideCall::default()
        };
        for facts in [
            OutsideFacts::Services(vec![service]),
            OutsideFacts::Calls(vec![call]),
        ] {
            let note = note_of(connector, false, 3, &facts).unwrap();
            assert!(note.contains(words), "{note}");
        }
    }
}
