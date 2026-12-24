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
use serde_json::{json, Value};
use toon_format::ToonError;

use crate::engine::duplicate_keys::first_duplicate;

/// Why a TOON text is not read or not written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

/// Write `value` as TOON.
///
/// # Errors
///
/// Returns the reason when `value` has no form in TOON.
pub fn write<T: Serialize>(value: &T) -> Result<String, Error> {
    toon_format::encode_default(value).map_err(|error| Error(error.to_string()))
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
