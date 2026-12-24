//! How large a TOON text may become when it is read.
//!
//! A table names its fields once, and each of its rows becomes an object with
//! all of the names. So a short text of many short rows below a long header
//! takes memory by rows times header. 0.7 also takes groups of fields in the
//! header, one in the other, which multiply once more. Tumult never wrote such
//! a group. [`check`] refuses both before a reader sees the text.

/// What the names of the rows may take for each byte of the text. All the
/// tables of the journals and examples here take less than their text.
const TIMES: usize = 16;

/// What a text of any length may take.
const FLOOR: usize = 1 << 16;

/// Refuse a text that would become much larger than it is.
///
/// # Errors
///
/// Returns the line and what to write instead.
pub(super) fn check(text: &str) -> Result<(), String> {
    let most = text.len().saturating_mul(TIMES).saturating_add(FLOOR);
    let mut taken = 0_usize;
    // The last line that may name the fields of a table: its number, its
    // indent and its length. Both readers want nothing after its colon.
    let mut table: Option<(usize, usize, usize)> = None;
    for (at, line) in text.split('\n').enumerate() {
        let content = line.trim_start_matches(' ');
        if content.trim().is_empty() {
            continue;
        }
        let indent = line.len() - content.len();
        table = table.filter(|(_, above, _)| indent > *above);
        if let Some((header, _, length)) = table {
            taken = taken.saturating_add(length);
            if taken > most {
                return Err(format!(
                    "the table on line {header} has too many rows for such long field names. \
                     Write shorter names, or write each row as `- name: value` lines"
                ));
            }
        }
        if !content.contains('{') || !content.trim_end().ends_with(':') {
            continue;
        }
        if holds_a_group(content) {
            return Err(format!(
                "line {} has a group of fields in the fields of a table, such as \
                 a[1]{{b{{c}}}}. Tumult does not read that. Write each row as `- name: value` \
                 lines",
                at + 1
            ));
        }
        table = Some((at + 1, indent, content.len()));
    }
    Ok(())
}

/// Whether the fields of a table in `text` may go on over more than one line,
/// in a quoted name. Only 0.5 takes that, and [`check`] counts whole headers.
/// Tumult never wrote one, so 0.5 is then not asked.
pub(super) fn fields_go_on(text: &str) -> bool {
    text.split('\n')
        .filter(|line| !line.trim_end().ends_with(':'))
        .any(|line| fields_in(line).is_some_and(|fields| fields.contains('"')))
}

/// What comes after the `{` of `key[N]{`, with or without a hyphen before it.
fn fields_in(line: &str) -> Option<&str> {
    let line = line.trim_start_matches(' ');
    let line = line
        .strip_prefix('-')
        .unwrap_or(line)
        .trim_start_matches(' ');
    let after_key = match line.strip_prefix('"') {
        Some(quoted) => &quoted[crate::engine::duplicate_keys::closing_quote(quoted)? + 1..],
        None => line,
    };
    let bracket = after_key.find([':', '['])?;
    let (_, after) = after_key[bracket..].strip_prefix('[')?.split_once(']')?;
    after.trim_start_matches(' ').strip_prefix('{')
}

/// Whether `line` is the header of a table with a group in its fields, by the
/// rules of 0.7: the first `[` outside quotes comes before the first colon.
fn holds_a_group(line: &str) -> bool {
    let mut plain = outside_quotes(line);
    let opens = plain.find(|c| matches!(c, '[' | ':')) == Some('[');
    let braces = plain.filter(|c| matches!(c, '{' | '}'));
    opens && braces.take(2).eq(['{', '{'])
}

/// The characters of `line` outside its quotes. A backslash in quotes escapes
/// the character after it.
fn outside_quotes(line: &str) -> impl Iterator<Item = char> + '_ {
    let mut quoted = false;
    let mut escaped = false;
    line.chars().filter(move |c| {
        if escaped {
            escaped = false;
            return false;
        }
        match c {
            '\\' if quoted => {
                escaped = true;
                false
            }
            '"' => {
                quoted = !quoted;
                false
            }
            _ => !quoted,
        }
    })
}
