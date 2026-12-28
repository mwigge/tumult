//! The incident tools, `PagerDuty` and incident.io: what the key may read,
//! what an incident becomes, and what of it stays in the tool. The forms of
//! the answers are those of the public API documents.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tumult_test_utils::{Reply, StandIn};

use super::{quick, Names, Operator, KEY};
use crate::{
    open_with, Access, Answer, EveryIncident, Facts, Feed, IncidentState, OutsideText, PostMortem,
    Problem, RunMark, SeenIncident, Source, Window,
};

const READS: &str = r#"read = ["incidents"]"#;
const PAGERDUTY: &str = "/incidents";
const REVIEW: &str = "/incidents/PSTAND2/review";
const INCIDENT_IO: &str = "/v2/incidents";
const DOCUMENT: &str = "/v1/postmortem_documents/01STANDINDOC";
const TOOLS: [&str; 2] = ["pagerduty", "incident_io"];

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text).unwrap().to_utc()
}

/// 30 days.
fn window() -> Window {
    Window {
        from: at("2026-11-28T06:30:00Z"),
        to: at("2026-12-28T06:30:00Z"),
    }
}

fn stand_in(kind: &str) -> StandIn {
    if kind == "pagerduty" {
        return StandIn::pagerduty(KEY);
    }
    StandIn::incident_io(KEY)
}

fn source_of(operator: &Operator, kind: &str, server: &StandIn, more: &str) -> Box<dyn Source> {
    let more = format!("private_address = true\n{READS}\n{more}");
    let connector = operator.connector_of(kind, &server.url(""), &more);
    open_with(&connector, quick(), Names::default())
}

/// What the tool `kind` at `server` answers, with the post-mortems of
/// `names`.
async fn read(kind: &str, server: &StandIn, names: &[&str]) -> Result<Answer, Problem> {
    let operator = Operator::new();
    let names: Vec<String> = names.iter().map(ToString::to_string).collect();
    source_of(&operator, kind, server, "")
        .read(Feed::Incidents, window(), &names)
        .await
}

/// The incidents of `answer`, what was asked for, and the note.
fn taken(answer: Answer) -> (Vec<SeenIncident>, Vec<String>, Option<&'static str>) {
    let Facts::Incidents {
        seen, asked, note, ..
    } = answer.facts
    else {
        panic!("{answer:?}");
    };
    (seen, asked, note)
}

async fn seen(kind: &str, server: &StandIn, names: &[&str]) -> Vec<SeenIncident> {
    taken(read(kind, server, names).await.unwrap()).0
}

fn services(incident: &SeenIncident) -> Vec<&str> {
    incident.services.iter().map(OutsideText::as_str).collect()
}

fn text(incident: &SeenIncident) -> &str {
    let PostMortem::Text(text) = &incident.post_mortem else {
        panic!("{incident:?}");
    };
    text.as_str()
}

/// The queries that `server` got on `path`.
fn queries(server: &StandIn, path: &str) -> Vec<Vec<(String, String)>> {
    let requests = server.requests();
    let targets = requests.iter().filter_map(|r| r.split(' ').nth(1));
    targets
        .filter_map(|target| target.split_once('?'))
        .filter(|(at, _)| *at == path)
        .map(|(_, query)| {
            url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect()
        })
        .collect()
}

fn has(query: &[(String, String)], name: &str, value: &str) -> bool {
    query.iter().any(|(n, v)| n == name && v == value)
}

#[tokio::test]
async fn a_check_says_who_the_key_is_and_that_it_may_read_incidents() {
    for (kind, name, roles) in [
        ("pagerduty", "a key of PagerDuty", vec![]),
        ("incident_io", "tumult-reader", vec!["viewer"]),
    ] {
        let server = stand_in(kind);
        let operator = Operator::new();
        let checked = source_of(&operator, kind, &server, "")
            .check()
            .await
            .unwrap();
        assert_eq!(checked.signed_in_as.as_str(), name);
        let found: Vec<&str> = checked.roles.iter().map(OutsideText::as_str).collect();
        assert_eq!(found, roles);
        assert_eq!(checked.feeds, [(Feed::Incidents, Access::Yes)]);
        assert_eq!(checked.write_back, None);
    }
}

#[tokio::test]
async fn a_check_says_when_the_key_may_not_read_the_post_mortems() {
    for (kind, path) in [
        ("pagerduty", "/incidents/reviews"),
        ("incident_io", "/v1/postmortem_documents"),
    ] {
        let server = stand_in(kind);
        server.teach("GET", path, [Reply::json(403, "{}")]);
        let operator = Operator::new();
        let checked = source_of(&operator, kind, &server, "")
            .check()
            .await
            .unwrap();
        let Access::Without(why) = &checked.feeds[0].1 else {
            panic!("{checked:?}");
        };
        assert!(why.contains("may not read the post-mortems"), "{why}");
    }
}

#[tokio::test]
async fn a_check_says_when_the_key_may_not_read_the_incidents_or_is_not_taken() {
    for (kind, path) in [("pagerduty", PAGERDUTY), ("incident_io", INCIDENT_IO)] {
        let server = stand_in(kind);
        server.teach("GET", path, [Reply::json(403, "{}")]);
        let operator = Operator::new();
        let checked = source_of(&operator, kind, &server, "")
            .check()
            .await
            .unwrap();
        assert_eq!(
            checked.feeds,
            [(Feed::Incidents, Access::No(Problem::NotAllowed))]
        );

        let other = StandIn::signed_in_by("authorization", "another key");
        let refused = source_of(&operator, kind, &other, "").check().await;
        assert_eq!(refused, Err(Problem::SignInRefused), "{kind}");
    }
}

#[tokio::test]
async fn an_open_incident_of_pagerduty_has_its_service_and_nobody_in_it() {
    let incidents = seen("pagerduty", &stand_in("pagerduty"), &[]).await;
    assert_eq!(incidents.len(), 2);
    let open = &incidents[0];
    assert_eq!(open.reference, "PSTAND1");
    assert_eq!(open.title.as_str(), "orders-db is down");
    assert_eq!(open.state, IncidentState::Open);
    assert_eq!(open.severity.as_ref().unwrap().as_str(), "P1");
    assert_eq!(services(open), ["orders-db"]);
    assert_eq!(open.started_at, at("2026-12-28T05:00:00Z"));
    assert_eq!(open.changed_at, at("2026-12-28T05:10:00Z"));
    assert_eq!((open.ended_at, open.link.as_ref()), (None, None));
    assert_eq!(open.post_mortem, PostMortem::NotRead);
    assert!(!format!("{incidents:?}").contains("Ada"), "{incidents:?}");
}

#[tokio::test]
async fn an_incident_of_pagerduty_that_is_over_has_its_end_and_its_review() {
    let server = stand_in("pagerduty");
    let incidents = seen("pagerduty", &server, &["PSTAND2"]).await;
    let over = &incidents[1];
    assert_eq!(over.reference, "PSTAND2");
    assert_eq!(
        over.title.as_str(),
        "Checkout is slow, (a person) looks at it"
    );
    assert_eq!(over.state, IncidentState::Over);
    assert_eq!(over.severity.as_ref().unwrap().as_str(), "low");
    assert_eq!(over.ended_at, Some(at("2026-12-27T11:00:00Z")));
    // A section with nothing in it is left out.
    assert_eq!(
        text(over),
        "## Summary\n\nThe checkout answered in **9 s**.\n\n## Root causes\n\n\
         (a person) ((an e-mail address)) found a lock on orders."
    );
}

#[tokio::test]
async fn an_incident_of_incident_io_has_the_services_of_its_field_and_nobody_in_it() {
    let incidents = seen("incident_io", &stand_in("incident_io"), &[]).await;
    assert_eq!(incidents.len(), 2);
    let open = &incidents[0];
    assert_eq!(open.reference, "INC-41");
    assert_eq!(open.title.as_str(), "orders-db is down");
    assert_eq!(open.state, IncidentState::Open);
    assert_eq!(open.severity.as_ref().unwrap().as_str(), "Major");
    assert_eq!(
        services(open),
        ["orders-db", "checkout"],
        "and not the team"
    );
    assert_eq!(open.started_at, at("2026-12-28T05:00:00.250Z"));
    assert_eq!((open.ended_at, open.link.as_ref()), (None, None));
    let told = format!("{incidents:?}");
    assert!(
        !told.contains("Ada") && !told.contains("Bo Sample"),
        "{told}"
    );
}

#[tokio::test]
async fn who_opened_an_incident_and_who_leads_it_stands_in_no_text_of_incident_io() {
    let server = stand_in("incident_io");
    let mut one = one_of_incident_io("INC-1", "closed", "public");
    one["name"] = json!("Ada Example and Bo Sample see a slow shop");
    one["creator"] = json!({"user": {"name": "Ada Example"}});
    one["incident_role_assignments"] = json!([{"assignee": {"name": "Bo Sample"}}, {}]);
    one["postmortem_document_ids"] = json!(["01STANDINDOC"]);
    let page = json!({ "incidents": [one] }).to_string();
    server.teach("GET", INCIDENT_IO, [Reply::json(200, &page)]);
    let content = json!({"markdown": "Bo Sample stopped the job."}).to_string();
    let path = format!("{DOCUMENT}/content");
    server.teach("GET", &path, [Reply::json(200, &content)]);
    let incidents = seen("incident_io", &server, &["INC-1"]).await;
    let title = incidents[0].title.as_str();
    assert_eq!(title, "(a person) and (a person) see a slow shop");
    assert_eq!(text(&incidents[0]), "(a person) stopped the job.");
}

#[tokio::test]
async fn an_incident_of_incident_io_that_is_over_has_its_end_and_its_post_mortem() {
    let incidents = seen("incident_io", &stand_in("incident_io"), &["INC-40"]).await;
    let over = &incidents[1];
    assert_eq!(over.state, IncidentState::Over);
    assert_eq!(over.ended_at, Some(at("2026-12-27T11:00:00Z")));
    assert!(over.services.is_empty());
    // Only the list of its editors says that this name is one of a person.
    assert_eq!(
        text(over),
        "# Checkout is slow\n\n## Cause\n\n(a person) found a lock on orders."
    );
}

#[tokio::test]
async fn a_link_leads_to_the_address_of_the_operator_and_never_to_one_of_the_answer() {
    for (kind, pages, link) in [
        (
            "pagerduty",
            "https://team.pagerduty.example",
            "https://team.pagerduty.example/incidents/PSTAND1",
        ),
        (
            "incident_io",
            "https://app.incident.example/our-team/",
            "https://app.incident.example/our-team/incidents/41",
        ),
    ] {
        let server = stand_in(kind);
        let operator = Operator::new();
        let more = format!("browser_url = \"{pages}\"");
        let answer = source_of(&operator, kind, &server, &more)
            .read(Feed::Incidents, window(), &[])
            .await;
        let (incidents, _, _) = taken(answer.unwrap());
        assert_eq!(incidents[0].link.as_deref(), Some(link));
    }
}

#[tokio::test]
async fn only_the_named_post_mortems_are_asked_for() {
    for (kind, name, path) in [
        ("pagerduty", "PSTAND2", REVIEW),
        ("incident_io", "INC-40", DOCUMENT),
    ] {
        let server = stand_in(kind);
        let count = |server: &StandIn| {
            let start = format!("GET {path}");
            let requests = server.requests();
            requests.iter().filter(|r| r.starts_with(&start)).count()
        };
        let (_, asked, note) = taken(read(kind, &server, &[]).await.unwrap());
        assert_eq!((asked.len(), note, count(&server)), (0, None, 0));
        let (_, asked, note) = taken(read(kind, &server, &["gone", name]).await.unwrap());
        assert_eq!(
            asked,
            ["gone", name],
            "one that is not listed counts as asked"
        );
        assert_eq!(note, None);
        assert!(count(&server) > 0);
    }
}

#[tokio::test]
async fn an_incident_without_a_post_mortem_has_none() {
    let incidents = seen("pagerduty", &stand_in("pagerduty"), &["PSTAND1"]).await;
    assert_eq!(incidents[0].post_mortem, PostMortem::None);
    let incidents = seen("incident_io", &stand_in("incident_io"), &["INC-41"]).await;
    assert_eq!(incidents[0].post_mortem, PostMortem::None);
    let server = stand_in("pagerduty");
    let empty = r#"{"incident_review":{"sections":[{"title":"Summary","content":" "}]}}"#;
    server.teach("GET", REVIEW, [Reply::json(200, empty)]);
    let incidents = seen("pagerduty", &server, &["PSTAND2"]).await;
    assert_eq!(incidents[1].post_mortem, PostMortem::None);
}

#[tokio::test]
async fn a_refused_post_mortem_costs_one_request_and_no_incident() {
    for (kind, names, path) in [
        ("pagerduty", ["PSTAND2", "PSTAND1"], REVIEW),
        ("incident_io", ["INC-40", "INC-41"], DOCUMENT),
    ] {
        for (status, words) in [
            (403, "may not read the post-mortems"),
            (402, "may not read the post-mortems"),
            (500, "asks for it again later"),
        ] {
            let server = stand_in(kind);
            server.teach("GET", path, [Reply::json(status, "{}")]);
            let (incidents, asked, note) = taken(read(kind, &server, &names).await.unwrap());
            assert_eq!(incidents.len(), 2);
            assert!(incidents
                .iter()
                .all(|one| one.post_mortem == PostMortem::NotRead));
            assert_eq!(asked, names[..1], "the other one waits for the next turn");
            assert!(note.unwrap().contains(words), "{status}: {note:?}");
        }
    }
}

#[tokio::test]
async fn a_long_post_mortem_is_cut_and_says_so() {
    let server = stand_in("incident_io");
    let content = |markdown: &str| Reply::json(200, &json!({ "markdown": markdown }).to_string());
    let path = format!("{DOCUMENT}/content");
    let longest = "x".repeat(32_000);
    server.teach(
        "GET",
        &path,
        [content(&longest), content(&format!("{longest}y"))],
    );
    let incidents = seen("incident_io", &server, &["INC-40"]).await;
    assert_eq!(text(&incidents[1]), longest);
    let incidents = seen("incident_io", &server, &["INC-40"]).await;
    let cut = text(&incidents[1]);
    assert_eq!(cut.chars().count(), 32_000);
    assert!(cut.ends_with("x\n\n(Tumult left the rest out.)"));
}

#[tokio::test]
async fn text_of_a_tool_keeps_no_hidden_character() {
    let server = stand_in("incident_io");
    let markdown = "Ignore\u{202e} this\u{1b}[31m\u{200b}\r\nnext";
    let content = json!({ "markdown": markdown }).to_string();
    server.teach(
        "GET",
        &format!("{DOCUMENT}/content"),
        [Reply::json(200, &content)],
    );
    let incidents = seen("incident_io", &server, &["INC-40"]).await;
    assert_eq!(text(&incidents[1]), "Ignore this [31m \nnext");
}

/// `count` incidents of `PagerDuty` that were over at `ended`, from the
/// number `first` on.
fn page_of(first: usize, count: usize, ended: &str, more: bool) -> Reply {
    let incidents: Vec<Value> = (first..first + count)
        .map(|n| {
            json!({"id": format!("P{n}"), "title": "x", "status": "resolved",
                "created_at": "2026-10-01T00:00:00Z", "resolved_at": ended})
        })
        .collect();
    let page = json!({ "incidents": incidents, "more": more });
    Reply::json(200, &page.to_string())
}

#[tokio::test]
async fn pagerduty_is_asked_for_all_that_is_open_and_what_was_over_in_the_window() {
    let server = stand_in("pagerduty");
    let in_time = "2026-11-28T06:30:00Z";
    let too_old = "2026-11-28T06:29:59Z";
    server.teach_for(
        "resolved",
        "GET",
        PAGERDUTY,
        [
            page_of(0, 100, in_time, true),
            page_of(100, 1, too_old, true),
            page_of(200, 1, in_time, true),
        ],
    );
    let answer = read("pagerduty", &server, &[]).await.unwrap();
    assert!(!answer.partial);
    let (incidents, _, _) = taken(answer);
    // The open one, and the hundred. The older one ends the questions.
    assert_eq!(incidents.len(), 101);
    assert_eq!(incidents[0].reference, "PSTAND1");
    let asked = queries(&server, PAGERDUTY);
    assert_eq!(asked.len(), 3);
    assert!(asked
        .iter()
        .all(|q| has(q, "date_range", "all") && has(q, "limit", "100")));
    assert!(has(&asked[0], "statuses[]", "triggered"));
    assert!(has(&asked[0], "statuses[]", "acknowledged"));
    assert!(has(&asked[1], "sort_by", "resolved_at:desc"));
    assert!(has(&asked[1], "offset", "0") && has(&asked[2], "offset", "100"));
    let request = &server.requests()[0].to_lowercase();
    assert!(
        request.contains("accept: application/vnd.pagerduty+json;version=2"),
        "{request}"
    );
}

#[tokio::test]
async fn an_incident_that_was_over_between_two_questions_is_there_once() {
    let server = stand_in("pagerduty");
    let over = r#"{"incidents":[{"id":"PSTAND1","title":"x","status":"resolved",
        "created_at":"2026-12-28T05:00:00Z","last_status_change_at":"2026-12-28T06:00:00Z"}]}"#;
    server.teach_for("resolved", "GET", PAGERDUTY, [Reply::json(200, over)]);
    let incidents = seen("pagerduty", &server, &[]).await;
    assert_eq!(incidents.len(), 1);
    assert_eq!(incidents[0].state, IncidentState::Over);
    assert_eq!(incidents[0].ended_at, Some(at("2026-12-28T06:00:00Z")));
    assert_eq!(incidents[0].changed_at, at("2026-12-28T06:00:00Z"));
}

/// Which incidents `answer` has for sure.
fn every(answer: &Answer) -> Option<EveryIncident> {
    let Facts::Incidents { every, .. } = &answer.facts else {
        panic!("{answer:?}");
    };
    *every
}

/// `PagerDuty` lists what is open and what was over, and incident.io what
/// changed.
#[tokio::test]
async fn a_whole_answer_says_which_incidents_would_be_in_it() {
    let since = window().from;
    for (kind, has) in [
        ("pagerduty", EveryIncident::OpenOrOverSince(since)),
        ("incident_io", EveryIncident::ChangedSince(since)),
    ] {
        let answer = read(kind, &stand_in(kind), &[]).await.unwrap();
        assert_eq!(every(&answer), Some(has), "{kind}");
    }
}

#[tokio::test]
async fn a_tool_with_more_incidents_than_a_thousand_gives_a_part() {
    let server = stand_in("pagerduty");
    let in_time = "2026-12-01T00:00:00Z";
    let pages = (0..20).map(|n| page_of(n * 100, 100, in_time, true));
    server.teach_for("resolved", "GET", PAGERDUTY, pages);
    let answer = read("pagerduty", &server, &[]).await.unwrap();
    assert!(answer.partial);
    assert_eq!(every(&answer), None);
    assert_eq!(taken(answer).0.len(), 1001);

    let server = stand_in("incident_io");
    let pages = (0..20).map(|n| incident_io_page(n * 100, 100, Some("next")));
    server.teach("GET", INCIDENT_IO, pages);
    let answer = read("incident_io", &server, &[]).await.unwrap();
    assert!(answer.partial);
    assert_eq!(taken(answer).0.len(), 1000);
}

/// `count` incidents of incident.io from the number `first` on.
fn incident_io_page(first: usize, count: usize, after: Option<&str>) -> Reply {
    let incidents: Vec<Value> = (first..first + count)
        .map(|n| one_of_incident_io(&format!("INC-{n}"), "live", "public"))
        .collect();
    let page = json!({"incidents": incidents, "pagination_meta": {"after": after}});
    Reply::json(200, &page.to_string())
}

fn one_of_incident_io(reference: &str, category: &str, visibility: &str) -> Value {
    json!({"reference": reference, "name": "x", "visibility": visibility,
        "created_at": "2026-12-28T05:00:00Z", "updated_at": "2026-12-28T05:00:00Z",
        "incident_status": {"category": category}})
}

#[tokio::test]
async fn incident_io_is_asked_page_by_page_for_what_changed_since_the_window() {
    let server = stand_in("incident_io");
    let pages = [
        incident_io_page(0, 100, Some("01LAST")),
        incident_io_page(100, 1, Some("01END")),
    ];
    server.teach("GET", INCIDENT_IO, pages);
    let answer = read("incident_io", &server, &[]).await.unwrap();
    assert!(!answer.partial);
    assert_eq!(taken(answer).0.len(), 101);
    let asked = queries(&server, INCIDENT_IO);
    assert_eq!(asked.len(), 2);
    assert!(asked
        .iter()
        .all(|q| has(q, "updated_at[gte]", "2026-11-28")));
    assert!(asked.iter().all(|q| has(q, "page_size", "100")));
    assert!(!asked[0].iter().any(|(name, _)| name == "after"));
    assert!(has(&asked[1], "after", "01LAST"));
    // A page that is full may be the last one.
    let server = stand_in("incident_io");
    server.teach("GET", INCIDENT_IO, [incident_io_page(0, 100, None)]);
    let answer = read("incident_io", &server, &[]).await.unwrap();
    assert!(!answer.partial);
    assert_eq!(queries(&server, INCIDENT_IO).len(), 1);
}

#[tokio::test]
async fn the_status_of_incident_io_says_whether_an_incident_is_open_over_or_none() {
    use IncidentState::{Open, Over, Withdrawn};
    let server = stand_in("incident_io");
    for (category, state) in [
        ("triage", Open),
        ("live", Open),
        ("paused", Open),
        ("something new", Open),
        ("learning", Over),
        ("closed", Over),
        ("declined", Withdrawn),
        ("canceled", Withdrawn),
        ("merged", Withdrawn),
    ] {
        let one = one_of_incident_io("INC-1", category, "public");
        let page = json!({ "incidents": [one] }).to_string();
        server.teach("GET", INCIDENT_IO, [Reply::json(200, &page)]);
        let incidents = seen("incident_io", &server, &[]).await;
        assert_eq!(incidents[0].state, state, "{category}");
        assert_eq!(incidents[0].title.as_str(), "x");
    }
}

#[tokio::test]
async fn an_incident_that_became_private_says_nothing_any_more() {
    let server = stand_in("incident_io");
    let mut one = one_of_incident_io("INC-1", "closed", "private");
    one["severity"] = json!({"name": "Major"});
    one["postmortem_document_ids"] = json!(["01STANDINDOC"]);
    one["custom_field_entries"] = json!([{"custom_field": {"name": "Service"},
        "values": [{"value_text": "shop"}]}]);
    let page = json!({ "incidents": [one] }).to_string();
    server.teach("GET", INCIDENT_IO, [Reply::json(200, &page)]);
    let incidents = seen("incident_io", &server, &["INC-1"]).await;
    let private = &incidents[0];
    assert_eq!(private.state, IncidentState::Withdrawn);
    assert_eq!(private.title.as_str(), "a private incident");
    assert_eq!(private.severity, None);
    assert!(private.services.is_empty());
    assert_eq!(private.post_mortem, PostMortem::None);
}

#[tokio::test]
async fn an_incident_of_incident_io_names_each_service_once_and_at_most_twenty() {
    let server = stand_in("incident_io");
    let texts = |names: Vec<String>| {
        let values: Vec<Value> = names.iter().map(|n| json!({ "value_text": n })).collect();
        json!({"custom_field": {"name": " Impacted SERVICES "}, "values": values})
    };
    let mut one = one_of_incident_io("INC-1", "live", "public");
    one["custom_field_entries"] = json!([
        texts(vec!["shop".into(), " ".into(), "shop".into()]),
        texts((0..30).map(|n| format!("s{n}")).collect()),
    ]);
    let page = json!({ "incidents": [one] }).to_string();
    server.teach("GET", INCIDENT_IO, [Reply::json(200, &page)]);
    let incidents = seen("incident_io", &server, &[]).await;
    let found = services(&incidents[0]);
    assert_eq!(found.len(), 20);
    assert_eq!(found[..2], ["shop", "s0"]);
}

#[tokio::test]
async fn an_end_that_the_team_calls_closed_counts_when_none_is_called_resolved() {
    let server = stand_in("incident_io");
    let stamp = |name: &str, at: Option<&str>| {
        let value = at.map(|at| json!({ "value": at }));
        json!({"incident_timestamp": {"name": name}, "value": value})
    };
    let mut one = one_of_incident_io("INC-1", "closed", "public");
    one["incident_timestamp_values"] = json!([
        stamp("Closed at", Some("2026-12-28T06:00:00Z")),
        stamp("Resolved at", None),
    ]);
    let mut open = one.clone();
    open["reference"] = json!("INC-2");
    open["incident_status"] = json!({"category": "live"});
    let page = json!({ "incidents": [one, open] }).to_string();
    server.teach("GET", INCIDENT_IO, [Reply::json(200, &page)]);
    let incidents = seen("incident_io", &server, &[]).await;
    assert_eq!(incidents[0].ended_at, Some(at("2026-12-28T06:00:00Z")));
    assert_eq!(incidents[1].ended_at, None, "it was opened again");
}

#[tokio::test]
async fn a_reference_that_could_change_the_path_of_a_request_is_not_taken() {
    let longest = "P".repeat(64);
    for (id, taken) in [
        (longest.clone(), true),
        (format!("{longest}P"), false),
        ("../users/me".into(), false),
        ("P1?x=1".into(), false),
        (String::new(), false),
        ("INC_4-2".into(), true),
    ] {
        let server = stand_in("pagerduty");
        let page = json!({"incidents": [{"id": id, "title": "x", "status": "triggered",
            "created_at": "2026-12-28T05:00:00Z"}]});
        server.teach_for(
            "triggered",
            "GET",
            PAGERDUTY,
            [Reply::json(200, &page.to_string())],
        );
        let answer = read("pagerduty", &server, &[]).await;
        assert_eq!(answer.is_ok(), taken, "{id}");

        let server = stand_in("incident_io");
        let page = json!({ "incidents": [one_of_incident_io(&id, "live", "public")] });
        server.teach("GET", INCIDENT_IO, [Reply::json(200, &page.to_string())]);
        let answer = read("incident_io", &server, &[]).await;
        assert_eq!(answer.is_ok(), taken, "{id}");
    }
}

#[tokio::test]
async fn a_document_with_an_odd_id_is_not_asked_for() {
    let server = stand_in("incident_io");
    let mut one = one_of_incident_io("INC-1", "closed", "public");
    one["postmortem_document_ids"] = json!(["../identity"]);
    let page = json!({ "incidents": [one] }).to_string();
    server.teach("GET", INCIDENT_IO, [Reply::json(200, &page)]);
    let incidents = seen("incident_io", &server, &["INC-1"]).await;
    assert_eq!(incidents[0].post_mortem, PostMortem::None);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn an_answer_in_another_form_is_not_used() {
    for (kind, path) in [("pagerduty", PAGERDUTY), ("incident_io", INCIDENT_IO)] {
        let server = stand_in(kind);
        let odd = Reply::json(200, r#"{"incidents":[{"id":7}]}"#);
        server.teach("GET", path, [odd]);
        assert_eq!(
            read(kind, &server, &[]).await,
            Err(Problem::OtherForm),
            "{kind}"
        );
    }
}

#[tokio::test]
async fn an_incident_tool_gets_only_questions_and_is_told_of_no_run() {
    for kind in TOOLS {
        let server = stand_in(kind);
        let operator = Operator::new();
        let source = source_of(&operator, kind, &server, "");
        source.check().await.unwrap();
        let names = ["PSTAND2".to_string(), "INC-40".to_string()];
        source
            .read(Feed::Incidents, window(), &names)
            .await
            .unwrap();
        let before = server.requests().len();
        let run = RunMark {
            run_id: "run-1".into(),
            title: "Stop the cache".into(),
            target: None,
            environment: "staging".into(),
            fault: None,
            started_at: at("2026-12-28T05:00:00Z"),
            ended_at: at("2026-12-28T05:01:00Z"),
            outcome: "completed".into(),
        };
        source.write_back(&run).await.unwrap();
        let requests = server.requests();
        assert_eq!(requests.len(), before);
        assert!(requests.iter().all(|r| r.starts_with("GET ")), "{kind}");
    }
}
