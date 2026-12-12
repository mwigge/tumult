//! The DORA catalogue as Tumult JSON and as OSCAL 1.2.1.
//!
//! Each document is built from the registry, checked offline against its
//! JSON Schema, read back into its types and compared with the file kept
//! in `tests/golden`. The OSCAL schemas are the files of the NIST release
//! in `tests/oscal-schemas`. When a document changes on purpose, read the
//! new text and keep it: `TUMULT_BLESS=1` writes the files.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tumult_compliance::dora::catalogue::{self, Catalogue};
use tumult_compliance::dora::oscal_catalog::{self, ProfileKind};
use tumult_compliance::dora::test_types::{self, TEST_TYPES};
use tumult_compliance::oscal::{
    CatalogDocument, Control, Group, Part, ProfileDocument, Property, OSCAL_VERSION, RMF_NS,
    TUMULT_NS,
};
use tumult_core::compliance::{
    applicable, ComplianceFramework, EntityProfile, LawRef, ACTS, ARTICLES, CITATIONS,
    CORE_WEIGHT_MIN, EVIDENCE_DISCLAIMER, OLD_IDS, REQUIREMENTS, REQUIREMENTS_DATE,
    REQUIREMENTS_VERSION, SCENARIOS,
};
use tumult_test_utils::assert_kept;
use uuid::Uuid;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn json_file(path: &Path) -> Value {
    serde_json::from_str(&read(path)).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn oscal_schema(name: &str) -> Value {
    json_file(&manifest_dir().join("tests/oscal-schemas").join(name))
}

fn catalogue_schema() -> Value {
    json_file(&manifest_dir().join("../docs/schemas/dora-catalogue-1.schema.json"))
}

fn tumult_catalogue() -> Catalogue {
    catalogue::catalogue().expect("every row links the law")
}

fn catalog() -> CatalogDocument {
    oscal_catalog::catalog().expect("the catalog")
}

fn profile(kind: ProfileKind) -> ProfileDocument {
    oscal_catalog::profile(kind).expect("the profile")
}

fn value(doc: &impl Serialize) -> Value {
    serde_json::to_value(doc).expect("a document is JSON")
}

/// The problems a JSON Schema finds in a document, with formats checked.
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

fn assert_valid(schema: &Value, doc: &Value, what: &str) {
    let found = problems(schema, doc);
    assert!(found.is_empty(), "{what}:\n{}", found.join("\n"));
}

/// Every group of the catalog, depth first.
fn groups(doc: &CatalogDocument) -> Vec<&Group> {
    fn walk<'a>(group: &'a Group, out: &mut Vec<&'a Group>) {
        out.push(group);
        for child in &group.groups {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    for group in &doc.catalog.groups {
        walk(group, &mut out);
    }
    out
}

/// Every control of the catalog, in document order.
fn controls(doc: &CatalogDocument) -> Vec<&Control> {
    groups(doc)
        .into_iter()
        .flat_map(|group| &group.controls)
        .collect()
}

fn control<'a>(doc: &'a CatalogDocument, id: &str) -> &'a Control {
    controls(doc)
        .into_iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no control {id}"))
}

fn group<'a>(doc: &'a CatalogDocument, id: &str) -> &'a Group {
    groups(doc)
        .into_iter()
        .find(|g| g.id == id)
        .unwrap_or_else(|| panic!("no group {id}"))
}

fn parts_named<'a>(parts: &'a [Part], name: &str) -> Vec<&'a Part> {
    parts.iter().filter(|p| p.name == name).collect()
}

/// The value of the prop with this name in this namespace (`None`: OSCAL).
fn prop<'a>(props: &'a [Property], ns: Option<&str>, name: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|p| p.name == name && p.ns.as_deref() == ns)
        .map(|p| p.value.as_str())
}

fn with_ids(doc: &ProfileDocument) -> Vec<&str> {
    doc.profile
        .imports
        .iter()
        .flat_map(|i| &i.include_controls)
        .flat_map(|s| &s.with_ids)
        .map(String::as_str)
        .collect()
}

fn registry_ids() -> Vec<&'static str> {
    REQUIREMENTS.iter().map(|r| r.id).collect()
}

fn dora_citation(control_id: &str) -> &'static tumult_core::compliance::Citation {
    CITATIONS
        .iter()
        .find(|c| c.framework == ComplianceFramework::Dora && c.control_id == control_id)
        .unwrap_or_else(|| panic!("no citation {control_id}"))
}

// ── The vendored schemas ─────────────────────────────────────────────────

#[test]
fn the_vendored_oscal_schemas_have_the_digests_their_readme_records() {
    let dir = manifest_dir().join("tests/oscal-schemas");
    let readme = read(&dir.join("README.md"));
    let rows: Vec<(&str, &str)> = readme
        .lines()
        .filter(|line| line.starts_with("| `oscal_"))
        .map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            (cells[1].trim_matches('`'), cells[3].trim_matches('`'))
        })
        .collect();
    assert_eq!(
        rows.iter().map(|(file, _)| *file).collect::<Vec<_>>(),
        [
            "oscal_catalog_schema.json",
            "oscal_profile_schema.json",
            "oscal_assessment-results_schema.json"
        ]
    );
    for (file, digest) in rows {
        let bytes = std::fs::read(dir.join(file)).expect("the vendored schema");
        assert_eq!(sha256(&bytes), digest, "{file}");
        let schema: Value = serde_json::from_slice(&bytes).expect("JSON");
        let id = schema["$id"].as_str().expect("an $id");
        assert!(id.contains(&format!("/oscal/{OSCAL_VERSION}/")), "{id}");
    }
}

fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// What a broken document lacks, and the edit that breaks it.
type Break = (&'static str, fn(&mut Value));

// ── The Tumult JSON catalogue ────────────────────────────────────────────

#[test]
fn the_json_catalogue_holds_every_row_once_with_its_links_to_the_law() {
    let doc = tumult_catalogue();
    let ids: Vec<&str> = doc.requirements.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, registry_ids());
    for (row, entry) in REQUIREMENTS.iter().zip(&doc.requirements) {
        let law = LawRef::parse(row.law_reference()).expect("a reference");
        assert_eq!(entry.act, law.act().key, "{}", row.id);
        assert_eq!(entry.article, row.article, "{}", row.id);
        assert_eq!(entry.cite, row.cite, "{}", row.id);
        assert_eq!(entry.title, row.title, "{}", row.id);
        assert_eq!(entry.weight, row.weight, "{}", row.id);
        assert_eq!(entry.window_days, row.window_days, "{}", row.id);
        assert_eq!(entry.micro_periodic, row.micro_periodic, "{}", row.id);
        assert_eq!(entry.evidence, row.evidence.as_str(), "{}", row.id);
        assert_eq!(entry.scope, row.scope.as_str(), "{}", row.id);
        assert_eq!(entry.scope_basis, row.scope_basis.as_str(), "{}", row.id);
        assert_eq!(entry.strength, row.strength.as_str(), "{}", row.id);
        assert_eq!(entry.help.as_deref(), row.help, "{}", row.id);
        assert_eq!(entry.article_eli, law.article_eli(), "{}", row.id);
        assert_eq!(entry.paragraph_url, law.paragraph_url(), "{}", row.id);
    }
    assert_eq!(doc.version, REQUIREMENTS_VERSION);
    assert_eq!(doc.schema, catalogue::SCHEMA);
    assert_eq!(doc.disclaimer, EVIDENCE_DISCLAIMER);
}

#[test]
fn the_json_catalogue_holds_the_acts_articles_scenarios_test_types_and_old_ids() {
    let doc = tumult_catalogue();
    let acts: Vec<_> = doc
        .acts
        .iter()
        .map(|a| {
            (
                a.key.as_str(),
                a.short_name.as_str(),
                a.title.as_str(),
                a.celex.as_str(),
                a.eli.clone(),
                a.eur_lex_eli.clone(),
                a.text_url.clone(),
            )
        })
        .collect();
    let want: Vec<_> = ACTS
        .iter()
        .map(|a| {
            (
                a.key,
                a.short_name,
                a.title,
                a.celex,
                a.eli_uri(),
                a.eur_lex_eli(),
                a.text_url(),
            )
        })
        .collect();
    assert_eq!(acts, want);

    let articles: Vec<_> = doc
        .articles
        .iter()
        .map(|a| (a.key.as_str(), a.title.as_str()))
        .collect();
    assert_eq!(articles, ARTICLES);

    let scenarios: Vec<_> = doc
        .scenarios
        .iter()
        .map(|s| {
            let rows: Vec<&str> = s.rows.iter().map(String::as_str).collect();
            (
                s.id.as_str(),
                s.title.as_str(),
                s.cite.as_str(),
                rows,
                s.micro_exempt,
            )
        })
        .collect();
    let want: Vec<_> = SCENARIOS
        .iter()
        .map(|s| (s.id, s.title, s.cite, s.rows.to_vec(), s.micro_exempt))
        .collect();
    assert_eq!(scenarios, want);

    let types: Vec<_> = doc
        .test_types
        .iter()
        .map(|t| {
            let runs: Vec<&str> = t.run_kinds.iter().map(String::as_str).collect();
            let records: Vec<&str> = t.exercise_types.iter().map(String::as_str).collect();
            (t.id.as_str(), t.title.as_str(), runs, records)
        })
        .collect();
    let want: Vec<_> = TEST_TYPES
        .iter()
        .map(|t| {
            (
                t.id,
                t.title,
                t.run_kinds.to_vec(),
                t.exercise_types.to_vec(),
            )
        })
        .collect();
    assert_eq!(types, want);

    let old: Vec<_> = doc
        .old_ids
        .iter()
        .map(|o| (o.old.as_str(), o.id.as_str()))
        .collect();
    assert_eq!(old, OLD_IDS);
}

#[test]
fn the_json_catalogue_writes_each_selector_with_its_parameters() {
    let doc = tumult_catalogue();
    let selector = |id: &str| {
        let entry = doc.requirements.iter().find(|r| r.id == id).expect(id);
        value(&entry.selector)
    };
    assert_eq!(
        selector("dora.art11.4"),
        json!({"kind": "run", "kinds": ["dr", "chaos"]})
    );
    assert_eq!(
        selector("dora.art24.6"),
        json!({"kind": "run", "kinds": []})
    );
    assert_eq!(
        selector("dora.art12.2"),
        json!({"kind": "restore", "kinds": ["dr"]})
    );
    assert_eq!(
        selector("dora.art25.1"),
        json!({"kind": "disciplines", "min": 2})
    );
    assert_eq!(
        selector("dora.art28.8"),
        json!({"kind": "exercise", "types": ["drill", "failover", "gameday", "tabletop"], "cited": true})
    );
    assert_eq!(
        selector("dora.art10.2"),
        json!({"kind": "feed", "feed": "slo"})
    );
    assert_eq!(selector("dora.art5.2"), json!({"kind": "attestation"}));
    assert_eq!(selector("rts1774.art26"), json!({"kind": "scenarios"}));
    assert_eq!(selector("rts1774.art9"), json!({"kind": "load"}));
    assert_eq!(
        selector("dora.art11.6.a.change"),
        json!({"kind": "after_change", "kinds": ["dr", "chaos"]})
    );
    assert_eq!(
        selector("rts1774.art17.2"),
        json!({"kind": "after_change", "kinds": ["performance", "chaos"]})
    );
    assert_eq!(
        selector("dora.art11.8"),
        json!({"kind": "incident", "fact": "records"})
    );
    assert_eq!(
        selector("dora.art19.4.a"),
        json!({"kind": "incident", "fact": "initial_notification"})
    );
}

#[test]
fn an_incident_row_names_the_fact_it_reads_in_its_assessment_method() {
    let doc = catalog();
    let method = |id: &str| {
        let control = control(&doc, id);
        let methods = parts_named(&control.parts, "assessment-method");
        assert_eq!(methods.len(), 1, "{id}");
        let part = methods[0];
        let fact = prop(&part.props, Some(TUMULT_NS), "fact").map(str::to_owned);
        let selector = prop(&part.props, Some(TUMULT_NS), "selector").map(str::to_owned);
        (selector, fact, part.prose.clone().unwrap_or_default())
    };
    let (selector, fact, prose) = method("dora.art13.3");
    assert_eq!(selector.as_deref(), Some("incident"));
    assert_eq!(fact.as_deref(), Some("lessons"));
    assert!(prose.contains("field 4.6"), "{prose}");
    let (_, fact, prose) = method("dora.art19.4.c");
    assert_eq!(fact.as_deref(), Some("final_report"));
    assert!(
        prose.contains("one month after the last intermediate report"),
        "{prose}"
    );
}

#[test]
fn the_json_catalogue_passes_its_json_schema() {
    let schema = catalogue_schema();
    assert_eq!(schema["$id"], catalogue::SCHEMA);
    if let Err(e) = jsonschema::meta::validate(&schema) {
        panic!("the catalogue schema is a valid JSON Schema: {e}");
    }
    assert_valid(&schema, &value(&tumult_catalogue()), "the catalogue");
}

#[test]
fn the_catalogue_schema_refuses_a_document_that_breaks_its_shape() {
    let schema = catalogue_schema();
    let good = value(&tumult_catalogue());
    let broken: [Break; 6] = [
        ("a field it does not know", |d| d["extra"] = json!(1)),
        ("a weight that is no weight", |d| {
            d["requirements"][0]["weight"] = json!(4);
        }),
        ("a run selector with no kinds", |d| {
            d["requirements"][0]["selector"] = json!({"kind": "run"});
        }),
        ("an incident selector with no fact", |d| {
            d["requirements"][0]["selector"] = json!({"kind": "incident"});
        }),
        ("a row id in another form", |d| {
            d["requirements"][0]["id"] = json!("DORA Art. 5(2)");
        }),
        ("no requirements", |d| d["requirements"] = json!([])),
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

// ── The OSCAL catalog ────────────────────────────────────────────────────

#[test]
fn the_oscal_catalog_holds_every_row_once_as_a_control_that_links_the_law() {
    let doc = catalog();
    let ids: Vec<&str> = controls(&doc).iter().map(|c| c.id.as_str()).collect();
    let mut want = registry_ids();
    let mut found = ids.clone();
    want.sort_unstable();
    found.sort_unstable();
    assert_eq!(found, want, "each row once");
    for (position, row) in REQUIREMENTS.iter().enumerate() {
        let control = control(&doc, row.id);
        let law = LawRef::parse(row.law_reference()).expect("a reference");
        assert_eq!(control.title, row.title, "{}", row.id);
        assert_eq!(prop(&control.props, None, "label"), Some(row.cite));
        let sort_id = format!("{:03}", position + 1);
        assert_eq!(
            prop(&control.props, None, "sort-id"),
            Some(sort_id.as_str())
        );
        let links: Vec<_> = control
            .links
            .iter()
            .map(|l| (l.href.clone(), l.rel.as_deref(), l.media_type.as_deref()))
            .collect();
        assert_eq!(
            links,
            [
                (law.article_eli(), Some("reference"), None),
                (law.paragraph_url(), Some("alternate"), Some("text/html")),
            ],
            "{}",
            row.id
        );
        let old: Vec<&str> = control
            .props
            .iter()
            .filter(|p| p.ns.is_none() && p.name == "alt-identifier")
            .map(|p| p.value.as_str())
            .collect();
        let want: Vec<&str> = OLD_IDS
            .iter()
            .filter(|(_, id)| *id == row.id)
            .map(|(old, _)| *old)
            .collect();
        assert_eq!(old, want, "{}", row.id);
        let weight = row.weight.to_string();
        assert_eq!(
            prop(&control.props, Some(TUMULT_NS), "weight"),
            Some(weight.as_str())
        );
    }
}

#[test]
fn each_statement_is_the_house_reading_and_each_note_is_guidance() {
    let doc = catalog();
    for row in REQUIREMENTS {
        let control = control(&doc, row.id);
        let statements = parts_named(&control.parts, "statement");
        assert_eq!(statements.len(), 1, "{}", row.id);
        let statement = statements[0];
        assert_eq!(
            statement.id.as_deref(),
            Some(format!("{}_smt", row.id).as_str())
        );
        assert_eq!(statement.prose.as_deref(), Some(row.title), "{}", row.id);
        assert_eq!(
            prop(&statement.props, Some(TUMULT_NS), "reading"),
            Some("house")
        );
        let guidance: Vec<_> = parts_named(&control.parts, "guidance")
            .iter()
            .map(|p| p.prose.as_deref())
            .collect();
        let want: Vec<_> = row.help.map(Some).into_iter().collect();
        assert_eq!(guidance, want, "{}", row.id);
    }
}

#[test]
fn a_row_with_tested_evidence_is_assessed_by_test_and_a_record_by_examine() {
    let doc = catalog();
    let method = |id: &str| {
        let control = control(&doc, id);
        let methods = parts_named(&control.parts, "assessment-method");
        assert_eq!(methods.len(), 1, "{id}");
        assert!(methods[0].prose.as_deref().is_some_and(|p| !p.is_empty()));
        prop(&methods[0].props, Some(RMF_NS), "method").map(str::to_owned)
    };
    for id in [
        "dora.art11.4",
        "dora.art12.2",
        "dora.art24.5",
        "dora.art25.1",
        "dora.art12.6",
        "dora.art12.7",
        "dora.art28.8",
        "dora.art25.3",
        "rts1774.art26",
        "rts1774.art9",
        "dora.art11.6.a.change",
        "rts1774.art17.2",
    ] {
        assert_eq!(method(id).as_deref(), Some("TEST"), "{id}");
    }
    for id in [
        "dora.art5.2",
        "dora.art8.1",
        "dora.art24.1",
        "dora.art9.1",
        "dora.art8.4",
        "dora.art18.1",
    ] {
        assert_eq!(method(id).as_deref(), Some("EXAMINE"), "{id}");
    }
}

#[test]
fn a_row_scored_from_scenarios_lists_each_scenario_as_an_assessment_objective() {
    let doc = catalog();
    for row in REQUIREMENTS {
        let objectives = parts_named(&control(&doc, row.id).parts, "assessment-objective");
        let found: Vec<_> = objectives
            .iter()
            .map(|p| {
                (
                    p.id.clone().unwrap_or_default(),
                    p.prose.as_deref(),
                    prop(&p.props, None, "label"),
                )
            })
            .collect();
        let want: Vec<_> = SCENARIOS
            .iter()
            .filter(|s| s.rows.contains(&row.id))
            .map(|s| {
                (
                    format!("{}_obj.{}", row.id, s.id),
                    Some(s.title),
                    Some(s.cite),
                )
            })
            .collect();
        assert_eq!(found, want, "{}", row.id);
    }
    let count = |id| parts_named(&control(&doc, id).parts, "assessment-objective").len();
    assert_eq!(count("rts1774.art26"), 13);
    assert_eq!(count("rts1774.art39"), 2);
}

#[test]
fn the_statement_of_art_25_1_lists_the_twelve_test_types_as_items() {
    let doc = catalog();
    let art25 = control(&doc, test_types::ROW);
    let statement = parts_named(&art25.parts, "statement")[0];
    let items: Vec<_> = statement
        .parts
        .iter()
        .map(|p| {
            (
                p.name.as_str(),
                p.id.clone().unwrap_or_default(),
                p.prose.as_deref(),
            )
        })
        .collect();
    let want: Vec<_> = TEST_TYPES
        .iter()
        .map(|t| {
            (
                "item",
                format!("{}_smt.{}", test_types::ROW, t.id),
                Some(t.title),
            )
        })
        .collect();
    assert_eq!(items, want);
    let scenario_based = &statement.parts[7];
    assert_eq!(
        prop(&scenario_based.props, Some(TUMULT_NS), "run-kinds"),
        Some("chaos, dr")
    );
    let other = &statement.parts[1];
    assert_eq!(prop(&other.props, Some(TUMULT_NS), "run-kinds"), None);
    assert_eq!(
        prop(&other.props, Some(TUMULT_NS), "evidence"),
        Some("left to other tools")
    );
    for row in REQUIREMENTS.iter().filter(|r| r.id != test_types::ROW) {
        let statement = parts_named(&control(&doc, row.id).parts, "statement")[0];
        assert!(statement.parts.is_empty(), "{}", row.id);
    }
}

#[test]
fn a_dated_citation_gives_its_article_group_or_its_row_an_overview() {
    let doc = catalog();
    let overview = |parts: &[Part]| {
        parts_named(parts, "overview").first().map(|p| {
            (
                p.title.clone(),
                p.prose.clone(),
                prop(&p.props, Some(TUMULT_NS), "last-verified").map(str::to_owned),
            )
        })
    };
    let art24 = dora_citation("Art. 24");
    assert_eq!(
        overview(&group(&doc, "dora.art24").parts),
        Some((
            Some(art24.title.to_owned()),
            Some(art24.summary.to_owned()),
            Some(art24.last_verified.to_owned())
        ))
    );
    let art24_6 = dora_citation("Art. 24(6)");
    assert_eq!(
        overview(&control(&doc, "dora.art24.6").parts),
        Some((
            Some(art24_6.title.to_owned()),
            Some(art24_6.summary.to_owned()),
            Some(art24_6.last_verified.to_owned())
        ))
    );
    assert_eq!(overview(&control(&doc, "dora.art24.1").parts), None);
    assert_eq!(overview(&group(&doc, "dora.art5").parts), None);
}

#[test]
fn the_catalog_groups_dora_by_article_and_the_rts_rows_by_their_act() {
    let doc = catalog();
    let top: Vec<_> = doc.catalog.groups.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(top, ["dora", "rts1774"]);
    let dora = &doc.catalog.groups[0];
    let articles: Vec<String> = dora.groups.iter().map(|g| g.id.clone()).collect();
    let want: Vec<String> = ARTICLES
        .iter()
        .filter(|(key, _)| *key != "rts1774")
        .map(|(key, _)| format!("dora.art{key}"))
        .collect();
    assert_eq!(articles, want);
    for (group, (key, title)) in dora.groups.iter().zip(ARTICLES) {
        assert_eq!(group.title, *title);
        let ids: Vec<&str> = group.controls.iter().map(|c| c.id.as_str()).collect();
        let rows: Vec<&str> = REQUIREMENTS
            .iter()
            .filter(|r| r.article == *key)
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, rows, "{key}");
    }
    let rts = &doc.catalog.groups[1];
    let ids: Vec<&str> = rts.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "rts1774.art9",
            "rts1774.art17.2",
            "rts1774.art25",
            "rts1774.art26",
            "rts1774.art39",
            "rts1774.art40"
        ]
    );
}

#[test]
fn each_act_group_links_its_act_in_the_back_matter() {
    let doc = catalog();
    let resources = &doc
        .catalog
        .back_matter
        .as_ref()
        .expect("back matter")
        .resources;
    assert_eq!(resources.len(), 2);
    for (group, key) in doc.catalog.groups.iter().zip(["dora", "rts1774"]) {
        let act = tumult_core::compliance::act(key).expect("an act");
        let resource = resources
            .iter()
            .find(|r| r.title == act.title)
            .unwrap_or_else(|| panic!("no resource for {key}"));
        assert_eq!(
            resource.uuid,
            Uuid::new_v5(&oscal_catalog::namespace(), format!("act/{key}").as_bytes())
        );
        assert_eq!(group.title, act.title);
        assert_eq!(group.links[0].href, format!("#{}", resource.uuid));
        assert_eq!(prop(&resource.props, None, "type"), Some("regulation"));
        assert_eq!(
            prop(&resource.props, Some(TUMULT_NS), "celex"),
            Some(act.celex)
        );
        let ids: Vec<&str> = resource
            .document_ids
            .iter()
            .map(|d| d.identifier.as_str())
            .collect();
        assert_eq!(ids, [act.eli_uri()]);
        let hrefs: Vec<&str> = resource.rlinks.iter().map(|l| l.href.as_str()).collect();
        assert_eq!(hrefs, [act.eur_lex_eli(), act.text_url()]);
    }
}

#[test]
fn the_oscal_catalog_passes_the_oscal_catalog_schema() {
    let doc = value(&catalog());
    assert_valid(
        &oscal_schema("oscal_catalog_schema.json"),
        &doc,
        "the catalog",
    );
}

#[test]
fn the_catalog_names_its_version_date_and_the_tumult_catalogue() {
    let doc = catalog();
    let metadata = &doc.catalog.metadata;
    assert_eq!(metadata.version, REQUIREMENTS_VERSION);
    assert_eq!(metadata.last_modified, REQUIREMENTS_DATE);
    assert_eq!(metadata.oscal_version, OSCAL_VERSION);
    let remarks = metadata.remarks.as_deref().expect("remarks");
    assert!(remarks.contains(EVIDENCE_DISCLAIMER), "{remarks}");
    let link = &metadata.links[0];
    assert_eq!(link.href, catalogue::file_name());
    assert_eq!(link.rel.as_deref(), Some("alternate"));
    assert_eq!(link.media_type.as_deref(), Some("application/json"));
    assert_eq!(
        oscal_catalog::catalog_file_name(),
        format!("tumult-dora-catalog-{REQUIREMENTS_VERSION}.oscal.json")
    );
    assert_eq!(
        catalogue::file_name(),
        format!("tumult-dora-catalogue-{REQUIREMENTS_VERSION}.json")
    );
}

// ── The OSCAL profiles ───────────────────────────────────────────────────

#[test]
fn the_full_profile_takes_every_row_of_a_full_framework_entity_with_no_flags() {
    let want: Vec<&str> = applicable(&EntityProfile::full()).map(|r| r.id).collect();
    assert_eq!(with_ids(&profile(ProfileKind::Full)), want);
    for left_out in [
        "dora.art26.1",
        "dora.art11.9",
        "dora.art25.3",
        "dora.art16.2",
    ] {
        assert!(!want.contains(&left_out), "{left_out}");
    }
}

#[test]
fn the_core_profile_takes_the_core_rows_of_that_entity() {
    let want: Vec<&str> = applicable(&EntityProfile::full())
        .filter(|r| r.weight >= CORE_WEIGHT_MIN)
        .map(|r| r.id)
        .collect();
    assert_eq!(with_ids(&profile(ProfileKind::Core)), want);
    assert_eq!(
        want,
        [
            "dora.art11.4",
            "dora.art11.6.a",
            "dora.art11.6.sub2",
            "dora.art12.2",
            "dora.art12.6",
            "dora.art12.7",
            "dora.art24.6"
        ]
    );
}

#[test]
fn each_profile_imports_the_catalog_and_names_only_its_controls() {
    let catalog = catalog();
    let known: BTreeSet<&str> = controls(&catalog).iter().map(|c| c.id.as_str()).collect();
    let names: Vec<&str> = ProfileKind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(names, ["core", "full"]);
    for kind in ProfileKind::ALL {
        let doc = profile(kind);
        assert_eq!(doc.profile.imports.len(), 1);
        assert_eq!(
            doc.profile.imports[0].href,
            oscal_catalog::catalog_file_name()
        );
        assert!(doc.profile.merge.as_ref().is_some_and(|m| m.as_is));
        let ids = with_ids(&doc);
        assert!(!ids.is_empty(), "{}", kind.name());
        for id in ids {
            assert!(known.contains(id), "{}: {id}", kind.name());
        }
        let metadata = &doc.profile.metadata;
        assert_eq!(metadata.version, REQUIREMENTS_VERSION);
        assert_eq!(metadata.last_modified, REQUIREMENTS_DATE);
        assert_eq!(metadata.oscal_version, OSCAL_VERSION);
        assert!(metadata.title.contains(kind.name()), "{}", metadata.title);
        assert_eq!(
            kind.file_name(),
            format!(
                "tumult-dora-profile-{}-{REQUIREMENTS_VERSION}.oscal.json",
                kind.name()
            )
        );
    }
}

#[test]
fn each_profile_passes_the_oscal_profile_schema() {
    let schema = oscal_schema("oscal_profile_schema.json");
    for kind in ProfileKind::ALL {
        assert_valid(&schema, &value(&profile(kind)), kind.name());
    }
}

#[test]
fn the_oscal_schemas_refuse_a_document_that_breaks_their_shape() {
    let catalog_schema = oscal_schema("oscal_catalog_schema.json");
    let good = value(&catalog());
    let broken: [Break; 4] = [
        ("a control id that is no token", |d| {
            d["catalog"]["groups"][1]["controls"][0]["id"] = json!("RTS Art. 25");
        }),
        ("a uuid of version 1", |d| {
            d["catalog"]["uuid"] = json!("6ba7b810-9dad-11d1-80b4-00c04fd430c8");
        }),
        ("a group with both groups and controls", |d| {
            let controls = d["catalog"]["groups"][1]["controls"].clone();
            d["catalog"]["groups"][0]["controls"] = controls;
        }),
        ("a date with no time zone", |d| {
            d["catalog"]["metadata"]["last-modified"] = json!("2026-12-05T00:00:00");
        }),
    ];
    for (what, breaks) in broken {
        let mut doc = good.clone();
        breaks(&mut doc);
        assert!(
            !problems(&catalog_schema, &doc).is_empty(),
            "{what} must be refused"
        );
    }
    let profile_schema = oscal_schema("oscal_profile_schema.json");
    let mut doc = value(&profile(ProfileKind::Full));
    doc["profile"]["imports"] = json!([]);
    assert!(
        !problems(&profile_schema, &doc).is_empty(),
        "a profile with no import"
    );
}

// ── Ids, round trips and kept files ──────────────────────────────────────

/// The uuid of each OSCAL document, and the compact JSON of the document
/// with the nil uuid in its place.
fn uuids() -> Vec<(Uuid, Vec<u8>)> {
    let mut out = Vec::new();
    let mut doc = catalog();
    let uuid = doc.catalog.uuid;
    doc.catalog.uuid = Uuid::nil();
    out.push((uuid, serde_json::to_vec(&doc).expect("JSON")));
    for kind in ProfileKind::ALL {
        let mut doc = profile(kind);
        let uuid = doc.profile.uuid;
        doc.profile.uuid = Uuid::nil();
        out.push((uuid, serde_json::to_vec(&doc).expect("JSON")));
    }
    out
}

#[test]
fn the_uuid_of_a_document_is_v5_of_its_own_body_in_the_tumult_namespace() {
    let namespace = oscal_catalog::namespace();
    assert_eq!(
        namespace,
        Uuid::new_v5(&Uuid::NAMESPACE_URL, b"https://tumult.rs/ns/oscal")
    );
    assert_eq!(
        namespace.to_string(),
        "1c02a515-c442-536d-a069-551df0a97426"
    );
    let mut seen = BTreeSet::new();
    for (uuid, body) in uuids() {
        assert_eq!(uuid.get_version_num(), 5);
        assert_eq!(uuid, Uuid::new_v5(&namespace, &body));
        assert!(seen.insert(uuid), "each document has its own uuid");
    }
}

#[test]
fn two_builds_give_the_same_bytes_and_the_same_uuids() {
    let text = || {
        let mut out = vec![serde_json::to_string(&tumult_catalogue()).expect("JSON")];
        out.push(serde_json::to_string(&catalog()).expect("JSON"));
        for kind in ProfileKind::ALL {
            out.push(serde_json::to_string(&profile(kind)).expect("JSON"));
        }
        out
    };
    assert_eq!(text(), text());
    let first: Vec<Uuid> = uuids().into_iter().map(|(u, _)| u).collect();
    let second: Vec<Uuid> = uuids().into_iter().map(|(u, _)| u).collect();
    assert_eq!(first, second);
}

fn assert_reads_back<T>(doc: &T, what: &str)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let text = serde_json::to_string_pretty(doc).expect("JSON");
    let read: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(&read, doc, "{what}");
    assert_eq!(
        serde_json::to_string_pretty(&read).expect("JSON"),
        text,
        "{what}"
    );
}

#[test]
fn each_document_reads_back_into_its_types_as_it_was_written() {
    assert_reads_back(&tumult_catalogue(), "the catalogue");
    assert_reads_back(&catalog(), "the catalog");
    for kind in ProfileKind::ALL {
        assert_reads_back(&profile(kind), kind.name());
    }
}

#[test]
fn a_field_the_types_do_not_hold_is_refused_on_read() {
    let mut doc = value(&catalog());
    doc["catalog"]["groups"][0]["props"] = json!([{"name": "label", "value": "x"}]);
    assert!(serde_json::from_value::<CatalogDocument>(doc).is_err());
    let mut doc = value(&tumult_catalogue());
    doc["requirements"][0]["verdict"] = json!("met");
    assert!(serde_json::from_value::<Catalogue>(doc).is_err());
}

fn pretty(doc: &impl Serialize) -> String {
    format!("{}\n", serde_json::to_string_pretty(doc).expect("JSON"))
}

#[test]
fn the_documents_are_the_files_kept_with_the_tests() {
    let golden = manifest_dir().join("tests/golden");
    assert_kept(
        &golden.join("dora-catalogue.json"),
        &pretty(&tumult_catalogue()),
    );
    assert_kept(&golden.join("dora-catalog.oscal.json"), &pretty(&catalog()));
    for kind in ProfileKind::ALL {
        let name = format!("dora-profile-{}.oscal.json", kind.name());
        assert_kept(&golden.join(name), &pretty(&profile(kind)));
    }
}

// ── Rules of the OSCAL metaschema that the JSON schemas do not hold ──────

/// Every part under these parts, depth first, with the name of its parent
/// part (`None` at the top).
fn all_parts<'a>(
    parts: &'a [Part],
    parent: Option<&'a str>,
    out: &mut Vec<(Option<&'a str>, &'a Part)>,
) {
    for part in parts {
        out.push((parent, part));
        all_parts(&part.parts, Some(part.name.as_str()), out);
    }
}

#[test]
fn the_catalog_keeps_the_rules_of_the_oscal_metaschema() {
    let doc = catalog();
    let mut ids = BTreeSet::new();
    let mut parts = Vec::new();
    for group in groups(&doc) {
        assert!(ids.insert(group.id.clone()), "{}", group.id);
        assert!(
            group.groups.is_empty() || group.controls.is_empty(),
            "{}: groups or controls, not both",
            group.id
        );
        for part in &group.parts {
            assert!(["overview", "instruction"].contains(&part.name.as_str()));
        }
        all_parts(&group.parts, None, &mut parts);
    }
    for control in controls(&doc) {
        assert!(ids.insert(control.id.clone()), "{}", control.id);
        for p in control.props.iter().filter(|p| p.ns.is_none()) {
            assert!(
                ["label", "sort-id", "alt-identifier", "status"].contains(&p.name.as_str()),
                "{}: prop {}",
                control.id,
                p.name
            );
        }
        for part in &control.parts {
            assert!(
                [
                    "overview",
                    "statement",
                    "guidance",
                    "assessment-method",
                    "assessment-objective"
                ]
                .contains(&part.name.as_str()),
                "{}: part {}",
                control.id,
                part.name
            );
        }
        all_parts(&control.parts, None, &mut parts);
    }
    for (parent, part) in parts {
        if let Some(id) = &part.id {
            assert!(ids.insert(id.clone()), "{id} is not unique");
        }
        if parent == Some("statement") {
            assert!(["item", "assessment-objective"].contains(&part.name.as_str()));
        }
        for p in part.props.iter().filter(|p| p.ns.is_none()) {
            assert!(["label", "sort-id", "alt-identifier"].contains(&p.name.as_str()));
        }
        if part.name == "assessment-method" {
            let method = prop(&part.props, Some(RMF_NS), "method");
            assert!(
                matches!(method, Some("TEST" | "EXAMINE" | "INTERVIEW")),
                "{:?}: {method:?}",
                part.id
            );
        }
    }
    let resources = &doc
        .catalog
        .back_matter
        .as_ref()
        .expect("back matter")
        .resources;
    for group in groups(&doc) {
        for link in group.links.iter().filter(|l| l.href.starts_with('#')) {
            let uuid = &link.href[1..];
            assert!(
                resources.iter().any(|r| r.uuid.to_string() == uuid),
                "{}: {}",
                group.id,
                link.href
            );
        }
    }
}

#[test]
fn no_export_names_a_person() {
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
    let mut docs = vec![value(&tumult_catalogue()), value(&catalog())];
    docs.extend(ProfileKind::ALL.map(|k| value(&profile(k))));
    for doc in docs {
        let mut found = BTreeSet::new();
        keys(&doc, &mut found);
        for personal in [
            "parties",
            "responsible-parties",
            "responsible-roles",
            "email-addresses",
            "signed_by",
            "entered_by",
            "reviewed_by",
        ] {
            assert!(!found.contains(personal), "{personal}");
        }
    }
}
