//! Where the checks of a test look from, in the words a person reads.

use std::collections::BTreeMap;

use crate::types::{Layer, Look};

/// What the author of a step does when Tumult can not know what it looks at.
pub const HOW_TO_SAY: &str = "Add a line to the step: layer: black (outside), grey (told), \
     white (inside) or none (it looks at nothing)";

/// How many checks look from each place, and the names of the checks that do
/// not say it. A check that looks at nothing is in neither.
#[must_use]
pub fn counted(looks: &[Look]) -> (BTreeMap<Layer, usize>, Vec<&str>) {
    let mut found = BTreeMap::new();
    let mut not_said = Vec::new();
    for look in looks {
        match look.layer {
            Some(Layer::Nothing) => {}
            Some(layer) => *found.entry(layer).or_default() += 1,
            None => not_said.push(look.step.as_str()),
        }
    }
    (found, not_said)
}

/// Each place of `found` with its number of checks, such as `Told (2
/// checks)`. A `load` test looks from outside.
#[must_use]
pub fn places(found: &BTreeMap<Layer, usize>, load: bool) -> Vec<String> {
    let mut places: Vec<String> = found
        .iter()
        .map(|(layer, count)| {
            let checks = if *count == 1 { "check" } else { "checks" };
            let load = if load && *layer == Layer::Black {
                " and the load test"
            } else {
                ""
            };
            format!("{} ({count} {checks}{load})", layer.word())
        })
        .collect();
    if load && !found.contains_key(&Layer::Black) {
        places.insert(0, format!("{} (the load test)", Layer::Black.word()));
    }
    places
}

/// What a run says on stdout of where it looked from: the places of `looks`
/// and of its `load` test, then each check that does not say it.
#[must_use]
pub fn looked_from(looks: &[Look], load: bool) -> Vec<String> {
    let (found, not_said) = counted(looks);
    let places = places(&found, load);
    let mut lines = vec![match (places.is_empty(), not_said.is_empty()) {
        (false, _) => format!("Looked from: {}", places.join(", ")),
        (true, true) => "Looked from: nowhere, no check looked at the system".to_string(),
        (true, false) => "Looked from: not known".to_string(),
    }];
    if !not_said.is_empty() {
        let names: Vec<String> = not_said.iter().map(|name| format!("'{name}'")).collect();
        lines.push(format!(
            "  Not said: Tumult can not know what {} looks at. {HOW_TO_SAY}",
            names.join(", ")
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(step: &str, layer: Option<Layer>) -> Look {
        Look {
            step: step.into(),
            layer,
            by: None,
        }
    }

    #[test]
    fn a_run_says_how_many_checks_looked_from_each_place() {
        let looks = [
            look("orders is healthy", Some(Layer::Grey)),
            look("checkout answers", Some(Layer::Black)),
            look("orders is ready", Some(Layer::Grey)),
            look("wait", Some(Layer::Nothing)),
        ];

        assert_eq!(
            looked_from(&looks, false),
            ["Looked from: Outside (1 check), Told (2 checks)"]
        );
        assert_eq!(
            looked_from(&looks, true),
            ["Looked from: Outside (1 check and the load test), Told (2 checks)"]
        );
        assert_eq!(
            looked_from(&looks[..1], true),
            ["Looked from: Outside (the load test), Told (1 check)"]
        );
    }

    #[test]
    fn a_run_without_a_place_says_whether_it_looked_at_nothing_or_does_not_know() {
        assert_eq!(
            looked_from(&[look("wait", Some(Layer::Nothing))], false),
            ["Looked from: nowhere, no check looked at the system"]
        );
        assert_eq!(
            looked_from(&[look("my script", None), look("another", None)], false),
            [
                "Looked from: not known",
                "  Not said: Tumult can not know what 'my script', 'another' looks at. Add a \
                 line to the step: layer: black (outside), grey (told), white (inside) or none \
                 (it looks at nothing)"
            ]
        );
    }
}
