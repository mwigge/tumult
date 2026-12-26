//! The error of a call the server does not carry out.

use rmcp::model::{CallToolResult, ContentBlock};
use tumult_core::near::{did_you_mean, unknown_name};

/// Why a call was refused: a token, a role, an argument, a tool that is not
/// there. The caller reads it as the text of a result with `isError`, not as
/// a protocol error, which many clients show without its message.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CallToolError {
    #[error("{0}")]
    Refused(String),
    /// The reason an argument is refused, until the call gives the name of its
    /// tool: see [`Self::of_the_tool`].
    #[error("Tumult did not run this: {0}")]
    Argument(String),
}

impl CallToolError {
    pub(crate) fn from_message(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }

    /// The refusal of the arguments of a call for `reason`.
    pub(crate) fn invalid_arguments(reason: impl Into<String>) -> Self {
        Self::Argument(reason.into())
    }

    /// The refusal of the argument `name` for `reason`.
    pub(crate) fn invalid_argument(name: &str, reason: impl std::fmt::Display) -> Self {
        Self::Argument(format!("{name}: {reason}"))
    }

    /// This error in a call of `tool`. Every call goes through here, so no
    /// place that reads an argument has to know the tool.
    pub(crate) fn of_the_tool(self, tool: &str) -> Self {
        match self {
            Self::Argument(reason) => Self::Refused(format!("Tumult did not run {tool}: {reason}")),
            refused @ Self::Refused(_) => refused,
        }
    }

    /// The refusal of arguments that do not fit the ones of the tool, for
    /// `error`, the text of the reader. It speaks of arguments, not of the
    /// fields and variants of the code.
    pub(crate) fn unread_arguments(error: &str) -> Self {
        Self::Argument(in_plain_words(error))
    }

    pub(crate) fn unknown_tool(name: &str) -> Self {
        Self::Refused(format!("Unknown tool: {name}"))
    }
}

/// What `error` means to the one who gave the arguments, and what to do.
fn in_plain_words(error: &str) -> String {
    let missing = error
        .strip_prefix("missing field `")
        .and_then(|rest| rest.strip_suffix('`'));
    if let Some(name) = missing {
        return format!("it needs the argument `{name}`. Give it and call the tool again");
    }
    if let Some((name, known)) = unknown_name(error, "unknown field `") {
        if known.is_empty() {
            return format!("it has no argument `{name}`. It takes no arguments: leave it out");
        }
        return format!(
            "it has no argument `{name}`. {}It takes: {}",
            did_you_mean(name, known.iter().copied()),
            known.join(", ")
        );
    }
    if let Some((value, known)) = unknown_name(error, "unknown variant `") {
        return format!(
            "it does not take the value `{value}`. {}It takes: {}",
            did_you_mean(value, known.iter().copied()),
            known.join(", ")
        );
    }
    format!("an argument has a value of the wrong kind. The reader says: {error}")
}

impl From<CallToolError> for CallToolResult {
    fn from(error: CallToolError) -> Self {
        Self::error(vec![ContentBlock::text(error.to_string())])
    }
}

#[cfg(test)]
mod tests {
    use super::in_plain_words;

    #[test]
    fn what_the_reader_says_is_told_in_words_of_arguments() {
        for (error, said) in [
            (
                "missing field `path`",
                "it needs the argument `path`. Give it and call the tool again",
            ),
            (
                "unknown field `pth`, expected `path` or `limit`",
                "it has no argument `pth`. Did you mean 'path'? It takes: path, limit",
            ),
            (
                "unknown field `x`, there are no fields",
                "it has no argument `x`. It takes no arguments: leave it out",
            ),
            (
                "unknown variant `gamday`, expected one of `dr_test`, `gameday`, `evidence`",
                "it does not take the value `gamday`. Did you mean 'gameday'? It takes: dr_test, \
                 gameday, evidence",
            ),
            (
                "invalid type: map, expected a string",
                "an argument has a value of the wrong kind. The reader says: invalid type: map, \
                 expected a string",
            ),
        ] {
            assert_eq!(in_plain_words(error), said);
        }
    }
}
