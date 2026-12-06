//! The org file examples of the guides are files the daemon takes. Each
//! test reads one `yaml` block of a guide and checks it the way
//! `POST /api/org` and `tumult org check` do.

use std::path::{Path, PathBuf};

use tumult_compliance::dora::register::check_org_file;

fn guide(name: &str) -> String {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/guides")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The first `yaml` block after the heading `heading` of the guide.
fn yaml_after(text: &str, heading: &str) -> String {
    let (_, after) = text
        .split_once(&format!("\n{heading}\n"))
        .unwrap_or_else(|| panic!("no heading {heading:?}"));
    let (_, block) = after
        .split_once("```yaml\n")
        .unwrap_or_else(|| panic!("no yaml block after {heading:?}"));
    let (block, _) = block.split_once("```").expect("the yaml block ends");
    block.to_string()
}

#[test]
fn the_functions_example_of_the_star_map_data_guide_is_an_org_file_the_daemon_takes() {
    let example = yaml_after(&guide("star-map-data.md"), "### Functions");
    let counts = check_org_file(&example).unwrap_or_else(|e| panic!("{e}\n{example}"));
    assert_eq!(counts.functions, 1, "{example}");
}

#[test]
fn the_functions_example_of_the_dora_score_guide_is_an_org_file_the_daemon_takes() {
    let example = yaml_after(&guide("dora-score.md"), "## Declare your functions");
    let counts = check_org_file(&example).unwrap_or_else(|e| panic!("{e}\n{example}"));
    assert_eq!(counts.functions, 1, "{example}");
}
