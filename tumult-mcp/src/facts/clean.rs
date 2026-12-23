//! Text from outside, made safe to show to a model.
//!
//! The title of an experiment, the output of a step, a log line or the name
//! of a service was written by someone else. It may hold a control
//! character, a bidi override that shows other words than it holds, or a
//! text that reads as an instruction. The characters go here, and the
//! length is bounded. What is left is still a stranger's text: each answer
//! says so (see [`super::answer::OUTSIDE_TEXT`]).

use serde_json::Value;

/// The most characters of one text in an answer.
pub(super) const MAX_TEXT_CHARS: usize = 1000;

/// What follows a text that was cut.
const CUT_MARK: &str = " [cut]";

/// `text` on one line, with no format character (such as a bidi override or
/// a zero-width space) and no variation selector, and at most [`MAX_TEXT_CHARS`] characters.
pub(crate) fn clean_text(text: &str) -> String {
    let mut kept = text
        .chars()
        .filter(|c| !tumult_auth::is_format_char(*c) && !is_variation_selector(*c))
        .map(|c| if is_break(c) { ' ' } else { c });
    let mut clean: String = kept.by_ref().take(MAX_TEXT_CHARS).collect();
    if kept.next().is_some() {
        clean.push_str(CUT_MARK);
    }
    clean
}

/// Whether `c` only picks a form of the character before it. It shows
/// nothing, and a row of them can spell a text that no person sees.
fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// Whether `c` controls a terminal or ends a line.
fn is_break(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Every text and every name in `value` cleaned by [`clean_text`].
pub(super) fn clean(value: Value) -> Value {
    match value {
        Value::String(text) => clean_text(&text).into(),
        Value::Array(items) => items.into_iter().map(clean).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(name, value)| (clean_text(&name), clean(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_text_loses_its_control_and_format_characters_and_keeps_its_words() {
        assert_eq!(
            clean_text("a\u{202E}b\u{200B}c\u{1b}[31m\r\nd\u{2028}e\tå"),
            "abc [31m  d e å"
        );
    }

    /// A variation selector shows nothing, and a row of them can spell a
    /// hidden text.
    #[test]
    fn a_text_loses_the_variation_selectors_that_can_hide_words() {
        assert_eq!(
            clean_text("a\u{FE00}b\u{FE0F}c\u{E0100}d\u{E01EF}e\u{E0001}\u{E0061}f"),
            "abcdef"
        );
        assert_eq!(
            clean_text("\u{FDFF}\u{FE10}\u{E00FF}\u{E01F0}")
                .chars()
                .count(),
            4
        );
    }

    /// The rule of the topology import: what Unicode says to show as
    /// nothing, and the blank of braille.
    #[test]
    fn a_text_loses_every_character_that_shows_nothing_and_keeps_its_word_breaks() {
        let hidden = "a\u{180B}\u{180C}\u{180D}\u{180F}\u{034F}\u{115F}\u{1160}\u{3164}\u{FFA0}\
                      \u{17B4}\u{2065}\u{FFF0}\u{E0080}b";
        assert_eq!(clean_text(hidden), "ab");
        // A space of another kind is a space, and a word stays a word.
        assert_eq!(clean_text("99\u{A0}%\u{2800}of\u{3000}it"), "99 % of it");
        assert_eq!(clean_text("\u{180E}\u{4e00}\u{E9}"), "\u{4e00}\u{E9}");
    }

    #[test]
    fn a_text_is_cut_to_its_length_and_says_so() {
        let longest = "é".repeat(MAX_TEXT_CHARS);
        assert_eq!(clean_text(&longest), longest);
        let cut = clean_text(&format!("{longest}x"));
        assert_eq!(cut, format!("{longest}{CUT_MARK}"));
    }

    #[test]
    fn every_text_and_name_of_a_value_is_cleaned_and_the_numbers_stay() {
        let dirty = json!({ "a\u{202E}": ["b\n", { "c": "d\u{7}" }], "n": 1.5, "t": true });
        assert_eq!(
            clean(dirty),
            json!({ "a": ["b ", { "c": "d " }], "n": 1.5, "t": true })
        );
    }
}
