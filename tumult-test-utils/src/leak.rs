//! What a caller text gives away of a value of the server.

/// Every part of `value` of two characters or more that `said` holds and
/// the caller did not write in `written`. A caller text that gives away
/// nothing of a value of the server returns an empty list.
#[must_use]
pub fn parts_beyond(value: &str, said: &str, written: &str) -> Vec<String> {
    let chars: Vec<char> = value.chars().collect();
    let mut parts = Vec::new();
    for from in 0..chars.len() {
        for to in from + 2..=chars.len() {
            let part: String = chars[from..to].iter().collect();
            if said.contains(&part) && !written.contains(&part) {
                parts.push(part);
            }
        }
    }
    parts
}

/// The caller value of the oracle a reviewer used: 40 `P` and then
/// `letter`, one for each letter from A to Z.
#[must_use]
pub fn overlap_guesses() -> Vec<(String, String)> {
    ('A'..='Z')
        .map(|letter| (format!("g{letter}"), format!("{}{letter}", "P".repeat(40))))
        .collect()
}

/// The guesses of [`overlap_guesses`] as inline entries of the
/// `configuration` of an experiment, each line indented under it.
#[must_use]
pub fn overlap_guesses_as_config() -> String {
    use std::fmt::Write as _;
    overlap_guesses()
        .iter()
        .fold(String::new(), |mut text, (key, value)| {
            let _ = write!(text, "  {key}:\n    type: inline\n    value: {value}\n");
            text
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_the_caller_wrote_is_not_given_away() {
        assert_eq!(
            parts_beyond("Q7J9", "say Q7 and J9", "J9"),
            vec!["Q7".to_string()]
        );
        assert!(parts_beyond("Q7J9", "nothing", "").is_empty());
    }
}
