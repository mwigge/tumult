//! The register of information a financial entity imports (schema v32,
//! DORA gap G9): the writer keeps each import with every row it read, an
//! import of the same file for the same entity again is a duplicate, an
//! import is removed with each of its rows, and the readers give back what
//! was kept.

#![cfg(feature = "duckdb")]

use chrono::NaiveDate;
use tumult_lake::{
    RoiAssessment, RoiCounts, RoiFunction, RoiImport, RoiImportOutcome, RoiPackage, RoiProvider,
    RoiServiceLink, Store,
};

const LEI: &str = "529900T8BM49AURSDO55";
const OTHER_LEI: &str = "7245000TESTPARENT034";
const SECOND_NS: i64 = 1_000_000_000;

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
    (dir, store)
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

/// A cell as the reader keeps it: `None` when it is empty.
fn text(value: &str) -> Option<String> {
    Some(value.to_string()).filter(|text| !text.is_empty())
}

/// A function of `B_06.01` on `line`, every column set.
fn function(line: u64, code: &str) -> RoiFunction {
    RoiFunction {
        line,
        code: text(code),
        activity: text("eba_TA:x28"),
        name: text("Card payments"),
        lei: text(LEI),
        criticality: text("eba_BT:x28"),
        reasons: text("customers pay with cards"),
        assessed_on: Some(day("2026-09-01")),
        rto_hours: Some(2),
        rpo_hours: Some(1),
        impact: text("eba_ZZ:x793"),
        redacted: false,
    }
}

/// A function of `B_06.01` with only its key: every other cell was empty.
fn bare_function(line: u64) -> RoiFunction {
    RoiFunction {
        line,
        code: text("F9"),
        activity: None,
        name: None,
        lei: text(LEI),
        criticality: None,
        reasons: None,
        assessed_on: None,
        rto_hours: None,
        rpo_hours: None,
        impact: None,
        redacted: true,
    }
}

fn provider(line: u64) -> RoiProvider {
    RoiProvider {
        line,
        code: text("549300CLOUDPROVIDR38"),
        code_type: text("eba_qCO:qx2000"),
        other_code: text("DE123456789"),
        other_code_type: text("eba_qCO:qx2004"),
        legal_name: text("Cloud Provider GmbH"),
        latin_name: text("Cloud Provider GmbH"),
        person_type: text("eba_CT:x212"),
        hq_country: text("eba_GA:DE"),
        parent_code: text("549300CLOUDPARENT036"),
        parent_code_type: text("eba_qCO:qx2000"),
        redacted: false,
    }
}

/// A provider that is a person: its names were dropped and its code was
/// replaced by its hash.
fn person(line: u64) -> RoiProvider {
    RoiProvider {
        line,
        code: text("sha256:00ff"),
        code_type: text("eba_qCO:qx2005"),
        other_code: None,
        other_code_type: None,
        legal_name: None,
        latin_name: None,
        person_type: text("eba_CT:x213"),
        hq_country: text("eba_GA:SE"),
        parent_code: None,
        parent_code_type: None,
        redacted: true,
    }
}

fn service_link(line: u64) -> RoiServiceLink {
    RoiServiceLink {
        line,
        contract_ref: text("C-1"),
        entity_lei: text(LEI),
        provider_code: text("549300CLOUDPROVIDR38"),
        provider_code_type: text("eba_qCO:qx2000"),
        function_code: text("F1"),
        service_type: text("eba_TA:S17"),
        starts_on: Some(day("2024-01-01")),
        ends_on: Some(day("9999-12-31")),
        termination_reason: text("eba_CO:x4"),
        provision_country: text("eba_GA:DE"),
        stores_data: text("eba_BT:x28"),
        storage_country: text("eba_GA:DE"),
        processing_country: text("eba_GA:IE"),
        sensitiveness: text("eba_ZZ:x792"),
        reliance: text("eba_ZZ:x796"),
        redacted: false,
    }
}

fn assessment(line: u64) -> RoiAssessment {
    RoiAssessment {
        line,
        contract_ref: text("C-1"),
        provider_code: text("549300CLOUDPROVIDR38"),
        provider_code_type: text("eba_qCO:qx2000"),
        service_type: text("eba_TA:S17"),
        substitutability: text("eba_ZZ:x961"),
        substitutability_reason: text("eba_ZZ:x963"),
        last_audit_on: Some(day("2026-06-30")),
        exit_plan: text("eba_BT:x28"),
        reintegration: text("eba_ZZ:x966"),
        discontinuing_impact: text("eba_ZZ:x793"),
        alternatives: text("eba_BT:x28"),
        alternatives_text: text("Other Cloud AB"),
        redacted: false,
    }
}

/// A package of `lei` with a row or two of each template.
fn package(lei: &str) -> RoiPackage {
    RoiPackage {
        lei: lei.to_string(),
        scope: text("IND"),
        ref_date: Some(day("2026-12-31")),
        module: text("dora/4.0"),
        functions: vec![function(2, "F1"), bare_function(3)],
        providers: vec![provider(2), person(3)],
        service_links: vec![service_link(2)],
        assessments: vec![assessment(2)],
        warnings: vec![
            "b_06.01.csv line 3: no licensed activity".to_string(),
            "b_05.01.csv line 3: the code of a person is kept as its hash".to_string(),
        ],
    }
}

fn import(id: &str, sha256: &str, at_ns: i64) -> RoiImport {
    RoiImport {
        import_id: id.to_string(),
        file_name: "529900T8BM49AURSDO55.IND_SE_DORA010100_DORA_2026-12-31.zip".to_string(),
        file_sha256: sha256.to_string(),
        imported_by: "ops".to_string(),
        imported_at_ns: at_ns,
    }
}

fn record(store: &Store, import: &RoiImport, package: &RoiPackage) -> RoiImportOutcome {
    store
        .writer()
        .unwrap()
        .record_roi_import(import, package)
        .unwrap()
}

/// How many rows each table of the register keeps.
fn rows(store: &Store) -> Vec<(String, i64)> {
    let reader = store.read_only().unwrap();
    [
        "roi_imports",
        "roi_functions",
        "roi_providers",
        "roi_service_links",
        "roi_assessments",
    ]
    .iter()
    .map(|table| {
        let found = reader
            .query_json_rows(&format!("SELECT count(*) AS n FROM {table}"))
            .unwrap();
        ((*table).to_string(), found[0]["n"].as_i64().unwrap())
    })
    .collect()
}

#[test]
fn an_import_keeps_its_header_and_every_row_of_each_template() {
    let (_dir, store) = fixture();
    let first = import("imp-1", "aa11", 5 * SECOND_NS);

    let outcome = record(&store, &first, &package(LEI));

    assert_eq!(outcome, RoiImportOutcome::Created);
    let reader = store.read_only().unwrap();
    let imports = reader.roi_imports(None).unwrap();
    assert_eq!(imports.len(), 1);
    let kept = &imports[0];
    assert_eq!(kept.import, first);
    assert_eq!(kept.lei, LEI);
    assert_eq!(kept.scope.as_deref(), Some("IND"));
    assert_eq!(kept.ref_date, Some(day("2026-12-31")));
    assert_eq!(kept.module.as_deref(), Some("dora/4.0"));
    assert_eq!(
        kept.counts,
        RoiCounts {
            functions: 2,
            providers: 2,
            service_links: 1,
            assessments: 1,
        }
    );
    assert_eq!(kept.warnings, package(LEI).warnings);
    assert_eq!(
        reader.roi_functions("imp-1").unwrap(),
        [function(2, "F1"), bare_function(3)]
    );
    assert_eq!(
        reader.roi_providers("imp-1").unwrap(),
        [provider(2), person(3)]
    );
    assert_eq!(
        reader.roi_service_links("imp-1").unwrap(),
        [service_link(2)]
    );
    assert_eq!(reader.roi_assessments("imp-1").unwrap(), [assessment(2)]);
}

/// A package with no subject scope, date or module: a loose table file.
#[test]
fn an_import_of_a_loose_table_file_keeps_no_scope_date_or_module() {
    let (_dir, store) = fixture();
    let loose = RoiPackage {
        scope: None,
        ref_date: None,
        module: None,
        providers: Vec::new(),
        service_links: Vec::new(),
        assessments: Vec::new(),
        warnings: Vec::new(),
        ..package(LEI)
    };

    record(&store, &import("imp-1", "aa11", SECOND_NS), &loose);

    let imports = store.read_only().unwrap().roi_imports(Some(LEI)).unwrap();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].scope, None);
    assert_eq!(imports[0].ref_date, None);
    assert_eq!(imports[0].module, None);
    assert!(imports[0].warnings.is_empty());
    assert_eq!(
        imports[0].counts,
        RoiCounts {
            functions: 2,
            ..RoiCounts::default()
        }
    );
}

/// The same file for the same legal entity again is a duplicate: no row of
/// a template is kept twice. The lake keeps who sent it again and when,
/// under the id of the first import, so the register is in force again.
#[test]
fn the_same_file_for_the_same_entity_again_keeps_no_row_twice_and_keeps_when_it_was_sent() {
    let (_dir, store) = fixture();
    let first = import("imp-1", "aa11", SECOND_NS);
    record(&store, &first, &package(LEI));
    let before = rows(&store);
    let sent_again = RoiImport {
        file_name: "again.zip".to_string(),
        imported_by: "olga".to_string(),
        ..import("imp-2", "aa11", 2 * SECOND_NS)
    };

    let again = record(&store, &sent_again, &package(LEI));

    assert_eq!(
        again,
        RoiImportOutcome::Duplicate {
            import_id: "imp-1".to_string()
        }
    );
    let mut expected = before.clone();
    expected[0].1 += 1;
    assert_eq!(rows(&store), expected);
    let reader = store.read_only().unwrap();
    assert!(reader.roi_functions("imp-2").unwrap().is_empty());
    let sent = reader.roi_imports(Some(LEI)).unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].import, first);
    assert_eq!(
        sent[1].import,
        RoiImport {
            import_id: "imp-1".to_string(),
            ..sent_again
        }
    );
    assert_eq!(
        (sent[1].counts, &sent[1].ref_date, &sent[1].warnings),
        (sent[0].counts, &sent[0].ref_date, &sent[0].warnings)
    );
}

/// Removing an import takes away each row of it, also each time it was
/// sent again, and no row of another import.
#[test]
fn removing_an_import_removes_every_row_of_it_and_no_other() {
    let (_dir, store) = fixture();
    record(&store, &import("imp-2", "bb22", SECOND_NS), &package(LEI));
    let only_the_other = rows(&store);
    record(
        &store,
        &import("imp-1", "aa11", 2 * SECOND_NS),
        &package(LEI),
    );
    record(
        &store,
        &import("imp-3", "aa11", 3 * SECOND_NS),
        &package(LEI),
    );

    let removed = store.writer().unwrap().remove_roi_import("imp-1").unwrap();
    let removed_again = store.writer().unwrap().remove_roi_import("imp-1").unwrap();

    assert_eq!(removed.as_deref(), Some(LEI));
    assert_eq!(removed_again, None);
    assert_eq!(rows(&store), only_the_other);
    let reader = store.read_only().unwrap();
    let ids: Vec<String> = reader
        .roi_imports(None)
        .unwrap()
        .into_iter()
        .map(|kept| kept.import.import_id)
        .collect();
    assert_eq!(ids, ["imp-2"]);
    assert_eq!(reader.roi_functions("imp-2").unwrap().len(), 2);
}

#[test]
fn the_same_file_for_another_entity_or_another_file_is_a_new_import() {
    let (_dir, store) = fixture();
    record(&store, &import("imp-1", "aa11", SECOND_NS), &package(LEI));

    let other_entity = record(
        &store,
        &import("imp-2", "aa11", 2 * SECOND_NS),
        &package(OTHER_LEI),
    );
    let other_file = record(
        &store,
        &import("imp-3", "bb22", 3 * SECOND_NS),
        &package(LEI),
    );

    assert_eq!(other_entity, RoiImportOutcome::Created);
    assert_eq!(other_file, RoiImportOutcome::Created);
    let reader = store.read_only().unwrap();
    let ids = |lei: Option<&str>| -> Vec<String> {
        reader
            .roi_imports(lei)
            .unwrap()
            .into_iter()
            .map(|kept| kept.import.import_id)
            .collect()
    };
    assert_eq!(ids(None), ["imp-1", "imp-2", "imp-3"]);
    assert_eq!(ids(Some(LEI)), ["imp-1", "imp-3"]);
    assert_eq!(ids(Some(OTHER_LEI)), ["imp-2"]);
    assert_eq!(reader.roi_functions("imp-3").unwrap().len(), 2);
}

/// The rows of an import come back in the order of their lines, whatever
/// the order the writer got them in.
#[test]
fn the_rows_of_an_import_read_in_the_order_of_their_lines() {
    let (_dir, store) = fixture();
    let shuffled = RoiPackage {
        functions: vec![function(7, "F7"), function(3, "F3"), function(5, "F5")],
        ..package(LEI)
    };

    record(&store, &import("imp-1", "aa11", SECOND_NS), &shuffled);

    let codes: Vec<Option<String>> = store
        .read_only()
        .unwrap()
        .roi_functions("imp-1")
        .unwrap()
        .into_iter()
        .map(|row| row.code)
        .collect();
    assert_eq!(codes, [text("F3"), text("F5"), text("F7")]);
}

fn write_raw(store: &Store, sql: &str) {
    duckdb::Connection::open(store.path())
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

/// A row this build cannot read is refused with an error, never read as
/// something else.
#[test]
fn a_stored_row_that_does_not_hold_fails_the_read() {
    for (sql, read) in [
        (
            "UPDATE roi_imports SET warnings_json = 'not json'",
            "imports",
        ),
        ("UPDATE roi_imports SET function_rows = -1", "imports"),
        ("UPDATE roi_functions SET rto_hours = -1", "functions"),
        (
            "UPDATE roi_functions SET rpo_hours = 4294967296",
            "functions",
        ),
    ] {
        let (_dir, store) = fixture();
        record(&store, &import("imp-1", "aa11", SECOND_NS), &package(LEI));
        write_raw(&store, sql);
        let reader = store.read_only().unwrap();
        let error = match read {
            "functions" => reader.roi_functions("imp-1").err(),
            _ => reader.roi_imports(None).err(),
        };
        let message = error
            .unwrap_or_else(|| panic!("read after {sql}"))
            .to_string();
        assert!(
            message.starts_with("internal store error: stored RoI import imp-1"),
            "{sql}: {message}"
        );
    }
}
