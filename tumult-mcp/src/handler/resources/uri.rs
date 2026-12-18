//! Resource kinds and the `tumult://{kind}/{filename}` URI scheme.

use std::path::Path;

use rmcp::{model::Resource, ErrorData};

use crate::tools;

/// URI prefix shared by every Tumult resource.
const URI_PREFIX: &str = "tumult://";

/// Kind of a workspace resource, deciding its URI scheme tail and MIME type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResourceKind {
    /// Experiment journal — served as JSON (`tumult://journal/…`).
    Journal,
    /// Experiment definition — served as raw TOON (`tumult://experiment/…`).
    Experiment,
    /// `GameDay` campaign — served as raw TOON (`tumult://gameday/…`).
    Gameday,
}

impl ResourceKind {
    /// URI path segment between `tumult://` and the file name.
    fn uri_kind(self) -> &'static str {
        match self {
            Self::Journal => "journal",
            Self::Experiment => "experiment",
            Self::Gameday => "gameday",
        }
    }

    /// MIME type of the content `resources/read` returns for this kind:
    /// journals are rendered as JSON, everything else is raw TOON text.
    pub(super) fn mime_type(self) -> &'static str {
        match self {
            Self::Journal => "application/json",
            Self::Experiment | Self::Gameday => "application/toon",
        }
    }

    /// Human-readable blurb shown in `resources/list` for this kind.
    fn description(self) -> &'static str {
        match self {
            Self::Journal => "Tumult experiment journal (read as JSON: {summary, journal}).",
            Self::Experiment => "Tumult experiment definition (raw TOON).",
            Self::Gameday => "Tumult GameDay campaign definition (raw TOON).",
        }
    }

    /// The resource of this kind for the file `name` in the workspace root.
    pub(super) fn resource(self, name: &str) -> Resource {
        Resource::new(format!("{URI_PREFIX}{}/{name}", self.uri_kind()), name)
            .with_description(self.description())
            .with_mime_type(self.mime_type())
    }
}

/// Classify a workspace `.toon` file the way the list tools do (see
/// `tools::toon_kind`).
pub(crate) fn classify(path: &Path) -> ResourceKind {
    match tools::toon_kind(path) {
        tools::ToonKind::Journal => ResourceKind::Journal,
        tools::ToonKind::Experiment => ResourceKind::Experiment,
        tools::ToonKind::Gameday => ResourceKind::Gameday,
    }
}

/// Parse a `tumult://{kind}/{filename}` URI. The filename tail must be a
/// plain `.toon` file name — separators, traversal components, and unknown
/// kinds/schemes are protocol errors.
// Resource names are exact, lowercase identifiers we mint ourselves; a
// case-sensitive `.toon` suffix match is the intended, correct behaviour.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
pub(super) fn parse_resource_uri(uri: &str) -> Result<(ResourceKind, &str), ErrorData> {
    let invalid = |message: String| ErrorData::invalid_params(format!("{message}: {uri}"), None);
    let rest = uri
        .strip_prefix(URI_PREFIX)
        .ok_or_else(|| invalid("unsupported resource URI scheme".into()))?;
    let (kind, name) = rest
        .split_once('/')
        .ok_or_else(|| invalid("malformed resource URI".into()))?;
    let kind = match kind {
        "journal" => ResourceKind::Journal,
        "experiment" => ResourceKind::Experiment,
        "gameday" => ResourceKind::Gameday,
        other => return Err(invalid(format!("unknown resource kind '{other}'"))),
    };
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(invalid(
            "resource name must be a plain file name (no path separators or traversal)".into(),
        ));
    }
    match kind {
        ResourceKind::Gameday if !name.ends_with(".gameday.toon") => Err(invalid(
            "gameday resource names must end with .gameday.toon".into(),
        )),
        ResourceKind::Journal | ResourceKind::Experiment if !name.ends_with(".toon") => {
            Err(invalid("resource names must end with .toon".into()))
        }
        _ => Ok((kind, name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_uri_accepts_plain_names_and_rejects_everything_else() {
        assert_eq!(
            parse_resource_uri("tumult://journal/a.toon").unwrap(),
            (ResourceKind::Journal, "a.toon")
        );
        assert_eq!(
            parse_resource_uri("tumult://gameday/x.gameday.toon").unwrap(),
            (ResourceKind::Gameday, "x.gameday.toon")
        );
        for bad in [
            "file:///etc/passwd",
            "tumult://journal",
            "tumult://journal/",
            "tumult://journal/..",
            "tumult://journal/../escape",
            "tumult://journal/sub/a.toon",
            "tumult://journal/a\\b.toon",
            "tumult://journal/passwd",
            "tumult://gameday/plain.toon",
            "tumult://prompt/a.toon",
        ] {
            assert!(parse_resource_uri(bad).is_err(), "{bad} must be rejected");
        }
    }
}
