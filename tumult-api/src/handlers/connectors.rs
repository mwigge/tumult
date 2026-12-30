//! `GET /api/connectors` (Viewer): how far each connector of the operator
//! file is with the tool it reads, such as `SigNoz`, in the environments of
//! the caller.
//!
//! The answer never has an address or a key. Why a try failed is for
//! Operator and up (`"view": "full"`): it can name the file of a key. A tool
//! that is away does not make the daemon unready.

use axum::extract::State;
use axum::{Extension, Json};
use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_intelligence::generator::Readers;
use tumult_lake::{AlertReader, ConnectorFeed};

use crate::auth::Principal;
use crate::error::ApiError;
use crate::sql_util::{now_ns, with_reader};
use crate::ApiState;

/// How long after a try was due it counts as late: the job looks every few
/// seconds, and one tool can keep the others waiting.
const LATE_AFTER_NS: i64 = 15 * 60 * 1_000_000_000;

/// One connector of the operator file, without its address and its keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownConnector {
    /// Its name.
    pub name: String,
    /// The tool it connects to, for a person.
    pub kind: &'static str,
    /// The environment its facts belong to.
    pub environment: String,
    /// What it does: each feed it reads, and `runs` when it sends runs back.
    pub feeds: Vec<&'static str>,
}

/// The connectors file of this daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ConnectorsFile {
    /// The operator named none.
    #[default]
    None,
    /// The one the operator named breaks a rule, so nothing is read.
    NotTaken,
    /// Its connectors, in its order.
    Taken(Vec<KnownConnector>),
}

impl ConnectorsFile {
    /// The connectors that read alerts now, or `None` when a file was
    /// refused: it says nothing of what the operator set up.
    pub(crate) fn alert_readers(&self) -> Option<Vec<AlertReader>> {
        self.readers_of("alerts")
    }

    /// The same for the connectors that read incidents.
    pub(crate) fn incident_readers(&self) -> Option<Vec<AlertReader>> {
        self.readers_of("incidents")
    }

    /// Both of them.
    pub(crate) fn readers(&self) -> Option<Readers> {
        Some(Readers {
            alerts: self.alert_readers()?,
            incidents: self.incident_readers()?,
        })
    }

    fn readers_of(&self, feed: &str) -> Option<Vec<AlertReader>> {
        let known: &[KnownConnector] = match self {
            Self::NotTaken => return None,
            Self::None => &[],
            Self::Taken(known) => known,
        };
        let reads_it = known.iter().filter(|one| one.feeds.contains(&feed));
        let named = reads_it.map(|one| (one.name.clone(), one.environment.clone()));
        Some(named.collect())
    }
}

/// How a feed is at `now_ns`: `unknown` before the first try, `degraded`
/// when the last try failed or the next one is long due, else `up`.
fn state_of(feed: Option<&ConnectorFeed>, now_ns: i64) -> &'static str {
    let Some(feed) = feed else {
        return "unknown";
    };
    let late = now_ns.saturating_sub(feed.next_try_ns) > LATE_AFTER_NS;
    if feed.problem.is_some() || late {
        return "degraded";
    }
    "up"
}

/// The state of a connector from those of its feeds: the worst one.
fn worst(states: &[&'static str]) -> &'static str {
    ["degraded", "unknown"]
        .into_iter()
        .find(|state| states.contains(state))
        .unwrap_or("up")
}

fn shown(connector: &KnownConnector, feeds: &[ConnectorFeed], full: bool, now_ns: i64) -> Value {
    let held = |name: &str| {
        feeds.iter().find(|feed| {
            feed.connector == connector.name
                && feed.environment == connector.environment
                && feed.feed == name
        })
    };
    let rows: Vec<(&'static str, Value)> = connector
        .feeds
        .iter()
        .map(|name| {
            let feed = held(name);
            let state = state_of(feed, now_ns);
            let row = json!({
                "feed": name,
                "state": state,
                // Runs are sent one by one: no window is read.
                "read_to_ns": feed.filter(|_| *name != "runs").and_then(|f| f.read_to_ns),
                "last_good_ns": feed.and_then(|f| f.last_good_ns),
                "last_try_ns": feed.map(|f| f.last_try_ns),
                "next_try_ns": feed.map(|f| f.next_try_ns),
                "facts": feed.map(|f| f.facts),
                "note": feed.and_then(|f| f.note.as_ref()),
                "problem": feed.filter(|_| full).and_then(|f| f.problem.as_ref()),
            });
            (state, row)
        })
        .collect();
    let (states, rows): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    json!({
        "name": connector.name,
        "kind": connector.kind,
        "environment": connector.environment,
        "state": worst(&states),
        "feeds": rows,
    })
}

/// `GET /api/connectors`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let full = principal.role >= Role::Operator;
    let (file, known): (_, &[KnownConnector]) = match state.connectors.as_ref() {
        ConnectorsFile::None => ("none", &[]),
        ConnectorsFile::NotTaken => ("not_taken", &[]),
        ConnectorsFile::Taken(known) => ("taken", known),
    };
    let feeds = if known.is_empty() {
        Vec::new()
    } else {
        with_reader(&state.db_path, |reader| {
            reader.connector_feeds().map_err(|e| e.to_string())
        })
        .await?
    };
    let now = now_ns();
    let connectors: Vec<Value> = known
        .iter()
        .filter(|connector| principal.env_allowed(&connector.environment))
        .map(|connector| shown(connector, &feeds, full, now))
        .collect();
    Ok(Json(json!({
        "file": file,
        "view": if full { "full" } else { "outline" },
        "connectors": connectors,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_is_late_only_after_the_whole_wait() {
        let feed = ConnectorFeed {
            next_try_ns: 1_000,
            ..ConnectorFeed::default()
        };
        let state = |now_ns| state_of(Some(&feed), now_ns);

        assert_eq!(state(1_000 + LATE_AFTER_NS), "up");
        assert_eq!(state(1_001 + LATE_AFTER_NS), "degraded");
    }
}
