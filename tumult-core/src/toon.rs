//! The one reader and writer of TOON text: experiments, `GameDay` files,
//! journals, plugin manifests and the tool policy file.
//!
//! Tumult writes and reads TOON with version 0.7 of the library. Versions up
//! to 3.1.1 used 0.5, which takes a few forms that 0.7 refuses, and which
//! wrote two of them itself: a table row that starts with `#`, and a table
//! in a list of lists. So [`read`] and [`read_plan`] ask the old reader when
//! the new one refuses a text. [`old_form`] says what such a text should
//! look like now.
//!
//! No other crate reads TOON by itself, so a check, an approval and a run
//! read one text alike. `scripts/check-toon-reader.py` holds this.

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};
use toon_format::ToonError;

use crate::engine::duplicate_keys::{keys_of, Keys};

mod bounds;

/// Why a TOON text is not read or not written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The words of the library. It speaks of its own types.
    #[error("{0}")]
    Library(String),
    /// Our own words: what is wrong, on which line, and what to write.
    #[error("{0}")]
    Refused(String),
}

impl Error {
    fn of(error: &ToonError) -> Self {
        Self::Library(error.to_string())
    }
}

/// Write `value` as TOON, in the layout Tumult always wrote: a list whose
/// items hold only plain values is a row or a table, and any other object or
/// list has its keys on lines of their own. The library would put a whole
/// step, with its provider and its arguments, on one row of a table, and a
/// person has to read an experiment before they approve it.
///
/// # Errors
///
/// Returns the reason when `value` has no form in TOON.
pub fn write<T: Serialize>(value: &T) -> Result<String, Error> {
    let value = serde_json::to_value(value).map_err(|error| Error::Library(error.to_string()))?;
    let lines = match &value {
        Value::Object(fields) => object_lines(fields)?,
        _ => library_lines(&value)?,
    };
    Ok(lines.join("\n"))
}

/// The lines of an object, its keys at the start of the line.
fn object_lines(fields: &Map<String, Value>) -> Result<Vec<String>, Error> {
    let mut lines = Vec::new();
    for (key, value) in fields {
        match value {
            Value::Object(inner) => {
                lines.push(format!("{}:", key_text(key)?));
                lines.extend(object_lines(inner)?.iter().map(indented));
            }
            Value::Array(items) if items.is_empty() => {
                lines.push(format!("{}[0]:", key_text(key)?));
            }
            Value::Array(items) if !items.iter().all(is_flat) => {
                lines.push(format!("{}[{}]:", key_text(key)?, items.len()));
                lines.extend(item_lines(items)?);
            }
            _ => lines.extend(library_lines(&json!({ key: value }))?),
        }
    }
    Ok(lines)
}

/// The lines of the items of a list, each item after its hyphen.
fn item_lines(items: &[Value]) -> Result<Vec<String>, Error> {
    let mut lines = Vec::new();
    for item in items {
        let mut of_item = match item {
            Value::Object(fields) => object_lines(fields)?,
            Value::Array(inner) if inner.is_empty() => vec!["[0]:".to_string()],
            Value::Array(inner) if !inner.iter().all(is_plain) => {
                let mut of_list = vec![format!("[{}]:", inner.len())];
                of_list.extend(item_lines(inner)?);
                of_list
            }
            _ => library_lines(item)?,
        }
        .into_iter();
        let first = of_item.next().unwrap_or_default();
        lines.push(format!("  - {first}").trim_end_matches(' ').to_string());
        // The keys of an object stand below its first key, two after the
        // hyphen. The items of a list are indented as written already.
        let below = if item.is_object() { "    " } else { "  " };
        lines.extend(of_item.map(|line| format!("{below}{line}")));
    }
    Ok(lines)
}

/// `key` as it stands before its colon.
fn key_text(key: &str) -> Result<String, Error> {
    let line = library_lines(&json!({ key: null }))?.concat();
    Ok(line.trim_end_matches(": null").to_string())
}

fn library_lines(value: &Value) -> Result<Vec<String>, Error> {
    let text = toon_format::encode_default(value).map_err(|error| Error::of(&error))?;
    Ok(text.split('\n').map(str::to_string).collect())
}

fn indented(line: &String) -> String {
    format!("  {line}")
}

fn is_plain(value: &Value) -> bool {
    !value.is_object() && !value.is_array()
}

/// Whether `value` is plain, or an object of plain values.
fn is_flat(value: &Value) -> bool {
    match value {
        Value::Object(fields) => !fields.is_empty() && fields.values().all(is_plain),
        _ => is_plain(value),
    }
}

/// `value` as it stands between the quotes of a TOON string.
pub(crate) fn escape(value: &str) -> String {
    toon_format::escape_string(value)
}

/// Read `text` in the form Tumult writes now, and in no older one. For the
/// tool policy file, which no version before 3.1.2 wrote.
///
/// # Errors
///
/// Returns the reason when `text` does not parse or is not a `T`.
pub fn read_current<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    bounds::check(text).map_err(Error::Refused)?;
    toon_format::decode_default(text).map_err(|error| Error::of(&error))
}

/// Read a text that [`write`] wrote and that then had its placeholders
/// filled in. Two keys that are placeholders may be filled with one name:
/// the last one counts, as in every version before.
pub(crate) fn read_filled<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    bounds::check(text).map_err(Error::Refused)?;
    let options = toon_format::DecodeOptions::new().with_strict(false);
    toon_format::decode(text, &options).map_err(|error| Error::of(&error))
}

/// Read a record, such as a journal: a text of this version, or one that a
/// version up to 3.1.1 wrote or read. To run a text, use [`read_plan`].
///
/// # Errors
///
/// Returns the reason when neither reader takes `text`, or when one object
/// holds a key twice: which of the two counts would be a guess.
pub fn read<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    bounds::check(text).map_err(Error::Refused)?;
    let said = match toon_format::decode_default(text) {
        Ok(value) => return Ok(value),
        Err(said) => said,
    };
    let refused = Error::of(&said);
    match keys_of(text) {
        Keys::Twice(twice) => Err(Error::Refused(format!(
            "the field '{}' is written twice in one part of the file, on lines {} and {}. Only \
             the last one would count, so remove one of them",
            twice.key, twice.first_line, twice.line
        ))),
        // 0.5 keeps the last of two equal keys and says nothing. So it is
        // asked only when every line is known, and it has to find as many
        // keys as there are.
        Keys::Each(count) if read_old(text).is_some_and(|found| members(&found) == count) => {
            read_old(text).ok_or(refused)
        }
        Keys::Unsure(line) => Err(key_that_is_a_comment(text, line, &said).unwrap_or(refused)),
        Keys::Each(_) => Err(refused),
    }
}

/// The refusal of a file in an old form that also has a key with a `#` in
/// front, on `line`: 3.1.1 read such a key, and it is a comment now. `said` is
/// what 0.7 says of the old form.
fn key_that_is_a_comment(text: &str, line: usize, said: &ToonError) -> Option<Error> {
    let written = text.split('\n').nth(line.checked_sub(1)?)?.trim();
    if !written.starts_with('#') {
        return None;
    }
    read_old::<Value>(text)?;
    Some(Error::Refused(format!(
        "line {line} starts with #. Tumult 3.1.1 read it as a key, and now it is a comment. \
         Remove that line, or first mend the older form in this file: {}",
        advice_on(said, text)
    )))
}

/// How many keys the objects in `value` hold.
fn members(value: &Value) -> usize {
    match value {
        Value::Object(fields) => fields.len() + fields.values().map(members).sum::<usize>(),
        Value::Array(items) => items.iter().map(members).sum(),
        _ => 0,
    }
}

/// Read a text that says what to run: an experiment or a `GameDay`. As
/// [`read`], and a text whose values Tumult 3.1.1 read otherwise is refused,
/// so a stored definition never runs with another value than the approved
/// one.
///
/// # Errors
///
/// As [`read`], and for a value that the two readers do not read alike: the
/// error names its line and what to write instead.
pub fn read_plan<T: DeserializeOwned + Serialize>(text: &str) -> Result<T, Error> {
    let read: T = read(text)?;
    let Some(before) = as_3_1_1_ran_it::<T>(text)? else {
        return Ok(read);
    };
    match difference("", &before, &json_of::<T>(&read)?) {
        Some(found) => Err(Error::Refused(found.in_words(text))),
        None => Ok(read),
    }
}

/// The plan `text` as 3.1.1 ran it, for what is left to do of a run of that
/// version: its rollback has to undo what its method did. Any other run
/// reads its plan with [`read_plan`]. `is_filled` says of the plan whether
/// that run had values to fill in: only then it wrote the plan and read it
/// back.
///
/// # Errors
///
/// Returns the reason of [`read_plan`] when 3.1.1 could not read it either.
pub fn read_as_it_ran<T: DeserializeOwned + Serialize>(
    text: &str,
    is_filled: impl FnOnce(&T) -> bool,
) -> Result<T, Error> {
    let refused = match read_plan(text) {
        Ok(plan) => return Ok(plan),
        Err(refused) => refused,
    };
    bounds::check(text).map_err(Error::Refused)?;
    let plan = read_old::<T>(text).ok_or(refused)?;
    if !is_filled(&plan) {
        return Ok(plan);
    }
    serde_json::from_value(after_the_fill::<T>(json_of(&plan)?))
        .map_err(|error| Error::Library(error.to_string()))
}

fn json_of<T: Serialize>(value: &T) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(|error| Error::Library(error.to_string()))
}

/// The `T` that 3.1.1 made of `text` in a run with values to fill in, or
/// `None` when it could not read it.
fn as_3_1_1_ran_it<T: DeserializeOwned + Serialize>(text: &str) -> Result<Option<Value>, Error> {
    let Some(plan) = read_old::<T>(text) else {
        return Ok(None);
    };
    Ok(Some(after_the_fill::<T>(json_of(&plan)?)))
}

/// The plan of a run of 3.1.1 with values to fill in: it wrote `plan`, a `T`,
/// as TOON to fill it in, and read it back. A plan that did not come back as
/// a `T` did not run, and stays as it was read.
#[must_use]
pub fn after_the_fill<T: DeserializeOwned>(plan: Value) -> Value {
    if !holds_a_change(&plan) {
        return plan;
    }
    let back = came_back(plan.clone());
    if T::deserialize(&back).is_ok() {
        return back;
    }
    plan
}

/// `value` after 0.5 wrote it and read it again. Two kinds of values came
/// back as another one: a number of 2^63 or more as text, and a text without
/// an odd space, such as a no-break space, that stands before a plain one.
/// Only those are written, one by one: 0.5 takes minutes for a whole large
/// plan.
fn came_back(value: Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, value)| (key, came_back(value)))
            .collect(),
        Value::Array(items) => items.into_iter().map(came_back).collect(),
        value if may_change(&value) => toon_format_05::encode_default(&json!({ "v": value }))
            .ok()
            .and_then(|text| read_old::<Value>(&text))
            .map_or(value, |mut back| back["v"].take()),
        value => value,
    }
}

/// Whether a value in `value` may have come back as another one.
fn holds_a_change(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.values().any(holds_a_change),
        Value::Array(items) => items.iter().any(holds_a_change),
        value => may_change(value),
    }
}

/// Whether 0.5 may have read `value` back as another one.
fn may_change(value: &Value) -> bool {
    const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;
    match value {
        Value::Number(number) => {
            number.is_f64() && number.as_f64().is_some_and(|n| n.abs() >= TWO_POW_63)
        }
        Value::String(text) => text
            .chars()
            .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\r' | '\n')),
        _ => false,
    }
}

/// What to write now, when `text` is a `T` only to the reader of the
/// versions up to 3.1.1. `None` when the reader of this version takes it, or
/// when neither does.
#[must_use]
pub fn old_form<T: DeserializeOwned>(text: &str) -> Option<String> {
    bounds::check(text).ok()?;
    let refused = toon_format::decode_default::<T>(text).err()?;
    read::<T>(text).ok()?;
    let advice = advice_on(&refused, text);
    Some(format!(
        "an old form that a later release will not read: {advice}"
    ))
}

/// `text` to the reader of the versions up to 3.1.1.
fn read_old<T: DeserializeOwned>(text: &str) -> Option<T> {
    if bounds::names_go_on(text) {
        return None;
    }
    toon_format_05::decode_default(text).ok()
}

/// The old forms, each by words of what the library says of it, with what to
/// write now.
const NOW: &[(&str, &str)] = &[
    (
        "Blank lines",
        "remove the blank line; no list or table can hold one",
    ),
    (
        "Unterminated",
        "write a quoted text on one line, with \\n for each new line in it",
    ),
    (
        "Invalid array length",
        "write only the number of items in the brackets, as in `rows[2]:`",
    ),
    (
        "Unexpected whitespace",
        "write the key, the brackets and the fields with no space between them, as in \
         `rows[2]{name,value}:`",
    ),
    ("Indentation", "indent each level by two spaces"),
    ("Over-indented", "indent each level by two spaces"),
    (
        "Keyless header",
        "write each entry of the inner list as `- key: value` lines, not as a table",
    ),
];

/// What to write in the place of what `refused` refuses in `text`.
fn advice_on(refused: &ToonError, text: &str) -> String {
    let ToonError::ParseError { line, message, .. } = refused else {
        let values = |old| Some((old, read_current::<Value>(text).ok()?));
        return read_old::<Value>(text)
            .and_then(values)
            .and_then(|(old, new)| difference("", &old, &new))
            .map_or_else(|| refused.to_string(), |found| found.in_words(text));
    };
    if let Some(row) = lost_row(message, text, *line) {
        return row;
    }
    let now = NOW.iter().find(|(words, _)| message.contains(words));
    match now {
        Some((_, now)) => format!("line {line}: {now}"),
        None => format!("line {line}: {message}"),
    }
}

/// The row that a table lost, when `message` says that it has too few: 0.7
/// takes a row that starts with `#` for a comment, and one with a colon for
/// the next key. `line` is the header or the last row that was read.
fn lost_row(message: &str, text: &str, line: usize) -> Option<String> {
    if !message.contains("tabular rows, but got") {
        return None;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let header = lines
        .get(..line)?
        .iter()
        .rposition(|line| line.trim_end().ends_with("}:"))?;
    let rows = lines.iter().enumerate().skip(header + 1);
    let why = |row: &str| {
        let row = row.trim_start_matches(' ');
        let first = row.split(',').next().unwrap_or_default();
        if first.starts_with('#') {
            return Some("starts with #, so it is a comment now");
        }
        let colon = !first.starts_with('"') && first.contains(':');
        colon.then_some("has a colon in its first value, so it is read as a key now")
    };
    rows.map(|(at, row)| (at + 1, why(row)))
        .find_map(|(line, why)| {
            why.map(|why| format!("line {line} {why}; put that value in quotes"))
        })
}

/// A value that the two readers do not read alike.
#[derive(Debug)]
struct Difference {
    /// Where it is, such as `method[0].provider.arguments.size`.
    at: String,
    /// What Tumult 3.1.1 read; `None` when it read nothing here.
    old: Option<Value>,
    new: Option<Value>,
}

/// The first value of `old` and `new` that is not the same.
fn difference(at: &str, old: &Value, new: &Value) -> Option<Difference> {
    match (old, new) {
        (Value::Object(before), Value::Object(now)) => {
            let place = |key: &str| {
                if at.is_empty() {
                    return key.to_string();
                }
                format!("{at}.{key}")
            };
            // 0.5 put a NUL in front of a quoted key with a dot in it. No
            // label, header or variable has such a name, so that is a fault
            // of 3.1.1 and not another value.
            let before: Map<String, Value> = before
                .iter()
                .map(|(key, old)| (key.trim_start_matches('\0').to_string(), old.clone()))
                .collect();
            let lost = before.iter().find_map(|(key, old)| match now.get(key) {
                Some(new) => difference(&place(key), old, new),
                None => Some(only(place(key), Some(old), None)),
            });
            lost.or_else(|| {
                now.iter()
                    .find(|(key, _)| !before.contains_key(*key))
                    .map(|(key, new)| only(place(key), None, Some(new)))
            })
        }
        (Value::Array(before), Value::Array(now)) if before.len() == now.len() => before
            .iter()
            .zip(now)
            .enumerate()
            .find_map(|(index, (old, new))| difference(&format!("{at}[{index}]"), old, new)),
        _ if old == new => None,
        _ => Some(only(at.to_string(), Some(old), Some(new))),
    }
}

fn only(at: String, old: Option<&Value>, new: Option<&Value>) -> Difference {
    Difference {
        at,
        old: old.cloned(),
        new: new.cloned(),
    }
}

impl Difference {
    /// The refusal: the line in `text`, the two values, what to write.
    fn in_words(&self, text: &str) -> String {
        let name = self.at.rsplit('.').next().unwrap_or(&self.at);
        if self.new.is_none() && name.starts_with('#') {
            return format!(
                "{}Tumult 3.1.1 used '{name}' as a key, and now the line is a comment. Remove \
                 the line, or put a space after the # to keep it as a comment",
                line_of(text, name)
            );
        }
        let (Some(old), Some(new)) = (&self.old, &self.new) else {
            return format!(
                "{}Tumult 3.1.1 used another key at '{}'. Write the key with no tab or other \
                 odd character in it",
                line_of(text, name),
                self.at
            );
        };
        // The reader that keeps a value as text keeps it as it is written.
        let written = new.as_str().or_else(|| old.as_str()).unwrap_or_default();
        let or_new = if came_back(new.clone()) == *new {
            format!(", or {new} for the value of now")
        } else {
            String::new()
        };
        format!(
            "{}Tumult 3.1.1 used {old} for '{}', and this version reads {new}. A plan may not \
             change with an upgrade, so say which one you mean: write {old} to keep the \
             value{or_new}",
            line_of(text, written),
            self.at
        )
    }
}

/// `line N: ` for the first line of `text` that holds `written` as a whole
/// value or key; empty when none does.
fn line_of(text: &str, written: &str) -> String {
    let edge = |c: Option<char>| c.is_none_or(|c| matches!(c, ' ' | ',' | ':' | '|' | '\t' | '"'));
    let holds = |line: &str| {
        line.match_indices(written).any(|(at, _)| {
            edge(line[..at].chars().next_back()) && edge(line[at + written.len()..].chars().next())
        })
    };
    let found = text
        .split('\n')
        .position(|line| !written.is_empty() && holds(line.strip_suffix('\r').unwrap_or(line)));
    found.map_or_else(String::new, |at| format!("line {}: ", at + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_of_names_is_read_to_its_end_and_does_not_go_on() {
        let many: Vec<String> = (0..200).map(|n| format!("name{n}")).collect();
        for names in [
            many.join(","),
            format!("\"{}\"", many.join("\",\"")),
            "a,".into(),
        ] {
            assert!(
                !bounds::names_go_on(&format!("rows[1]{{{names}")),
                "{names}"
            );
        }
        assert!(bounds::names_go_on("rows[1]{a,\"b\nc\"}:"));
    }

    #[test]
    fn lists_of_another_length_and_keys_on_one_side_differ() {
        let place = |old: Value, new: Value| difference("", &old, &new).map(|found| found.at);

        assert_eq!(place(json!([1]), json!([1, 2])), Some(String::new()));
        assert_eq!(
            place(json!({"a": [1, 2]}), json!({"a": [1]})),
            Some("a".into())
        );
        assert_eq!(
            place(json!({"a": {"b": 1}}), json!({"a": {}})),
            Some("a.b".into())
        );
        assert_eq!(place(json!({}), json!({"c": 1})), Some("c".into()));
        assert_eq!(place(json!([{"d": 1}]), json!([{"d": 1}])), None);
    }
}
