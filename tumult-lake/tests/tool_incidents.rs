//! The incidents that a connector reads from an incident tool, on a real
//! lake in a temp dir: one row for each, changed when the tool changes it,
//! in the tables of the imported incidents and in no score of DORA.

#![cfg(feature = "duckdb")]

use serde_json::{json, Value};
use tumult_core::compliance::incidents::{parse, LinkKind, SourceFormat};
use tumult_lake::caller_sql::PRIVATE_TABLES;
use tumult_lake::{
    connector_of, tool_owner, CauseChange, ConnectorFeed, EveryIncident, IncidentCause,
    IncidentImport, IncidentLink, IncidentOnService, IncidentSource, IncidentStatus, LinkChange,
    OutsideFacts, OutsideRead, PostMortem, SpanRow, Store, StoredToolIncident, ToolIncident,
    Writer, INCIDENTS_BY_SERVICE_WINDOW, INCIDENTS_OF_A_SERVICE,
};

const SECOND_NS: i64 = 1_000_000_000;
const MINUTE_NS: i64 = 60 * SECOND_NS;
const HOUR_NS: i64 = 60 * MINUTE_NS;
const DAY_NS: i64 = 24 * HOUR_NS;
/// 2026-11-18T00:00:00Z.
const T0: i64 = 1_794_960_000 * SECOND_NS;
const LEI: &str = "529900T8BM49AURSDO55";
const OWNER: &str = "tool:pager";

struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
}

fn lake() -> Lake {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    Lake { _dir: dir, store }
}

impl Lake {
    fn writer(&self) -> Writer {
        self.store.writer().unwrap()
    }

    fn reader(&self) -> tumult_lake::Reader {
        self.store.read_only().unwrap()
    }

    /// What a read of the connector `pager` at `at_ns` brings.
    fn read(&self, at_ns: i64, seen: &[ToolIncident]) {
        self.read_as("pager", "staging", at_ns, seen, &[]);
    }

    fn read_as(
        &self,
        connector: &str,
        environment: &str,
        at_ns: i64,
        seen: &[ToolIncident],
        asked: &[&str],
    ) {
        self.read_each_of(connector, environment, at_ns, seen, None, asked);
    }

    /// [`Lake::read_as`], where `seen` has each incident of `every`.
    fn read_each_of(
        &self,
        connector: &str,
        environment: &str,
        at_ns: i64,
        seen: &[ToolIncident],
        every: Option<EveryIncident>,
        asked: &[&str],
    ) {
        let feed = ConnectorFeed {
            connector: connector.into(),
            environment: environment.into(),
            feed: "incidents".into(),
            last_try_ns: at_ns,
            ..ConnectorFeed::default()
        };
        let facts = OutsideFacts::Incidents {
            source: IncidentSource::PagerDuty,
            seen: seen.to_vec(),
            every,
            asked: asked.iter().map(ToString::to_string).collect(),
        };
        let read = OutsideRead {
            seen_ns: at_ns,
            asked_ns: at_ns,
            facts,
        };
        self.writer().keep_outside(&feed, Some(&read)).unwrap();
    }

    fn rows(&self, table: &str) -> Vec<Value> {
        let sql = format!("SELECT * FROM {table} ORDER BY ALL");
        self.reader().query_json_rows(&sql).unwrap()
    }

    fn one(&self, reference: &str) -> StoredToolIncident {
        let found = self.reader().tool_incident(OWNER, reference).unwrap();
        found.unwrap_or_else(|| panic!("no incident {reference}"))
    }

    /// The services that `reference` is linked to.
    fn services(&self, reference: &str) -> Vec<String> {
        let links = self.reader().incident_links(OWNER).unwrap();
        let mut services: Vec<String> = links
            .into_iter()
            .filter(|link| link.reference == reference && link.kind == LinkKind::Service)
            .map(|link| link.target)
            .collect();
        services.sort();
        services
    }

    fn by_service(&self) -> Vec<IncidentOnService> {
        self.reader().incidents_by_service(&[], None).unwrap()
    }

    /// The references that lead to a test.
    fn leading(&self) -> Vec<String> {
        let found = self.by_service().into_iter();
        found.map(|one| one.reference).collect()
    }
}

/// An open incident of the shop that started at `started_at_ns`.
fn open(reference: &str, started_at_ns: i64) -> ToolIncident {
    ToolIncident {
        reference: reference.into(),
        title: "Shop is down".into(),
        status: IncidentStatus::Open,
        severity: Some("P1".into()),
        link: Some(format!("https://team.pager.example/incidents/{reference}")),
        services: vec!["shop".into()],
        started_at_ns,
        ended_at_ns: None,
        changed_at_ns: started_at_ns,
        post_mortem: PostMortem::NotRead,
    }
}

/// The same incident, over an hour after its start.
fn over(reference: &str, started_at_ns: i64) -> ToolIncident {
    ToolIncident {
        status: IncidentStatus::Over,
        ended_at_ns: Some(started_at_ns + HOUR_NS),
        changed_at_ns: started_at_ns + HOUR_NS,
        ..open(reference, started_at_ns)
    }
}

fn link(reference: &str, kind: LinkKind, target: &str) -> IncidentLink {
    IncidentLink {
        reference: reference.into(),
        kind,
        target: target.into(),
        added_by: "ada".into(),
        added_at_ns: T0,
        import_id: None,
    }
}

#[test]
fn the_owner_of_the_incidents_of_a_connector_is_no_lei() {
    assert_eq!(tool_owner("pager"), OWNER);
    assert_eq!(connector_of(OWNER), Some("pager"));
    assert_eq!(connector_of(LEI), None);
}

#[test]
fn an_incident_of_a_tool_is_in_the_tables_of_the_incidents_with_its_source() {
    let lake = lake();
    lake.read(T0 + MINUTE_NS, &[open("P1", T0 + 5)]);

    assert_eq!(
        lake.one("P1"),
        StoredToolIncident {
            owner: OWNER.into(),
            connector: "pager".into(),
            reference: "P1".into(),
            source: IncidentSource::PagerDuty,
            environment: "staging".into(),
            title: Some("Shop is down".into()),
            post_mortem: None,
            status: IncidentStatus::Open,
            severity: Some("P1".into()),
            link: Some("https://team.pager.example/incidents/P1".into()),
            started_at_ns: T0 + 5,
            ended_at_ns: None,
            changed_at_ns: T0 + 5,
            first_seen_ns: T0 + MINUTE_NS,
        }
    );
    let versions = lake.rows("incident_versions");
    assert_eq!(versions.len(), 1);
    let version = &versions[0];
    assert_eq!(version["lei"], OWNER);
    assert_eq!(version["source"], "pagerduty");
    assert_eq!(version["stage"], "none");
    assert_eq!(version["authority_ref"], Value::Null);
    let fields: Value = serde_json::from_str(version["fields_json"].as_str().unwrap()).unwrap();
    // The text is not there, nor the fields that say how grave it is for an
    // authority.
    assert_eq!(fields, json!({"2.1": "P1", "2.2": "2026-11-18T00:00:00Z"}));
    let imports = lake.rows("incident_imports");
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0]["import_id"], version["import_id"]);
    assert_eq!(imports[0]["source_format"], "pagerduty");
    assert_eq!(imports[0]["imported_by"], "connector pager");
    assert_eq!(imports[0]["incident_count"], 1);
    assert_eq!(imports[0]["period_from"], "2026-11-18");
    let links = lake.reader().incident_links(OWNER).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].kind, LinkKind::Service);
    assert_eq!(links[0].target, "shop");
    assert_eq!(links[0].added_by, "connector pager");
}

#[test]
fn an_incident_of_incident_io_keeps_the_name_of_its_tool() {
    assert_eq!(IncidentSource::IncidentIo.as_str(), "incident_io");
    for source in [IncidentSource::PagerDuty, IncidentSource::IncidentIo] {
        assert_eq!(json!(source), source.as_str());
    }
}

#[test]
fn the_same_read_twice_leaves_the_lake_as_it_was() {
    let lake = lake();
    let seen = [open("P1", T0), over("P2", T0 + 5)];
    lake.read(T0 + 10, &seen);
    let tables = ["incident_versions", "incident_imports", "incident_links"];
    let before = tables.map(|table| lake.rows(table));
    assert_eq!(before[0].len(), 2);

    lake.read(T0 + 20, &seen);

    assert_eq!(tables.map(|table| lake.rows(table)), before);
}

#[test]
fn an_update_changes_the_incident_that_is_there() {
    let lake = lake();
    lake.read(T0 + 10, &[open("P1", T0)]);
    let renamed = ToolIncident {
        title: "Shop lost its database".into(),
        ..over("P1", T0)
    };

    lake.read(T0 + 2 * HOUR_NS, &[renamed]);

    assert_eq!(lake.rows("incident_versions").len(), 1);
    let now = lake.one("P1");
    assert_eq!(now.title.as_deref(), Some("Shop lost its database"));
    assert_eq!(now.status, IncidentStatus::Over);
    assert_eq!(now.ended_at_ns, Some(T0 + HOUR_NS));
    assert_eq!(now.changed_at_ns, T0 + HOUR_NS);
    assert_eq!(now.first_seen_ns, T0 + 10, "when Tumult first saw it stays");
    // A tool can open an incident again: the row goes back.
    lake.read(T0 + 3 * HOUR_NS, &[open("P1", T0)]);
    assert_eq!(lake.one("P1").status, IncidentStatus::Open);
    assert_eq!(lake.rows("incident_versions").len(), 1);
    assert_eq!(lake.rows("incident_imports").len(), 3);
}

#[test]
fn an_incident_follows_its_connector_to_another_environment() {
    let lake = lake();
    lake.read(T0 + 10, &[open("P1", T0)]);
    lake.read_as("pager", "production", T0 + 20, &[open("P1", T0)], &[]);
    assert_eq!(lake.one("P1").environment, "production");
}

#[test]
fn two_connectors_with_an_incident_of_the_same_name_keep_one_each() {
    let lake = lake();
    lake.read(T0 + 10, &[open("P1", T0)]);
    lake.read_as("other", "staging", T0 + 10, &[open("P1", T0)], &[]);
    let found = lake.reader().tool_incidents(10).unwrap();
    let owners: Vec<&str> = found.iter().map(|one| one.connector.as_str()).collect();
    assert_eq!(owners, ["other", "pager"]);
}

#[test]
fn the_incidents_come_newest_first_and_no_more_than_asked_for() {
    let lake = lake();
    let seen: Vec<ToolIncident> = (0..4).map(|n| open(&format!("P{n}"), T0 + n)).collect();
    lake.read(T0 + 10, &seen);
    let found = lake.reader().tool_incidents(3).unwrap();
    let references: Vec<&str> = found.iter().map(|one| one.reference.as_str()).collect();
    assert_eq!(references, ["P3", "P2", "P1"]);
    assert_eq!(lake.reader().tool_incident(OWNER, "P9").unwrap(), None);
}

#[test]
fn a_link_that_a_person_made_or_removed_stays_as_the_person_left_it() {
    let lake = lake();
    lake.read(T0 + 10, &[open("P1", T0)]);
    let writer = lake.writer();
    for link in [
        link("P1", LinkKind::Service, "orders-db"),
        link("P1", LinkKind::Test, "Stop the shop"),
    ] {
        let change = writer.add_incident_link(OWNER, &link).unwrap();
        assert_eq!(change, LinkChange::Changed);
    }
    let removed = writer.remove_incident_link(OWNER, "P1", LinkKind::Service, "shop");
    assert_eq!(removed.unwrap(), LinkChange::Changed);
    drop(writer);

    // The tool changes the incident, and names the same service.
    lake.read(T0 + 20, &[over("P1", T0)]);
    assert_eq!(lake.services("P1"), ["orders-db"]);

    // It now names another service, and one the person linked before.
    let moved = ToolIncident {
        services: vec!["mail".into(), "orders-db".into()],
        ..over("P1", T0)
    };
    lake.read(T0 + 30, &[moved]);
    assert_eq!(lake.services("P1"), ["mail", "orders-db"]);

    // It names none any more: the link of the person stays.
    let none = ToolIncident {
        services: Vec::new(),
        ..over("P1", T0)
    };
    lake.read(T0 + 40, &[none]);
    assert_eq!(lake.services("P1"), ["orders-db"]);
    let links = lake.reader().incident_links(OWNER).unwrap();
    assert!(links.iter().all(|link| link.added_by == "ada"), "{links:?}");
    assert_eq!(links.len(), 2);
}

#[test]
fn a_post_mortem_stays_until_the_tool_has_another_one() {
    let lake = lake();
    let with = |post_mortem| ToolIncident {
        post_mortem,
        ..over("P1", T0)
    };
    let text = |lake: &Lake| lake.one("P1").post_mortem;
    lake.read(T0 + 10, &[over("P1", T0)]);
    assert_eq!(text(&lake), None);

    lake.read(
        T0 + 20,
        &[with(PostMortem::Text("## Cause\nA lock.".into()))],
    );
    assert_eq!(text(&lake).as_deref(), Some("## Cause\nA lock."));
    let row = &lake.rows("incident_versions")[0];
    let fields: Value = serde_json::from_str(row["fields_json"].as_str().unwrap()).unwrap();
    assert_eq!(fields["4.5"], Value::Null);
    assert_eq!(fields["4.8"], "2026-11-18T01:00:00Z");

    // A read that did not ask for it says nothing of it.
    lake.read(T0 + 30, &[with(PostMortem::NotRead)]);
    assert_eq!(text(&lake).as_deref(), Some("## Cause\nA lock."));
    lake.read(T0 + 40, &[with(PostMortem::Text("A lock.".into()))]);
    assert_eq!(text(&lake).as_deref(), Some("A lock."));
    lake.read(T0 + 50, &[with(PostMortem::None)]);
    assert_eq!(text(&lake), None);
}

/// Each table and view of the lake that holds one of `words`.
fn tables_with(lake: &Lake, words: &[&str]) -> Vec<String> {
    let sql = "SELECT table_name AS name FROM information_schema.tables ORDER BY 1";
    let tables = lake.reader().query_json_rows(sql).unwrap();
    let names = tables.iter().map(|row| row["name"].as_str().unwrap());
    names
        .filter(|name| {
            let rows = json!(lake.rows(name)).to_string();
            words.iter().any(|word| rows.contains(word))
        })
        .map(ToOwned::to_owned)
        .collect()
}

const CAUSE: &str = "A lock on the orders of Kim.";

fn with_text(reference: &str) -> ToolIncident {
    ToolIncident {
        post_mortem: PostMortem::Text(CAUSE.into()),
        ..over(reference, T0)
    }
}

#[test]
fn the_text_of_an_incident_is_in_no_table_that_sql_of_a_caller_may_read() {
    let lake = lake();
    lake.read(T0 + 10, &[with_text("P1")]);

    let found = tables_with(&lake, &["Shop is down", CAUSE]);

    assert_eq!(found, ["incident_texts"]);
    assert!(PRIVATE_TABLES.contains(&"incident_texts"));
    // What anybody may read does not tell a text by its digest either.
    let public = |lake: &Lake| {
        ["incident_versions", "incident_imports", "incident_links"].map(|table| lake.rows(table))
    };
    let other = self::lake();
    let renamed = ToolIncident {
        title: "Mail is slow".into(),
        post_mortem: PostMortem::Text("Another one.".into()),
        ..with_text("P1")
    };
    other.read(T0 + 10, &[renamed]);
    assert_eq!(public(&other), public(&lake));
}

#[test]
fn an_incident_that_its_tool_took_back_leaves_no_text_in_the_lake() {
    let lake = lake();
    lake.read(T0 + 10, &[with_text("P1"), with_text("P2")]);
    let back = ToolIncident {
        status: IncidentStatus::Withdrawn,
        title: "a private incident".into(),
        post_mortem: PostMortem::NotRead,
        ..with_text("P1")
    };

    lake.read(T0 + 20, &[back, with_text("P2")]);

    let texts = lake.rows("incident_texts");
    let whose: Vec<&Value> = texts.iter().map(|row| &row["incident_ref"]).collect();
    assert_eq!(whose, ["P2"]);
    // The tool can show it again.
    lake.read(T0 + 30, &[with_text("P1")]);
    assert_eq!(lake.one("P1").post_mortem.as_deref(), Some(CAUSE));
}

/// A digest lets somebody try a guess of a short text, and SQL of a caller
/// reads the causes.
#[test]
fn a_cause_of_an_incident_of_a_tool_stays_without_a_digest_when_its_text_goes() {
    let lake = lake();
    lake.read(T0 + 10, &[with_text("P1")]);
    let cause = IncidentCause {
        reference: "P1".into(),
        symptom: "connections-full".into(),
        words: vec!["too many connections".into()],
        text_sha256: Some("a".repeat(64)),
        confirmed_by: "olga".into(),
        confirmed_at_ns: T0 + 20,
    };
    let confirmed = lake.writer().confirm_cause(OWNER, &cause).unwrap();
    assert_eq!(confirmed, CauseChange::Changed);
    let back = ToolIncident {
        status: IncidentStatus::Withdrawn,
        ..with_text("P1")
    };

    lake.read(T0 + 30, &[back]);

    let kept = lake.reader().incident_causes(OWNER, "P1").unwrap();
    let without = IncidentCause {
        text_sha256: None,
        ..cause
    };
    assert_eq!(kept, [without]);
    assert!(lake.rows("incident_texts").is_empty());
}

#[test]
fn an_incident_that_a_whole_list_does_not_have_is_taken_back() {
    let ended = |reference: &str, at: i64, changed_at_ns: i64| ToolIncident {
        ended_at_ns: Some(at),
        changed_at_ns,
        ..with_text(reference)
    };
    let kept = [
        open("still-open", T0 - 40 * DAY_NS),
        ended("over-in-time", T0 + HOUR_NS, T0 + 2 * HOUR_NS),
        ended("over-before", T0 + HOUR_NS - 1, T0 + 2 * HOUR_NS),
        ended("changed-before", T0 + 5, T0 + HOUR_NS - 1),
        ended("changed-in-time", T0 + 5, T0 + HOUR_NS),
        with_text("listed"),
    ];
    let since = T0 + HOUR_NS;
    for (every, gone) in [
        (None, vec![]),
        (
            Some(EveryIncident::OpenOrOverSince(since)),
            vec!["over-in-time", "still-open"],
        ),
        (
            Some(EveryIncident::ChangedSince(since)),
            vec!["changed-in-time", "over-before", "over-in-time"],
        ),
    ] {
        let lake = lake();
        lake.read(T0 + 3 * HOUR_NS, &kept);
        lake.read_as("other", "staging", T0 + 3 * HOUR_NS, &kept, &[]);
        let test = link("over-in-time", LinkKind::Test, "Stop the shop");
        lake.writer().add_incident_link(OWNER, &test).unwrap();
        let listed = [with_text("listed")];

        for at_ns in [T0 + 4 * HOUR_NS, T0 + 5 * HOUR_NS] {
            lake.read_each_of("pager", "staging", at_ns, &listed, every, &[]);

            let all = lake.reader().tool_incidents(100).unwrap();
            let mut back: Vec<&str> = all
                .iter()
                .filter(|one| one.status == IncidentStatus::Withdrawn)
                .map(|one| one.reference.as_str())
                .collect();
            back.sort_unstable();
            assert_eq!(back, gone, "{every:?}");
            let texts = lake.rows("incident_texts").len();
            assert_eq!(texts, 2 * kept.len() - gone.len(), "{every:?}");
        }
        for reference in gone {
            let one = lake.one(reference);
            assert_eq!((one.title, one.post_mortem), (None, None), "{reference}");
            assert_eq!(one.severity, None);
            assert!(one.link.is_some(), "its page stays: {reference}");
            assert!(lake.services(reference).is_empty(), "{reference}");
        }
        let links = lake.reader().incident_links(OWNER).unwrap();
        let of_a_person = links.iter().filter(|link| link.added_by == "ada");
        assert_eq!(of_a_person.count(), 1, "the link of a person stays");
    }
}

#[test]
fn the_oldest_text_is_the_one_whose_incident_was_over_or_changed_first() {
    let lake = lake();
    let oldest = |connector: &str| lake.reader().oldest_incident_text(connector).unwrap();
    assert_eq!(oldest("pager"), None);
    let late_change = ToolIncident {
        changed_at_ns: T0 + 9 * HOUR_NS,
        ..over("P1", T0)
    };
    lake.read(T0 + 10 * HOUR_NS, &[late_change, over("P2", T0 + 5)]);
    assert_eq!(oldest("pager"), Some(T0 + HOUR_NS));
    assert_eq!(oldest("other"), None);
    let withdrawn = ToolIncident {
        status: IncidentStatus::Withdrawn,
        ..over("P1", T0)
    };
    lake.read(T0 + 11 * HOUR_NS, &[withdrawn]);
    assert_eq!(oldest("pager"), Some(T0 + HOUR_NS + 5));
}

#[test]
fn the_post_mortem_that_waits_longest_is_asked_for_first() {
    let lake = lake();
    let seen = [
        open("still-open", T0),
        over("old", T0 - 40 * DAY_NS),
        over("a", T0),
        over("b", T0 + 5),
        over("c", T0 + 6),
    ];
    lake.read(T0 + 2 * HOUR_NS, &seen);
    let to_ask = |before: i64, limit: u32| {
        let reader = lake.reader();
        let since = T0 - 30 * DAY_NS;
        reader
            .post_mortems_to_ask("pager", since, before, limit)
            .unwrap()
    };
    let now = T0 + 3 * HOUR_NS;
    assert_eq!(to_ask(now, 9), ["c", "b", "a"]);
    assert_eq!(to_ask(now, 2), ["c", "b"]);
    let other = lake.reader().post_mortems_to_ask("other", 0, now, 9);
    assert!(other.unwrap().is_empty());

    lake.read_as("pager", "staging", now, &[], &["c", "b"]);
    lake.read_as("pager", "staging", now + 5, &[], &["a"]);
    assert!(to_ask(now, 9).is_empty(), "each was asked for just now");
    assert_eq!(to_ask(now + 5, 9), ["c", "b"]);
    assert_eq!(to_ask(now + 6, 9), ["c", "b", "a"]);
    // To ask is no change of the incident.
    assert_eq!(lake.rows("incident_imports").len(), 1);
}

#[test]
fn an_incident_that_its_tool_took_back_leads_to_no_test() {
    let lake = lake();
    let withdrawn = |reference: &str| ToolIncident {
        status: IncidentStatus::Withdrawn,
        ..over(reference, T0)
    };
    lake.read(T0 + 10, &[open("P1", T0), withdrawn("P2")]);
    // One that Tumult never saw before does not come in.
    assert_eq!(lake.rows("incident_versions").len(), 1);
    assert_eq!(lake.leading(), ["P1"]);

    lake.read(T0 + 20, &[withdrawn("P1")]);

    assert_eq!(lake.one("P1").status, IncidentStatus::Withdrawn);
    assert!(lake.leading().is_empty());
}

#[test]
fn an_incident_counts_for_each_service_it_is_linked_to() {
    let lake = lake();
    lake.read(T0 + 10, &[open("P1", T0)]);
    let added = lake
        .writer()
        .add_incident_link(OWNER, &link("P1", LinkKind::Service, "orders-db"));
    assert_eq!(added.unwrap(), LinkChange::Changed);
    let added = lake
        .writer()
        .add_incident_link(OWNER, &link("P1", LinkKind::Test, "Stop the shop"));
    assert_eq!(added.unwrap(), LinkChange::Changed);

    let found = lake.by_service();
    let services: Vec<&str> = found.iter().map(|one| one.service.as_str()).collect();
    assert_eq!(services, ["orders-db", "shop"]);
    assert_eq!(
        found[1],
        IncidentOnService {
            environment: "staging".into(),
            service: "shop".into(),
            owner: OWNER.into(),
            reference: "P1".into(),
            title: Some("Shop is down".into()),
            open: true,
            started_at_ns: T0,
            first_seen_ns: T0 + 10,
        }
    );
    let scoped = |env: &str| lake.reader().incidents_by_service(&[env.to_string()], None);
    assert_eq!(scoped("staging").unwrap().len(), 2);
    assert!(scoped("production").unwrap().is_empty());
}

/// The root span of a run on `target` that started at `at_ns` and took a
/// minute.
fn run(target: &str, at_ns: i64) -> SpanRow {
    SpanRow {
        ts_ns: at_ns,
        trace_id: "trace-1".into(),
        span_id: "span-1".into(),
        span_name: "resilience.experiment".into(),
        service_name: "tumult".into(),
        duration_ns: MINUTE_NS,
        experiment_id: Some("run-1".into()),
        experiment_name: Some("Stop the shop".into()),
        outcome_status: Some("completed".into()),
        target_system: Some(target.into()),
        target_environment: Some("staging".into()),
        ..SpanRow::default()
    }
}

#[test]
fn an_incident_during_a_run_on_its_service_leads_to_no_test() {
    let lake = lake();
    let run_end = T0 + MINUTE_NS;
    let tail = 5 * MINUTE_NS;
    lake.writer().insert_spans(&[run("shop", T0)]).unwrap();
    let mail = ToolIncident {
        services: vec!["mail".into()],
        ..open("mail", T0 + 5)
    };
    lake.read(
        T0 + HOUR_NS,
        &[
            open("before", T0 - 1),
            open("at-the-fault", T0),
            open("in-the-tail", run_end + tail),
            open("after", run_end + tail + 1),
            mail,
        ],
    );
    assert_eq!(lake.leading(), ["after", "mail", "before"]);

    // The same time in another environment is no run on it.
    lake.read_as(
        "pager",
        "production",
        T0 + HOUR_NS,
        &[open("at-the-fault", T0)],
        &[],
    );
    assert!(lake.leading().contains(&"at-the-fault".to_string()));
}

#[test]
fn an_incident_leads_to_a_test_for_30_days_before_the_newest_one() {
    let lake = lake();
    let window = i64::try_from(INCIDENTS_BY_SERVICE_WINDOW.as_nanos()).unwrap();
    assert_eq!(window, 30 * DAY_NS);
    let seen = [
        open("newest", T0),
        open("in-time", T0 - window + 1),
        open("too-old", T0 - window),
    ];
    lake.read(T0 + 10, &seen);
    assert_eq!(lake.leading(), ["newest", "in-time"]);
}

#[test]
fn a_flood_of_incidents_of_one_service_hides_none_of_another() {
    let lake = lake();
    let most = usize::try_from(INCIDENTS_OF_A_SERVICE).unwrap();
    let mut seen: Vec<ToolIncident> = (0..=most)
        .map(|n| open(&format!("P{n}"), T0 + 1 + i64::try_from(n).unwrap()))
        .collect();
    seen.push(ToolIncident {
        services: vec!["mail".into()],
        ..open("mail", T0)
    });
    lake.read(T0 + HOUR_NS, &seen);
    let leading = lake.leading();
    assert_eq!(leading.len(), most + 1);
    assert_eq!(leading.last().map(String::as_str), Some("mail"));
    assert!(!leading.contains(&"P0".to_string()));
}

#[test]
fn no_score_of_dora_reads_the_incident_of_a_tool() {
    let lake = lake();
    let file = json!({
        "format": "tumult.incidents/v1", "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": [{"reports": [{"submitted_at": "2026-03-02T12:30:00Z", "its": {
            "1.1": "initial_notification", "2.1": "P1", "2.4": "The report"}}]}],
    });
    let file = parse(&file.to_string()).unwrap();
    let import = IncidentImport {
        import_id: "import-1".into(),
        source_format: SourceFormat::TumultV1,
        file_sha256: "abc".into(),
        imported_by: "ada".into(),
        imported_at_ns: T0,
    };
    lake.writer()
        .record_incident_import(&import, &file)
        .unwrap();
    let of_the_entity = |lake: &Lake| {
        let reader = lake.reader();
        (
            reader.incident_versions(LEI).unwrap(),
            reader.incident_imports(LEI).unwrap(),
            reader.latest_incidents(LEI).unwrap(),
            lake.rows("incident_latest"),
        )
    };
    let before = of_the_entity(&lake);
    assert_eq!(before.3.len(), 1);

    lake.read(T0 + 10, &[over("P1", T0)]);

    assert_eq!(of_the_entity(&lake), before);
    assert_eq!(lake.rows("incident_versions").len(), 2);
    assert_eq!(lake.reader().tool_incidents(9).unwrap().len(), 1);
}

#[test]
fn a_lake_of_a_release_before_has_no_incident_of_a_tool() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("lake.duckdb");
    let store = Store::open(&path).unwrap();
    let conn = duckdb::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP VIEW incident_latest;
         ALTER TABLE incident_versions DROP COLUMN tool_json;
         UPDATE schema_meta SET value = 41 WHERE key = 'version';",
    )
    .unwrap();
    drop(conn);
    let found = store.read_only().unwrap().incidents_by_service(&[], None);
    assert!(found.unwrap().is_empty());
}

#[test]
fn the_first_release_with_incidents_of_a_tool_reads_them() {
    let lake = lake();
    lake.read(T0 + 10, &[open("P1", T0)]);
    assert_eq!(lake.leading(), ["P1"]);

    let first = "UPDATE schema_meta SET value = 42 WHERE key = 'version'";
    lake.writer().execute(first, ()).unwrap();

    assert_eq!(lake.leading(), ["P1"]);
}
