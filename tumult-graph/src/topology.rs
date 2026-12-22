//! Declared service topology: parse a TOML document into [`GraphDelta`]
//! rows, mirroring the coverage-gap pattern — a sentinel `run_id` keeps
//! re-imports idempotent, and this module never touches a database.
//!
//! Topology is *declared*, never guessed: services and their `depends_on`
//! edges come from a reviewed file (default `~/.tumult/topology.toml`), so
//! the map's shape is as trustworthy as the repo that commits it. Service
//! names are normalized exactly like run-derived hosts so `svc:` ids from
//! experiment runs collide (join) with declared ones. [`suggest_topology`]
//! drafts such a file from the calls between services for a person to
//! review; it declares nothing.

use icu_properties::props::DefaultIgnorableCodePoint;
use icu_properties::CodePointSetData;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use unicode_general_category::{get_general_category, GeneralCategory};

use crate::model::{Edge, EdgeRel, GraphDelta, Node, NodeKind};
use crate::service::normalize_service;

mod suggest;

pub use suggest::{declared_topology, suggest_topology};

/// Sentinel `run_id` under which declared-topology edges are stored, so the
/// whole topology sub-graph can be cleared and re-imported on demand.
pub const TOPOLOGY_RUN_ID: &str = "__topology__";

/// The largest topology file, in bytes. It is the largest body the API
/// takes, so the command and the API take the same files.
pub const MAX_TOPOLOGY_BYTES: usize = 2 * 1024 * 1024;
/// The most services a topology declares.
const MAX_SERVICES: usize = 5_000;
/// The most `depends_on` entries of all services of a topology.
const MAX_DEPENDENCIES: usize = 20_000;
/// The longest name, owner or tier, in characters. A DNS name has 253.
const MAX_TEXT_CHARS: usize = 255;
/// The most characters of a message of the TOML parser that are kept: it
/// repeats a key of the file, which can be as long as the file.
const MAX_MESSAGE_CHARS: usize = 500;

/// A parsed topology document. A key it does not know is an error, so a
/// misspelt key cannot drop a service, an edge or a tier without a word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyDoc {
    #[serde(default, rename = "service")]
    pub services: Vec<TopologyService>,
}

/// One declared service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyService {
    /// Service name; normalized to the same form run-derived services use.
    pub name: String,
    /// Names of services this one depends on (must be declared in the doc).
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub owner: Option<String>,
    /// Free-form tier tag (e.g. `edge`, `service`, `data`).
    #[serde(default)]
    pub tier: Option<String>,
}

#[derive(Debug)]
pub enum TopologyError {
    /// The TOML failed to parse.
    Parse(String),
    /// A `depends_on` entry names a service not declared in the document.
    UnknownDependency { service: String, dependency: String },
    /// Two `[[service]]` blocks normalize to the same name.
    Duplicate(String),
    /// The document declares no services at all.
    Empty,
    /// The file is larger than [`MAX_TOPOLOGY_BYTES`].
    TooLarge,
    /// The file is not UTF-8 text.
    NotUtf8,
    /// The document declares more services than an import takes.
    TooManyServices(usize),
    /// The document declares more dependencies than an import takes.
    TooManyDependencies(usize),
    /// The service at this place of the file, from 1, has no name.
    NoName(usize),
    /// A text of a service is too long.
    TooLong { what: &'static str, service: usize },
    /// A text of a service holds a character that no reader can see.
    Hidden {
        what: &'static str,
        service: usize,
        character: char,
    },
}

impl std::fmt::Display for TopologyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(err) => write!(f, "topology TOML parse error: {err}"),
            Self::UnknownDependency {
                service,
                dependency,
            } => write!(
                f,
                "service '{service}' depends on '{dependency}', which is not declared"
            ),
            Self::Duplicate(name) => write!(f, "service '{name}' is declared twice"),
            Self::Empty => write!(f, "topology document declares no [[service]] blocks"),
            Self::TooLarge => write!(
                f,
                "the topology file is larger than {} MiB ({MAX_TOPOLOGY_BYTES} bytes)",
                MAX_TOPOLOGY_BYTES / (1024 * 1024)
            ),
            Self::NotUtf8 => write!(f, "the topology file is not UTF-8"),
            Self::TooManyServices(count) => write!(
                f,
                "the topology file declares {count} services, and the most is {MAX_SERVICES}"
            ),
            Self::TooManyDependencies(count) => write!(
                f,
                "the topology file declares {count} dependencies, and the most is \
                 {MAX_DEPENDENCIES}"
            ),
            Self::NoName(service) => write!(f, "service {service} has no name"),
            Self::TooLong { what, service } => write!(
                f,
                "{what} of service {service} is longer than {MAX_TEXT_CHARS} characters"
            ),
            Self::Hidden {
                what,
                service,
                character,
            } => write!(
                f,
                "{what} of service {service} holds the hidden character U+{:04X}",
                u32::from(*character)
            ),
        }
    }
}

impl std::error::Error for TopologyError {}

/// The topology document in the bytes of a file or of a request. Every
/// import goes through here (the command, the API and the MCP tool), so
/// each refuses the same files in the same words. See [`parse_topology`].
///
/// # Errors
///
/// Returns [`TopologyError`] when the bytes are too many or not UTF-8, or
/// for what [`parse_topology`] refuses.
pub fn topology_from_bytes(bytes: &[u8]) -> Result<TopologyDoc, TopologyError> {
    if bytes.len() > MAX_TOPOLOGY_BYTES {
        return Err(TopologyError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| TopologyError::NotUtf8)?;
    parse_text(text)
}

/// Parse and validate a topology TOML document.
///
/// Cycles in `depends_on` are allowed — real systems have them; consumers
/// must traverse with a visited set.
///
/// # Errors
///
/// Returns [`TopologyError`] when the document is too large, is invalid
/// TOML, holds a key it does not know, contains no services or too many,
/// holds a text that is too long or has a hidden character, leaves a name
/// empty, repeats a normalized service name, or references an undeclared
/// dependency.
pub fn parse_topology(toml_text: &str) -> Result<TopologyDoc, TopologyError> {
    topology_from_bytes(toml_text.as_bytes())
}

/// [`parse_topology`] of a text that is not too large.
fn parse_text(toml_text: &str) -> Result<TopologyDoc, TopologyError> {
    let mut doc: TopologyDoc = toml::from_str(toml_text)
        .map_err(|err| TopologyError::Parse(parse_message(toml_text, &err)))?;
    if doc.services.is_empty() {
        return Err(TopologyError::Empty);
    }
    check_counts(&doc)?;
    check_texts(&doc)?;

    for service in &mut doc.services {
        service.name = normalize_service(&service.name);
        for dep in &mut service.depends_on {
            *dep = normalize_service(dep);
        }
    }

    if let Some(at) = doc.services.iter().position(|s| s.name.is_empty()) {
        return Err(TopologyError::NoName(at + 1));
    }
    let mut names: HashSet<&str> = HashSet::new();
    for service in &doc.services {
        if !names.insert(service.name.as_str()) {
            return Err(TopologyError::Duplicate(service.name.clone()));
        }
    }
    for service in &doc.services {
        for dep in &service.depends_on {
            if !names.contains(dep.as_str()) {
                return Err(TopologyError::UnknownDependency {
                    service: service.name.clone(),
                    dependency: dep.clone(),
                });
            }
        }
    }
    Ok(doc)
}

/// Refuse more services or dependencies than an import takes.
fn check_counts(doc: &TopologyDoc) -> Result<(), TopologyError> {
    let dependencies = doc.services.iter().map(|s| s.depends_on.len()).sum();
    match over_counts(doc.services.len(), dependencies).pop() {
        Some(over) => Err(over),
        None => Ok(()),
    }
}

/// Each count that is more than an import takes: a service and a dependency
/// is a row that the import writes and the Star Map reads.
fn over_counts(services: usize, dependencies: usize) -> Vec<TopologyError> {
    let mut over = Vec::new();
    if services > MAX_SERVICES {
        over.push(TopologyError::TooManyServices(services));
    }
    if dependencies > MAX_DEPENDENCIES {
        over.push(TopologyError::TooManyDependencies(dependencies));
    }
    over
}

/// Refuse a text of a service that is too long, or that shows a reader
/// something else than it holds.
fn check_texts(doc: &TopologyDoc) -> Result<(), TopologyError> {
    for (at, declared) in doc.services.iter().enumerate() {
        let service = at + 1;
        let texts = [
            ("the name", Some(&declared.name)),
            ("the owner", declared.owner.as_ref()),
            ("the tier", declared.tier.as_ref()),
        ];
        let texts = texts
            .into_iter()
            .filter_map(|(what, text)| Some((what, text?)))
            .chain(
                declared
                    .depends_on
                    .iter()
                    .map(|d| ("a depends_on entry", d)),
            );
        for (what, text) in texts {
            match refused_text(text) {
                None => {}
                Some(Refused::TooLong) => return Err(TopologyError::TooLong { what, service }),
                Some(Refused::Hidden(character)) => {
                    return Err(TopologyError::Hidden {
                        what,
                        service,
                        character,
                    })
                }
            }
        }
    }
    Ok(())
}

/// Why an import refuses a text of a service.
enum Refused {
    TooLong,
    Hidden(char),
}

/// Why an import refuses `text`, or `None` for a text it takes.
fn refused_text(text: &str) -> Option<Refused> {
    if text.chars().count() > MAX_TEXT_CHARS {
        return Some(Refused::TooLong);
    }
    text.chars().find(|c| is_hidden(*c)).map(Refused::Hidden)
}

/// The braille pattern with no dot. It shows as a blank, and Unicode counts
/// it as a symbol.
const BRAILLE_BLANK: char = '\u{2800}';

/// Whether `c` is a character that no reader can see, that changes how the
/// text around it shows, or that looks like a plain space and is none: a
/// control character, a format character such as a bidi mark or a
/// zero-width space, a line separator, any space but the plain one, and
/// what Unicode says to show as nothing (`Default_Ignorable_Code_Point`),
/// such as a variation selector.
fn is_hidden(c: char) -> bool {
    if c == ' ' {
        return false;
    }
    if c == BRAILLE_BLANK || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c) {
        return true;
    }
    matches!(
        get_general_category(c),
        GeneralCategory::Control
            | GeneralCategory::Format
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator
            | GeneralCategory::SpaceSeparator
    )
}

/// A TOML error of `text` on one line: the line it points at, then what is
/// wrong. For an unknown key that names the key and the keys allowed.
fn parse_message(text: &str, err: &toml::de::Error) -> String {
    let message: String = err
        .message()
        .trim()
        .replace('\n', " ")
        .chars()
        .filter(|c| !is_hidden(*c))
        .take(MAX_MESSAGE_CHARS)
        .collect();
    let Some(span) = err.span() else {
        return message;
    };
    let before = text.get(..span.start).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    format!("line {line}: {message}")
}

/// Turn a validated document into graph rows: one `svc:` node per service
/// (attrs mark it `declared` and carry owner/tier) plus `depends_on` edges.
/// Deterministic and deduplicated.
#[must_use]
pub fn topology_delta(doc: &TopologyDoc) -> GraphDelta {
    let mut delta = GraphDelta::default();
    let mut seen_edges = HashSet::new();

    for service in &doc.services {
        let mut attrs = serde_json::json!({ "declared": true });
        if let Some(owner) = &service.owner {
            attrs["owner"] = serde_json::json!(owner);
        }
        if let Some(tier) = &service.tier {
            attrs["tier"] = serde_json::json!(tier);
        }
        delta.nodes.push(Node {
            id: format!("svc:{}", service.name),
            kind: NodeKind::Service,
            label: service.name.clone(),
            attrs,
        });
        for dep in &service.depends_on {
            let src = format!("svc:{}", service.name);
            let dst = format!("svc:{dep}");
            if seen_edges.insert((src.clone(), dst.clone())) {
                delta.edges.push(Edge {
                    src,
                    rel: EdgeRel::DependsOn,
                    dst,
                    attrs: serde_json::json!({}),
                });
            }
        }
    }
    delta
}

/// The attrs that [`topology_delta`] gives a service node.
const DECLARED_ATTRS: [&str; 3] = ["declared", "owner", "tier"];

/// The service nodes of `stored` that an earlier import declared and
/// `next`, the delta of the next import, leaves out. Each comes back
/// without the attrs an import gave it. The caller deletes such a node
/// when no edge links it any more, and else writes it back as returned.
#[must_use]
pub fn left_out_services(stored: Vec<Node>, next: &GraphDelta) -> Vec<Node> {
    let kept: HashSet<&str> = next.nodes.iter().map(|node| node.id.as_str()).collect();
    stored
        .into_iter()
        .filter(|node| node.attrs["declared"] == true && !kept.contains(node.id.as_str()))
        .map(|mut node| {
            if let Some(attrs) = node.attrs.as_object_mut() {
                for key in DECLARED_ATTRS {
                    attrs.remove(key);
                }
            }
            node
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: &str = r#"
        [[service]]
        name = "gateway:8080"
        depends_on = ["api"]
        tier = "edge"

        [[service]]
        name = "api"
        depends_on = ["db"]
        owner = "team-core"

        [[service]]
        name = "db"
        tier = "data"
    "#;

    #[test]
    fn parses_and_normalizes() {
        let doc = parse_topology(DEMO).unwrap();
        assert_eq!(doc.services.len(), 3);
        // ":8080" is stripped exactly like run-derived hosts; case is preserved.
        assert_eq!(doc.services[0].name, "gateway");
        assert_eq!(doc.services[0].depends_on, vec!["api"]);
    }

    #[test]
    fn delta_shape() {
        let doc = parse_topology(DEMO).unwrap();
        let delta = topology_delta(&doc);
        assert_eq!(delta.nodes.len(), 3);
        assert_eq!(delta.edges.len(), 2);
        assert!(delta.nodes.iter().all(|n| n.kind == NodeKind::Service));
        assert!(delta.nodes.iter().all(|n| n.attrs["declared"] == true));
        let edge = &delta.edges[0];
        assert_eq!(edge.src, "svc:gateway");
        assert_eq!(edge.rel, EdgeRel::DependsOn);
        assert_eq!(edge.dst, "svc:api");
        assert_eq!(delta.nodes[1].attrs["owner"], "team-core");
    }

    #[test]
    fn unknown_dependency_rejected() {
        let bad = "[[service]]\nname = \"a\"\ndepends_on = [\"ghost\"]\n";
        assert!(matches!(
            parse_topology(bad),
            Err(TopologyError::UnknownDependency { .. })
        ));
    }

    #[test]
    fn duplicates_and_empty_rejected() {
        let dup = "[[service]]\nname = \"a\"\n[[service]]\nname = \"a:9090\"\n";
        assert!(matches!(
            parse_topology(dup),
            Err(TopologyError::Duplicate(_))
        ));
        assert!(matches!(parse_topology(""), Err(TopologyError::Empty)));
    }

    #[test]
    fn cycles_are_allowed() {
        let cyclic = "[[service]]\nname=\"a\"\ndepends_on=[\"b\"]\n[[service]]\nname=\"b\"\ndepends_on=[\"a\"]\n";
        assert!(parse_topology(cyclic).is_ok());
    }

    #[test]
    fn invalid_toml_is_a_parse_error() {
        let not_toml = "[[service]\nname = ";
        assert!(matches!(
            parse_topology(not_toml),
            Err(TopologyError::Parse(_))
        ));
    }

    #[test]
    fn an_unknown_key_of_a_service_is_an_error_with_the_key_its_line_and_the_keys_allowed() {
        let typo = "[[service]]\nname = \"checkout\"\ndepend_on = [\"ledger\"]\n\n\
                    [[service]]\nname = \"ledger\"\n";

        let err = parse_topology(typo).unwrap_err();

        assert_eq!(
            err.to_string(),
            "topology TOML parse error: line 3: unknown field `depend_on`, \
             expected one of `name`, `depends_on`, `owner`, `tier`"
        );
    }

    /// What the parser says of a file it refuses.
    fn refusal(toml: &str) -> String {
        parse_topology(toml).unwrap_err().to_string()
    }

    #[test]
    fn a_text_of_a_service_has_a_longest_length() {
        let longest = "ä".repeat(255);
        let fits = format!(
            "[[service]]\nname = \"{longest}\"\nowner = \"{longest}\"\ntier = \"{longest}\"\n"
        );
        assert!(parse_topology(&fits).is_ok());

        for key in ["name", "owner", "tier"] {
            let mut lines = vec!["[[service]]", "name = \"a\"", "[[service]]"];
            let long = format!("{key} = \"{longest}x\"");
            lines.push(&long);
            if key != "name" {
                lines.push("name = \"b\"");
            }
            assert_eq!(
                refusal(&lines.join("\n")),
                format!("the {key} of service 2 is longer than 255 characters")
            );
        }
        assert_eq!(
            refusal(&format!(
                "[[service]]\nname = \"a\"\ndepends_on = [\"{longest}x\"]\n"
            )),
            "a depends_on entry of service 1 is longer than 255 characters"
        );
    }

    #[test]
    fn a_character_no_reader_can_see_is_refused_in_each_text() {
        for (hidden, code) in [
            ("\\u001b", "U+001B"),
            ("\\n", "U+000A"),
            ("\\u202e", "U+202E"),
            ("\\u200b", "U+200B"),
            ("\\ufff9", "U+FFF9"),
            ("\\u2028", "U+2028"),
            ("\\u2029", "U+2029"),
            // Characters that show nothing, or a space that is not a space.
            ("\\ufe0f", "U+FE0F"),
            ("\\u034f", "U+034F"),
            ("\\u3164", "U+3164"),
            ("\\u115f", "U+115F"),
            ("\\uffa0", "U+FFA0"),
            ("\\U000e0100", "U+E0100"),
            ("\\u2800", "U+2800"),
            ("\\u00a0", "U+00A0"),
            ("\\u2003", "U+2003"),
            ("\\u3000", "U+3000"),
        ] {
            for (key, toml) in [
                ("the name", format!("name = \"a{hidden}b\"")),
                ("the owner", format!("name = \"a\"\nowner = \"a{hidden}b\"")),
                ("the tier", format!("name = \"a\"\ntier = \"a{hidden}b\"")),
                (
                    "a depends_on entry",
                    format!("name = \"a\"\ndepends_on = [\"a{hidden}b\"]"),
                ),
            ] {
                assert_eq!(
                    refusal(&format!("[[service]]\n{toml}\n")),
                    format!("{key} of service 1 holds the hidden character {code}")
                );
            }
        }
    }

    #[test]
    fn a_text_a_person_can_read_is_taken_in_every_script() {
        for text in [
            "team core",
            "Kröniká",
            "決済-チーム",
            "платежи",
            "a_b.c/d%e|f",
        ] {
            let toml = format!("[[service]]\nname = \"a\"\nowner = \"{text}\"\n");
            assert!(parse_topology(&toml).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_service_whose_name_is_empty_is_refused() {
        for name in ["", "  ", "http://", ":8080"] {
            assert_eq!(
                refusal(&format!("[[service]]\nname = \"{name}\"\n")),
                "service 1 has no name",
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_file_has_a_most_services_and_dependencies() {
        let services = |count: usize| -> String {
            let blocks: Vec<String> = (0..count)
                .map(|n| format!("[[service]]\nname=\"s{n}\"\n"))
                .collect();
            blocks.concat()
        };
        assert!(parse_topology(&services(5_000)).is_ok());
        assert_eq!(
            refusal(&services(5_001)),
            "the topology file declares 5001 services, and the most is 5000"
        );

        let dependencies = |count: usize| {
            let entries = "\"a\",".repeat(count - 1);
            format!(
                "[[service]]\nname=\"a\"\ndepends_on=[{entries}]\n\
                 [[service]]\nname=\"b\"\ndepends_on=[\"a\"]\n"
            )
        };
        assert!(parse_topology(&dependencies(20_000)).is_ok());
        assert_eq!(
            refusal(&dependencies(20_001)),
            "the topology file declares 20001 dependencies, and the most is 20000"
        );
    }

    #[test]
    fn a_file_has_a_largest_size() {
        let sized = |bytes: usize| {
            let service = "[[service]]\nname = \"a\"\n#";
            format!("{service}{}", "x".repeat(bytes - service.len()))
        };
        assert!(parse_topology(&sized(2_097_152)).is_ok());
        assert_eq!(
            refusal(&sized(2_097_153)),
            "the topology file is larger than 2 MiB (2097152 bytes)"
        );
    }

    #[test]
    fn a_parse_error_shows_no_hidden_character_and_is_short() {
        let hidden = refusal("\"te\\u001b[2Jir\\u202e\" = 1\n");
        assert!(hidden.contains("unknown field `te[2Jir`"), "{hidden:?}");
        let long = refusal(&format!("{} = 1\n", "k".repeat(100_000)));
        assert!(long.chars().count() < 600, "{}", long.len());
    }

    #[test]
    fn an_unknown_table_is_an_error_with_the_table_its_line_and_the_table_allowed() {
        let typo = "[[service]]\nname = \"checkout\"\n\n[[services]]\nname = \"lost\"\n";

        let err = parse_topology(typo).unwrap_err();

        assert_eq!(
            err.to_string(),
            "topology TOML parse error: line 4: unknown field `services`, expected `service`"
        );
    }

    #[test]
    fn an_error_on_the_first_line_says_line_1() {
        let err = parse_topology("teir = \"data\"\n").unwrap_err();

        assert!(
            err.to_string()
                .starts_with("topology TOML parse error: line 1: unknown field `teir`"),
            "{err}"
        );
    }

    #[test]
    fn error_display_names_the_problem() {
        let parse = parse_topology("[[service]\nname = ").unwrap_err();
        assert!(parse.to_string().starts_with("topology TOML parse error:"));

        let unknown =
            parse_topology("[[service]]\nname = \"a\"\ndepends_on = [\"ghost\"]\n").unwrap_err();
        assert_eq!(
            unknown.to_string(),
            "service 'a' depends on 'ghost', which is not declared"
        );

        let duplicate =
            parse_topology("[[service]]\nname = \"a\"\n[[service]]\nname = \"a:9090\"\n")
                .unwrap_err();
        assert_eq!(duplicate.to_string(), "service 'a' is declared twice");

        let empty = parse_topology("").unwrap_err();
        assert_eq!(
            empty.to_string(),
            "topology document declares no [[service]] blocks"
        );
    }

    /// A stored `service` node named `name`, with `attrs`.
    fn stored(name: &str, attrs: serde_json::Value) -> Node {
        Node {
            id: format!("svc:{name}"),
            kind: NodeKind::Service,
            label: name.into(),
            attrs,
        }
    }

    #[test]
    fn a_declared_service_the_next_import_leaves_out_loses_what_the_import_gave_it() {
        let stored_nodes = vec![
            stored("a", serde_json::json!({"declared": true})),
            stored(
                "c",
                serde_json::json!({"declared": true, "owner": "team-data", "tier": "data", "note": "kept"}),
            ),
            stored("seen-in-a-run", serde_json::json!({})),
            stored("not-declared", serde_json::json!({"declared": false})),
        ];
        let next = topology_delta(&parse_topology("[[service]]\nname = \"a\"\n").unwrap());

        let left_out = left_out_services(stored_nodes, &next);

        assert_eq!(
            left_out,
            vec![stored("c", serde_json::json!({"note": "kept"}))]
        );
    }

    #[test]
    fn topology_doc_json_round_trips() {
        let doc = parse_topology(DEMO).unwrap();
        let json = serde_json::to_string(&doc).unwrap();
        let back: TopologyDoc = serde_json::from_str(&json).unwrap();
        assert_eq!(doc, back);
    }

    #[test]
    fn topology_service_json_round_trips() {
        let service = TopologyService {
            name: "api".into(),
            depends_on: vec!["db".into()],
            owner: Some("team-core".into()),
            tier: Some("service".into()),
        };
        let json = serde_json::to_string(&service).unwrap();
        let back: TopologyService = serde_json::from_str(&json).unwrap();
        assert_eq!(service, back);

        let minimal = TopologyService {
            name: "db".into(),
            depends_on: Vec::new(),
            owner: None,
            tier: None,
        };
        let json = serde_json::to_string(&minimal).unwrap();
        let back: TopologyService = serde_json::from_str(&json).unwrap();
        assert_eq!(minimal, back);
    }
}
