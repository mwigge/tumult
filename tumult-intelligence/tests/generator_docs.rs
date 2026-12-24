//! The fit table and the table of how each fault ends, on the docs page
//! "How Tumult suggests an experiment", are made from the plugin manifests
//! and the fit table of the generator. This test fails when the page and
//! the manifests differ, and prints the table the page should hold.

use std::path::Path;

use tumult_intelligence::generator::{Ending, FitTable, FunctionKind, TargetClass};

/// The page, from the workspace.
const PAGE: &str = "docs/concepts/suggested-experiments.md";
const START: &str = "<!-- fit-table:start -->";
const END: &str = "<!-- fit-table:end -->";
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

/// The part of `page` from `start` to `end`, the marks included.
fn section<'a>(page: &'a str, start: &str, end: &str) -> &'a str {
    let from = page
        .find(start)
        .expect("the page marks the start of the table");
    let to = page.find(end).expect("the page marks the end of the table") + end.len();
    &page[from..to]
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
