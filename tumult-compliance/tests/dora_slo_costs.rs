//! The DORA testing rows cite what a test cost an SLO: each run that named
//! an active SLO carries the SLO, the test advice band the SLO had when the
//! run started and the share of the error budget the run burned. The
//! evidence says why the test ran then and what it cost.
//!
//! The lake holds the register of one full-framework entity with one
//! critical function, `cif-0001`, that the service `ledger` supports. It
//! holds three SLOs of `ledger`: one active, one draft and one retired
//! before the as-of time. It holds four runs of `ledger`, stored as their
//! journals, that name some of them. Each test loads the lake the way
//! `GET /api/dora/{article}` loads it, on 2026-06-30 at noon UTC.

use serde_json::Value;
use tumult_compliance::dora::coverage::Matrix;
use tumult_compliance::dora::loader::{self, Loaded, Request};
use tumult_compliance::dora::model::{days_from_civil, Evidence, SloCost};
use tumult_compliance::dora::oscal_results::assessment_results;
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::report;
use tumult_core::slo::{test_advice, SloDefinition, SloImpact, TestPolicy};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};
use tumult_lake::{IctFunction, IctFunctionService, IctLegalEntity, IctRegister, SloStatus, Store};

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
const LEI: &str = "529900T8BM49AURSDO55";
/// The SLO a run may cite: active since a year before the as-of time.
const ACTIVE: &str = "ledger-availability";
/// An SLO saved as a draft: not approved, so never cited.
const DRAFT: &str = "ledger-latency";
/// An SLO active until 2026-06-20 and retired then.
const RETIRED: &str = "ledger-old";

/// The first nanosecond of a day, UTC.
fn day(year: i64, month: i64, day: i64) -> i64 {
    days_from_civil(year, month, day) * DAY
}

/// The time the lake is scored at: 2026-06-30 12:00 UTC.
fn as_of() -> i64 {
    day(2026, 6, 30) + 12 * 3600 * S
}

/// An SLO of `ledger` that aims at 99 % of good answers over 28 days.
fn definition(id: &str, name: &str) -> SloDefinition {
    let yaml = format!(
        "id: {id}\nname: {name}\nservice: ledger\n\
         sli:\n  kind: availability\n  source: spans\n  good:\n    http_status_below: 500\n\
         objective:\n  target: 0.99\n  window_days: 28\n"
    );
    SloDefinition::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

/// What a run did to the SLO `slo`: the band its advice gave at the start
/// of the run, read from `budget_left`, and the share of the budget the
/// run burned. No band when `budget_left` is `None`.
fn impact(slo: &str, budget_left: Option<f64>, burned: Option<f64>) -> SloImpact {
    SloImpact {
        slo_id: slo.into(),
        objectives: vec!["answers".into()],
        target: 0.99,
        window_days: 28,
        probes: vec![],
        valid_events: 100,
        bad_events: 4,
        burn_rate: Some(4.0),
        budget_burned: burned,
        downtime_seen_s: Some(0.0),
        recovered: None,
        rts: None,
        advice_at_start: budget_left.map(|left| test_advice(left, 0.5, &TestPolicy::default())),
    }
}

/// A passed run of `kind` against `ledger` in `prod` at `at_ns`, with what
/// it did to the SLOs it named.
fn run(id: &str, kind: TestKind, at_ns: i64, impacts: Vec<SloImpact>) -> (Journal, Experiment) {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, ExperimentStatus::Completed);
    journal.kind = kind;
    journal.experiment_title = format!("ledger {id}");
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = at_ns + 60 * S;
    journal.slo_impacts = impacts;
    let definition = Experiment {
        title: journal.experiment_title.clone(),
        target: Some(ExperimentTarget {
            system: "ledger".into(),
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

/// The runs of the lake. `r-care` named the active SLO in the care band
/// and burned 4 % of its budget. `r-plain` named no SLO. `r-draft` named
/// the draft. `r-two` named the retired SLO and the active one, and could
/// not read the budget of the active one at its start.
fn runs() -> Vec<(Journal, Experiment)> {
    vec![
        run(
            "r-care",
            TestKind::Chaos,
            day(2026, 6, 10),
            vec![impact(ACTIVE, Some(0.4), Some(0.04))],
        ),
        run("r-plain", TestKind::Chaos, day(2026, 6, 12), vec![]),
        run(
            "r-draft",
            TestKind::Chaos,
            day(2026, 6, 14),
            vec![impact(DRAFT, Some(0.8), Some(0.01))],
        ),
        run(
            "r-two",
            TestKind::Dr,
            day(2026, 6, 16),
            vec![
                impact(RETIRED, Some(0.0), Some(0.2)),
                impact(ACTIVE, None, None),
            ],
        ),
    ]
}

/// One full-framework entity with one critical function that `ledger`
/// supports.
fn register() -> IctRegister {
    IctRegister {
        legal_entities: vec![IctLegalEntity {
            lei: LEI.into(),
            name: "Demo Bank".into(),
            profile: "full".into(),
            ..IctLegalEntity::default()
        }],
        functions: vec![IctFunction {
            function_id: "cif-0001".into(),
            lei: LEI.into(),
            name: "Ledger".into(),
            licensed_activity: "payment services".into(),
            tier: "critical".into(),
            active: true,
            ..IctFunction::default()
        }],
        services: vec![IctFunctionService {
            function_id: "cif-0001".into(),
            kind: "service".into(),
            pattern: "ledger".into(),
        }],
    }
}

/// A lake in a temp dir with the register, the SLOs and the runs.
struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
    params: HouseParams,
}

impl Lake {
    /// The lake, with the runs as `runs` gives them.
    fn with(runs: Vec<(Journal, Experiment)>) -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        {
            let writer = store.writer().expect("a writer");
            writer
                .sync_ict_register(&register(), day(2025, 1, 1))
                .expect("the register is stored");
            let year_ago = as_of() - 365 * DAY;
            let save = |id: &str, name: &str, status: SloStatus, at_ns: i64| {
                writer
                    .save_slo(&definition(id, name), status, "ops", at_ns)
                    .expect("the SLO is kept");
            };
            save(ACTIVE, "Ledger answers", SloStatus::Active, year_ago);
            save(DRAFT, "Ledger is fast", SloStatus::Draft, year_ago);
            save(RETIRED, "Ledger old target", SloStatus::Active, year_ago);
            save(
                RETIRED,
                "Ledger old target",
                SloStatus::Retired,
                day(2026, 6, 20),
            );
            for (journal, definition) in runs {
                assert!(writer.ingest_journal(&journal, Some(&definition)).unwrap());
            }
        }
        Self {
            _dir: dir,
            store,
            params: HouseParams::default(),
        }
    }

    fn new() -> Self {
        Self::with(runs())
    }

    fn loaded_at(&self, as_of_ns: i64) -> Loaded {
        let reader = self.store.read_only().expect("a reader");
        let request = Request {
            envs: &[],
            lei: Some(LEI),
            profile: None,
            as_of_ns,
            workloads: &[],
            proof_days: false,
        };
        loader::load(&reader, request, &self.params).expect("the lake loads")
    }

    fn loaded(&self) -> Loaded {
        self.loaded_at(as_of())
    }

    /// The article view of `article`, as `GET /api/dora/{article}` serves it.
    fn article(&self, article: &str) -> Value {
        let loaded = self.loaded();
        let matrix = Matrix::build(&loaded.inputs, &self.params);
        report::article(&loaded, &matrix, article, None).expect("the article view")
    }
}

/// The run `id` of the loaded evidence.
fn evidence<'a>(loaded: &'a Loaded, id: &str) -> &'a Evidence {
    loaded
        .inputs
        .evidence
        .iter()
        .find(|e| e.id == id)
        .unwrap_or_else(|| panic!("no run {id}"))
}

fn cost(slo: &str, name: &str, band: Option<&str>, burned: Option<f64>) -> SloCost {
    SloCost {
        slo_id: slo.into(),
        name: name.into(),
        band_at_start: band.map(str::to_string),
        budget_burned: burned,
    }
}

/// The evidence row of the run `run` in the row `row` for `cif-0001`.
fn evidence_row<'a>(article: &'a Value, row: &str, run: &str) -> &'a Value {
    let requirement = article["requirements"]
        .as_array()
        .expect("requirements")
        .iter()
        .find(|r| r["id"] == row)
        .unwrap_or_else(|| panic!("no row {row}"));
    let cell = requirement["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|c| c["entity_id"] == "cif-0001")
        .expect("the cell of cif-0001");
    cell["evidence"]
        .as_array()
        .expect("the evidence of the cell")
        .iter()
        .find(|e| e["evidence_id"] == run)
        .unwrap_or_else(|| panic!("no run {run} in {row}"))
}

#[test]
fn a_run_that_named_an_active_slo_carries_its_band_at_start_and_the_budget_it_burned() {
    let lake = Lake::new();

    let loaded = lake.loaded();

    assert_eq!(
        evidence(&loaded, "r-care").slos,
        [cost(ACTIVE, "Ledger answers", Some("care"), Some(0.04))]
    );
    assert_eq!(
        evidence(&loaded, "r-two").slos,
        [cost(ACTIVE, "Ledger answers", None, None)],
        "a band the run could not read stays empty"
    );
    assert!(evidence(&loaded, "r-plain").slos.is_empty());
}

#[test]
fn a_draft_or_a_retired_slo_that_a_run_named_is_not_cited() {
    let lake = Lake::new();

    let loaded = lake.loaded();

    assert!(evidence(&loaded, "r-draft").slos.is_empty());
    let named: Vec<&str> = evidence(&loaded, "r-two")
        .slos
        .iter()
        .map(|cost| cost.slo_id.as_str())
        .collect();
    assert_eq!(named, [ACTIVE]);
}

#[test]
fn a_view_of_a_past_day_cites_the_slo_that_was_active_then() {
    let lake = Lake::new();

    let loaded = lake.loaded_at(day(2026, 6, 18));

    assert_eq!(
        evidence(&loaded, "r-two").slos,
        [
            cost(RETIRED, "Ledger old target", Some("freeze"), Some(0.2)),
            cost(ACTIVE, "Ledger answers", None, None),
        ]
    );
}

#[test]
fn the_art_24_and_25_rows_cite_the_slo_a_run_named_in_the_article_view() {
    let lake = Lake::new();

    for (article, row) in [("24", "dora.art24.6"), ("25", "dora.art25.1")] {
        let view = lake.article(article);

        let cited = &evidence_row(&view, row, "r-care")["slos"];
        assert_eq!(
            cited,
            &serde_json::json!([{
                "slo_id": ACTIVE,
                "name": "Ledger answers",
                "band_at_start": "care",
                "budget_burned": 0.04,
            }]),
            "{row}"
        );
        let unread = &evidence_row(&view, row, "r-two")["slos"][0];
        assert!(unread["band_at_start"].is_null(), "{row}: {unread}");
        assert!(unread["budget_burned"].is_null(), "{row}: {unread}");
    }
}

#[test]
fn a_run_that_named_no_active_slo_is_cited_as_before() {
    let lake = Lake::new();

    let view = lake.article("24");

    for run in ["r-plain", "r-draft"] {
        let row = evidence_row(&view, "dora.art24.6", run);
        assert!(row.get("slos").is_none(), "{run}: {row}");
    }
}

#[test]
fn a_row_outside_art_24_and_25_does_not_cite_the_slo_a_run_named() {
    let lake = Lake::new();

    let view = lake.article("11");

    let row = evidence_row(&view, "dora.art11.4", "r-care");
    assert!(row.get("slos").is_none(), "{row}");
}

#[test]
fn the_slo_a_run_named_does_not_change_the_status_of_a_testing_row() {
    let cited = Lake::new();
    let plain = Lake::with(
        runs()
            .into_iter()
            .map(|(mut journal, definition)| {
                journal.slo_impacts.clear();
                (journal, definition)
            })
            .collect(),
    );

    for article in ["24", "25"] {
        let (cited, plain) = (cited.article(article), plain.article(article));
        let rows = |view: &Value| -> Vec<(Value, Value, Value)> {
            view["requirements"]
                .as_array()
                .expect("requirements")
                .iter()
                .map(|r| (r["id"].clone(), r["status"].clone(), r["coverage"].clone()))
                .collect()
        };
        assert_eq!(rows(&cited), rows(&plain), "Art. {article}");
    }
}

/// A run that one person asked for and approved is told as such, and never
/// as one that another person looked at.
#[test]
fn a_run_approved_by_the_person_who_asked_for_it_says_so_in_every_row() {
    let by = |requested_by: &str, approved_by: Option<&str>| {
        Some(tumult_core::types::RunPeople {
            requested_by: Some(requested_by.into()),
            approved_by: approved_by.map(str::to_string),
            ..tumult_core::types::RunPeople::default()
        })
    };
    let mut runs = runs();
    runs[0].0.people = by("olga", Some("olga"));
    runs[1].0.people = by("olga", Some("root"));
    runs[2].0.people = by("olga", None);
    let lake = Lake::with(runs);

    let view = lake.article("24");

    let told = |run: &str| evidence_row(&view, "dora.art24.6", run)["approval"].clone();
    assert_eq!(told("r-care"), "approved by the person who asked for it");
    for run in ["r-plain", "r-draft", "r-two"] {
        assert_eq!(told(run), Value::Null, "{run}");
    }
}

/// The words for a run that an admin started by break-glass.
const BROKEN_GLASS: &str = "an admin let it start without an approval (break-glass)";

/// A run that an admin started by break-glass had no approval. A row that
/// said nothing would claim that another person approved it.
#[test]
fn a_run_started_by_break_glass_says_so_in_the_view_and_in_the_oscal_results() {
    let mut runs = runs();
    for (journal, _) in &mut runs {
        journal.people = Some(tumult_core::types::RunPeople {
            requested_by: Some("olga".into()),
            break_glass_by: Some("root".into()),
            ..tumult_core::types::RunPeople::default()
        });
    }
    let lake = Lake::with(runs);

    let view = lake.article("24");
    let loaded = lake.loaded_at(as_of());
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let results = assessment_results(&loaded, &matrix, None, None).expect("the results");

    let row = evidence_row(&view, "dora.art24.6", "r-plain");
    assert_eq!(row["approval"], BROKEN_GLASS);
    let results = serde_json::to_string(&results).expect("JSON");
    let said = format!("Its approval: {BROKEN_GLASS}.");
    assert!(results.contains(&said), "{results}");
}

/// A run of an allowed test needed no approval. Its row and the OSCAL results
/// say who allowed the test, where and when.
#[test]
fn a_run_of_an_allowed_test_says_why_nobody_approved_it() {
    let lake = Lake::new();
    let writer = lake.store.writer().unwrap();
    let why = "root allowed this test in dev, on 2026-12-25";
    for (n, evidence) in ["r-care", "r-plain", "r-draft", "r-two"].iter().enumerate() {
        let run = tumult_lake::NewRun {
            id: format!("run-{n}"),
            registry_id: "reg-1".into(),
            params_json: None,
            queued_at_ns: 1,
            actor: Some("olga".into()),
        };
        writer
            .insert_allowed_run(&run, None, None, Some(why))
            .unwrap();
        writer
            .execute(
                "UPDATE runs SET experiment_id = ? WHERE id = ?",
                [(*evidence).to_string(), run.id],
            )
            .unwrap();
    }
    drop(writer);

    let view = lake.article("24");
    let loaded = lake.loaded_at(as_of());
    let matrix = Matrix::build(&loaded.inputs, &lake.params);
    let results = assessment_results(&loaded, &matrix, None, None).expect("the results");

    let said = format!("started without an approval: {why}");
    let row = evidence_row(&view, "dora.art24.6", "r-plain");
    assert_eq!(row["approval"], said);
    let results = serde_json::to_string(&results).expect("JSON");
    assert!(
        results.contains(&format!("Its approval: {said}.")),
        "{results}"
    );
}

/// Runs of a version that kept no names with the evidence: the requests and
/// the decisions of the daemon still tell who it was, or that it is not
/// known. A run that needed no approval says nothing.
#[test]
fn an_older_run_says_what_its_approval_request_says_of_the_approver() {
    use tumult_lake::approvals::{ApprovalDecision, ApprovalRequest};
    let lake = Lake::new();
    let writer = lake.store.writer().unwrap();
    for (run, asked_by, approver) in [
        ("r-care", "synthetic", "anonymous"),
        ("r-plain", "synthetic", "root"),
        ("r-draft", "olga", "root"),
    ] {
        writer
            .insert_run(&tumult_lake::NewRun {
                id: format!("run-{run}"),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .unwrap();
        writer
            .execute(
                "UPDATE runs SET experiment_id = ? WHERE id = ?",
                [run.to_string(), format!("run-{run}")],
            )
            .unwrap();
        writer
            .insert_approval_request(&ApprovalRequest {
                run_id: format!("run-{run}"),
                tier: "T1".into(),
                pin_hash: "pin".into(),
                env: "dev".into(),
                target: None,
                quorum_required: 1,
                requested_by: asked_by.into(),
                requested_at_ns: 1,
                expires_at_ns: 9,
                tools: None,
            })
            .unwrap();
        writer
            .insert_approval_decision(&ApprovalDecision {
                run_id: format!("run-{run}"),
                approver: approver.into(),
                decision: "approved".into(),
                note: None,
                decided_at_ns: 2,
                outside_production: true,
            })
            .unwrap();
    }
    drop(writer);

    let view = lake.article("24");

    let told = |run: &str| evidence_row(&view, "dora.art24.6", run)["approval"].clone();
    assert_eq!(told("r-care"), "approved by the person who asked for it");
    assert_eq!(
        told("r-plain"),
        "not known whether another person approved it"
    );
    assert_eq!(told("r-draft"), Value::Null);
    assert_eq!(told("r-two"), Value::Null);

    // An admin broke the glass: no approval started it.
    lake.store
        .writer()
        .unwrap()
        .execute(
            "UPDATE approval_requests SET break_glass = TRUE WHERE run_id = ?",
            ["run-r-plain"],
        )
        .unwrap();
    let view = lake.article("24");
    let glass = &evidence_row(&view, "dora.art24.6", "r-plain")["approval"];
    assert_eq!(glass, BROKEN_GLASS);
}
