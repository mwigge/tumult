//! `roi` subcommand: the register of information of an org file.
//!
//! `export` reads the org file with the parser of the daemon and writes its
//! functions as template `B_06.01`, the table file a tool for the register
//! of information puts in an EBA report package. It opens no lake: the
//! `roi_code` of each function is in the file. `GET /api/roi/b_06.01.csv`
//! gives the same file for the org file of a daemon.

use std::path::Path;

use anyhow::{anyhow, Context, Result};
use tumult_compliance::dora::register;
use tumult_compliance::dora::roi::b0601;

/// `roi export`: write `B_06.01` of the org file at `path`, of the legal
/// entity `lei` or of all, to `out` or to stdout. Each warning goes to
/// stderr.
///
/// # Errors
///
/// Returns an error when the file cannot be read or the parser refuses it,
/// with every fault that stops the export, or when `out` cannot be
/// written. A refused export writes nothing.
pub fn cmd_roi_export(path: &Path, lei: Option<&str>, out: Option<&Path>) -> Result<()> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the org file {}", path.display()))?;
    let declared =
        register::parse(&text).map_err(|e| anyhow!("{} is not valid: {e}", path.display()))?;
    let export = b0601::export(&declared, lei).map_err(|faults| {
        anyhow!(
            "the function register of {} is not exported as B_06.01: {}\n  {}",
            path.display(),
            b0601::to_fix(faults.len()),
            faults.join("\n  ")
        )
    })?;
    for warning in &export.warnings {
        crate::errln!("warning: {warning}");
    }
    let Some(out) = out else {
        crate::out!("{}", export.csv());
        return Ok(());
    };
    std::fs::write(out, export.csv()).with_context(|| format!("cannot write {}", out.display()))?;
    crate::outln!("wrote B_06.01 to {}", out.display());
    Ok(())
}
