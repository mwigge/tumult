//! The fit table of the docs page "How Tumult suggests an experiment" is
//! made from the plugin manifests and the fit table of the generator. This
//! test fails when the page and the manifests differ, and prints the table
//! the page should hold.

use std::path::Path;

use tumult_intelligence::generator::{FitTable, FunctionKind, TargetClass};

/// The page, from the workspace.
const PAGE: &str = "docs/concepts/suggested-experiments.md";
const START: &str = "<!-- fit-table:start -->";
const END: &str = "<!-- fit-table:end -->";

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

#[test]
fn the_fit_table_of_the_docs_page_is_the_one_the_manifests_give() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let page = std::fs::read_to_string(root.join(PAGE)).expect("the page reads");
    let expected = rendered(&FitTable::bundled().unwrap());

    let start = page
        .find(START)
        .expect("the page marks the start of the table");
    let end = page.find(END).expect("the page marks the end of the table") + END.len();

    assert!(
        page[start..end] == expected,
        "the fit table of {PAGE} differs from the manifests; put this in its place:\n{expected}"
    );
}
