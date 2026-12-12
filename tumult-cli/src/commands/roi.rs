//! `roi` subcommand: the register of information.
//!
//! `export` reads the org file with the parser of the daemon and writes its
//! functions as template `B_06.01`, the table file a tool for the register
//! of information puts in an EBA report package. It opens no lake: the
//! `roi_code` of each function is in the file. `GET /api/roi/b_06.01.csv`
//! gives the same file for the org file of a daemon.
//!
//! `import` sends the register an entity files to the daemon,
//! `POST /api/roi/imports`, with the URL and the token of `tumult manual`.
//! It never opens the lake: the daemon reads and checks the file and keeps
//! the import. A folder is packed into a zip first, under the same limits
//! and rules the daemon holds a zip to. It prints which import is the
//! register in force after it.
//!
//! `remove` removes an import, `DELETE /api/roi/imports/{id}`, and prints
//! which import is the register in force after it.
//!
//! `reconcile` prints `GET /api/roi/reconciliation`: the register in force
//! of each legal entity set against the external peers its functions
//! reach, as the daemon sees them.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use tumult_compliance::dora::register;
use tumult_compliance::dora::roi::b0601;
use tumult_compliance::dora::roi::import::{pack_folder, Limits};

use super::gate::encode_segment;
use super::manual::Daemon;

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

/// The name and the bytes `tumult roi import` sends for `path`: a folder
/// packed into a zip, else the file as it is.
fn upload(path: &Path) -> Result<(String, Vec<u8>)> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if path.is_dir() {
        let bytes = pack_folder(path, &Limits::DEFAULT)
            .map_err(|e| anyhow!("the folder {} is not imported: {e}", path.display()))?;
        return Ok((format!("{name}.zip"), bytes));
    }
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok((name, bytes))
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or("-")
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The import `in_force` names, in words: its id, its file and its
/// reference date.
fn named(in_force: &Value) -> String {
    format!(
        "import {} ({}, reference date {})",
        text_of(&in_force["import_id"]),
        text_of(&in_force["file_name"]),
        text_of(&in_force["ref_date"])
    )
}

/// Whether the import of `answer` is the register in force, in words.
fn in_force_words(answer: &Value) -> String {
    let in_force = &answer["in_force"];
    if in_force["import_id"] == answer["import_id"] {
        return "it is the register in force".to_owned();
    }
    format!("not in force: {} is the register in force", named(in_force))
}

/// An import answer as text.
fn imported(answer: &Value) -> String {
    let mut text = String::new();
    let file = text_of(&answer["file_name"]);
    let id = text_of(&answer["import_id"]);
    let lei = text_of(&answer["lei"]);
    if answer["outcome"] == "duplicate" {
        let _ = writeln!(
            text,
            "{file} was imported for {lei} before, as {id}: no row added, sent again now"
        );
    } else {
        let _ = writeln!(text, "{file} imported for {lei} as {id}");
    }
    let _ = writeln!(text, "{}", in_force_words(answer));
    let _ = writeln!(
        text,
        "scope {}, reference date {}, module {}",
        text_of(&answer["scope"]),
        text_of(&answer["ref_date"]),
        text_of(&answer["module"])
    );
    let rows = &answer["rows"];
    let counts: Vec<String> = ["b_06.01", "b_05.01", "b_02.02", "b_07.01"]
        .iter()
        .map(|table| format!("{table} {}", rows[table]))
        .collect();
    let _ = writeln!(text, "rows: {}", counts.join(", "));
    let redacted = answer["redacted_rows"].as_u64().unwrap_or_default();
    if redacted > 0 {
        let _ = writeln!(text, "personal data removed from {redacted} rows");
    }
    let skipped: Vec<&str> = items(&answer["skipped"]).iter().map(text_of).collect();
    if !skipped.is_empty() {
        let _ = writeln!(text, "not kept: {}", skipped.join(", "));
    }
    for warning in items(&answer["warnings"]) {
        let _ = writeln!(text, "warning: {}", text_of(warning));
    }
    text
}

/// `roi import <path>`: send the register at `path` to the daemon and
/// print what it kept.
///
/// # Errors
///
/// Returns an error when the file cannot be read, the folder is refused,
/// or the daemon refuses the import.
pub async fn cmd_roi_import(
    daemon: &Daemon,
    path: &Path,
    lei: Option<&str>,
    json: bool,
) -> Result<()> {
    let (name, bytes) = upload(path)?;
    let mut query = vec![("name", name)];
    query.extend(lei.map(|lei| ("lei", lei.to_owned())));
    let answer = daemon.post_file("/api/roi/imports", &query, bytes).await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
        return Ok(());
    }
    crate::out!("{}", imported(&answer));
    Ok(())
}

/// A removal answer as text.
fn removed(answer: &Value) -> String {
    let lei = text_of(&answer["lei"]);
    let id = text_of(&answer["import_id"]);
    let mut text = format!("removed import {id} of {lei}\n");
    let in_force = &answer["in_force"];
    if in_force.is_null() {
        let _ = writeln!(text, "no register of {lei} is imported now");
        return text;
    }
    let _ = writeln!(text, "the register in force is now {}", named(in_force));
    text
}

/// `roi remove <import_id>`: remove the import from the lake of the daemon
/// and print which import is the register in force after it.
///
/// # Errors
///
/// Returns an error when the daemon cannot be reached or refuses the
/// removal, such as for an import it does not keep.
pub async fn cmd_roi_remove(daemon: &Daemon, import_id: &str, json: bool) -> Result<()> {
    let path = format!("/api/roi/imports/{}", encode_segment(import_id));
    let answer = daemon.delete(&path, &[]).await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
        return Ok(());
    }
    crate::out!("{}", removed(&answer));
    Ok(())
}

/// How the register covers one peer of a reconciliation, in words.
fn cover_words(peer: &Value) -> String {
    match text_of(&peer["cover"]) {
        "provider" => {
            let provider = &peer["provider"];
            let code = text_of(&provider["code"]);
            match provider["name"].as_str() {
                Some(name) => format!("provider {code} ({name})"),
                None => format!("provider {code}"),
            }
        }
        "own" => "your own".to_owned(),
        _ => {
            let bound: Vec<&str> = items(&peer["bound_to"]).iter().map(text_of).collect();
            let mut words = "not in the register".to_owned();
            if !bound.is_empty() {
                let _ = write!(
                    words,
                    ", bound to {} which B_05.01 does not list",
                    bound.join(", ")
                );
            }
            format!("{words}, risk {}", text_of(&peer["risk_id"]))
        }
    }
}

/// A reconciliation answer as text.
fn reconciled(answer: &Value) -> String {
    let entities = items(&answer["reconciliations"]);
    if entities.is_empty() {
        return "no register of information is imported, so nothing is reconciled\n".to_owned();
    }
    let mut text = String::new();
    for entity in entities {
        let _ = writeln!(
            text,
            "{}: the register of {}, import {}",
            text_of(&entity["lei"]),
            text_of(&entity["ref_date"]),
            text_of(&entity["import_id"])
        );
        let peers = items(&entity["peers"]);
        for peer in peers {
            let functions: Vec<String> = items(&peer["functions"])
                .iter()
                .map(|f| format!("{} ({})", text_of(&f["id"]), text_of(&f["tier"])))
                .collect();
            let _ = writeln!(
                text,
                "  {}: {}; reached by {}",
                text_of(&peer["peer"]),
                cover_words(peer),
                functions.join(", ")
            );
        }
        let _ = writeln!(
            text,
            "{} of {} peers not in the register",
            entity["findings"],
            peers.len()
        );
    }
    text
}

/// `roi reconcile`: print how the daemon reconciles the register in force
/// of each legal entity, or of `lei` alone.
///
/// # Errors
///
/// Returns an error when the daemon cannot be reached or refuses the read.
pub async fn cmd_roi_reconcile(daemon: &Daemon, lei: Option<&str>, json: bool) -> Result<()> {
    let query: Vec<(&str, String)> = lei.map(|lei| ("lei", lei.to_owned())).into_iter().collect();
    let answer = daemon.get("/api/roi/reconciliation", &query).await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
        return Ok(());
    }
    crate::out!("{}", reconciled(&answer));
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Each cover reads as its own words: a provider by its code and its
    /// name when the register keeps one, a peer of your own, and a peer
    /// bound to a provider the register does not list.
    #[test]
    fn each_cover_of_a_peer_reads_in_its_own_words() {
        let reached = json!([{ "id": "cif-0002", "tier": "other" }]);
        let answer = json!({ "reconciliations": [{
            "lei": "529900T8BM49AURSDO55",
            "ref_date": "2026-12-31",
            "import_id": "imp-1",
            "findings": 1,
            "peers": [
                { "peer": "card-gateway", "cover": "provider", "functions": reached,
                  "provider": { "code": "549300CLOUDPROVIDR38", "name": "Cloud Provider GmbH" } },
                { "peer": "mail-api", "cover": "provider", "functions": reached,
                  "provider": { "code": "549300MAILPROVIDER55", "name": null } },
                { "peer": "payments-db", "cover": "own", "functions": reached },
                { "peer": "ledger-api", "cover": "not_in_register", "functions": reached,
                  "bound_to": ["549300GONEPROVIDER77"], "risk_id": "r_1" },
            ],
        }]});

        assert_eq!(
            reconciled(&answer),
            "529900T8BM49AURSDO55: the register of 2026-12-31, import imp-1\n  \
             card-gateway: provider 549300CLOUDPROVIDR38 (Cloud Provider GmbH); reached by \
             cif-0002 (other)\n  \
             mail-api: provider 549300MAILPROVIDER55; reached by cif-0002 (other)\n  \
             payments-db: your own; reached by cif-0002 (other)\n  \
             ledger-api: not in the register, bound to 549300GONEPROVIDER77 which B_05.01 \
             does not list, risk r_1; reached by cif-0002 (other)\n\
             1 of 4 peers not in the register\n"
        );
    }
}
