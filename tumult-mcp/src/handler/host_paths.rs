//! What an answer says of the folders of the server to a caller over HTTP.
//!
//! Over stdio the server runs on the machine of its user, and a full path
//! helps. Over HTTP the caller is on another machine: an answer names a file
//! of the workspace by its path in the workspace, which every tool takes, and
//! no folder of the host.

use std::path::Path;

use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::Value;

/// The folders and files of a server that its answers can name, each with the
/// words that a remote caller reads instead.
pub(super) struct HostPaths(Vec<(String, &'static str)>);

impl HostPaths {
    /// The paths of a server with this workspace, lake and home folder. An
    /// answer names a path as it was given or with its links followed, so
    /// both count. The root folder hides nothing.
    pub(super) fn of(workspace: &Path, lake: &Path, home: Option<&Path>) -> Self {
        let named = [
            (Some(workspace), "the workspace"),
            (Some(lake), "the lake of the server"),
            (lake.parent(), "the folder of the lake"),
            (home, "the home folder of the server"),
        ];
        let mut paths = Vec::new();
        for (path, words) in named {
            let Some(path) = path else { continue };
            let followed = path.canonicalize().ok();
            for form in std::iter::once(path).chain(followed.as_deref()) {
                let form = form.to_string_lossy();
                let form = form.trim_end_matches('/');
                if form.starts_with('/') {
                    paths.push((form.to_string(), words));
                }
            }
        }
        // The longest first: the lake may be in the workspace, and the
        // workspace in the home folder.
        paths.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
        Self(paths)
    }

    /// `text` without these paths. A file in one of them keeps its path
    /// from there on.
    pub(super) fn hidden_in(&self, text: &str) -> String {
        self.0.iter().fold(text.to_string(), |text, (path, words)| {
            without(&text, path, words)
        })
    }

    /// `result` with these paths hidden in all it says.
    pub(super) fn hidden_in_result(&self, mut result: CallToolResult) -> CallToolResult {
        for block in &mut result.content {
            match block {
                ContentBlock::Text(said) => said.text = self.hidden_in(&said.text),
                ContentBlock::ResourceLink(link) => link.uri = self.hidden_in_link(&link.uri),
                _ => {}
            }
        }
        if let Some(facts) = &mut result.structured_content {
            self.hide_in_value(facts);
        }
        result
    }

    /// The address `uri` of a file, with the workspace as the root folder:
    /// a client reads it as a whole address.
    fn hidden_in_link(&self, uri: &str) -> String {
        let Some(path) = uri.strip_prefix("file://") else {
            return self.hidden_in(uri);
        };
        format!("file:///{}", self.hidden_in(path).trim_start_matches('/'))
    }

    fn hide_in_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.hidden_in(text),
            Value::Array(items) => items.iter_mut().for_each(|item| self.hide_in_value(item)),
            Value::Object(fields) => fields
                .values_mut()
                .for_each(|field| self.hide_in_value(field)),
            _ => {}
        }
    }
}

/// `text` with each whole `path` in it as `words`, or left out before the
/// rest of a longer path. `/ws` is no part of `/ws-2` or `/srv/ws`.
fn without(text: &str, path: &str, words: &str) -> String {
    let in_a_name = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut said = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(path) {
        let (before, found) = rest.split_at(at);
        said.push_str(before);
        let after = &found[path.len()..];
        if said.ends_with(in_a_name) || after.starts_with(in_a_name) {
            said.push_str(path);
            rest = after;
            continue;
        }
        let file = after
            .strip_prefix('/')
            .filter(|file| file.starts_with(|c: char| in_a_name(c) || c == '.'));
        if file.is_none() {
            said.push_str(words);
        }
        rest = file.unwrap_or(after);
    }
    said.push_str(rest);
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> HostPaths {
        HostPaths::of(
            Path::new("/srv/no-such/ws"),
            Path::new("/srv/no-such/ws/data/lake.duckdb"),
            Some(Path::new("/srv/no-such")),
        )
    }

    #[test]
    fn an_error_names_a_file_by_its_path_in_the_workspace() {
        for (said, hidden) in [
            (
                "cannot read /srv/no-such/ws/a/b.toon: gone",
                "cannot read a/b.toon: gone",
            ),
            ("in \"/srv/no-such/ws\"", "in \"the workspace\""),
            ("in /srv/no-such/ws/", "in the workspace/"),
            (
                "no store at /srv/no-such/ws/data/lake.duckdb",
                "no store at the lake of the server",
            ),
            (
                "/srv/no-such/ws/data/lake.duckdb.wal",
                "the lake of the server.wal",
            ),
            ("/srv/no-such/ws/data/x", "x"),
            ("/srv/no-such/.tumult/policy.toon", ".tumult/policy.toon"),
            ("/srv/no-such/ws/a and /srv/no-such/ws/b", "a and b"),
            ("nothing of the host", "nothing of the host"),
        ] {
            assert_eq!(paths().hidden_in(said), hidden);
        }
    }

    #[test]
    fn the_link_of_a_file_has_the_workspace_as_its_root() {
        for (uri, hidden) in [
            ("file:///srv/no-such/ws/a/r.json", "file:///a/r.json"),
            ("tumult://journal/j.toon", "tumult://journal/j.toon"),
            ("file:///elsewhere/r.json", "file:///elsewhere/r.json"),
        ] {
            assert_eq!(paths().hidden_in_link(uri), hidden);
        }
    }

    #[test]
    fn a_path_that_only_begins_or_ends_alike_stays() {
        let paths = HostPaths::of(Path::new("/ws"), Path::new("lake.duckdb"), None);
        for said in ["/ws-2/a", "/ws2", "/srv/ws/a", "/ws_old"] {
            assert_eq!(paths.hidden_in(said), said);
        }
        assert_eq!(paths.hidden_in("/ws2 and /ws/a"), "/ws2 and a");
    }

    #[test]
    fn the_root_folder_hides_nothing() {
        let paths = HostPaths::of(
            Path::new("/"),
            Path::new("/lake.duckdb"),
            Some(Path::new("/")),
        );
        assert_eq!(paths.hidden_in("a / b /etc/x"), "a / b /etc/x");
        assert_eq!(
            paths.hidden_in("at /lake.duckdb"),
            "at the lake of the server"
        );
    }

    #[test]
    fn every_part_of_a_result_hides_them() {
        let mut result = CallToolResult::error(vec![ContentBlock::text("at /srv/no-such/ws/a")]);
        result.structured_content =
            Some(serde_json::json!({ "a": ["/srv/no-such/ws/b"], "n": 1, "c": "/srv/no-such/ws" }));
        let said = serde_json::to_value(paths().hidden_in_result(result)).unwrap();
        assert_eq!(said["content"][0]["text"], "at a");
        assert_eq!(
            said["structuredContent"],
            serde_json::json!({ "a": ["b"], "n": 1, "c": "the workspace" })
        );
    }
}
