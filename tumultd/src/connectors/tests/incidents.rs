//! The connector job with an incident tool.

use tumult_core::compliance::incidents::LinkKind;
use tumult_lake::{tool_owner, StoredToolIncident};

use super::*;

const READS: &str = r#"read = ["incidents"]"#;
const LIST: &str = "/incidents";
const REVIEW: &str = "/incidents/PSTAND2/review";
const FEED: &str = "incidents";

impl Lab {
    fn incidents(&self) -> Vec<StoredToolIncident> {
        self.reader().tool_incidents(100).unwrap()
    }

    fn incident(&self, reference: &str) -> StoredToolIncident {
        let owner = tool_owner("lab");
        let found = self.reader().tool_incident(&owner, reference).unwrap();
        found.unwrap_or_else(|| panic!("no incident {reference}"))
    }
}

/// The job that reads the tool `server` of the kind `kind`.
fn lab_of(kind: &str, server: &StandIn) -> Lab {
    Lab::of(|dir| connector_of(kind, dir, server, READS))
}

/// How many requests `server` got whose target starts with `target`.
fn count(server: &StandIn, target: &str) -> usize {
    let start = format!("GET {target}");
    let requests = server.requests();
    requests.iter().filter(|r| r.starts_with(&start)).count()
}

/// An incident of `PagerDuty` with the fields `more`.
fn one(id: &str, status: &str, created: &str, more: Value) -> Value {
    let mut incident = json!({"id": id, "title": "Shop is down", "status": status,
        "created_at": created, "service": {"type": "service_reference", "summary": "shop"}});
    for (name, value) in more.as_object().unwrap() {
        incident[name] = value.clone();
    }
    incident
}

/// Teach `server` the open incidents `open` and the ones `over`.
fn teach(server: &StandIn, open: &[Value], over: &[Value]) {
    for (word, incidents) in [("triggered", open), ("resolved", over)] {
        let page = json!({ "incidents": incidents, "more": false }).to_string();
        server.teach_for(word, "GET", LIST, [Reply::json(200, &page)]);
    }
}

#[tokio::test]
async fn the_incidents_of_both_tools_reach_the_lake_with_their_post_mortem() {
    for (kind, server, open, over) in [
        ("pagerduty", StandIn::pagerduty(KEY), "PSTAND1", "PSTAND2"),
        ("incident_io", StandIn::incident_io(KEY), "INC-41", "INC-40"),
    ] {
        let mut lab = lab_of(kind, &server);

        lab.turn(0).await;

        assert_eq!(lab.incidents().len(), 2, "{kind}");
        let first = lab.incident(open);
        assert_eq!(first.source.as_str(), kind);
        assert_eq!((&*first.connector, &*first.environment), ("lab", "staging"));
        assert_eq!(first.title.as_deref(), Some("orders-db is down"));
        assert_eq!(first.status, IncidentStatus::Open);
        assert_eq!(first.first_seen_ns, NOW);
        assert_eq!(lab.incident(over).post_mortem, None);
        let feed = lab.feed(FEED);
        assert_eq!((feed.facts, &feed.problem, &feed.note), (2, &None, &None));
        assert_eq!(feed.next_try_ns, NOW + 5 * MINUTE_NS);

        // The next read knows whose post-mortem to ask for.
        lab.turn(5 * MINUTE_NS).await;

        let text = lab.incident(over).post_mortem.unwrap();
        assert!(
            text.contains("(a person)") && text.contains("found a lock on orders"),
            "{text}"
        );
        assert_eq!(lab.incident(open).post_mortem, None);
        let all = json!([
            lab.rows("incident_versions"),
            lab.rows("incident_links"),
            lab.rows("incident_imports")
        ]);
        for person in ["Ada", "Bo Sample", "@example.com"] {
            assert!(!all.to_string().contains(person), "{kind} {person}: {all}");
        }
        let links = lab.reader().incident_links(&tool_owner("lab")).unwrap();
        assert!(links.iter().any(|link| link.kind == LinkKind::Service
            && link.target == "orders-db"
            && link.reference == open));
    }
}

#[tokio::test]
async fn an_incident_is_there_once_also_after_a_restart_and_follows_its_tool() {
    let server = StandIn::pagerduty(KEY);
    let created = "2026-12-28T05:00:00Z";
    teach(&server, &[one("P1", "triggered", created, json!({}))], &[]);
    let mut lab = lab_of("pagerduty", &server);
    lab.turn(0).await;
    lab.restart();
    lab.turn(5 * MINUTE_NS).await;
    assert_eq!(lab.rows("incident_versions").len(), 1);
    assert_eq!(lab.rows("incident_imports").len(), 1);
    let now = lab.incident("P1");
    assert_eq!((now.status, now.first_seen_ns), (IncidentStatus::Open, NOW));

    let ended = json!({"title": "Shop was down", "resolved_at": "2026-12-28T06:00:00Z"});
    teach(&server, &[], &[one("P1", "resolved", created, ended)]);
    lab.restart();
    lab.turn(10 * MINUTE_NS).await;

    assert_eq!(lab.rows("incident_versions").len(), 1);
    let now = lab.incident("P1");
    assert_eq!((now.status, now.first_seen_ns), (IncidentStatus::Over, NOW));
    assert_eq!(now.title.as_deref(), Some("Shop was down"));
    assert_eq!(now.ended_at_ns, Some(NOW - 30 * MINUTE_NS));
}

#[tokio::test]
async fn a_post_mortem_is_asked_for_once_an_hour_and_stays_when_the_key_loses_its_right() {
    let server = StandIn::pagerduty(KEY);
    let mut lab = lab_of("pagerduty", &server);
    lab.turn(0).await;
    assert_eq!(count(&server, REVIEW), 0);
    for minute in [5, 10, 30, 60] {
        lab.turn(minute * MINUTE_NS).await;
    }
    assert_eq!(count(&server, REVIEW), 1);
    let text = lab.incident("PSTAND2").post_mortem;
    assert!(text.is_some());

    server.teach("GET", REVIEW, [Reply::json(403, "{}")]);
    lab.turn(66 * MINUTE_NS).await;

    assert_eq!(count(&server, REVIEW), 2);
    assert_eq!(lab.incident("PSTAND2").post_mortem, text);
    let feed = lab.feed(FEED);
    assert_eq!((&feed.problem, feed.facts), (&None, 2));
    let note = feed.note.unwrap();
    assert!(note.contains("may not read the post-mortems"), "{note}");
}

#[tokio::test]
async fn one_read_asks_for_twenty_post_mortems_at_most() {
    let server = StandIn::pagerduty(KEY);
    let ended = json!({"resolved_at": "2026-12-28T06:00:00Z"});
    let over: Vec<Value> = (0..25)
        .map(|n| {
            one(
                &format!("P{n}"),
                "resolved",
                "2026-12-28T05:00:00Z",
                ended.clone(),
            )
        })
        .collect();
    teach(&server, &[], &over);
    let mut lab = lab_of("pagerduty", &server);
    let reviews = |server: &StandIn| count(server, "/incidents/P");
    lab.turn(0).await;
    lab.turn(5 * MINUTE_NS).await;
    assert_eq!(reviews(&server), 20);
    lab.turn(10 * MINUTE_NS).await;
    assert_eq!(reviews(&server), 25);
    lab.turn(15 * MINUTE_NS).await;
    assert_eq!(reviews(&server), 25);
}

#[tokio::test]
async fn a_post_mortem_is_not_asked_for_when_nothing_changed_for_thirty_days() {
    let server = StandIn::pagerduty(KEY);
    let mut lab = lab_of("pagerduty", &server);
    // The stand-in changed its incident at 2026-12-27T12:00:00Z.
    let changed = -(18 * HOUR_NS + 30 * MINUTE_NS);
    lab.turn(0).await;
    lab.turn(changed + 30 * DAY_NS).await;
    let asked = |lab: &Lab| {
        let row = &lab.rows("incident_versions")[1];
        assert_eq!(row["incident_ref"], "PSTAND2");
        row["text_asked_ns"].clone()
    };
    assert_eq!(asked(&lab), NOW + changed + 30 * DAY_NS);
    let requests = count(&server, REVIEW);
    lab.turn(changed + 30 * DAY_NS + HOUR_NS + 1).await;
    assert_eq!(count(&server, REVIEW), requests, "the tool gets no request");
    assert_eq!(
        asked(&lab),
        NOW + changed + 30 * DAY_NS,
        "it is too old now"
    );
}

#[tokio::test]
async fn an_incident_tool_that_was_away_for_long_is_asked_for_that_whole_time() {
    let since = |server: &StandIn| {
        let requests = server.requests();
        let target = requests
            .last()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .to_owned();
        let query = target.split_once('?').unwrap().1.to_owned();
        let pairs = query.split('&').find(|pair| pair.starts_with("updated_at"));
        pairs.unwrap().split_once('=').unwrap().1.to_owned()
    };
    let server = StandIn::incident_io(KEY);
    let empty = Reply::json(200, r#"{"incidents":[]}"#);
    server.teach("GET", "/v2/incidents", [empty]);
    let mut lab = lab_of("incident_io", &server);
    lab.turn(0).await;
    assert_eq!(since(&server), "2026-11-28", "30 days at first");
    lab.turn(5 * MINUTE_NS).await;
    assert_eq!(since(&server), "2026-11-28", "and each time");
    // The last good read is half a minute after midnight, and a tool can
    // know of a change some time after it.
    let midnight = 17 * HOUR_NS + 30 * MINUTE_NS;
    lab.turn(midnight + MINUTE_NS / 2).await;
    lab.turn(50 * DAY_NS).await;
    assert_eq!(since(&server), "2026-12-28", "and since the last good read");
}

#[tokio::test]
async fn an_incident_with_a_time_that_can_not_be_is_left_out_with_a_note() {
    let server = StandIn::pagerduty(KEY);
    let ended =
        json!({"resolved_at": "2026-12-28T04:59:59Z", "updated_at": "2031-01-01T00:00:00Z"});
    teach(
        &server,
        &[
            one("LATE", "triggered", "2026-12-28T06:35:01Z", json!({})),
            one("EDGE", "triggered", "2026-12-28T06:35:00Z", json!({})),
            one("OLD", "triggered", "1999-12-31T23:59:59Z", json!({})),
        ],
        &[one("ODD", "resolved", "2026-12-28T05:00:00Z", ended)],
    );
    let mut lab = lab_of("pagerduty", &server);

    lab.turn(0).await;

    let kept: Vec<String> = lab
        .incidents()
        .into_iter()
        .map(|one| one.reference)
        .collect();
    assert_eq!(kept, ["EDGE", "ODD"]);
    let note = lab.feed(FEED).note.unwrap();
    assert!(note.starts_with("2 incidents are left out"), "{note}");
    // An end before the start is no end, and a change to come none yet.
    let odd = lab.incident("ODD");
    assert_eq!(
        (odd.ended_at_ns, odd.changed_at_ns),
        (None, odd.started_at_ns)
    );
}

#[tokio::test]
async fn a_tool_with_more_incidents_than_tumult_reads_says_so() {
    let server = StandIn::pagerduty(KEY);
    let page = json!({"incidents": [one("P1", "triggered", "2026-12-28T05:00:00Z", json!({}))],
        "more": true});
    server.teach_for(
        "triggered",
        "GET",
        LIST,
        [Reply::json(200, &page.to_string())],
    );
    let mut lab = lab_of("pagerduty", &server);
    lab.turn(0).await;
    let feed = lab.feed(FEED);
    assert_eq!(feed.facts, 2, "each one once");
    let note = feed.note.unwrap();
    assert!(
        note.starts_with("PagerDuty stand-in has more incidents than"),
        "{note}"
    );
}

#[tokio::test]
async fn an_incident_tool_that_fails_keeps_what_was_known() {
    let server = StandIn::incident_io(KEY);
    let mut lab = lab_of("incident_io", &server);
    lab.turn(0).await;
    let before = lab.rows("incident_versions");
    server.teach("GET", "/v2/incidents", [Reply::json(401, "{}")]);

    lab.turn(5 * MINUTE_NS).await;

    let feed = lab.feed(FEED);
    let problem = feed.problem.unwrap();
    assert!(problem.contains("does not take the key") && !problem.contains(KEY));
    assert_eq!((feed.failures, feed.last_good_ns), (1, Some(NOW)));
    assert_eq!(lab.rows("incident_versions"), before);
}

impl Lab {
    /// Every row of the lake that can hold a text of an incident.
    fn told(&self) -> String {
        let sql = "SELECT table_name AS name FROM information_schema.tables \
                   WHERE starts_with(table_name, 'incident') ORDER BY 1";
        let tables = self.reader().query_json_rows(sql).unwrap();
        let rows = tables
            .iter()
            .map(|table| self.rows(table["name"].as_str().unwrap()));
        json!(rows.collect::<Vec<_>>()).to_string()
    }
}

/// The incident of incident.io that is over in the stand-in, as it is after
/// `change`, alone in the list.
fn incident_io_list(change: impl Fn(&mut Value)) -> String {
    let mut incident = json!({"id": "01STANDIN2", "reference": "INC-40",
        "name": "Checkout is slow", "visibility": "public",
        "created_at": "2026-12-27T10:00:00Z", "updated_at": "2026-12-28T06:20:00Z",
        "incident_status": {"category": "learning"},
        "postmortem_document_ids": ["01STANDINDOC"]});
    change(&mut incident);
    json!({ "incidents": [incident] }).to_string()
}

#[tokio::test]
async fn the_text_of_an_incident_that_became_private_or_went_away_is_gone_after_the_next_read() {
    type Change = fn(&StandIn);
    let cases: [(&str, &str, Change); 5] = [
        ("incident_io", "INC-40", |server| {
            let list = incident_io_list(|one| one["visibility"] = json!("private"));
            server.teach("GET", "/v2/incidents", [Reply::json(200, &list)]);
        }),
        ("incident_io", "INC-40", |server| {
            let list =
                incident_io_list(|one| one["incident_status"] = json!({"category": "declined"}));
            server.teach("GET", "/v2/incidents", [Reply::json(200, &list)]);
        }),
        // A key that may not see private incidents gets no word of one.
        ("incident_io", "INC-40", |server| {
            let none = r#"{"incidents":[]}"#;
            server.teach("GET", "/v2/incidents", [Reply::json(200, none)]);
        }),
        ("pagerduty", "PSTAND2", |server| teach(server, &[], &[])),
        ("pagerduty", "PSTAND1", |server| teach(server, &[], &[])),
    ];
    for (n, (kind, reference, change)) in cases.into_iter().enumerate() {
        let server = match kind {
            "pagerduty" => StandIn::pagerduty(KEY),
            _ => StandIn::incident_io(KEY),
        };
        let mut lab = lab_of(kind, &server);
        lab.turn(0).await;
        lab.turn(5 * MINUTE_NS).await;
        let title = match reference {
            "PSTAND1" => "orders-db is down",
            _ => "Checkout is slow",
        };
        let before = lab.told();
        assert!(before.contains(title), "{n} {kind}: {before}");
        assert!(before.contains("found a lock"), "{n} {kind}: {before}");
        change(&server);

        lab.turn(10 * MINUTE_NS).await;

        let after = lab.told();
        assert!(!after.contains(title), "{n} {kind}: {after}");
        assert!(!after.contains("found a lock"), "{n} {kind}: {after}");
        let status = lab.incident(reference).status;
        assert_eq!(status, IncidentStatus::Withdrawn, "{n} {kind}");
        assert_eq!(lab.feed(FEED).problem, None, "{n} {kind}");
    }
}

#[tokio::test]
async fn an_incident_that_is_missing_in_a_part_of_the_list_keeps_its_text() {
    let server = StandIn::pagerduty(KEY);
    let mut lab = lab_of("pagerduty", &server);
    lab.turn(0).await;
    lab.turn(5 * MINUTE_NS).await;
    let created = "2026-12-28T05:00:00Z";
    let page = json!({"incidents": [one("P1", "triggered", created, json!({}))], "more": true});
    let page = Reply::json(200, &page.to_string());
    server.teach_for("triggered", "GET", LIST, [page]);

    lab.turn(10 * MINUTE_NS).await;

    assert_eq!(lab.incident("PSTAND1").status, IncidentStatus::Open);

    // Nor does one go because the clock of this machine makes the list odd.
    let late = one("LATE", "triggered", "2026-12-28T09:00:00Z", json!({}));
    teach(&server, &[late], &[]);
    lab.turn(15 * MINUTE_NS).await;
    assert_eq!(lab.incident("PSTAND1").status, IncidentStatus::Open);
    let text = lab.incident("PSTAND2").post_mortem;
    assert!(text.unwrap().contains("found a lock"));
}

#[tokio::test]
async fn an_old_incident_is_looked_for_once_a_day_and_its_text_goes_with_it() {
    for (kind, reference) in [("pagerduty", "PSTAND2"), ("incident_io", "INC-40")] {
        let server = match kind {
            "pagerduty" => StandIn::pagerduty(KEY),
            _ => StandIn::incident_io(KEY),
        };
        let mut lab = lab_of(kind, &server);
        lab.turn(0).await;
        lab.turn(5 * MINUTE_NS).await;
        // It ended on 2026-12-27. The stand-in still lists it after 39 days.
        lab.turn(39 * DAY_NS).await;
        assert!(lab.told().contains("found a lock"), "{kind}");
        teach(&server, &[], &[]);
        let none = Reply::json(200, r#"{"incidents":[]}"#);
        server.teach("GET", "/v2/incidents", [none]);

        // A read of the same day asks for 30 days and does not miss it.
        lab.turn(39 * DAY_NS + 5 * MINUTE_NS).await;
        assert!(lab.told().contains("found a lock"), "{kind}");
        assert_eq!(lab.incident(reference).status, IncidentStatus::Over);
        lab.turn(40 * DAY_NS).await;

        assert!(!lab.told().contains("found a lock"), "{kind}");
        assert_eq!(lab.incident(reference).status, IncidentStatus::Withdrawn);
    }
}
