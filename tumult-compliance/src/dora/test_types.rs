//! The twelve test types of DORA Art. 25(1), and the Tumult evidence of
//! each.
//!
//! Art. 25(1) lists the tests a testing programme may hold: vulnerability
//! assessments and scans, open source analyses, network security
//! assessments, gap analyses, physical security reviews, questionnaires
//! and scanning software solutions, source code reviews where feasible,
//! scenario-based tests, compatibility testing, performance testing,
//! end-to-end testing and penetration testing.
//!
//! [`TEST_TYPES`] is the one table that says which run kinds and which
//! manual exercise types are evidence of each type. A type with neither is
//! left to other tools. This is a view: the score row `dora.art25.1`
//! keeps its own rule and counts disciplines.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use tumult_core::compliance::requirement;
use tumult_core::types::canonical_kind;

use super::coverage::Matrix;
use super::model::{day_of, Evidence, Function, Source};

/// The registry row of Art. 25(1).
pub const ROW: &str = "dora.art25.1";

/// Said with the test types in every document.
pub const NOTE: &str = "This view shows which test types of Art. 25(1) hold Tumult evidence. \
     It is not a score: row dora.art25.1 still counts test disciplines. A type left to other \
     tools is tested outside Tumult, or not at all.";

/// One test type of Art. 25(1) and the Tumult evidence of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestType {
    /// Stable id, used in API payloads.
    pub id: &'static str,
    /// The words of the regulation.
    pub title: &'static str,
    /// Run kinds that are evidence of the type, by their canonical name
    /// (`load` is `performance`).
    pub run_kinds: &'static [&'static str],
    /// Manual exercise types that are evidence of the type.
    pub exercise_types: &'static [&'static str],
}

impl TestType {
    /// Whether Tumult holds no evidence of this type: other tools test it.
    #[must_use]
    pub fn left_to_other_tools(&self) -> bool {
        self.run_kinds.is_empty() && self.exercise_types.is_empty()
    }

    /// Whether a piece of evidence counts for this type. A manual record
    /// counts only when the house counts its exercise type as a test
    /// (`manual_kinds`); otherwise it is a record, not a test.
    #[must_use]
    pub fn counts(&self, evidence: &Evidence) -> bool {
        let Some(kind) = evidence.kind.as_deref() else {
            return false;
        };
        match evidence.source {
            Source::Run => self.run_kinds.contains(&canonical_kind(kind)),
            Source::Manual => evidence
                .exercise_type
                .as_deref()
                .is_some_and(|t| self.exercise_types.contains(&t)),
        }
    }

    /// The evidence of the type in words, for a report.
    #[must_use]
    pub fn evidenced_by(&self) -> String {
        if self.left_to_other_tools() {
            return "left to other tools".into();
        }
        let runs = (!self.run_kinds.is_empty()).then(|| format!("{} runs", words(self.run_kinds)));
        let records = (!self.exercise_types.is_empty())
            .then(|| format!("{} records", words(self.exercise_types)));
        runs.into_iter()
            .chain(records)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// `a`, `a and b`, or `a, b and c`.
fn words(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

const fn other(id: &'static str, title: &'static str) -> TestType {
    TestType {
        id,
        title,
        run_kinds: &[],
        exercise_types: &[],
    }
}

/// The twelve test types of Art. 25(1), in the order of the regulation.
pub const TEST_TYPES: [TestType; 12] = [
    TestType {
        id: "vulnerability_scans",
        title: "Vulnerability assessments and scans",
        run_kinds: &["security"],
        exercise_types: &[],
    },
    other("open_source_analysis", "Open source analyses"),
    other("network_security", "Network security assessments"),
    other("gap_analysis", "Gap analyses"),
    other("physical_security", "Physical security reviews"),
    other(
        "questionnaires_scanning",
        "Questionnaires and scanning software solutions",
    ),
    other("source_code_review", "Source code reviews where feasible"),
    TestType {
        id: "scenario_based",
        title: "Scenario-based tests",
        run_kinds: &["chaos", "dr"],
        exercise_types: &[
            "failover", "drill", "restore", "backup", "gameday", "tabletop",
        ],
    },
    other("compatibility", "Compatibility testing"),
    TestType {
        id: "performance",
        title: "Performance testing",
        run_kinds: &["performance", "robustness"],
        exercise_types: &[],
    },
    other("end_to_end", "End-to-end testing"),
    TestType {
        id: "penetration",
        title: "Penetration testing",
        run_kinds: &[],
        exercise_types: &["pentest", "tlpt"],
    },
];

/// Manual exercise types that are evidence of no test type.
pub const NO_TEST_TYPE: &[&str] = &["other"];

/// Where the evidence of a type comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeSource {
    None,
    Runs,
    Records,
    Both,
}

impl TypeSource {
    /// Stable name used in API payloads and reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Runs => "runs",
            Self::Records => "records",
            Self::Both => "runs and records",
        }
    }
}

/// The evidence of one test type in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeCount {
    pub test_type: &'static TestType,
    pub runs: usize,
    pub records: usize,
}

impl TypeCount {
    /// Runs and records together.
    #[must_use]
    pub fn count(&self) -> usize {
        self.runs + self.records
    }

    /// Where the evidence comes from.
    #[must_use]
    pub fn source(&self) -> TypeSource {
        match (self.runs > 0, self.records > 0) {
            (false, false) => TypeSource::None,
            (true, false) => TypeSource::Runs,
            (false, true) => TypeSource::Records,
            (true, true) => TypeSource::Both,
        }
    }

    fn json(&self) -> Value {
        json!({
            "id": self.test_type.id,
            "runs": self.runs,
            "records": self.records,
            "count": self.count(),
            "source": self.source().as_str(),
        })
    }
}

/// The window of the Art. 25(1) row, in days.
#[must_use]
pub fn window_days() -> u32 {
    requirement(ROW).map_or(365, |row| row.window_days)
}

/// Whether evidence is dated inside the `window` days up to `as_of_ns`.
fn in_window(evidence: &Evidence, as_of_ns: i64, window: u32) -> bool {
    evidence.at_ns <= as_of_ns && day_of(as_of_ns) - day_of(evidence.at_ns) <= i64::from(window)
}

/// Each of the twelve types with its runs and records among `evidence`
/// in the window. Each piece of evidence is counted once.
#[must_use]
pub fn count<'a>(
    evidence: impl IntoIterator<Item = &'a Evidence>,
    as_of_ns: i64,
    window: u32,
) -> Vec<TypeCount> {
    let mut seen = BTreeSet::new();
    let held: Vec<&Evidence> = evidence
        .into_iter()
        .filter(|e| in_window(e, as_of_ns, window))
        .filter(|e| seen.insert(e.id.as_str()))
        .collect();
    TEST_TYPES
        .iter()
        .map(|test_type| {
            let of = |source: Source| {
                held.iter()
                    .filter(|e| e.source == source && test_type.counts(e))
                    .count()
            };
            TypeCount {
                test_type,
                runs: of(Source::Run),
                records: of(Source::Manual),
            }
        })
        .collect()
}

/// The twelve types for the legal entity: the evidence of every one of
/// its functions, each piece once.
#[must_use]
pub fn for_entity(matrix: &Matrix<'_>) -> Vec<TypeCount> {
    let ctx = &matrix.ctx;
    let as_of_ns = ctx.inputs.as_of_ns;
    let evidence = ctx
        .inputs
        .functions
        .iter()
        .flat_map(|f| ctx.evidence_for(&f.id, as_of_ns));
    count(evidence, as_of_ns, window_days())
}

fn function_json(matrix: &Matrix<'_>, function: &Function) -> Value {
    let ctx = &matrix.ctx;
    let as_of_ns = ctx.inputs.as_of_ns;
    let types = count(
        ctx.evidence_for(&function.id, as_of_ns),
        as_of_ns,
        window_days(),
    );
    json!({
        "entity_id": function.id,
        "name": function.name,
        "tier": function.tier.as_str(),
        "types": types.iter().map(TypeCount::json).collect::<Vec<_>>(),
    })
}

/// The `test_types` block of `GET /api/dora`: the catalogue with its
/// mapping, the counts for the legal entity and for each function.
#[must_use]
pub fn json(matrix: &Matrix<'_>) -> Value {
    let catalogue: Vec<Value> = TEST_TYPES
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "title": t.title,
                "run_kinds": t.run_kinds,
                "exercise_types": t.exercise_types,
                "evidenced_by": t.evidenced_by(),
            })
        })
        .collect();
    let row = requirement(ROW);
    json!({
        "row": ROW,
        "cite": row.map(|r| r.cite),
        "source_url": row.map(|r| r.source_url()),
        "window_days": window_days(),
        "note": NOTE,
        "catalogue": catalogue,
        "entity": for_entity(matrix).iter().map(TypeCount::json).collect::<Vec<_>>(),
        "functions": matrix
            .ctx
            .inputs
            .functions
            .iter()
            .map(|f| function_json(matrix, f))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dora::model::{Inputs, Outcome, Tier};
    use crate::dora::HouseParams;
    use tumult_core::compliance::EntityProfile;
    use tumult_core::types::TestKind;
    use tumult_lake::ExerciseType;

    const DAY: i64 = 86_400 * 1_000_000_000;
    const NOW: i64 = 20_000 * DAY;

    /// Every run kind the runner writes.
    const RUN_KINDS: [TestKind; 5] = [
        TestKind::Chaos,
        TestKind::Performance,
        TestKind::Robustness,
        TestKind::Dr,
        TestKind::Security,
    ];

    /// Every manual exercise type the lake accepts.
    const EXERCISE_TYPES: [&str; 9] = [
        "gameday", "tabletop", "failover", "pentest", "tlpt", "drill", "restore", "backup", "other",
    ];

    fn types_of(evidence: &Evidence) -> Vec<&'static str> {
        TEST_TYPES
            .iter()
            .filter(|t| t.counts(evidence))
            .map(|t| t.id)
            .collect()
    }

    fn record(id: &str, exercise: &str, at_ns: i64) -> Evidence {
        let params = HouseParams::default();
        Evidence {
            kind: params.manual_kind(exercise).map(str::to_owned),
            ..Evidence::manual(id, &["cif-0001"], exercise, at_ns)
        }
    }

    #[test]
    fn the_table_lists_each_of_the_twelve_types_once_in_the_order_of_the_regulation() {
        let ids: BTreeSet<&str> = TEST_TYPES.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 12);
        let titles: BTreeSet<&str> = TEST_TYPES.iter().map(|t| t.title).collect();
        assert_eq!(titles.len(), 12);
        assert_eq!(TEST_TYPES[0].title, "Vulnerability assessments and scans");
        assert_eq!(TEST_TYPES[11].title, "Penetration testing");
    }

    #[test]
    fn every_run_kind_maps_to_exactly_one_known_type() {
        for kind in RUN_KINDS {
            let kind = kind.to_string();
            let evidence = Evidence::run("r", "cif-0001", &kind, NOW);
            assert_eq!(types_of(&evidence).len(), 1, "{kind}");
        }
        let load = Evidence::run("r", "cif-0001", "load", NOW);
        assert_eq!(types_of(&load), ["performance"]);
    }

    #[test]
    fn every_manual_exercise_type_maps_to_one_known_type_or_is_named_as_none() {
        for exercise in EXERCISE_TYPES {
            ExerciseType::parse(exercise).expect("a type the lake accepts");
            let mapped = TEST_TYPES
                .iter()
                .filter(|t| t.exercise_types.contains(&exercise))
                .count();
            let none = NO_TEST_TYPE.contains(&exercise);
            assert_eq!(mapped + usize::from(none), 1, "{exercise}");
        }
        for t in &TEST_TYPES {
            for exercise in t.exercise_types {
                assert!(EXERCISE_TYPES.contains(exercise), "{exercise}");
            }
            for kind in t.run_kinds {
                assert!(RUN_KINDS.iter().any(|k| k.to_string() == *kind), "{kind}");
            }
        }
    }

    #[test]
    fn every_exercise_type_the_house_counts_as_a_test_by_default_has_a_type() {
        for exercise in HouseParams::default().manual_kinds.keys() {
            let evidence = record("m", exercise, NOW);
            assert_eq!(types_of(&evidence).len(), 1, "{exercise}");
        }
    }

    #[test]
    fn a_record_the_house_does_not_count_as_a_test_counts_for_no_type() {
        // The default house lists no tabletop: it is a record, not a test.
        assert!(types_of(&record("m", "tabletop", NOW)).is_empty());
    }

    #[test]
    fn the_count_splits_runs_from_records_and_skips_old_and_future_evidence() {
        let evidence = [
            Evidence::run("chaos", "cif-0001", "chaos", NOW - 365 * DAY),
            Evidence::run("old", "cif-0001", "chaos", NOW - 366 * DAY),
            Evidence::run("future", "cif-0001", "chaos", NOW + DAY),
            record("failover", "failover", NOW),
            Evidence {
                outcome: Outcome::Failed,
                ..Evidence::run("load", "cif-0001", "load", NOW)
            },
        ];
        let doubled = evidence.iter().chain(evidence.iter());

        let counts = count(doubled, NOW, 365);

        let shown: Vec<(&str, usize, usize, &str)> = counts
            .iter()
            .filter(|c| c.count() > 0)
            .map(|c| (c.test_type.id, c.runs, c.records, c.source().as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("scenario_based", 1, 1, "runs and records"),
                ("performance", 1, 0, "runs"),
            ]
        );
        assert_eq!(counts.len(), 12);
        assert!(counts
            .iter()
            .filter(|c| c.count() == 0)
            .all(|c| c.source() == TypeSource::None));
    }

    #[test]
    fn a_type_names_its_evidence_in_words() {
        let words: Vec<String> = TEST_TYPES.iter().map(TestType::evidenced_by).collect();
        assert_eq!(words[0], "security runs");
        assert_eq!(words[1], "left to other tools");
        assert_eq!(
            words[7],
            "chaos and dr runs; failover, drill, restore, backup, gameday and tabletop records"
        );
        assert_eq!(words[9], "performance and robustness runs");
        assert_eq!(words[11], "pentest and tlpt records");
    }

    #[test]
    fn the_window_is_that_of_the_art_25_1_row() {
        assert_eq!(window_days(), requirement(ROW).unwrap().window_days);
        assert_eq!(window_days(), 365);
    }

    /// `id: runs records source` of each type with evidence in a list.
    fn held(types: &Value) -> Vec<String> {
        types
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["count"] != 0)
            .map(|t| {
                format!(
                    "{}: {} {} {} {}",
                    t["id"].as_str().unwrap(),
                    t["runs"],
                    t["records"],
                    t["count"],
                    t["source"].as_str().unwrap()
                )
            })
            .collect()
    }

    #[test]
    fn the_document_counts_the_entity_once_and_each_function_on_its_own() {
        let mut inputs = Inputs::empty(NOW, EntityProfile::full());
        inputs.functions = vec![
            Function::new("cif-0001", Tier::Critical),
            Function::new("cif-0002", Tier::Important),
        ];
        let mut both = Evidence::run("both", "cif-0001", "chaos", NOW);
        both.functions.push("cif-0002".into());
        let mut unbound = Evidence::run("unbound", "cif-0001", "security", NOW);
        unbound.functions.clear();
        inputs.evidence = vec![
            both,
            unbound,
            Evidence::run("load", "cif-0002", "load", NOW),
            record("pentest", "pentest", NOW),
        ];
        let params = HouseParams::default();
        let matrix = Matrix::build(&inputs, &params);

        let doc = json(&matrix);

        assert_eq!(doc["row"], ROW);
        assert_eq!(doc["cite"], "Art. 25(1)");
        assert_eq!(
            doc["source_url"],
            "https://eur-lex.europa.eu/eli/reg/2022/2554/oj"
        );
        assert_eq!(doc["window_days"], 365);
        assert_eq!(doc["note"], NOTE);
        let catalogue = doc["catalogue"].as_array().unwrap();
        assert_eq!(catalogue.len(), 12);
        assert_eq!(catalogue[11]["title"], "Penetration testing");
        assert_eq!(catalogue[11]["exercise_types"], json!(["pentest", "tlpt"]));
        assert_eq!(
            catalogue[9]["run_kinds"],
            json!(["performance", "robustness"])
        );
        assert_eq!(catalogue[1]["evidenced_by"], "left to other tools");
        assert_eq!(doc["entity"].as_array().unwrap().len(), 12);
        assert_eq!(
            held(&doc["entity"]),
            [
                "scenario_based: 1 0 1 runs",
                "performance: 1 0 1 runs",
                "penetration: 0 1 1 records",
            ]
        );
        let functions = doc["functions"].as_array().unwrap();
        assert_eq!(functions[0]["entity_id"], "cif-0001");
        assert_eq!(functions[0]["name"], "cif-0001");
        assert_eq!(functions[0]["tier"], "critical");
        assert_eq!(
            held(&functions[0]["types"]),
            ["scenario_based: 1 0 1 runs", "penetration: 0 1 1 records"]
        );
        assert_eq!(functions[1]["tier"], "important");
        assert_eq!(
            held(&functions[1]["types"]),
            ["scenario_based: 1 0 1 runs", "performance: 1 0 1 runs"]
        );
    }
}
