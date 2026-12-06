//! A command line that asks for something the command cannot do: the
//! process exits `2`, as for a flag clap refuses.

/// The exit code of a usage error.
pub const EXIT_USAGE: i32 = 2;

/// A usage error found after the flags were parsed, such as two flags that
/// do not go together. Its message names the flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

/// A usage error with `message`, as an `anyhow` error.
pub fn usage_error(message: impl Into<String>) -> anyhow::Error {
    UsageError(message.into()).into()
}
