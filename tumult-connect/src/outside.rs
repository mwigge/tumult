//! Text that another tool wrote.

use tumult_graph::hidden::{is_blank, is_hidden};

/// The most characters of one text of another tool.
const LONGEST: usize = 200;

/// A text that another tool wrote: data, and never an instruction. It is on
/// one line, has no character that a reader can not see and no space around
/// it, and has at most 200 characters. A page still has to escape it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideText(String);

impl OutsideText {
    /// `text`, made safe to show.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let shown = text.chars().filter_map(|c| match c {
            c if !is_hidden(c) => Some(c),
            c if is_blank(c) => Some(' '),
            _ => None,
        });
        let shown: String = shown.collect();
        Self(shown.trim().chars().take(LONGEST).collect())
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for OutsideText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
