use std::path::Path;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use tumult_core::types::Journal;

use super::ReportFormat;

mod escape;
pub(super) mod html;
mod junit;

#[cfg(test)]
pub(crate) use html::step_row;
pub(crate) use html::{generate_html_report, ReportFrame};
pub(crate) use junit::generate_junit_report;

use junit::generate_json_report;

// ── Report command ──────────────────────────────────────────

/// # Errors
///
/// Returns an error if the journal cannot be read or the report cannot be
/// written to disk.
#[must_use = "callers must handle report generation errors"]
pub fn cmd_report(
    journal_path: &Path,
    output: Option<&Path>,
    format: ReportFormat,
    trace_ui_base_arg: Option<&str>,
) -> Result<()> {
    use tumult_core::journal::read_journal;

    let journal = read_journal(journal_path)
        .with_context(|| format!("failed to read journal: {}", journal_path.display()))?;

    let stem = journal_path
        .file_stem()
        .unwrap_or_default()
        .to_str()
        .unwrap_or("report");
    let ext = match format {
        ReportFormat::Pdf => "pdf",
        ReportFormat::Junit => "xml",
        ReportFormat::Json => "json",
        ReportFormat::Html => "html",
    };
    let out_path = output.map_or_else(
        || std::path::PathBuf::from(format!("{stem}.{ext}")),
        std::path::Path::to_path_buf,
    );

    match format {
        ReportFormat::Junit => {
            let xml = generate_junit_report(&journal);
            write_report(&out_path, &xml)?;
            crate::outln!("Report generated: {}", out_path.display());
        }
        ReportFormat::Json => {
            let json = generate_json_report(&journal)?;
            write_report(&out_path, &json)?;
            crate::outln!("Report generated: {}", out_path.display());
        }
        ReportFormat::Html | ReportFormat::Pdf => {
            let html = html_report(&journal, journal_path, trace_ui_base_arg)?;

            if matches!(format, ReportFormat::Pdf) {
                // PDF: write HTML first, then note that wkhtmltopdf or browser print is needed
                write_report(&out_path.with_extension("html"), &html)?;
                crate::outln!(
                    "HTML generated: {}",
                    out_path.with_extension("html").display()
                );
                crate::outln!(
                    "To convert to PDF, use: wkhtmltopdf {} {}",
                    out_path.with_extension("html").display(),
                    out_path.display()
                );
                crate::outln!("Or open the HTML in a browser and print to PDF.");
            } else {
                write_report(&out_path, &html)?;
                crate::outln!("Report generated: {}", out_path.display());
            }
        }
    }

    Ok(())
}

/// Write `contents` to the report file `path`. A folder that is not there
/// is named, and the file too, rather than a bare error of the system.
///
/// # Errors
///
/// Returns an error naming the file when the folder of `path` is not
/// there or the write fails.
fn write_report(path: &Path, contents: &str) -> Result<()> {
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        if !folder.is_dir() {
            anyhow::bail!(
                "cannot write the report to {}: the folder {} does not exist",
                path.display(),
                folder.display()
            );
        }
    }
    std::fs::write(path, contents)
        .with_context(|| format!("cannot write the report to {}", path.display()))
}

/// The HTML report of the journal at `journal_path`.
fn html_report(
    journal: &Journal,
    journal_path: &Path,
    trace_ui_base_arg: Option<&str>,
) -> Result<String> {
    let source_hash = source_hash(journal_path)?;

    // The trace UI base resolves flag > env var, off by default. This is
    // the trace UI, NOT the OTLP ingest endpoint.
    let trace_ui_base = trace_ui_base_arg
        .map(str::to_string)
        .or_else(|| std::env::var("TUMULT_TRACE_UI_BASE").ok())
        .filter(|s| !s.is_empty());

    let frame = ReportFrame {
        trace_ui_base: trace_ui_base.as_deref(),
        source_hash: &source_hash,
        generated_at: generated_at(std::env::var("SOURCE_DATE_EPOCH").ok().as_deref())?,
    };
    Ok(generate_html_report(journal, &frame))
}

/// The time a report says it was generated at: the time `SOURCE_DATE_EPOCH`
/// gives, in seconds after the epoch, so that a report can be built again to
/// the byte, and the time it is now without one.
///
/// # Errors
///
/// Returns an error when `SOURCE_DATE_EPOCH` is no number of seconds that
/// is a time.
pub(crate) fn generated_at(source_date_epoch: Option<&str>) -> Result<DateTime<Utc>> {
    let Some(given) = source_date_epoch else {
        return Ok(Utc::now());
    };
    given
        .parse()
        .ok()
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .with_context(|| format!("SOURCE_DATE_EPOCH is not a number of seconds: {given}"))
}

/// The SHA-256 of the journal file, shown in the report as provenance. It is
/// the value `sha256sum` gives for the file and the one `tumult run` printed
/// when it wrote the journal.
///
/// # Errors
///
/// Returns an error when the journal cannot be read: a hash of nothing
/// would be presented as the provenance of a file that was never hashed.
pub(crate) fn source_hash(journal_path: &Path) -> Result<String> {
    let raw = std::fs::read(journal_path).with_context(|| {
        format!(
            "failed to read journal for its provenance hash: {}",
            journal_path.display()
        )
    })?;
    Ok(journal_sha256(&raw))
}

/// The SHA-256 of the bytes of a journal, in lower-case hex.
pub(crate) fn journal_sha256(raw: &[u8]) -> String {
    use sha2::Digest as _;
    use std::fmt::Write as _;

    let digest = sha2::Sha256::digest(raw);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Writing to a String cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
