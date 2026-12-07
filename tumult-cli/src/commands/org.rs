//! `org` subcommand: an offline check of an org file.
//!
//! `check` reads the file with the two parsers the daemon reads it with,
//! the org tree and the function register, and prints what it declares.
//! It opens no lake, so it works next to a running daemon. The daemon
//! checks a file sent to `POST /api/org` the same way.

use std::path::Path;

use anyhow::{anyhow, Context, Result};

/// `org check`: check the org file at `path` and print the number of its
/// units, assignments and functions, and each warning on stderr.
///
/// # Errors
///
/// Returns an error when the file cannot be read, or when either parser
/// refuses it, with the message of that parser.
pub fn cmd_org_check(path: &Path) -> Result<()> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the org file {}", path.display()))?;
    let counts = tumult_compliance::dora::register::check_org_file(&text)
        .map_err(|e| anyhow!("{} is not valid: {e}", path.display()))?;
    crate::outln!(
        "{} is valid: {} units, {} assignments, {} functions",
        path.display(),
        counts.units,
        counts.assignments,
        counts.functions
    );
    for warning in &counts.warnings {
        crate::errln!("warning: {warning}");
    }
    Ok(())
}
