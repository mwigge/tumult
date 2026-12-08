//! `tumult roi import`: the reader of a register of information. It takes
//! an EBA report package as a zip or a folder, or one table file, reads
//! each table by its header, keeps the raw EBA codes, drops or hashes the
//! personal data, and refuses a file that could harm the daemon.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use sha2::{Digest, Sha256};
use tumult_compliance::dora::roi::import::{self, Imported, Limits, Refusal};
use tumult_lake::{RoiFunction, RoiPackage};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const LEI: &str = "529900T8BM49AURSDO55";
const PACKAGE: &str = "529900T8BM49AURSDO55.IND_SE_DORA010100_DORA_2026-12-31_20270115120000000";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/roi/package")
}

/// The files of the fixture package, by their path in it.
fn fixture_files() -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for folder in ["META-INF", "reports"] {
        let mut names: Vec<String> = std::fs::read_dir(fixture().join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        for name in names {
            let bytes = std::fs::read(fixture().join(folder).join(&name)).unwrap();
            files.push((format!("{folder}/{name}"), bytes));
        }
    }
    files
}

/// A zip of `files`, deflated, each under `prefix`.
fn zip_of(prefix: &str, files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (path, bytes) in files {
        zip.start_file(format!("{prefix}{path}"), options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The fixture as the zip a tool for the register makes: the files under
/// a folder named as the package.
fn package_zip() -> Vec<u8> {
    zip_of(&format!("{PACKAGE}/"), &fixture_files())
}

fn read(name: &str, bytes: &[u8], lei: Option<&str>) -> Result<Imported, Refusal> {
    import::read(name, bytes, lei, &Limits::DEFAULT)
}

fn imported(name: &str, bytes: &[u8], lei: Option<&str>) -> Imported {
    read(name, bytes, lei).unwrap_or_else(|refusal| panic!("{name}: {refusal}"))
}

fn refused(name: &str, bytes: &[u8], lei: Option<&str>) -> Refusal {
    match read(name, bytes, lei) {
        Ok(imported) => panic!("{name} was read: {imported:?}"),
        Err(refusal) => refusal,
    }
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

/// A cell as the reader keeps it: `None` when it is empty.
fn text(value: &str) -> Option<String> {
    Some(value.to_string()).filter(|text| !text.is_empty())
}

/// A code as the reader keeps a personal one: `sha256:` and its hash.
fn hashed(value: &str) -> Option<String> {
    let digest = Sha256::digest(value.as_bytes())
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    text(&format!("sha256:{digest}"))
}

/// The warnings of `package` about its rows, without those about its
/// header.
fn row_warnings(package: &RoiPackage) -> Vec<&str> {
    package
        .warnings
        .iter()
        .map(String::as_str)
        .filter(|warning| warning.contains(" line "))
        .collect()
}

/// The header of `B_06.01` with every column.
const B0601_HEADER: &str = "c0010,c0020,c0030,c0040,c0050,c0060,c0070,c0080,c0090,c0100\n";

fn fixture_table(name: &str) -> Vec<u8> {
    std::fs::read(fixture().join("reports").join(name)).unwrap()
}

/// The two functions of the fixture, as typed rows.
fn fixture_functions() -> Vec<RoiFunction> {
    vec![
        RoiFunction {
            line: 2,
            code: text("F1"),
            activity: text("eba_TA:x28"),
            name: text("Card payments"),
            lei: text(LEI),
            criticality: text("eba_BT:x28"),
            reasons: text("Customers pay by card, day and night"),
            assessed_on: Some(day("2026-09-01")),
            rto_hours: Some(2),
            rpo_hours: Some(1),
            impact: text("eba_ZZ:x793"),
            redacted: false,
        },
        RoiFunction {
            line: 3,
            code: text("F2"),
            activity: text("eba_TA:x276"),
            name: text("Payroll"),
            lei: text(LEI),
            criticality: text("eba_BT:x21"),
            reasons: None,
            assessed_on: Some(day("9999-12-31")),
            rto_hours: Some(0),
            rpo_hours: Some(0),
            impact: text("eba_ZZ:x799"),
            redacted: false,
        },
    ]
}

// ---------------------------------------------------------------------------
// What a package gives

#[test]
fn a_package_zip_reads_into_the_typed_rows_of_four_templates() {
    let imported = imported("package.zip", &package_zip(), None);

    let package = &imported.package;
    assert_eq!(package.lei, LEI);
    assert_eq!(package.scope.as_deref(), Some("IND"));
    assert_eq!(package.ref_date, Some(day("2026-12-31")));
    assert_eq!(package.module.as_deref(), Some("dora/4.0"));
    assert_eq!(package.functions, fixture_functions());
    assert_eq!(package.providers.len(), 2);
    let firm = &package.providers[0];
    assert_eq!(firm.line, 2);
    assert_eq!(firm.code, text("549300CLOUDPROVIDR38"));
    assert_eq!(firm.code_type, text("eba_qCO:qx2000"));
    assert_eq!(firm.other_code, text("DE123456789"));
    assert_eq!(firm.other_code_type, text("eba_qCO:qx2004"));
    assert_eq!(firm.legal_name, text("Cloud Provider GmbH"));
    assert_eq!(firm.latin_name, text("Cloud Provider GmbH"));
    assert_eq!(firm.person_type, text("eba_CT:x212"));
    assert_eq!(firm.hq_country, text("eba_GA:DE"));
    assert_eq!(firm.parent_code, text("549300CLOUDPARENT036"));
    assert_eq!(firm.parent_code_type, text("eba_qCO:qx2000"));
    assert!(!firm.redacted);
    let link = &package.service_links[0];
    assert_eq!(package.service_links.len(), 2);
    assert_eq!(link.contract_ref, text("C-1"));
    assert_eq!(link.entity_lei, text(LEI));
    assert_eq!(link.provider_code, text("549300CLOUDPROVIDR38"));
    assert_eq!(link.provider_code_type, text("eba_qCO:qx2000"));
    assert_eq!(link.function_code, text("F1"));
    assert_eq!(link.service_type, text("eba_TA:S17"));
    assert_eq!(link.starts_on, Some(day("2024-01-01")));
    assert_eq!(link.ends_on, Some(day("9999-12-31")));
    assert_eq!(link.termination_reason, None);
    assert_eq!(link.provision_country, text("eba_GA:DE"));
    assert_eq!(link.stores_data, text("eba_BT:x28"));
    assert_eq!(link.storage_country, text("eba_GA:DE"));
    assert_eq!(link.processing_country, text("eba_GA:IE"));
    assert_eq!(link.sensitiveness, text("eba_ZZ:x792"));
    assert_eq!(link.reliance, text("eba_ZZ:x796"));
    assert!(!link.redacted);
    let assessment = &package.assessments[0];
    assert_eq!(package.assessments.len(), 1);
    assert_eq!(assessment.contract_ref, text("C-1"));
    assert_eq!(assessment.provider_code, text("549300CLOUDPROVIDR38"));
    assert_eq!(assessment.provider_code_type, text("eba_qCO:qx2000"));
    assert_eq!(assessment.service_type, text("eba_TA:S17"));
    assert_eq!(assessment.substitutability, text("eba_ZZ:x961"));
    assert_eq!(assessment.substitutability_reason, text("eba_ZZ:x963"));
    assert_eq!(assessment.last_audit_on, Some(day("2026-06-30")));
    assert_eq!(assessment.exit_plan, text("eba_BT:x28"));
    assert_eq!(assessment.reintegration, text("eba_ZZ:x966"));
    assert_eq!(assessment.discontinuing_impact, text("eba_ZZ:x793"));
    assert_eq!(assessment.alternatives, text("eba_BT:x28"));
    assert_eq!(imported.skipped, ["b_01.01.csv"]);
    assert_eq!(package.warnings, Vec::<String>::new());
}

/// The folder a tool for the register unpacks reads as the zip does: the
/// CLI packs it for the daemon.
#[test]
fn a_package_folder_reads_like_its_zip() {
    let from_zip = imported("package.zip", &package_zip(), None);

    let packed = import::pack_folder(&fixture(), &Limits::DEFAULT).unwrap();
    let from_folder = imported("package", &packed, None);

    assert_eq!(from_folder, from_zip);
}

/// The same folder packs to the same bytes each time, so an import of a
/// folder that did not change is a duplicate.
#[test]
fn a_folder_packs_to_the_same_bytes_each_time() {
    let first = import::pack_folder(&fixture(), &Limits::DEFAULT).unwrap();
    let second = import::pack_folder(&fixture(), &Limits::DEFAULT).unwrap();

    assert_eq!(first, second);
}

#[test]
fn a_package_without_its_folder_name_reads_the_same() {
    let flat = zip_of("", &fixture_files());

    assert_eq!(
        imported("flat.zip", &flat, None),
        imported("package.zip", &package_zip(), None)
    );
}

#[test]
fn one_table_file_reads_for_the_legal_entity_it_is_given() {
    let imported = imported("b_06.01.csv", &fixture_table("b_06.01.csv"), Some(LEI));

    assert_eq!(
        imported.package,
        RoiPackage {
            lei: LEI.to_string(),
            functions: fixture_functions(),
            ..RoiPackage::default()
        }
    );
    assert!(imported.skipped.is_empty());
}

#[test]
fn the_name_of_a_table_file_is_read_in_any_case() {
    let upper = imported("B_06.01.CSV", &fixture_table("b_06.01.csv"), Some(LEI));

    assert_eq!(upper.package.functions, fixture_functions());
}

#[test]
fn each_of_the_four_tables_reads_as_one_table_file() {
    for (name, counts) in [
        ("b_06.01.csv", [2, 0, 0, 0]),
        ("b_05.01.csv", [0, 2, 0, 0]),
        ("b_02.02.csv", [0, 0, 2, 0]),
        ("b_07.01.csv", [0, 0, 0, 1]),
    ] {
        let package = imported(name, &fixture_table(name), Some(LEI)).package;
        let found = [
            package.functions.len(),
            package.providers.len(),
            package.service_links.len(),
            package.assessments.len(),
        ];
        assert_eq!(found, counts, "{name}");
    }
}

// ---------------------------------------------------------------------------
// The legal entity, the date and the module

#[test]
fn a_table_file_with_no_legal_entity_is_refused() {
    let refusal = refused("b_06.01.csv", &fixture_table("b_06.01.csv"), None);

    assert_eq!(
        refusal.to_string(),
        "a table file does not name its legal entity: give its LEI"
    );
}

#[test]
fn a_package_for_another_legal_entity_than_the_one_given_is_refused() {
    let other = "7245000TESTPARENT034";

    let refusal = refused("package.zip", &package_zip(), Some(other));

    assert_eq!(
        refusal.to_string(),
        format!("the package is the register of {LEI}, not of {other}")
    );
    assert!(read("package.zip", &package_zip(), Some(LEI)).is_ok());
}

#[test]
fn a_legal_entity_whose_lei_does_not_check_is_refused() {
    let refusal = refused(
        "b_06.01.csv",
        &fixture_table("b_06.01.csv"),
        Some("529900T8BM49AURSDO56"),
    );

    assert_eq!(
        refusal.to_string(),
        "'529900T8BM49AURSDO56' is not a valid LEI"
    );
}

/// `parameters.csv` with its two lines changed.
fn with_parameters(entity: &str, period: &str) -> Vec<u8> {
    let mut files = fixture_files();
    let parameters = format!("name,value\nentityID,{entity}\nrefPeriod,{period}\n");
    for (path, bytes) in &mut files {
        if path.ends_with("parameters.csv") {
            *bytes = parameters.clone().into_bytes();
        }
    }
    zip_of("", &files)
}

#[test]
fn the_entity_of_a_package_is_its_lei_and_scope() {
    let consolidated = with_parameters(&format!("rs:{LEI}.CON"), "2026-12-31");

    let package = imported("package.zip", &consolidated, None).package;

    assert_eq!(package.lei, LEI);
    assert_eq!(package.scope.as_deref(), Some("CON"));
    for (entity, period) in [
        (format!("rs:{LEI}.ALL"), "2026-12-31"),
        (format!("{LEI}.IND"), "2026-12-31"),
        (format!("rs:{LEI}"), "2026-12-31"),
        (format!("rs:{LEI}.IND"), "31.12.2026"),
    ] {
        let refusal = refused("package.zip", &with_parameters(&entity, period), None);
        assert!(
            refusal.to_string().starts_with("parameters.csv: "),
            "{entity} {period}: {refusal}"
        );
    }
}

#[test]
fn a_package_with_no_parameters_needs_the_lei_and_keeps_no_scope_or_date() {
    let files: Vec<(String, Vec<u8>)> = fixture_files()
        .into_iter()
        .filter(|(path, _)| !path.ends_with("parameters.csv"))
        .collect();
    let zip = zip_of("", &files);

    let refusal = refused("package.zip", &zip, None);
    let package = imported("package.zip", &zip, Some(LEI)).package;

    assert_eq!(
        refusal.to_string(),
        "the package has no parameters.csv, so it does not name its legal entity: give its LEI"
    );
    assert_eq!(package.scope, None);
    assert_eq!(package.ref_date, None);
    assert_eq!(package.functions, fixture_functions());
}

/// `report.json` with `extends` set to `extends`.
fn with_report(report: &str) -> Vec<u8> {
    let mut files = fixture_files();
    for (path, bytes) in &mut files {
        if path.ends_with("report.json") {
            *bytes = report.as_bytes().to_vec();
        }
    }
    zip_of("", &files)
}

#[test]
fn a_package_for_another_module_is_read_with_a_warning() {
    let report = r#"{"documentInfo": {"extends": [
        "http://www.eba.europa.eu/eu/fr/xbrl/crr/fws/dora/4.1/mod/dora.json"]}}"#;

    let package = imported("package.zip", &with_report(report), None).package;

    assert_eq!(package.module.as_deref(), Some("dora/4.1"));
    assert_eq!(
        package.warnings,
        ["report.json: the package is for module dora/4.1; Tumult reads the columns of dora/4.0"]
    );
}

#[test]
fn a_package_whose_report_names_no_dora_module_is_read_with_a_warning() {
    for report in [
        r#"{"documentInfo": {"extends": ["http://example.com/other.json"]}}"#,
        r#"{"documentInfo": {}}"#,
        "[]",
    ] {
        let package = imported("package.zip", &with_report(report), None).package;
        assert_eq!(package.module, None, "{report}");
        assert_eq!(
            package.warnings,
            ["report.json: the package names no DORA module"],
            "{report}"
        );
    }
    let refusal = refused("package.zip", &with_report("{not json"), None);
    assert!(
        refusal.to_string().starts_with("report.json is not JSON: "),
        "{refusal}"
    );
}

#[test]
fn a_package_with_no_report_is_read_with_a_warning() {
    let files: Vec<(String, Vec<u8>)> = fixture_files()
        .into_iter()
        .filter(|(path, _)| !path.ends_with("report.json"))
        .collect();

    let package = imported("package.zip", &zip_of("", &files), None).package;

    assert_eq!(package.module, None);
    assert_eq!(
        package.warnings,
        ["the package has no report.json, so its module is not known"]
    );
}

// ---------------------------------------------------------------------------
// Read by header

/// `table` with its columns in the order of `order`, given as indexes.
fn reorder(table: &str, order: &[usize]) -> String {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(table.as_bytes());
    let mut writer = csv::Writer::from_writer(Vec::new());
    for record in reader.records() {
        let record = record.unwrap();
        let cells: Vec<&str> = order.iter().map(|&i| &record[i]).collect();
        writer.write_record(&cells).unwrap();
    }
    String::from_utf8(writer.into_inner().unwrap()).unwrap()
}

#[test]
fn the_order_of_the_columns_does_not_change_what_is_read() {
    let table = String::from_utf8(fixture_table("b_06.01.csv")).unwrap();
    let reversed: Vec<usize> = (0..10).rev().collect();
    let rotated: Vec<usize> = (0..10).map(|i| (i + 3) % 10).collect();
    let swapped = [1, 0, 3, 2, 5, 4, 7, 6, 9, 8];

    for order in [reversed.as_slice(), rotated.as_slice(), &swapped] {
        let moved = reorder(&table, order);
        let package = imported("b_06.01.csv", moved.as_bytes(), Some(LEI)).package;
        assert_eq!(package.functions, fixture_functions(), "{order:?}");
    }
}

#[test]
fn a_header_is_read_in_any_case_with_a_byte_order_mark() {
    let table = String::from_utf8(fixture_table("b_06.01.csv")).unwrap();
    let marked = format!(
        "\u{feff}{}",
        table.replacen("c0010,c0020", "C0010, C0020 ", 1)
    );

    let package = imported("b_06.01.csv", marked.as_bytes(), Some(LEI)).package;

    assert_eq!(package.functions, fixture_functions());
}

#[test]
fn a_column_the_template_does_not_have_is_refused() {
    let table = "c0010,c0040,c0110\nF1,529900T8BM49AURSDO55,x\n";

    let refusal = refused("b_06.01.csv", table.as_bytes(), Some(LEI));

    assert_eq!(
        refusal.to_string(),
        "b_06.01.csv: column 'c0110' is not a column of B_06.01"
    );
}

#[test]
fn a_column_given_twice_is_refused() {
    let table = "c0010,c0040,c0010\nF1,529900T8BM49AURSDO55,F2\n";

    let refusal = refused("b_06.01.csv", table.as_bytes(), Some(LEI));

    assert_eq!(
        refusal.to_string(),
        "b_06.01.csv: column 'c0010' is given twice"
    );
}

#[test]
fn a_table_without_a_key_column_is_refused() {
    for (name, table, column) in [
        ("b_06.01.csv", "c0010,c0020\nF1,eba_TA:x28\n", "c0040"),
        ("b_05.01.csv", "c0020\neba_qCO:qx2000\n", "c0010"),
        ("b_07.01.csv", "c0010,c0020\nC-1,X\n", "c0040"),
    ] {
        let refusal = refused(name, table.as_bytes(), Some(LEI));
        assert_eq!(
            refusal.to_string(),
            format!("{name}: the key column {column} is missing"),
        );
    }
}

#[test]
fn a_column_that_is_not_a_key_may_be_left_out_with_a_warning() {
    let table = "c0010,c0040\nF1,529900T8BM49AURSDO55\n";

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    assert_eq!(package.functions.len(), 1);
    assert_eq!(package.functions[0].code, text("F1"));
    assert_eq!(package.functions[0].activity, None);
    assert_eq!(
        package.warnings,
        ["b_06.01.csv: no column c0020, c0030, c0050, c0060, c0070, c0080, c0090, c0100; their cells read as empty"]
    );
}

#[test]
fn a_row_with_a_cell_too_many_is_refused_with_its_line() {
    let table = "c0010,c0040\nF1,529900T8BM49AURSDO55\nF2,529900T8BM49AURSDO55,extra\n";

    let refusal = refused("b_06.01.csv", table.as_bytes(), Some(LEI));

    assert!(
        refusal.to_string().starts_with("b_06.01.csv line 3: "),
        "{refusal}"
    );
}

#[test]
fn a_table_that_is_not_utf_8_is_refused() {
    let table = b"c0010,c0040,c0030\nF1,529900T8BM49AURSDO55,Caf\xe9\n";

    let refusal = refused("b_06.01.csv", table, Some(LEI));

    assert_eq!(refusal.to_string(), "b_06.01.csv is not UTF-8");
}

// ---------------------------------------------------------------------------
// Data faults are kept, with a warning

#[test]
fn an_unknown_code_is_kept_as_it_is_with_a_warning() {
    let table = "\
c0010,c0020,c0040,c0050,c0100
F1,eba_TA:x9999,529900T8BM49AURSDO55,eba_BT:x30,eba_ZZ:x800
F2,eba_TA:x28,529900T8BM49AURSDO55,eba_BT:x28,eba_ZZ:x791
";

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    let first = &package.functions[0];
    assert_eq!(first.activity, text("eba_TA:x9999"));
    assert_eq!(first.criticality, text("eba_BT:x30"));
    assert_eq!(first.impact, text("eba_ZZ:x800"));
    assert_eq!(
        row_warnings(&package),
        [
            "b_06.01.csv line 2: c0020 'eba_TA:x9999' is not a licensed activity of the EBA list",
            "b_06.01.csv line 2: c0050 'eba_BT:x30' is not a criticality of the EBA list",
            "b_06.01.csv line 2: c0100 'eba_ZZ:x800' is not an impact of the EBA list",
        ]
    );
}

#[test]
fn unknown_codes_of_providers_services_and_assessments_are_kept_with_a_warning() {
    let providers =
        "c0010,c0020,c0040,c0070,c0120\nX1,eba_qCO:qx9,eba_qCO:qx8,eba_CT:x9,eba_qCO:qx7\n";
    let links = "c0010,c0020,c0030,c0040,c0050,c0060,c0130,c0150,c0160\nC-1,L,X1,eba_qCO:qx2000,F1,eba_TA:S20,eba_GA:SE,eba_GA:SE,eba_GA:SE\n";
    let assessments = "c0010,c0020,c0030,c0040\nC-1,X1,eba_qCO:qx6,eba_TA:S00\n";

    let warnings = |name: &str, table: &str| -> Vec<String> {
        let package = imported(name, table.as_bytes(), Some(LEI)).package;
        row_warnings(&package)
            .into_iter()
            .map(str::to_string)
            .collect()
    };

    assert_eq!(
        warnings("b_05.01.csv", providers),
        [
            "b_05.01.csv line 2: c0020 'eba_qCO:qx9' is not a type of code of the EBA list; the code is kept as its hash",
            "b_05.01.csv line 2: c0040 'eba_qCO:qx8' is not a type of code of the EBA list",
            "b_05.01.csv line 2: c0070 'eba_CT:x9' is not a type of person of the EBA list; the names are not kept",
            "b_05.01.csv line 2: c0120 'eba_qCO:qx7' is not a type of code of the EBA list",
        ]
    );
    assert_eq!(
        warnings("b_02.02.csv", links),
        ["b_02.02.csv line 2: c0060 'eba_TA:S20' is not a type of ICT service of the EBA list"]
    );
    assert_eq!(
        warnings("b_07.01.csv", assessments),
        [
            "b_07.01.csv line 2: c0030 'eba_qCO:qx6' is not a type of code of the EBA list; the code is kept as its hash",
            "b_07.01.csv line 2: c0040 'eba_TA:S00' is not a type of ICT service of the EBA list",
        ]
    );
}

#[test]
fn a_date_or_an_hour_that_does_not_read_is_left_empty_with_a_warning() {
    let table = "\
c0010,c0040,c0070,c0080,c0090
F1,529900T8BM49AURSDO55,1 September 2026,two,-1
F2,529900T8BM49AURSDO55,2026-02-30,4294967296,1.5
";

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    for function in &package.functions {
        assert_eq!(function.assessed_on, None);
        assert_eq!(function.rto_hours, None);
        assert_eq!(function.rpo_hours, None);
    }
    assert_eq!(
        row_warnings(&package),
        [
            "b_06.01.csv line 2: c0070 '1 September 2026' is not a date like 2026-12-31",
            "b_06.01.csv line 2: c0080 'two' is not a whole number of hours",
            "b_06.01.csv line 2: c0090 '-1' is not a whole number of hours",
            "b_06.01.csv line 3: c0070 '2026-02-30' is not a date like 2026-12-31",
            "b_06.01.csv line 3: c0080 '4294967296' is not a whole number of hours",
            "b_06.01.csv line 3: c0090 '1.5' is not a whole number of hours",
        ]
    );
}

#[test]
fn the_dates_of_services_and_assessments_that_do_not_read_are_left_empty() {
    let links = "c0010,c0020,c0030,c0050,c0060,c0070,c0080,c0130,c0150,c0160\nC-1,L,X1,F1,eba_TA:S01,soon,later,eba_GA:SE,eba_GA:SE,eba_GA:SE\n";
    let assessments = "c0010,c0020,c0040,c0070\nC-1,X1,eba_TA:S01,never\n";

    let links = imported("b_02.02.csv", links.as_bytes(), Some(LEI)).package;
    let assessments = imported("b_07.01.csv", assessments.as_bytes(), Some(LEI)).package;

    assert_eq!(links.service_links[0].starts_on, None);
    assert_eq!(links.service_links[0].ends_on, None);
    assert_eq!(row_warnings(&links).len(), 2);
    assert_eq!(assessments.assessments[0].last_audit_on, None);
    assert_eq!(
        row_warnings(&assessments),
        ["b_07.01.csv line 2: c0070 'never' is not a date like 2026-12-31"]
    );
}

#[test]
fn an_empty_or_repeated_key_is_kept_with_a_warning() {
    let table = "\
c0010,c0040,c0030
F1,529900T8BM49AURSDO55,First
,529900T8BM49AURSDO55,No code
F1,529900T8BM49AURSDO55,Again
F2,,No entity
F1,529900T8BM49AURSDO55,Third
";

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    assert_eq!(package.functions.len(), 5);
    assert_eq!(
        row_warnings(&package),
        [
            "b_06.01.csv line 3: key column c0010 is empty",
            "b_06.01.csv line 4: the key of line 2 again (and 1 more row)",
            "b_06.01.csv line 5: key column c0040 is empty",
        ]
    );
}

#[test]
fn the_same_warning_on_many_rows_is_given_once_with_a_count() {
    let mut table = String::from(B0601_HEADER);
    for n in 1..=5 {
        let _ = writeln!(table, "F{n},,,529900T8BM49AURSDO55,eba_BT:x30,,,,,");
    }

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    assert_eq!(
        package.warnings,
        ["b_06.01.csv line 2: c0050 'eba_BT:x30' is not a criticality of the EBA list (and 4 more rows)"]
    );
}

#[test]
fn at_most_one_hundred_warnings_are_given() {
    let mut table = String::from(B0601_HEADER);
    for n in 1..=150 {
        let _ = writeln!(table, "F{n},eba_TA:y{n},,529900T8BM49AURSDO55,,,,,,");
    }

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    assert_eq!(package.functions.len(), 150);
    assert_eq!(package.warnings.len(), 101);
    assert_eq!(
        package.warnings[99],
        "b_06.01.csv line 101: c0020 'eba_TA:y100' is not a licensed activity of the EBA list"
    );
    assert_eq!(package.warnings[100], "and 50 more warnings");
}

#[test]
fn exactly_one_hundred_warnings_are_all_given() {
    let mut table = String::from(B0601_HEADER);
    for n in 1..=100 {
        let _ = writeln!(table, "F{n},eba_TA:y{n},,529900T8BM49AURSDO55,,,,,,");
    }

    let package = imported("b_06.01.csv", table.as_bytes(), Some(LEI)).package;

    assert_eq!(package.warnings.len(), 100);
}

// ---------------------------------------------------------------------------
// Personal data

#[test]
fn a_provider_that_is_a_person_keeps_no_name_and_only_hashes_of_its_codes() {
    let package = imported("package.zip", &package_zip(), None).package;

    let person = &package.providers[1];
    assert_eq!(person.code, hashed("NIN-0000-EXAMPLE"));
    assert_eq!(person.code_type, text("eba_qCO:qx2001"));
    assert_eq!(person.other_code, hashed("P1234567"));
    assert_eq!(person.other_code_type, text("eba_qCO:qx2005"));
    assert_eq!(person.legal_name, None);
    assert_eq!(person.latin_name, None);
    assert_eq!(person.person_type, text("eba_CT:x213"));
    assert_eq!(person.hq_country, text("eba_GA:SE"));
    assert!(person.redacted);
    let contract = &package.service_links[1];
    assert_eq!(contract.provider_code, hashed("NIN-0000-EXAMPLE"));
    assert!(contract.redacted);
    let everything = format!("{package:?}");
    for personal in ["NIN-0000-EXAMPLE", "P1234567", "Kim Example"] {
        assert!(!everything.contains(personal), "{personal}");
    }
}

/// The code of an individual is hashed in every table, whatever its type,
/// so the rows still join.
#[test]
fn the_code_of_an_individual_is_hashed_in_every_table() {
    let providers = "c0010,c0020,c0050,c0070\nDE999999999,eba_qCO:qx2004,Sam Example,eba_CT:x213\n";
    let links = "c0010,c0020,c0030,c0040,c0050,c0060,c0130,c0150,c0160\nC-9,L,DE999999999,eba_qCO:qx2004,F1,eba_TA:S15,,,\n";
    let assessments = "c0010,c0020,c0030,c0040\nC-9,DE999999999,eba_qCO:qx2004,eba_TA:S15\n";
    let zip = zip_of(
        "",
        &[
            ("reports/b_05.01.csv".to_string(), providers.into()),
            ("reports/b_02.02.csv".to_string(), links.into()),
            ("reports/b_07.01.csv".to_string(), assessments.into()),
        ],
    );

    let package = imported("package.zip", &zip, Some(LEI)).package;

    assert_eq!(package.providers[0].code, hashed("DE999999999"));
    assert_eq!(package.providers[0].legal_name, None);
    assert_eq!(
        package.service_links[0].provider_code,
        hashed("DE999999999")
    );
    assert!(package.service_links[0].redacted);
    assert_eq!(package.assessments[0].provider_code, hashed("DE999999999"));
    assert!(package.assessments[0].redacted);
}

#[test]
fn a_code_of_a_firm_is_kept_and_a_personal_code_type_is_hashed_anywhere() {
    let links = "\
c0010,c0020,c0030,c0040,c0050,c0060,c0130,c0150,c0160
C-1,L,549300CLOUDPROVIDR38,eba_qCO:qx2000,F1,eba_TA:S17,,,
C-2,L,P7654321,eba_qCO:qx2005,F1,eba_TA:S15,,,
C-3,L,X-3,,F1,eba_TA:S15,,,
";

    let package = imported("b_02.02.csv", links.as_bytes(), Some(LEI)).package;

    let codes: Vec<(Option<String>, bool)> = package
        .service_links
        .iter()
        .map(|link| (link.provider_code.clone(), link.redacted))
        .collect();
    assert_eq!(
        codes,
        [
            (text("549300CLOUDPROVIDR38"), false),
            (hashed("P7654321"), true),
            (hashed("X-3"), true),
        ]
    );
}

#[test]
fn the_parent_code_of_a_provider_is_hashed_when_its_type_names_a_person() {
    let providers = "\
c0010,c0020,c0050,c0070,c0110,c0120
549300CLOUDPROVIDR38,eba_qCO:qx2000,Cloud Provider GmbH,eba_CT:x212,P1111111,eba_qCO:qx2005
";

    let package = imported("b_05.01.csv", providers.as_bytes(), Some(LEI)).package;

    let firm = &package.providers[0];
    assert_eq!(firm.code, text("549300CLOUDPROVIDR38"));
    assert_eq!(firm.legal_name, text("Cloud Provider GmbH"));
    assert_eq!(firm.parent_code, hashed("P1111111"));
    assert!(firm.redacted);
}

#[test]
fn a_provider_with_no_type_of_person_keeps_no_name() {
    let providers =
        "c0010,c0020,c0050,c0060\n549300CLOUDPROVIDR38,eba_qCO:qx2000,Kim Example,Kim Example\n";

    let package = imported("b_05.01.csv", providers.as_bytes(), Some(LEI)).package;

    let provider = &package.providers[0];
    assert_eq!(provider.code, text("549300CLOUDPROVIDR38"));
    assert_eq!(provider.legal_name, None);
    assert_eq!(provider.latin_name, None);
    assert!(provider.redacted);
}

#[test]
fn an_email_address_in_a_text_is_removed() {
    let package = imported("package.zip", &package_zip(), None).package;
    let functions = "\
c0010,c0040,c0030,c0060
F1,529900T8BM49AURSDO55,Payments of ops@example.com,Ask kim.example@mail.example.org or the desk
F2,529900T8BM49AURSDO55,Payments @ night,No address at all: @example.com or ops@localhost
";

    let read = imported("b_06.01.csv", functions.as_bytes(), Some(LEI)).package;

    let alternatives = &package.assessments[0];
    assert_eq!(
        alternatives.alternatives_text,
        text("Other Cloud AB [email removed]")
    );
    assert!(alternatives.redacted);
    let first = &read.functions[0];
    assert_eq!(first.name, text("Payments of [email removed]"));
    assert_eq!(first.reasons, text("Ask [email removed] or the desk"));
    assert!(first.redacted);
    let second = &read.functions[1];
    assert_eq!(second.name, text("Payments @ night"));
    assert_eq!(
        second.reasons,
        text("No address at all: @example.com or ops@localhost")
    );
    assert!(!second.redacted);
}

// ---------------------------------------------------------------------------
// Guards

#[test]
fn the_default_limits_are_64_mib_in_64_entries_and_512_mib_unpacked() {
    assert_eq!(
        Limits::DEFAULT,
        Limits {
            file_bytes: 64 * 1024 * 1024,
            entries: 64,
            unpacked_bytes: 512 * 1024 * 1024,
        }
    );
}

fn small(file_bytes: u64, entries: usize, unpacked_bytes: u64) -> Limits {
    Limits {
        file_bytes,
        entries,
        unpacked_bytes,
    }
}

#[test]
fn a_file_larger_than_the_limit_is_refused() {
    let zip = package_zip();
    let size = zip.len() as u64;

    let at_limit = import::read("package.zip", &zip, None, &small(size, 64, 1 << 20));
    let over = import::read("package.zip", &zip, None, &small(size - 1, 64, 1 << 20));
    let table = import::read(
        "b_06.01.csv",
        &fixture_table("b_06.01.csv"),
        Some(LEI),
        &small(10, 64, 1 << 20),
    );

    assert!(at_limit.is_ok());
    assert_eq!(
        over.unwrap_err().to_string(),
        format!(
            "the file is {size} bytes, more than the {} bytes an import reads",
            size - 1
        )
    );
    assert!(matches!(table, Err(Refusal::TooLarge { limit: 10, .. })));
}

/// A zip bomb: a small file that unpacks to far more than the limit. The
/// reader stops at the limit and keeps nothing.
#[test]
fn a_zip_bomb_is_refused_at_the_unpacked_limit() {
    let zeros = vec![b'0'; 4 * 1024 * 1024];
    let mut files = fixture_files();
    files.push(("reports/b_02.01.csv".to_string(), zeros));
    let bomb = zip_of("", &files);
    assert!(bomb.len() < 64 * 1024, "{} bytes", bomb.len());

    let refusal = import::read("bomb.zip", &bomb, None, &small(1 << 20, 64, 1 << 20)).unwrap_err();

    assert_eq!(
        refusal.to_string(),
        "the package unpacks to more than 1048576 bytes"
    );
}

#[test]
fn a_package_that_unpacks_to_exactly_the_limit_is_read() {
    let files = fixture_files();
    let unpacked: u64 = files.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    let zip = zip_of("", &files);

    let at_limit = import::read("package.zip", &zip, None, &small(1 << 20, 64, unpacked));
    let under = import::read("package.zip", &zip, None, &small(1 << 20, 64, unpacked - 1));

    assert!(at_limit.is_ok());
    assert!(matches!(under, Err(Refusal::TooMuchUnpacked { .. })));
}

#[test]
fn a_package_with_more_entries_than_the_limit_is_refused() {
    let zip = package_zip();
    let entries = fixture_files().len();

    let at_limit = import::read("package.zip", &zip, None, &small(1 << 20, entries, 1 << 20));
    let over = import::read(
        "package.zip",
        &zip,
        None,
        &small(1 << 20, entries - 1, 1 << 20),
    );

    assert!(at_limit.is_ok());
    assert_eq!(
        over.unwrap_err().to_string(),
        format!("the package holds more than {} entries", entries - 1)
    );
}

#[test]
fn a_path_that_leaves_the_package_is_refused() {
    for path in [
        "../reports/b_06.01.csv",
        "reports/../../b_06.01.csv",
        "/reports/b_06.01.csv",
        "reports\\..\\b_06.01.csv",
    ] {
        let zip = zip_of("", &[(path.to_string(), fixture_table("b_06.01.csv"))]);
        let refusal = refused("evil.zip", &zip, Some(LEI));
        assert_eq!(
            refusal.to_string(),
            format!("'{path}' is a path outside the package"),
            "{path}"
        );
    }
}

#[test]
fn a_symbolic_link_in_a_zip_is_refused() {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.add_symlink(
        "reports/b_06.01.csv",
        "/etc/passwd",
        SimpleFileOptions::default(),
    )
    .unwrap();
    let zip = zip.finish().unwrap().into_inner();

    let refusal = refused("evil.zip", &zip, Some(LEI));

    assert_eq!(
        refusal.to_string(),
        "'reports/b_06.01.csv' is a symbolic link; a package holds files and folders only"
    );
}

#[test]
fn a_file_that_is_not_part_of_a_dora_package_is_refused() {
    let mut files = fixture_files();
    files.push(("reports/b_42.01.csv".to_string(), b"c0010\nx\n".to_vec()));

    let refusal = refused("package.zip", &zip_of("", &files), None);

    assert_eq!(
        refusal.to_string(),
        "'reports/b_42.01.csv' is not a file of an EBA report package for DORA"
    );
}

#[test]
fn a_table_file_that_tumult_does_not_read_is_refused() {
    for name in ["b_01.01.csv", "notes.csv", "b_06.01.txt"] {
        let refusal = refused(name, b"c0010\nx\n", Some(LEI));
        assert_eq!(
            refusal.to_string(),
            format!(
                "'{name}' is not a table Tumult reads: give b_02.02.csv, b_05.01.csv, \
                 b_06.01.csv or b_07.01.csv, or the package"
            ),
            "{name}"
        );
    }
}

#[test]
fn a_file_given_twice_in_a_package_is_refused() {
    let mut files = fixture_files();
    files.push((
        "other/b_06.01.csv".to_string(),
        fixture_table("b_06.01.csv"),
    ));

    let refusal = refused("package.zip", &zip_of("", &files), None);

    assert_eq!(refusal.to_string(), "the package holds b_06.01.csv twice");
}

#[test]
fn a_package_with_no_table_that_tumult_reads_is_refused() {
    let files: Vec<(String, Vec<u8>)> = fixture_files()
        .into_iter()
        .filter(|(path, _)| !path.contains("/b_0") || path.ends_with("b_01.01.csv"))
        .collect();

    let refusal = refused("package.zip", &zip_of("", &files), None);

    assert_eq!(
        refusal.to_string(),
        "the package holds none of the tables Tumult reads: b_02.02.csv, b_05.01.csv, \
         b_06.01.csv or b_07.01.csv"
    );
}

#[test]
fn a_file_that_says_it_is_a_zip_and_is_not_is_refused() {
    let mut broken = package_zip();
    broken.truncate(broken.len() / 2);

    let refusal = refused("package.zip", &broken, None);

    assert!(
        refusal.to_string().starts_with("not a zip file: "),
        "{refusal}"
    );
}

#[test]
fn folders_of_a_zip_are_passed_over() {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.add_directory("reports/", SimpleFileOptions::default())
        .unwrap();
    zip.start_file("reports/b_06.01.csv", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&fixture_table("b_06.01.csv")).unwrap();
    let zip = zip.finish().unwrap().into_inner();

    let package = imported("package.zip", &zip, Some(LEI)).package;

    assert_eq!(package.functions, fixture_functions());
}

// ---------------------------------------------------------------------------
// A folder

/// A copy of the fixture in a temp dir, to change.
fn folder_copy() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, bytes) in fixture_files() {
        let target = dir.path().join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, bytes).unwrap();
    }
    dir
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_in_a_folder_is_refused() {
    let dir = folder_copy();
    let link = dir.path().join("reports/b_07.01.csv");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", &link).unwrap();

    let refusal = import::pack_folder(dir.path(), &Limits::DEFAULT).unwrap_err();

    assert_eq!(
        refusal.to_string(),
        "'reports/b_07.01.csv' is a symbolic link; a package holds files and folders only"
    );
}

#[test]
fn a_folder_is_held_to_the_same_limits() {
    let dir = folder_copy();
    let entries = fixture_files().len() + 2;
    let unpacked: u64 = fixture_files().iter().map(|(_, b)| b.len() as u64).sum();

    let at_limit = import::pack_folder(dir.path(), &small(1 << 20, entries, unpacked));
    let too_many = import::pack_folder(dir.path(), &small(1 << 20, entries - 1, unpacked));
    let too_big = import::pack_folder(dir.path(), &small(1 << 20, entries, unpacked - 1));

    assert!(at_limit.is_ok());
    assert!(matches!(too_many, Err(Refusal::TooManyEntries { .. })));
    assert!(matches!(too_big, Err(Refusal::TooMuchUnpacked { .. })));
}

#[test]
fn a_folder_with_a_stray_file_is_refused() {
    let dir = folder_copy();
    std::fs::write(dir.path().join("reports/notes.txt"), "hello").unwrap();

    let refusal = import::pack_folder(dir.path(), &Limits::DEFAULT).unwrap_err();

    assert_eq!(
        refusal.to_string(),
        "'reports/notes.txt' is not a file of an EBA report package for DORA"
    );
}

#[test]
fn a_folder_that_does_not_exist_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");

    let refusal = import::pack_folder(&missing, &Limits::DEFAULT).unwrap_err();

    assert!(refusal.to_string().starts_with("cannot read "), "{refusal}");
}
