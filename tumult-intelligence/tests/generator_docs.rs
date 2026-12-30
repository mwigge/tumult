//! The fit table and the table of how each fault ends, on the docs page
//! "How Tumult suggests an experiment", are made from the plugin manifests
//! and the fit table of the generator, and the table of symptoms on the
//! page "From an alert to a test" from the one of the generator. This test
//! fails when a page and its source differ, and prints the table the page
//! should hold.

use std::path::Path;

use tumult_intelligence::generator::{Ending, FitTable, FunctionKind, TargetClass};

/// The page, from the workspace.
const PAGE: &str = "docs/concepts/suggested-experiments.md";
const START: &str = "<!-- fit-table:start -->";
const END: &str = "<!-- fit-table:end -->";
/// The page of the symptoms, from the workspace.
const ALERTS_PAGE: &str = "docs/guides/alert-to-test.md";
const SYMPTOMS_START: &str = "<!-- symptoms:start -->";
const SYMPTOMS_END: &str = "<!-- symptoms:end -->";
const ENDS_START: &str = "<!-- ends-table:start -->";
const ENDS_END: &str = "<!-- ends-table:end -->";

/// The functions of `kind` that fit `class`, as code, in name order.
fn functions(table: &FitTable, class: TargetClass, kind: FunctionKind) -> String {
    let mut ids: Vec<String> = table
        .entries
        .iter()
        .filter(|e| e.kind == kind && e.fits.contains(&class))
        .map(|e| format!("`{}`", e.id()))
        .collect();
    ids.sort();
    if ids.is_empty() {
        return "none".into();
    }
    ids.join(", ")
}

/// The fit table as the page shows it.
fn rendered(table: &FitTable) -> String {
    let mut lines = vec![
        START.to_string(),
        "| Kind of target | Faults | Probe of health |".to_string(),
        "|---|---|---|".to_string(),
    ];
    for class in TargetClass::ALL {
        lines.push(format!(
            "| {} | {} | {} |",
            class.as_str(),
            functions(table, class, FunctionKind::Action),
            functions(table, class, FunctionKind::Probe),
        ));
    }
    lines.push(END.to_string());
    lines.join("\n")
}

/// The table of how each fault ends, as the page shows it.
fn endings(table: &FitTable) -> String {
    let mut rows: Vec<String> = table
        .entries
        .iter()
        .filter(|e| e.kind == FunctionKind::Action)
        .map(|e| {
            let (ends, killed) = match &e.ending {
                Some(Ending::Itself { after, killed }) => {
                    (format!("by itself, {after}"), killed.clone())
                }
                Some(Ending::Rollback { undo, .. }) => (
                    format!("by the undo of the method and the rollback, `{undo}`"),
                    "the rollback undoes it after a halt or a stop, by the default strategy"
                        .to_string(),
                ),
                None => ("not said".to_string(), "not said".to_string()),
            };
            format!("| `{}` | {ends} | {killed} |", e.id())
        })
        .collect();
    rows.sort();
    let mut lines = vec![
        ENDS_START.to_string(),
        "| Fault | How it ends | If its step is killed |".to_string(),
        "|---|---|---|".to_string(),
    ];
    lines.extend(rows);
    lines.push(ENDS_END.to_string());
    lines.join("\n")
}

/// The table of symptoms, as the page shows it: the first words of each row,
/// and the fault for each kind of service, else why there is none.
fn symptoms(table: &FitTable) -> String {
    let mut lines = vec![
        SYMPTOMS_START.to_string(),
        "| `tumult_symptom` | The alert says | Words in its name, such as | Test |".to_string(),
        "|---|---|---|---|".to_string(),
    ];
    for symptom in &table.symptoms {
        let tests: Vec<String> = symptom
            .tests
            .iter()
            .map(|test| format!("{}: `{}`", test.class.as_str(), test.function))
            .collect();
        let tests = if tests.is_empty() {
            format!("None. {}", symptom.no_test)
        } else {
            tests.join("<br/>")
        };
        let words = &symptom.words[..symptom.words.len().min(4)];
        lines.push(format!(
            "| `{}` | {} | {} | {tests} |",
            symptom.id,
            symptom.says,
            words.join(", ")
        ));
    }
    lines.push(SYMPTOMS_END.to_string());
    lines.join("\n")
}

/// The part of `page` from `start` to `end`, the marks included.
fn section<'a>(page: &'a str, start: &str, end: &str) -> &'a str {
    let from = page
        .find(start)
        .expect("the page marks the start of the table");
    let to = page.find(end).expect("the page marks the end of the table") + end.len();
    &page[from..to]
}

#[test]
fn the_table_of_symptoms_on_the_page_is_the_one_of_the_generator() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let page = std::fs::read_to_string(root.join(ALERTS_PAGE)).expect("the page reads");
    let expected = symptoms(&FitTable::bundled().unwrap());
    assert!(
        section(&page, SYMPTOMS_START, SYMPTOMS_END) == expected,
        "the table of {ALERTS_PAGE} differs from the generator; put this in its place:\n{expected}"
    );
}

#[test]
fn the_tables_of_the_docs_page_are_the_ones_the_manifests_give() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let page = std::fs::read_to_string(root.join(PAGE)).expect("the page reads");
    let table = FitTable::bundled().unwrap();

    for (start, end, expected) in [
        (START, END, rendered(&table)),
        (ENDS_START, ENDS_END, endings(&table)),
    ] {
        assert!(
            section(&page, start, end) == expected,
            "a table of {PAGE} differs from the manifests; put this in its place:\n{expected}"
        );
    }
}
