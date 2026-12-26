//! How large a TOON text may become when it is read.
//!
//! A table names its fields once, and each of its rows becomes an object with
//! all of the names. So a short text of many short rows below a long header
//! takes memory by rows times header. [`check`] bounds that before a reader
//! sees the text.
//!
//! It does not look for the rows of a table: the two readers do not agree on
//! what a row, a comment or a blank line is, so a count that follows a table
//! can lose it. It uses only what holds in both:
//!
//! - The names of a table stand on one line, which has a `{` and ends with its
//!   colon. 0.5 also takes a name over more lines, and [`names_go_on`] keeps
//!   such a text from it.
//! - A row takes a line of its own, and that line is not empty.
//!
//! So no reader makes more of its tables than the longest such line for each
//! line that is not empty. The cells of a row cost no more than their text,
//! as both readers refuse a row with another number of cells than fields.

use crate::engine::duplicate_keys::closing_quote;

/// What the tables may take for each byte of the text. The highest of a
/// thousand journals, examples and lab files is 4.
const TIMES: usize = 32;

/// What the tables of a text of any length may take.
const FLOOR: usize = 1 << 20;

/// What one more object in a row costs. 0.7 takes groups of fields, one in the
/// other, and makes an object of each.
const GROUP: usize = 400;

/// Refuse a text whose tables could take much more memory than the text.
///
/// # Errors
///
/// Returns the line and what to write instead.
pub(super) fn check(text: &str) -> Result<(), String> {
    let most = text.len().saturating_mul(TIMES).saturating_add(FLOOR);
    let lines = text.split('\n').filter(|line| !line.is_empty()).count();
    let widest = text
        .split('\n')
        .enumerate()
        .filter(|(_, line)| may_name_fields(line))
        .map(|(at, line)| {
            (
                line.len() + GROUP * line.matches('{').skip(1).count(),
                at + 1,
            )
        })
        .max();
    let Some((width, header)) = widest else {
        return Ok(());
    };
    if width.saturating_mul(lines) <= most {
        return Ok(());
    }
    Err(format!(
        "line {header} has the field names of a table, and they are too long for a file of \
         {lines} lines: each row takes the names again, so the file could fill the memory. Write \
         shorter names and no fields inside fields, or write each row as `- name: value` lines. \
         Is the line a text, and no table? Then put it in quotes"
    ))
}

/// How often [`names_go_on`] may walk the length of a line. A line that Tumult
/// writes is walked once for each delimiter.
const WALKS: usize = 64;

/// Whether `line` may name the fields of a table: both readers want nothing
/// but spaces after its colon.
fn may_name_fields(line: &str) -> bool {
    line.contains('{') && line.trim_end().ends_with(':')
}

/// Whether the names of a table in `text` may go on over more than one line.
/// Only 0.5 takes that, in a quoted name, so 0.5 is then not asked. Tumult
/// never wrote one.
///
/// Each `]{` of each line is taken for the start of the names, whatever the
/// line is, and is read as 0.5 reads names, for each delimiter there is. A line
/// with so many of them that this takes long is taken for one that goes on.
pub(super) fn names_go_on(text: &str) -> bool {
    text.split('\n').any(|line| {
        let mut left = line.len() * WALKS;
        line.match_indices(']').any(|(at, _)| {
            line[at + 1..]
                .trim_start_matches(' ')
                .strip_prefix('{')
                .is_some_and(|names| {
                    [',', '|', '\t']
                        .iter()
                        .any(|by| has_an_open_name(names, *by, &mut left))
                })
        })
    })
}

/// Whether a quoted name in `names`, with `by` between them, does not end in
/// its line, or `left` bytes are not enough to know.
fn has_an_open_name(mut names: &str, by: char, left: &mut usize) -> bool {
    loop {
        let from = names.len();
        names = names.trim_start_matches(' ');
        if let Some(quoted) = names.strip_prefix('"') {
            let Some(end) = closing_quote(quoted) else {
                return true;
            };
            names = &quoted[end..];
        }
        // What 0.5 ends a name at. Only a delimiter has another name after it.
        let ends = |c: char| c == by || matches!(c, ' ' | ':' | '[' | ']' | '{' | '}');
        let end = names.find(ends).unwrap_or(names.len());
        let walked = from - names.len() + end;
        let Some(rest) = left.checked_sub(walked) else {
            return true;
        };
        *left = rest;
        let Some(next) = names[end..].trim_start_matches(' ').strip_prefix(by) else {
            return false;
        };
        names = next;
    }
}
