//! The file format `tumult.incidents/v1` (DORA gap G8): what the parser
//! takes, what it drops and what it refuses, and where it says the fault
//! is.

use serde_json::{json, Value};
use tumult_core::compliance::incidents::{
    parse, records_from_json, records_to_json, FieldValue, Fields, IncidentFile, LinkKind, Record,
    SourceFormat, Stage, FORMAT,
};

const LEI: &str = "529900T8BM49AURSDO55";
/// Another LEI with valid check digits.
const OTHER_LEI: &str = "7245000TESTPARENT034";
const SECOND_NS: i64 = 1_000_000_000;
/// 2026-03-02T08:10:00Z.
const DETECTED_NS: i64 = 1_772_439_000 * SECOND_NS;
/// 2026-03-02T12:30:00Z.
const SUBMITTED_NS: i64 = 1_772_454_600 * SECOND_NS;

/// The fields of an initial report of the incident `reference`.
fn initial(reference: &str) -> Value {
    json!({
        "1.1": "initial_notification",
        "2.1": reference,
        "2.2": "2026-03-02T08:10:00Z",
        "2.3": "2026-03-02T09:00:00Z",
        "2.5": ["critical_services_affected", "duration_and_service_downtime"],
        "2.7": "monitoring_systems",
    })
}

/// A report sent at `submitted_at` with the fields `its`.
fn report(submitted_at: &str, its: Value) -> Value {
    let mut report = json!({"submitted_at": submitted_at});
    report["its"] = its;
    report
}

/// A file of the entity `LEI` with the incidents `incidents`.
fn file(incidents: Value) -> Value {
    let mut file = json!({
        "format": FORMAT,
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
    });
    file["incidents"] = incidents;
    file
}

/// A file of one incident with one report of the fields `its`.
fn one_report(its: Value) -> Value {
    file(json!([{"reports": [report("2026-03-02T12:30:00Z", its)]}]))
}

fn parsed(document: &Value) -> IncidentFile {
    parse(&document.to_string()).unwrap_or_else(|e| panic!("{e}\n{document:#}"))
}

/// Where and why `document` is refused.
fn refusal(document: &Value) -> (String, String) {
    refusal_of(&document.to_string())
}

fn refusal_of(text: &str) -> (String, String) {
    match parse(text) {
        Ok(file) => panic!("parsed as {file:?}:\n{text}"),
        Err(e) => (e.at, e.reason),
    }
}

/// `its` with the field `id` set to `value`.
fn with(mut its: Value, id: &str, value: Value) -> Value {
    its[id] = value;
    its
}

/// `its` without the field `id`.
fn without(mut its: Value, id: &str) -> Value {
    its.as_object_mut().unwrap().remove(id);
    its
}

/// A JSON object of one key.
fn object(key: &str, value: Value) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(key.to_string(), value);
    Value::Object(map)
}

/// The value the parser reads for the field `id` set to `value`.
fn value_of(id: &str, value: Value) -> FieldValue {
    let file = parsed(&one_report(with(initial("INC-1"), id, value)));
    file.incidents[0].reports[0].fields.get(id).unwrap().clone()
}

/// Where and why the field `id` set to `value` is refused.
fn field_refusal(id: &str, value: Value) -> String {
    let (at, reason) = refusal(&one_report(with(initial("INC-1"), id, value)));
    assert_eq!(at, format!("incidents[0].reports[0].its[\"{id}\"]"));
    reason
}

#[test]
fn a_file_of_one_incident_reads_its_reports_records_and_links() {
    let document = file(json!([{
        "reports": [
            {
                "submitted_at": "2026-03-02T12:30:00Z",
                "its": initial("INC-2026-042"),
                "records": [{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}],
            },
            report("2026-03-30T15:00:00Z", with(
                with(initial("INC-2026-042"), "1.1", json!("final_report")),
                "4.6",
                json!("the replica was promoted by hand"),
            )),
        ],
        "tumult": {
            "functions": ["cif-0001"],
            "services": ["payments-api"],
            "workloads": ["payments"],
            "tests": ["db-failover"],
        },
    }]));

    let file = parsed(&document);

    assert_eq!(file.lei, LEI);
    assert_eq!(file.period.from.to_string(), "2026-01-01");
    assert_eq!(file.period.to.to_string(), "2026-12-31");
    assert!(file.dropped.is_empty());
    assert_eq!(file.incidents.len(), 1);
    let incident = &file.incidents[0];
    assert_eq!(incident.reference, "INC-2026-042");
    assert_eq!(incident.reports.len(), 2);
    let first = &incident.reports[0];
    assert_eq!(first.stage, Stage::Initial);
    assert_eq!(first.submitted_at_ns, SUBMITTED_NS);
    assert_eq!(
        first.fields.get("2.1"),
        Some(&FieldValue::Text("INC-2026-042".into()))
    );
    assert_eq!(
        first.fields.get("2.2"),
        Some(&FieldValue::Time(DETECTED_NS))
    );
    assert_eq!(
        first.fields.get("2.5"),
        Some(&FieldValue::Choices(vec![
            "critical_services_affected",
            "duration_and_service_downtime"
        ]))
    );
    assert_eq!(
        first.fields.get("2.7"),
        Some(&FieldValue::Choice("monitoring_systems"))
    );
    assert_eq!(first.fields.get("4.6"), None);
    assert_eq!(
        first.records,
        [Record {
            at_ns: 1_772_439_600 * SECOND_NS,
            text: "failed over to site B".into()
        }]
    );
    let last = &incident.reports[1];
    assert_eq!(last.stage, Stage::Final);
    assert_eq!(last.submitted_at_ns, 1_774_882_800 * SECOND_NS);
    assert_eq!(
        last.fields.get("4.6"),
        Some(&FieldValue::Text("the replica was promoted by hand".into()))
    );
    assert!(last.records.is_empty());
    assert_eq!(incident.links.functions, ["cif-0001"]);
    assert_eq!(incident.links.services, ["payments-api"]);
    assert_eq!(incident.links.workloads, ["payments"]);
    assert_eq!(incident.links.tests, ["db-failover"]);
    assert_eq!(
        incident.links.iter().collect::<Vec<_>>(),
        [
            (LinkKind::Function, "cif-0001"),
            (LinkKind::Service, "payments-api"),
            (LinkKind::Workload, "payments"),
            (LinkKind::Test, "db-failover"),
        ]
    );
}

#[test]
fn a_file_with_no_incidents_says_there_were_none_in_its_period() {
    let file = parsed(&file(json!([])));

    assert_eq!(file.lei, LEI);
    assert!(file.incidents.is_empty());
    assert_eq!(file.period.from.to_string(), "2026-01-01");
}

#[test]
fn an_incident_without_a_tumult_block_links_to_nothing() {
    let file = parsed(&one_report(initial("INC-1")));

    assert_eq!(file.incidents[0].links.iter().count(), 0);
    assert!(file.incidents[0].reports[0].records.is_empty());
}

#[test]
fn the_contact_persons_and_the_indicators_of_compromise_are_dropped() {
    let mut its = initial("INC-1");
    for id in ["1.7", "1.8", "1.9", "1.10", "1.11", "1.12"] {
        its[id] = json!("Anna Andersson, anna@example.com, +46 8 123 456");
    }
    // A dropped field is never read, so its value may have any shape.
    its["3.35"] = json!({"ip": ["203.0.113.7"]});

    let file = parsed(&one_report(its));

    let fields = &file.incidents[0].reports[0].fields;
    for id in ["1.7", "1.8", "1.9", "1.10", "1.11", "1.12", "3.35"] {
        assert_eq!(fields.get(id), None, "{id}");
    }
    assert_eq!(
        file.dropped.iter().copied().collect::<Vec<_>>(),
        ["1.10", "1.11", "1.12", "1.7", "1.8", "1.9", "3.35"]
    );
    assert_eq!(fields.to_json(), initial("INC-1"));
}

#[test]
fn text_that_is_not_json_is_refused_at_the_file() {
    let (at, reason) = refusal_of("format: tumult.incidents/v1");

    assert_eq!(at, "file");
    assert!(reason.ends_with("at line 1 column 2"), "{reason}");
}

#[test]
fn a_file_of_another_format_is_refused_at_its_format() {
    let mut other = file(json!([]));
    other["format"] = json!("tumult.incidents/v2");
    assert_eq!(
        refusal(&other),
        (
            "format".to_string(),
            "is 'tumult.incidents/v2', but this build reads tumult.incidents/v1".to_string()
        )
    );

    let national =
        json!({"schemaRef": "https://schemas.fi.se/esma/dora/v2/dora_final_schema.json"});
    assert_eq!(
        refusal(&national),
        (
            "format".to_string(),
            "is missing: a file of incidents starts with \"format\": \"tumult.incidents/v1\""
                .to_string()
        )
    );
}

#[test]
fn a_lei_without_valid_check_digits_is_refused() {
    let mut bad = file(json!([]));
    bad["lei"] = json!("529900T8BM49AURSDO56");
    assert_eq!(
        refusal(&bad),
        (
            "lei".to_string(),
            "'529900T8BM49AURSDO56' is not a LEI with valid check digits".to_string()
        )
    );

    for id in ["1.3a", "1.6", "1.14"] {
        assert_eq!(
            field_refusal(id, json!("529900T8BM49AURSDO5")),
            "'529900T8BM49AURSDO5' is not a LEI with valid check digits"
        );
    }
    assert_eq!(
        value_of("1.14", json!(OTHER_LEI)),
        FieldValue::Lei(OTHER_LEI.into())
    );
}

#[test]
fn the_affected_entity_of_a_report_is_the_entity_of_the_file() {
    assert_eq!(value_of("1.6", json!(LEI)), FieldValue::Lei(LEI.into()));
    // The submitting entity may be another one, such as the parent.
    assert_eq!(
        value_of("1.3a", json!(OTHER_LEI)),
        FieldValue::Lei(OTHER_LEI.into())
    );

    let (at, reason) = refusal(&one_report(with(initial("INC-1"), "1.6", json!(OTHER_LEI))));

    assert_eq!(at, "incidents[0].reports[0].its[\"1.6\"]");
    assert_eq!(
        reason,
        format!("names the entity {OTHER_LEI}, but the file is of {LEI}")
    );
}

#[test]
fn a_period_ends_on_or_after_the_day_it_starts() {
    let mut one_day = file(json!([]));
    one_day["period"] = json!({"from": "2026-06-30", "to": "2026-06-30"});
    assert_eq!(parsed(&one_day).period.to.to_string(), "2026-06-30");

    let mut backwards = file(json!([]));
    backwards["period"] = json!({"from": "2026-12-31", "to": "2026-01-01"});
    assert_eq!(
        refusal(&backwards),
        (
            "period".to_string(),
            "ends on 2026-01-01, before it starts on 2026-12-31".to_string()
        )
    );

    for (key, day) in [
        ("from", "2026-13-01"),
        ("to", "2026-1-31"),
        ("from", "26-01-01"),
    ] {
        let mut bad = file(json!([]));
        bad["period"][key] = json!(day);
        assert_eq!(
            refusal(&bad),
            (
                format!("period.{key}"),
                format!("'{day}' is not a day like 2026-01-31")
            )
        );
    }
}

#[test]
fn a_report_needs_its_type_of_submission_and_the_incident_reference() {
    assert_eq!(
        refusal(&one_report(without(initial("INC-1"), "1.1"))),
        (
            "incidents[0].reports[0].its".to_string(),
            "field 1.1 (Type of submission) is missing".to_string()
        )
    );
    assert_eq!(
        refusal(&one_report(without(initial("INC-1"), "2.1"))),
        (
            "incidents[0].reports[0].its".to_string(),
            "field 2.1 (Incident reference code of the financial entity) is missing".to_string()
        )
    );
}

#[test]
fn the_stage_of_a_report_comes_from_its_type_of_submission() {
    for (token, stage) in [
        ("initial_notification", Stage::Initial),
        ("intermediate_report", Stage::Intermediate),
        ("final_report", Stage::Final),
        (
            "major_incident_reclassified_as_non-major",
            Stage::Reclassified,
        ),
    ] {
        let file = parsed(&one_report(with(initial("INC-1"), "1.1", json!(token))));
        assert_eq!(file.incidents[0].reports[0].stage, stage, "{token}");
    }
    assert_eq!(
        field_refusal("1.1", json!("initial")),
        "'initial' is not one of the values of the field"
    );
}

#[test]
fn each_stage_has_a_name_and_a_rank_above_the_stage_before() {
    let names: Vec<&str> = Stage::ALL.iter().map(|stage| stage.as_str()).collect();
    assert_eq!(names, ["initial", "intermediate", "final", "reclassified"]);
    let ranks: Vec<u8> = Stage::ALL.iter().map(|stage| stage.rank()).collect();
    assert_eq!(ranks, [1, 2, 3, 4]);
    for stage in Stage::ALL {
        assert_eq!(Stage::parse(stage.as_str()), Some(stage));
    }
    assert_eq!(Stage::parse("alert"), None);
}

#[test]
fn each_kind_of_link_has_a_name() {
    let names: Vec<&str> = LinkKind::ALL.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(names, ["function", "service", "workload", "test"]);
    for kind in LinkKind::ALL {
        assert_eq!(LinkKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(LinkKind::parse("alert"), None);
}

#[test]
fn each_source_format_has_a_name() {
    assert_eq!(SourceFormat::TumultV1.as_str(), "tumult-v1");
    for format in SourceFormat::ALL {
        assert_eq!(SourceFormat::parse(format.as_str()), Some(format));
    }
    assert_eq!(SourceFormat::parse("fi-se-v1"), None);
}

#[test]
fn every_report_of_an_incident_names_the_same_reference() {
    let document = file(json!([{"reports": [
        report("2026-03-02T12:30:00Z", initial("INC-1")),
        report("2026-03-04T10:00:00Z", with(initial("INC-2"), "1.1", json!("intermediate_report"))),
    ]}]));

    assert_eq!(
        refusal(&document),
        (
            "incidents[0].reports[1].its[\"2.1\"]".to_string(),
            "is 'INC-2', but the first report of the incident has 'INC-1'".to_string()
        )
    );
}

#[test]
fn an_incident_written_twice_in_one_file_is_refused() {
    let document = file(json!([
        {"reports": [report("2026-03-02T12:30:00Z", initial("INC-1"))]},
        {"reports": [report("2026-03-02T12:30:00Z", initial("INC-2"))]},
        {"reports": [report("2026-03-04T10:00:00Z", initial("INC-1"))]},
    ]));

    assert_eq!(
        refusal(&document),
        (
            "incidents[2]".to_string(),
            "the incident 'INC-1' is also incidents[0]: put all its reports in one entry"
                .to_string()
        )
    );
}

#[test]
fn two_reports_of_one_stage_at_one_time_are_refused() {
    let corrected = with(initial("INC-1"), "2.4", json!("a corrected description"));
    let document = file(json!([{"reports": [
        report("2026-03-02T12:30:00Z", initial("INC-1")),
        report("2026-03-02T12:30:00Z", corrected.clone()),
    ]}]));
    assert_eq!(
        refusal(&document),
        (
            "incidents[0].reports[1]".to_string(),
            "is a second initial report submitted at 2026-03-02T12:30:00Z".to_string()
        )
    );

    // A correction sent later is a new report of the same stage, and two
    // stages may go in at the same time.
    let later = file(json!([{"reports": [
        report("2026-03-02T12:30:00Z", initial("INC-1")),
        report("2026-03-02T13:00:00Z", corrected),
        report("2026-03-02T13:00:00Z", with(initial("INC-1"), "1.1", json!("intermediate_report"))),
    ]}]));
    assert_eq!(parsed(&later).incidents[0].reports.len(), 3);
}

#[test]
fn an_incident_needs_at_least_one_report() {
    assert_eq!(
        refusal(&file(json!([{"reports": []}]))),
        (
            "incidents[0].reports".to_string(),
            "an incident needs at least one report".to_string()
        )
    );
}

#[test]
fn a_field_the_template_does_not_have_is_refused() {
    assert_eq!(
        field_refusal("2.11", json!("x")),
        "is not a field of the incident template of ITS 2025/302"
    );
    assert_eq!(
        field_refusal("1.3", json!("x")),
        "is not a field of the incident template of ITS 2025/302"
    );
}

#[test]
fn the_fields_of_a_report_are_an_object() {
    let (at, reason) = refusal(&one_report(json!([["2.1", "INC-1"]])));

    assert_eq!(at, "file");
    assert!(
        reason.starts_with("invalid type: sequence, expected an object of the fields of a report"),
        "{reason}"
    );
}

#[test]
fn a_key_written_twice_is_refused() {
    let twice = r#"{"format": "tumult.incidents/v1", "lei": "529900T8BM49AURSDO55",
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": [{"reports": [{"submitted_at": "2026-03-02T12:30:00Z",
            "its": {"1.1": "initial_notification", "2.1": "INC-1", "2.1": "INC-2"}}]}]}"#;
    let (at, reason) = refusal_of(twice);
    assert_eq!(at, "file");
    assert!(reason.starts_with("field 2.1 is written twice"), "{reason}");

    let lei_twice = r#"{"format": "tumult.incidents/v1", "lei": "529900T8BM49AURSDO55",
        "lei": "529900T8BM49AURSDO55",
        "period": {"from": "2026-01-01", "to": "2026-12-31"}, "incidents": []}"#;
    let (at, reason) = refusal_of(lei_twice);
    assert_eq!(at, "file");
    assert!(reason.starts_with("duplicate field `lei`"), "{reason}");
}

#[test]
fn a_key_the_format_does_not_have_is_refused() {
    let mut top = file(json!([]));
    top["incident"] = json!([]);
    let (at, reason) = refusal(&top);
    assert_eq!(at, "file");
    assert!(reason.starts_with("unknown field `incident`"), "{reason}");

    let mut in_report = report("2026-03-02T12:30:00Z", initial("INC-1"));
    in_report["stage"] = json!("initial");
    let (_, reason) = refusal(&file(json!([{"reports": [in_report]}])));
    assert!(reason.starts_with("unknown field `stage`"), "{reason}");

    let block = json!([{
        "reports": [report("2026-03-02T12:30:00Z", initial("INC-1"))],
        "tumult": {"alerts": ["x"]},
    }]);
    let (_, reason) = refusal(&file(block));
    assert!(reason.starts_with("unknown field `alerts`"), "{reason}");
}

#[test]
fn a_closed_list_takes_only_its_own_values_each_at_most_once() {
    assert_eq!(
        field_refusal("2.7", json!("radar")),
        "'radar' is not one of the values of the field"
    );
    assert_eq!(field_refusal("2.7", json!(["staff"])), "is not text");
    assert_eq!(
        field_refusal("2.5", json!(["data_losses", "radar"])),
        "'radar' is not one of the values of the field"
    );
    assert_eq!(
        field_refusal("2.5", json!(["data_losses", "data_losses"])),
        "lists 'data_losses' twice"
    );
    assert_eq!(field_refusal("2.5", json!("data_losses")), "is not a list");
    assert_eq!(field_refusal("2.5", json!([7])), "is not text");
    assert_eq!(value_of("3.13", json!([])), FieldValue::Choices(Vec::new()));
    assert_eq!(value_of("1.15", json!("SEK")), FieldValue::Choice("SEK"));
    assert_eq!(
        value_of(
            "4.2",
            json!(["process_failure_ICT_risk_management_process_failure"])
        ),
        FieldValue::Choices(vec!["process_failure_ICT_risk_management_process_failure"])
    );
}

#[test]
fn a_time_is_utc_to_the_second_and_ends_in_z() {
    assert_eq!(
        value_of("3.2", json!("1970-01-01T00:00:00Z")),
        FieldValue::Time(0)
    );
    assert_eq!(
        value_of("4.8", json!("2027-01-01T00:00:00Z")),
        FieldValue::Time(1_798_761_600 * SECOND_NS)
    );
    for bad in [
        "2026-03-02T08:10:00",
        "2026-03-02T08:10:00+01:00",
        "2026-03-02T08:10:00.5Z",
        "2026-03-02 08:10:00Z",
        "2026-03-02T8:10:00Z",
        "2026-03-02T24:00:00Z",
        "2026-02-30T08:10:00Z",
        "2026-12-31T23:59:60Z",
        "+2026-03-02T08:10:00Z",
        "1600-01-01T00:00:00Z",
    ] {
        assert_eq!(
            field_refusal("2.2", json!(bad)),
            "is not a UTC time like 2026-03-02T08:10:00Z",
            "{bad}"
        );
    }
    assert_eq!(
        field_refusal("2.2", json!(1_772_439_000)),
        "is not a UTC time like 2026-03-02T08:10:00Z"
    );

    let late = file(json!([{"reports": [report("2026-03-02T12:30", initial("INC-1"))]}]));
    assert_eq!(
        refusal(&late),
        (
            "incidents[0].reports[0].submitted_at".to_string(),
            "is not a UTC time like 2026-03-02T08:10:00Z".to_string()
        )
    );
}

/// A report of the fields `its` that its file says was sent by `by` at
/// the latest, with no time of its own.
fn report_by(by: &str, its: Value) -> Value {
    let mut report = json!({"submitted_by": by});
    report["its"] = its;
    report
}

#[test]
fn a_report_gives_the_time_it_was_sent_or_only_the_latest_time_it_was_sent_by() {
    let by = parsed(&file(json!([{"reports": [
        report_by("2026-03-02T23:59:59Z", initial("INC-1")),
    ]}])));
    let given = parsed(&one_report(initial("INC-1")));

    let by = &by.incidents[0].reports[0];
    assert_eq!(by.to_json()["submitted_by"], "2026-03-02T23:59:59Z");
    assert_eq!(by.to_json().get("submitted_at"), None);
    assert_eq!(
        by.submitted_at_ns / SECOND_NS,
        1_772_495_999,
        "it counts as sent by the end of that second"
    );
    let given = &given.incidents[0].reports[0];
    assert_eq!(given.to_json()["submitted_at"], "2026-03-02T12:30:00Z");
    assert_eq!(given.to_json().get("submitted_by"), None);
    assert_eq!(given.submitted_at_ns, SUBMITTED_NS);
}

#[test]
fn a_report_sent_after_now_by_a_time_its_file_gives_is_refused() {
    let intermediate = with(initial("INC-2"), "1.1", json!("intermediate_report"));
    let document = parsed(&file(json!([
        {"reports": [report("2026-03-02T12:30:00Z", initial("INC-1"))]},
        {"reports": [
            report_by("2026-03-05T00:00:00Z", initial("INC-2")),
            report("2026-03-04T10:00:00Z", intermediate),
        ]},
    ])));
    let at = |text: &str| {
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .timestamp_nanos_opt()
            .unwrap()
    };

    let refused = document
        .check_sent_before(at("2026-03-04T09:59:59Z"))
        .expect_err("a report is sent after now");

    assert_eq!(refused.at, "incidents[1].reports[1].submitted_at");
    assert_eq!(
        refused.reason,
        "is 2026-03-04T10:00:00Z, after the time now (2026-03-04T09:59:59Z): give the time \
         the report was sent"
    );
    assert_eq!(
        document.check_sent_before(at("2026-03-04T10:00:00Z")),
        Ok(()),
        "a report sent now, and one sent by a later time"
    );
}

#[test]
fn a_report_gives_one_of_the_time_it_was_sent_and_the_time_it_was_sent_by() {
    let mut both = report("2026-03-02T12:30:00Z", initial("INC-1"));
    both["submitted_by"] = json!("2026-03-02T23:59:59Z");
    let neither = json!({"its": initial("INC-1")});
    let cases = [
        (
            both,
            "incidents[0].reports[0]",
            "gives both submitted_at and submitted_by: give one of the two",
        ),
        (
            neither,
            "incidents[0].reports[0]",
            "gives neither submitted_at nor submitted_by: give the time the report was \
             sent, or the latest time it was sent by",
        ),
        (
            report_by("2026-03-02", initial("INC-1")),
            "incidents[0].reports[0].submitted_by",
            "is not a UTC time like 2026-03-02T08:10:00Z",
        ),
    ];
    for (one, at, reason) in cases {
        assert_eq!(
            refusal(&file(json!([{ "reports": [one] }]))),
            (at.to_string(), reason.to_string()),
            "{at}"
        );
    }
}

#[test]
fn a_duration_is_days_hours_and_minutes() {
    assert_eq!(
        value_of("3.15", json!("00:05:30")),
        FieldValue::Duration(330)
    );
    assert_eq!(
        value_of("3.15", json!("1:02:03")),
        FieldValue::Duration((26 * 60) + 3)
    );
    assert_eq!(
        value_of("3.16", json!("123:23:59")),
        FieldValue::Duration((123 * 24 + 23) * 60 + 59)
    );
    for bad in [
        "00:24:00",
        "00:00:60",
        "0000:01:00",
        "00:1:00",
        "00:01:0",
        "+1:01:00",
        "00:05",
        "00:05:30:00",
        "a:00:00",
        ":01:00",
        "00:+1:00",
    ] {
        assert_eq!(
            field_refusal("3.15", json!(bad)),
            "is not a duration like 01:05:30 (days, hours, minutes)",
            "{bad}"
        );
    }
}

#[test]
fn a_number_keeps_to_the_range_of_its_field() {
    assert_eq!(value_of("3.4", json!(0)), FieldValue::Count(0));
    assert_eq!(value_of("3.4", json!(1200)), FieldValue::Count(1200));
    assert_eq!(value_of("3.5", json!(0)), FieldValue::Number(0.0));
    assert_eq!(value_of("3.5", json!(100)), FieldValue::Number(100.0));
    assert_eq!(value_of("3.5", json!(12.5)), FieldValue::Number(12.5));
    assert_eq!(value_of("3.11", json!(0)), FieldValue::Number(0.0));
    assert_eq!(
        value_of("4.13", json!(1_500_000.25)),
        FieldValue::Number(1_500_000.25)
    );
    assert_eq!(value_of("2.9", json!(true)), FieldValue::Flag(true));
    assert_eq!(value_of("3.33", json!(false)), FieldValue::Flag(false));

    for (id, bad, reason) in [
        ("3.4", json!(-1), "is not a whole number of 0 or more"),
        ("3.4", json!(1.5), "is not a whole number of 0 or more"),
        ("3.4", json!("12"), "is not a whole number of 0 or more"),
        ("3.5", json!(100.5), "is not a percentage from 0 to 100"),
        ("3.5", json!(-0.5), "is not a percentage from 0 to 100"),
        ("3.5", json!("50"), "is not a percentage from 0 to 100"),
        ("4.14", json!(-0.01), "is not an amount of 0 or more"),
        ("4.14", json!("10"), "is not an amount of 0 or more"),
        ("2.9", json!("yes"), "is not true or false"),
    ] {
        assert_eq!(field_refusal(id, bad.clone()), reason, "{id} {bad}");
    }
}

#[test]
fn a_text_field_is_not_empty_and_not_longer_than_the_limit() {
    let longest = "x".repeat(32_767);
    assert_eq!(value_of("2.4", json!(longest)), FieldValue::Text(longest));
    assert_eq!(
        field_refusal("2.4", json!("x".repeat(32_768))),
        "is longer than 32767 characters"
    );
    // The limit counts characters, not bytes.
    let wide = "å".repeat(32_767);
    assert_eq!(value_of("2.4", json!(wide)), FieldValue::Text(wide));
    assert_eq!(field_refusal("2.4", json!(" \n")), "is empty");
    assert_eq!(field_refusal("2.4", json!(42)), "is not text");
}

#[test]
fn a_record_has_a_utc_time_and_a_text() {
    let mut bad_time = report("2026-03-02T12:30:00Z", initial("INC-1"));
    bad_time["records"] = json!([
        {"at": "2026-03-02T08:20:00Z", "text": "paged the on-call"},
        {"at": "2026-03-02 08:25", "text": "failed over"},
    ]);
    assert_eq!(
        refusal(&file(json!([{"reports": [bad_time]}]))),
        (
            "incidents[0].reports[0].records[1].at".to_string(),
            "is not a UTC time like 2026-03-02T08:10:00Z".to_string()
        )
    );

    let mut empty = report("2026-03-02T12:30:00Z", initial("INC-1"));
    empty["records"] = json!([{"at": "2026-03-02T08:20:00Z", "text": ""}]);
    assert_eq!(
        refusal(&file(json!([{"reports": [empty]}]))),
        (
            "incidents[0].reports[0].records[0].text".to_string(),
            "is empty".to_string()
        )
    );
}

#[test]
fn a_link_names_a_valid_function_id_and_no_empty_or_repeated_target() {
    let linked = |tumult: Value| {
        file(json!([{
            "reports": [report("2026-03-02T12:30:00Z", initial("INC-1"))],
            "tumult": tumult,
        }]))
    };
    let (at, reason) = refusal(&linked(json!({"functions": ["cif-0001", "CF-0042"]})));
    assert_eq!(at, "incidents[0].tumult.functions[1]");
    assert!(
        reason.starts_with("ict.entity.id 'CF-0042' is malformed"),
        "{reason}"
    );

    for kind in ["functions", "services", "workloads", "tests"] {
        assert_eq!(
            refusal(&linked(object(kind, json!(["cif-0001", "cif-0001"])))),
            (
                format!("incidents[0].tumult.{kind}[1]"),
                "names 'cif-0001' twice".to_string()
            )
        );
    }
    for kind in ["services", "workloads", "tests"] {
        assert_eq!(
            refusal(&linked(object(kind, json!(["x", " "])))),
            (
                format!("incidents[0].tumult.{kind}[1]"),
                "is empty".to_string()
            )
        );
    }
}

#[test]
fn the_fields_give_the_reference_of_the_incident_and_of_the_authority() {
    let named = with(initial("INC-1"), "3.1", json!("CAFIX0123456789AB"));
    let file = parsed(&one_report(named));
    let fields = &file.incidents[0].reports[0].fields;

    assert_eq!(fields.reference(), Some("INC-1"));
    assert_eq!(fields.authority_reference(), Some("CAFIX0123456789AB"));
    assert_eq!(fields.stage(), Some(Stage::Initial));

    let unnamed = parsed(&one_report(initial("INC-1")));
    assert_eq!(
        unnamed.incidents[0].reports[0].fields.authority_reference(),
        None
    );
}

#[test]
fn the_fields_of_a_report_read_back_from_their_json() {
    let its = json!({
        "1.1": "final_report",
        "1.3a": OTHER_LEI,
        "2.1": "INC-1",
        "2.2": "2026-03-02T08:10:00Z",
        "2.5": ["data_losses"],
        "2.9": true,
        "3.4": 12,
        "3.5": 2.5,
        "3.15": "1:02:03",
        "4.6": "lessons",
    });
    let file = parsed(&one_report(its));
    let report = &file.incidents[0].reports[0];

    let json = report.fields.to_json();

    // The duration is written with two digits of days at least.
    assert_eq!(json["3.15"], "01:02:03");
    assert_eq!(json["2.2"], "2026-03-02T08:10:00Z");
    assert_eq!(json["3.5"], 2.5);
    assert_eq!(Fields::from_json(&json.to_string()).unwrap(), report.fields);
    assert_eq!(
        report.to_json(),
        json!({
            "stage": "final",
            "submitted_at": "2026-03-02T12:30:00Z",
            "fields": json,
            "records": [],
        })
    );
}

#[test]
fn records_read_back_from_their_json() {
    let records = vec![
        Record {
            at_ns: DETECTED_NS,
            text: "paged the on-call".into(),
        },
        Record {
            at_ns: SUBMITTED_NS,
            text: "reported".into(),
        },
    ];

    let json = records_to_json(&records);

    assert_eq!(
        json,
        json!([
            {"at": "2026-03-02T08:10:00Z", "text": "paged the on-call"},
            {"at": "2026-03-02T12:30:00Z", "text": "reported"},
        ])
    );
    assert_eq!(records_from_json(&json.to_string()).unwrap(), records);
    assert_eq!(records_from_json("[]").unwrap(), Vec::<Record>::new());
}

#[test]
fn stored_fields_or_records_that_do_not_hold_are_refused() {
    let unknown = Fields::from_json(r#"{"9.9": "x"}"#).unwrap_err();
    assert_eq!(unknown.at, "fields[\"9.9\"]");
    let bad_time = Fields::from_json(r#"{"2.2": "yesterday"}"#).unwrap_err();
    assert_eq!(bad_time.at, "fields[\"2.2\"]");
    assert_eq!(Fields::from_json("[]").unwrap_err().at, "fields");
    let record = records_from_json(r#"[{"at": "now", "text": "x"}]"#).unwrap_err();
    assert_eq!(record.at, "records[0].at");
    assert_eq!(records_from_json("{").unwrap_err().at, "records");
}
