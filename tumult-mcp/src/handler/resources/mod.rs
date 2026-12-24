//! MCP resources — workspace journals, experiments, and `GameDay` files.
//!
//! URI scheme (filenames only; no path separators, traversal rejected):
//!
//! - `tumult://journal/{filename}` — journal `.toon` files in the workspace
//!   root, read as the same JSON object `tumult_read_journal` returns
//!   (`{summary, journal}`; over 512 KiB the summary shape plus a note).
//! - `tumult://experiment/{filename}` — experiment `.toon` definitions,
//!   read as raw TOON text.
//! - `tumult://gameday/{filename}` — `.gameday.toon` campaign files, read
//!   as raw TOON text.
//!
//! Beside the files there are the facts of [`crate::facts::places`], each
//! with an address of its own.
//!
//! `resources/list` enumerates the workspace root (flat, matching the URI
//! scheme's filename-only addressing) and paginates with an opaque base64
//! cursor over the sorted entry offset.

mod cursor;
mod links;
mod uri;

use std::path::Path;

use rmcp::model::{ListResourcesResult, ReadResourceResult, Resource, ResourceContents};
use rmcp::ErrorData;

use crate::tools;

use super::TumultHandler;
use cursor::{decode_cursor, encode_cursor};
use uri::parse_resource_uri;

pub(crate) use links::{file_resource_link, workspace_resource_link};
pub(crate) use uri::{classify, ResourceKind};

/// Page size for `resources/list`.
pub(crate) const RESOURCES_PAGE_SIZE: usize = 100;

/// Maximum number of `resource_link` content items attached to a single
/// `tumult_list_journals` result.
pub(crate) const RESOURCE_LINKS_MAX: usize = 50;

// ── Handler logic (called from the ServerHandler impl) ────────

impl TumultHandler {
    /// One page of resources, starting at the offset encoded in `cursor` (or
    /// the beginning when absent): the files of the workspace, when `files`
    /// says the caller may read them, then the facts there is one of.
    pub(crate) fn list_resources_page(
        &self,
        cursor: Option<&str>,
        files: bool,
    ) -> Result<ListResourcesResult, ErrorData> {
        let offset = cursor.map(decode_cursor).transpose()?.unwrap_or(0);
        let mut all = if files {
            self.enumerate_workspace_resources()?
        } else {
            Vec::new()
        };
        all.extend(crate::facts::places::fixed_resources());
        let total = all.len();
        let end = total.min(offset.saturating_add(RESOURCES_PAGE_SIZE));
        let resources: Vec<Resource> = if offset >= total {
            Vec::new()
        } else {
            all.into_iter().take(end).skip(offset).collect()
        };
        let mut page = ListResourcesResult::with_all_items(resources);
        page.next_cursor = (end < total).then(|| encode_cursor(end));
        Ok(page)
    }

    /// Enumerate every `.toon` file directly in the workspace root (the
    /// same flat listing `tumult_list_journals` produces for the root),
    /// classified into journal/experiment/gameday resources and sorted by
    /// URI for stable pagination.
    fn enumerate_workspace_resources(&self) -> Result<Vec<Resource>, ErrorData> {
        let read_dir = std::fs::read_dir(&self.workspace_root).map_err(|e| {
            ErrorData::internal_error(format!("cannot read workspace root: {e}"), None)
        })?;
        let mut resources = Vec::new();
        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("toon") {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let kind = classify(&path);
            let mut resource = kind.resource(name);
            resource.size = entry.metadata().ok().map(|m| m.len());
            resources.push(resource);
        }
        resources.sort_by(|a, b| a.uri.cmp(&b.uri));
        Ok(resources)
    }

    /// Read one resource by `tumult://` URI. Journals come back as the
    /// `tumult_read_journal` JSON object; experiments and gamedays as raw
    /// file text. Everything else is a protocol error.
    pub(crate) fn read_resource_uri(&self, uri: &str) -> Result<ReadResourceResult, ErrorData> {
        let (kind, name) = parse_resource_uri(uri)?;
        let resolved = tools::safe_resolve_path(&self.workspace_root, name).map_err(|e| {
            ErrorData::invalid_params(format!("resource not found: {}", self.said_of(&e)), None)
        })?;
        let text = match kind {
            ResourceKind::Journal => journal_json_text(&resolved)?,
            ResourceKind::Experiment | ResourceKind::Gameday => std::fs::read_to_string(&resolved)
                .map_err(|e| {
                    ErrorData::invalid_params(format!("resource not readable: {e}"), None)
                })?,
        };
        // As the answer of a tool: over HTTP no folder of the server.
        let text = match self.host_paths() {
            Some(paths) => paths.hidden_in(&text),
            None => text,
        };
        Ok(ReadResourceResult::new(vec![ResourceContents::text(
            text, uri,
        )
        .with_mime_type(kind.mime_type())]))
    }

    /// `resource_link`s for the journal paths in a `tumult_list_journals`
    /// structured result, capped at [`RESOURCE_LINKS_MAX`].
    pub(crate) fn journal_page_links(
        &self,
        structured: &serde_json::Map<String, serde_json::Value>,
    ) -> Vec<Resource> {
        structured
            .get("items")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .take(RESOURCE_LINKS_MAX)
                    .map(|item| {
                        let path = Path::new(item);
                        workspace_resource_link(&self.workspace_root, classify(path), path)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Render a journal file the way `tumult_read_journal` (format=json) does:
/// a pretty `{summary, journal}` object. When that JSON exceeds the 512 KiB
/// text cap, return the summary shape plus an explanatory note instead —
/// truncated JSON would not parse.
fn journal_json_text(path: &Path) -> Result<String, ErrorData> {
    let path_str = path.to_str().ok_or_else(|| {
        ErrorData::internal_error("resource path contains non-UTF-8 characters", None)
    })?;
    let report = tools::read_journal(path_str, "json", false).map_err(|e| {
        ErrorData::invalid_params(format!("not a readable journal resource: {e}"), None)
    })?;
    let internal = |e: serde_json::Error| ErrorData::internal_error(e.to_string(), None);
    let full = serde_json::to_string_pretty(&serde_json::Value::Object(report.structured.clone()))
        .map_err(internal)?;
    if full.len() <= tools::MAX_TEXT_BYTES {
        return Ok(full);
    }
    let mut summary = serde_json::Map::new();
    if let Some(value) = report.structured.get("summary") {
        summary.insert("summary".into(), value.clone());
    }
    summary.insert(
        "note".into(),
        serde_json::Value::String(format!(
            "full journal JSON is {} bytes, over the 512 KiB resource cap; returning the \
             summary only — use the tumult_read_journal tool (summary=true) or read the raw file",
            full.len()
        )),
    );
    serde_json::to_string_pretty(&serde_json::Value::Object(summary)).map_err(internal)
}

#[cfg(test)]
mod tests;
