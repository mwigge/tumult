//! Text that another tool wrote.

use tumult_graph::hidden::{is_blank, is_hidden};

use crate::people::without_people;

/// The most characters of one text of another tool.
const LONGEST: usize = 200;

/// The most characters of a page of another tool, such as a post-mortem:
/// some ten pages.
const LONGEST_PAGE: usize = 32_000;

/// What stands at the end of a page that was cut.
const CUT: &str = "\n\n(Tumult left the rest out.)";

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

/// A longer text that another tool wrote, such as a post-mortem, with its
/// lines: data, and never an instruction. It has no character that a reader
/// can not see, none of the people that the tool names and no e-mail
/// address, and at most 32,000 characters. A page still has to escape it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsidePage(String);

impl OutsidePage {
    /// `text` without `people`, made safe to show. `None` when it says
    /// nothing.
    pub(crate) fn new(text: &str, people: &[String]) -> Option<Self> {
        let text = without_people(text, people);
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if text.chars().count() <= LONGEST_PAGE {
            return Some(Self(text.to_owned()));
        }
        let kept: String = text.chars().take(LONGEST_PAGE - CUT.len()).collect();
        Some(Self(kept + CUT))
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
