//! The incidents that a connector reads from an incident tool, such as
//! `PagerDuty`, for the routes of the incidents. They have the name of their
//! connector where another incident has the LEI of its legal entity, and no
//! report, so the DORA score says nothing of them.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use tumult_core::compliance::incidents::LinkKind;
use tumult_lake::{
    connector_of, IncidentLink, IncidentSource, IncidentStatus, Reader, StoredToolIncident,
};

use super::{link_json, time, View};
use crate::error::{not_found, ApiError};
use crate::handlers::alerts::suggestions::{alert_tests, no_test, AlertTests};
use crate::sql_util::with_reader;
use crate::ApiState;

/// The most incidents of tools in the list: the newest ones.
const MOST_IN_LIST: usize = 200;

/// Whether `owner` is a connector, and not the LEI of a legal entity.
pub(super) fn is_a_tool(owner: &str) -> bool {
    connector_of(owner).is_some()
}

/// An incident with its links.
struct Linked {
    incident: StoredToolIncident,
    links: Vec<IncidentLink>,
}

impl Linked {
    /// The services that the incident is linked to.
    fn services(&self) -> impl Iterator<Item = &str> {
        let services = self
            .links
            .iter()
            .filter(|link| link.kind == LinkKind::Service);
        services.map(|link| link.target.as_str())
    }

    /// The test that the incident leads to, or why there is none. With
    /// several services it is the first one that Tumult can make.
    fn test(&self, tests: &AlertTests) -> Value {
        let StoredToolIncident {
            title,
            environment,
            status,
            ..
        } = &self.incident;
        if *status == IncidentStatus::Withdrawn {
            return no_test(
                "Its tool says that it was no incident: it is declined, cancelled, merged into \
                 another one or private now.",
                "Nothing.",
            );
        }
        let of_each: Vec<Value> = self
            .services()
            .map(|service| tests.of_incident(title, service, environment))
            .collect();
        let made = of_each.iter().find(|test| test["can_make"] == true);
        if let Some(test) = made.or(of_each.first()) {
            return test.clone();
        }
        no_test(
            "The incident is linked to no service.",
            "Open the incident and add a link to its service.",
        )
    }

    /// The incident as the API shows it. Its title is text, so only `view`
    /// says whether it is there.
    fn shown(&self, view: View, tests: &AlertTests) -> Value {
        let one = &self.incident;
        let links: Vec<Value> = self.links.iter().map(link_json).collect();
        json!({
            "lei": one.owner,
            "connector": one.connector,
            "tool": tool_name(one.source),
            "reference": one.reference,
            "environment": one.environment,
            "status": one.status,
            "severity": one.severity,
            "title": (view == View::Full).then_some(&one.title),
            "link": one.link,
            "started_at": time(one.started_at_ns),
            "ended_at": one.ended_at_ns.map(time),
            "changed_at": time(one.changed_at_ns),
            "first_seen_at": time(one.first_seen_ns),
            "links": links,
            "test": self.test(tests),
        })
    }
}

/// The name of the tool, for a person.
fn tool_name(source: IncidentSource) -> &'static str {
    match source {
        IncidentSource::PagerDuty => "PagerDuty",
        IncidentSource::IncidentIo => "incident.io",
    }
}

/// `incidents` with the links of each.
fn linked(reader: &Reader, incidents: Vec<StoredToolIncident>) -> Result<Vec<Linked>, String> {
    let mut links: BTreeMap<String, Vec<IncidentLink>> = BTreeMap::new();
    for incident in &incidents {
        if !links.contains_key(&incident.owner) {
            let of_owner = reader.incident_links(&incident.owner);
            links.insert(incident.owner.clone(), of_owner.map_err(|e| e.to_string())?);
        }
    }
    let with_links = |incident: StoredToolIncident| {
        let of_owner = links.get(&incident.owner).into_iter().flatten();
        let its_own = of_owner.filter(|link| link.reference == incident.reference);
        Linked {
            links: its_own.cloned().collect(),
            incident,
        }
    };
    Ok(incidents.into_iter().map(with_links).collect())
}

/// The incidents of every tool, the newest first, and whether there are more.
pub(super) async fn list(state: &ApiState, view: View) -> Result<Value, ApiError> {
    let mut found = with_reader(&state.db_path, |reader| {
        let most = u32::try_from(MOST_IN_LIST + 1).unwrap_or(u32::MAX);
        linked(
            reader,
            reader.tool_incidents(most).map_err(|e| e.to_string())?,
        )
    })
    .await?;
    let truncated = found.len() > MOST_IN_LIST;
    found.truncate(MOST_IN_LIST);
    if found.is_empty() {
        return Ok(json!({"incidents": [], "truncated": false}));
    }
    let tests = alert_tests(state, Vec::new()).await?;
    let incidents: Vec<Value> = found.iter().map(|one| one.shown(view, &tests)).collect();
    Ok(json!({"incidents": incidents, "truncated": truncated}))
}

/// The incident `reference` of the connector `owner`, with its post-mortem
/// when `view` shows text.
pub(super) async fn detail(
    state: &ApiState,
    owner: String,
    reference: String,
    view: View,
) -> Result<Value, ApiError> {
    let missing = format!(
        "no incident '{reference}' of the connector {}",
        connector_of(&owner).unwrap_or_default()
    );
    let found = with_reader(&state.db_path, move |reader| {
        let found = reader.tool_incident(&owner, &reference);
        let found = found.map_err(|e| e.to_string())?;
        linked(reader, found.into_iter().collect())
    })
    .await?;
    let Some(one) = found.first() else {
        return Err(not_found(missing));
    };
    let tests = alert_tests(state, Vec::new()).await?;
    let mut shown = one.shown(view, &tests);
    if view == View::Full {
        shown["post_mortem"] = json!(one.incident.post_mortem);
    }
    Ok(json!({
        "lei": one.incident.owner,
        "view": view.name(),
        "tool_incident": shown,
    }))
}
