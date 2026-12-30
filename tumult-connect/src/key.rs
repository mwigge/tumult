//! The key to another tool, read from its file at each use.

use std::path::Path;

use reqwest::header::HeaderValue;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::problem::Problem;

/// The shortest text that is taken for a key.
const SHORTEST: usize = 8;

/// What stands for the key in an answer that repeats it.
const HIDDEN: &str = "[key]";

/// A key. It has no `Debug` and no `Display`, and is wiped when it is
/// dropped.
pub(crate) struct Key(Zeroizing<String>);

impl Key {
    /// The key in the file at `path`, under the rules of
    /// [`tumult_core::tool_policy::read_key_file`].
    pub(crate) fn read(path: &Path) -> Result<Self, Problem> {
        let text = tumult_core::tool_policy::read_key_file(path)
            .map(Zeroizing::new)
            .map_err(|reason| Problem::KeyFile {
                path: path.to_path_buf(),
                reason,
            })?;
        let key = text.trim_end_matches(['\r', '\n']);
        if key.len() < SHORTEST || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Problem::NoKey {
                path: path.to_path_buf(),
            });
        }
        Ok(Self(Zeroizing::new(key.to_string())))
    }

    /// The key as the value of a header that no log shows, after what `before`
    /// says stands before it.
    pub(crate) fn header(&self, before: fn(&str) -> &'static str) -> Result<HeaderValue, Problem> {
        let text = Zeroizing::new(format!("{}{}", before(&self.0), *self.0));
        let mut value = HeaderValue::from_str(&text).map_err(|_| Problem::NotMade)?;
        value.set_sensitive(true);
        Ok(value)
    }

    /// `answer` without the key: a server may send back what it was sent.
    pub(crate) fn hidden_in(&self, answer: Value) -> Value {
        match answer {
            Value::String(text) => self.hidden_in_text(&text).into(),
            Value::Array(items) => items.into_iter().map(|item| self.hidden_in(item)).collect(),
            Value::Object(fields) => fields
                .into_iter()
                .map(|(name, value)| (self.hidden_in_text(&name), self.hidden_in(value)))
                .collect::<serde_json::Map<_, _>>()
                .into(),
            other => other,
        }
    }

    fn hidden_in_text(&self, text: &str) -> String {
        text.replace(self.0.as_str(), HIDDEN)
    }
}
