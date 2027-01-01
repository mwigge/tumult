//! Where the checks of a run looked from: a part of its own, and a column in
//! the tables of the probes and of the steps.

use tumult_core::looks::{counted, looked_from};
use tumult_core::types::{Journal, Layer, Look};

use super::fmt::{section, text};

/// The name of the column.
pub(super) const COLUMN: &str = "Looked from";

/// What each word means, with the name of its box. The report has no lake, so
/// it says where the rest is.
const LEGEND: &str =
    "<p class=\"legend\">Outside (black box): it used the service as a user does. \
Told (grey box): it read what the service says about itself. \
Inside (white box): it saw the work inside the code, through traces.</p>
<p class=\"legend\">This report knows the checks only. \
Krönika shows the signals it recorded.</p>
";

/// The part that says from where the checks of the run looked.
pub(super) fn looks(journal: &Journal) -> String {
    let body = match &journal.looks {
        None => "<p>Not recorded: this run is older than 3.2.0.</p>\n".to_string(),
        Some(looks) => said(looks, journal.load_result.is_some()) + LEGEND,
    };
    section("looked-from", "What this test looked at", &body)
}

/// The places of `looks` and of the `load` test, the places that no check
/// looked from, and the checks that do not say it.
fn said(looks: &[Look], load: bool) -> String {
    let (found, not_said) = counted(looks);
    let mut parts: Vec<String> = looked_from(looks, load)
        .iter()
        .map(|line| text(line.trim()))
        .collect();
    // With a check that does not say it, no place is known to be missing.
    for layer in [Layer::Black, Layer::Grey, Layer::White] {
        let looked = found.contains_key(&layer) || (load && layer == Layer::Black);
        if not_said.is_empty() && !looked {
            parts.push(format!("{}: no check", layer.word()));
        }
    }
    format!("<p>{}.</p>\n", parts.join(". "))
}

/// The cell of a step whose look is `look`. An action does not look, and a
/// probe that was skipped did not.
pub(super) fn cell(look: Option<&Look>) -> String {
    let Some(look) = look else {
        return "–".to_string();
    };
    let word = look.layer.map_or("? Not said", Layer::word);
    if look.by.is_some() {
        return format!("{word}, as the test says");
    }
    word.to_string()
}
