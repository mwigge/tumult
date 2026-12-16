//! The evidence behind the DORA view as OSCAL 1.2.1 assessment results.
//!
//! The lake holds the register of one legal entity with two functions:
//! `cif-0001` (Ledger, critical), which the service `ledger` supports, and
//! `cif-0002` (Statements, other tier), which `statements` supports. It
//! holds six runs stored as their journals and one verified failover drill.
//! Each test loads the view the way the API loads it and builds the results
//! from it. The document is checked offline against the NIST schema in
//! `tests/oscal-schemas` and compared with the file kept in `tests/golden`.
//! When the document changes on purpose, read the new text and keep it:
//! `TUMULT_BLESS=1` writes the file.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;
use serde_json::{json, Value};
use tumult_compliance::dora::coverage::Matrix;
use tumult_compliance::dora::loader::{self, Loaded, Request};
use tumult_compliance::dora::model::{days_from_civil, Source};
use tumult_compliance::dora::oscal_catalog::{self, ProfileKind};
use tumult_compliance::dora::oscal_results::assessment_results;
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::report;
use tumult_compliance::dora::status;
use tumult_compliance::dora::year::{keep_year, Year};
use tumult_compliance::oscal::{
    AssessmentResult, AssessmentResultsDocument, Component, Observation, Property,
    RelevantEvidence, Resource, OSCAL_VERSION, RMF_NS, TUMULT_NS,
};
use tumult_core::compliance::incidents::{parse, SourceFormat};
use tumult_core::compliance::{requirement, EVIDENCE_DISCLAIMER, REQUIREMENTS_VERSION};
use tumult_core::slo::{test_advice, EventCounts, SloDefinition, SloImpact, TestPolicy};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};
use tumult_lake::{
    input_hash, ExerciseDetail, ExerciseType, IctFunction, IctFunctionService, IctLegalEntity,
    IctRegister, IncidentImport, ManualOutcome, NewManualExperiment, RoiImport, RoiPackage, SloDay,
    SloDayKey, SloStatus, Store, Writer,
};
use tumult_test_utils::{assert_kept, recorded};
use uuid::Uuid;

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
const LEI: &str = "529900T8BM49AURSDO55";
/// The id the drill has in the view. The lake gives the record a new id on
/// every run of the test, so the view is given a fixed one.
const DRILL_ID: &str = "drill-0001";
/// Who entered the drill, who checked it and who signed the register.
const ENTERED_BY: &str = "Alma Example";
const CHECKED_BY: &str = "Bert Example";
const SIGNED_BY: &str = "Cora Example";

/// The first nanosecond of a day, UTC.
fn day(year: i64, month: i64, day: i64) -> i64 {
    days_from_civil(year, month, day) * DAY
}

/// The time the view is scored at: 1 December 2026, 12:34:56 UTC.
fn made_at() -> i64 {
    day(2026, 12, 1) + (12 * 3600 + 34 * 60 + 56) * S
}

/// A run of `title` against `system` in `prod` that started at `at_ns`.
fn run(
    id: &str,
    title: &str,
    kind: TestKind,
    system: &str,
    at_ns: i64,
    passed: bool,
) -> (Journal, Experiment) {
    let status = if passed {
        ExperimentStatus::Completed
    } else {
        ExperimentStatus::Deviated
    };
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.kind = kind;
    journal.experiment_title = title.into();
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = at_ns + 60 * S;
    let definition = Experiment {
        title: title.into(),
        target: Some(ExperimentTarget {
            system: system.into(),
            technology: Some("postgresql".into()),
            environment: Some("prod".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// The runs of the lake. The zone loss failed and passed two weeks later;
/// the restore failed and has not passed since. One run is of 2025.
fn runs() -> Vec<(Journal, Experiment)> {
    vec![
        run(
            "r-2025",
            "ledger pod kill",
            TestKind::Chaos,
            "ledger",
            day(2025, 11, 3),
            true,
        ),
        run(
            "r-zone-1",
            "ledger zone loss",
            TestKind::Dr,
            "ledger",
            day(2026, 6, 1),
            false,
        ),
        run(
            "r-zone-2",
            "ledger zone loss",
            TestKind::Dr,
            "ledger",
            day(2026, 6, 15),
            true,
        ),
        run(
            "r-restore",
            "ledger restore backup",
            TestKind::Dr,
            "ledger",
            day(2026, 9, 1),
            false,
        ),
        run(
            "r-pod-kill",
            "ledger pod kill",
            TestKind::Chaos,
            "ledger",
            day(2026, 10, 1),
            true,
        ),
        run(
            "r-statements",
            "statements pod kill",
            TestKind::Chaos,
            "statements",
            day(2026, 11, 2),
            true,
        ),
    ]
}

fn function(id: &str, name: &str, tier: &str) -> IctFunction {
    IctFunction {
        function_id: id.into(),
        lei: LEI.into(),
        name: name.into(),
        licensed_activity: "payment services".into(),
        tier: tier.into(),
        active: true,
        ..IctFunction::default()
    }
}

fn binding(function: &str, service: &str) -> IctFunctionService {
    IctFunctionService {
        function_id: function.into(),
        kind: "service".into(),
        pattern: service.into(),
    }
}

/// One legal entity whose register a person signed, with two functions.
fn register() -> IctRegister {
    IctRegister {
        legal_entities: vec![IctLegalEntity {
            lei: LEI.into(),
            name: "Demo Bank".into(),
            profile: "full".into(),
            registry_signed_by: Some(SIGNED_BY.into()),
            registry_signed_at: Some("2026-01-10".into()),
            ..IctLegalEntity::default()
        }],
        functions: vec![
            IctFunction {
                rto_s: Some(900.0),
                rpo_s: Some(60.0),
                ..function("cif-0001", "Ledger", "critical")
            },
            function("cif-0002", "Statements", "other"),
        ],
        services: vec![
            binding("cif-0001", "ledger"),
            binding("cif-0002", "statements"),
        ],
    }
}

/// A verified failover drill of `ledger` on 1 March 2026 that cites
/// Art. 24(6).
fn enter_drill(writer: &Writer) {
    let drill = NewManualExperiment {
        experiment_name: "ledger failover drill".into(),
        exercise_type: ExerciseType::Failover,
        executed_at_ns: day(2026, 3, 1),
        hypothesis: "The standby takes the writes within 15 minutes".into(),
        method: "Stop the primary and promote the standby by hand".into(),
        outcome: ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("ledger".into()),
        target_environment: Some("prod".into()),
        blast_radius: None,
        recovery_time_s: Some(600.0),
        duration_s: None,
        entered_by: ENTERED_BY.into(),
        attestation: "I attest this record reflects the exercise as executed.".into(),
        renewal_due_ns: None,
        framework_refs: vec!["DORA Art. 24(6)".into()],
        exercise: ExerciseDetail::default(),
    };
    let id = writer.create_manual_draft(&drill).unwrap();
    writer.submit_manual(&id, None, ENTERED_BY).unwrap();
    writer
        .verify_manual(&id, CHECKED_BY, Some("Checked against the notes"))
        .unwrap();
}

/// The seeded lake.
struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
    params: HouseParams,
}

impl Lake {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
        {
            let writer = store.writer().unwrap();
            writer
                .sync_ict_register(&register(), day(2024, 1, 1))
                .unwrap();
            for (journal, definition) in runs() {
                assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
            }
            enter_drill(&writer);
        }
        Self {
            _dir: dir,
            store,
            params: HouseParams::default(),
        }
    }

    /// The view of the legal entity, as the API loads it: under another
    /// profile, or of one year, when asked.
    fn view(&self, profile: Option<&str>, year: Option<Year>) -> Loaded {
        let reader = self.store.read_only().unwrap();
        let request = Request {
            envs: &[],
            lei: Some(LEI),
            profile,
            as_of_ns: year.map_or(made_at(), |year| year.as_of(made_at())),
            workloads: &[],
            proof_days: false,
        };
        let mut loaded = loader::load(&reader, request, &self.params).unwrap();
        if let Some(year) = year {
            keep_year(&mut loaded, year);
        }
        let mut manual = loaded
            .inputs
            .evidence
            .iter_mut()
            .filter(|e| e.source == Source::Manual);
        manual.next().expect("the drill is in the view").id = DRILL_ID.into();
        assert!(manual.next().is_none(), "one manual record");
        loaded
    }

    fn results(&self, profile: Option<&str>, year: Option<Year>) -> AssessmentResultsDocument {
        build(&self.view(profile, year), &self.params, year)
    }
}

fn build(loaded: &Loaded, params: &HouseParams, year: Option<Year>) -> AssessmentResultsDocument {
    let matrix = Matrix::build(&loaded.inputs, params);
    assessment_results(loaded, &matrix, year, None).expect("the results")
}

fn year_2026() -> Year {
    Year::of(2026, made_at()).unwrap()
}

/// The results of the full view, of the year 2026 and under the
/// simplified profile.
fn every_view(lake: &Lake) -> Vec<(&'static str, AssessmentResultsDocument)> {
    vec![
        ("full", lake.results(None, None)),
        ("year", lake.results(None, Some(year_2026()))),
        ("simplified", lake.results(Some("simplified"), None)),
    ]
}

fn the_result(doc: &AssessmentResultsDocument) -> &AssessmentResult {
    let results = &doc.assessment_results.results;
    assert_eq!(results.len(), 1, "one result per view");
    &results[0]
}

fn value(doc: &impl Serialize) -> Value {
    serde_json::to_value(doc).expect("a document is JSON")
}

fn pretty(doc: &impl Serialize) -> String {
    format!("{}\n", serde_json::to_string_pretty(doc).expect("JSON"))
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn schema() -> Value {
    let path = manifest_dir().join("tests/oscal-schemas/oscal_assessment-results_schema.json");
    let text = std::fs::read_to_string(&path).expect("the vendored schema");
    serde_json::from_str(&text).expect("JSON")
}

/// The problems the schema finds in a document, with formats checked.
fn problems(schema: &Value, doc: &Value) -> Vec<String> {
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(schema)
        .unwrap_or_else(|e| panic!("the schema compiles: {e}"));
    validator
        .iter_errors(doc)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect()
}

/// The value of the Tumult prop `name`.
fn prop<'a>(props: &'a [Property], name: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|p| p.name == name && p.ns.as_deref() == Some(TUMULT_NS))
        .map(|p| p.value.as_str())
}

/// Every value of the Tumult prop `name`.
fn props_named<'a>(props: &'a [Property], name: &str) -> Vec<&'a str> {
    props
        .iter()
        .filter(|p| p.name == name && p.ns.as_deref() == Some(TUMULT_NS))
        .map(|p| p.value.as_str())
        .collect()
}

/// Every key of a JSON document, at any depth.
fn keys(doc: &Value, out: &mut BTreeSet<String>) {
    match doc {
        Value::Object(map) => {
            for (key, value) in map {
                out.insert(key.clone());
                keys(value, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, out)),
        _ => {}
    }
}

/// Every string under the key `key`, at any depth.
fn strings_at(doc: &Value, key: &str, out: &mut Vec<String>) {
    match doc {
        Value::Object(map) => {
            for (k, value) in map {
                if let (true, Some(text)) = (k == key, value.as_str()) {
                    out.push(text.to_owned());
                }
                strings_at(value, key, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| strings_at(item, key, out)),
        _ => {}
    }
}

fn named_uuid(name: &str) -> Uuid {
    Uuid::new_v5(&oscal_catalog::namespace(), name.as_bytes())
}

/// The uuid of a statement of the view: v5 of its compact JSON with the
/// nil uuid in its place.
fn content_uuid(object: &Value) -> Uuid {
    let mut body = object.clone();
    body["uuid"] = json!(Uuid::nil());
    Uuid::new_v5(
        &oscal_catalog::namespace(),
        &serde_json::to_vec(&body).expect("JSON"),
    )
}

fn resources(doc: &AssessmentResultsDocument) -> &[Resource] {
    &doc.assessment_results
        .back_matter
        .as_ref()
        .expect("back matter")
        .resources
}

fn resource<'a>(doc: &'a AssessmentResultsDocument, href: &str) -> &'a Resource {
    let uuid = href.strip_prefix('#').expect("a link into the document");
    resources(doc)
        .iter()
        .find(|r| r.uuid.to_string() == uuid)
        .unwrap_or_else(|| panic!("no resource {href}"))
}

fn components(result: &AssessmentResult) -> &[Component] {
    &result
        .local_definitions
        .as_ref()
        .expect("local definitions")
        .components
}

fn component(result: &AssessmentResult, uuid: Uuid) -> &Component {
    components(result)
        .iter()
        .find(|c| c.uuid == uuid)
        .unwrap_or_else(|| panic!("no component {uuid}"))
}

/// The observation of `row` for `function`.
fn observation<'a>(result: &'a AssessmentResult, row: &str, function: &str) -> &'a Observation {
    result
        .observations
        .iter()
        .find(|o| {
            prop(&o.props, "requirement-id") == Some(row)
                && prop(&o.props, "function-id") == Some(function)
        })
        .unwrap_or_else(|| panic!("no observation of {row} for {function}"))
}

/// The control the observation links through its task and the activity
/// of that task.
fn control_of(doc: &AssessmentResultsDocument, observation: &Observation) -> String {
    let result = the_result(doc);
    let task_uuid = observation.origins[0].related_tasks[0].task_uuid;
    let task = result
        .local_definitions
        .as_ref()
        .expect("local definitions")
        .tasks
        .iter()
        .find(|t| t.uuid == task_uuid)
        .expect("the task of the observation");
    let activity_uuid = task.associated_activities[0].activity_uuid;
    let activity = doc
        .assessment_results
        .local_definitions
        .as_ref()
        .expect("the activities")
        .activities
        .iter()
        .find(|a| a.uuid == activity_uuid)
        .expect("the activity of the task");
    let selection = &activity.related_controls.control_selections[0];
    assert_eq!(selection.include_controls.len(), 1, "{}", activity.title);
    selection.include_controls[0].control_id.clone()
}

// ── The kept file and the schema ─────────────────────────────────────────

#[test]
fn the_results_of_the_view_are_the_file_kept_with_the_tests() {
    let lake = Lake::new();

    let doc = lake.results(None, None);

    let kept = manifest_dir().join("tests/golden/dora-results.oscal.json");
    assert_kept(&kept, &pretty(&doc));
}

#[test]
fn the_results_of_every_view_pass_the_oscal_assessment_results_schema() {
    let lake = Lake::new();
    let schema = schema();

    for (name, doc) in every_view(&lake) {
        let found = problems(&schema, &value(&doc));
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
    }
}

#[test]
fn a_lake_with_no_register_gives_valid_results_that_name_no_lei() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    let journals = recorded::load(&store.writer().unwrap());
    let params = HouseParams::default();
    let request = Request {
        envs: &[],
        lei: None,
        profile: None,
        as_of_ns: recorded::day_after(&journals),
        workloads: &[],
        proof_days: false,
    };
    let loaded = loader::load(&store.read_only().unwrap(), request, &params).unwrap();
    assert_eq!(loaded.entity.lei, "", "the stand-in of no legal entity");

    let doc = build(&loaded, &params, None);

    let found = problems(&schema(), &value(&doc));
    assert!(found.is_empty(), "{}", found.join("\n"));
    let result = the_result(&doc);
    assert_eq!(prop(&result.props, "lei"), None);
    assert_eq!(prop(&result.props, "profile"), Some("full"));
    assert_eq!(
        result.title,
        "DORA evidence of (no legal entity registered)"
    );
    assert!(!result.reviewed_controls.control_selections.is_empty());
}

/// What a broken document lacks, and the edit that breaks it.
type Break = (&'static str, fn(&mut Value));

#[test]
fn the_schema_refuses_results_that_break_its_shape() {
    let lake = Lake::new();
    let schema = schema();
    let good = value(&lake.results(None, None));
    assert!(problems(&schema, &good).is_empty());
    let broken: [Break; 4] = [
        ("an observation with no method", |d| {
            d["assessment-results"]["results"][0]["observations"][0]["methods"] = json!([]);
        }),
        ("a result with a uuid of version 1", |d| {
            d["assessment-results"]["results"][0]["uuid"] =
                json!("6ba7b810-9dad-11d1-80b4-00c04fd430c8");
        }),
        ("a finding with no target", |d| {
            d["assessment-results"]["results"][0]["findings"] = json!([{
                "uuid": "1c02a515-c442-536d-a069-551df0a97426",
                "title": "t",
                "description": "d"
            }]);
        }),
        ("an observation collected with no time zone", |d| {
            d["assessment-results"]["results"][0]["observations"][0]["collected"] =
                json!("2026-12-01T12:34:56");
        }),
    ];
    for (what, breaks) in broken {
        let mut doc = good.clone();
        breaks(&mut doc);
        assert!(
            !problems(&schema, &doc).is_empty(),
            "{what} must be refused"
        );
    }
}

// ── No verdict, no person, relative links ────────────────────────────────

#[test]
fn the_results_hold_no_finding_and_no_verdict_word() {
    let lake = Lake::new();

    for (name, doc) in every_view(&lake) {
        let doc_value = value(&doc);
        let mut found = BTreeSet::new();
        keys(&doc_value, &mut found);
        assert!(!found.contains("findings"), "{name}");
        assert!(!found.contains("target"), "{name}");
        let text = doc_value.to_string().to_lowercase();
        assert!(!text.contains("satisfied"), "{name}");
        for observation in &the_result(&doc).observations {
            assert_eq!(observation.types, ["control-objective"], "{name}");
        }
    }
}

#[test]
fn the_results_name_no_person() {
    let lake = Lake::new();
    let loaded = lake.view(None, None);
    assert_eq!(
        loaded.entity.registry_signed_by.as_deref(),
        Some(SIGNED_BY),
        "the view knows who signed"
    );

    for (name, doc) in every_view(&lake) {
        let doc_value = value(&doc);
        let text = doc_value.to_string();
        for person in [ENTERED_BY, CHECKED_BY, SIGNED_BY] {
            assert!(!text.contains(person), "{name}: {person}");
        }
        let mut found = BTreeSet::new();
        keys(&doc_value, &mut found);
        for personal in [
            "parties",
            "responsible-parties",
            "responsible-roles",
            "party-uuids",
            "email-addresses",
            "telephone-numbers",
            "logged-by",
        ] {
            assert!(!found.contains(personal), "{name}: {personal}");
        }
        let mut actors = Vec::new();
        strings_at(&doc_value, "type", &mut actors);
        assert!(!actors.iter().any(|t| t == "party"), "{name}");
    }
}

#[test]
fn every_link_of_the_results_is_relative_and_each_inner_link_resolves() {
    let lake = Lake::new();
    let files = [
        oscal_catalog::catalog_file_name(),
        ProfileKind::Full.file_name(),
    ];

    for (name, doc) in every_view(&lake) {
        let mut hrefs = Vec::new();
        strings_at(&value(&doc), "href", &mut hrefs);
        assert!(!hrefs.is_empty());
        for href in &hrefs {
            assert!(!href.contains("://"), "{name}: {href}");
            assert!(!href.starts_with("//"), "{name}: {href}");
            if href.starts_with('#') {
                resource(&doc, href);
                continue;
            }
            assert!(
                href.starts_with("/api/") || files.contains(href),
                "{name}: {href}"
            );
        }
    }
}

#[test]
fn a_run_links_its_journal_and_a_record_links_itself_and_its_audit_chain() {
    let lake = Lake::new();
    let doc = lake.results(None, None);

    let by_id = |id: &str| {
        resources(&doc)
            .iter()
            .find(|r| prop(&r.props, "evidence-id") == Some(id))
            .unwrap_or_else(|| panic!("no resource of {id}"))
    };
    let links = |r: &Resource| r.rlinks.iter().map(|l| l.href.clone()).collect::<Vec<_>>();

    let pod_kill = by_id("r-pod-kill");
    assert_eq!(links(pod_kill), ["/api/experiments/r-pod-kill"]);
    assert_eq!(prop(&pod_kill.props, "source"), Some("run"));
    assert_eq!(prop(&pod_kill.props, "kind"), Some("chaos"));
    assert_eq!(prop(&pod_kill.props, "outcome"), Some("passed"));
    assert_eq!(prop(&pod_kill.props, "at"), Some("2026-10-01T00:00:00Z"));
    assert_eq!(pod_kill.title, "Run of ledger pod kill on 2026-10-01");
    let drill = by_id(DRILL_ID);
    assert_eq!(
        links(drill),
        [
            "/api/manual/experiments/drill-0001",
            "/api/manual/experiments/drill-0001/audit/verify"
        ]
    );
    assert_eq!(prop(&drill.props, "source"), Some("manual"));
    assert_eq!(prop(&drill.props, "exercise-type"), Some("failover"));
    assert_eq!(
        drill.title,
        "Manual record of ledger failover drill on 2026-03-01"
    );
    for r in [pod_kill, drill] {
        assert!(
            r.rlinks
                .iter()
                .all(|l| l.media_type.as_deref() == Some("application/json")),
            "{}",
            r.title
        );
    }
}

// ── Observations ─────────────────────────────────────────────────────────

#[test]
fn each_cell_of_the_view_is_one_observation_of_its_row_and_function() {
    let lake = Lake::new();
    let loaded = lake.view(None, None);
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let doc = build(&loaded, &lake.params, None);
    let result = the_result(&doc);
    let catalog = value(&oscal_catalog::catalog().expect("the catalog"));

    let mut cells = Vec::new();
    for row in &matrix.rows {
        for cell in &row.cells {
            let function = &loaded.inputs.functions[cell.function];
            let observation = observation(result, row.req.id, &function.id);
            let status = status::cell_status(cell, &lake.params);
            let expected = status::rank_name(status::expected_rank(row.req, &matrix));
            assert_eq!(
                prop(&observation.props, "evidence-status"),
                Some(status.as_str())
            );
            assert_eq!(prop(&observation.props, "expected-status"), Some(expected));
            assert_eq!(
                prop(&observation.props, "streak-days"),
                Some(cell.streak_days.to_string().as_str())
            );
            assert_eq!(control_of(&doc, observation), row.req.id);
            assert_eq!(observation.collected, "2026-12-01T12:34:56Z");
            let method = catalog_method(&catalog, row.req.id);
            assert_eq!(observation.methods, [method], "{}", row.req.id);
            let words = status.words(status::holds_evidence(cell));
            assert!(
                observation.description.ends_with(&format!(": {words}.")),
                "{}",
                observation.description
            );
            cells.push((row.req.id.to_owned(), function.id.clone()));
        }
    }
    let observed: Vec<(String, String)> = result
        .observations
        .iter()
        .map(|o| {
            (
                prop(&o.props, "requirement-id").unwrap().to_owned(),
                prop(&o.props, "function-id").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(observed, cells);
}

/// The method the catalog gives a row: the `method` prop of the
/// assessment method of its control.
fn catalog_method(catalog: &Value, row: &str) -> String {
    fn control<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
        match doc {
            Value::Object(map) if map.get("id") == Some(&json!(id)) => Some(doc),
            Value::Object(map) => map.values().find_map(|v| control(v, id)),
            Value::Array(items) => items.iter().find_map(|v| control(v, id)),
            _ => None,
        }
    }
    let found = control(catalog, row).unwrap_or_else(|| panic!("no control {row}"));
    let parts = found["parts"].as_array().expect("parts");
    let method = parts
        .iter()
        .find(|p| p["name"] == json!("assessment-method"))
        .expect("an assessment method");
    let props = method["props"].as_array().expect("props");
    props
        .iter()
        .find(|p| p["name"] == json!("method"))
        .and_then(|p| p["value"].as_str())
        .expect("a method")
        .to_owned()
}

#[test]
fn an_observation_names_the_function_and_its_services_as_its_subjects() {
    let lake = Lake::new();
    let doc = lake.results(None, None);
    let result = the_result(&doc);

    let observation = observation(result, "dora.art24.6", "cif-0001");

    assert_eq!(observation.title, "Art. 24(6) for Ledger");
    let subjects: Vec<(&str, &str)> = observation
        .subjects
        .iter()
        .map(|s| {
            let c = component(result, s.subject_uuid);
            assert_eq!(s.kind, "component");
            assert_eq!(s.title.as_deref(), Some(c.title.as_str()));
            (c.kind.as_str(), c.title.as_str())
        })
        .collect();
    assert_eq!(subjects, [("service", "Ledger"), ("software", "ledger")]);
    let ledger = component(result, observation.subjects[0].subject_uuid);
    assert_eq!(prop(&ledger.props, "function-id"), Some("cif-0001"));
    assert_eq!(prop(&ledger.props, "tier"), Some("critical"));
    assert_eq!(prop(&ledger.props, "registered"), Some("true"));
    assert_eq!(props_named(&ledger.props, "register-code").len(), 1);
    assert_eq!(ledger.status.state, "operational");
    let service = component(result, observation.subjects[1].subject_uuid);
    assert_eq!(props_named(&service.props, "supports"), ["cif-0001"]);
    assert_eq!(prop(&service.props, "observed"), Some("false"));
    let origin = &observation.origins[0];
    assert_eq!(origin.actors.len(), 1);
    assert_eq!(origin.actors[0].kind, "tool");
    let assets = result
        .local_definitions
        .as_ref()
        .and_then(|d| d.assessment_assets.as_ref())
        .expect("the tool");
    assert_eq!(assets.components[0].uuid, origin.actors[0].actor_uuid);
    assert_eq!(assets.components[0].title, "Tumult");
    assert_eq!(assets.components[0].kind, "software");
    assert_eq!(
        assets.assessment_platforms[0].uses_components[0].component_uuid,
        origin.actors[0].actor_uuid
    );
}

#[test]
fn the_evidence_of_a_cell_is_the_run_that_sets_its_value_and_the_article_view() {
    let lake = Lake::new();
    let loaded = lake.view(None, None);
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let doc = build(&loaded, &lake.params, None);
    let result = the_result(&doc);
    let cell = &matrix.row("dora.art24.6").unwrap().cells[0];
    let best = cell.cell.best.as_ref().expect("a run sets the value");

    let observation = observation(result, "dora.art24.6", "cif-0001");

    assert_eq!(best.evidence.id, "r-pod-kill");
    assert_eq!(observation.relevant_evidence.len(), 2);
    let run = &observation.relevant_evidence[0];
    let cited = resource(&doc, run.href.as_deref().unwrap());
    assert_eq!(prop(&cited.props, "evidence-id"), Some("r-pod-kill"));
    assert_eq!(prop(&run.props, "age-days"), Some("61"));
    assert_eq!(prop(&run.props, "value"), Some("1"));
    assert_eq!(prop(&observation.props, "value"), Some("1"));
    assert_eq!(
        run.description,
        "The run that sets the value of this cell: ledger pod kill on 2026-10-01, passed."
    );
    let view = &observation.relevant_evidence[1];
    assert_eq!(
        view.href.as_deref(),
        Some("/api/dora/24?lei=529900T8BM49AURSDO55&entity=cif-0001")
    );
    assert_eq!(
        view.description,
        "Every piece of evidence behind this cell, in the article view of Tumult."
    );
}

#[test]
fn a_cell_with_no_evidence_is_kept_with_the_reason() {
    let lake = Lake::new();
    let loaded = lake.view(None, None);
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let doc = build(&loaded, &lake.params, None);
    let result = the_result(&doc);
    let unknown: Vec<(&str, usize, &str)> = matrix
        .rows
        .iter()
        .flat_map(|row| row.cells.iter().map(move |c| (row.req.id, c)))
        .filter(|(_, c)| c.cell.best.is_none())
        .filter_map(|(id, c)| Some((id, c.function, c.cell.reason.as_deref()?)))
        .collect();
    assert!(!unknown.is_empty());

    for (row, index, reason) in unknown {
        let function = &loaded.inputs.functions[index].id;
        let observation = observation(result, row, function);
        assert_eq!(observation.remarks.as_deref(), Some(reason), "{row}");
        assert_eq!(observation.relevant_evidence.len(), 1, "{row}");
    }
    let feed = observation(result, "dora.art18.1", "cif-0001");
    assert_eq!(prop(&feed.props, "state"), Some("unknown"));
    assert_eq!(prop(&feed.props, "evidence-status"), Some("unknown"));
    assert_eq!(prop(&feed.props, "value"), None);
}

// ── Risks ────────────────────────────────────────────────────────────────

#[test]
fn a_failed_test_is_a_risk_until_a_later_run_of_it_passes() {
    let lake = Lake::new();
    let doc = lake.results(None, None);
    let result = the_result(&doc);
    let remediation = observation(result, "dora.art24.5", "cif-0001");

    let risks: Vec<(&str, &str, Option<&str>)> = result
        .risks
        .iter()
        .map(|r| {
            (
                prop(&r.props, "evidence-id").unwrap(),
                r.status.as_str(),
                prop(&r.props, "closed-at"),
            )
        })
        .collect();

    assert_eq!(
        risks,
        [
            ("r-zone-1", "closed", Some("2026-06-15T00:00:00Z")),
            ("r-restore", "open", None),
        ]
    );
    let zone = &result.risks[0];
    assert_eq!(zone.title, "Failed test of Ledger: ledger zone loss");
    assert_eq!(
        zone.description,
        "The test ledger zone loss failed on 2026-06-01 against the function Ledger (cif-0001)."
    );
    assert_eq!(
        zone.statement,
        "A later run of ledger zone loss passed on 2026-06-15, so the weakness this test \
         found is closed."
    );
    assert_eq!(prop(&zone.props, "function-id"), Some("cif-0001"));
    assert_eq!(prop(&zone.props, "failed-at"), Some("2026-06-01T00:00:00Z"));
    assert_eq!(prop(&zone.props, "re-tests"), Some("1"));
    let restore = &result.risks[1];
    assert_eq!(
        restore.statement,
        "No later run of ledger restore backup has passed, so the weakness this test found \
         is open."
    );
    assert_eq!(prop(&restore.props, "re-tests"), Some("0"));
    for risk in &result.risks {
        assert_eq!(risk.related_observations.len(), 1);
        assert_eq!(
            risk.related_observations[0].observation_uuid,
            remediation.uuid
        );
        assert_eq!(risk.links.len(), 1);
        let failed = resource(&doc, &risk.links[0].href);
        assert_eq!(
            prop(&failed.props, "evidence-id"),
            prop(&risk.props, "evidence-id")
        );
        assert_eq!(prop(&failed.props, "outcome"), Some("failed"));
    }
}

#[test]
fn a_failed_test_of_a_function_no_remediation_row_binds_is_a_risk_of_its_own() {
    let lake = Lake::new();
    let mut loaded = lake.view(None, None);
    let statements = loaded
        .inputs
        .evidence
        .iter_mut()
        .find(|e| e.id == "r-statements")
        .unwrap();
    statements.outcome = tumult_compliance::dora::model::Outcome::Failed;

    let doc = build(&loaded, &lake.params, None);

    let result = the_result(&doc);
    let risk = result
        .risks
        .iter()
        .find(|r| prop(&r.props, "evidence-id") == Some("r-statements"))
        .expect("a risk of the failed run");
    assert_eq!(prop(&risk.props, "function-id"), Some("cif-0002"));
    assert_eq!(risk.status, "open");
    assert!(risk.related_observations.is_empty());
}

// ── The result, its basis and its span ───────────────────────────────────

#[test]
fn the_result_links_the_catalog_and_the_profile_that_holds_its_rows() {
    let lake = Lake::new();
    let full_ids: Vec<String> = oscal_catalog::profile(ProfileKind::Full)
        .unwrap()
        .profile
        .imports[0]
        .include_controls[0]
        .with_ids
        .clone();

    for (name, doc) in every_view(&lake) {
        let result = the_result(&doc);
        let reviewed: Vec<String> = result.reviewed_controls.control_selections[0]
            .include_controls
            .iter()
            .map(|c| c.control_id.clone())
            .collect();
        let loaded = lake.view(
            (name == "simplified").then_some("simplified"),
            (name == "year").then(year_2026),
        );
        let matrix = Matrix::build(&loaded.inputs, &lake.params);
        let rows: Vec<&str> = matrix.rows.iter().map(|r| r.req.id).collect();
        assert_eq!(reviewed, rows, "{name}");
        let activities = &doc
            .assessment_results
            .local_definitions
            .as_ref()
            .unwrap()
            .activities;
        assert_eq!(activities.len(), rows.len(), "{name}");
        for (activity, row) in activities.iter().zip(&rows) {
            assert_eq!(prop(&activity.props, "requirement-id"), Some(*row));
            let method = activity
                .props
                .iter()
                .find(|p| p.ns.as_deref() == Some(RMF_NS) && p.name == "method")
                .map(|p| p.value.as_str());
            assert!(matches!(method, Some("TEST" | "EXAMINE")), "{row}");
        }

        let basis = resource(&doc, &doc.assessment_results.import_ap.href);
        let links: Vec<&str> = basis.rlinks.iter().map(|l| l.href.as_str()).collect();
        let catalog = oscal_catalog::catalog_file_name();
        let profile = ProfileKind::Full.file_name();
        if reviewed == full_ids {
            assert_eq!(links, [catalog.as_str(), profile.as_str()], "{name}");
        } else {
            assert_eq!(links, [catalog.as_str()], "{name}");
        }
    }
    let full = lake.results(None, None);
    let simplified = lake.results(Some("simplified"), None);
    let rlinks = |doc: &AssessmentResultsDocument| {
        resource(doc, &doc.assessment_results.import_ap.href)
            .rlinks
            .len()
    };
    assert_eq!(rlinks(&full), 2, "a full entity with no flags");
    assert_eq!(
        rlinks(&simplified),
        1,
        "no profile holds the simplified rows"
    );
}

#[test]
fn the_result_names_the_entity_its_profile_and_the_span_of_its_evidence() {
    let lake = Lake::new();
    let loaded = lake.view(None, None);
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let doc = build(&loaded, &lake.params, None);
    let result = the_result(&doc);
    let metadata = &doc.assessment_results.metadata;

    assert_eq!(metadata.title, "DORA evidence of Demo Bank on 2026-12-01");
    assert_eq!(metadata.last_modified, "2026-12-01T12:34:56Z");
    assert_eq!(metadata.version, REQUIREMENTS_VERSION);
    assert_eq!(metadata.oscal_version, OSCAL_VERSION);
    let remarks = metadata.remarks.as_deref().unwrap();
    assert!(remarks.ends_with(EVIDENCE_DISCLAIMER), "{remarks}");
    assert_eq!(result.title, "DORA evidence of Demo Bank");
    assert_eq!(result.end.as_deref(), Some("2026-12-01T12:34:56Z"));
    let longest = matrix
        .rows
        .iter()
        .filter_map(|r| r.req.window_for(&loaded.inputs.entity))
        .max()
        .unwrap();
    let start = Year::of(2026, made_at()).unwrap();
    assert_eq!(
        result.start,
        expected_start(made_at() - i64::from(longest) * DAY),
        "{longest} days before the view"
    );
    assert_ne!(result.start, format!("{}T00:00:00Z", start.days().0));
    assert_eq!(prop(&result.props, "lei"), Some(LEI));
    assert_eq!(prop(&result.props, "profile"), Some("full"));
    assert!(props_named(&result.props, "profile-flag").is_empty());
    assert_eq!(
        prop(&result.props, "registry-version"),
        Some(REQUIREMENTS_VERSION)
    );
    let hash = tumult_lake::input_hash(&lake.params.canonical_json().unwrap());
    assert_eq!(prop(&result.props, "params-hash"), Some(hash.as_str()));
    assert_eq!(prop(&result.props, "year"), None);
    assert_eq!(prop(&result.props, "scoped"), None);
    assert_eq!(result.remarks, None);
}

/// `YYYY-MM-DDThh:mm:ssZ` of a time, written by hand.
fn expected_start(ns: i64) -> String {
    let day = ns.div_euclid(DAY);
    let seconds = ns.rem_euclid(DAY) / S;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        tumult_compliance::dora::model::format_day(day),
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[test]
fn a_year_view_starts_with_its_year_and_its_links_name_it() {
    let lake = Lake::new();

    let doc = lake.results(None, Some(year_2026()));

    let result = the_result(&doc);
    assert_eq!(result.start, "2026-01-01T00:00:00Z");
    assert_eq!(result.end.as_deref(), Some("2026-12-01T12:34:56Z"));
    assert_eq!(prop(&result.props, "year"), Some("2026"));
    let observation = observation(result, "dora.art24.6", "cif-0001");
    assert_eq!(
        observation.relevant_evidence[1].href.as_deref(),
        Some("/api/dora/24?lei=529900T8BM49AURSDO55&entity=cif-0001&year=2026")
    );
    let cited: Vec<&str> = resources(&doc)
        .iter()
        .filter_map(|r| prop(&r.props, "evidence-id"))
        .collect();
    assert!(!cited.contains(&"r-2025"), "{cited:?}");
}

#[test]
fn a_view_under_another_profile_says_so_in_its_props_and_its_links() {
    let lake = Lake::new();

    let doc = lake.results(Some("simplified"), None);

    let result = the_result(&doc);
    assert_eq!(prop(&result.props, "profile"), Some("simplified"));
    let observation = &result.observations[0];
    let report = observation.relevant_evidence.last().unwrap();
    let href = report.href.as_deref().unwrap();
    assert!(href.ends_with("&profile=simplified"), "{href}");
}

#[test]
fn a_view_narrowed_to_an_environment_links_article_views_of_that_environment() {
    let lake = Lake::new();
    let loaded = lake.view(None, Some(year_2026()));
    let matrix = Matrix::build(&loaded.inputs, &lake.params);

    let doc = assessment_results(&loaded, &matrix, Some(year_2026()), Some("prod")).unwrap();

    let observation = observation(the_result(&doc), "dora.art24.6", "cif-0001");
    assert_eq!(
        observation.relevant_evidence[1].href.as_deref(),
        Some("/api/dora/24?lei=529900T8BM49AURSDO55&entity=cif-0001&env=prod&year=2026")
    );
    let unnarrowed = build(&loaded, &lake.params, Some(year_2026()));
    let mut hrefs = Vec::new();
    strings_at(&value(&unnarrowed), "href", &mut hrefs);
    assert!(hrefs.iter().all(|href| !href.contains("env=")), "{hrefs:?}");
}

#[test]
fn a_scoped_view_says_it_is_partial() {
    let lake = Lake::new();
    let mut loaded = lake.view(None, None);
    loaded.scoped = true;

    let doc = build(&loaded, &lake.params, None);

    let result = the_result(&doc);
    assert_eq!(prop(&result.props, "scoped"), Some("true"));
    assert_eq!(
        result.remarks.as_deref(),
        Some(tumult_compliance::dora::report::SCOPE_NOTE)
    );
}

#[test]
fn a_flag_of_the_entity_is_a_prop_of_the_result() {
    let lake = Lake::new();
    let mut loaded = lake.view(None, None);
    loaded.inputs.entity.flags.tlpt_designated = true;

    let doc = build(&loaded, &lake.params, None);

    let result = the_result(&doc);
    assert_eq!(
        props_named(&result.props, "profile-flag"),
        ["tlpt_designated"]
    );
    let basis = resource(&doc, &doc.assessment_results.import_ap.href);
    assert_eq!(basis.rlinks.len(), 1, "no profile holds the TLPT rows");
}

// ── Ids and round trips ──────────────────────────────────────────────────

#[test]
fn a_thing_with_a_name_has_the_uuid_of_its_name() {
    let lake = Lake::new();
    let doc = lake.results(None, None);
    let result = the_result(&doc);

    let by_name = |title: &str| {
        components(result)
            .iter()
            .find(|c| c.title == title)
            .unwrap_or_else(|| panic!("no component {title}"))
            .uuid
    };
    assert_eq!(
        by_name("Ledger"),
        named_uuid(&format!("function/{LEI}/cif-0001"))
    );
    assert_eq!(
        by_name("ledger"),
        named_uuid(&format!("service/{LEI}/ledger"))
    );
    let actor = result.observations[0].origins[0].actors[0].actor_uuid;
    assert_eq!(actor, named_uuid("tool/tumult"));
    let activity = &doc
        .assessment_results
        .local_definitions
        .as_ref()
        .unwrap()
        .activities[0];
    let row = prop(&activity.props, "requirement-id").unwrap();
    assert_eq!(activity.uuid, named_uuid(&format!("activity/{row}")));
    for r in resources(&doc) {
        let Some(id) = prop(&r.props, "evidence-id") else {
            continue;
        };
        let source = prop(&r.props, "source").unwrap();
        assert_eq!(r.uuid, named_uuid(&format!("evidence/{source}/{id}")));
    }
}

#[test]
fn a_statement_of_the_view_has_the_uuid_of_its_own_json() {
    let lake = Lake::new();
    let doc = lake.results(None, None);
    let doc_value = value(&doc);
    let ar = &doc_value["assessment-results"];
    let result = &ar["results"][0];

    let mut whole = doc_value.clone();
    whole["assessment-results"]["uuid"] = json!(Uuid::nil());
    assert_eq!(
        doc.assessment_results.uuid,
        Uuid::new_v5(
            &oscal_catalog::namespace(),
            &serde_json::to_vec(&whole).unwrap()
        ),
        "the document is named by its whole JSON"
    );
    assert_eq!(the_result(&doc).uuid, content_uuid(result));
    let lists = [
        &result["observations"],
        &result["risks"],
        &result["local-definitions"]["tasks"],
    ];
    for list in lists {
        for object in list.as_array().expect("a list") {
            assert_eq!(object["uuid"], json!(content_uuid(object)));
        }
    }
    let basis = &ar["back-matter"]["resources"][0];
    assert_eq!(
        format!("#{}", basis["uuid"].as_str().unwrap()),
        doc.assessment_results.import_ap.href
    );
    assert_eq!(basis["uuid"], json!(content_uuid(basis)));
}

#[test]
fn every_uuid_of_the_results_is_its_own_and_every_reference_resolves() {
    let lake = Lake::new();

    for (name, doc) in every_view(&lake) {
        let doc_value = value(&doc);
        let mut uuids = Vec::new();
        strings_at(&doc_value, "uuid", &mut uuids);
        let unique: BTreeSet<&String> = uuids.iter().collect();
        assert_eq!(unique.len(), uuids.len(), "{name}");
        for uuid in &uuids {
            let version = Uuid::parse_str(uuid).unwrap().get_version_num();
            assert_eq!(version, 5, "{name}: {uuid}");
        }
        for key in [
            "task-uuid",
            "activity-uuid",
            "subject-uuid",
            "actor-uuid",
            "observation-uuid",
            "component-uuid",
        ] {
            let mut refs = Vec::new();
            strings_at(&doc_value, key, &mut refs);
            assert!(!refs.is_empty(), "{name}: {key}");
            for r in refs {
                assert!(unique.contains(&r), "{name}: {key} {r}");
            }
        }
    }
}

#[test]
fn the_results_keep_the_values_the_oscal_metaschema_allows() {
    let lake = Lake::new();

    for (name, doc) in every_view(&lake) {
        let result = the_result(&doc);
        for o in &result.observations {
            for method in &o.methods {
                assert!(["EXAMINE", "INTERVIEW", "TEST", "UNKNOWN"].contains(&method.as_str()));
            }
            for subject in &o.subjects {
                assert_eq!(subject.kind, "component", "{name}");
            }
        }
        for risk in &result.risks {
            assert!(["open", "closed"].contains(&risk.status.as_str()), "{name}");
        }
        let definitions = result.local_definitions.as_ref().unwrap();
        for c in &definitions.components {
            assert!(["service", "software"].contains(&c.kind.as_str()), "{name}");
            assert_eq!(c.status.state, "operational", "{name}");
        }
        for task in &definitions.tasks {
            assert_eq!(task.kind, "action", "{name}");
            for activity in &task.associated_activities {
                for subject in &activity.subjects {
                    assert_eq!(subject.kind, "component", "{name}");
                    assert!(!subject.include_subjects.is_empty(), "{name}");
                }
            }
        }
    }
}

#[test]
fn two_builds_of_a_view_give_the_same_bytes() {
    let lake = Lake::new();
    let loaded = lake.view(None, None);

    let first = pretty(&build(&loaded, &lake.params, None));
    let second = pretty(&build(&loaded, &lake.params, None));
    let reloaded = pretty(&lake.results(None, None));

    assert_eq!(first, second);
    assert_eq!(first, reloaded, "a second load of the lake");
    let uuids: BTreeSet<Uuid> = every_view(&lake)
        .iter()
        .map(|(_, doc)| doc.assessment_results.uuid)
        .collect();
    assert_eq!(uuids.len(), 3, "each view has its own uuid");
}

#[test]
fn the_results_read_back_into_their_types_and_refuse_a_finding() {
    let lake = Lake::new();
    let doc = lake.results(None, None);

    let text = serde_json::to_string_pretty(&doc).unwrap();
    let read: AssessmentResultsDocument = serde_json::from_str(&text).unwrap();
    assert_eq!(read, doc);
    assert_eq!(serde_json::to_string_pretty(&read).unwrap(), text);
    let mut with_finding = value(&doc);
    with_finding["assessment-results"]["results"][0]["findings"] = json!([]);
    assert!(serde_json::from_value::<AssessmentResultsDocument>(with_finding).is_err());
}

// ── Incidents, SLOs and the register ─────────────────────────────────────

/// The incident of the ledger.
const INCIDENT: &str = "INC-1";
/// The SLO of the ledger.
const SLO: &str = "ledger-availability";
/// The import of the register of information.
const ROI_IMPORT: &str = "roi-2026-11";
/// Who imported the incident and the register, and who saved the SLO.
const FILED_BY: &str = "Dana Example";

/// The incident `INC-1` of the ledger. It occurred on 20 November 2026 at
/// 07:30 UTC and was classified at 09:00. The initial notification went
/// out at 12:00, on time. No intermediate report followed, though it was
/// due 72 hours after the initial notification.
fn import_incident(writer: &Writer) {
    let file = json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": [{
            "reports": [{
                "submitted_at": "2026-11-20T12:00:00Z",
                "its": {
                    "1.1": "initial_notification",
                    "2.1": INCIDENT,
                    "3.2": "2026-11-20T07:30:00Z",
                    "2.2": "2026-11-20T08:00:00Z",
                    "2.3": "2026-11-20T09:00:00Z",
                },
            }],
            "tumult": {"functions": ["cif-0001"]},
        }],
    });
    let text = file.to_string();
    let parsed = parse(&text).unwrap_or_else(|e| panic!("{e}\n{file:#}"));
    let import = IncidentImport {
        import_id: "incidents-2026-11".into(),
        source_format: SourceFormat::TumultV1,
        file_sha256: input_hash(&text),
        imported_by: FILED_BY.into(),
        imported_at_ns: day(2026, 11, 21),
    };
    writer.record_incident_import(&import, &parsed).unwrap();
}

/// The SLO of `ledger` with a page alert, active since 1 June 2026, with
/// 999 good of 1000 events on each of the 30 days before the view.
fn save_slo(writer: &Writer) {
    let yaml = format!(
        "id: {SLO}\nname: {SLO}\nservice: ledger\n\
         sli:\n  kind: availability\n  source: spans\n  good:\n    http_status_below: 500\n\
         objective:\n  target: 0.99\n  window_days: 28\n\
         alerting:\n  - {{name: page, long: 1h, short: 5m, burn_rate: 14.4}}\n"
    );
    let definition = SloDefinition::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"));
    let version = writer
        .save_slo(&definition, SloStatus::Active, FILED_BY, day(2026, 6, 1))
        .unwrap();
    let key = SloDayKey {
        slo_id: SLO.into(),
        version,
        environment: None,
    };
    let counts = EventCounts::new(999, 1000).unwrap();
    let today = days_from_civil(2026, 12, 1);
    let days: Vec<SloDay> = (1..=30)
        .map(|back| SloDay {
            day: today - back,
            counts,
        })
        .collect();
    writer
        .store_slo_days(&key, &days, day(2026, 11, 30))
        .unwrap();
}

/// The register of information of the legal entity, imported on
/// 1 November 2026.
fn import_register(writer: &Writer) {
    let import = RoiImport {
        import_id: ROI_IMPORT.into(),
        file_name: format!("{ROI_IMPORT}.zip"),
        file_sha256: format!("sha-{ROI_IMPORT}"),
        imported_by: FILED_BY.into(),
        imported_at_ns: day(2026, 11, 1),
    };
    let package = RoiPackage {
        lei: LEI.into(),
        ..RoiPackage::default()
    };
    writer.record_roi_import(&import, &package).unwrap();
}

impl Lake {
    /// The lake with the records the feed rows read besides runs and
    /// manual records: an incident of the ledger, an SLO of the ledger
    /// and an import of the register of information.
    fn with_feeds() -> Self {
        let lake = Self::new();
        {
            let writer = lake.store.writer().unwrap();
            import_incident(&writer);
            save_slo(&writer);
            import_register(&writer);
        }
        lake
    }
}

/// The relevant evidence of an observation that points into the back
/// matter.
fn cited_evidence(observation: &Observation) -> Vec<&RelevantEvidence> {
    observation
        .relevant_evidence
        .iter()
        .filter(|e| e.href.as_deref().is_some_and(|href| href.starts_with('#')))
        .collect()
}

/// What an observation cites in the back matter: the source, the id and
/// the links of each piece of evidence.
fn cited<'a>(
    doc: &'a AssessmentResultsDocument,
    observation: &Observation,
) -> Vec<(&'a str, &'a str, Vec<&'a str>)> {
    cited_evidence(observation)
        .into_iter()
        .map(|e| {
            let r = resource(doc, e.href.as_deref().unwrap());
            (
                prop(&r.props, "source").expect("a source"),
                prop(&r.props, "evidence-id").expect("an id"),
                r.rlinks.iter().map(|l| l.href.as_str()).collect(),
            )
        })
        .collect()
}

#[test]
fn the_incident_rows_cite_the_incident_they_read_with_a_link_to_it() {
    let lake = Lake::with_feeds();
    let doc = lake.results(None, None);
    let result = the_result(&doc);
    let link = format!("/api/incidents/{LEI}/{INCIDENT}");

    let initial = observation(result, "dora.art19.4.a", "cif-0001");
    let intermediate = observation(result, "dora.art19.4.b", "cif-0001");

    for o in [initial, intermediate] {
        assert_eq!(
            cited(&doc, o),
            [("incident", INCIDENT, vec![link.as_str()])],
            "{}",
            o.title
        );
    }
    let sent = cited_evidence(initial)[0];
    assert_eq!(prop(&sent.props, "value"), Some("1"));
    assert_eq!(prop(&sent.props, "age-days"), Some("11"));
    assert_eq!(
        sent.description,
        "An incident this cell reads: INC-1 of 2026-11-20, met."
    );
    let missing = cited_evidence(intermediate)[0];
    assert_eq!(prop(&missing.props, "value"), Some("0"));
    assert_eq!(
        missing.description,
        "An incident this cell reads: INC-1 of 2026-11-20, not met."
    );
    let incident = resource(&doc, sent.href.as_deref().unwrap());
    assert_eq!(incident.title, "Incident INC-1 of 2026-11-20");
    assert_eq!(prop(&incident.props, "at"), Some("2026-11-20T07:30:00Z"));
    assert_eq!(
        incident.uuid,
        named_uuid(&format!("evidence/incident/{LEI}/{INCIDENT}"))
    );
    // The incident names the ledger only.
    let other = observation(result, "dora.art19.4.a", "cif-0002");
    assert!(cited(&doc, other).is_empty());
}

#[test]
fn the_slo_rows_cite_the_slo_that_serves_the_function_with_a_link_to_it() {
    let lake = Lake::with_feeds();
    let doc = lake.results(None, None);
    let result = the_result(&doc);
    let link = format!("/api/slos/{SLO}");

    for row in ["dora.art10.2", "dora.art17.3.a"] {
        let o = observation(result, row, "cif-0001");
        assert_eq!(cited(&doc, o), [("slo", SLO, vec![link.as_str()])], "{row}");
        let slo = cited_evidence(o)[0];
        assert_eq!(prop(&slo.props, "value"), Some("1"), "{row}");
        assert_eq!(prop(&o.props, "value"), Some("1"), "{row}");
        assert_eq!(
            slo.description,
            "An SLO this cell reads: ledger-availability, alerting."
        );
        // No SLO serves the statements.
        assert!(cited(&doc, observation(result, row, "cif-0002")).is_empty());
    }
    let o = observation(result, "dora.art10.2", "cif-0001");
    let slo = resource(&doc, cited_evidence(o)[0].href.as_deref().unwrap());
    assert_eq!(slo.title, "SLO ledger-availability");
    assert_eq!(slo.uuid, named_uuid(&format!("evidence/slo/{SLO}")));
}

#[test]
fn the_register_row_cites_the_import_in_force_with_links_to_the_imports_and_the_reconciliation() {
    let lake = Lake::with_feeds();
    let doc = lake.results(None, None);
    let result = the_result(&doc);
    let imports = format!("/api/roi/imports?lei={LEI}");
    let reconciliation = format!("/api/roi/reconciliation?lei={LEI}");

    for function in ["cif-0001", "cif-0002"] {
        let o = observation(result, "dora.art28.3", function);
        assert_eq!(
            cited(&doc, o),
            [(
                "register",
                ROI_IMPORT,
                vec![imports.as_str(), reconciliation.as_str()]
            )],
            "{function}"
        );
        let import = cited_evidence(o)[0];
        assert_eq!(prop(&import.props, "value"), prop(&o.props, "value"));
        assert_eq!(prop(&import.props, "age-days"), Some("30"));
    }
    let o = observation(result, "dora.art28.3", "cif-0001");
    let import = resource(&doc, cited_evidence(o)[0].href.as_deref().unwrap());
    assert_eq!(
        import.title,
        "Import roi-2026-11 of the register of information on 2026-11-01"
    );
    assert_eq!(prop(&import.props, "at"), Some("2026-11-01T00:00:00Z"));
    assert_eq!(
        import.uuid,
        named_uuid(&format!("evidence/register/{ROI_IMPORT}"))
    );
}

/// The article view lists every piece of evidence behind a cell. So each
/// record an observation cites is in the cell of its article view, with
/// the same value, and a feed row lists the very records it cites.
#[test]
fn the_article_view_lists_the_records_each_observation_cites() {
    let lake = Lake::with_feeds();
    let loaded = lake.view(None, None);
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let doc = build(&loaded, &lake.params, None);
    let result = the_result(&doc);
    let feed_rows = [
        "dora.art10.2",
        "dora.art17.3.a",
        "dora.art19.4.a",
        "dora.art19.4.b",
        "dora.art28.3",
    ];

    let mut feeds_checked = 0;
    for o in &result.observations {
        let row = prop(&o.props, "requirement-id").unwrap();
        let function = prop(&o.props, "function-id").unwrap();
        let article = requirement(row).unwrap().article;
        let view = report::article(&loaded, &matrix, article, Some(function)).unwrap();
        let cell = view["requirements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == row)
            .map_or_else(
                || panic!("no {row} in the article view"),
                |r| &r["entities"][0],
            );
        let listed: Vec<(&str, &str, f64)> = cell["evidence"]
            .as_array()
            .unwrap_or_else(|| panic!("{row}: {cell}"))
            .iter()
            .map(|e| {
                (
                    e["source"].as_str().unwrap(),
                    e["evidence_id"].as_str().unwrap(),
                    e["v"].as_f64().unwrap(),
                )
            })
            .collect();
        let records = cited(&doc, o);
        for (evidence, (source, id, _)) in cited_evidence(o).iter().zip(&records) {
            let value: f64 = prop(&evidence.props, "value").unwrap().parse().unwrap();
            assert!(
                listed.contains(&(source, id, value)),
                "{row} of {function}: {source} {id} {value} is not in {listed:?}"
            );
        }
        if !feed_rows.contains(&row) {
            continue;
        }
        let cited_ids: Vec<(&str, &str)> = records.iter().map(|(s, id, _)| (*s, *id)).collect();
        let listed_ids: Vec<(&str, &str)> = listed.iter().map(|(s, id, _)| (*s, *id)).collect();
        assert_eq!(cited_ids, listed_ids, "{row} of {function}");
        feeds_checked += usize::from(!listed_ids.is_empty());
    }
    assert_eq!(
        feeds_checked, 6,
        "five rows of the ledger, and 28(3) of the statements"
    );
}

#[test]
fn the_results_with_feeds_keep_the_schema_name_no_person_and_link_inside_the_daemon() {
    let lake = Lake::with_feeds();
    let doc = lake.results(None, None);
    let doc_value = value(&doc);

    let found = problems(&schema(), &doc_value);
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(!doc_value.to_string().contains(FILED_BY));
    let mut hrefs = Vec::new();
    strings_at(&doc_value, "href", &mut hrefs);
    for href in &hrefs {
        if href.starts_with('#') {
            resource(&doc, href);
            continue;
        }
        assert!(!href.contains("://") && !href.starts_with("//"), "{href}");
    }
    let mut uuids = Vec::new();
    strings_at(&doc_value, "uuid", &mut uuids);
    let unique: BTreeSet<&String> = uuids.iter().collect();
    assert_eq!(unique.len(), uuids.len());
}

// ── What a test cost an SLO ──────────────────────────────────────────────

/// The run that named the SLO of the ledger.
const SLO_RUN: &str = "r-slo";

impl Lake {
    /// The lake with the feeds and one more passed chaos run of the
    /// ledger, on 20 November 2026, that named the SLO of the ledger. The
    /// test advice of the SLO was in the care band when it started, and
    /// it burned 4 % of the error budget.
    fn with_slo_cost() -> Self {
        let lake = Self::with_feeds();
        let (mut journal, definition) = run(
            SLO_RUN,
            "ledger cache loss",
            TestKind::Chaos,
            "ledger",
            day(2026, 11, 20),
            true,
        );
        journal.slo_impacts = vec![SloImpact {
            slo_id: SLO.into(),
            objectives: vec!["answers".into()],
            target: 0.99,
            window_days: 28,
            probes: vec![],
            valid_events: 100,
            bad_events: 4,
            burn_rate: Some(4.0),
            budget_burned: Some(0.04),
            downtime_seen_s: Some(0.0),
            recovered: None,
            rts: None,
            advice_at_start: Some(test_advice(0.4, 0.5, &TestPolicy::default())),
        }];
        {
            let writer = lake.store.writer().unwrap();
            assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
        }
        lake
    }
}

#[test]
fn a_testing_row_cites_the_slo_its_run_named_with_the_band_at_start_and_the_budget_burned() {
    let lake = Lake::with_slo_cost();
    let doc = lake.results(None, None);
    let result = the_result(&doc);
    let run_link = format!("/api/experiments/{SLO_RUN}");
    let slo_link = format!("/api/slos/{SLO}");

    for row in ["dora.art24.6", "dora.art25.1"] {
        let o = observation(result, row, "cif-0001");

        assert_eq!(
            cited(&doc, o),
            [
                ("run", SLO_RUN, vec![run_link.as_str()]),
                ("slo", SLO, vec![slo_link.as_str()]),
            ],
            "{row}"
        );
        let slo = cited_evidence(o)[1];
        assert_eq!(prop(&slo.props, "slo-id"), Some(SLO), "{row}");
        assert_eq!(prop(&slo.props, "band-at-start"), Some("care"), "{row}");
        assert_eq!(prop(&slo.props, "budget-burned"), Some("0.04"), "{row}");
        assert_eq!(
            prop(&slo.props, "value"),
            None,
            "{row}: it gives the cell nothing"
        );
        assert_eq!(
            slo.description,
            "The SLO ledger-availability that the run r-slo named. Its test advice was in \
             the care band when the run started, and the run burned 4 % of its error budget.",
            "{row}"
        );
    }
}

/// An older passed chaos run of the ledger, on 10 November 2026, that
/// also named the SLO of the ledger: it started in the protect band and
/// burned 2 % of the error budget.
const OLDER_SLO_RUN: &str = "r-slo-older";

impl Lake {
    /// [`Lake::with_slo_cost`], with the older run that named the SLO too.
    fn with_two_slo_costs() -> Self {
        let lake = Self::with_slo_cost();
        let (mut journal, definition) = run(
            OLDER_SLO_RUN,
            "ledger cache loss",
            TestKind::Chaos,
            "ledger",
            day(2026, 11, 10),
            true,
        );
        journal.slo_impacts = vec![SloImpact {
            slo_id: SLO.into(),
            objectives: vec!["answers".into()],
            target: 0.99,
            window_days: 28,
            probes: vec![],
            valid_events: 100,
            bad_events: 2,
            burn_rate: Some(2.0),
            budget_burned: Some(0.02),
            downtime_seen_s: Some(0.0),
            recovered: None,
            rts: None,
            advice_at_start: Some(test_advice(0.1, 0.5, &TestPolicy::default())),
        }];
        {
            let writer = lake.store.writer().unwrap();
            assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
        }
        lake
    }
}

#[test]
fn a_testing_row_cites_the_slo_cost_of_each_run_of_the_cell_not_only_the_best() {
    let lake = Lake::with_two_slo_costs();
    let doc = lake.results(None, None);
    let result = the_result(&doc);

    for row in ["dora.art24.6", "dora.art25.1"] {
        let o = observation(result, row, "cif-0001");

        let costs: Vec<&str> = cited_evidence(o)
            .into_iter()
            .filter(|e| prop(&e.props, "slo-id") == Some(SLO))
            .map(|e| e.description.as_str())
            .collect();
        assert_eq!(
            costs,
            [
                "The SLO ledger-availability that the run r-slo named. Its test advice was in \
                 the care band when the run started, and the run burned 4 % of its error \
                 budget.",
                "The SLO ledger-availability that the run r-slo-older named. Its test advice \
                 was in the protect band when the run started, and the run burned 2 % of its \
                 error budget.",
            ],
            "{row}"
        );
    }
}

#[test]
fn a_row_outside_art_24_and_25_does_not_cite_the_slo_its_run_named() {
    let lake = Lake::with_slo_cost();
    let doc = lake.results(None, None);
    let result = the_result(&doc);

    let o = observation(result, "dora.art11.4", "cif-0001");

    let run_link = format!("/api/experiments/{SLO_RUN}");
    assert_eq!(cited(&doc, o), [("run", SLO_RUN, vec![run_link.as_str()])]);
}

#[test]
fn the_results_with_the_slo_a_run_named_keep_the_schema_and_one_resource_per_slo() {
    let lake = Lake::with_slo_cost();
    let doc = lake.results(None, None);
    let doc_value = value(&doc);

    let found = problems(&schema(), &doc_value);
    assert!(found.is_empty(), "{}", found.join("\n"));
    let slo_uuid = named_uuid(&format!("evidence/slo/{SLO}"));
    let slos = resources(&doc)
        .iter()
        .filter(|r| r.uuid == slo_uuid)
        .count();
    assert_eq!(
        slos, 1,
        "the SLO rows and the run cite one resource of the SLO"
    );
    let mut uuids = Vec::new();
    strings_at(&doc_value, "uuid", &mut uuids);
    let unique: BTreeSet<&String> = uuids.iter().collect();
    assert_eq!(unique.len(), uuids.len());
}
