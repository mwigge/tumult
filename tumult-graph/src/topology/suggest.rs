//! `tumult topology suggest`: the declared topology with the calls between
//! services that it does not declare, as a topology TOML for a person to
//! review. A suggestion is never evidence: nothing here is stored, and an
//! edge is declared only once a person imports the file.
//!
//! The file keeps every declared service and dependency as it is, because
//! `tumult topology import` replaces the whole declared topology. Calls to
//! external peers are left out: an import would make each one a service.

use std::collections::BTreeMap;
// Writing into a `String` cannot fail, so the results of `writeln!` are
// dropped.
use std::fmt::Write as _;

use serde_json::Value;

use super::{
    is_hidden, over_counts, refused_text, Refused, TopologyDoc, TopologyError, TopologyService,
    MAX_TEXT_CHARS, MAX_TOPOLOGY_BYTES,
};
use crate::service::normalize_service;
use crate::starmap::CallRow;

/// The topology that the `ChaosGraph` tables declare, as an import stored
/// it. `services` are the `(id, attrs)` of the `service` nodes: those whose
/// attrs set `declared` came from an import, with their owner and tier.
/// `depends_on` are the `(src, dst)` of the `depends_on` edges, in the
/// order the import wrote them. A service that only an edge names is
/// declared too, as the Star Map draws it.
#[must_use]
pub fn declared_topology(
    services: &[(String, Value)],
    depends_on: &[(String, String)],
) -> TopologyDoc {
    let mut declared: BTreeMap<&str, TopologyService> = BTreeMap::new();
    for (id, attrs) in services {
        let Some(name) = id.strip_prefix(SERVICE_PREFIX) else {
            continue;
        };
        if attrs["declared"] != true {
            continue;
        }
        let mut service = named(name);
        service.owner = text(attrs, "owner");
        service.tier = text(attrs, "tier");
        declared.insert(name, service);
    }
    for (src, dst) in depends_on {
        let (Some(from), Some(to)) = (
            src.strip_prefix(SERVICE_PREFIX),
            dst.strip_prefix(SERVICE_PREFIX),
        ) else {
            continue;
        };
        declared.entry(to).or_insert_with(|| named(to));
        let service = declared.entry(from).or_insert_with(|| named(from));
        if !service.depends_on.iter().any(|dep| dep == to) {
            service.depends_on.push(to.to_string());
        }
    }
    TopologyDoc {
        services: declared.into_values().collect(),
    }
}

/// The topology TOML of `declared`, with each call of `calls` that it does
/// not declare added as a `depends_on` entry. The entry has a comment with
/// the calls and errors seen in `window`, such as `7d`. A service the
/// calls name and the topology does not declare is added with a comment.
/// Names are read as an import reads them, so `api:8080` is `api`, and a
/// call of a service to itself suggests nothing.
///
/// A file that an import refuses says so at the top: over a limit, or with
/// a declared text that the import no longer takes. Such a service stays
/// in the file, since an import deletes a declared service that is left
/// out.
#[must_use]
pub fn suggest_topology(declared: &TopologyDoc, calls: &[CallRow], window: &str) -> String {
    let (observed, left_out) = observed(calls);
    let mut entries: BTreeMap<&str, Entry> = declared
        .services
        .iter()
        .map(|service| (service.name.as_str(), Entry::declared(service)))
        .collect();
    for ((client, server), traffic) in &observed {
        if entries
            .get(client.as_str())
            .is_some_and(|entry| entry.declares(server))
        {
            continue;
        }
        entries.entry(server.as_str()).or_default();
        entries
            .entry(client.as_str())
            .or_default()
            .new
            .insert(server.as_str(), *traffic);
    }
    let mut out = header(window);
    if left_out > 0 {
        let _ = writeln!(
            out,
            "#\n# Left out: {} of services with a name that an import refuses, which is\n\
             # too long or holds a hidden character.",
            counted(left_out, "pair")
        );
    }
    if entries.is_empty() {
        let _ = writeln!(
            out,
            "#\n# Nothing to suggest: no service is declared, and no service called another \
             in the last {window}."
        );
        return out;
    }
    if entries.values().all(|entry| entry.new.is_empty()) {
        let _ = writeln!(
            out,
            "#\n# No call between services in the last {window} is missing from the declared \
             topology."
        );
    }
    write_refused_texts(&mut out, declared);
    let dependencies = entries.values().map(Entry::dependencies).sum();
    for over in over_counts(entries.len(), dependencies) {
        let _ = writeln!(out, "#\n# An import refuses this file: {over}.");
    }
    let mut services = String::new();
    for (name, entry) in &entries {
        write_service(&mut services, name, entry, window);
    }
    let bytes = out.len() + services.len();
    if bytes > MAX_TOPOLOGY_BYTES {
        let _ = writeln!(
            out,
            "#\n# An import refuses this file: {}. It has {bytes} bytes without this comment.",
            TopologyError::TooLarge
        );
    }
    out + &services
}

/// Name each text of `declared` that an import refuses, in a comment. An
/// import took them all up to 3.1.1.
fn write_refused_texts(out: &mut String, declared: &TopologyDoc) {
    let mut refused = Vec::new();
    let mut services: Vec<&TopologyService> = declared.services.iter().collect();
    services.sort_by(|a, b| a.name.cmp(&b.name));
    for service in services {
        let name = shown(&service.name);
        if service.name.is_empty() {
            refused.push(format!("the name {name} is empty"));
        }
        if let Some(why) = why_refused(&service.name) {
            refused.push(format!("the name {name} {why}"));
        }
        for (what, value) in [("owner", &service.owner), ("tier", &service.tier)] {
            let Some(value) = value else { continue };
            if let Some(why) = why_refused(value) {
                refused.push(format!("the {what} {} of {name} {why}", shown(value)));
            }
        }
    }
    if refused.is_empty() {
        return;
    }
    out.push_str(
        "#\n\
         # An import refuses this file until a person corrects these texts of the\n\
         # declared topology. No service is left out: an import would delete it.\n\
         # Correct a name in each depends_on too.\n",
    );
    for text in refused {
        let _ = writeln!(out, "# - {text}");
    }
}

/// Why an import refuses `text`, in words, or `None` for a text it takes.
fn why_refused(text: &str) -> Option<String> {
    Some(match refused_text(text)? {
        Refused::TooLong => format!("is longer than {MAX_TEXT_CHARS} characters"),
        Refused::Hidden(_) => "holds a hidden character".to_string(),
    })
}

/// The most characters of a refused text that a comment shows.
const SHOWN_CHARS: usize = 40;

/// `text` in quotes as a comment shows it: on one line, with each hidden
/// character as its number, such as `<U+200B>`, and cut when it is long.
fn shown(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars().take(SHOWN_CHARS) {
        if is_hidden(c) {
            let _ = write!(out, "<U+{:04X}>", u32::from(c));
        } else {
            out.push(c);
        }
    }
    if text.chars().nth(SHOWN_CHARS).is_some() {
        out.push_str("...");
    }
    out.push('"');
    out
}

/// The prefix of the id of a service node.
const SERVICE_PREFIX: &str = "svc:";

/// A service of this name with nothing more declared.
fn named(name: &str) -> TopologyService {
    TopologyService {
        name: name.to_string(),
        depends_on: Vec::new(),
        owner: None,
        tier: None,
    }
}

/// A text attribute that is not blank.
fn text(attrs: &Value, key: &str) -> Option<String> {
    attrs[key]
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
}

/// The calls of one client to one server, and how many of them failed.
#[derive(Clone, Copy, Default)]
struct Traffic {
    calls: u64,
    errors: u64,
}

impl Traffic {
    /// The counts as the comment of a new entry says them, such as
    /// `120 calls in 7d, 2 errors`.
    fn described(self, window: &str) -> String {
        format!(
            "{} in {window}, {}",
            counted(self.calls, "call"),
            counted(self.errors, "error")
        )
    }
}

/// `1 call`, `2 calls`.
fn counted(count: u64, noun: &str) -> String {
    if count == 1 {
        return format!("1 {noun}");
    }
    format!("{count} {noun}s")
}

/// The calls of `calls` per client and server, both named as an import
/// names them. A blank name and a call of a service to itself are left
/// out; the calls of names that become one are added up. A pair with a
/// name that an import refuses is left out too, and counted: telemetry may
/// hold any name, and one of them would make the whole file unusable.
fn observed(calls: &[CallRow]) -> (BTreeMap<(String, String), Traffic>, u64) {
    let mut found: BTreeMap<(String, String), Traffic> = BTreeMap::new();
    let mut left_out = 0;
    for call in calls {
        let client = normalize_service(&call.client);
        let server = normalize_service(&call.server);
        if client.is_empty() || server.is_empty() || client == server {
            continue;
        }
        if refused_text(&client).is_some() || refused_text(&server).is_some() {
            left_out += 1;
            continue;
        }
        let traffic = found.entry((client, server)).or_default();
        traffic.calls += call.calls;
        traffic.errors += call.errors;
    }
    (found, left_out)
}

/// One `[[service]]` of the file.
#[derive(Default)]
struct Entry<'a> {
    /// What the topology declares of the service; `None` when it lacks it.
    declared: Option<&'a TopologyService>,
    /// The dependencies that the topology lacks, with their traffic.
    new: BTreeMap<&'a str, Traffic>,
}

impl<'a> Entry<'a> {
    fn declared(service: &'a TopologyService) -> Self {
        Self {
            declared: Some(service),
            new: BTreeMap::new(),
        }
    }

    /// How many `depends_on` entries the service has in the file.
    fn dependencies(&self) -> usize {
        self.declared.map_or(0, |service| service.depends_on.len()) + self.new.len()
    }

    /// Whether the topology declares that the service depends on `server`.
    fn declares(&self, server: &str) -> bool {
        self.declared
            .is_some_and(|service| service.depends_on.iter().any(|dep| dep == server))
    }
}

/// The comment at the top of the file.
fn header(window: &str) -> String {
    format!(
        "# Suggested by `tumult topology suggest` from the calls of the last {window}.\n\
         #\n\
         # A suggestion is never evidence. Review this file: an edge is declared\n\
         # only once a person imports it with `tumult topology import`, which\n\
         # replaces the whole declared topology with this file.\n\
         #\n\
         # Every declared service and dependency is kept as it is. A dependency\n\
         # that the topology lacks has a comment with the calls that suggest it.\n\
         # Calls to external peers, such as a database, are left out: an import\n\
         # would make each one a service.\n"
    )
}

/// The `[[service]]` block of `name`. The declared dependencies keep one
/// line; with new ones, each entry has a line of its own and each new one
/// a comment.
fn write_service(out: &mut String, name: &str, entry: &Entry, window: &str) {
    out.push('\n');
    if entry.declared.is_none() {
        let _ = writeln!(
            out,
            "# new: a service in the calls of the last {window}, not declared"
        );
    }
    out.push_str("[[service]]\n");
    let _ = writeln!(out, "name = {}", toml_string(name));
    let declared = entry
        .declared
        .map_or(&[][..], |service| service.depends_on.as_slice());
    if entry.new.is_empty() {
        let list: Vec<String> = declared.iter().map(|dep| toml_string(dep)).collect();
        let _ = writeln!(out, "depends_on = [{}]", list.join(", "));
    } else {
        out.push_str("depends_on = [\n");
        for dep in declared {
            let _ = writeln!(out, "    {},", toml_string(dep));
        }
        for (dep, traffic) in &entry.new {
            let _ = writeln!(
                out,
                "    {}, # observed: {}",
                toml_string(dep),
                traffic.described(window)
            );
        }
        out.push_str("]\n");
    }
    let Some(service) = entry.declared else {
        return;
    };
    if let Some(tier) = &service.tier {
        let _ = writeln!(out, "tier = {}", toml_string(tier));
    }
    if let Some(owner) = &service.owner {
        let _ = writeln!(out, "owner = {}", toml_string(owner));
    }
}

/// `value` as a TOML string, quoted and escaped as TOML wants it.
fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::parse_topology;

    fn call(client: &str, server: &str, calls: u64, errors: u64) -> CallRow {
        CallRow {
            client: client.into(),
            server: server.into(),
            calls,
            errors,
            avg_duration_ns: 1.0,
        }
    }

    fn service(name: &str, depends_on: &[&str]) -> TopologyService {
        TopologyService {
            name: name.into(),
            depends_on: depends_on.iter().map(|d| (*d).to_string()).collect(),
            owner: None,
            tier: None,
        }
    }

    fn doc(services: Vec<TopologyService>) -> TopologyDoc {
        TopologyDoc { services }
    }

    /// The service `name` of a parsed suggestion.
    fn parsed<'a>(doc: &'a TopologyDoc, name: &str) -> &'a TopologyService {
        doc.services
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no service {name} in {doc:?}"))
    }

    #[test]
    fn an_undeclared_call_becomes_a_dependency_with_its_counts() {
        let text = suggest_topology(&doc(vec![]), &[call("a", "b", 1, 0)], "7d");

        let suggested = parse_topology(&text).expect("the suggestion parses");
        assert_eq!(parsed(&suggested, "a").depends_on, ["b"], "{text}");
        assert!(parsed(&suggested, "b").depends_on.is_empty(), "{text}");
        assert!(
            text.contains("\"b\", # observed: 1 call in 7d, 0 errors\n"),
            "{text}"
        );
    }

    #[test]
    fn counts_and_the_window_are_written_as_they_are() {
        let text = suggest_topology(&doc(vec![]), &[call("a", "b", 120, 2)], "24h");

        assert!(
            text.contains("# observed: 120 calls in 24h, 2 errors\n"),
            "{text}"
        );
        let one_error = suggest_topology(&doc(vec![]), &[call("a", "b", 2, 1)], "7d");
        assert!(
            one_error.contains("# observed: 2 calls in 7d, 1 error\n"),
            "{one_error}"
        );
    }

    #[test]
    fn a_declared_call_adds_no_line_and_keeps_the_declared_one() {
        let declared = doc(vec![service("a", &["b"]), service("b", &[])]);

        let text = suggest_topology(&declared, &[call("a", "b", 120, 2)], "7d");

        assert!(text.contains("\ndepends_on = [\"b\"]\n"), "{text}");
        assert!(!text.contains("# observed"), "{text}");
        assert_eq!(parse_topology(&text).expect("parses"), declared);
    }

    #[test]
    fn a_declared_dependency_with_no_traffic_is_kept() {
        let declared = doc(vec![service("a", &["b"]), service("b", &[])]);

        let text = suggest_topology(&declared, &[], "7d");

        assert_eq!(parse_topology(&text).expect("parses"), declared);
        assert!(
            text.contains("# No call between services in the last 7d is missing"),
            "{text}"
        );
    }

    #[test]
    fn a_new_dependency_follows_the_declared_ones_of_its_service() {
        let mut gateway = service("gateway", &["auth"]);
        gateway.tier = Some("edge".into());
        gateway.owner = Some("team-edge".into());
        let declared = doc(vec![gateway, service("auth", &[])]);

        let text = suggest_topology(&declared, &[call("gateway", "api", 3, 0)], "7d");

        let suggested = parse_topology(&text).expect("parses");
        let gateway = parsed(&suggested, "gateway");
        assert_eq!(gateway.depends_on, ["auth", "api"], "{text}");
        assert_eq!(gateway.tier.as_deref(), Some("edge"));
        assert_eq!(gateway.owner.as_deref(), Some("team-edge"));
        assert!(
            text.contains(
                "depends_on = [\n    \"auth\",\n    \"api\", # observed: 3 calls in 7d, 0 errors\n]\n"
            ),
            "{text}"
        );
        assert_eq!(
            text.matches("# new: ").count(),
            1,
            "only api is new: {text}"
        );
        assert!(
            text.contains("# new: a service in the calls of the last 7d, not declared\n[[service]]\nname = \"api\"\n"),
            "{text}"
        );
    }

    #[test]
    fn names_are_read_as_an_import_reads_them() {
        let calls = [
            call("a:8080", "b", 2, 1),
            call("a", "b", 1, 0),
            call("a", "a:9090", 5, 0),
            call(" ", "b", 4, 0),
        ];

        let text = suggest_topology(&doc(vec![]), &calls, "7d");

        let suggested = parse_topology(&text).expect("parses");
        let names: Vec<&str> = suggested.services.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a", "b"], "{text}");
        assert_eq!(parsed(&suggested, "a").depends_on, ["b"], "{text}");
        assert!(
            text.contains("# observed: 3 calls in 7d, 1 error\n"),
            "{text}"
        );
    }

    #[test]
    fn a_name_is_written_as_a_toml_string() {
        let odd = "we\"ird\\name line";
        let text = suggest_topology(&doc(vec![]), &[call(odd, "b", 1, 0)], "7d");

        let suggested = parse_topology(&text).expect("parses");
        assert_eq!(parsed(&suggested, odd).depends_on, ["b"], "{text}");
        assert_eq!(suggested.services.len(), 2, "{text}");
    }

    /// Else one service with such a name would make the whole file one that
    /// no import takes.
    #[test]
    fn a_call_with_a_name_that_an_import_refuses_is_left_out_and_counted() {
        let long = "x".repeat(256);
        let calls = [
            call("a", "b", 1, 0),
            call("line\nbreak", "b", 1, 0),
            call("a", "turned\u{202e}", 1, 0),
            call("a", &long, 1, 0),
        ];

        let text = suggest_topology(&doc(vec![]), &calls, "7d");

        let suggested = parse_topology(&text).expect("parses");
        assert_eq!(suggested.services.len(), 2, "{text}");
        assert!(
            text.contains(
                "# Left out: 3 pairs of services with a name that an import refuses, which is\n\
                 # too long or holds a hidden character.\n"
            ),
            "{text}"
        );
        let clean = suggest_topology(&doc(vec![]), &calls[..1], "7d");
        assert!(!clean.contains("Left out"), "{clean}");
    }

    /// The lines of the comment at the top of a suggestion.
    fn top_comment(text: &str) -> Vec<&str> {
        text.lines()
            .take_while(|line| line.starts_with('#'))
            .collect()
    }

    /// An import took any text up to 3.1.1, so a lake may hold one that an
    /// import refuses now. To leave the service out would delete it.
    #[test]
    fn a_declared_text_an_import_refuses_stays_and_the_top_names_it() {
        let long = "x".repeat(256);
        let odd = |name: &str, owner: &str, tier: &str| TopologyService {
            owner: Some(owner.into()),
            tier: Some(tier.into()),
            ..service(name, &["db\u{200b}"])
        };
        let declared = doc(vec![
            odd("api", &long, "da\nta"),
            service("db\u{200b}", &[]),
            service("", &[]),
        ]);

        let text = suggest_topology(&declared, &[], "7d");

        let kept: TopologyDoc = toml::from_str(&text).expect("TOML");
        assert_eq!(kept.services.len(), 3, "{text}");
        assert!(kept.services.contains(&declared.services[0]), "{text}");
        assert!(kept.services.contains(&declared.services[1]), "{text}");
        let shown = "x".repeat(40);
        let expected = [
            "# An import refuses this file until a person corrects these texts of the".to_string(),
            "# declared topology. No service is left out: an import would delete it.".into(),
            "# Correct a name in each depends_on too.".into(),
            "# - the name \"\" is empty".into(),
            format!("# - the owner \"{shown}...\" of \"api\" is longer than 255 characters"),
            "# - the tier \"da<U+000A>ta\" of \"api\" holds a hidden character".into(),
            "# - the name \"db<U+200B>\" holds a hidden character".into(),
        ];
        let top = top_comment(&text);
        let at = top.iter().position(|line| *line == expected[0]);
        let at = at.unwrap_or_else(|| panic!("{text}"));
        assert_eq!(top[at..at + expected.len()], expected, "{text}");

        let clean = suggest_topology(&doc(vec![service("a", &[])]), &[], "7d");
        assert!(!clean.contains("refuses this file"), "{clean}");
    }

    #[test]
    fn a_suggestion_over_a_limit_says_so_at_the_top() {
        let says = |text: &str, line: &str| {
            assert!(
                top_comment(text).contains(&line),
                "{line}: {:?}",
                top_comment(text)
            );
        };
        let within = |text: &str| {
            assert!(
                !text.contains("refuses this file"),
                "{:?}",
                top_comment(text)
            );
            parse_topology(text).expect("an import takes it");
        };
        let named = |count: usize| {
            let names = (0..count).map(|n| service(&format!("s{n}"), &[]));
            doc(names.collect())
        };
        within(&suggest_topology(&named(5_000), &[], "7d"));
        says(
            &suggest_topology(&named(4_999), &[call("a", "b", 1, 0)], "7d"),
            "# An import refuses this file: the topology file declares 5001 services, \
             and the most is 5000.",
        );

        // 143 services that each call the others, and what is left to the
        // limit: declared and suggested ones count together.
        let calls = |count: usize| -> Vec<CallRow> {
            let pairs = (0..143).flat_map(|a| (0..143).map(move |b| (a, b)));
            pairs
                .filter(|(a, b)| a != b)
                .take(count)
                .map(|(a, b)| call(&format!("s{a}"), &format!("s{b}"), 1, 0))
                .collect()
        };
        let declared = doc(vec![service("x", &["y"]), service("y", &[])]);
        within(&suggest_topology(&declared, &calls(19_999), "7d"));
        says(
            &suggest_topology(&declared, &calls(20_000), "7d"),
            "# An import refuses this file: the topology file declares 20001 dependencies, \
             and the most is 20000.",
        );
    }

    #[test]
    fn a_suggestion_larger_than_a_file_may_be_says_so_with_its_size() {
        // Services whose texts fill the file, `extra` bytes more than the
        // least.
        let filled = |extra: usize| {
            let services = (0..4_000).map(|n| TopologyService {
                owner: Some("o".repeat(255)),
                tier: Some("t".repeat(92 + usize::from(n < extra))),
                ..service(&format!("{n:0>117}"), &[])
            });
            suggest_topology(&doc(services.collect()), &[], "7d")
        };
        let least = filled(0).len();
        assert!(least < 2_097_152 && 2_097_152 - least < 4_000, "{least}");
        let room = 2_097_152 - least;

        let largest = filled(room);
        assert_eq!(largest.len(), 2_097_152);
        assert!(!largest.contains("refuses this file"));
        let over = filled(room + 1);
        let line = "# An import refuses this file: the topology file is larger than 2 MiB \
                    (2097152 bytes). It has 2097153 bytes without this comment.";
        assert!(
            top_comment(&over).contains(&line),
            "{:?}",
            top_comment(&over)
        );
    }

    #[test]
    fn the_header_says_a_suggestion_is_never_evidence() {
        let text = suggest_topology(&doc(vec![]), &[call("a", "b", 1, 0)], "14d");

        assert!(
            text.starts_with(
                "# Suggested by `tumult topology suggest` from the calls of the last 14d.\n"
            ),
            "{text}"
        );
        assert!(text.contains("# A suggestion is never evidence."), "{text}");
        assert!(text.contains("`tumult topology import`"), "{text}");
        assert!(!text.contains("is missing from the declared"), "{text}");
    }

    #[test]
    fn nothing_to_suggest_is_said_and_declares_nothing() {
        let text = suggest_topology(&doc(vec![]), &[], "30d");

        assert!(
            text.ends_with(
                "# Nothing to suggest: no service is declared, and no service called another \
                 in the last 30d.\n"
            ),
            "{text}"
        );
        assert!(!text.contains("[[service]]"), "{text}");
    }

    #[test]
    fn the_declared_topology_is_read_from_the_graph_rows() {
        let services = vec![
            (
                "svc:gateway".to_string(),
                serde_json::json!({"declared": true, "tier": "edge", "owner": "team-edge"}),
            ),
            ("svc:api".to_string(), serde_json::json!({"declared": true})),
            ("svc:from-a-run".to_string(), serde_json::json!({})),
            (
                "svc:said-no".to_string(),
                serde_json::json!({"declared": false}),
            ),
            (
                "exp:not-a-service".to_string(),
                serde_json::json!({"declared": true}),
            ),
        ];
        let edges = vec![
            ("svc:gateway".to_string(), "svc:auth".to_string()),
            ("svc:gateway".to_string(), "svc:api".to_string()),
            ("svc:gateway".to_string(), "svc:auth".to_string()),
            ("svc:api".to_string(), "db".to_string()),
        ];

        let declared = declared_topology(&services, &edges);

        let mut gateway = service("gateway", &["auth", "api"]);
        gateway.tier = Some("edge".into());
        gateway.owner = Some("team-edge".into());
        assert_eq!(
            declared,
            doc(vec![service("api", &[]), service("auth", &[]), gateway])
        );
    }
}
