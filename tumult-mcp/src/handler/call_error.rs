//! The error of a call the server does not carry out.

use rmcp::model::{CallToolResult, ContentBlock};

/// Why a call was refused: a token, a role, an argument, a tool that is not
/// there. The caller reads it as the text of a result with `isError`, not as
/// a protocol error, which many clients show without its message.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CallToolError {
    #[error("{0}")]
    Refused(String),
    /// The reason an argument is refused, until the call gives the name of its
    /// tool: see [`Self::of_the_tool`].
    #[error("Invalid arguments: {0}")]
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
            Self::Argument(reason) => {
                Self::Refused(format!("Invalid arguments for tool '{tool}': {reason}"))
            }
            refused @ Self::Refused(_) => refused,
        }
    }

    pub(crate) fn unknown_tool(name: &str) -> Self {
        Self::Refused(format!("Unknown tool: {name}"))
    }
}

impl From<CallToolError> for CallToolResult {
    fn from(error: CallToolError) -> Self {
        Self::error(vec![ContentBlock::text(error.to_string())])
    }
}
