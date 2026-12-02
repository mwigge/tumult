//! `docs/reference/star-map-mapping.md` against the Star Map vocabulary:
//! the kinds table has one row for each `StarKind` and the relations table
//! one row for each `StarRel`, and no other.

use std::collections::BTreeSet;
use std::path::Path;

use tumult_graph::starmap::{StarKind, StarRel};

fn page() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/reference/star-map-mapping.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The first cell of each body row of the table in the section under
/// `heading`, without its backticks. The first two table lines of the
/// section are the header and the separator.
fn first_cells(page: &str, heading: &str) -> BTreeSet<String> {
    page.lines()
        .skip_while(|line| *line != heading)
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| line.starts_with('|'))
        .skip(2)
        .filter_map(|line| line.split('|').nth(1))
        .map(|cell| cell.trim().trim_matches('`').to_string())
        .collect()
}

#[test]
fn the_kinds_table_has_one_row_for_each_star_kind() {
    let kinds: BTreeSet<String> = StarKind::ALL
        .into_iter()
        .map(|kind| kind.as_str().to_string())
        .collect();
    assert_eq!(first_cells(&page(), "## Node kinds"), kinds);
}

#[test]
fn the_relations_table_has_one_row_for_each_star_relation() {
    let relations: BTreeSet<String> = StarRel::ALL
        .into_iter()
        .map(|rel| rel.as_str().to_string())
        .collect();
    assert_eq!(first_cells(&page(), "## Relations"), relations);
}
