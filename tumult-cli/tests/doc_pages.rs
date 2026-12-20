//! The guides say what the binary does. Each test reads a page of `docs/`
//! and checks one thing it says against the real `tumult` binary, run in a
//! temp dir with a home and a lake of its own.
#![cfg(unix)]

mod lab;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Output;

use lab::{experiment, leave_marker, step, Lab};
use tumult_core::types::ExperimentStatus;
use tumult_ingest::{IngestError, ManualImporter};
use tumult_lake::{AnalyticsStore, Store};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn page(name: &str) -> String {
    let path = repo().join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The level of a heading line, such as 2 for `## Next`; `None` for any
/// other line.
fn heading_level(line: &str) -> Option<usize> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    (hashes > 0 && line[hashes..].starts_with(' ')).then_some(hashes)
}

/// The lines of a page under the heading `title`, up to the next heading
/// of the same or a higher level outside a fenced block.
fn section_lines<'a>(page: &'a str, title: &str) -> Vec<&'a str> {
    let level = heading_level(title).expect("a heading");
    let mut lines = page.lines().skip_while(|line| *line != title);
    assert!(lines.next().is_some(), "no section {title:?}");
    let mut fence = false;
    let mut body = Vec::new();
    for line in lines {
        if line.trim_start().starts_with("```") {
            fence = !fence;
        }
        if !fence && heading_level(line).is_some_and(|found| found <= level) {
            break;
        }
        body.push(line);
    }
    body
}

/// [`section_lines`] as one text, with its runs of white space made one
/// space, so a phrase reads the same across a line break.
fn section(page: &str, title: &str) -> String {
    flat(&section_lines(page, title).join("\n"))
}

/// `text` with each run of white space made one space.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The fenced blocks of a page in the language `lang`.
fn blocks(page: &str, lang: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current: Option<String> = None;
    for line in page.lines() {
        match (&mut current, line.trim_start()) {
            (None, fence) if fence == format!("```{lang}") => current = Some(String::new()),
            (Some(block), "```") => {
                found.push(block.clone());
                current = None;
            }
            (Some(block), _) => {
                block.push_str(line);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    found
}

/// The text of the table row whose first cell is `first`, without pipes and
/// a closing full stop.
fn row(page: &str, first: &str) -> String {
    let line = page
        .lines()
        .find(|line| line.starts_with(&format!("| {first} |")))
        .unwrap_or_else(|| panic!("no row {first:?}"));
    line.trim_matches(|c| c == '|' || c == ' ')
        .trim_end_matches('.')
        .to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

// ── Experiment format ─────────────────────────────────────────

#[test]
fn every_whole_experiment_on_the_format_page_validates_and_one_shows_guards_and_controls() {
    let examples: Vec<String> = blocks(&page("docs/guides/experiment-format.md"), "toon")
        .into_iter()
        .filter(|block| block.contains("\nmethod["))
        .collect();
    assert!(
        examples
            .iter()
            .any(|block| block.contains("\nguards[") && block.contains("\ncontrols[")),
        "the format page shows a guard and a control"
    );
    let lab = Lab::with_state("ok");
    for (n, example) in examples.iter().enumerate() {
        let file = format!("example-{n}.toon");
        std::fs::write(lab.path(&file), example).expect("write the example");
        let output = lab.tumult(&["validate", &file]);
        assert!(output.status.success(), "{example}\n{}", stderr(&output));
    }
}

#[test]
fn an_aborted_run_runs_its_rollbacks_as_both_rollback_tables_say() {
    let lab = Lab::with_state("down");
    let (_, journal) = lab.run(&step("never", "action", "touch method-ran"));
    assert_eq!(journal.status, ExperimentStatus::Aborted);
    assert!(lab.rolled_back(), "the rollbacks of an aborted run ran");
    assert!(
        !lab.path("method-ran").exists(),
        "no step of the method ran"
    );

    let format = row(
        &page("docs/guides/experiment-format.md"),
        "`on-deviation` (default)",
    );
    let flow = row(
        &page("docs/guides/execution-flow.md"),
        "`on-deviation` (default)",
    );
    assert_eq!(format, flow, "the two pages say the same");
    assert!(format.contains("aborted"), "{format}");
}

#[test]
fn a_failed_action_does_not_stop_the_method_as_both_pages_say() {
    let lab = Lab::with_state("ok");
    let method = [
        step("fails", "action", "false"),
        step("after", "action", "touch after-ran"),
    ]
    .concat();
    let output = lab
        .run_command(&experiment(&method, &leave_marker()))
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);
    assert_eq!(journal.status, ExperimentStatus::Failed);
    assert!(lab.path("after-ran").exists(), "the step after it ran");

    let said = "the steps after it still run";
    assert!(
        row(&page("docs/guides/execution-flow.md"), "`failed`").contains(said),
        "execution-flow.md says it"
    );
    assert!(
        section(&page("docs/guides/experiment-format.md"), "## Tolerances").contains(said),
        "experiment-format.md says it"
    );
}

// ── CLI reference ─────────────────────────────────────────────

/// The crates whose sources read the variables of the table.
const READERS: [&str; 8] = [
    "tumult-cli/src",
    "tumult-core/src",
    "tumult-spawn/src",
    "tumult-otel/src",
    "tumult-lake/src",
    "tumult-plugin/src",
    "tumult-agent-cli/src",
    "tumult-mcp/src",
];

/// The Rust sources of `READERS`, one after the other.
fn sources() -> String {
    let mut all = String::new();
    let mut todo: Vec<PathBuf> = READERS.iter().map(|dir| repo().join(dir)).collect();
    while let Some(path) = todo.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("read a source dir") {
                todo.push(entry.expect("a dir entry").path());
            }
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            all.push_str(&std::fs::read_to_string(&path).expect("read a source"));
        }
    }
    all
}

/// Whether a source names `variable` as a string, such as
/// `std::env::var("TUMULT_LAKE_PATH")`.
fn read_by(sources: &str, variable: &str) -> bool {
    sources.contains(&format!("\"{variable}\""))
}

/// The variables the table of `cli-reference.md` names.
fn table_names() -> BTreeSet<String> {
    let page = page("docs/guides/cli-reference.md");
    section_lines(&page, "## Environment variables")
        .into_iter()
        .filter_map(|line| line.strip_prefix("| "))
        .filter_map(|line| line.split(" |").next())
        .flat_map(|cell| cell.split(", "))
        .map(|name| name.trim_matches('`').to_string())
        .filter(|name| {
            name.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// Variables a run, a report or `store import-legacy` reads, which the
/// review of 3.0.9 found missing from the table.
const READ_BY_TUMULT: [&str; 11] = [
    "TUMULT_K6_BINARY",
    "TUMULT_OHA_BINARY",
    "TUMULT_OHA_REQUEST_TIMEOUT_S",
    "TUMULT_ENVIRONMENT",
    "OTEL_RESOURCE_ATTRIBUTES",
    "OTEL_EXPORTER_OTLP_HEADERS",
    "SOURCE_DATE_EPOCH",
    "TUMULT_CONTROL_EVENT",
    "TUMULT_CONTROL_ACTIVITY",
    "TUMULT_ANALYTICS_PATH",
    "KRONIKA_DB",
];

#[test]
fn the_environment_table_names_the_variables_tumult_reads_and_no_other() {
    let sources = sources();
    let table = table_names();
    for name in READ_BY_TUMULT {
        assert!(read_by(&sources, name), "the sources no longer read {name}");
        assert!(table.contains(name), "the table leaves out {name}");
    }
    let unknown: Vec<&String> = table
        .iter()
        .filter(|name| !read_by(&sources, name))
        .collect();
    assert!(
        unknown.is_empty(),
        "the table names variables no source reads: {unknown:?}"
    );
}

#[test]
fn the_agents_section_quotes_the_sign_in_detail_that_tumult_agents_prints() {
    let lab = Lab::with_state("ok");
    let claude = lab.path("claude");
    tumult_test_utils::write_executable(&claude, "#!/bin/sh\necho 9.9.9\n");
    let agents = |key: Option<&str>| {
        let mut command = lab.command(&["agents"]);
        command
            .env("CLAUDE_CODE_BIN", &claude)
            .env_remove("ANTHROPIC_API_KEY");
        if let Some(key) = key {
            command.env("ANTHROPIC_API_KEY", key);
        }
        let output = command.output().expect("run tumult agents");
        assert!(output.status.success(), "{}", stderr(&output));
        stdout(&output)
    };
    let reference = section(&page("docs/guides/cli-reference.md"), "## tumult agents");

    let signed_in = "Authenticated via ANTHROPIC_API_KEY";
    assert!(agents(Some("a-key")).contains(signed_in));
    assert!(reference.contains(signed_in), "{reference}");

    let not_probed = "not probed";
    assert!(agents(None).contains(not_probed));
    assert!(reference.contains(not_probed), "{reference}");
}

#[test]
fn the_gameday_section_says_what_becomes_of_the_pass_threshold_that_create_writes() {
    let lab = Lab::with_state("ok");
    std::fs::write(
        lab.path("one.toon"),
        experiment(&step("noop", "action", "true"), &leave_marker()),
    )
    .expect("an experiment");
    let output = lab.tumult(&["gameday", "create", "drill", "--experiments", "one.toon"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let written = std::fs::read_dir(lab.path(""))
        .expect("the lab")
        .map(|entry| entry.expect("an entry").path())
        .find(|path| path.to_string_lossy().ends_with(".gameday.toon"))
        .expect("a GameDay file");
    let gameday = std::fs::read_to_string(written).expect("read the GameDay");
    assert!(gameday.contains("pass_threshold"), "{gameday}");

    let reference = section(&page("docs/guides/cli-reference.md"), "## tumult gameday");
    assert!(
        reference.contains("`gameday run` does not read it"),
        "{reference}"
    );
    assert!(
        reference.contains("Then it stores each run as [`tumult run`](#tumult-run) stores a run"),
        "{reference}"
    );
}

// ── Analytics guide and ChaosGraph ────────────────────────────

/// The SQL of each `tumult analyze --query "..."` line of a page that reads
/// the store.
fn store_queries(page: &str) -> Vec<String> {
    page.lines()
        .filter_map(|line| line.trim().strip_prefix("tumult analyze --query \""))
        .filter_map(|rest| rest.strip_suffix('"'))
        .filter(|sql| *sql != "...")
        .map(str::to_string)
        .collect()
}

/// The statements of the `sql` blocks of a page, which the page runs with
/// `tumult analyze --query`.
fn sql_statements(page: &str) -> Vec<String> {
    blocks(page, "sql")
        .iter()
        .flat_map(|block| block.split(';'))
        .map(str::trim)
        .filter(|sql| sql.lines().any(|line| !line.trim_start().starts_with("--")))
        .map(str::to_string)
        .collect()
}

#[test]
fn every_store_query_of_the_analytics_guide_and_the_run_pages_runs_on_an_empty_lake() {
    let mut queries = Vec::new();
    for name in [
        "docs/guides/analytics-guide.md",
        "docs/guides/execution-flow.md",
        "docs/get-started/index.md",
    ] {
        let text = page(name);
        queries.extend(store_queries(&text));
        queries.extend(sql_statements(&text));
    }
    assert!(
        queries.iter().any(|sql| sql.contains("information_schema")),
        "the guide shows how to list the columns of a table"
    );
    let lab = Lab::with_state("ok");
    drop(AnalyticsStore::open(&lab.path("lake.duckdb")).expect("a new lake"));
    for sql in queries {
        let output = lab.tumult(&["analyze", &format!("--query={sql}")]);
        assert!(output.status.success(), "{sql}\n{}", stderr(&output));
    }
}

#[test]
fn the_chaosgraph_page_names_every_range_of_topology_suggest() {
    let lab = Lab::with_state("ok");
    let output = lab.tumult(&["topology", "suggest", "--help"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let help = stdout(&output);
    let values = help
        .split("[possible values: ")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("the help lists the ranges");
    let page = section(
        &page("docs/guides/chaosgraph.md"),
        "### Suggest it from the calls",
    );
    for value in values.split(", ") {
        assert!(
            page.contains(&format!("`{value}`")),
            "{value} is not on the page"
        );
    }
}

// ── How a run starts ──────────────────────────────────────────

/// The first span in backticks of `text` that starts with `start`.
fn code_starting(text: &str, start: &str) -> Option<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .find(|span| span.starts_with(start))
        .map(str::to_string)
}

#[test]
fn the_tumultd_import_row_names_the_export_that_turns_a_toon_journal_into_the_json_it_takes() {
    let said = row(
        &page("docs/guides/how-a-run-starts.md"),
        "`tumultd import <file>`",
    );
    let export = code_starting(&said, "tumult export ")
        .unwrap_or_else(|| panic!("the row names no tumult export: {said}"));
    let lab = Lab::with_state("ok");
    lab.run(&step("touch", "action", "touch method-ran"));
    let args: Vec<String> = export
        .split_whitespace()
        .skip(1)
        .map(|word| word.replace("<journal>", "journal.toon"))
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = lab.tumult(&args);
    assert!(output.status.success(), "{export}: {}", stderr(&output));

    // `tumultd import` reads a file with this importer.
    let writer = Store::open(&lab.path("import.duckdb"))
        .and_then(|store| store.writer())
        .expect("a lake to import into");
    let importer = ManualImporter::new(&writer);
    let toon = importer.import_file(&lab.path("journal.toon"), None);
    assert!(
        matches!(toon, Err(IngestError::UnknownFormat(_))),
        "{toon:?}"
    );
    let json = importer
        .import_file(&lab.path("journal.json"), None)
        .expect("tumultd import takes the JSON");
    assert_eq!((json.format, json.rows), ("json", 1));
}
