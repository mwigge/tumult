//! The JSON Schema of `tumult.incidents/v1`, kept in
//! `docs/schemas/tumult.incidents.v1.schema.json`, is made from the field
//! table the parser reads, so the two cannot drift apart. When the table
//! changes on purpose, `TUMULT_BLESS=1` writes the file again.

use std::path::Path;

use serde_json::{json, Map, Value};
use tumult_core::compliance::incidents::{parse, FieldKind, FIELDS, FORMAT, TEXT_MAX_CHARS};
use tumult_core::compliance::{ENTITY_ID_MAX_LEN, ENTITY_ID_PATTERN};

const TIME_PATTERN: &str = r"^\d{4}-\d{2}-\d{2}T(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\dZ$";
const DURATION_PATTERN: &str = r"^\d{1,3}:(?:[01]\d|2[0-3]):[0-5]\d$";

/// The schema of one field of the template.
fn field_schema(name: &str, kind: FieldKind) -> Value {
    let mut schema = match kind {
        FieldKind::Text => json!({"$ref": "#/$defs/text"}),
        FieldKind::Time => json!({"$ref": "#/$defs/time"}),
        FieldKind::Duration => json!({"$ref": "#/$defs/duration"}),
        FieldKind::Choice(list) => json!({"type": "string", "enum": list}),
        FieldKind::Choices(list) => json!({
            "type": "array",
            "uniqueItems": true,
            "items": {"type": "string", "enum": list},
        }),
        FieldKind::Flag => json!({"type": "boolean"}),
        FieldKind::Count => json!({"type": "integer", "minimum": 0}),
        FieldKind::Percent => json!({"type": "number", "minimum": 0, "maximum": 100}),
        FieldKind::Amount => json!({"type": "number", "minimum": 0}),
        FieldKind::Lei => json!({"$ref": "#/$defs/lei"}),
        FieldKind::NotStored => json!({
            "description": "Not stored: Tumult drops this field when it reads the file.",
        }),
    };
    schema["title"] = json!(name);
    schema
}

/// The schema of a list of link targets, each named once.
fn targets(item: Value) -> Value {
    let mut targets = json!({"type": "array", "uniqueItems": true});
    targets["items"] = item;
    targets
}

fn schema() -> Value {
    let mut its = Map::new();
    for spec in FIELDS {
        its.insert(spec.id.to_string(), field_schema(spec.name, spec.kind));
    }
    let name = json!({"type": "string", "pattern": r"\S"});
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://tumult.rs/schemas/tumult.incidents.v1.schema.json",
        "title": "Tumult incidents, version 1",
        "description": "Major ICT-related incidents of one financial entity in one period, \
            each as the reports sent to the competent authority. The keys under its are the \
            field numbers of the incident template of ITS (EU) 2025/302. A file with no \
            incident says the entity had none in the period.",
        "type": "object",
        "additionalProperties": false,
        "required": ["format", "lei", "period", "incidents"],
        "properties": {
            "format": {"const": FORMAT},
            "lei": {"$ref": "#/$defs/lei"},
            "period": {
                "type": "object",
                "additionalProperties": false,
                "required": ["from", "to"],
                "properties": {"from": {"$ref": "#/$defs/day"}, "to": {"$ref": "#/$defs/day"}},
            },
            "incidents": {"type": "array", "items": {"$ref": "#/$defs/incident"}},
        },
        "$defs": {
            "lei": {
                "description": "A LEI (ISO 17442) with valid MOD 97-10 check digits.",
                "type": "string",
                "pattern": "^[A-Z0-9]{18}[0-9]{2}$",
            },
            "day": {"type": "string", "format": "date", "pattern": r"^\d{4}-\d{2}-\d{2}$"},
            "time": {
                "description": "A UTC time to the second.",
                "type": "string",
                "pattern": TIME_PATTERN,
            },
            "duration": {
                "description": "Days, hours and minutes: DD:HH:MM.",
                "type": "string",
                "pattern": DURATION_PATTERN,
            },
            "text": {
                "type": "string",
                "minLength": 1,
                "maxLength": TEXT_MAX_CHARS,
                "pattern": r"\S",
            },
            "incident": {
                "type": "object",
                "additionalProperties": false,
                "required": ["reports"],
                "properties": {
                    "reports": {
                        "description": "Every report has the same field 2.1.",
                        "type": "array",
                        "minItems": 1,
                        "items": {"$ref": "#/$defs/report"},
                    },
                    "tumult": {"$ref": "#/$defs/tumult"},
                },
            },
            "report": {
                "description": "A report gives submitted_at, the time it was sent, or, \
                    when its source gives no time of its own, submitted_by, the latest time \
                    it was sent by.",
                "type": "object",
                "additionalProperties": false,
                "required": ["its"],
                "oneOf": [{"required": ["submitted_at"]}, {"required": ["submitted_by"]}],
                "properties": {
                    "submitted_at": {"$ref": "#/$defs/time"},
                    "submitted_by": {"$ref": "#/$defs/time"},
                    "its": {"$ref": "#/$defs/its"},
                    "records": {
                        "description": "What the entity did, with times: the records of \
                            activities of DORA Art. 11(8).",
                        "type": "array",
                        "items": {"$ref": "#/$defs/record"},
                    },
                },
            },
            "its": {
                "description": "Field 1.1 gives the stage of the report. Field 1.6, when \
                    present, is the LEI of the file.",
                "type": "object",
                "additionalProperties": false,
                "required": ["1.1", "2.1"],
                "properties": its,
            },
            "record": {
                "type": "object",
                "additionalProperties": false,
                "required": ["at", "text"],
                "properties": {"at": {"$ref": "#/$defs/time"}, "text": {"$ref": "#/$defs/text"}},
            },
            "tumult": {
                "description": "What the incident touches in Tumult. No function means the \
                    whole legal entity.",
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "functions": targets(json!({
                        "type": "string",
                        "pattern": ENTITY_ID_PATTERN,
                        "maxLength": ENTITY_ID_MAX_LEN,
                    })),
                    "services": targets(name.clone()),
                    "workloads": targets(name.clone()),
                    "tests": targets(name),
                },
            },
        },
    })
}

/// `value` with the keys of each object in order. `serde_json` keeps the
/// order of insertion in some builds of the workspace and sorts the keys
/// in others, so the kept text is made the same in both.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

#[test]
fn the_kept_json_schema_is_made_from_the_field_table() {
    let text = serde_json::to_string_pretty(&sorted(schema())).unwrap() + "\n";

    let kept = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/schemas/tumult.incidents.v1.schema.json");
    tumult_test_utils::assert_kept(&kept, &text);
}

#[test]
fn the_schema_lists_every_field_of_the_template_and_the_two_required_ones() {
    let schema = schema();
    let its = &schema["$defs"]["its"];

    assert_eq!(its["properties"].as_object().unwrap().len(), 77);
    assert_eq!(its["required"], json!(["1.1", "2.1"]));
    assert_eq!(
        its["properties"]["2.7"]["enum"].as_array().unwrap().len(),
        11
    );
}

#[test]
fn the_example_of_the_module_documentation_is_a_file_the_parser_takes() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/compliance/incidents/mod.rs"),
    )
    .unwrap();
    let (_, after) = source.split_once("//! ```json\n").unwrap();
    let (block, _) = after.split_once("//! ```\n").unwrap();
    let example: String = block
        .lines()
        .map(|line| line.trim_start_matches("//!").trim_start_matches(' '))
        .collect::<Vec<_>>()
        .join("\n");

    let file = parse(&example).unwrap_or_else(|e| panic!("{e}\n{example}"));

    assert_eq!(file.incidents.len(), 1);
    assert_eq!(file.incidents[0].reference, "INC-2026-042");
    assert_eq!(file.incidents[0].links.tests, ["db-failover"]);
}
