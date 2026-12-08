//! Properties of the adapters of incident reports, checked on many
//! generated files of Finansinspektionen (Sweden) and of the CSSF
//! (Luxembourg).
//!
//! As in `incident_file_properties.rs`, a small seeded generator makes the
//! files. A failure names the round, so it can be replayed.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Map, Value};
use tumult_core::compliance::incidents::adapters::{
    cssf_dictir_v1, fi_se_v2, Adapted, CssfKey, Options, CSSF_DICTIR_V1_SECTIONS, FI_SE_V2_KEYS,
    FI_SE_V2_ROW_KEYS, FI_SE_V2_SCHEMAS,
};
use tumult_core::compliance::incidents::{
    field, parse, FieldKind, FieldValue, Stage, SUBMISSION_TYPES,
};

const ROUNDS: u64 = 300;
const LEI: &str = "529900T8BM49AURSDO55";
/// LEIs with valid check digits.
const LEIS: [&str; 3] = [LEI, "7245000TESTPARENT034", "5299000SUBMITTERSE43"];
const OTHER_LEI: &str = "5299000AFFECTEDBSE93";
const SECOND_NS: i64 = 1_000_000_000;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1_u64 << 53) as f64)
    }

    fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }

    fn chance(&mut self) -> bool {
        self.next() < 0.5
    }

    fn text(&mut self) -> String {
        let words = ["failover", "site B", "å", "\"quoted\"", "line\nbreak"];
        (0..=self.pick(3))
            .map(|_| words[self.pick(words.len())])
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Seconds since the Unix epoch, before 2100.
    fn seconds(&mut self) -> i64 {
        self.pick(4_102_444_800) as i64
    }

    /// A UTC time as FI writes it, and as it is read.
    fn utc_time(&mut self) -> (Value, FieldValue) {
        let seconds = self.seconds();
        let text = DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        (json!(text), FieldValue::Time(seconds * SECOND_NS))
    }

    /// A time as the CSSF may write it: RFC 3339, in any offset, with or
    /// without a fraction of a second. It is read in UTC to the second.
    fn rfc3339_time(&mut self) -> (Value, FieldValue) {
        let seconds = self.seconds();
        let offset = [0, 3600, 7200, -5 * 3600, 19_800][self.pick(5)];
        let fraction = ["", ".5", ".000", ".483912"][self.pick(4)];
        let local = DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(offset).unwrap());
        let zone = if offset == 0 && self.chance() {
            "Z".to_string()
        } else {
            local.format("%:z").to_string()
        };
        let text = format!("{}{fraction}{zone}", local.format("%Y-%m-%dT%H:%M:%S"));
        (json!(text), FieldValue::Time(seconds * SECOND_NS))
    }

    /// A duration with up to `day_digits` digits of days.
    fn duration(&mut self, day_digits: u32) -> (Value, FieldValue) {
        let days = self.pick(10_usize.pow(day_digits)) as u32;
        let hours = self.pick(24) as u32;
        let minutes = self.pick(60) as u32;
        let text = format!("{days:02}:{hours:02}:{minutes:02}");
        (
            json!(text),
            FieldValue::Duration((days * 24 + hours) * 60 + minutes),
        )
    }

    /// A value of a field of `kind` that both authorities write the same
    /// way, and the value read. `None` for a field Tumult does not keep.
    fn plain(&mut self, kind: FieldKind) -> (Value, Option<FieldValue>) {
        let (written, read) = match kind {
            FieldKind::Text => {
                let text = self.text();
                (json!(text), FieldValue::Text(text))
            }
            FieldKind::Flag => {
                let flag = self.chance();
                (json!(flag), FieldValue::Flag(flag))
            }
            FieldKind::Count => {
                let count = [0, 1, self.pick(1_000_000) as u64][self.pick(3)];
                (json!(count), FieldValue::Count(count))
            }
            FieldKind::Percent => {
                let percent = [0.0, 100.0, (self.next() * 100.0)][self.pick(3)];
                (json!(percent), FieldValue::Number(percent))
            }
            FieldKind::Amount => {
                let amount = [0.0, self.next() * 1e9][self.pick(2)];
                (json!(amount), FieldValue::Number(amount))
            }
            FieldKind::Lei => {
                let lei = LEIS[self.pick(LEIS.len())];
                (json!(lei), FieldValue::Lei(lei.to_string()))
            }
            FieldKind::NotStored => {
                let value = ["Kim, +46 8 000 000", "198.51.100.7"][self.pick(2)];
                return (json!(value), None);
            }
            FieldKind::Time => {
                let (written, read) = self.utc_time();
                (written, read)
            }
            FieldKind::Duration => self.duration(3),
            FieldKind::Choice(list) => {
                let item = list[self.pick(list.len())];
                (json!(item), FieldValue::Choice(item))
            }
            FieldKind::Choices(list) => {
                let items: Vec<&'static str> =
                    list.iter().copied().filter(|_| self.chance()).collect();
                (json!(items), FieldValue::Choices(items))
            }
        };
        (written, Some(read))
    }
}

/// What an adapter must read from a generated file.
#[derive(Default)]
struct Expected {
    lei: String,
    reference: String,
    submitted_at_ns: i64,
    /// How many reports, from the first, the file gives no time of their
    /// own: each was sent by `submitted_at_ns`.
    untimed: usize,
    /// The fields of each report, by stage.
    reports: BTreeMap<u8, (Stage, BTreeMap<&'static str, FieldValue>)>,
    dropped: BTreeSet<&'static str>,
}

impl Expected {
    fn keep(&mut self, stage: Stage, id: &'static str, read: Option<FieldValue>) {
        match read {
            Some(value) => {
                self.reports
                    .entry(stage.rank())
                    .or_insert_with(|| (stage, BTreeMap::new()))
                    .1
                    .insert(id, value);
            }
            None => {
                self.dropped.insert(id);
            }
        }
    }
}

/// Check that `adapted` holds what `expected` says, and that the parser
/// reads its document as the same file.
fn check(round: u64, adapted: &Adapted, expected: &Expected) {
    let reread = parse(&adapted.document).unwrap_or_else(|e| panic!("round {round}: {e}"));
    assert_eq!(reread.incidents, adapted.file.incidents, "round {round}");
    assert_eq!(reread.period, adapted.file.period, "round {round}");
    assert_eq!(adapted.file.lei, expected.lei, "round {round}");
    assert_eq!(adapted.file.dropped, expected.dropped, "round {round}");
    assert_eq!(adapted.file.incidents.len(), 1, "round {round}");
    let incident = &adapted.file.incidents[0];
    assert_eq!(incident.reference, expected.reference, "round {round}");
    let stages: Vec<Stage> = incident.reports.iter().map(|report| report.stage).collect();
    let wanted: Vec<Stage> = expected.reports.values().map(|(stage, _)| *stage).collect();
    assert_eq!(stages, wanted, "round {round}");
    let reports = incident.reports.iter().zip(expected.reports.values());
    for (place, (report, (stage, fields))) in reports.enumerate() {
        assert_eq!(
            report.submitted_at_ns, expected.submitted_at_ns,
            "round {round}"
        );
        assert_eq!(
            report.time_given,
            place >= expected.untimed,
            "round {round}: report {place}"
        );
        let token = SUBMISSION_TYPES[usize::from(stage.rank() - 1)];
        assert_eq!(
            report.fields.get("1.1"),
            Some(&FieldValue::Choice(token)),
            "round {round}"
        );
        assert_eq!(
            report.fields.reference(),
            Some(expected.reference.as_str()),
            "round {round}"
        );
        for (id, value) in fields {
            assert_eq!(report.fields.get(id), Some(value), "round {round} {id}");
        }
        let kept = report.fields.to_json().as_object().unwrap().len();
        let named = fields.len() + usize::from(!fields.contains_key("1.1"));
        let named = named + usize::from(!fields.contains_key("2.1"));
        assert_eq!(kept, named, "round {round}: {:?}", report.fields);
    }
}

// --- Finansinspektionen ---

/// A generated report to FI, with what the adapter must read from it and
/// the options it needs.
fn fi_report(rng: &mut Lcg) -> (Value, Options, Expected) {
    let schema = rng.pick(FI_SE_V2_SCHEMAS.len());
    let (schema_ref, schema_stage) = FI_SE_V2_SCHEMAS[schema];
    let stage = if rng.pick(5) == 0 {
        Stage::Reclassified
    } else {
        schema_stage
    };
    let reference = format!("INC-{}", rng.pick(1000));
    let day = DateTime::from_timestamp(rng.seconds(), 0)
        .unwrap()
        .date_naive();
    let mut expected = Expected {
        reference: reference.clone(),
        submitted_at_ns: day
            .and_hms_opt(23, 59, 59)
            .unwrap()
            .and_utc()
            .timestamp_nanos_opt()
            .unwrap(),
        // A report to FI gives only its day.
        untimed: 1,
        ..Expected::default()
    };
    let token = SUBMISSION_TYPES[usize::from(stage.rank() - 1)];
    let mut data = Map::new();
    data.insert("incidentSubmission".into(), json!(token));
    data.insert("financialEntityCode".into(), json!(reference));
    expected.keep(stage, "1.1", Some(FieldValue::Choice(token)));
    expected.keep(stage, "2.1", Some(FieldValue::Text(reference.clone())));
    for (key, id) in FI_SE_V2_KEYS {
        if ["1.1", "2.1", "1.3a"].contains(id) || rng.pick(3) > 0 {
            continue;
        }
        let (written, read) = rng.plain(field(id).unwrap().kind);
        data.insert((*key).to_string(), written);
        expected.keep(stage, id, read);
    }
    let mut options = Options::default();
    let mut file = json!({
        "schemaRef": schema_ref,
        "reportingDate": day.format("%Y-%m-%d").to_string(),
        "financialEntityId": "99999",
        "resubmission": rng.chance(),
        "consolidationScope": "Unspecified",
    });
    let rows = rng.pick(3);
    let named = rows > 0 && rng.chance();
    let mut leis = [LEI, OTHER_LEI];
    if rng.chance() {
        leis.reverse();
    }
    let FieldKind::Choices(entity_types) = field("1.4").unwrap().kind else {
        unreachable!()
    };
    let mut table = Vec::new();
    for (row, row_lei) in leis.iter().enumerate().take(rows) {
        let mut entry = Map::new();
        let types = vec![entity_types[rng.pick(entity_types.len())]];
        entry.insert("affectedEntityType".into(), json!(types));
        let name = format!("Entity {row}");
        entry.insert("affectedEntity-name".into(), json!(name));
        if named || rows == 2 {
            entry.insert("affectedEntity-LEI".into(), json!(row_lei));
        }
        if row == 0 {
            expected.keep(stage, "1.4", Some(FieldValue::Choices(types)));
            expected.keep(stage, "1.5", Some(FieldValue::Text(name)));
        }
        table.push(Value::Object(entry));
    }
    // The entity of the file is the first row: the only one, or the one the
    // option picks.
    expected.lei = leis[0].to_string();
    if named || rows == 2 {
        expected.keep(stage, "1.6", Some(FieldValue::Lei(leis[0].to_string())));
    }
    if rows == 2 {
        options.lei = Some(leis[0].to_string());
    }
    // With no LEI in the rows, the entity is the submitting entity, or the
    // one the option names.
    let submitter = if named || rows == 2 {
        LEIS[rng.pick(LEIS.len())]
    } else {
        leis[0]
    };
    if rng.chance() {
        data.insert("submittingEntity-LEI".into(), json!(submitter));
        expected.keep(stage, "1.3a", Some(FieldValue::Lei(submitter.to_string())));
    } else if !(named || rows == 2) {
        options.lei = Some(leis[0].to_string());
    }
    if rows > 0 {
        file["DYN-ROWS-Initial_report_affectedEntities"] = Value::Array(table);
    }
    file["data"] = Value::Object(data);
    (file, options, expected)
}

#[test]
fn every_generated_report_to_fi_maps_to_a_file_the_parser_takes() {
    let mut kept = 0;
    for round in 0..ROUNDS {
        let mut rng = Lcg(round);
        let (file, options, expected) = fi_report(&mut rng);
        let bytes = serde_json::to_vec(&file).unwrap();

        let adapted =
            fi_se_v2(&bytes, &options).unwrap_or_else(|e| panic!("round {round}: {e}\n{file:#}"));

        check(round, &adapted, &expected);
        kept += expected
            .reports
            .values()
            .map(|(_, f)| f.len())
            .sum::<usize>();
    }
    assert!(kept > ROUNDS as usize * 15, "only {kept} fields were made");
}

#[test]
fn the_fi_keys_and_row_keys_are_distinct() {
    let keys: BTreeSet<&str> = FI_SE_V2_KEYS
        .iter()
        .chain(FI_SE_V2_ROW_KEYS)
        .map(|(key, _)| *key)
        .collect();

    assert_eq!(keys.len(), FI_SE_V2_KEYS.len() + FI_SE_V2_ROW_KEYS.len());
}

// --- The CSSF ---

/// A value of the CSSF for a key read as `target`, and what is read: the
/// number of the field and its value, or `None` for a field Tumult does
/// not keep.
fn cssf_value(rng: &mut Lcg, target: CssfKey) -> (Value, &'static str, Option<FieldValue>) {
    match target {
        CssfKey::Field(id) => {
            let kind = field(id).unwrap().kind;
            let (written, read) = match kind {
                FieldKind::Duration => {
                    let (written, read) = rng.duration(2);
                    (written, Some(read))
                }
                _ => rng.plain(kind),
            };
            (written, id, read)
        }
        CssfKey::Time(id) => {
            let (written, read) = rng.rfc3339_time();
            (written, id, Some(read))
        }
        CssfKey::YesNo(id) => {
            let flag = rng.chance();
            (
                json!(if flag { "YES" } else { "NO" }),
                id,
                Some(FieldValue::Flag(flag)),
            )
        }
        CssfKey::Token(table) => {
            if let FieldKind::Choice(_) = field(table.field).unwrap().kind {
                let (token, value) = table.values[rng.pick(table.values.len())];
                return (json!(token), table.field, Some(FieldValue::Choice(value)));
            }
            let picked: Vec<(&str, &'static str)> = table
                .values
                .iter()
                .copied()
                .filter(|_| rng.pick(4) == 0)
                .collect();
            let tokens: Vec<&str> = picked.iter().map(|(token, _)| *token).collect();
            let values = picked.iter().map(|(_, value)| *value).collect();
            (
                json!(tokens),
                table.field,
                Some(FieldValue::Choices(values)),
            )
        }
        CssfKey::SubmitterCode => {
            if rng.chance() {
                let lei = LEIS[rng.pick(LEIS.len())];
                (json!(lei), "1.3a", Some(FieldValue::Lei(lei.to_string())))
            } else {
                let code = "LUB123456";
                (
                    json!(code),
                    "1.3b",
                    Some(FieldValue::Text(code.to_string())),
                )
            }
        }
        CssfKey::Reclassified | CssfKey::ReclassificationReasons | CssfKey::NotKept => {
            unreachable!("not generated as a field")
        }
    }
}

/// A generated DICTIR file, with what the adapter must read from it and
/// the options it needs.
fn cssf_report(rng: &mut Lcg) -> (Value, Options, Expected) {
    let reference = format!("INC-{}", rng.pick(1000));
    let (created, created_at) = rng.rfc3339_time();
    let FieldValue::Time(submitted_at_ns) = created_at else {
        unreachable!()
    };
    let mut expected = Expected {
        lei: LEI.to_string(),
        reference: reference.clone(),
        submitted_at_ns,
        ..Expected::default()
    };
    let mut options = Options::default();
    let mut payload = Map::new();
    let reclassified = rng.pick(5) == 0;
    for (s, section) in CSSF_DICTIR_V1_SECTIONS.iter().enumerate() {
        let present = if s == 0 {
            rng.pick(5) > 0
        } else {
            rng.chance()
        };
        if !present {
            continue;
        }
        let mut object = Map::new();
        let mut own = BTreeMap::new();
        for (key, target) in section.keys {
            let written = match target {
                CssfKey::NotKept if rng.pick(3) == 0 => json!(rng.text()),
                CssfKey::Reclassified => json!(reclassified),
                CssfKey::ReclassificationReasons if rng.chance() => {
                    let reasons = rng.text();
                    if reclassified {
                        let read = Some(FieldValue::Text(reasons.clone()));
                        expected.keep(Stage::Reclassified, "2.10", read);
                    }
                    json!(reasons)
                }
                CssfKey::Field("2.1") => json!(reference),
                CssfKey::Field("1.6") => json!(LEI),
                CssfKey::NotKept | CssfKey::ReclassificationReasons => continue,
                _ if rng.pick(3) > 0 => continue,
                _ => {
                    let (written, id, read) = cssf_value(rng, *target);
                    match read {
                        Some(value) => {
                            own.insert(id, value);
                        }
                        None => {
                            expected.dropped.insert(id);
                        }
                    }
                    written
                }
            };
            object.insert((*key).to_string(), written);
        }
        // A section gives a report when it has a field of the template
        // besides the reference and the LEI.
        if !own.is_empty() {
            if s == 0 {
                own.insert("1.6", FieldValue::Lei(LEI.to_string()));
            }
            let token = SUBMISSION_TYPES[usize::from(section.stage.rank() - 1)];
            own.insert("1.1", FieldValue::Choice(token));
            for (id, value) in own {
                expected.keep(section.stage, id, Some(value));
            }
        }
        payload.insert(section.key.to_string(), Value::Object(object));
    }
    if reclassified && payload.contains_key("initialNotification") {
        let token = SUBMISSION_TYPES[3];
        expected.keep(Stage::Reclassified, "1.1", Some(FieldValue::Choice(token)));
    } else {
        expected.reports.remove(&Stage::Reclassified.rank());
    }
    if expected.reports.is_empty() {
        let (written, read) = rng.plain(FieldKind::Text);
        let last = payload.entry("finalReport").or_insert_with(|| json!({}));
        last["incidentRootCauseInfo"] = written;
        expected.keep(Stage::Final, "4.5", read);
        expected.keep(
            Stage::Final,
            "1.1",
            Some(FieldValue::Choice(SUBMISSION_TYPES[2])),
        );
    }
    if !payload.contains_key("initialNotification") {
        options.lei = Some(LEI.to_string());
        options.reference = Some(reference.clone());
    }
    // Each section before the last has no time of its own; the last, and a
    // reclassification after it, have the time of the file.
    let sections = expected
        .reports
        .values()
        .filter(|(stage, _)| *stage != Stage::Reclassified)
        .count();
    expected.untimed = sections.saturating_sub(1);
    let file = json!({
        "header": {
            "reportUid": "4f6c2a52-8a0e-4d55-9b3e-2c1f0e7d9a10",
            "reportType": "DICTIR",
            "version": "v1.0.0",
            "creationTimestamp": created,
        },
        "payload": payload,
    });
    (file, options, expected)
}

#[test]
fn every_generated_cssf_file_maps_to_a_file_the_parser_takes() {
    let mut reports = 0;
    for round in 0..ROUNDS {
        let mut rng = Lcg(round);
        let (file, options, expected) = cssf_report(&mut rng);
        let bytes = serde_json::to_vec(&file).unwrap();

        let adapted = cssf_dictir_v1(&bytes, &options)
            .unwrap_or_else(|e| panic!("round {round}: {e}\n{file:#}"));

        check(round, &adapted, &expected);
        reports += expected.reports.len();
    }
    assert!(
        reports > ROUNDS as usize * 3 / 2,
        "only {reports} reports were made"
    );
}

#[test]
fn a_generated_cssf_file_with_one_token_outside_its_table_is_refused_at_that_key() {
    let mut refused = 0;
    for round in 0..ROUNDS {
        let mut rng = Lcg(round);
        let (mut file, options, _) = cssf_report(&mut rng);
        let tokens: Vec<(&str, &str)> = CSSF_DICTIR_V1_SECTIONS
            .iter()
            .flat_map(|section| {
                section.keys.iter().filter_map(move |(key, target)| {
                    matches!(target, CssfKey::Token(_) | CssfKey::YesNo(_))
                        .then_some((section.key, *key))
                })
            })
            .filter(|(section, key)| file["payload"][section].get(key).is_some())
            .collect();
        if tokens.is_empty() {
            continue;
        }
        let (section, key) = tokens[rng.pick(tokens.len())];
        let value = &mut file["payload"][section][key];
        let at = if value.is_array() {
            *value = json!(["NOT_A_TOKEN"]);
            format!("payload.{section}.{key}[0]")
        } else {
            *value = json!("NOT_A_TOKEN");
            format!("payload.{section}.{key}")
        };
        let bytes = serde_json::to_vec(&file).unwrap();

        let error = cssf_dictir_v1(&bytes, &options).expect_err(&format!("round {round}"));

        assert_eq!(error.at, at, "round {round}: {error}");
        assert!(
            error
                .reason
                .starts_with("'NOT_A_TOKEN' is not one of the values"),
            "round {round}: {error}"
        );
        refused += 1;
    }
    assert!(
        refused > ROUNDS as usize / 2,
        "only {refused} rounds changed a token"
    );
}
