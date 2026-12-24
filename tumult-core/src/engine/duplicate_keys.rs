//! A key written twice in one object.
//!
//! The TOON reader of the versions up to 3.1.1 keeps the last of two equal
//! keys and says nothing, so a block left behind by an edit silently replaces
//! the one above it. [`keys_of`] reads the text of a document, names the
//! first such key with both of its lines, and counts the others. It says so
//! when it is not sure of a line: that reader is then not asked.

use std::collections::HashMap;

/// Spaces per nesting level in TOON.
const INDENT: usize = 2;

/// A key that one object holds twice. Lines count from 1.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DuplicateKey {
    pub(crate) key: String,
    pub(crate) first_line: usize,
    pub(crate) line: usize,
}

/// What [`keys_of`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    /// One object holds this key twice.
    Twice(DuplicateKey),
    /// So many keys, each cell of a table with its field counted as one.
    Each(usize),
    /// This line could hold a key in another way than it is read here.
    Unsure(usize),
}

/// The keys of one object, with the line each was first written on.
struct Scope {
    indent: usize,
    keys: HashMap<String, usize>,
}

/// A table whose rows are read now: its rows are deeper than `indent`.
#[derive(Clone, Copy)]
struct Table {
    indent: usize,
    fields: usize,
    delimiter: u8,
}

/// The `[N]` or `[N]{a,b}` after a key.
struct Header {
    delimiter: u8,
    /// How many fields the table has, when it is one.
    fields: Option<usize>,
}

/// The keys of the document `toon`. Pure.
pub(crate) fn keys_of(toon: &str) -> Keys {
    let mut scan = Scan {
        text: toon,
        at: 0,
        line: 1,
        scopes: Vec::new(),
        table: None,
        count: 0,
        twice: None,
    };
    let mut unsure = None;
    while scan.at < toon.len() {
        let line = scan.line;
        let known = scan.entry().is_some();
        if let Some(twice) = scan.twice {
            return Keys::Twice(twice);
        }
        unsure = unsure.or((!known).then_some(line));
        scan.next_line();
    }
    unsure.map_or(Keys::Each(scan.count), Keys::Unsure)
}

struct Scan<'a> {
    text: &'a str,
    /// The byte that is read next.
    at: usize,
    line: usize,
    scopes: Vec<Scope>,
    table: Option<Table>,
    count: usize,
    twice: Option<DuplicateKey>,
}

impl Scan<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    /// Whether the next byte is `byte`, which is then read.
    fn takes(&mut self, byte: u8) -> bool {
        let here = self.peek() == Some(byte);
        self.at += usize::from(here);
        here
    }

    fn skip_spaces(&mut self) -> usize {
        let spaces = self.rest().bytes().take_while(|b| *b == b' ').count();
        self.at += spaces;
        spaces
    }

    /// Whether the line ends here, but for spaces.
    fn ends(&mut self) -> bool {
        self.skip_spaces();
        matches!(
            self.rest().trim_start_matches('\r').as_bytes(),
            [] | [b'\n', ..]
        )
    }

    fn next_line(&mut self) {
        self.at += self.rest().find('\n').map_or(self.rest().len(), |n| n + 1);
        self.line += 1;
    }

    /// Read one line, or more when a quoted text goes on. `None` when it is
    /// not sure what the line holds.
    fn entry(&mut self) -> Option<()> {
        let indent = self.skip_spaces();
        if self.ends() {
            return Some(());
        }
        self.table = self.table.filter(|table| indent > table.indent);
        if let Some(table) = self.table {
            self.count += table.fields;
            return self.cells(table.delimiter).then_some(());
        }
        if !self.is_item() {
            self.scopes.retain(|scope| scope.indent <= indent);
            return self.key_line(indent, indent);
        }
        self.scopes.retain(|scope| scope.indent < indent);
        self.at += 1;
        if self.ends() {
            return Some(());
        }
        if self.peek() == Some(b'[') {
            return self.header_of_no_key(indent).then_some(());
        }
        if self.holds_a_colon() {
            return self.key_line(indent + INDENT, indent + INDENT);
        }
        self.value().then_some(())
    }

    /// Whether a list item starts here: a hyphen and a space, or a hyphen
    /// alone.
    fn is_item(&self) -> bool {
        self.rest()
            .strip_prefix('-')
            .is_some_and(|after| after.is_empty() || after.starts_with([' ', '\r', '\n']))
    }

    /// Whether the line has a colon outside quotes, so an item with a key.
    fn holds_a_colon(&self) -> bool {
        let mut rest = self.rest();
        if let Some(quoted) = rest.strip_prefix('"') {
            let Some(end) = closing_quote(quoted) else {
                return false;
            };
            rest = &quoted[end..];
        }
        rest.split('\n').next().unwrap_or_default().contains(':')
    }

    /// Read `key: value`, `key:`, `key[N]: ...` or `key[N]{a,b}:` as a key of
    /// the object at `indent`. The rows of its table are deeper than `below`.
    fn key_line(&mut self, indent: usize, below: usize) -> Option<()> {
        let line = self.line;
        let key = self.key()?;
        self.skip_spaces();
        let header = if self.peek() == Some(b'[') {
            Some(self.header()?)
        } else {
            None
        };
        self.skip_spaces();
        if !self.takes(b':') {
            return None;
        }
        self.count += 1;
        if let Some(first_line) = self.record(indent, &key, line) {
            self.twice = Some(DuplicateKey {
                key,
                first_line,
                line,
            });
            return Some(());
        }
        let read = match header {
            None => self.value(),
            Some(header) => self.below(&header, below),
        };
        read.then_some(())
    }

    /// The key that starts here. A quoted key is returned without its
    /// quotes, so both spellings compare equal.
    fn key(&mut self) -> Option<String> {
        if self.takes(b'"') {
            let end = closing_quote(self.rest())?;
            let key = self.rest()[..end].to_string();
            self.at += end + 1;
            return (!key.contains('\n')).then_some(key);
        }
        let end = self
            .rest()
            .find([' ', '\t', '\r', '\n', ':', '[', ']', '{', '}'])
            .unwrap_or(self.rest().len());
        let key = self.rest()[..end].to_string();
        self.at += end;
        // A line that starts with `#` is a comment now, and was a key.
        let plain = !key.is_empty() && !key.starts_with(['#', '\u{feff}']);
        plain.then_some(key)
    }

    /// Read `[N]:` or `[N]{a,b}:` with no key before it, after a hyphen at
    /// `indent`.
    fn header_of_no_key(&mut self, indent: usize) -> bool {
        let Some(header) = self.header() else {
            return false;
        };
        self.takes(b':') && self.below(&header, indent)
    }

    /// The length and the fields that start here.
    fn header(&mut self) -> Option<Header> {
        self.at += 1;
        self.skip_spaces();
        self.at += self.rest().bytes().take_while(u8::is_ascii_digit).count();
        self.skip_spaces();
        let delimiter = [b',', b'|', b'\t']
            .into_iter()
            .find(|delimiter| self.takes(*delimiter))
            .unwrap_or(b',');
        if !self.takes(b']') {
            return None;
        }
        self.skip_spaces();
        let fields = if self.takes(b'{') {
            Some(self.fields(delimiter)?)
        } else {
            None
        };
        Some(Header { delimiter, fields })
    }

    /// How many fields there are up to the closing brace.
    fn fields(&mut self, delimiter: u8) -> Option<usize> {
        let mut fields = 1;
        loop {
            match self.peek()? {
                b'}' => {
                    self.at += 1;
                    return Some(fields);
                }
                b'"' => {
                    self.at += 1;
                    self.at += closing_quote(self.rest())? + 1;
                }
                b'\n' | b'{' => return None,
                byte => {
                    fields += usize::from(byte == delimiter);
                    self.at += 1;
                }
            }
        }
    }

    /// Read what comes after the colon of `header`: the rows of a table are
    /// the lines deeper than `indent`.
    fn below(&mut self, header: &Header, indent: usize) -> bool {
        let Some(fields) = header.fields else {
            return self.cells(header.delimiter);
        };
        self.table = Some(Table {
            indent,
            fields,
            delimiter: header.delimiter,
        });
        self.ends()
    }

    /// Read one value. A quoted one may go on over more lines, and nothing may
    /// come after it.
    fn value(&mut self) -> bool {
        self.skip_spaces();
        if self.takes(b'"') {
            return self.quoted() && self.ends();
        }
        true
    }

    /// Read the values between each `delimiter` up to the end of the line.
    fn cells(&mut self, delimiter: u8) -> bool {
        loop {
            self.skip_spaces();
            if self.takes(b'"')
                && !(self.quoted() && (self.ends() || self.peek() == Some(delimiter)))
            {
                return false;
            }
            while !matches!(self.peek(), None | Some(b'\n')) && self.peek() != Some(delimiter) {
                self.at += 1;
            }
            if !self.takes(delimiter) {
                return true;
            }
        }
    }

    /// Read the rest of a quoted text, and count its lines.
    fn quoted(&mut self) -> bool {
        let Some(end) = closing_quote(self.rest()) else {
            return false;
        };
        self.line += self.rest()[..end].matches('\n').count();
        self.at += end + 1;
        true
    }

    /// Note `key` in the object at `indent`. Returns the line that already
    /// wrote it there.
    fn record(&mut self, indent: usize, key: &str, line: usize) -> Option<usize> {
        let open = self
            .scopes
            .last_mut()
            .filter(|scope| scope.indent == indent);
        let Some(scope) = open else {
            self.scopes.push(Scope {
                indent,
                keys: HashMap::from([(key.to_string(), line)]),
            });
            return None;
        };
        if let Some(&first_line) = scope.keys.get(key) {
            return Some(first_line);
        }
        scope.keys.insert(key.to_string(), line);
        None
    }
}

/// The byte offset of the quote that closes a string, given the text after
/// its opening quote. A backslash escapes the character after it.
pub(crate) fn closing_quote(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (offset, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            return Some(offset);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{keys_of, Keys};

    #[test]
    fn a_line_that_no_reader_takes_is_not_sure() {
        for (text, line) in [
            ("x: \"a\" b\n", 1),
            ("y: 1\nx: \"a\n", 2),
            ("x[2]: \"a\" b,c\n", 1),
            ("x[2]: b,\"a\n", 1),
            ("r[1]{a}: 1\n", 1),
            ("r[1]{a}:\n  \"a\" b\nz z\n", 2),
            ("y: \"a\nb\"\njust text\n", 3),
            ("x[1: 1\n", 1),
            ("x[1]{a: 1\n", 1),
            ("y: 1\n#x: 1\n", 2),
        ] {
            assert_eq!(keys_of(text), Keys::Unsure(line), "{text}");
        }
    }

    #[test]
    fn each_key_and_each_cell_of_a_table_is_counted() {
        for (text, count) in [
            ("", 0),
            ("a: 1\n\nb:\n  c: \"x\ny\"\n", 3),
            ("r[2]{a,\"b,c\"}:\n  1,2\n  \"x\ny\",4\nd: 5\n", 6),
            ("l[3]:\n  - a: 1\n    b: 2\n  - \"p: q\"\n  -\n", 3),
        ] {
            assert_eq!(keys_of(text), Keys::Each(count), "{text}");
        }
    }

    #[test]
    fn a_key_twice_is_named_with_both_lines_after_a_text_over_two_lines() {
        let Keys::Twice(twice) = keys_of("a: \"x\ny\"\nb: 1\nb: 2\nc[2]: \"p\nq\",r\n") else {
            panic!("b is there twice");
        };
        assert_eq!(
            (twice.key.as_str(), twice.first_line, twice.line),
            ("b", 3, 4)
        );
    }
}
