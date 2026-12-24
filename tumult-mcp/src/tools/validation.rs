//! Input validation and path-safety helpers for MCP tools.

use std::path::{Path, PathBuf};

use crate::error::ToolError;

/// Keywords that introduce a write or schema/configuration change. Rejected
/// as standalone tokens anywhere in the query, since `DuckDB` allows DML/DDL
/// after a leading `WITH` CTE (e.g. `WITH x AS (SELECT 1) INSERT INTO ...`).
const FORBIDDEN_SQL_KEYWORDS: &[&str] = &[
    "INSERT", "UPDATE", "DELETE", "CREATE", "DROP", "ALTER", "ATTACH", "DETACH", "COPY", "EXPORT",
    "IMPORT", "INSTALL", "LOAD", "PRAGMA", "SET", "CALL", "VACUUM", "TRUNCATE",
];

/// `DuckDB` table functions and extension entry points that reach the host
/// filesystem, the network, or another database. A plain `SELECT` stays
/// read-only against the store, but `SELECT * FROM read_text('/etc/passwd')`
/// reads arbitrary host files and `INSTALL httpfs` loads remote extensions —
/// so these tokens are rejected exactly like the DML/DDL keywords above.
const FORBIDDEN_SQL_FUNCTIONS: &[&str] = &[
    "READ_TEXT",
    "READ_CSV",
    "READ_PARQUET",
    "READ_JSON",
    "READ_BLOB",
    "GLOB",
    "SQLITE_SCAN",
    "PARQUET_SCAN",
    "CSV_SCAN",
    "JSON_SCAN",
    "HTTPFS",
    "EXPORT_DATABASE",
    "IMPORT_DATABASE",
];

/// Validate that a SQL query is read-only (SELECT or WITH only).
///
/// Prevents SQL injection by rejecting any query that does not start
/// with SELECT or WITH (e.g., DROP, INSERT, UPDATE, DELETE, CREATE), any
/// query containing more than one statement (stacked statements via `;`),
/// any query containing a write/DDL keyword as a standalone token (to
/// catch DML smuggled in after a `WITH` CTE), and any query naming a
/// filesystem/extension table function (e.g. `read_text`, `glob`,
/// `parquet_scan`, `httpfs`) that would escape the store onto the host.
///
/// The token scan is deliberately quote-insensitive: a forbidden token
/// inside a string literal also rejects the query. That trades a rare
/// false positive (a literal naming such a function) for never missing a
/// smuggled call — the safe direction for a viewer-facing query tool.
///
/// This list is a second layer. It misses calls like `read_csv_auto` or a
/// quoted path in `FROM`, so the analyze tools also turn off the external
/// access of their store
/// ([`tumult_lake::AnalyticsStore::deny_external_access`]).
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] if the query does not start with
/// `SELECT` or `WITH`, contains more than one statement, or contains a
/// forbidden keyword or table function.
pub fn validate_select_only(query: &str) -> Result<(), ToolError> {
    let trimmed = query.trim();
    let normalized = trimmed.to_uppercase();
    if !(normalized.starts_with("SELECT") || normalized.starts_with("WITH")) {
        return Err(ToolError::InvalidInput(format!(
            "only SELECT/WITH queries are allowed, got: {}",
            normalized.split_whitespace().next().unwrap_or("(empty)")
        )));
    }

    let without_trailing_semicolons =
        trimmed.trim_end_matches(|c: char| c.is_whitespace() || c == ';');
    if without_trailing_semicolons.contains(';') {
        return Err(ToolError::InvalidInput(
            "only a single statement is allowed (no `;`-separated statements)".into(),
        ));
    }

    for token in normalized.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if FORBIDDEN_SQL_KEYWORDS.contains(&token) || FORBIDDEN_SQL_FUNCTIONS.contains(&token) {
            return Err(ToolError::InvalidInput(format!(
                "query contains a forbidden keyword: {token}"
            )));
        }
    }

    Ok(())
}

/// Validate that an action or probe name contains only safe characters.
///
/// Allowed characters: ASCII alphanumerics, hyphens (`-`), underscores (`_`),
/// and dots (`.`).  This whitelist prevents SQL injection when the name is
/// interpolated into a query string (e.g., in the `coverage` tool).
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] if the name is empty or contains any
/// character outside the allowed set.
pub fn validate_action_name(name: &str) -> Result<(), ToolError> {
    if name.is_empty() {
        return Err(ToolError::InvalidInput(
            "action name must not be empty".into(),
        ));
    }
    if name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        Ok(())
    } else {
        Err(ToolError::InvalidInput(format!(
            "action name contains invalid characters: {name:?}"
        )))
    }
}

/// Resolve a user-supplied path safely within a base directory.
///
/// Joins `base` with `user_path`, canonicalizes the result, and verifies
/// the resolved path is still within `base`. This prevents directory
/// traversal attacks (e.g., `../../etc/passwd`).
///
/// # Errors
///
/// Returns [`ToolError::Outside`] if the path leaves the base directory,
/// whether something is there or not, and [`ToolError::Path`] if it cannot
/// be canonicalized inside it.
pub fn safe_resolve_path(base: &Path, user_path: impl AsRef<Path>) -> Result<PathBuf, ToolError> {
    let user_path = user_path.as_ref();
    contained(base, user_path, user_path, not_resolved)
}

/// `path` inside `base`, with each link followed. An error names it as
/// `named`, the way the caller wrote it.
///
/// It goes from folder to folder from `base` on, and stops at the first step
/// out of it: nothing outside is looked at, so no answer tells what is there.
///
/// `failed` words an error of the file system.
fn contained(
    base: &Path,
    path: &Path,
    named: &Path,
    failed: fn(&str, &std::io::Error) -> String,
) -> Result<PathBuf, ToolError> {
    let real = base
        .canonicalize()
        .map_err(|e| ToolError::Path(format!("the workspace of the server cannot be read: {e}")))?;
    let outside = || ToolError::Outside(named.display().to_string());
    let failed =
        |error: std::io::Error| ToolError::Path(failed(&named.display().to_string(), &error));
    // A full path has to begin as the workspace does, by either of its names.
    let from_the_base = |path: &Path| -> Option<PathBuf> {
        if path.is_relative() {
            return Some(path.to_path_buf());
        }
        [base, &real]
            .iter()
            .find_map(|base| path.strip_prefix(base).ok())
            .map(Path::to_path_buf)
    };
    let path = from_the_base(path).ok_or_else(outside)?;
    if leads_out(&path) {
        return Err(outside());
    }
    let mut ahead = parts_of(&path);
    let mut here = real.clone();
    let mut links = 0;
    while let Some(part) = ahead.pop() {
        if part == Path::new("..") {
            if here == real {
                return Err(outside());
            }
            here.pop();
            continue;
        }
        let next = here.join(&part);
        if !next.symlink_metadata().map_err(failed)?.is_symlink() {
            here = next;
            continue;
        }
        links += 1;
        if links > MAX_LINKS {
            return Err(ToolError::Path(format!(
                "the path {} cannot be read: its links lead in a circle",
                named.display()
            )));
        }
        let to = next.read_link().map_err(failed)?;
        if to.is_absolute() {
            here.clone_from(&real);
        }
        ahead.extend(parts_of(&from_the_base(&to).ok_or_else(outside)?));
    }
    Ok(here)
}

/// Whether the text of the relative `path` leaves the folder it starts in.
fn leads_out(path: &Path) -> bool {
    use std::path::Component;
    let mut depth = 0_i64;
    path.components().any(|part| {
        depth += match part {
            Component::Normal(_) => 1,
            Component::ParentDir => -1,
            _ => 0,
        };
        depth < 0
    })
}

/// The most links that one path follows, as on Linux.
const MAX_LINKS: usize = 40;

/// The parts of the relative `path`, the first one last.
fn parts_of(path: &Path) -> Vec<PathBuf> {
    use std::path::Component;
    path.components()
        .rev()
        .filter(|part| matches!(part, Component::Normal(_) | Component::ParentDir))
        .map(|part| PathBuf::from(part.as_os_str()))
        .collect()
}

/// Why the path that a caller wrote as `named` names nothing in the
/// workspace.
fn not_resolved(named: &str, error: &std::io::Error) -> String {
    if error.kind() != std::io::ErrorKind::NotFound {
        return format!("the path {named} cannot be read: {error}");
    }
    format!(
        "there is no file at {named}: check the name. tumult_list_experiments and \
         tumult_list_journals list the files of the workspace"
    )
}

/// Resolve a user-supplied *output* path safely within a base directory.
///
/// Unlike [`safe_resolve_path`], the leaf component is allowed to not exist
/// yet (the caller intends to create it). The parent directory is
/// canonicalized and verified to be within `base`, and the leaf name is
/// validated to be a plain file name (no `..`, no separators, no null
/// bytes). If the path already exists — including as a dangling symlink —
/// it is resolved via [`safe_resolve_path`] so symlink escapes are caught
/// and the caller can report its own already-exists error.
///
/// # Errors
///
/// Returns [`ToolError::Outside`] if the path leaves the base directory, and
/// [`ToolError::Path`] if it contains a null byte, has no valid file name, or
/// its parent cannot be canonicalized.
pub fn safe_resolve_output_path(base: &Path, user_path: &str) -> Result<PathBuf, ToolError> {
    if user_path.contains('\0') {
        return Err(ToolError::Path(
            "the path holds a null byte, and no file name can".into(),
        ));
    }
    let given = Path::new(user_path);
    // `file_name()` returns None for paths ending in `..` or a root,
    // rejecting traversal in the leaf component.
    let (Some(parent), Some(file_name)) = (given.parent(), given.file_name()) else {
        // A path that leads out is told as such, whatever its end.
        contained(base, given, given, not_resolved)?;
        return Err(ToolError::Path(format!(
            "{user_path} names no file: give a path that ends in a file name"
        )));
    };
    let written = contained(base, parent, given, no_folder)?.join(file_name);
    // Existing entries (including dangling symlinks) go through the strict
    // resolver: symlink escapes are rejected there, and callers that require
    // a fresh file surface their own already-exists error on the result.
    if written.symlink_metadata().is_ok() {
        return contained(base, &written, given, not_resolved);
    }
    Ok(written)
}

/// Why the folder of the file that a caller wrote as `named` cannot be used.
fn no_folder(named: &str, error: &std::io::Error) -> String {
    if error.kind() != std::io::ErrorKind::NotFound {
        return not_resolved(named, error);
    }
    format!(
        "there is no folder for {named}: make the folder first, or give a path in one that is there"
    )
}

/// Whether `path`, already resolved, is `lake` or a file `DuckDB` keeps next
/// to it: the name of the lake with an ending, such as `.wal`. The lake need
/// not be there yet, and may be a link: both its names count.
#[must_use]
pub fn is_file_of_lake(path: &Path, lake: &Path) -> bool {
    let folder_resolved = || Some(lake.parent()?.canonicalize().ok()?.join(lake.file_name()?));
    let names = [folder_resolved(), lake.canonicalize().ok()];
    names.into_iter().flatten().any(|lake| {
        let (Some(name), Some(lake_name)) = (path.file_name(), lake.file_name()) else {
            return false;
        };
        let ending = name
            .as_encoded_bytes()
            .strip_prefix(lake_name.as_encoded_bytes());
        path.parent() == lake.parent()
            && ending.is_some_and(|ending| ending.is_empty() || ending.starts_with(b"."))
    })
}

#[cfg(test)]
mod tests;
