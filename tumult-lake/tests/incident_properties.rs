//! Properties of the incident tables, checked on many generated imports
//! against a plain model: a version is kept once per stage and content,
//! each import says what it did with each incident, and the view
//! `incident_latest` gives each field of the newest version that has it.
//!
//! The workspace has no property-test crate, so a small seeded generator
//! (as in the DORA roll-up tests) makes the imports. A failure names the
//! round, so it can be replayed.

#![cfg(feature = "duckdb")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::collections::BTreeMap;

use serde_json::{json, Value};
use tumult_core::compliance::incidents::{parse, FieldValue, IncidentFile, Report, SourceFormat};
use tumult_lake::{input_hash, IncidentImport, IncidentOutcome, Store};

const ROUNDS: u64 = 40;
const LEI: &str = "529900T8BM49AURSDO55";
const REFERENCES: [&str; 3] = ["INC-a", "INC-b", "INC-c"];
const STAGES: [&str; 4] = [
    "initial_notification",
    "intermediate_report",
    "final_report",
    "major_incident_reclassified_as_non-major",
];
/// Few times, so that reports of one stage often share one.
const TIMES: [&str; 3] = [
    "2026-03-02T12:30:00Z",
    "2026-03-04T10:00:00Z",
    "2026-03-30T15:00:00Z",
];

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

    /// One of `values`, as JSON.
    fn one_of(&mut self, values: &[Value]) -> Value {
        values[self.pick(values.len())].clone()
    }

    /// A report of the incident `reference`, as written in a file.
    fn report(&mut self, reference: &str) -> Value {
        let mut its = json!({"1.1": STAGES[self.pick(4)], "2.1": reference});
        if self.chance() {
            its["2.4"] = self.one_of(&[json!("down"), json!("slow"), json!("back")]);
        }
        if self.chance() {
            its["4.6"] = self.one_of(&[json!("lesson one"), json!("lesson two")]);
        }
        if self.chance() {
            its["3.15"] = self.one_of(&[json!("00:05:30"), json!("01:00:00")]);
        }
        if self.chance() {
            its["2.5"] = self.one_of(&[
                json!(["data_losses"]),
                json!(["economic_impact", "data_losses"]),
            ]);
        }
        let records: Vec<Value> = (0..self.pick(3))
            .map(|n| {
                let text = self.one_of(&[json!("paged"), json!("failed over")]);
                json!({"at": TIMES[n], "text": text})
            })
            .collect();
        json!({"submitted_at": TIMES[self.pick(3)], "its": its, "records": records})
    }

    /// The files of one round, in the order they are imported. A file may
    /// come again unchanged.
    fn files(&mut self) -> Vec<Value> {
        let mut files: Vec<Value> = Vec::new();
        for _ in 0..=self.pick(4) {
            if !files.is_empty() && self.pick(4) == 0 {
                files.push(files[self.pick(files.len())].clone());
                continue;
            }
            let mut incidents = Vec::new();
            for reference in REFERENCES {
                if self.chance() {
                    continue;
                }
                let mut reports: Vec<Value> = Vec::new();
                for _ in 0..=self.pick(3) {
                    let report = self.report(reference);
                    let clash = reports.iter().any(|kept| {
                        kept["its"]["1.1"] == report["its"]["1.1"]
                            && kept["submitted_at"] == report["submitted_at"]
                    });
                    if !clash {
                        reports.push(report);
                    }
                }
                let tests: Vec<&str> = ["t1", "t2"].into_iter().filter(|_| self.chance()).collect();
                incidents.push(json!({"reports": reports, "tumult": {"tests": tests}}));
            }
            files.push(json!({
                "format": "tumult.incidents/v1",
                "lei": LEI,
                "period": {"from": "2026-01-01", "to": "2026-12-31"},
                "incidents": incidents,
            }));
        }
        files
    }
}

/// A version the model keeps: the report and when it was stored.
struct Kept {
    report: Report,
    recorded_at_ns: i64,
}

/// What the lake must hold, worked out without it.
#[derive(Default)]
struct Model {
    versions: BTreeMap<String, Vec<Kept>>,
    links: BTreeMap<String, Vec<String>>,
}

impl Model {
    /// Apply one import, and return what it did with each incident.
    fn import(&mut self, file: &IncidentFile, at_ns: i64) -> Vec<(String, IncidentOutcome)> {
        let mut outcomes = Vec::new();
        for incident in &file.incidents {
            let kept = self.versions.entry(incident.reference.clone()).or_default();
            let known = !kept.is_empty();
            let mut added = false;
            for report in &incident.reports {
                if kept.iter().any(|version| version.report == *report) {
                    continue;
                }
                kept.push(Kept {
                    report: report.clone(),
                    recorded_at_ns: at_ns,
                });
                added = true;
            }
            let links = self.links.entry(incident.reference.clone()).or_default();
            for test in &incident.links.tests {
                if !links.contains(test) {
                    links.push(test.clone());
                    added = true;
                }
            }
            let outcome = match (known, added) {
                (false, _) => IncidentOutcome::Created,
                (true, true) => IncidentOutcome::Updated,
                (true, false) => IncidentOutcome::Duplicate,
            };
            outcomes.push((incident.reference.clone(), outcome));
        }
        outcomes
    }

    /// The kept versions of `reference`, newest first: by the rank of the
    /// stage, then the time submitted, then the time stored, then the
    /// order stored.
    fn newest_first(&self, reference: &str) -> Vec<&Kept> {
        let mut kept: Vec<(usize, &Kept)> = self.versions[reference].iter().enumerate().collect();
        kept.sort_by_key(|(order, version)| {
            (
                version.report.stage.rank(),
                version.report.submitted_at_ns,
                version.recorded_at_ns,
                *order,
            )
        });
        kept.into_iter().rev().map(|(_, version)| version).collect()
    }
}

#[test]
fn every_generated_series_of_imports_reads_back_as_the_model_says() {
    for round in 0..ROUNDS {
        let mut rng = Lcg(round);
        let dir = tempfile::TempDir::new().unwrap();
        let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
        let mut model = Model::default();

        for (n, written) in rng.files().iter().enumerate() {
            let text = written.to_string();
            let file = parse(&text).unwrap_or_else(|e| panic!("round {round}: {e}\n{written:#}"));
            let at_ns = (n as i64 + 1) * 10;
            let import = IncidentImport {
                import_id: format!("imp-{n}"),
                source_format: SourceFormat::TumultV1,
                file_sha256: input_hash(&text),
                imported_by: "ops".into(),
                imported_at_ns: at_ns,
            };

            let imported = store
                .writer()
                .unwrap()
                .record_incident_import(&import, &file)
                .unwrap();

            let read: Vec<(String, IncidentOutcome)> = imported
                .into_iter()
                .map(|incident| (incident.reference, incident.outcome))
                .collect();
            assert_eq!(read, model.import(&file, at_ns), "round {round} import {n}");
        }

        let reader = store.read_only().unwrap();
        let versions = reader.incident_versions(LEI).unwrap();
        let kept: usize = model.versions.values().map(Vec::len).sum();
        assert_eq!(versions.len(), kept, "round {round}");
        for version in &versions {
            assert!(
                model.versions[&version.reference]
                    .iter()
                    .any(|kept| kept.report == version.report
                        && kept.recorded_at_ns == version.recorded_at_ns),
                "round {round}: {version:?}"
            );
        }
        let links = reader.incident_links(LEI).unwrap();
        let linked: usize = model.links.values().map(Vec::len).sum();
        assert_eq!(links.len(), linked, "round {round}");

        let latest = reader.latest_incidents(LEI).unwrap();
        let references: Vec<&str> = model
            .versions
            .iter()
            .filter(|(_, kept)| !kept.is_empty())
            .map(|(reference, _)| reference.as_str())
            .collect();
        let read: Vec<&str> = latest.iter().map(|row| row.reference.as_str()).collect();
        assert_eq!(read, references, "round {round}");
        for row in &latest {
            let newest = model.newest_first(&row.reference);
            let top = &newest[0].report;
            assert_eq!(row.stage, top.stage, "round {round} {}", row.reference);
            assert_eq!(row.submitted_at_ns, top.submitted_at_ns, "round {round}");
            assert_eq!(
                row.major,
                top.stage.as_str() != "reclassified",
                "round {round}"
            );
            assert_eq!(row.versions, newest.len() as u64, "round {round}");
            for id in ["1.1", "2.1", "2.4", "2.5", "3.15", "4.6"] {
                let expected: Option<&FieldValue> =
                    newest.iter().find_map(|kept| kept.report.fields.get(id));
                assert_eq!(
                    row.fields.get(id),
                    expected,
                    "round {round} {} {id}",
                    row.reference
                );
            }
            let records = newest
                .iter()
                .map(|kept| &kept.report.records)
                .find(|records| !records.is_empty())
                .cloned()
                .unwrap_or_default();
            assert_eq!(row.records, records, "round {round} {}", row.reference);
        }
    }
}
