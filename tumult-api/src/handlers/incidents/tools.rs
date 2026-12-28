//! The incidents that a connector reads from an incident tool, such as
//! `PagerDuty`, for the routes of the incidents. They have the name of their
//! connector where another incident has the LEI of its legal entity, and no
//! report, so the DORA score says nothing of them.
//!
//! An open one that no connector reads any more has the `status` `unknown`:
//! nobody can tell if it ended. That is worked out from the connectors of
//! this daemon and not stored, as for an alert
//! ([`crate::handlers::alerts`]).

use std::collections::BTreeMap;

use serde_json::{json, Value};
use tumult_core::compliance::incidents::LinkKind;
use tumult_intelligence::generator::NoTest;
use tumult_lake::{
    connector_of, AlertReader, IncidentLink, IncidentSource, IncidentStatus, Reader,
    StoredToolIncident,
};

use super::causes::ForCauses;
use super::{link_json, no_incident, time, View};
use crate::error::ApiError;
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
    /// Whether a connector reads it now.
    is_read: bool,
    /// When its connector last read the incidents of its tool.
    last_read_ns: Option<i64>,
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

    /// Whether it was open when it was last read, and nothing reads it now.
    fn is_unknown(&self) -> bool {
        self.incident.status == IncidentStatus::Open && !self.is_read
    }

    /// When it was over, or `None` when nobody said that it is. A tool that
    /// gives no end changed it last after its end, so that time stands in: no
    /// test from before the end counts by it.
    fn over_at_ns(&self) -> Option<i64> {
        let one = &self.incident;
        (one.status == IncidentStatus::Over).then(|| one.ended_at_ns.unwrap_or(one.changed_at_ns))
    }

    /// Why no test is looked for, whatever the incident was about.
    fn no_test(&self) -> Option<NoTest> {
        if self.incident.status == IncidentStatus::Withdrawn {
            return Some(NoTest {
                why_not: "Its tool took it back or no longer shows it to Tumult: it is declined, \
                          cancelled, merged into another one, private or deleted."
                    .to_owned(),
                what_to_do: "Nothing.".to_owned(),
            });
        }
        self.is_unknown().then(|| NoTest {
            why_not: "No connector reads this incident any more, so Tumult can not tell if this \
                      incident ended."
                .to_owned(),
            what_to_do: format!(
                "Look for it in its tool. To let Tumult read it again, put the connector \"{}\" \
                 back into the connectors file with incidents in its list read, and start tumultd \
                 again.",
                self.incident.connector
            ),
        })
    }

    /// The test that the incident leads to, or why there is none. With
    /// several services it is the first one that Tumult can make.
    fn test(&self, tests: &AlertTests) -> Value {
        if let Some(no) = self.no_test() {
            return no_test(&no.why_not, &no.what_to_do);
        }
        let StoredToolIncident {
            title, environment, ..
        } = &self.incident;
        let title = title.as_deref().unwrap_or_default();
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
        let status = if self.is_unknown() {
            json!("unknown")
        } else {
            json!(one.status)
        };
        json!({
            "lei": one.owner,
            "connector": one.connector,
            "tool": tool_name(one.source),
            "reference": one.reference,
            "environment": one.environment,
            "status": status,
            "is_read": self.is_read,
            "last_read_at": self.last_read_ns.map(time),
            "severity": one.severity,
            "title": one.title.as_ref().filter(|_| view == View::Full),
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

/// `incidents` with the links of each. `readers` are the connectors that
/// read incidents now, or `None` when they are not known.
fn linked(
    reader: &Reader,
    incidents: Vec<StoredToolIncident>,
    readers: Option<&[AlertReader]>,
) -> Result<Vec<Linked>, String> {
    if incidents.is_empty() {
        return Ok(Vec::new());
    }
    let feeds = reader.connector_feeds().map_err(|e| e.to_string())?;
    let last_read = |incident: &StoredToolIncident| {
        let its_own = feeds.iter().find(|feed| {
            (&*feed.feed, &feed.connector, &feed.environment)
                == ("incidents", &incident.connector, &incident.environment)
        });
        its_own.and_then(|feed| feed.last_good_ns)
    };
    let is_read = |incident: &StoredToolIncident| {
        let reads_it = |(name, environment): &AlertReader| {
            (name, environment) == (&incident.connector, &incident.environment)
        };
        readers.is_none_or(|readers| readers.iter().any(reads_it))
    };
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
            is_read: is_read(&incident),
            last_read_ns: last_read(&incident),
            incident,
        }
    };
    Ok(incidents.into_iter().map(with_links).collect())
}

/// The incident `reference` of the connector `owner`, as [`linked`].
fn one_linked(
    reader: &Reader,
    owner: &str,
    reference: &str,
    readers: Option<&[AlertReader]>,
) -> Result<Option<Linked>, String> {
    let found = reader.tool_incident(owner, reference);
    let found = found.map_err(|e| e.to_string())?;
    Ok(linked(reader, found.into_iter().collect(), readers)?.pop())
}

/// The incident `reference` of the connector `owner` as its causes need it.
pub(super) fn for_causes(
    reader: &Reader,
    owner: &str,
    reference: &str,
    readers: Option<&[AlertReader]>,
) -> Result<Option<ForCauses>, String> {
    let found = one_linked(reader, owner, reference, readers)?;
    Ok(found.map(|one| ForCauses {
        over_at_ns: one.over_at_ns(),
        no_test: one.no_test(),
        is_taken_back: one.incident.status == IncidentStatus::Withdrawn,
        post_mortem: one.incident.post_mortem,
    }))
}

/// The incidents of every tool, the newest first, and whether there are more.
pub(super) async fn list(state: &ApiState, view: View) -> Result<Value, ApiError> {
    let readers = state.connectors.incident_readers();
    let mut found = with_reader(&state.db_path, move |reader| {
        let most = u32::try_from(MOST_IN_LIST + 1).unwrap_or(u32::MAX);
        linked(
            reader,
            reader.tool_incidents(most).map_err(|e| e.to_string())?,
            readers.as_deref(),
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
    let missing = no_incident(&owner, &reference);
    let readers = state.connectors.incident_readers();
    let found = with_reader(&state.db_path, move |reader| {
        one_linked(reader, &owner, &reference, readers.as_deref())
    })
    .await?;
    let Some(one) = found else {
        return Err(missing);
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
