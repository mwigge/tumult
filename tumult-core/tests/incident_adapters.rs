//! The adapters of incident reports (DORA gap G8): a report as
//! Finansinspektionen (Sweden) or the CSSF (Luxembourg) takes it, made into
//! a file of `tumult.incidents/v1`.
//!
//! The fixtures in `tests/fixtures/incidents` are small sample files made
//! from the published schemas (their sources are in the README there). Each
//! maps to the file kept in `tests/golden/incidents`; when a mapping changes
//! on purpose, `TUMULT_BLESS=1` writes the kept files again.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tumult_core::compliance::incidents::adapters::{
    cssf_dictir_v1, fi_se_v2, Adapted, CssfKey, Options, CSSF_DICTIR_V1_SECTIONS, CSSF_VALUES,
    FI_SE_V2_KEYS, FI_SE_V2_ROW_KEYS, FI_SE_V2_SCHEMAS,
};
use tumult_core::compliance::incidents::{
    field, parse, FieldKind, IncidentFileError, Report, SourceFormat, Stage, FIELDS,
};

const LEI: &str = "529900T8BM49AURSDO55";
/// Another affected entity, with valid check digits.
const OTHER_LEI: &str = "5299000AFFECTEDBSE93";
/// An entity that reports for others, with valid check digits.
const SUBMITTER_LEI: &str = "5299000SUBMITTERSE43";
/// The table of affected entities of a file of FI.
const ROWS: &str = "DYN-ROWS-Initial_report_affectedEntities";
const SECOND_NS: i64 = 1_000_000_000;

type Adapter = fn(&[u8], &Options) -> Result<Adapted, IncidentFileError>;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/incidents")
}

fn fixture(name: &str) -> Value {
    let text = std::fs::read(fixtures().join(name)).unwrap();
    serde_json::from_slice(&text).unwrap()
}

/// The options of a file that names neither its entity nor its incident.
fn naming(lei: &str, reference: &str) -> Options {
    Options {
        lei: Some(lei.into()),
        reference: Some(reference.into()),
        submitted_at_ns: None,
    }
}

/// Each fixture, the adapter that reads it and the options it needs.
fn cases() -> Vec<(&'static str, Adapter, Options)> {
    vec![
        ("fi-se-v2/initial.json", fi_se_v2, Options::default()),
        ("fi-se-v2/intermediate.json", fi_se_v2, Options::default()),
        ("fi-se-v2/final.json", fi_se_v2, Options::default()),
        ("fi-se-v2/reclassified.json", fi_se_v2, Options::default()),
        (
            "cssf-dictir-v1/all-sections.json",
            cssf_dictir_v1,
            Options::default(),
        ),
        (
            "cssf-dictir-v1/reclassified.json",
            cssf_dictir_v1,
            Options::default(),
        ),
        (
            "cssf-dictir-v1/final-only.json",
            cssf_dictir_v1,
            naming(LEI, "INC-2026-042"),
        ),
    ]
}

fn adapt(adapter: Adapter, source: &Value, options: &Options) -> Adapted {
    let bytes = serde_json::to_vec(source).unwrap();
    adapter(&bytes, options).unwrap_or_else(|e| panic!("{e}\n{source:#}"))
}

fn fi(source: &Value) -> Adapted {
    adapt(fi_se_v2, source, &Options::default())
}

fn cssf(source: &Value) -> Adapted {
    adapt(cssf_dictir_v1, source, &Options::default())
}

/// Where and why `adapter` refuses `bytes`.
fn refusal_of(adapter: Adapter, bytes: &[u8], options: &Options) -> (String, String) {
    let error = adapter(bytes, options).expect_err("the file is refused");
    (error.at, error.reason)
}

fn fi_refusal(source: &Value, options: &Options) -> (String, String) {
    refusal_of(fi_se_v2, &serde_json::to_vec(source).unwrap(), options)
}

fn cssf_refusal(source: &Value, options: &Options) -> (String, String) {
    refusal_of(
        cssf_dictir_v1,
        &serde_json::to_vec(source).unwrap(),
        options,
    )
}

/// The only report of the only incident of `adapted`.
fn only_report(adapted: &Adapted) -> &Report {
    assert_eq!(adapted.file.incidents.len(), 1);
    let reports = &adapted.file.incidents[0].reports;
    assert_eq!(reports.len(), 1, "{reports:?}");
    &reports[0]
}

/// The fields of `report` as JSON, by number.
fn fields(report: &Report) -> Value {
    report.fields.to_json()
}

fn time(text: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap()
        .timestamp_nanos_opt()
        .unwrap()
}

/// The fields of the incident of `adapted` as the lake merges them: each
/// field from the report of the highest stage that has it.
fn merged(reports: &[Report]) -> BTreeMap<String, Value> {
    let mut by_rank: Vec<&Report> = reports.iter().collect();
    by_rank.sort_by_key(|report| report.stage.rank());
    let mut merged = BTreeMap::new();
    for report in by_rank {
        for (id, value) in fields(report).as_object().unwrap() {
            merged.insert(id.clone(), value.clone());
        }
    }
    merged
}

fn ids(dropped: &BTreeSet<&'static str>) -> Vec<&'static str> {
    dropped.iter().copied().collect()
}

// --- Both adapters ---

#[test]
fn each_fixture_maps_to_the_kept_file_of_tumult_incidents_v1() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/incidents");
    for (name, adapter, options) in cases() {
        let source = std::fs::read(fixtures().join(name)).unwrap();
        let adapted = adapter(&source, &options).unwrap_or_else(|e| panic!("{name}: {e}"));

        tumult_test_utils::assert_kept(&golden.join(name.replace('/', "-")), &adapted.document);
    }
}

#[test]
fn the_parser_reads_each_mapped_file_as_the_file_the_adapter_gives() {
    for (name, adapter, options) in cases() {
        let source = std::fs::read(fixtures().join(name)).unwrap();
        let adapted = adapter(&source, &options).unwrap();

        let reread = parse(&adapted.document).unwrap_or_else(|e| panic!("{name}: {e}"));

        assert_eq!(reread.lei, adapted.file.lei, "{name}");
        assert_eq!(reread.period, adapted.file.period, "{name}");
        assert_eq!(reread.incidents, adapted.file.incidents, "{name}");
        assert!(reread.dropped.is_empty(), "{name}: {:?}", reread.dropped);
    }
}

#[test]
fn the_same_incident_from_fi_and_from_the_cssf_gives_the_same_fields() {
    let mut from_fi = Vec::new();
    for stage in ["initial", "intermediate", "final"] {
        let adapted = fi(&fixture(&format!("fi-se-v2/{stage}.json")));
        from_fi.extend(adapted.file.incidents[0].reports.clone());
    }
    let from_cssf = cssf(&fixture("cssf-dictir-v1/all-sections.json"));

    let mut fi_fields = merged(&from_fi);
    let mut cssf_fields = merged(&from_cssf.file.incidents[0].reports);
    // The reference of each authority has its own form.
    assert_eq!(fi_fields.remove("3.1"), Some(json!("CAFIXA1B2C3D4E5F6")));
    assert_eq!(cssf_fields.remove("3.1"), Some(json!("DIR-2026-0042")));

    assert_eq!(fi_fields.len(), 57);
    assert_eq!(cssf_fields, fi_fields);
}

#[test]
fn each_adapter_has_the_name_of_its_source_format() {
    assert_eq!(SourceFormat::FiSeV2.as_str(), "fi-se-v2");
    assert_eq!(SourceFormat::CssfDictirV1.as_str(), "cssf-dictir-v1");
    assert_eq!(SourceFormat::ALL.len(), 3);
    for format in SourceFormat::ALL {
        assert_eq!(SourceFormat::parse(format.as_str()), Some(format));
    }
}

#[test]
fn a_key_written_twice_in_one_object_refuses_the_file() {
    let text = br#"{"schemaRef": "a", "data": {"incidentSubmission": "initial_notification",
        "incidentSubmission": "final_report"}}"#;

    let (at, reason) = refusal_of(fi_se_v2, text, &Options::default());

    assert_eq!(at, "file");
    assert!(
        reason.contains("the key incidentSubmission is written twice"),
        "{reason}"
    );
}

#[test]
fn a_null_or_a_negative_whole_number_refuses_the_file_where_it_is() {
    for (text, shown) in [
        (&br#"{"data": {"incidentDescription": null}}"#[..], "null"),
        (&br#"{"data": {"numberOfAffectedClients": -5}}"#[..], "-5"),
    ] {
        let (at, reason) = refusal_of(fi_se_v2, text, &Options::default());

        assert_eq!(at, "file");
        assert!(reason.contains(shown), "{reason}");
        assert!(
            reason.contains(
                "expected text, a number of 0 or more, true or false, a list or an object"
            ),
            "{reason}"
        );
        assert!(reason.contains("line 1"), "{reason}");
    }
}

#[test]
fn text_that_is_not_json_or_not_an_object_refuses_the_file() {
    let (at, _) = refusal_of(fi_se_v2, b"schemaRef: a", &Options::default());
    assert_eq!(at, "file");

    let (at, reason) = refusal_of(cssf_dictir_v1, b"[]", &Options::default());
    assert_eq!((at.as_str(), reason.as_str()), ("file", "is not an object"));
}

// --- Finansinspektionen, schema version 2 ---

#[test]
fn a_report_to_fi_is_one_report_of_its_stage_sent_on_the_last_second_of_its_day() {
    let adapted = fi(&fixture("fi-se-v2/initial.json"));

    let report = only_report(&adapted);
    assert_eq!(adapted.file.lei, LEI);
    assert_eq!(adapted.file.incidents[0].reference, "INC-2026-042");
    assert_eq!(report.stage, Stage::Initial);
    assert_eq!(report.submitted_at_ns, time("2026-03-02T23:59:59Z"));
    assert_eq!(adapted.file.period.from.to_string(), "2026-03-02");
    assert_eq!(adapted.file.period.to.to_string(), "2026-03-02");
    let its = fields(report);
    assert_eq!(its["1.1"], "initial_notification");
    assert_eq!(its["1.4"], json!(["credit_institution"]));
    assert_eq!(its["1.5"], "Exempelbanken AB");
    assert_eq!(its["1.6"], LEI);
    assert_eq!(its["2.2"], "2026-03-02T08:10:00Z");
    assert_eq!(its["2.9"], true);
    assert!(adapted.file.incidents[0].links.iter().next().is_none());
}

#[test]
fn each_stage_of_fi_reads_with_the_schema_of_its_stage() {
    for (name, stage) in [
        ("intermediate", Stage::Intermediate),
        ("final", Stage::Final),
        ("reclassified", Stage::Reclassified),
    ] {
        let adapted = fi(&fixture(&format!("fi-se-v2/{name}.json")));

        assert_eq!(only_report(&adapted).stage, stage, "{name}");
    }
}

#[test]
fn the_fi_adapter_drops_the_contact_persons_and_the_indicators_of_compromise() {
    let adapted = fi(&fixture("fi-se-v2/intermediate.json"));

    assert_eq!(ids(&adapted.file.dropped), ["1.7", "1.8", "1.9", "3.35"]);
    for kept_out in [
        "Kim Exempel",
        "kim@example.com",
        "+46 8 000 000",
        "198.51.100.7",
    ] {
        assert!(!adapted.document.contains(kept_out), "{kept_out}");
    }
    let its = fields(only_report(&adapted));
    assert_eq!(its["3.4"], 12000);
    assert_eq!(its["3.5"], 4.5);
    assert_eq!(its["3.15"], "00:05:30");
}

#[test]
fn an_empty_text_in_a_file_of_fi_is_no_value() {
    let adapted = fi(&fixture("fi-se-v2/initial.json"));

    assert_eq!(only_report(&adapted).fields.get("2.8"), None);
    assert!(adapted.file.dropped.contains("1.7"));
}

#[test]
fn a_fi_report_whose_rows_name_no_lei_is_of_the_submitting_entity() {
    let adapted = fi(&fixture("fi-se-v2/reclassified.json"));

    assert_eq!(adapted.file.lei, LEI);
    let its = fields(only_report(&adapted));
    assert_eq!(its["1.3a"], LEI);
    assert_eq!(its["1.4"], json!(["credit_institution"]));
    assert_eq!(its.get("1.6"), None);
    assert_eq!(
        its["2.10"],
        "Fewer than one per cent of clients were affected, below every threshold."
    );
}

#[test]
fn the_option_submitted_at_takes_the_place_of_the_reporting_day() {
    let mut source = fixture("fi-se-v2/initial.json");
    source.as_object_mut().unwrap().remove("reportingDate");
    let options = Options {
        submitted_at_ns: Some(time("2026-03-02T12:30:00Z") + 400_000_000),
        ..Options::default()
    };

    let adapted = adapt(fi_se_v2, &source, &options);

    assert_eq!(
        only_report(&adapted).submitted_at_ns,
        time("2026-03-02T12:30:00Z")
    );
}

/// When each report of `adapted` was sent, as the file of
/// `tumult.incidents/v1` writes it: `submitted_at` when the file of the
/// authority gives the time, else `submitted_by`.
fn sent(adapted: &Adapted) -> Vec<(Stage, String)> {
    adapted.file.incidents[0]
        .reports
        .iter()
        .map(|report| {
            let json = report.to_json();
            let key = ["submitted_at", "submitted_by"]
                .into_iter()
                .find(|key| json.get(key).is_some())
                .unwrap_or("none");
            (report.stage, format!("{key} {}", json[key]))
        })
        .collect()
}

#[test]
fn a_fi_report_gives_only_its_day_so_it_was_sent_by_the_end_of_it_unless_the_option_says() {
    let day_only = fi(&fixture("fi-se-v2/initial.json"));
    let options = Options {
        submitted_at_ns: Some(time("2026-03-02T12:30:00Z")),
        ..Options::default()
    };
    let timed = adapt(fi_se_v2, &fixture("fi-se-v2/initial.json"), &options);

    assert_eq!(
        sent(&day_only),
        [(
            Stage::Initial,
            r#"submitted_by "2026-03-02T23:59:59Z""#.into()
        )]
    );
    assert!(day_only
        .document
        .contains(r#""submitted_by": "2026-03-02T23:59:59Z""#));
    assert_eq!(
        sent(&timed),
        [(
            Stage::Initial,
            r#"submitted_at "2026-03-02T12:30:00Z""#.into()
        )]
    );
}

#[test]
fn a_cssf_section_before_the_last_of_its_file_has_no_time_of_its_own() {
    let at = r#"submitted_at "2026-03-30T14:12:05Z""#.to_string();
    let by = r#"submitted_by "2026-03-30T14:12:05Z""#.to_string();
    let mut reclassified = fixture("cssf-dictir-v1/all-sections.json");
    reclassified["payload"]["initialNotification"]["incidentReclassifiedAsMinor"] = json!(true);

    assert_eq!(
        sent(&cssf(&fixture("cssf-dictir-v1/all-sections.json"))),
        [
            (Stage::Initial, by.clone()),
            (Stage::Intermediate, by.clone()),
            (Stage::Final, at.clone()),
        ]
    );
    assert_eq!(
        sent(&cssf(&reclassified)),
        [
            (Stage::Initial, by.clone()),
            (Stage::Intermediate, by),
            (Stage::Final, at.clone()),
            (Stage::Reclassified, at.clone()),
        ],
        "a reclassification is as new as the last section"
    );
    let final_only = adapt(
        cssf_dictir_v1,
        &fixture("cssf-dictir-v1/final-only.json"),
        &naming(LEI, "INC-2026-042"),
    );
    assert_eq!(sent(&final_only), [(Stage::Final, at)]);
}

#[test]
fn a_fi_file_without_a_reporting_day_is_refused() {
    let mut source = fixture("fi-se-v2/initial.json");
    source["reportingDate"] = json!("2026-03-02T12:30:00Z");
    assert_eq!(
        fi_refusal(&source, &Options::default()),
        (
            "reportingDate".into(),
            "is not a day like 2026-03-02".into()
        )
    );

    source.as_object_mut().unwrap().remove("reportingDate");
    assert_eq!(
        fi_refusal(&source, &Options::default()),
        ("reportingDate".into(), "is missing".into())
    );
}

#[test]
fn a_fi_file_of_another_schema_is_refused_by_its_schema_ref() {
    let mut source = fixture("fi-se-v2/initial.json");
    source["schemaRef"] = json!("https://schemas.fi.se/esma/dora/v1/dora_initial_schema.json");

    let (at, reason) = fi_refusal(&source, &Options::default());

    assert_eq!(at, "schemaRef");
    assert!(
        reason.contains("'https://schemas.fi.se/esma/dora/v1/dora_initial_schema.json'"),
        "{reason}"
    );
    assert!(reason.contains("version 2"), "{reason}");

    source["schemaRef"] = json!(2);
    assert_eq!(
        fi_refusal(&source, &Options::default()),
        ("schemaRef".into(), "is not text".into())
    );
    source.as_object_mut().unwrap().remove("schemaRef");
    assert_eq!(
        fi_refusal(&source, &Options::default()),
        ("schemaRef".into(), "is missing".into())
    );
}

#[test]
fn the_fi_schemas_are_the_three_of_version_2_one_per_stage() {
    let stages: Vec<Stage> = FI_SE_V2_SCHEMAS.iter().map(|(_, stage)| *stage).collect();

    assert_eq!(stages, [Stage::Initial, Stage::Intermediate, Stage::Final]);
    for (id, stage) in FI_SE_V2_SCHEMAS {
        assert_eq!(
            *id,
            format!(
                "https://schemas.fi.se/esma/dora/v2/dora_{}_schema.json",
                stage.as_str()
            )
        );
    }
}

#[test]
fn a_fi_report_of_another_stage_than_its_schema_is_refused() {
    let mut source = fixture("fi-se-v2/initial.json");
    source["data"]["incidentSubmission"] = json!("final_report");

    let (at, reason) = fi_refusal(&source, &Options::default());

    assert_eq!(at, "data.incidentSubmission");
    assert!(reason.contains("'final_report'"), "{reason}");
    assert!(reason.contains("initial"), "{reason}");
}

#[test]
fn a_reclassification_reads_with_the_schema_of_any_stage() {
    let mut source = fixture("fi-se-v2/reclassified.json");
    source["schemaRef"] = json!("https://schemas.fi.se/esma/dora/v2/dora_final_schema.json");

    assert_eq!(only_report(&fi(&source)).stage, Stage::Reclassified);
}

#[test]
fn an_unknown_key_of_a_fi_file_is_refused_by_its_name() {
    let mut top = fixture("fi-se-v2/initial.json");
    top["comment"] = json!("x");
    let mut data = fixture("fi-se-v2/initial.json");
    data["data"]["incidentColour"] = json!("red");
    let mut row = fixture("fi-se-v2/initial.json");
    row[ROWS][0]["affectedEntity-country"] = json!("SE");

    for (source, key) in [
        (top, "comment".to_string()),
        (data, "data.incidentColour".to_string()),
        (row, format!("{ROWS}[0].affectedEntity-country")),
    ] {
        let (at, reason) = fi_refusal(&source, &Options::default());

        assert_eq!(at, key);
        assert_eq!(reason, "is not a key of the FI DORA schemas of version 2");
    }
}

#[test]
fn an_unknown_value_of_a_fi_closed_list_is_refused_with_the_field_and_the_value() {
    let mut source = fixture("fi-se-v2/initial.json");
    source["data"]["incidentDiscovery"] = json!("robots");

    let (at, reason) = fi_refusal(&source, &Options::default());

    assert_eq!(at, "data.incidentDiscovery");
    assert_eq!(
        reason,
        "'robots' is not one of the values of the field (field 2.7: Discovery of the incident)"
    );
}

#[test]
fn a_fi_value_of_the_wrong_kind_is_refused_with_its_field() {
    let mut source = fixture("fi-se-v2/intermediate.json");
    source["data"]["numberOfAffectedClients"] = json!("many");

    let (at, reason) = fi_refusal(&source, &Options::default());

    assert_eq!(at, "data.numberOfAffectedClients");
    assert_eq!(
        reason,
        "is not a whole number of 0 or more (field 3.4: Number of clients affected)"
    );
}

#[test]
fn a_fi_report_without_its_type_or_its_reference_is_refused() {
    let mut no_type = fixture("fi-se-v2/initial.json");
    no_type["data"]
        .as_object_mut()
        .unwrap()
        .remove("incidentSubmission");
    assert_eq!(
        fi_refusal(&no_type, &Options::default()),
        (
            "data.incidentSubmission".into(),
            "is missing: field 1.1 (Type of submission) gives the stage of the report".into()
        )
    );

    let mut no_reference = fixture("fi-se-v2/initial.json");
    no_reference["data"]["financialEntityCode"] = json!("");
    assert_eq!(
        fi_refusal(&no_reference, &Options::default()),
        (
            "data.financialEntityCode".into(),
            "is missing: field 2.1 (Incident reference code of the financial entity) names the \
             incident; give it with the option reference"
                .into()
        )
    );
}

#[test]
fn the_option_reference_names_the_incident_when_the_file_does_not() {
    let mut source = fixture("fi-se-v2/initial.json");
    source["data"]
        .as_object_mut()
        .unwrap()
        .remove("financialEntityCode");

    let adapted = adapt(fi_se_v2, &source, &naming(LEI, "INC-2026-099"));
    assert_eq!(adapted.file.incidents[0].reference, "INC-2026-099");

    let empty = Options {
        reference: Some(String::new()),
        ..Options::default()
    };
    assert_eq!(fi_refusal(&source, &empty).0, "data.financialEntityCode");
}

#[test]
fn an_option_that_contradicts_the_file_is_refused() {
    let source = fixture("fi-se-v2/initial.json");

    let same = adapt(fi_se_v2, &source, &naming(LEI, "INC-2026-042"));
    assert_eq!(same.file.incidents[0].reference, "INC-2026-042");

    let (at, reason) = fi_refusal(&source, &naming(LEI, "INC-2026-099"));
    assert_eq!(at, "options.reference");
    assert_eq!(
        reason,
        "is 'INC-2026-099', but the file names the incident 'INC-2026-042' (field 2.1)"
    );

    let (at, reason) = fi_refusal(&source, &naming(OTHER_LEI, "INC-2026-042"));
    assert_eq!(at, "options.lei");
    assert_eq!(
        reason,
        format!("is '{OTHER_LEI}', but the file names the affected entity {LEI} (field 1.6)")
    );
}

#[test]
fn a_fi_report_of_several_affected_entities_needs_the_option_lei_to_pick_one() {
    let mut source = fixture("fi-se-v2/initial.json");
    source[ROWS] = json!([
        {"affectedEntityType": ["credit_institution"], "affectedEntity-name": "Bank A",
         "affectedEntity-LEI": LEI},
        {"affectedEntityType": ["investment_firm"], "affectedEntity-name": "Firm B",
         "affectedEntity-LEI": OTHER_LEI},
    ]);

    let (at, reason) = fi_refusal(&source, &Options::default());
    assert_eq!(at, ROWS);
    assert_eq!(
        reason,
        format!("names 2 affected entities ({LEI}, {OTHER_LEI}): pick one with the option lei")
    );

    let options = Options {
        lei: Some(OTHER_LEI.into()),
        ..Options::default()
    };
    let adapted = adapt(fi_se_v2, &source, &options);
    assert_eq!(adapted.file.lei, OTHER_LEI);
    let its = fields(only_report(&adapted));
    assert_eq!(its["1.4"], json!(["investment_firm"]));
    assert_eq!(its["1.5"], "Firm B");
    assert_eq!(its["1.6"], OTHER_LEI);

    let (at, reason) = fi_refusal(
        &source,
        &Options {
            lei: Some(SUBMITTER_LEI.into()),
            ..Options::default()
        },
    );
    assert_eq!(at, "options.lei");
    assert_eq!(
        reason,
        format!(
            "is '{SUBMITTER_LEI}', but the file names the affected entities {LEI}, \
             {OTHER_LEI} (field 1.6)"
        )
    );
}

#[test]
fn a_fi_report_that_names_one_affected_entity_twice_is_refused() {
    let mut source = fixture("fi-se-v2/initial.json");
    let row = source[ROWS][0].clone();
    source[ROWS] = json!([row.clone(), row]);

    let (at, reason) = fi_refusal(&source, &Options::default());

    assert_eq!(at, format!("{ROWS}[1].affectedEntity-LEI"));
    assert_eq!(reason, format!("names {LEI} twice"));
}

#[test]
fn a_fi_report_of_several_rows_with_no_lei_is_refused() {
    let mut source = fixture("fi-se-v2/reclassified.json");
    let row = source[ROWS][0].clone();
    source[ROWS] = json!([row.clone(), row]);

    let (at, reason) = fi_refusal(&source, &Options::default());

    assert_eq!(at, ROWS);
    assert_eq!(
        reason,
        "has 2 rows and none names the LEI of the entity (field 1.6)"
    );
}

#[test]
fn a_fi_report_with_no_lei_at_all_needs_the_option_lei() {
    let mut source = fixture("fi-se-v2/reclassified.json");
    source["data"]
        .as_object_mut()
        .unwrap()
        .remove("submittingEntity-LEI");
    source.as_object_mut().unwrap().remove(ROWS);

    let (at, reason) = fi_refusal(&source, &Options::default());
    assert_eq!(at, ROWS);
    assert_eq!(
        reason,
        "is missing: neither field 1.6 nor field 1.3a names the LEI of the entity; give it \
         with the option lei"
    );

    let options = Options {
        lei: Some(OTHER_LEI.into()),
        ..Options::default()
    };
    let adapted = adapt(fi_se_v2, &source, &options);
    assert_eq!(adapted.file.lei, OTHER_LEI);
    assert_eq!(fields(only_report(&adapted)).get("1.4"), None);

    let bad = Options {
        lei: Some("NOT-A-LEI".into()),
        ..Options::default()
    };
    assert_eq!(
        fi_refusal(&source, &bad),
        (
            "options.lei".into(),
            "'NOT-A-LEI' is not a LEI with valid check digits".into()
        )
    );
}

#[test]
fn with_no_affected_entity_named_the_option_lei_must_be_the_submitting_entity() {
    let source = fixture("fi-se-v2/reclassified.json");
    let same = Options {
        lei: Some(LEI.into()),
        ..Options::default()
    };
    assert_eq!(adapt(fi_se_v2, &source, &same).file.lei, LEI);

    let options = Options {
        lei: Some(OTHER_LEI.into()),
        ..Options::default()
    };

    let (at, reason) = fi_refusal(&source, &options);

    assert_eq!(at, "options.lei");
    assert_eq!(
        reason,
        format!(
            "is '{OTHER_LEI}', but the file is of the submitting entity {LEI} (field 1.3a), as \
             it names no affected entity"
        )
    );
}

#[test]
fn a_fi_file_of_the_wrong_shape_is_refused_where_it_is() {
    for (path, value, reason) in [
        ("data", json!([]), "is not an object"),
        (ROWS, json!({}), "is not a list"),
    ] {
        let mut source = fixture("fi-se-v2/initial.json");
        source[path] = value;

        assert_eq!(
            fi_refusal(&source, &Options::default()),
            (path.to_string(), reason.to_string())
        );
    }
    let mut source = fixture("fi-se-v2/initial.json");
    source[ROWS] = json!(["credit_institution"]);
    assert_eq!(
        fi_refusal(&source, &Options::default()),
        (format!("{ROWS}[0]"), "is not an object".into())
    );
    source.as_object_mut().unwrap().remove("data");
    assert_eq!(
        fi_refusal(&source, &Options::default()),
        ("data".into(), "is missing".into())
    );
}

#[test]
fn the_fi_keys_name_every_field_of_the_template_once() {
    let mut named: Vec<&str> = FI_SE_V2_KEYS
        .iter()
        .chain(FI_SE_V2_ROW_KEYS)
        .map(|(_, id)| *id)
        .collect();
    named.sort_unstable();
    let mut all: Vec<&str> = FIELDS.iter().map(|spec| spec.id).collect();
    all.sort_unstable();

    assert_eq!(named, all);
    let rows: Vec<&str> = FI_SE_V2_ROW_KEYS.iter().map(|(_, id)| *id).collect();
    assert_eq!(rows, ["1.4", "1.5", "1.6"]);
}

// --- The CSSF, DICTIR v1.0.0 ---

#[test]
fn a_cssf_file_of_three_sections_is_three_reports_sent_at_its_creation_time() {
    let adapted = cssf(&fixture("cssf-dictir-v1/all-sections.json"));

    let incident = &adapted.file.incidents[0];
    assert_eq!(adapted.file.lei, LEI);
    assert_eq!(incident.reference, "INC-2026-042");
    let stages: Vec<Stage> = incident.reports.iter().map(|report| report.stage).collect();
    assert_eq!(stages, [Stage::Initial, Stage::Intermediate, Stage::Final]);
    for report in &incident.reports {
        assert_eq!(report.submitted_at_ns, time("2026-03-30T14:12:05Z"));
        assert_eq!(report.fields.reference(), Some("INC-2026-042"));
    }
    assert_eq!(adapted.file.period.from.to_string(), "2026-03-30");
    let intermediate = fields(&incident.reports[1]);
    assert_eq!(intermediate["1.1"], "intermediate_report");
    assert_eq!(intermediate.get("2.2"), None);
    assert_eq!(intermediate["3.1"], "DIR-2026-0042");
    let last = fields(&incident.reports[2]);
    assert_eq!(last["1.1"], "final_report");
    assert_eq!(last.get("3.1"), None);
    assert_eq!(
        last["4.6"],
        "The limit was corrected and a failover test was added to the release checks."
    );
}

#[test]
fn cssf_times_are_written_in_utc_to_the_second() {
    let adapted = cssf(&fixture("cssf-dictir-v1/all-sections.json"));

    let reports = &adapted.file.incidents[0].reports;
    assert_eq!(fields(&reports[0])["2.2"], "2026-03-02T08:10:00Z");
    assert_eq!(fields(&reports[0])["2.3"], "2026-03-02T09:00:00Z");
    assert_eq!(fields(&reports[1])["3.3"], "2026-03-02T11:40:00Z");
    assert_eq!(fields(&reports[2])["4.7"], "2026-03-20T10:00:00Z");
}

#[test]
fn the_cssf_tokens_map_to_the_tokens_of_the_template() {
    let adapted = cssf(&fixture("cssf-dictir-v1/all-sections.json"));

    let reports = &adapted.file.incidents[0].reports;
    let initial = fields(&reports[0]);
    assert_eq!(
        initial["2.5"],
        json!([
            "critical_services_affected",
            "duration_and_service_downtime"
        ])
    );
    assert_eq!(initial["2.7"], "monitoring_systems");
    assert_eq!(initial["2.9"], true);
    let intermediate = fields(&reports[1]);
    assert_eq!(intermediate["3.8"], true);
    assert_eq!(intermediate["3.30"], "no");
    assert_eq!(intermediate["3.33"], true);
    assert_eq!(
        intermediate["3.18"],
        json!([
            "clients",
            "third-party_providers_that_may_be_common_to_other_financial_entities"
        ])
    );
    assert_eq!(
        fields(&reports[2])["4.3"],
        json!([
            "change_management",
            "insufficient_or_failure_of_software_testing"
        ])
    );
}

#[test]
fn a_no_of_the_cssf_is_false() {
    let mut source = fixture("cssf-dictir-v1/all-sections.json");
    source["payload"]["initialNotification"]["incidentBcpActivation"] = json!("NO");
    source["payload"]["intermediateReport"]["temporaryActionsMeasures"] = json!("NO");

    let adapted = cssf(&source);

    let reports = &adapted.file.incidents[0].reports;
    assert_eq!(fields(&reports[0])["2.9"], false);
    assert_eq!(fields(&reports[1])["3.33"], false);
}

#[test]
fn the_cssf_adapter_drops_the_contact_persons_and_the_indicators_of_compromise() {
    let adapted = cssf(&fixture("cssf-dictir-v1/all-sections.json"));

    assert_eq!(ids(&adapted.file.dropped), ["1.7", "1.8", "1.9", "3.35"]);
    for kept_out in [
        "Kim Exempel",
        "kim@example.com",
        "198.51.100.7",
        "Impact figures added.",
        "post-incident-review.pdf",
        "reporting tool",
    ] {
        assert!(!adapted.document.contains(kept_out), "{kept_out}");
    }
}

#[test]
fn the_code_of_the_submitting_entity_is_a_lei_or_an_eu_id() {
    let adapted = cssf(&fixture("cssf-dictir-v1/all-sections.json"));
    let initial = fields(&adapted.file.incidents[0].reports[0]);
    assert_eq!(initial["1.3a"], LEI);
    assert_eq!(initial.get("1.3b"), None);

    let mut source = fixture("cssf-dictir-v1/all-sections.json");
    source["payload"]["initialNotification"]["submittingEntityCode"] = json!("LUB123456");
    let initial = fields(&cssf(&source).file.incidents[0].reports[0]);
    assert_eq!(initial["1.3b"], "LUB123456");
    assert_eq!(initial.get("1.3a"), None);
}

#[test]
fn a_cssf_report_that_names_no_affected_entity_is_of_the_submitting_entity() {
    let mut source = fixture("cssf-dictir-v1/all-sections.json");
    let initial = source["payload"]["initialNotification"]
        .as_object_mut()
        .unwrap();
    initial.remove("financialEntityLei");
    initial.insert("submittingEntityCode".into(), json!(SUBMITTER_LEI));

    let adapted = cssf(&source);

    assert_eq!(adapted.file.lei, SUBMITTER_LEI);
    let initial = fields(&adapted.file.incidents[0].reports[0]);
    assert_eq!(initial["1.3a"], SUBMITTER_LEI);
    assert_eq!(initial.get("1.6"), None);
}

#[test]
fn a_cssf_reclassification_is_a_report_with_the_reasons_as_other_information() {
    let adapted = cssf(&fixture("cssf-dictir-v1/reclassified.json"));

    let report = only_report(&adapted);
    assert_eq!(adapted.file.lei, LEI);
    assert_eq!(report.stage, Stage::Reclassified);
    assert_eq!(report.submitted_at_ns, time("2026-05-12T07:30:00Z"));
    assert_eq!(
        fields(report),
        json!({
            "1.1": "major_incident_reclassified_as_non-major",
            "2.1": "INC-2026-077",
            "2.10": "Fewer than one per cent of clients were affected, below every threshold.",
        })
    );
}

#[test]
fn a_reclassification_comes_after_the_reports_of_the_same_file() {
    let mut source = fixture("cssf-dictir-v1/all-sections.json");
    let initial = &mut source["payload"]["initialNotification"];
    initial["incidentReclassifiedAsMinor"] = json!(true);
    initial["reclassificationReasons"] = json!("Below every threshold.");

    let adapted = cssf(&source);

    let reports = &adapted.file.incidents[0].reports;
    let stages: Vec<Stage> = reports.iter().map(|report| report.stage).collect();
    assert_eq!(
        stages,
        [
            Stage::Initial,
            Stage::Intermediate,
            Stage::Final,
            Stage::Reclassified
        ]
    );
    assert_eq!(
        fields(&reports[0])["2.10"],
        "The failover runbook was followed."
    );
    assert_eq!(fields(&reports[3])["2.10"], "Below every threshold.");
}

#[test]
fn reclassification_reasons_without_the_flag_are_not_kept() {
    let mut source = fixture("cssf-dictir-v1/all-sections.json");
    source["payload"]["initialNotification"]["reclassificationReasons"] =
        json!("Below every threshold.");

    let adapted = cssf(&source);

    assert_eq!(adapted.file.incidents[0].reports.len(), 3);
    assert!(!adapted.document.contains("Below every threshold."));
}

#[test]
fn a_cssf_reclassification_flag_that_is_not_true_or_false_is_refused() {
    let mut source = fixture("cssf-dictir-v1/reclassified.json");
    source["payload"]["initialNotification"]["incidentReclassifiedAsMinor"] = json!("YES");

    assert_eq!(
        cssf_refusal(&source, &Options::default()),
        (
            "payload.initialNotification.incidentReclassifiedAsMinor".into(),
            "is not true or false".into()
        )
    );
}

#[test]
fn a_cssf_file_of_only_later_sections_needs_the_lei_and_the_reference() {
    let source = fixture("cssf-dictir-v1/final-only.json");

    assert_eq!(
        cssf_refusal(&source, &Options::default()),
        (
            "payload.initialNotification.incidentFinancialEntityRefCode".into(),
            "is missing: field 2.1 (Incident reference code of the financial entity) names the \
             incident; give it with the option reference"
                .into()
        )
    );
    let reference_only = Options {
        reference: Some("INC-2026-042".into()),
        ..Options::default()
    };
    assert_eq!(
        cssf_refusal(&source, &reference_only),
        (
            "payload.initialNotification.financialEntityLei".into(),
            "is missing: neither field 1.6 nor field 1.3a names the LEI of the entity; give it \
             with the option lei"
                .into()
        )
    );

    let adapted = adapt(cssf_dictir_v1, &source, &naming(LEI, "INC-2026-042"));
    let report = only_report(&adapted);
    assert_eq!(report.stage, Stage::Final);
    assert_eq!(fields(report)["2.1"], "INC-2026-042");
    assert_eq!(adapted.file.lei, LEI);
}

#[test]
fn the_cssf_header_pins_the_report_type_and_the_version() {
    for (key, value, reason) in [
        (
            "reportType",
            json!("CTR"),
            "is 'CTR', but this adapter reads DICTIR",
        ),
        (
            "version",
            json!("v1.1.0"),
            "is 'v1.1.0', but this adapter reads v1.0.0",
        ),
        ("version", json!(1), "is not text"),
    ] {
        let mut source = fixture("cssf-dictir-v1/reclassified.json");
        source["header"][key] = value;

        assert_eq!(
            cssf_refusal(&source, &Options::default()),
            (format!("header.{key}"), reason.to_string())
        );
    }
    let mut source = fixture("cssf-dictir-v1/reclassified.json");
    source["header"].as_object_mut().unwrap().remove("version");
    assert_eq!(
        cssf_refusal(&source, &Options::default()),
        ("header.version".into(), "is missing".into())
    );
    source.as_object_mut().unwrap().remove("header");
    assert_eq!(
        cssf_refusal(&source, &Options::default()),
        ("header".into(), "is missing".into())
    );
}

#[test]
fn a_cssf_file_without_its_creation_time_needs_the_option_submitted_at() {
    let mut source = fixture("cssf-dictir-v1/reclassified.json");
    source["header"]["creationTimestamp"] = json!("12 May 2026");
    assert_eq!(
        cssf_refusal(&source, &Options::default()),
        (
            "header.creationTimestamp".into(),
            "'12 May 2026' is not a date and time like 2026-03-02T08:10:00Z".into()
        )
    );

    source["header"]
        .as_object_mut()
        .unwrap()
        .remove("creationTimestamp");
    assert_eq!(
        cssf_refusal(&source, &Options::default()),
        ("header.creationTimestamp".into(), "is missing".into())
    );

    let options = Options {
        submitted_at_ns: Some(time("2026-05-12T08:00:00Z")),
        ..Options::default()
    };
    let adapted = adapt(cssf_dictir_v1, &source, &options);
    assert_eq!(
        only_report(&adapted).submitted_at_ns,
        time("2026-05-12T08:00:00Z")
    );
}

#[test]
fn an_unknown_cssf_token_is_refused_with_the_field_and_the_value() {
    let mut one = fixture("cssf-dictir-v1/all-sections.json");
    one["payload"]["initialNotification"]["incidentDiscovery"] = json!("ROBOTS");
    assert_eq!(
        cssf_refusal(&one, &Options::default()),
        (
            "payload.initialNotification.incidentDiscovery".into(),
            "'ROBOTS' is not one of the values of the field (field 2.7: Discovery of the \
             incident)"
                .into()
        )
    );

    // The table is not a change of case: the FI token is not a CSSF token.
    let mut lower = fixture("cssf-dictir-v1/all-sections.json");
    lower["payload"]["initialNotification"]["incidentDiscovery"] = json!("monitoring_systems");
    assert_eq!(
        cssf_refusal(&lower, &Options::default()).1,
        "'monitoring_systems' is not one of the values of the field (field 2.7: Discovery of \
         the incident)"
    );

    let mut listed = fixture("cssf-dictir-v1/all-sections.json");
    listed["payload"]["initialNotification"]["incidentMatThresholdGeoSpread"] = json!(["SE", "US"]);
    assert_eq!(
        cssf_refusal(&listed, &Options::default()),
        (
            "payload.initialNotification.incidentMatThresholdGeoSpread[1]".into(),
            "'US' is not one of the values of the field (field 2.6: Member states of the \
             geographical spread)"
                .into()
        )
    );

    let mut flag = fixture("cssf-dictir-v1/all-sections.json");
    flag["payload"]["initialNotification"]["incidentBcpActivation"] = json!("MAYBE");
    assert_eq!(
        cssf_refusal(&flag, &Options::default()),
        (
            "payload.initialNotification.incidentBcpActivation".into(),
            "'MAYBE' is not one of the values of the field (field 2.9: Business continuity \
             plan activated)"
                .into()
        )
    );
}

#[test]
fn a_cssf_value_of_the_wrong_kind_is_refused_with_its_field() {
    for (key, value, at, reason) in [
        (
            "incidentDiscovery",
            json!(7),
            "incidentDiscovery",
            "is not text (field 2.7: Discovery of the incident)",
        ),
        (
            "incidentClassCriteria",
            json!("CRITICAL_SERVICE"),
            "incidentClassCriteria",
            "is not a list (field 2.5: Classification criteria that triggered the report)",
        ),
        (
            "incidentClassCriteria",
            json!(["CRITICAL_SERVICE", 7]),
            "incidentClassCriteria[1]",
            "is not text (field 2.5: Classification criteria that triggered the report)",
        ),
        (
            "incidentBcpActivation",
            json!(true),
            "incidentBcpActivation",
            "is not text (field 2.9: Business continuity plan activated)",
        ),
        (
            "incidentDetectionDate",
            json!(20_260_302),
            "incidentDetectionDate",
            "is not text (field 2.2: Date and time of detection)",
        ),
        (
            "incidentDetectionDate",
            json!("02/03/2026 08:10"),
            "incidentDetectionDate",
            "'02/03/2026 08:10' is not a date and time like 2026-03-02T08:10:00Z (field 2.2: \
             Date and time of detection)",
        ),
        (
            "incidentDetectionDate",
            json!("3026-03-02T08:10:00Z"),
            "incidentDetectionDate",
            "is not a UTC time like 2026-03-02T08:10:00Z (field 2.2: Date and time of \
             detection)",
        ),
        (
            "submittingEntityCode",
            json!(42),
            "submittingEntityCode",
            "is not text (field 1.3b: EU ID of the entity submitting the report)",
        ),
    ] {
        let mut source = fixture("cssf-dictir-v1/all-sections.json");
        source["payload"]["initialNotification"][key] = value;

        assert_eq!(
            cssf_refusal(&source, &Options::default()),
            (
                format!("payload.initialNotification.{at}"),
                reason.to_string()
            ),
            "{key}"
        );
    }
}

#[test]
fn an_unknown_cssf_key_or_section_is_refused_by_its_name() {
    for (path, key) in [
        (vec![], "trailer"),
        (vec!["header"], "signature"),
        (vec!["payload"], "followUp"),
        (vec!["payload", "finalReport"], "lessonsLearnt"),
    ] {
        let mut source = fixture("cssf-dictir-v1/all-sections.json");
        let mut object = &mut source;
        for step in &path {
            object = &mut object[*step];
        }
        object[key] = json!("x");
        let at: Vec<&str> = path.iter().copied().chain([key]).collect();

        assert_eq!(
            cssf_refusal(&source, &Options::default()),
            (
                at.join("."),
                "is not a key of the CSSF schema DICTIR v1.0.0".to_string()
            )
        );
    }
}

#[test]
fn a_cssf_file_of_the_wrong_shape_is_refused_where_it_is() {
    for (path, value) in [
        (vec!["header"], json!([])),
        (vec!["payload"], json!("x")),
        (vec!["payload", "intermediateReport"], json!([])),
    ] {
        let mut source = fixture("cssf-dictir-v1/all-sections.json");
        match path.as_slice() {
            [one] => source[*one] = value,
            [one, two] => source[*one][*two] = value,
            _ => unreachable!(),
        }

        assert_eq!(
            cssf_refusal(&source, &Options::default()),
            (path.join("."), "is not an object".to_string())
        );
    }
}

#[test]
fn a_cssf_payload_with_no_field_of_the_template_is_refused() {
    let mut source = fixture("cssf-dictir-v1/final-only.json");
    source["payload"] = json!({"finalReport": {"summaryOfChanges": "Nothing."}});

    assert_eq!(
        cssf_refusal(&source, &naming(LEI, "INC-2026-042")),
        (
            "payload".into(),
            "holds no report: no section has a field of the template".into()
        )
    );

    source.as_object_mut().unwrap().remove("payload");
    assert_eq!(
        cssf_refusal(&source, &naming(LEI, "INC-2026-042")),
        ("payload".into(), "is missing".into())
    );
}

#[test]
fn an_initial_section_of_only_the_reference_and_the_lei_gives_no_initial_report() {
    let mut source = fixture("cssf-dictir-v1/all-sections.json");
    let initial = json!({
        "incidentFinancialEntityRefCode": "INC-2026-042",
        "financialEntityLei": LEI,
        "summaryOfChanges": "Final report.",
    });
    source["payload"]["initialNotification"] = initial;

    let adapted = cssf(&source);

    let stages: Vec<Stage> = adapted.file.incidents[0]
        .reports
        .iter()
        .map(|report| report.stage)
        .collect();
    assert_eq!(stages, [Stage::Intermediate, Stage::Final]);
    assert_eq!(adapted.file.lei, LEI);
}

#[test]
fn the_cssf_keys_name_every_field_of_the_template_but_its_type_once() {
    let mut named: Vec<&str> = Vec::new();
    for section in &CSSF_DICTIR_V1_SECTIONS {
        for (_, key) in section.keys {
            match key {
                CssfKey::Field(id) | CssfKey::Time(id) | CssfKey::YesNo(id) => named.push(id),
                CssfKey::Token(table) => named.push(table.field),
                CssfKey::SubmitterCode => named.extend(["1.3a", "1.3b"]),
                CssfKey::Reclassified | CssfKey::ReclassificationReasons | CssfKey::NotKept => {}
            }
        }
    }
    named.sort_unstable();
    let mut all: Vec<&str> = FIELDS
        .iter()
        .map(|spec| spec.id)
        .filter(|id| *id != "1.1")
        .collect();
    all.sort_unstable();

    assert_eq!(named, all);
    let sections: Vec<(&str, Stage)> = CSSF_DICTIR_V1_SECTIONS
        .iter()
        .map(|section| (section.key, section.stage))
        .collect();
    assert_eq!(
        sections,
        [
            ("initialNotification", Stage::Initial),
            ("intermediateReport", Stage::Intermediate),
            ("finalReport", Stage::Final),
        ]
    );
}

#[test]
fn the_cssf_keys_read_a_time_a_token_or_a_flag_by_the_kind_of_their_field() {
    for section in &CSSF_DICTIR_V1_SECTIONS {
        for (key, target) in section.keys {
            let (id, fits): (&str, fn(FieldKind) -> bool) = match target {
                CssfKey::Time(id) => (id, |kind| kind == FieldKind::Time),
                CssfKey::YesNo(id) => (id, |kind| kind == FieldKind::Flag),
                CssfKey::Token(table) => (table.field, |kind| {
                    matches!(kind, FieldKind::Choice(_) | FieldKind::Choices(_))
                }),
                CssfKey::Field(id) => (id, |kind| {
                    !matches!(
                        kind,
                        FieldKind::Time | FieldKind::Choice(_) | FieldKind::Choices(_)
                    )
                }),
                _ => continue,
            };
            let kind = field(id).unwrap_or_else(|| panic!("{key}: {id}")).kind;
            assert!(fits(kind), "{key} reads field {id} of the kind {kind:?}");
        }
    }
}

#[test]
fn every_cssf_token_maps_to_a_token_the_template_takes() {
    for table in CSSF_VALUES {
        let spec = field(table.field).unwrap();
        let (FieldKind::Choice(list) | FieldKind::Choices(list)) = spec.kind else {
            panic!("field {} has no closed list", table.field);
        };
        for (token, value) in table.values {
            assert!(
                list.contains(value),
                "{token} maps to '{value}', which field {} does not take",
                table.field
            );
        }
    }
}

#[test]
fn each_cssf_table_maps_each_token_of_its_list_once() {
    let sizes: Vec<(&str, usize)> = CSSF_VALUES
        .iter()
        .map(|table| (table.field, table.values.len()))
        .collect();
    // The sizes of the lists of the CSSF schema, but for 2.6: the CSSF
    // lists 212 countries and the template takes the 30 of the EEA.
    assert_eq!(
        sizes,
        [
            ("1.4", 21),
            ("1.15", 11),
            ("2.5", 7),
            ("2.6", 30),
            ("2.7", 11),
            ("3.12", 9),
            ("3.13", 4),
            ("3.17", 4),
            ("3.18", 6),
            ("3.20", 4),
            ("3.23", 6),
            ("3.25", 10),
            ("3.28", 3),
            ("3.30", 3),
            ("3.31", 6),
            ("4.1", 5),
            ("4.2", 28),
            ("4.3", 18),
        ]
    );
    for table in CSSF_VALUES {
        let tokens: BTreeSet<&str> = table.values.iter().map(|(token, _)| *token).collect();
        let values: BTreeSet<&str> = table.values.iter().map(|(_, value)| *value).collect();
        assert_eq!(tokens.len(), table.values.len(), "field {}", table.field);
        assert_eq!(values.len(), table.values.len(), "field {}", table.field);
    }
}

#[test]
fn every_token_of_the_template_has_a_cssf_token_but_the_insurers() {
    for table in CSSF_VALUES {
        let (FieldKind::Choice(list) | FieldKind::Choices(list)) = field(table.field).unwrap().kind
        else {
            panic!("field {} has no closed list", table.field);
        };
        let reached: BTreeSet<&str> = table.values.iter().map(|(_, value)| *value).collect();
        let missing: Vec<&str> = list
            .iter()
            .copied()
            .filter(|token| !reached.contains(token))
            .collect();
        let expected: &[&str] = if table.field == "1.4" {
            &[
                "insurance_and_reinsurance_undertaking",
                "insurance_intermediary_reinsurance_intermediary_and_ancillary_insurance_intermediary",
            ]
        } else {
            &[]
        };

        assert_eq!(missing, expected, "field {}", table.field);
    }
}

#[test]
fn a_mapped_cssf_report_keeps_its_figures_as_they_are() {
    let adapted = cssf(&fixture("cssf-dictir-v1/all-sections.json"));

    let intermediate = fields(&adapted.file.incidents[0].reports[1]);
    assert_eq!(intermediate["3.4"], 12000);
    assert_eq!(intermediate["3.11"], 3_100_000.5);
    assert_eq!(intermediate["3.16"], "00:03:45");
    assert_eq!(
        adapted.file.incidents[0].reports[1].submitted_at_ns % SECOND_NS,
        0
    );
}
