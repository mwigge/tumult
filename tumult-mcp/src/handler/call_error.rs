//! The error of a call the server does not carry out.

use rmcp::model::{CallToolResult, ContentBlock};

/// Why a call was refused: a token, a role, an argument, a tool that is not
/// there. The caller reads it as the text of a result with `isError`, not as
/// a protocol error, which many clients show without its message.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct CallToolError(String);

impl CallToolError {
    pub(crate) fn from_message(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The refusal of the argument `name`, or of what `name` stands for.
    pub(crate) fn invalid_arguments(name: &str, reason: Option<String>) -> Self {
        let reason = reason.unwrap_or_else(|| "no additional details provided".into());
        Self(format!("Invalid arguments for tool '{name}': {reason}"))
    }

    pub(crate) fn unknown_tool(name: &str) -> Self {
        Self(format!("Unknown tool: {name}"))
    }
}

impl From<CallToolError> for CallToolResult {
    fn from(error: CallToolError) -> Self {
        Self::error(vec![ContentBlock::text(error.0)])
    }
}
