//! The incidents that a connector reads from an incident tool, such as
//! `PagerDuty` (schema v42). They are rows of the tables of the imported
//! incidents (`incidents.rs`), with an owner that is no legal entity:
//! [`tool_owner`]. So a person links one to a service or a test as any other
//! incident, and no score of DORA reads it: no tool says that an incident is
//! major, or that an authority got a report of it.
//!
//! An incident has one row. An update in the tool changes that row, and when
//! Tumult first saw the incident stays. The links that a person made or
//! removed stay as the person left them.

use std::time::Duration;

use duckdb::{params, OptionalExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tumult_core::compliance::incidents::{FieldValue, LinkKind};

use crate::alerts::{envs_param, ALERT_AFTER_RUN};
use crate::error::StoreError;
use crate::ict::input_hash;
use crate::incidents::IncidentLink;
use crate::sql::tool_incidents as statements;
use crate::{sql, ConnectorFeed, Reader, SqlParam, Writer};

/// What the owner of the incidents of a connector starts with. No LEI has a
/// colon.
const OWNER_PREFIX: &str = "tool:";

/// How long before the newest incident one may have started and still lead to
/// a test in [`Reader::incidents_by_service`]: 30 days, as for an alert.
pub const INCIDENTS_BY_SERVICE_WINDOW: Duration = Duration::from_secs(30 * 86_400);

/// The most incidents of one service that [`Reader::incidents_by_service`]
/// gives.
pub const INCIDENTS_OF_A_SERVICE: u32 = 1000;

/// The first schema with the incidents of tools.
const FIRST_SCHEMA: i64 = 42;

/// The numbers of the fields of the incident template that a row of a tool
/// uses, so that its text and its times stand where those of a report do.
const REFERENCE: &str = "2.1";
const STARTED: &str = "2.2";
const TITLE: &str = "2.4";
const POST_MORTEM: &str = "4.5";
const ENDED: &str = "4.8";

/// The owner of the incidents that the connector `connector` reads: what
/// stands in the place of the LEI.
#[must_use]
pub fn tool_owner(connector: &str) -> String {
    format!("{OWNER_PREFIX}{connector}")
}

/// The connector whose incidents have the owner `owner`, or `None` when it
/// is no connector.
#[must_use]
pub fn connector_of(owner: &str) -> Option<&str> {
    owner.strip_prefix(OWNER_PREFIX)
}

/// The kind of tool an incident is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IncidentSource {
    /// `PagerDuty`.
    PagerDuty,
    /// incident.io.
    #[serde(rename = "incident_io")]
    IncidentIo,
}

impl IncidentSource {
    /// The name the lake keeps it under.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PagerDuty => "pagerduty",
            Self::IncidentIo => "incident_io",
        }
    }
}

/// How an incident is in its tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IncidentStatus {
    /// Somebody still works on it.
    Open,
    /// It is over.
    Over,
    /// The tool says that it was none: declined, cancelled or merged into
    /// another one.
    Withdrawn,
}

/// What a read says of the post-mortem of an incident.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PostMortem {
    /// Nothing: what the lake keeps stays.
    #[default]
    NotRead,
    /// The tool has none.
    None,
    /// Its text. The caller bounds it.
    Text(String),
}

/// One incident as its tool says it now. The caller bounds every text, and
/// leaves out who worked on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolIncident {
    /// What the tool calls it, such as `INC-42`.
    pub reference: String,
    pub title: String,
    pub status: IncidentStatus,
    /// How bad it is, in the words of the tool.
    pub severity: Option<String>,
    /// Its page in the tool.
    pub link: Option<String>,
    /// The services it is about, as the tool names them.
    pub services: Vec<String>,
    /// When the tool opened it, in unix nanoseconds.
    pub started_at_ns: i64,
    /// When it was over, when the tool says so.
    pub ended_at_ns: Option<i64>,
    /// When the tool last changed it.
    pub changed_at_ns: i64,
    pub post_mortem: PostMortem,
}

/// What the lake keeps of an incident in `tool_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    status: IncidentStatus,
    severity: Option<String>,
    link: Option<String>,
    services: Vec<String>,
    started_at_ns: i64,
    ended_at_ns: Option<i64>,
}

/// One incident of a tool in the lake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredToolIncident {
    /// The owner: [`tool_owner`].
    pub owner: String,
    /// The connector that read it.
    pub connector: String,
    pub reference: String,
    pub source: IncidentSource,
    /// The environment of the connector.
    pub environment: String,
    pub title: String,
    /// Its post-mortem, when Tumult read one.
    pub post_mortem: Option<String>,
    pub status: IncidentStatus,
    pub severity: Option<String>,
    pub link: Option<String>,
    pub started_at_ns: i64,
    pub ended_at_ns: Option<i64>,
    /// When the tool last changed it.
    pub changed_at_ns: i64,
    /// When Tumult first saw it.
    pub first_seen_ns: i64,
}

/// A row of `sql::tool_incidents::INCIDENTS`.
#[derive(Deserialize)]
struct Row {
    owner: String,
    reference: String,
    source: IncidentSource,
    environment: String,
    fields_json: String,
    tool_json: String,
    changed_at_ns: i64,
    first_seen_ns: i64,
}

/// An incident of a tool on one service, which no run of Tumult was near.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IncidentOnService {
    pub environment: String,
    /// The service it is linked to.
    pub service: String,
    /// The owner: [`tool_owner`].
    pub owner: String,
    pub reference: String,
    /// The title, which is text of others.
    pub title: Option<String>,
    /// Whether somebody still works on it.
    pub open: bool,
    pub started_at_ns: i64,
    /// When Tumult first saw it.
    pub first_seen_ns: i64,
}

/// What the lake keeps of an incident before a read.
struct Before {
    environment: String,
    fields_json: String,
    tool_json: String,
}

impl ToolIncident {
    /// The text and the times as fields of the template, by number.
    fn fields(&self, post_mortem: Option<&str>) -> Value {
        let mut fields = Map::new();
        let mut put = |id: &str, value: Value| {
            fields.insert(id.to_owned(), value);
        };
        put(REFERENCE, json!(self.reference));
        put(STARTED, FieldValue::Time(self.started_at_ns).to_json());
        put(TITLE, json!(self.title));
        if let Some(text) = post_mortem {
            put(POST_MORTEM, json!(text));
        }
        if let Some(ended) = self.ended_at_ns {
            put(ENDED, FieldValue::Time(ended).to_json());
        }
        Value::Object(fields)
    }

    fn said(&self) -> Said {
        Said {
            status: self.status,
            severity: self.severity.clone(),
            link: self.link.clone(),
            services: self.services.clone(),
            started_at_ns: self.started_at_ns,
            ended_at_ns: self.ended_at_ns,
        }
    }
}

/// The text of the field `id` in `fields_json`.
fn field(fields_json: &str, id: &str) -> Result<Option<String>, StoreError> {
    let fields: Value = serde_json::from_str(fields_json)?;
    Ok(fields[id].as_str().map(ToOwned::to_owned))
}

/// The one import that a read makes of what is new or changed in it.
struct Import<'a> {
    id: String,
    owner: &'a str,
    /// Who the links of the read are from.
    by: String,
    at_ns: i64,
}

impl Writer {
    /// Keep the incidents `incidents` that `feed` read from a tool of the
    /// kind `source` at `asked_ns`, and note that the post-mortem of each of
    /// `asked` was asked for. Call it in a transaction.
    pub(crate) fn keep_tool_incidents(
        &self,
        feed: &ConnectorFeed,
        source: IncidentSource,
        incidents: &[ToolIncident],
        asked: &[String],
        asked_ns: i64,
    ) -> Result<(), StoreError> {
        let owner = tool_owner(&feed.connector);
        let import = Import {
            id: format!("read-{}", &input_hash(&format!("{owner} {asked_ns}"))[..16]),
            owner: &owner,
            by: format!("connector {}", feed.connector),
            at_ns: asked_ns,
        };
        let mut changed: Vec<String> = Vec::new();
        for incident in incidents {
            let now = self.keep_tool_incident(&import, &feed.environment, source, incident)?;
            changed.extend(now);
        }
        for reference in asked {
            let row = params![asked_ns, owner, reference];
            self.conn.execute(statements::NOTE_ASKED, row)?;
        }
        if changed.is_empty() {
            return Ok(());
        }
        let started = incidents.iter().map(|one| one.started_at_ns).min();
        self.conn.execute(
            sql::incidents::INSERT_IMPORT,
            params![
                import.id,
                owner,
                source.as_str(),
                input_hash(&changed.concat()),
                day(started.unwrap_or(asked_ns)),
                day(asked_ns),
                import.by,
                asked_ns,
                i64::try_from(changed.len()).unwrap_or(i64::MAX),
            ],
        )?;
        Ok(())
    }

    /// Keep one incident, and give its new content, or `None` when the lake
    /// keeps it so already.
    fn keep_tool_incident(
        &self,
        import: &Import<'_>,
        environment: &str,
        source: IncidentSource,
        incident: &ToolIncident,
    ) -> Result<Option<String>, StoreError> {
        let reference = &incident.reference;
        let before = self.tool_incident_before(import.owner, reference)?;
        if before.is_none() && incident.status == IncidentStatus::Withdrawn {
            return Ok(None);
        }
        let kept_text = match &before {
            Some(before) => field(&before.fields_json, POST_MORTEM)?,
            None => None,
        };
        let text = match &incident.post_mortem {
            PostMortem::NotRead => kept_text.as_deref(),
            PostMortem::None => None,
            PostMortem::Text(text) => Some(text.as_str()),
        };
        let fields = incident.fields(text).to_string();
        let said = serde_json::to_string(&incident.said())?;
        let content = format!("{fields}{said}");
        let hash = input_hash(&content);
        let Some(before) = before else {
            self.conn.execute(
                statements::INSERT,
                params![
                    import.owner,
                    reference,
                    incident.changed_at_ns,
                    hash,
                    fields,
                    source.as_str(),
                    import.id,
                    import.at_ns,
                    environment,
                    said,
                ],
            )?;
            self.link_to_services(import, reference, &incident.services, &[])?;
            return Ok(Some(content));
        };
        let same = (&before.environment, &before.fields_json, &before.tool_json)
            == (&environment.to_owned(), &fields, &said);
        if same {
            return Ok(None);
        }
        self.conn.execute(
            statements::UPDATE,
            params![
                incident.changed_at_ns,
                hash,
                fields,
                import.id,
                environment,
                said,
                import.owner,
                reference,
            ],
        )?;
        let said_before: Said = serde_json::from_str(&before.tool_json)?;
        self.link_to_services(import, reference, &incident.services, &said_before.services)?;
        Ok(Some(content))
    }

    fn tool_incident_before(
        &self,
        owner: &str,
        reference: &str,
    ) -> Result<Option<Before>, StoreError> {
        let row = self
            .conn
            .query_row(statements::KEPT, params![owner, reference], |row| {
                Ok(Before {
                    environment: row.get(0)?,
                    fields_json: row.get(1)?,
                    tool_json: row.get(2)?,
                })
            });
        Ok(row.optional()?)
    }

    /// Link the incident `reference` to the services `now` that its tool
    /// names and did not name `before`, and remove the links to those it no
    /// longer names. A link that a person removed does not come back, since
    /// the tool named its service before.
    fn link_to_services(
        &self,
        import: &Import<'_>,
        reference: &str,
        now: &[String],
        before: &[String],
    ) -> Result<(), StoreError> {
        for service in now.iter().filter(|service| !before.contains(service)) {
            let link = IncidentLink {
                reference: reference.to_owned(),
                kind: LinkKind::Service,
                target: service.clone(),
                added_by: import.by.clone(),
                added_at_ns: import.at_ns,
                import_id: Some(import.id.clone()),
            };
            self.put_link(import.owner, &link)?;
        }
        for service in before.iter().filter(|service| !now.contains(service)) {
            let link = params![import.owner, reference, service];
            self.conn.execute(statements::DELETE_SERVICE_LINK, link)?;
        }
        Ok(())
    }
}

/// The UTC day of `at_ns`, as the lake takes a day.
fn day(at_ns: i64) -> String {
    let at = chrono::DateTime::from_timestamp_nanos(at_ns);
    at.format("%Y-%m-%d").to_string()
}

impl TryFrom<Row> for StoredToolIncident {
    type Error = StoreError;

    fn try_from(row: Row) -> Result<Self, StoreError> {
        let Said {
            status,
            severity,
            link,
            started_at_ns,
            ended_at_ns,
            ..
        } = serde_json::from_str(&row.tool_json)?;
        Ok(Self {
            connector: connector_of(&row.owner).unwrap_or_default().to_owned(),
            title: field(&row.fields_json, TITLE)?.unwrap_or_default(),
            post_mortem: field(&row.fields_json, POST_MORTEM)?,
            owner: row.owner,
            reference: row.reference,
            source: row.source,
            environment: row.environment,
            status,
            severity,
            link,
            started_at_ns,
            ended_at_ns,
            changed_at_ns: row.changed_at_ns,
            first_seen_ns: row.first_seen_ns,
        })
    }
}

impl Reader {
    /// The incidents of every connector, the one that started last first, at
    /// most `limit`.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row does not hold.
    pub fn tool_incidents(&self, limit: u32) -> Result<Vec<StoredToolIncident>, StoreError> {
        self.stored_tool_incidents(None, limit)
    }

    /// The incident `reference` of the owner `owner`.
    ///
    /// # Errors
    /// Returns an error if the query fails or the row does not hold.
    pub fn tool_incident(
        &self,
        owner: &str,
        reference: &str,
    ) -> Result<Option<StoredToolIncident>, StoreError> {
        let found = self.stored_tool_incidents(Some((owner, reference)), 1)?;
        Ok(found.into_iter().next())
    }

    fn stored_tool_incidents(
        &self,
        one: Option<(&str, &str)>,
        limit: u32,
    ) -> Result<Vec<StoredToolIncident>, StoreError> {
        let text = |text: Option<&str>| text.map_or(SqlParam::Null, |t| SqlParam::Text(t.into()));
        let rows = self.query_json_rows_bound(
            statements::INCIDENTS,
            &[
                text(one.map(|(owner, _)| owner)),
                text(one.map(|(_, reference)| reference)),
                SqlParam::Int(i64::from(limit)),
            ],
        )?;
        rows.into_iter()
            .map(|row| serde_json::from_value::<Row>(row)?.try_into())
            .collect()
    }

    /// The references of the incidents of `connector` whose post-mortem to
    /// ask for: they are over, their tool changed them since `since_ns`, and
    /// Tumult did not ask since `asked_before_ns`. At most `limit`, the one
    /// that waits longest first.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn post_mortems_to_ask(
        &self,
        connector: &str,
        since_ns: i64,
        asked_before_ns: i64,
        limit: u32,
    ) -> Result<Vec<String>, StoreError> {
        let rows = self.query_json_rows_bound(
            statements::TEXTS_TO_ASK,
            &[
                SqlParam::Text(tool_owner(connector)),
                SqlParam::Int(since_ns),
                SqlParam::Int(asked_before_ns),
                SqlParam::Int(i64::from(limit)),
            ],
        )?;
        let reference = |row: Value| Some(row["reference"].as_str()?.to_owned());
        Ok(rows.into_iter().filter_map(reference).collect())
    }

    /// The incidents of tools in `envs` (every environment when empty) by
    /// service, the one that started last first: those that no run of Tumult
    /// was near and that their tool did not take back. They started within
    /// [`INCIDENTS_BY_SERVICE_WINDOW`] of the newest one. A lake of a release
    /// without them has none.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn incidents_by_service(
        &self,
        envs: &[String],
    ) -> Result<Vec<IncidentOnService>, StoreError> {
        let version = self.query_json_rows(sql::store::SCHEMA_VERSION_AS_V)?;
        let version = version.first().and_then(|row| row["v"].as_i64());
        if version.is_none_or(|version| version < FIRST_SCHEMA) {
            return Ok(Vec::new());
        }
        let ns = |time: Duration| i64::try_from(time.as_nanos()).unwrap_or(i64::MAX);
        let rows = self.query_json_rows_bound(
            statements::INCIDENTS_BY_SERVICE,
            &[
                envs_param(envs),
                SqlParam::Int(ns(INCIDENTS_BY_SERVICE_WINDOW)),
                SqlParam::Int(ns(ALERT_AFTER_RUN)),
                SqlParam::Int(i64::from(INCIDENTS_OF_A_SERVICE)),
            ],
        )?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }
}
