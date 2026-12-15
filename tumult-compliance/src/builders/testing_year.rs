//! The R6 testing year report: one critical or important function in one
//! calendar year, for the management body (DORA Art. 13(5), RTS 2024/1774
//! Art. 25). It gives the tests of the year by kind, each active SLO of
//! the function with the tests of the year that named it, the registry
//! rows that hold no evidence of the year, the findings and the re-tests
//! after them. It holds numbers and the ids behind them, and no verdict.

use tumult_core::compliance::EVIDENCE_DISCLAIMER;
use tumult_core::slo::NO_ADVICE;
use tumult_lake::Reader;

use super::{base_meta, House};
use crate::dora::coverage::{CellState, Matrix};
use crate::dora::loader::{self, Loaded, Request};
use crate::dora::model::{Evidence, Slo, Source};
use crate::dora::slo::percent;
use crate::dora::year::{function_year, keep_year, FunctionYear, Gap, Year};
use crate::html::fmt_date;
use crate::model::{Block, Cell, ReportDoc, TemplateKind};

/// The function and the year of a testing year report.
#[derive(Debug, Clone, Copy)]
pub struct TestingYearRequest<'a> {
    /// The id of the function in the register.
    pub function: &'a str,
    pub year: Year,
}

/// The legal entity in words.
fn entity(loaded: &Loaded) -> String {
    if loaded.entity.lei.is_empty() {
        return "no registered legal entity".into();
    }
    format!("{} (LEI {})", loaded.entity.name, loaded.entity.lei)
}

/// What the report covers and what it does not say.
fn scope(year: &FunctionYear<'_>, loaded: &Loaded, request: &TestingYearRequest<'_>) -> Block {
    let (from, to) = request.year.days();
    let function = year.function;
    Block::Paragraph(format!(
        "This report lists the tests of {} ({}), a {} function of {}, from {from} to {to}, \
         UTC: the runs and the verified manual records the DORA score binds to the function, \
         as GET /api/dora?year={} scores them. It is an annex for the yearly report to the \
         management body (DORA Art. 13(5), RTS 2024/1774 Art. 25). It gives numbers and the \
         ids behind them. It is not a compliance verdict.",
        function.name,
        function.id,
        function.tier.as_str(),
        entity(loaded),
        request.year.number(),
    ))
}

fn kpis(year: &FunctionYear<'_>) -> Block {
    let card = |label: &str, n: usize| (label.to_string(), n.to_string(), None);
    Block::Kpis(vec![
        card("Tests", year.test_count()),
        card("Rows without evidence", year.gaps.len()),
        card("Findings opened", year.findings.len()),
        card("Findings closed", year.closed()),
        card("Re-tests", year.retests),
    ])
}

/// A table, or the sentence `none` says when it has no row.
fn table_or(
    none: &str,
    headers: &[&str],
    rows: Vec<Vec<Cell>>,
    numeric_cols: Vec<usize>,
    widths: Vec<f64>,
) -> Block {
    if rows.is_empty() {
        return Block::Paragraph(none.into());
    }
    Block::Table {
        headers: headers.iter().map(|h| (*h).to_string()).collect(),
        rows,
        numeric_cols,
        widths: Some(widths),
    }
}

fn by_kind(year: &FunctionYear<'_>, number: i32) -> Block {
    let rows = year
        .kinds
        .iter()
        .map(|k| {
            vec![
                Cell::text(k.kind.clone()),
                Cell::text(k.runs.to_string()),
                Cell::text(k.records.to_string()),
                Cell::text((k.runs + k.records).to_string()),
            ]
        })
        .collect();
    table_or(
        &format!("No test of the function is on record in {number}."),
        &["Kind", "Runs", "Manual records", "Total"],
        rows,
        vec![1, 2, 3],
        vec![1.5, 1.0, 1.0, 1.0],
    )
}

/// Where a test comes from, in words.
fn source(evidence: &Evidence) -> &'static str {
    match evidence.source {
        Source::Run => "run",
        Source::Manual => "manual record",
    }
}

fn tests(year: &FunctionYear<'_>, number: i32) -> Block {
    let rows = year
        .tests
        .iter()
        .map(|e| {
            vec![
                Cell::text(fmt_date(e.at_ns)),
                Cell::text(e.experiment.clone()),
                Cell::text(e.kind.clone().unwrap_or_default()),
                Cell::text(source(e)),
                Cell::text(e.id.clone()),
            ]
        })
        .collect();
    table_or(
        &format!("No test of the function is on record in {number}."),
        &["Date", "Test", "Kind", "Source", "Id"],
        rows,
        vec![],
        vec![1.0, 2.2, 0.8, 1.1, 2.0],
    )
}

/// Said when no SLO is shown: none serves the function, or none counted
/// an event in its window.
const NO_SLO: &str = "No active SLO serves the function, or none counted an event in its \
     window, so there is nothing to show.";

/// A share of an SLO window that holds no valid event.
const NO_EVENT: &str = "no valid event in the window";

/// The section on the active SLOs that serve the function: for each, its
/// attainment, budget left and test advice as of the report, and the
/// tests of the year that named it.
fn slos(matrix: &Matrix<'_>, year: &FunctionYear<'_>, number: i32) -> Vec<Block> {
    let as_of = fmt_date(matrix.ctx.inputs.as_of_ns);
    let mut blocks = vec![Block::Paragraph(format!(
        "Each active SLO that serves the function, read over its own window as of {as_of}: \
         the share of good events, the error budget left and the test advice. Under each SLO \
         are the tests of the year that named it, with the band of the test advice when the \
         test started and the share of the error budget the test burned. The band says why \
         the test ran then, and the budget burned says what it cost."
    ))];
    let serving = matrix.ctx.serving(&year.function.id).unwrap_or_default();
    if serving.is_empty() {
        blocks.push(Block::Paragraph(NO_SLO.into()));
        return blocks;
    }
    for slo in serving {
        blocks.push(Block::H3(format!("{} ({})", slo.name, slo.id)));
        blocks.push(Block::KeyValues(standing(slo)));
        blocks.push(slo_tests(year, slo, number));
    }
    blocks
}

/// The attainment, the budget left and the test advice of an SLO.
fn standing(slo: &Slo) -> Vec<(String, Cell)> {
    let share = |value: Option<f64>| Cell::text(value.map_or_else(|| NO_EVENT.into(), percent));
    let (band, why) = match &slo.advice {
        Some(advice) => (advice.band.as_str(), advice.reason.clone()),
        None => ("none", NO_ADVICE.to_string()),
    };
    vec![
        ("Attainment".into(), share(slo.attainment)),
        ("Budget left".into(), share(slo.remaining)),
        ("Test advice".into(), Cell::text(band)),
        ("Why".into(), Cell::text(why)),
    ]
}

/// The tests of the year that named `slo`, each with the band of the test
/// advice when it started and the share of the error budget it burned.
fn slo_tests(year: &FunctionYear<'_>, slo: &Slo, number: i32) -> Block {
    let rows = year
        .tests
        .iter()
        .filter_map(|e| {
            let cost = e.slos.iter().find(|cost| cost.slo_id == slo.id)?;
            Some(vec![
                Cell::text(fmt_date(e.at_ns)),
                Cell::text(e.experiment.clone()),
                Cell::text(e.id.clone()),
                Cell::text(cost.band_at_start.as_deref().unwrap_or("not kept")),
                Cell::text(
                    cost.budget_burned
                        .map_or_else(|| "not read".into(), percent),
                ),
            ])
        })
        .collect();
    table_or(
        &format!("No test of the function in {number} named this SLO."),
        &["Date", "Test", "Id", "Band at start", "Budget burned"],
        rows,
        vec![4],
        vec![1.0, 2.0, 1.6, 1.0, 1.0],
    )
}

/// The state of a row without evidence, in words.
fn gap_state(gap: &Gap) -> &'static str {
    match gap.state {
        CellState::Unknown => "unknown",
        CellState::NoEvents => "no events",
        CellState::Scored => "no evidence",
    }
}

fn gaps(year: &FunctionYear<'_>) -> Vec<Block> {
    let rows = year
        .gaps
        .iter()
        .map(|gap| {
            vec![
                Cell::text(gap.req.cite),
                Cell::text(gap.req.title),
                Cell::text(gap_state(gap)),
            ]
        })
        .collect();
    vec![
        Block::Paragraph(
            "Each row of the DORA requirement registry that binds the function and holds no \
             run or record of the year. A row is unknown when the feed it reads is not \
             connected."
                .into(),
        ),
        table_or(
            "Every row that binds the function holds evidence of the year.",
            &["Row", "Requirement", "State"],
            rows,
            vec![],
            vec![1.2, 3.6, 1.0],
        ),
    ]
}

fn findings(year: &FunctionYear<'_>, number: i32) -> Vec<Block> {
    let rows = year
        .findings
        .iter()
        .map(|f| {
            vec![
                Cell::text(f.evidence.experiment.clone()),
                Cell::text(f.evidence.kind.clone().unwrap_or_default()),
                Cell::text(fmt_date(f.evidence.at_ns)),
                Cell::text(f.retests.to_string()),
                Cell::text(f.closed_at_ns.map_or_else(|| "none".into(), fmt_date)),
            ]
        })
        .collect();
    vec![
        Block::Paragraph(
            "A finding is a test of the year that did not pass. A re-test is a later test of \
             the same experiment in the year. The first later passing test closes the finding."
                .into(),
        ),
        table_or(
            &format!("No test of the function in {number} is a finding."),
            &["Test", "Kind", "Date", "Re-tests", "Closed on"],
            rows,
            vec![3],
            vec![2.2, 0.8, 1.0, 0.8, 1.0],
        ),
    ]
}

/// Build the R6 testing year report of `request.function` in
/// `request.year`, scored as `GET /api/dora?year=` scores it, as of
/// `generated_at_ns`. `Ok(None)` when the register has no such critical or
/// important function in `envs` (empty = every environment).
///
/// # Errors
/// Returns the store error string when the lake cannot be read.
pub fn build_testing_year(
    reader: &Reader,
    house: &House<'_>,
    request: &TestingYearRequest<'_>,
    generated_at_ns: i64,
    envs: &[String],
) -> Result<Option<ReportDoc>, String> {
    let as_of_ns = request.year.as_of(generated_at_ns);
    let load = Request {
        envs,
        lei: None,
        profile: None,
        as_of_ns,
        workloads: house.workloads,
        proof_days: house.proof_days,
    };
    let mut loaded = loader::load(reader, load, house.params).map_err(|e| e.to_string())?;
    keep_year(&mut loaded, request.year);
    let Some(index) = loaded.inputs.functions.iter().position(|f| {
        f.id == request.function && f.registered && f.tier.is_critical_or_important()
    }) else {
        return Ok(None);
    };
    let matrix = Matrix::build(&loaded.inputs, house.params);
    let year = function_year(&matrix, index);
    let number = request.year.number();

    let mut meta = base_meta(
        TemplateKind::TestingYear,
        format!("Testing year {number}: {}", year.function.name),
        generated_at_ns,
        as_of_ns,
        &format!("R6|{}|{number}|{generated_at_ns}", request.function),
    );
    meta.period = Some((request.year.from_ns(), request.year.to_ns()));
    meta.subject = vec![
        (
            "Function".into(),
            format!("{} ({})", year.function.name, year.function.id),
        ),
        ("Year".into(), number.to_string()),
    ];

    let mut blocks = vec![
        Block::H1(format!("Testing year {number}")),
        scope(&year, &loaded, request),
        kpis(&year),
        Block::H2("Tests by kind".into()),
        by_kind(&year, number),
        Block::H2("Tests".into()),
        tests(&year, number),
        Block::H2("Service level objectives".into()),
    ];
    blocks.extend(slos(&matrix, &year, number));
    blocks.push(Block::H2("Rows without evidence".into()));
    blocks.extend(gaps(&year));
    blocks.push(Block::H2("Findings".into()));
    blocks.extend(findings(&year, number));
    blocks.push(Block::Footnote(EVIDENCE_DISCLAIMER.into()));
    Ok(Some(ReportDoc { meta, blocks }))
}
