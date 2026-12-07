//! Properties of the parser of `tumult.incidents/v1`, checked on many
//! generated files.
//!
//! The workspace has no property-test crate, so a small seeded generator
//! (as in the DORA roll-up tests) makes the files. A failure names the
//! round, so it can be replayed.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use chrono::DateTime;
use serde_json::{json, Value};
use tumult_core::compliance::incidents::{
    parse, records_from_json, records_to_json, FieldKind, FieldValue, Fields, Record, Stage,
    FIELDS, FORMAT, SUBMISSION_TYPES,
};

const ROUNDS: u64 = 300;
const LEI: &str = "529900T8BM49AURSDO55";
/// LEIs with valid check digits.
const LEIS: [&str; 2] = [LEI, "7245000TESTPARENT034"];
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
        let words = [
            "failover",
            "site B",
            "å",
            "payments",
            "\"quoted\"",
            "line\nbreak",
        ];
        (0..=self.pick(4))
            .map(|_| words[self.pick(words.len())])
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A UTC time to the second, as its text and its nanoseconds.
    fn time(&mut self) -> (String, i64) {
        let seconds = self.pick(4_102_444_800) as i64;
        let text = DateTime::from_timestamp(seconds, 0)
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        (text, seconds * SECOND_NS)
    }

    /// A value of a field of `kind`, as written in a file and as read.
    /// `None` for a field the parser drops.
    fn value(&mut self, id: &str, kind: FieldKind) -> (Value, Option<FieldValue>) {
        match kind {
            FieldKind::Text => {
                let text = self.text();
                (json!(text), Some(FieldValue::Text(text)))
            }
            FieldKind::Time => {
                let (text, ns) = self.time();
                (json!(text), Some(FieldValue::Time(ns)))
            }
            FieldKind::Duration => self.duration(),
            FieldKind::Choice(list) => {
                let item = list[self.pick(list.len())];
                (json!(item), Some(FieldValue::Choice(item)))
            }
            FieldKind::Choices(list) => {
                let items: Vec<&'static str> =
                    list.iter().copied().filter(|_| self.chance()).collect();
                (json!(items), Some(FieldValue::Choices(items)))
            }
            FieldKind::Flag => {
                let flag = self.chance();
                (json!(flag), Some(FieldValue::Flag(flag)))
            }
            FieldKind::Count => {
                let count = [0, 1, u64::MAX, self.pick(1_000_000) as u64][self.pick(4)];
                (json!(count), Some(FieldValue::Count(count)))
            }
            FieldKind::Percent => {
                let percent = [0.0, 100.0, (self.next() * 100.0)][self.pick(3)];
                (json!(percent), Some(FieldValue::Number(percent)))
            }
            FieldKind::Amount => {
                let amount = [0.0, self.next() * 1e12][self.pick(2)];
                (json!(amount), Some(FieldValue::Number(amount)))
            }
            FieldKind::Lei => {
                // The affected entity is the entity of the file.
                let lei = if id == "1.6" { LEI } else { LEIS[self.pick(2)] };
                (json!(lei), Some(FieldValue::Lei(lei.to_string())))
            }
            FieldKind::NotStored => {
                let value = [json!("Anna, +46 8 123 456"), json!(7), json!({"ip": []})];
                (value[self.pick(3)].clone(), None)
            }
        }
    }

    /// A duration with one to three digits of days.
    fn duration(&mut self) -> (Value, Option<FieldValue>) {
        let days = self.pick(1000) as u32;
        let hours = self.pick(24) as u32;
        let minutes = self.pick(60) as u32;
        let text = match (days, self.pick(3)) {
            (0..=9, 0) => format!("{days}:{hours:02}:{minutes:02}"),
            (0..=99, 1) => format!("{days:02}:{hours:02}:{minutes:02}"),
            _ => format!("{days:03}:{hours:02}:{minutes:02}"),
        };
        let total = (days * 24 + hours) * 60 + minutes;
        (json!(text), Some(FieldValue::Duration(total)))
    }
}

/// A value of the wrong form for a field of `kind`.
fn wrong(kind: FieldKind) -> Option<Value> {
    Some(match kind {
        FieldKind::Text => json!(""),
        FieldKind::Time => json!("2026-03-02T08:10:00"),
        FieldKind::Duration => json!("00:24:00"),
        FieldKind::Choice(_) => json!("not-a-value"),
        FieldKind::Choices(_) => json!(["not-a-value"]),
        FieldKind::Flag => json!("true"),
        FieldKind::Count => json!(-1),
        FieldKind::Percent => json!(100.5),
        FieldKind::Amount => json!(-0.5),
        FieldKind::Lei => json!("529900T8BM49AURSDO56"),
        FieldKind::NotStored => return None,
    })
}

/// A generated report: as written in the file and as the parser reads it.
struct Generated {
    its: Value,
    fields: Vec<(&'static str, FieldValue)>,
    dropped: Vec<&'static str>,
    stage: Stage,
    records: Vec<Record>,
}

fn report(rng: &mut Lcg, reference: &str) -> Generated {
    let stage = rng.pick(SUBMISSION_TYPES.len());
    let mut its = json!({"1.1": SUBMISSION_TYPES[stage], "2.1": reference});
    let mut fields = vec![
        ("1.1", FieldValue::Choice(SUBMISSION_TYPES[stage])),
        ("2.1", FieldValue::Text(reference.to_string())),
    ];
    let mut dropped = Vec::new();
    for spec in FIELDS {
        if ["1.1", "2.1"].contains(&spec.id) || rng.pick(4) > 0 {
            continue;
        }
        let (written, read) = rng.value(spec.id, spec.kind);
        its[spec.id] = written;
        match read {
            Some(value) => fields.push((spec.id, value)),
            None => dropped.push(spec.id),
        }
    }
    let records = (0..rng.pick(3))
        .map(|_| Record {
            at_ns: rng.time().1,
            text: rng.text(),
        })
        .collect();
    Generated {
        its,
        fields,
        dropped,
        stage: Stage::ALL[stage],
        records,
    }
}

/// A generated file, with what the parser must read from each report.
fn document(rng: &mut Lcg) -> (Value, Vec<Vec<Generated>>) {
    let mut incidents = Vec::new();
    let mut expected = Vec::new();
    for i in 0..rng.pick(4) {
        let reference = format!("INC-{i}");
        let mut reports = Vec::new();
        let mut generated = Vec::new();
        for r in 0..=rng.pick(3) {
            let made = report(rng, &reference);
            let submitted = DateTime::from_timestamp(1_772_454_600 + 3600 * r as i64, 0)
                .unwrap()
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
            reports.push(json!({
                "submitted_at": submitted,
                "its": made.its,
                "records": records_to_json(&made.records),
            }));
            generated.push(made);
        }
        let functions: Vec<String> = (0..rng.pick(3)).map(|n| format!("cif-000{n}")).collect();
        incidents.push(json!({"reports": reports, "tumult": {"functions": functions}}));
        expected.push(generated);
    }
    let file = json!({
        "format": FORMAT,
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": incidents,
    });
    (file, expected)
}

#[test]
fn every_generated_file_reads_as_it_was_written_and_its_reports_read_back_from_json() {
    for round in 0..ROUNDS {
        let mut rng = Lcg(round);
        let (written, expected) = document(&mut rng);

        let file = parse(&written.to_string())
            .unwrap_or_else(|e| panic!("round {round}: {e}\n{written:#}"));

        assert_eq!(file.incidents.len(), expected.len(), "round {round}");
        let mut dropped: Vec<&str> = expected
            .iter()
            .flatten()
            .flat_map(|made| made.dropped.iter().copied())
            .collect();
        dropped.sort_unstable();
        dropped.dedup();
        let mut seen: Vec<&str> = file.dropped.iter().copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, dropped, "round {round}");
        for (incident, generated) in file.incidents.iter().zip(&expected) {
            assert_eq!(incident.reports.len(), generated.len(), "round {round}");
            for (report, made) in incident.reports.iter().zip(generated) {
                assert_eq!(report.stage, made.stage, "round {round}");
                assert_eq!(report.records, made.records, "round {round}");
                let mut read: Vec<(&str, &FieldValue)> =
                    made.fields.iter().map(|(id, value)| (*id, value)).collect();
                read.sort_by_key(|(id, _)| *id);
                for (id, value) in &read {
                    assert_eq!(report.fields.get(id), Some(*value), "round {round} {id}");
                }
                let json = report.fields.to_json();
                assert_eq!(json.as_object().unwrap().len(), read.len(), "round {round}");
                assert_eq!(
                    Fields::from_json(&json.to_string()).unwrap(),
                    report.fields,
                    "round {round}"
                );
                let records = records_to_json(&report.records).to_string();
                assert_eq!(
                    records_from_json(&records).unwrap(),
                    report.records,
                    "round {round}"
                );
            }
        }
    }
}

#[test]
fn a_generated_file_with_one_wrong_value_is_refused_at_that_field() {
    let mut refused = 0;
    for round in 0..ROUNDS {
        let mut rng = Lcg(round);
        let (mut written, _) = document(&mut rng);
        let incidents = written["incidents"].as_array().map_or(0, Vec::len);
        if incidents == 0 {
            continue;
        }
        let i = rng.pick(incidents);
        let r = rng.pick(written["incidents"][i]["reports"].as_array().unwrap().len());
        let spec = FIELDS[rng.pick(FIELDS.len())];
        let Some(bad) = wrong(spec.kind) else {
            continue;
        };
        written["incidents"][i]["reports"][r]["its"][spec.id] = bad;

        let error = parse(&written.to_string()).expect_err(&format!("round {round}"));

        assert_eq!(
            error.at,
            format!("incidents[{i}].reports[{r}].its[\"{}\"]", spec.id),
            "round {round}: {error}"
        );
        refused += 1;
    }
    assert!(
        refused > ROUNDS / 2,
        "only {refused} rounds changed a value"
    );
}
