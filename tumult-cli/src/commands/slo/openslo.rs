//! `slo export --openslo` and `slo import --openslo`: an SLO file as an
//! `OpenSLO` v1 document, and an `OpenSLO` v1 document as an SLO file. The
//! core converts the part of `OpenSLO` Tumult supports
//! (`SloDefinition::to_openslo` and `SloDefinition::from_openslo`). Both
//! read and write files only: no lake and no daemon.

use std::path::Path;

use anyhow::{anyhow, Context, Result};
use tumult_core::slo::SloDefinition;

/// `slo export --openslo`: write the SLO file `slo_path` as an `OpenSLO`
/// v1 document, to `out` or to stdout.
///
/// # Errors
///
/// Returns an error when the file cannot be read or is not a valid SLO,
/// or the document cannot be written.
pub fn cmd_slo_export(slo_path: &Path, out: Option<&Path>) -> Result<()> {
    let text = std::fs::read_to_string(slo_path)
        .with_context(|| format!("cannot read the SLO file {}", slo_path.display()))?;
    let slo = SloDefinition::from_yaml(&text)
        .map_err(|e| anyhow!("{} is not valid: {e}", slo_path.display()))?;
    let document = slo
        .to_openslo()
        .map_err(|e| anyhow!("cannot write the SLO {} as OpenSLO: {e}", slo.id()))?;
    emit(
        &document,
        &format!("the SLO {} as OpenSLO v1", slo.id()),
        out,
    )
}

/// `slo import --openslo`: read the `OpenSLO` v1 document at `path` as an
/// SLO file, to `out` or to stdout. A part of the document Tumult does
/// not read is refused, with the part it names.
///
/// # Errors
///
/// Returns an error when the file cannot be read, holds a part Tumult does
/// not read or an SLO that breaks a rule, or the SLO file cannot be
/// written.
pub fn cmd_slo_import(path: &Path, out: Option<&Path>) -> Result<()> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read the OpenSLO file {}", path.display()))?;
    let slo = SloDefinition::from_openslo(&text)
        .map_err(|e| anyhow!("{} is not an SLO Tumult reads: {e}", path.display()))?;
    let yaml = slo
        .to_yaml()
        .map_err(|e| anyhow!("cannot write the SLO {} as a file: {e}", slo.id()))?;
    emit(&yaml, &format!("the SLO {}", slo.id()), out)
}

/// Write `text` to `out` and say where, or print it as it is.
fn emit(text: &str, what: &str, out: Option<&Path>) -> Result<()> {
    let Some(out) = out else {
        crate::out!("{text}");
        return Ok(());
    };
    std::fs::write(out, text).with_context(|| format!("cannot write {}", out.display()))?;
    crate::outln!("wrote {what} to {}", out.display());
    Ok(())
}
