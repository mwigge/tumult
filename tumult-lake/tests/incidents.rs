//! The incidents a financial entity imports (schema v30, DORA gap G8): the
//! writer keeps each import, each report as a version and each link once,
//! and the view `incident_latest` reads the newest version of each
//! incident by the rank of its stage.

#![cfg(feature = "duckdb")]

use serde_json::{json, Value};
use tumult_core::compliance::incidents::{
    parse, FieldValue, IncidentFile, LinkKind, Record, SourceFormat, Stage,
};
use tumult_lake::{
    input_hash, ImportedIncident, IncidentImport, IncidentLink, IncidentOutcome, LinkChange, Store,
};

const LEI: &str = "529900T8BM49AURSDO55";
const OTHER_LEI: &str = "7245000TESTPARENT034";
const SECOND_NS: i64 = 1_000_000_000;

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
    (dir, store)
}

/// The fields of a report of `stage` (a token of field 1.1) of the
/// incident `reference`, with `more` added.
fn its(stage: &str, reference: &str, more: Value) -> Value {
    let mut its = json!({"1.1": stage, "2.1": reference});
    let Value::Object(more) = more else {
        panic!("more fields are an object");
    };
    for (key, value) in more {
        its[key] = value;
    }
    its
}

fn report(submitted_at: &str, its: Value) -> Value {
    let mut report = json!({"submitted_at": submitted_at});
    report["its"] = its;
    report
}

/// A file of the entity `lei` with the incidents `incidents`.
fn file_of(lei: &str, incidents: Value) -> Value {
    let mut file = json!({
        "format": "tumult.incidents/v1",
        "lei": lei,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
    });
    file["incidents"] = incidents;
    file
}

fn parsed(document: &Value) -> IncidentFile {
    parse(&document.to_string()).unwrap_or_else(|e| panic!("{e}\n{document:#}"))
}

/// Import `document` as the import `id`, made at `at_ns` by `ops`.
fn import(store: &Store, id: &str, at_ns: i64, document: &Value) -> Vec<ImportedIncident> {
    let text = document.to_string();
    store
        .writer()
        .unwrap()
        .record_incident_import(
            &IncidentImport {
                import_id: id.to_string(),
                source_format: SourceFormat::TumultV1,
                file_sha256: input_hash(&text),
                imported_by: "ops".to_string(),
                imported_at_ns: at_ns,
            },
            &parsed(document),
        )
        .unwrap()
}

fn outcomes(imported: &[ImportedIncident]) -> Vec<(&str, IncidentOutcome)> {
    imported
        .iter()
        .map(|incident| (incident.reference.as_str(), incident.outcome))
        .collect()
}

/// The incident INC-1 with an initial report, a record and links.
fn first_file() -> Value {
    file_of(
        LEI,
        json!([{
            "reports": [{
                "submitted_at": "2026-03-02T12:30:00Z",
                "its": its("initial_notification", "INC-1", json!({
                    "2.2": "2026-03-02T08:10:00Z",
                    "2.4": "payments were down",
                    "2.5": ["critical_services_affected"],
                    "1.8": "anna@example.com",
                })),
                "records": [{"at": "2026-03-02T08:20:00Z", "text": "failed over"}],
            }],
            "tumult": {"functions": ["cif-0001"], "tests": ["db-failover"]},
        }]),
    )
}

#[test]
fn an_import_keeps_the_import_each_report_and_each_link() {
    let (_dir, store) = fixture();
    let document = first_file();

    let imported = import(&store, "imp-1", 10, &document);

    assert_eq!(outcomes(&imported), [("INC-1", IncidentOutcome::Created)]);
    let reader = store.read_only().unwrap();
    let imports = reader.incident_imports(LEI).unwrap();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].import.import_id, "imp-1");
    assert_eq!(imports[0].import.source_format, SourceFormat::TumultV1);
    assert_eq!(
        imports[0].import.file_sha256,
        input_hash(&document.to_string())
    );
    assert_eq!(imports[0].import.imported_by, "ops");
    assert_eq!(imports[0].import.imported_at_ns, 10);
    assert_eq!(imports[0].period.from.to_string(), "2026-01-01");
    assert_eq!(imports[0].period.to.to_string(), "2026-12-31");
    assert_eq!(imports[0].incident_count, 1);

    let versions = reader.incident_versions(LEI).unwrap();
    assert_eq!(versions.len(), 1);
    let version = &versions[0];
    let expected = &parsed(&document).incidents[0].reports[0];
    assert_eq!(version.reference, "INC-1");
    assert_eq!(version.authority_reference, None);
    assert_eq!(&version.report, expected);
    assert_eq!(
        version.report.fields.get("1.8"),
        None,
        "a contact is not stored"
    );
    assert_eq!(
        version.content_sha256,
        input_hash(&expected.to_json().to_string())
    );
    assert_eq!(version.source, "dora-its");
    assert_eq!(version.import_id, "imp-1");
    assert_eq!(version.recorded_at_ns, 10);

    let link = |kind, target: &str| IncidentLink {
        reference: "INC-1".into(),
        kind,
        target: target.into(),
        added_by: "ops".into(),
        added_at_ns: 10,
        import_id: Some("imp-1".into()),
    };
    assert_eq!(
        reader.incident_links(LEI).unwrap(),
        [
            link(LinkKind::Function, "cif-0001"),
            link(LinkKind::Test, "db-failover")
        ]
    );
}

#[test]
fn the_reference_of_the_authority_is_kept_beside_the_report() {
    let (_dir, store) = fixture();
    let document = file_of(
        LEI,
        json!([{"reports": [report(
            "2026-03-04T10:00:00Z",
            its("intermediate_report", "INC-1", json!({"3.1": "CAFIX0123456789AB"})),
        )]}]),
    );

    import(&store, "imp-1", 10, &document);

    let versions = store.read_only().unwrap().incident_versions(LEI).unwrap();
    assert_eq!(
        versions[0].authority_reference.as_deref(),
        Some("CAFIX0123456789AB")
    );
}

#[test]
fn a_report_sent_by_a_time_its_file_gives_no_time_of_its_own_stays_so() {
    let (_dir, store) = fixture();
    let by = json!({
        "submitted_by": "2026-03-02T23:59:59Z",
        "its": its("initial_notification", "INC-1", json!({})),
    });
    let at = report(
        "2026-03-04T10:00:00Z",
        its("intermediate_report", "INC-1", json!({})),
    );

    import(
        &store,
        "imp-1",
        10,
        &file_of(LEI, json!([{"reports": [by, at]}])),
    );
    let again = import(
        &store,
        "imp-2",
        20,
        &file_of(
            LEI,
            json!([{"reports": [
                {"submitted_by": "2026-03-02T23:59:59Z",
                 "its": its("initial_notification", "INC-1", json!({}))},
            ]}]),
        ),
    );

    let versions = store.read_only().unwrap().incident_versions(LEI).unwrap();
    let sent: Vec<(Value, Value)> = versions
        .iter()
        .map(|version| {
            let json = version.report.to_json();
            (json["submitted_at"].clone(), json["submitted_by"].clone())
        })
        .collect();
    assert_eq!(
        sent,
        [
            (Value::Null, json!("2026-03-02T23:59:59Z")),
            (json!("2026-03-04T10:00:00Z"), Value::Null),
        ]
    );
    assert_eq!(outcomes(&again), [("INC-1", IncidentOutcome::Duplicate)]);
}

#[test]
fn importing_the_same_file_again_adds_nothing_and_says_duplicate() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());

    let again = import(&store, "imp-2", 20, &first_file());

    assert_eq!(outcomes(&again), [("INC-1", IncidentOutcome::Duplicate)]);
    let reader = store.read_only().unwrap();
    assert_eq!(reader.incident_versions(LEI).unwrap().len(), 1);
    assert_eq!(reader.incident_links(LEI).unwrap().len(), 2);
    let imports: Vec<String> = reader
        .incident_imports(LEI)
        .unwrap()
        .into_iter()
        .map(|stored| stored.import.import_id)
        .collect();
    assert_eq!(imports, ["imp-1", "imp-2"], "each import is kept");
}

#[test]
fn a_new_report_or_a_new_link_of_a_kept_incident_is_an_update() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());

    let final_report = file_of(
        LEI,
        json!([{"reports": [report(
            "2026-03-30T15:00:00Z",
            its("final_report", "INC-1", json!({"4.6": "lessons"})),
        )]}]),
    );
    let new_link = file_of(
        LEI,
        json!([{
            "reports": first_file()["incidents"][0]["reports"].clone(),
            "tumult": {"services": ["payments-api"]},
        }]),
    );
    let other = file_of(
        LEI,
        json!([{"reports": [report("2026-03-02T12:30:00Z", its("initial_notification", "INC-2", json!({})))]}]),
    );

    assert_eq!(
        outcomes(&import(&store, "imp-2", 20, &final_report)),
        [("INC-1", IncidentOutcome::Updated)]
    );
    assert_eq!(
        outcomes(&import(&store, "imp-3", 30, &new_link)),
        [("INC-1", IncidentOutcome::Updated)]
    );
    assert_eq!(
        outcomes(&import(&store, "imp-4", 40, &other)),
        [("INC-2", IncidentOutcome::Created)]
    );
    let reader = store.read_only().unwrap();
    assert_eq!(reader.incident_versions(LEI).unwrap().len(), 3);
    assert_eq!(reader.incident_links(LEI).unwrap().len(), 3);
}

#[test]
fn a_file_with_no_incidents_keeps_its_import_and_its_period() {
    let (_dir, store) = fixture();
    let mut none = file_of(LEI, json!([]));
    none["period"] = json!({"from": "2025-01-01", "to": "2025-12-31"});

    let imported = import(&store, "imp-0", 5, &none);

    assert!(imported.is_empty());
    let reader = store.read_only().unwrap();
    let imports = reader.incident_imports(LEI).unwrap();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].incident_count, 0);
    assert_eq!(imports[0].period.from.to_string(), "2025-01-01");
    assert_eq!(imports[0].period.to.to_string(), "2025-12-31");
    assert!(reader.latest_incidents(LEI).unwrap().is_empty());
}

#[test]
fn the_latest_view_takes_each_field_from_the_newest_version_by_stage_rank() {
    let (_dir, store) = fixture();
    // The final report comes in first; the initial one later. The order
    // of the imports does not matter: the stage ranks first.
    let final_report = file_of(
        LEI,
        json!([{"reports": [report("2026-03-30T15:00:00Z", its("final_report", "INC-1", json!({
            "2.4": "payments were down for five hours",
            "3.15": "00:05:30",
            "4.6": "the replica was promoted by hand",
        })))]}]),
    );
    import(&store, "imp-1", 10, &final_report);
    import(&store, "imp-2", 20, &first_file());

    let latest = store.read_only().unwrap().latest_incidents(LEI).unwrap();

    assert_eq!(latest.len(), 1);
    let incident = &latest[0];
    assert_eq!(incident.reference, "INC-1");
    assert_eq!(incident.stage, Stage::Final);
    assert!(incident.major);
    assert_eq!(incident.submitted_at_ns, 1_774_882_800 * SECOND_NS);
    assert_eq!(incident.versions, 2);
    let fields = &incident.fields;
    assert_eq!(fields.get("1.1"), Some(&FieldValue::Choice("final_report")));
    assert_eq!(
        fields.get("2.4"),
        Some(&FieldValue::Text(
            "payments were down for five hours".into()
        )),
        "the final report wins over the initial one"
    );
    assert_eq!(
        fields.get("2.2"),
        Some(&FieldValue::Time(1_772_439_000 * SECOND_NS)),
        "a field only the initial report has is kept"
    );
    assert_eq!(fields.get("3.15"), Some(&FieldValue::Duration(330)));
    assert_eq!(
        fields.get("4.6"),
        Some(&FieldValue::Text("the replica was promoted by hand".into()))
    );
    assert_eq!(
        incident.records,
        [Record {
            at_ns: 1_772_439_600 * SECOND_NS,
            text: "failed over".into()
        }],
        "the records of the newest version that has any"
    );
}

#[test]
fn of_two_reports_of_one_stage_the_one_submitted_later_is_newer() {
    let (_dir, store) = fixture();
    let correction = |at: &str, text: &str| {
        file_of(
            LEI,
            json!([{"reports": [report(at, its("intermediate_report", "INC-1", json!({"2.4": text})))]}]),
        )
    };
    // The correction is imported first, the report it corrects after.
    import(
        &store,
        "imp-1",
        10,
        &correction("2026-03-05T10:00:00Z", "corrected"),
    );
    import(
        &store,
        "imp-2",
        20,
        &correction("2026-03-04T10:00:00Z", "first"),
    );

    let latest = store.read_only().unwrap().latest_incidents(LEI).unwrap();

    assert_eq!(latest[0].stage, Stage::Intermediate);
    assert_eq!(
        latest[0].fields.get("2.4"),
        Some(&FieldValue::Text("corrected".into()))
    );
    assert_eq!(latest[0].submitted_at_ns, 1_772_704_800 * SECOND_NS);
}

#[test]
fn of_two_reports_of_one_stage_and_time_the_one_stored_later_is_newer() {
    let (_dir, store) = fixture();
    let version = |text: &str| {
        file_of(
            LEI,
            json!([{"reports": [report("2026-03-02T12:30:00Z", its("initial_notification", "INC-1", json!({"2.4": text})))]}]),
        )
    };
    import(&store, "imp-1", 10, &version("first"));
    import(&store, "imp-2", 20, &version("second"));

    let latest = store.read_only().unwrap().latest_incidents(LEI).unwrap();

    assert_eq!(latest[0].versions, 2);
    assert_eq!(
        latest[0].fields.get("2.4"),
        Some(&FieldValue::Text("second".into()))
    );
}

#[test]
fn an_incident_reclassified_as_non_major_is_not_major() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    let reclassified = file_of(
        LEI,
        json!([{"reports": [report(
            "2026-03-03T09:00:00Z",
            its("major_incident_reclassified_as_non-major", "INC-1", json!({})),
        )]}]),
    );
    import(&store, "imp-2", 20, &reclassified);

    let latest = store.read_only().unwrap().latest_incidents(LEI).unwrap();

    assert_eq!(latest[0].stage, Stage::Reclassified);
    assert!(!latest[0].major);
    assert_eq!(
        latest[0].fields.get("2.4"),
        Some(&FieldValue::Text("payments were down".into()))
    );
}

#[test]
fn each_legal_entity_reads_only_its_own_incidents() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    let other = file_of(
        OTHER_LEI,
        json!([{
            "reports": [report("2026-03-02T12:30:00Z", its("initial_notification", "INC-1", json!({})))],
            "tumult": {"tests": ["dns-outage"]},
        }]),
    );

    let imported = import(&store, "imp-2", 20, &other);

    assert_eq!(
        outcomes(&imported),
        [("INC-1", IncidentOutcome::Created)],
        "the same reference of another entity is another incident"
    );
    let reader = store.read_only().unwrap();
    for lei in [LEI, OTHER_LEI] {
        assert_eq!(reader.incident_imports(lei).unwrap().len(), 1, "{lei}");
        assert_eq!(reader.incident_versions(lei).unwrap().len(), 1, "{lei}");
        assert_eq!(reader.latest_incidents(lei).unwrap().len(), 1, "{lei}");
    }
    let tests: Vec<String> = reader
        .incident_links(OTHER_LEI)
        .unwrap()
        .into_iter()
        .map(|link| link.target)
        .collect();
    assert_eq!(tests, ["dns-outage"]);
}

/// Run `sql` on the lake of `store`, past the store, as a later build or
/// a hand edit could have written it.
fn write_raw(store: &Store, sql: &str) {
    duckdb::Connection::open(store.path())
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

#[test]
fn a_stored_row_that_does_not_hold_fails_the_read() {
    for (sql, read) in [
        (
            "UPDATE incident_versions SET fields_json = '{\"9.9\": 1}'",
            "versions",
        ),
        (
            "UPDATE incident_versions SET records_json = '[{\"at\": \"now\"}]'",
            "versions",
        ),
        ("UPDATE incident_versions SET stage = 'alert'", "versions"),
        ("UPDATE incident_links SET kind = 'alert'", "links"),
        (
            "UPDATE incident_imports SET source_format = 'fi-se-v1'",
            "imports",
        ),
    ] {
        let (_dir, store) = fixture();
        import(&store, "imp-1", 10, &first_file());
        write_raw(&store, sql);
        let reader = store.read_only().unwrap();
        let error = match read {
            "versions" => reader.incident_versions(LEI).err(),
            "links" => reader.incident_links(LEI).err(),
            _ => reader.incident_imports(LEI).err(),
        };
        let message = error
            .unwrap_or_else(|| panic!("read after {sql}"))
            .to_string();
        assert!(
            message.starts_with("internal store error: stored incident"),
            "{sql}: {message}"
        );
    }
}

#[test]
fn a_stored_version_of_a_stage_this_build_does_not_know_fails_the_latest_read() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    write_raw(
        &store,
        "UPDATE incident_versions SET stage = 'alert', fields_json = '{\"2.2\": 1}'",
    );

    let error = store
        .read_only()
        .unwrap()
        .latest_incidents(LEI)
        .expect_err("the read fails");

    assert!(
        error
            .to_string()
            .starts_with("internal store error: stored incident INC-1"),
        "{error}"
    );
}

#[test]
fn an_import_is_atomic_when_a_write_fails() {
    let (_dir, store) = fixture();
    write_raw(&store, "DROP TABLE incident_links");

    let error = store
        .writer()
        .unwrap()
        .record_incident_import(
            &IncidentImport {
                import_id: "imp-1".into(),
                source_format: SourceFormat::TumultV1,
                file_sha256: "0".repeat(64),
                imported_by: "ops".into(),
                imported_at_ns: 10,
            },
            &parsed(&first_file()),
        )
        .err();

    assert!(error.is_some(), "the link cannot be written");
    let reader = store.read_only().unwrap();
    assert!(reader.incident_imports(LEI).unwrap().is_empty());
    assert!(reader.incident_versions(LEI).unwrap().is_empty());
}

/// A link of INC-1 to `target` that a person adds, not an import.
fn by_hand(kind: LinkKind, target: &str) -> IncidentLink {
    IncidentLink {
        reference: "INC-1".into(),
        kind,
        target: target.into(),
        added_by: "olga".into(),
        added_at_ns: 50,
        import_id: None,
    }
}

fn targets(store: &Store, lei: &str) -> Vec<(LinkKind, String)> {
    store
        .read_only()
        .unwrap()
        .incident_links(lei)
        .unwrap()
        .into_iter()
        .map(|link| (link.kind, link.target))
        .collect()
}

#[test]
fn a_link_a_person_adds_to_a_kept_incident_is_kept_once_with_who_added_it() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    let later = IncidentLink {
        added_by: "anna".into(),
        added_at_ns: 60,
        ..by_hand(LinkKind::Service, "payments-api")
    };

    let (added, again) = {
        let writer = store.writer().unwrap();
        let link = by_hand(LinkKind::Service, "payments-api");
        (
            writer.add_incident_link(LEI, &link).unwrap(),
            writer.add_incident_link(LEI, &later).unwrap(),
        )
    };

    assert_eq!(added, LinkChange::Changed);
    assert_eq!(again, LinkChange::Unchanged, "the lake keeps it already");
    let links = store.read_only().unwrap().incident_links(LEI).unwrap();
    assert_eq!(links.len(), 3);
    assert_eq!(links[2], by_hand(LinkKind::Service, "payments-api"));
}

#[test]
fn a_link_to_an_incident_the_lake_does_not_keep_is_not_added() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    let unknown = IncidentLink {
        reference: "INC-9".into(),
        ..by_hand(LinkKind::Service, "payments-api")
    };

    let (of_another_incident, of_another_entity) = {
        let writer = store.writer().unwrap();
        let link = by_hand(LinkKind::Service, "payments-api");
        (
            writer.add_incident_link(LEI, &unknown).unwrap(),
            writer.add_incident_link(OTHER_LEI, &link).unwrap(),
        )
    };

    assert_eq!(of_another_incident, LinkChange::NoIncident);
    assert_eq!(of_another_entity, LinkChange::NoIncident);
    assert_eq!(targets(&store, LEI).len(), 2);
    assert!(targets(&store, OTHER_LEI).is_empty());
}

#[test]
fn a_removed_link_is_not_read_and_only_that_link_of_that_entity_goes() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    let mut other = first_file();
    other["lei"] = json!(OTHER_LEI);
    import(&store, "imp-2", 20, &other);

    let changes = {
        let writer = store.writer().unwrap();
        let remove = |lei: &str, reference: &str, kind, target: &str| {
            writer
                .remove_incident_link(lei, reference, kind, target)
                .unwrap()
        };
        [
            remove(LEI, "INC-1", LinkKind::Test, "db-failover"),
            remove(LEI, "INC-1", LinkKind::Test, "db-failover"),
            remove(LEI, "INC-1", LinkKind::Service, "cif-0001"),
            remove(LEI, "INC-1", LinkKind::Function, "cif-0002"),
            remove(LEI, "INC-9", LinkKind::Function, "cif-0001"),
        ]
    };

    assert_eq!(
        changes,
        [
            LinkChange::Changed,
            LinkChange::Unchanged,
            LinkChange::Unchanged,
            LinkChange::Unchanged,
            LinkChange::NoIncident,
        ]
    );
    assert_eq!(
        targets(&store, LEI),
        [(LinkKind::Function, "cif-0001".to_string())]
    );
    assert_eq!(targets(&store, OTHER_LEI).len(), 2, "another entity");
    let reader = store.read_only().unwrap();
    assert_eq!(reader.incident_versions(LEI).unwrap().len(), 1);
}

#[test]
fn an_import_of_a_file_that_links_a_removed_link_adds_it_again() {
    let (_dir, store) = fixture();
    import(&store, "imp-1", 10, &first_file());
    store
        .writer()
        .unwrap()
        .remove_incident_link(LEI, "INC-1", LinkKind::Test, "db-failover")
        .unwrap();

    let again = import(&store, "imp-2", 20, &first_file());

    assert_eq!(outcomes(&again), [("INC-1", IncidentOutcome::Updated)]);
    assert_eq!(targets(&store, LEI).len(), 2);
}
