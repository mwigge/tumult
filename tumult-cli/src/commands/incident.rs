//! `tumult incident`: the major ICT-related incidents of the daemon from
//! the command line. Every command is one request to the daemon API
//! (`/api/incidents*`), with the URL and the token of `tumult manual`; the
//! CLI never opens the lake. The daemon reads and checks the file, checks
//! the role, and keeps the import, or the link.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{json, Value};

use super::gate::encode_segment;
use super::manual::Daemon;

/// What `tumult incident import` sends with the file.
pub struct IncidentImport<'a> {
    /// The name of the format in the API, such as `fi-se-v2`.
    pub format: &'a str,
    /// The affected entities of a report to an authority.
    pub leis: &'a [String],
    /// When the report was sent (RFC 3339).
    pub submitted_at: Option<&'a str>,
    /// The reference of the incident (field 2.1).
    pub reference: Option<&'a str>,
    /// The links of each incident, as `kind=target`.
    pub links: &'a [String],
}

impl IncidentImport<'_> {
    fn query(&self) -> Vec<(&'static str, String)> {
        let mut query = vec![("format", self.format.to_owned())];
        query.extend(self.leis.iter().map(|lei| ("lei", lei.clone())));
        query.extend(self.submitted_at.map(|at| ("submitted_at", at.to_owned())));
        query.extend(self.reference.map(|r| ("reference", r.to_owned())));
        query.extend(self.links.iter().map(|link| ("link", link.clone())));
        query
    }
}

fn print(json: bool, body: &Value, text: impl FnOnce() -> String) -> Result<()> {
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(body)?);
    } else {
        crate::out!("{}", text());
    }
    Ok(())
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// `tumult incident import <file>`: what the import did with each
/// incident.
///
/// # Errors
///
/// Returns an error when the file cannot be read or the daemon refuses it.
pub async fn cmd_incident_import(
    daemon: &Daemon,
    file: &Path,
    import: &IncidentImport<'_>,
    json: bool,
) -> Result<()> {
    let bytes =
        std::fs::read(file).with_context(|| format!("failed to read {}", file.display()))?;
    let answer = daemon
        .post_file("/api/incidents/import", &import.query(), bytes)
        .await?;
    print(json, &answer, || imported(&answer))
}

/// An import answer as text: a line per incident, and the fields of the
/// file the lake does not keep.
fn imported(answer: &Value) -> String {
    let mut text = String::new();
    for import in items(&answer["imports"]) {
        let lei = text_of(&import["lei"]);
        let incidents = items(&import["incidents"]);
        if incidents.is_empty() {
            let period = &import["period"];
            let (from, to) = (text_of(&period["from"]), text_of(&period["to"]));
            let _ = writeln!(text, "{lei}: no incident from {from} to {to}");
        }
        for incident in incidents {
            let reference = text_of(&incident["reference"]);
            let _ = writeln!(text, "{lei} {reference}: {}", text_of(&incident["outcome"]));
        }
        let dropped: Vec<&str> = items(&import["dropped"]).iter().map(text_of).collect();
        if !dropped.is_empty() {
            let _ = writeln!(
                text,
                "not kept: {} (personal or security data that Tumult does not store)",
                dropped.join(", ")
            );
        }
    }
    warnings(&mut text, answer);
    text
}

/// Write each warning of the answer `answer` as a line of its own.
fn warnings(text: &mut String, answer: &Value) {
    for warning in items(&answer["warnings"]) {
        let _ = writeln!(text, "warning: {}", text_of(warning));
    }
}

/// The path of the links of the incident `reference` of `lei`.
fn links_path(lei: &str, reference: &str) -> String {
    format!(
        "/api/incidents/{}/{}/links",
        encode_segment(lei),
        encode_segment(reference)
    )
}

/// The kind and the target of a link given as `KIND=TARGET`.
fn link_parts(link: &str) -> Result<(&str, &str)> {
    link.split_once('=')
        .with_context(|| format!("link '{link}' is not KIND=TARGET, such as function=cif-0001"))
}

/// `tumult incident link <lei> <reference> <KIND=TARGET>`: link a kept
/// incident, and warn of a test that no run names yet.
///
/// # Errors
///
/// Returns an error when the link is not `KIND=TARGET` or the daemon
/// refuses it, such as for a function the register does not hold.
pub async fn cmd_incident_link(
    daemon: &Daemon,
    lei: &str,
    reference: &str,
    link: &str,
    json: bool,
) -> Result<()> {
    let (kind, target) = link_parts(link)?;
    let body = json!({"kind": kind, "target": target});
    let answer = daemon.post(&links_path(lei, reference), &body).await?;
    print(json, &answer, || {
        let done = if answer["added"] == true {
            "linked"
        } else {
            "linked already"
        };
        let mut text = format!("{lei} {reference}: {link} {done}\n");
        warnings(&mut text, &answer);
        text
    })
}

/// `tumult incident unlink <lei> <reference> <KIND=TARGET>`: remove a link
/// of a kept incident.
///
/// # Errors
///
/// Returns an error when the link is not `KIND=TARGET` or the daemon
/// refuses the request, such as for an incident it does not keep.
pub async fn cmd_incident_unlink(
    daemon: &Daemon,
    lei: &str,
    reference: &str,
    link: &str,
    json: bool,
) -> Result<()> {
    let (kind, target) = link_parts(link)?;
    let query = [("kind", kind.to_owned()), ("target", target.to_owned())];
    let answer = daemon.delete(&links_path(lei, reference), &query).await?;
    print(json, &answer, || {
        let done = if answer["removed"] == true {
            "unlinked"
        } else {
            "was not linked"
        };
        format!("{lei} {reference}: {link} {done}\n")
    })
}

/// `tumult incident list`: the incidents of one legal entity.
///
/// # Errors
///
/// Returns an error when the daemon refuses the request.
pub async fn cmd_incident_list(daemon: &Daemon, lei: Option<&str>, json: bool) -> Result<()> {
    let query: Vec<(&str, String)> = lei.map(|lei| ("lei", lei.to_owned())).into_iter().collect();
    let answer = daemon.get("/api/incidents", &query).await?;
    print(json, &answer, || listed(&answer))
}

fn major(incident: &Value) -> &'static str {
    if incident["major"] == true {
        return "major";
    }
    "not major"
}

/// The links of an incident, as `kind target`, or `-`.
fn links(incident: &Value) -> String {
    let links: Vec<String> = items(&incident["links"])
        .iter()
        .map(|link| format!("{} {}", text_of(&link["kind"]), text_of(&link["target"])))
        .collect();
    if links.is_empty() {
        return "-".to_owned();
    }
    links.join(", ")
}

fn listed(list: &Value) -> String {
    let lei = list["lei"].as_str().unwrap_or("-");
    let incidents = items(&list["incidents"]);
    let from_tools = of_tools(list);
    if incidents.is_empty() {
        return format!("Incidents of {lei}: none\n{from_tools}");
    }
    let mut text = format!("Incidents of {lei}: {}\n", incidents.len());
    for incident in incidents {
        let _ = writeln!(
            text,
            "{}  {}  {}  {}  {}",
            text_of(&incident["reference"]),
            text_of(&incident["stage"]),
            major(incident),
            text_of(&incident["submitted_at"]),
            links(incident)
        );
    }
    text + &from_tools
}

/// The incidents that connectors read from incident tools, a line each.
/// Nothing when there are none.
fn of_tools(list: &Value) -> String {
    let incidents = items(&list["from_tools"]["incidents"]);
    if incidents.is_empty() {
        return String::new();
    }
    let mut text = format!("Incidents of your tools: {}\n", incidents.len());
    for incident in incidents {
        let _ = writeln!(
            text,
            "{}  {}  {}  {}  {}",
            text_of(&incident["lei"]),
            text_of(&incident["reference"]),
            text_of(&incident["status"]),
            text_of(&incident["started_at"]),
            links(incident)
        );
    }
    text
}

/// An incident of a tool, with the test it leads to and its post-mortem.
fn tool_shown(detail: &Value) -> String {
    let incident = &detail["tool_incident"];
    let or_none = |name: &str| incident[name].as_str().unwrap_or("-").to_owned();
    let mut text = format!(
        "{} of {}, {}\n",
        text_of(&incident["reference"]),
        text_of(&incident["connector"]),
        text_of(&incident["tool"])
    );
    for (says, name) in [
        ("title", "title"),
        ("environment", "environment"),
        ("status", "status"),
        ("severity", "severity"),
        ("started", "started_at"),
        ("ended", "ended_at"),
        ("page", "link"),
    ] {
        let _ = writeln!(text, "{says}: {}", or_none(name));
    }
    let _ = writeln!(text, "links: {}", links(incident));
    let leads_to = &incident["test"];
    let _ = if leads_to["can_make"] == true {
        writeln!(
            text,
            "test: Tumult can make one. It {}",
            text_of(&leads_to["does"])
        )
    } else {
        let (why, what) = (
            text_of(&leads_to["why_not"]),
            text_of(&leads_to["what_to_do"]),
        );
        writeln!(text, "test: none. {why} {what}")
    };
    if detail["view"] == "outline" {
        text.push_str("the text of the incident is for the operator role and up\n");
        return text;
    }
    if let Some(post_mortem) = incident["post_mortem"].as_str() {
        let _ = writeln!(text, "post-mortem, text of the tool:\n{post_mortem}");
    }
    text
}

/// `tumult incident show <lei> <reference>`: one incident with each report
/// of it.
///
/// # Errors
///
/// Returns an error when the daemon refuses the request, such as for an
/// incident it does not keep.
pub async fn cmd_incident_show(
    daemon: &Daemon,
    lei: &str,
    reference: &str,
    json: bool,
) -> Result<()> {
    let path = format!(
        "/api/incidents/{}/{}",
        encode_segment(lei),
        encode_segment(reference)
    );
    let answer = daemon.get(&path, &[]).await?;
    print(json, &answer, || shown(&answer))
}

/// The value of a field as text: a list is joined with commas.
fn value_text(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    if let Some(list) = value.as_array() {
        let texts: Vec<String> = list.iter().map(value_text).collect();
        return texts.join(", ");
    }
    value.to_string()
}

/// Write each entry of the object `object` as `<indent><key>: <value>`.
fn entries(text: &mut String, indent: &str, object: &Value) {
    for (key, value) in object.as_object().into_iter().flatten() {
        let _ = writeln!(text, "{indent}{key}: {}", value_text(value));
    }
}

fn shown(detail: &Value) -> String {
    if detail["tool_incident"].is_object() {
        return tool_shown(detail);
    }
    let incident = &detail["incident"];
    let mut text = format!(
        "{} of {}\n",
        text_of(&incident["reference"]),
        text_of(&detail["lei"])
    );
    let _ = writeln!(
        text,
        "stage: {} ({})",
        text_of(&incident["stage"]),
        major(incident)
    );
    let _ = writeln!(text, "submitted: {}", text_of(&incident["submitted_at"]));
    let _ = writeln!(text, "versions: {}", incident["versions"]);
    let authority = incident["authority_reference"].as_str().unwrap_or("-");
    let _ = writeln!(text, "authority reference: {authority}");
    entries(&mut text, "", &incident["dates"]);
    let _ = writeln!(text, "links: {}", links(incident));
    text.push_str("history:\n");
    for version in items(&incident["history"]) {
        let (stage, at) = (&version["stage"], &version["submitted_at"]);
        let _ = writeln!(text, "  {}  {}", text_of(stage), text_of(at));
    }
    if detail["view"] == "outline" {
        text.push_str("the text of the incident is for the operator role and up\n");
        return text;
    }
    text.push_str("fields:\n");
    entries(&mut text, "  ", &incident["fields"]);
    let records = items(&incident["records"]);
    if !records.is_empty() {
        text.push_str("records:\n");
    }
    for record in records {
        let (at, said) = (text_of(&record["at"]), text_of(&record["text"]));
        let _ = writeln!(text, "  {at}  {said}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incident() -> Value {
        json!({"lei": "tool:pager", "connector": "pager", "tool": "PagerDuty",
            "reference": "P1", "environment": "staging", "status": "over", "severity": null,
            "title": "Shop is down", "link": null, "started_at": "2026-12-01T10:00:00Z",
            "ended_at": "2026-12-01T10:42:00Z",
            "links": [{"kind": "service", "target": "shop"}],
            "test": {"can_make": true, "does": "stops the container"},
            "post_mortem": "A lock."})
    }

    #[test]
    fn the_incidents_of_tools_are_listed_after_those_of_the_legal_entity() {
        let none = json!({"lei": null, "incidents": [],
            "from_tools": {"incidents": [], "truncated": false}});
        assert_eq!(listed(&none), "Incidents of -: none\n");
        let line = "Incidents of your tools: 1\n\
                    tool:pager  P1  over  2026-12-01T10:00:00Z  service shop\n";
        let mut some = none;
        some["from_tools"]["incidents"] = json!([incident()]);
        assert_eq!(listed(&some), format!("Incidents of -: none\n{line}"));
        some["incidents"] = json!([{"reference": "INC-1", "stage": "final", "major": true,
            "submitted_at": "2026-03-02T12:30:00Z", "links": []}]);
        assert!(listed(&some).ends_with(&format!("  -\n{line}")));
    }

    #[test]
    fn an_incident_of_a_tool_is_shown_with_its_test_and_its_text() {
        let mut detail = json!({"view": "full", "tool_incident": incident()});
        assert_eq!(
            shown(&detail),
            "P1 of pager, PagerDuty\ntitle: Shop is down\nenvironment: staging\n\
             status: over\nseverity: -\nstarted: 2026-12-01T10:00:00Z\n\
             ended: 2026-12-01T10:42:00Z\npage: -\nlinks: service shop\n\
             test: Tumult can make one. It stops the container\n\
             post-mortem, text of the tool:\nA lock.\n"
        );
        detail["view"] = json!("outline");
        detail["tool_incident"]["test"] =
            json!({"can_make": false, "why_not": "No service.", "what_to_do": "Add a link."});
        let text = shown(&detail);
        assert!(
            text.contains("test: none. No service. Add a link.\n"),
            "{text}"
        );
        assert!(text.ends_with("operator role and up\n") && !text.contains("A lock"));
    }
}
