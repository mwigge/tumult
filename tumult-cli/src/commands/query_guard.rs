//! The guard of `tumult analyze --query`.
//!
//! The query runs on the lake opened read-only, or on journal files loaded
//! into a store in memory, and `DuckDB` reads no file of the host and no
//! network while it runs (`AnalyticsStore::deny_external_access`). Those
//! two hold whatever the query says. This guard comes first: it takes one
//! `SELECT` or `WITH` statement and refuses the words of a write, a change
//! of the schema or a setting, with the check of the MCP tools
//! (`tumult_mcp::tools::validate_select_only`).
//!
//! That check reads words. A word in a string, a quoted name or a comment
//! is no SQL, so the guard blanks them first: a filter such as
//! `probe_name = 'load.latency_p95_ms'` passes. It finds them the way the
//! tokenizer of `DuckDB` 2.0 does, so what it blanks is what `DuckDB` reads
//! as a string, a name or a comment. Two rules keep it on the safe side.
//! Every `;` stays, so a `;` inside a string still makes two statements
//! and is refused. A query with a Unicode space is refused: `DuckDB` turns
//! those into plain spaces before it reads the query.
//!
//! The MCP tools keep their check as it is: there a word inside a string
//! is refused too.

use std::ops::Range;

use anyhow::{bail, Result};

/// The Unicode spaces that `DuckDB` turns into plain spaces before it
/// reads a query.
const UNICODE_SPACES: [char; 18] = [
    '\u{00a0}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}',
    '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{200b}', '\u{202f}', '\u{205f}', '\u{2060}',
    '\u{3000}', '\u{feff}',
];

/// Check that `sql` is one `SELECT` or `WITH` statement that names no
/// write, change of the schema or setting outside its strings, quoted
/// names and comments.
///
/// # Errors
///
/// Returns an error if the query holds a Unicode space, has a string, a
/// quoted name or a comment that is not closed, or fails the check of the
/// MCP tools on what is left.
pub(crate) fn check_query(sql: &str) -> Result<()> {
    if let Some(space) = sql.chars().find(|c| UNICODE_SPACES.contains(c)) {
        bail!(
            "the query holds a Unicode space (U+{:04X}); write it with plain spaces",
            u32::from(space)
        );
    }
    let words = blank_quoted(sql.as_bytes())?;
    tumult_mcp::tools::validate_select_only(&words)?;
    Ok(())
}

/// `sql` with each string, quoted name and comment blanked. A string or a
/// quoted name keeps its first and last byte; every `;` stays.
fn blank_quoted(sql: &[u8]) -> Result<String> {
    let mut out = sql.to_vec();
    let mut at = 0;
    // A token is at least one byte, so a query has no more tokens than
    // bytes.
    for _ in 0..sql.len() {
        if at == sql.len() {
            break;
        }
        let token = token_at(sql, at)?;
        for b in &mut out[token.blank] {
            if *b != b';' {
                *b = b' ';
            }
        }
        at = token.end;
    }
    Ok(String::from_utf8(out)?)
}

/// A token of a query: the byte after it, and the bytes of it to blank.
struct Token {
    end: usize,
    blank: Range<usize>,
}

/// A token that is read as SQL, such as a word, a number or a `(`.
fn plain(end: usize) -> Token {
    Token {
        end,
        blank: end..end,
    }
}

/// A string or a quoted name that starts at `start` and ends with the byte
/// at `close`. `None` when nothing closes it.
fn literal(start: usize, close: Option<usize>) -> Result<Token> {
    let Some(close) = close else {
        bail!("the query has a string, a quoted name or a comment that is not closed");
    };
    Ok(Token {
        end: close + 1,
        blank: start + 1..close,
    })
}

/// A comment from `start` to before `end`.
fn comment(start: usize, end: usize) -> Token {
    Token {
        end,
        blank: start..end,
    }
}

/// The token that starts at `at`.
fn token_at(sql: &[u8], at: usize) -> Result<Token> {
    let c = sql[at];
    let next = sql.get(at + 1).copied();
    match c {
        b'\'' => literal(at, closing(sql, at + 1, b'\'', false)),
        b'"' | b'`' => literal(at, closing(sql, at + 1, c, false)),
        b'$' => dollar(sql, at),
        b'-' if next == Some(b'-') => Ok(comment(at, line_end(sql, at + 2))),
        b'/' if next == Some(b'*') => block_comment(sql, at),
        _ if is_number_byte(c) => Ok(plain(number_end(sql, at))),
        _ if is_string_prefix(c) && next == Some(b'\'') => {
            literal(at, closing(sql, at + 2, b'\'', is_exponent(c)))
        }
        _ if is_word_byte(c) => Ok(plain(word_end(sql, at))),
        _ => Ok(plain(at + 1)),
    }
}

/// The `delimiter` that closes a string or a quoted name, from `from` on.
/// A doubled delimiter is part of it, and so is a byte after a backslash
/// when `escapes`, as in an `E` string.
fn closing(sql: &[u8], from: usize, delimiter: u8, escapes: bool) -> Option<usize> {
    let mut skip = false;
    for (at, &b) in sql.iter().enumerate().skip(from) {
        if skip {
            skip = false;
            continue;
        }
        if escapes && b == b'\\' {
            skip = true;
            continue;
        }
        if b != delimiter {
            continue;
        }
        if sql.get(at + 1) == Some(&delimiter) {
            skip = true;
            continue;
        }
        return Some(at);
    }
    None
}

/// The end of a comment to the end of the line: after its new line, or
/// the end of the query.
fn line_end(sql: &[u8], from: usize) -> usize {
    sql[from..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .map_or(sql.len(), |n| from + n + 1)
}

/// A comment in `/*` and `*/` that starts at `start`. It ends at the `*/`
/// of its first `/*`: a comment can hold another.
fn block_comment(sql: &[u8], start: usize) -> Result<Token> {
    let mut depth = 1_usize;
    let mut skip = false;
    for at in start + 2..sql.len() {
        if skip {
            skip = false;
            continue;
        }
        match (sql[at], sql.get(at + 1)) {
            (b'/', Some(b'*')) => depth += 1,
            (b'*', Some(b'/')) => depth -= 1,
            _ => continue,
        }
        skip = true;
        if depth == 0 {
            return Ok(comment(start, at + 2));
        }
    }
    bail!("the query has a string, a quoted name or a comment that is not closed");
}

/// A `$` at `at`: the start of a `$tag$` string when a tag and a `$`
/// follow, or else a parameter such as `$1`.
fn dollar(sql: &[u8], at: usize) -> Result<Token> {
    let from = at + 1;
    if sql.get(from).is_none_or(u8::is_ascii_digit) {
        return Ok(plain(from));
    }
    let tag = sql[from..].iter().position(|&b| !is_tag_byte(b));
    let Some(tag) = tag.filter(|&n| sql[from + n] == b'$') else {
        return Ok(plain(from));
    };
    let marker = &sql[at..=from + tag];
    let body = from + tag + 1;
    let close = sql[body..]
        .windows(marker.len())
        .position(|window| window == marker)
        .map(|n| body + n + marker.len() - 1);
    literal(at, close)
}

/// The end of the number that starts at `at`. The tokenizer reads digits
/// and dots, `_` between two digits, and an exponent with its sign, then
/// steps back to the last digit or dot it read.
fn number_end(sql: &[u8], at: usize) -> usize {
    let stop = (at + 1..sql.len())
        .find(|&i| !number_goes_on(sql, at, i))
        .unwrap_or(sql.len());
    let after_last_digit = sql[at..stop]
        .iter()
        .rev()
        .take_while(|&&b| !is_number_byte(b))
        .count();
    stop - after_last_digit
}

/// Whether the number that starts at `start` goes on at `at`.
fn number_goes_on(sql: &[u8], start: usize, at: usize) -> bool {
    let (c, before) = (sql[at], sql[at - 1]);
    let digit_next = sql.get(at + 1).is_some_and(u8::is_ascii_digit);
    is_number_byte(c)
        || (c == b'_' && before.is_ascii_digit() && digit_next)
        || (is_exponent(c)
            && !is_exponent(before)
            && (sql[start].is_ascii_digit() || before.is_ascii_digit()))
        || (matches!(c, b'+' | b'-') && is_exponent(before))
}

/// The end of the word that starts at `at`. A `$` goes on a word.
fn word_end(sql: &[u8], at: usize) -> usize {
    sql[at..]
        .iter()
        .position(|&b| b != b'$' && !is_word_byte(b))
        .map_or(sql.len(), |n| at + n)
}

/// The bytes a word is made of: letters, digits, `_`, and each byte of a
/// character that is not ASCII. White space and the ASCII punctuation but
/// `_` end a word.
fn is_word_byte(c: u8) -> bool {
    let space = matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
    let punctuation = c != b'_' && c.is_ascii_punctuation();
    !(space || punctuation)
}

/// A digit or a dot: a byte that can be anywhere in a number.
fn is_number_byte(c: u8) -> bool {
    c.is_ascii_digit() || c == b'.'
}

fn is_exponent(c: u8) -> bool {
    matches!(c, b'e' | b'E')
}

/// The letters before a `'` that make a special string: `N`, `X`, `E`
/// and `B`.
fn is_string_prefix(c: u8) -> bool {
    matches!(c.to_ascii_uppercase(), b'N' | b'X' | b'E' | b'B')
}

/// The bytes of the tag of a `$tag$` string.
fn is_tag_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

#[cfg(test)]
mod tests;
