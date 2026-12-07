//! The changes of a service that a person or a CI job records, in the
//! table `service_changes` (DORA gap G19). A change reads back with every
//! field it was stored with, a list keeps the service, the environments
//! and the window it is asked for, newest first, and the portable archive
//! keeps the rows.

#![cfg(feature = "duckdb")]

use tumult_lake::lake::{committed_file, export, LakeConfig};
use tumult_lake::{ChangeFilter, ChangeSource, ServiceChange, Store};

const SECOND_NS: i64 = 1_000_000_000;
/// 2026-11-18T11:06:40Z.
const T0: i64 = 1_795_000_000 * SECOND_NS;

fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

/// A change of `service` to `version` in `environment` at `T0` plus
/// `seconds`, recorded by CI five seconds later.
fn change(
    id: &str,
    service: &str,
    environment: Option<&str>,
    version: &str,
    seconds: i64,
) -> ServiceChange {
    let changed_at_ns = T0 + seconds * SECOND_NS;
    ServiceChange {
        id: id.into(),
        service: service.into(),
        environment: environment.map(Into::into),
        version: version.into(),
        previous_version: None,
        changed_at_ns,
        source: ChangeSource::Ci,
        reference: None,
        substantive: None,
        recorded_by: "ci-bot".into(),
        recorded_at_ns: changed_at_ns + 5 * SECOND_NS,
    }
}

fn record(store: &Store, changes: &[&ServiceChange]) {
    let writer = store.writer().unwrap();
    for change in changes {
        writer.record_service_change(change).unwrap();
    }
}

/// The ids of what `filter` lists, at most `limit` of them.
fn listed(store: &Store, filter: &ChangeFilter, limit: u32) -> Vec<String> {
    let reader = store.read_only().unwrap();
    reader
        .service_changes(filter, limit)
        .unwrap()
        .into_iter()
        .map(|change| change.id)
        .collect()
}

#[test]
fn a_recorded_change_reads_back_with_every_field() {
    let (_dir, store) = lake();
    let declared = ServiceChange {
        id: "c-declared".into(),
        service: "payments-api".into(),
        environment: Some("prod".into()),
        version: "1.5.0".into(),
        previous_version: Some("1.4.2".into()),
        changed_at_ns: T0,
        source: ChangeSource::Deploy,
        reference: Some("abc123".into()),
        substantive: Some(false),
        recorded_by: "alice".into(),
        recorded_at_ns: T0 + 60 * SECOND_NS,
    };
    let bare = change("c-bare", "ledger", None, "5114f85", -3600);
    let manual = ServiceChange {
        source: ChangeSource::Manual,
        substantive: Some(true),
        ..change("c-manual", "ledger", Some("staging"), "v2", -7200)
    };
    let webhook = ServiceChange {
        source: ChangeSource::Webhook,
        ..change("c-webhook", "ledger", Some("dev"), "v3", -9000)
    };
    record(&store, &[&bare, &declared, &webhook, &manual]);

    let reader = store.read_only().unwrap();
    let stored = reader
        .service_changes(&ChangeFilter::default(), 10)
        .unwrap();

    assert_eq!(stored, [declared, bare, manual, webhook]);
}

#[test]
fn a_list_keeps_the_service_the_environments_and_the_window_it_asks_for() {
    let (_dir, store) = lake();
    let first = change("a", "payments-api", Some("prod"), "1.0.0", 100);
    let staging = change("b", "payments-api", Some("staging"), "1.1.0", 200);
    let ledger = change("c", "ledger", Some("prod"), "7", 300);
    let no_environment = change("d", "payments-api", None, "1.1.0", 400);
    let last = change("e", "payments-api", Some("prod"), "1.1.0", 500);
    record(&store, &[&first, &staging, &ledger, &no_environment, &last]);
    let service = |name: &str| ChangeFilter {
        service: Some(name.into()),
        ..ChangeFilter::default()
    };
    let envs = |names: &[&str]| ChangeFilter {
        envs: names.iter().map(|name| (*name).to_string()).collect(),
        ..ChangeFilter::default()
    };

    assert_eq!(
        listed(&store, &ChangeFilter::default(), 10),
        ["e", "d", "c", "b", "a"]
    );
    assert_eq!(
        listed(&store, &service("payments-api"), 10),
        ["e", "d", "b", "a"]
    );
    assert_eq!(listed(&store, &service("ledger"), 10), ["c"]);
    assert_eq!(listed(&store, &service("ledge"), 10), Vec::<String>::new());
    assert_eq!(
        listed(&store, &envs(&["prod"]), 10),
        ["e", "c", "a"],
        "a change that names no environment is in no environment a scope names"
    );
    assert_eq!(
        listed(&store, &envs(&["prod", "staging"]), 10),
        ["e", "c", "b", "a"]
    );
    let window = ChangeFilter {
        from_ns: Some(T0 + 200 * SECOND_NS),
        to_ns: Some(T0 + 400 * SECOND_NS),
        ..ChangeFilter::default()
    };
    assert_eq!(
        listed(&store, &window, 10),
        ["d", "c", "b"],
        "both ends count"
    );
    let from = ChangeFilter {
        from_ns: Some(T0 + 201 * SECOND_NS),
        ..ChangeFilter::default()
    };
    assert_eq!(listed(&store, &from, 10), ["e", "d", "c"]);
    let to = ChangeFilter {
        to_ns: Some(T0 + 199 * SECOND_NS),
        ..ChangeFilter::default()
    };
    assert_eq!(listed(&store, &to, 10), ["a"]);
    let all = ChangeFilter {
        service: Some("payments-api".into()),
        envs: vec!["prod".into()],
        from_ns: Some(T0 + 101 * SECOND_NS),
        to_ns: Some(T0 + 500 * SECOND_NS),
    };
    assert_eq!(listed(&store, &all, 10), ["e"]);
    assert_eq!(listed(&store, &ChangeFilter::default(), 2), ["e", "d"]);
}

#[test]
fn changes_at_the_same_time_list_the_one_recorded_last_first() {
    let (_dir, store) = lake();
    let early = change("x-early", "payments-api", Some("prod"), "2.0.0", 0);
    let late = ServiceChange {
        recorded_at_ns: early.recorded_at_ns + SECOND_NS,
        ..change("y-late", "payments-api", Some("prod"), "2.0.0", 0)
    };
    let tie_a = change("m-a", "payments-api", Some("dev"), "2.0.0", 0);
    let tie_b = change("m-b", "payments-api", Some("dev"), "2.0.0", 0);
    record(&store, &[&tie_b, &early, &late, &tie_a]);

    assert_eq!(
        listed(&store, &ChangeFilter::default(), 10),
        ["y-late", "m-a", "m-b", "x-early"]
    );
}

#[test]
fn the_portable_archive_keeps_the_recorded_changes() {
    let (dir, store) = lake();
    let declared = ServiceChange {
        previous_version: Some("1.4.2".into()),
        reference: Some("abc123".into()),
        substantive: Some(true),
        ..change("c-1", "payments-api", Some("prod"), "1.5.0", 0)
    };
    let bare = change("c-2", "ledger", None, "7", 60);
    record(&store, &[&declared, &bare]);
    let cfg = LakeConfig::new(dir.path().join("archive"), 0);
    export(&store.read_only().unwrap(), &cfg).unwrap();

    let (_other_dir, other) = lake();
    let file = committed_file(&cfg, "service_changes").unwrap();
    other
        .writer()
        .unwrap()
        .execute(
            &format!(
                "INSERT INTO service_changes BY NAME SELECT * FROM read_parquet('{}')",
                file.display()
            ),
            [],
        )
        .unwrap();

    let restored = other
        .read_only()
        .unwrap()
        .service_changes(&ChangeFilter::default(), 10)
        .unwrap();
    assert_eq!(restored, [bare, declared]);
}
