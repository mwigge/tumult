//! The characters of a text from outside that a reader cannot see.

use icu_properties::props::DefaultIgnorableCodePoint;
use icu_properties::CodePointSetData;
use unicode_general_category::{get_general_category, GeneralCategory};

/// The braille pattern with no dot. It shows as a blank, and Unicode counts
/// it as a symbol.
const BRAILLE_BLANK: char = '\u{2800}';

/// Whether `c` is a character that no reader can see, that changes how the
/// text around it shows, or that looks like a plain space and is none: a
/// control character, a format character such as a bidi mark or a
/// zero-width space, a line separator, any space but the plain one, and
/// what Unicode says to show as nothing (`Default_Ignorable_Code_Point`),
/// such as a variation selector.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    if c == ' ' {
        return false;
    }
    if c == BRAILLE_BLANK || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c) {
        return true;
    }
    matches!(
        get_general_category(c),
        GeneralCategory::Control
            | GeneralCategory::Format
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator
            | GeneralCategory::SpaceSeparator
    )
}

/// Whether the hidden character `c` stands between two words: a space of
/// another kind, a line break or a control character.
#[must_use]
pub fn is_blank(c: char) -> bool {
    c == BRAILLE_BLANK || c.is_whitespace() || c.is_control()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_that_shows_nothing_or_looks_like_a_space_is_hidden() {
        for c in [
            '\n',
            '\u{1b}',
            '\u{85}',
            '\u{A0}',
            '\u{AD}',
            '\u{34F}',
            '\u{115F}',
            '\u{17B4}',
            '\u{180B}',
            '\u{180E}',
            '\u{180F}',
            '\u{200B}',
            '\u{202E}',
            '\u{2028}',
            '\u{2029}',
            '\u{2065}',
            '\u{2800}',
            '\u{3000}',
            '\u{3164}',
            '\u{FE0F}',
            '\u{FFA0}',
            '\u{FFF0}',
            '\u{E0001}',
            '\u{E0100}',
        ] {
            assert!(is_hidden(c), "U+{:04X}", u32::from(c));
        }
        for c in [
            ' ',
            'a',
            '\u{E5}',
            '\u{4E00}',
            '-',
            '\u{2801}',
            '\u{1F600}',
            '\u{0301}',
        ] {
            assert!(!is_hidden(c), "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn a_blank_is_what_parts_two_words() {
        for c in [
            '\n', '\t', '\u{1b}', '\u{A0}', '\u{2028}', '\u{2800}', '\u{3000}',
        ] {
            assert!(is_blank(c), "U+{:04X}", u32::from(c));
        }
        for c in ['a', '\u{200B}', '\u{202E}', '\u{FE0F}', '\u{3164}'] {
            assert!(!is_blank(c), "U+{:04X}", u32::from(c));
        }
    }
}
