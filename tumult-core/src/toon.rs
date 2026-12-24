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

use crate::engine::duplicate_keys::first_duplicate;

/// Why a TOON text is not read or not written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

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
    let value = serde_json::to_value(value).map_err(|error| Error(error.to_string()))?;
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
    let text = toon_format::encode_default(value).map_err(|error| Error(error.to_string()))?;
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
    toon_format::decode_default(text).map_err(|error| Error(error.to_string()))
}

/// Read a text that [`write`] wrote and that then had its placeholders
/// filled in. Two keys that are placeholders may be filled with one name:
/// the last one counts, as in every version before.
pub(crate) fn read_filled<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    let options = toon_format::DecodeOptions::new().with_strict(false);
    toon_format::decode(text, &options).map_err(|error| Error(error.to_string()))
}

/// Read a record, such as a journal: a text of this version, or one that a
/// version up to 3.1.1 wrote or read. To run a text, use [`read_plan`].
///
/// # Errors
///
/// Returns the reason when neither reader takes `text`, or when one object
/// holds a key twice: which of the two counts would be a guess.
pub fn read<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    let refused = match toon_format::decode_default(text) {
        Ok(value) => return Ok(value),
        Err(refused) => refused,
    };
    if let Some(twice) = first_duplicate(text) {
        return Err(Error(format!(
            "key '{}' is written twice in one object (lines {} and {}); only the last one would be used",
            twice.key, twice.first_line, twice.line
        )));
    }
    let refused_for_good = says(&refused, "Duplicate");
    if refused_for_good {
        return Err(Error(refused.to_string()));
    }
    read_old(text).ok_or_else(|| Error(refused.to_string()))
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
    let Some(before) = read_old::<T>(text).map(as_it_ran) else {
        return Ok(read);
    };
    let as_json = |value: &T| {
        serde_json::to_value(value).map_err(|error| Error(format!("not comparable: {error}")))
    };
    match difference("", &as_json(&before)?, &as_json(&read)?) {
        Some(found) => Err(Error(found.in_words(text))),
        None => Ok(read),
    }
}

/// What to write now, when `text` is a `T` only to the reader of the
/// versions up to 3.1.1. `None` when the reader of this version takes it, or
/// when neither does.
#[must_use]
pub fn old_form<T: DeserializeOwned>(text: &str) -> Option<String> {
    let refused = toon_format::decode_default::<T>(text).err()?;
    read::<T>(text).ok()?;
    let advice = advice_on(&refused, text);
    Some(format!(
        "an old form that a later release will not read: {advice}"
    ))
}

/// `text` to the reader of the versions up to 3.1.1.
fn read_old<T: DeserializeOwned>(text: &str) -> Option<T> {
    toon_format_05::decode_default(text).ok()
}

/// `plan` as 3.1.1 ran it. A run writes its plan as TOON to fill it in, and
/// reads it back, and 0.5 did not read back every value it wrote: a number
/// of 2^64 or more came back as text. A plan that did not come back at all
/// did not run, and stays as it is.
fn as_it_ran<T: DeserializeOwned + Serialize>(plan: T) -> T {
    toon_format_05::encode_default(&plan)
        .ok()
        .and_then(|text| read_old(&text))
        .unwrap_or(plan)
}

fn says(error: &ToonError, words: &str) -> bool {
    matches!(error, ToonError::ParseError { message, .. } if message.starts_with(words))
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
    ("Indentation", "indent each level by two spaces"),
    ("Over-indented", "indent each level by two spaces"),
    (
        "tabular rows, but got",
        "a row of this table starts with #, which now makes it a comment; put its first value in \
         quotes",
    ),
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
    let now = NOW.iter().find(|(words, _)| message.contains(words));
    match now {
        Some((_, now)) => format!("line {line}: {now}"),
        None => format!("line {line}: {message}"),
    }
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
                "{}Tumult 3.1.1 used '{name}' as a key, and now the line is a comment; remove \
                 the line, or put a space after the # to keep it as a comment",
                line_of(text, name)
            );
        }
        let (Some(old), Some(new)) = (&self.old, &self.new) else {
            return format!(
                "{}Tumult 3.1.1 used another key at '{}'; write the key with no tab or other \
                 odd character in it",
                line_of(text, name),
                self.at
            );
        };
        // The reader that keeps a value as text keeps it as it is written.
        let written = new.as_str().or_else(|| old.as_str()).unwrap_or_default();
        let alike = |value: &Value| as_it_ran(json!({ "value": value }))["value"] == *value;
        let or_new = if alike(new) {
            format!(", or {new} for the value of now")
        } else {
            String::new()
        };
        format!(
            "{}Tumult 3.1.1 used {old} for '{}', and this version reads {new}; write {old} to \
             keep the value{or_new}",
            line_of(text, written),
            self.at
        )
    }
}

/// `line N: ` for the first line of `text` that holds `written` as a whole
/// value or key; empty when none does.
fn line_of(text: &str, written: &str) -> String {
    let edge = |c: Option<char>| c.is_none_or(|c| matches!(c, ' ' | ',' | ':' | '|' | '\t'));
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
