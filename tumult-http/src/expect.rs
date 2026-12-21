//! What passes: the expected status and the rules on the body, and the
//! output of a call that passed.

use tumult_plugin::native::{NativeArgs, NativeError};

use crate::arguments::{text, Call, BODY_SHOWN_CAP};
use crate::request::Answer;

/// One status that passes: a number, or a class such as `2xx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusRule {
    Exact(u16),
    Class(u16),
}

impl StatusRule {
    /// The rules of `expect_status`: a number, a text, or a list of them.
    /// Without it, `2xx`.
    pub(crate) fn parse_all(given: Option<&serde_json::Value>) -> Result<Vec<Self>, NativeError> {
        let refused = || {
            NativeError::invalid_argument(
                "expect_status",
                "expected a status from 100 to 599, a class such as \"2xx\", or a list of them",
            )
        };
        let one = |value: &serde_json::Value| -> Result<Self, NativeError> {
            let rule = match value {
                serde_json::Value::Number(number) => number
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .map(Self::Exact),
                serde_json::Value::String(text) => Self::from_text(text),
                _ => None,
            };
            rule.filter(|rule| rule.is_valid()).ok_or_else(refused)
        };
        match given {
            None | Some(serde_json::Value::Null) => Ok(vec![Self::Class(2)]),
            Some(serde_json::Value::Array(list)) if !list.is_empty() => {
                list.iter().map(one).collect()
            }
            Some(serde_json::Value::Array(_)) => Err(refused()),
            Some(value) => Ok(vec![one(value)?]),
        }
    }

    fn from_text(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        if let Some(class) = lower.strip_suffix("xx") {
            return class.parse().ok().map(Self::Class);
        }
        lower.parse().ok().map(Self::Exact)
    }

    fn is_valid(self) -> bool {
        match self {
            Self::Exact(status) => (100..=599).contains(&status),
            Self::Class(class) => (1..=5).contains(&class),
        }
    }

    fn passes(self, status: u16) -> bool {
        match self {
            Self::Exact(expected) => status == expected,
            Self::Class(class) => status / 100 == class,
        }
    }

    fn named(self) -> String {
        match self {
            Self::Exact(status) => status.to_string(),
            Self::Class(class) => format!("{class}xx"),
        }
    }
}

/// The rules on the body. Every rule given must pass.
#[derive(Debug, Default)]
pub(crate) struct BodyRules {
    contains: Option<String>,
    regex: Option<regex_lite::Regex>,
    pointer: Option<(String, serde_json::Value)>,
}

impl BodyRules {
    pub(crate) fn parse(args: &NativeArgs) -> Result<Self, NativeError> {
        let regex = text(args, "body_regex")?
            .map(|pattern| {
                tumult_core::tool_policy::body_regex(&pattern).map_err(|_| {
                    NativeError::invalid_argument(
                        "body_regex",
                        format!(
                            "expected a regular expression of at most {} bytes that compiles \
                             within {} bytes",
                            tumult_core::tool_policy::BODY_REGEX_CAP,
                            tumult_core::tool_policy::BODY_REGEX_SIZE
                        ),
                    )
                })
            })
            .transpose()?;
        let pointer = text(args, "json_pointer")?;
        let equals = args.get("json_equals").cloned();
        let pointer = match (pointer, equals) {
            (Some(pointer), Some(equals)) if pointer.is_empty() || pointer.starts_with('/') => {
                Some((pointer, equals))
            }
            (None, None) => None,
            (Some(_), Some(_)) => {
                return Err(NativeError::invalid_argument(
                    "json_pointer",
                    "expected a JSON pointer that starts with /",
                ))
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err(NativeError::invalid_argument(
                    "json_equals",
                    "json_pointer and json_equals go together",
                ))
            }
        };
        Ok(Self {
            contains: text(args, "body_contains")?,
            regex,
            pointer,
        })
    }

    /// The rule the body does not pass, named; `None` when all pass.
    /// `body_contains` and `json_pointer` read the body in time linear in
    /// its length; `body_regex` sees only its first
    /// [`BODY_REGEX_WINDOW`](tumult_core::tool_policy::BODY_REGEX_WINDOW)
    /// bytes, as its time grows with the size of the pattern too.
    fn failed(&self, body: &[u8]) -> Option<&'static str> {
        let text = String::from_utf8_lossy(body);
        if self
            .contains
            .as_ref()
            .is_some_and(|needle| !text.contains(needle.as_str()))
        {
            return Some("body_contains");
        }
        let window = tumult_core::tool_policy::body_regex_window(body);
        if self
            .regex
            .as_ref()
            .is_some_and(|regex| !regex.is_match(&String::from_utf8_lossy(window)))
        {
            return Some("body_regex");
        }
        let (pointer, equals) = self.pointer.as_ref()?;
        let found = serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|json| json.pointer(pointer).cloned());
        (found.as_ref() != Some(equals)).then_some("json_pointer")
    }
}

impl Call {
    /// Whether `status` is one that `expect_status` takes.
    pub(crate) fn expects(&self, status: u16) -> bool {
        self.expect.iter().any(|rule| rule.passes(status))
    }

    /// The output of `answer` when it passes: its status is expected and
    /// its body passes each rule. Else why it does not, without the body.
    pub(crate) fn judge(&self, answer: &Answer, attempts: u32) -> Result<String, String> {
        if !self.expects(answer.status) {
            let expected: Vec<String> = self.expect.iter().map(|rule| rule.named()).collect();
            return Err(format!(
                "the response status {} is not the expected {}",
                answer.status,
                expected.join(" or ")
            ));
        }
        if let Some(rule) = self.body_rules.failed(&answer.body) {
            return Err(format!(
                "the response status {} is expected, and the body does not pass {rule}",
                answer.status
            ));
        }
        Ok(output(answer, attempts).to_string())
    }
}

/// The output of a call: the host and port, the status, the time, at most
/// [`BODY_SHOWN_CAP`] bytes of the body, the named response headers, and
/// the attempts of `wait_until`.
fn output(answer: &Answer, attempts: u32) -> serde_json::Value {
    let (shown, cut) = shown(&answer.body);
    let mut output = serde_json::json!({
        "host": answer.host,
        "port": answer.port,
        "status": answer.status,
        "time_ms": answer.time_ms,
        "body": shown,
        "body_truncated": cut,
    });
    if !answer.headers.is_empty() {
        output["headers"] = serde_json::json!(answer.headers);
    }
    if attempts > 1 {
        output["attempts"] = serde_json::json!(attempts);
    }
    output
}

/// At most [`BODY_SHOWN_CAP`] bytes of `body` as text, cut at the end of a
/// whole character, and whether it was cut.
fn shown(body: &[u8]) -> (String, bool) {
    let text = String::from_utf8_lossy(body);
    if text.len() <= BODY_SHOWN_CAP {
        return (text.into_owned(), false);
    }
    let end = (0..=BODY_SHOWN_CAP)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or_default();
    (text[..end].to_string(), true)
}
