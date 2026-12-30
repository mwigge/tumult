//! The incidents that a connector reads from an incident tool, such as
//! `PagerDuty` (schema v42). They are rows of the tables of the imported
//! incidents (`incidents.rs`), with an owner that is no legal entity:
//! [`tool_owner`]. So a person links one to a service or a test as any other
//! incident, and no score of DORA reads it: no tool says that an incident is
//! major, or that an authority got a report of it.
//!
//! Its title and its post-mortem are in a table of their own,
//! `incident_texts`, that no SQL of a caller reads
//! ([`crate::caller_sql::PRIVATE_TABLES`]). The other tables have what
//! everybody may read, and no digest of the text. When its tool takes an
//! incident back or no longer shows it, its text goes.
//!
//! An incident has one row. An update in the tool changes that row, and when
//! Tumult first saw the incident stays. The links that a person made or
//! removed stay as the person left them.

use std::collections::HashSet;
use std::time::Duration;

use duckdb::{params, OptionalExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tumult_core::compliance::incidents::{FieldValue, LinkKind};

use crate::alerts::{envs_param, readers_param, AlertReader, ALERT_AFTER_RUN};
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
/// uses, so that its times stand where those of a report do.
const REFERENCE: &str = "2.1";
const STARTED: &str = "2.2";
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
    /// another one. Or it no longer shows it: it is private now, or deleted.
    /// The lake keeps no text of it.
    Withdrawn,
}

/// Which incidents a read has, each of them. The times are in unix
/// nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EveryIncident {
    /// Each one that the tool changed at this time or later.
    ChangedSince(i64),
    /// Each open one, and each one that was over at this time or later.
    OpenOrOverSince(i64),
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
    /// `None` when its tool took it back.
    pub title: Option<String>,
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
    tool_json: String,
    title: Option<String>,
    post_mortem: Option<String>,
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

/// The text of an incident, which not everybody may read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Text {
    title: String,
    post_mortem: Option<String>,
}

/// What the lake keeps of an incident before a read.
struct Before {
    environment: String,
    fields_json: String,
    tool_json: String,
    text: Option<Text>,
}

impl ToolIncident {
    /// The text to keep, when the lake kept `before`. None of one that its
    /// tool took back.
    fn text(&self, before: Option<&Text>) -> Option<Text> {
        if self.status == IncidentStatus::Withdrawn {
            return None;
        }
        let post_mortem = match &self.post_mortem {
            PostMortem::NotRead => before.and_then(|text| text.post_mortem.clone()),
            PostMortem::None => None,
            PostMortem::Text(text) => Some(text.clone()),
        };
        Some(Text {
            title: self.title.clone(),
            post_mortem,
        })
    }

    /// The times as fields of the template, by number.
    fn fields(&self) -> Value {
        let mut fields = Map::new();
        let mut put = |id: &str, value: Value| {
            fields.insert(id.to_owned(), value);
        };
        put(REFERENCE, json!(self.reference));
        put(STARTED, FieldValue::Time(self.started_at_ns).to_json());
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
    /// kind `source` at `asked_ns`, take back what is missing in them by
    /// `every`, and note that the post-mortem of each of `asked` was asked
    /// for. Call it in a transaction.
    pub(crate) fn keep_tool_incidents(
        &self,
        feed: &ConnectorFeed,
        source: IncidentSource,
        incidents: &[ToolIncident],
        every: Option<EveryIncident>,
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
        let missing = match every {
            Some(every) => self.missing_in(incidents, &owner, every)?,
            None => Vec::new(),
        };
        let mut changed: Vec<String> = Vec::new();
        for incident in incidents.iter().chain(&missing) {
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

    /// The incidents of `owner` that the lake keeps, that a read has by
    /// `every` and that are not in `seen`, each as one that its tool took
    /// back.
    fn missing_in(
        &self,
        seen: &[ToolIncident],
        owner: &str,
        every: EveryIncident,
    ) -> Result<Vec<ToolIncident>, StoreError> {
        let (or_open, since) = match every {
            EveryIncident::ChangedSince(at) => (false, at),
            EveryIncident::OpenOrOverSince(at) => (true, at),
        };
        let mut statement = self.conn.prepare(statements::IN_THE_READ)?;
        let kept = statement
            .query_map(params![owner, or_open, since], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<Vec<(String, String, i64)>, _>>()?;
        let seen: HashSet<&str> = seen.iter().map(|one| one.reference.as_str()).collect();
        kept.into_iter()
            .filter(|(reference, ..)| !seen.contains(reference.as_str()))
            .map(|(reference, said, changed_at_ns)| {
                let said: Said = serde_json::from_str(&said)?;
                Ok(ToolIncident {
                    reference,
                    title: String::new(),
                    status: IncidentStatus::Withdrawn,
                    severity: None,
                    link: said.link,
                    services: Vec::new(),
                    started_at_ns: said.started_at_ns,
                    ended_at_ns: said.ended_at_ns,
                    changed_at_ns,
                    post_mortem: PostMortem::None,
                })
            })
            .collect()
    }

    /// Keep one incident, and give its new content without its text, or
    /// `None` when the lake keeps it so already.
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
        let text_before = before.as_ref().and_then(|before| before.text.as_ref());
        let text = incident.text(text_before);
        if text.as_ref() != text_before {
            self.keep_text(import.owner, reference, text.as_ref())?;
        }
        let fields = incident.fields().to_string();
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
        let Before {
            environment: environment_before,
            fields_json,
            tool_json,
            text: text_before,
        } = before;
        let same = environment_before == environment
            && fields_json == fields
            && tool_json == said
            && text_before == text;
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
        let said_before: Said = serde_json::from_str(&tool_json)?;
        self.link_to_services(import, reference, &incident.services, &said_before.services)?;
        Ok(Some(content))
    }

    /// Keep `text` as the text of the incident `reference`, or none.
    fn keep_text(
        &self,
        owner: &str,
        reference: &str,
        text: Option<&Text>,
    ) -> Result<(), StoreError> {
        self.conn
            .execute(statements::DELETE_TEXT, params![owner, reference])?;
        if let Some(Text { title, post_mortem }) = text {
            let row = params![owner, reference, title, post_mortem];
            self.conn.execute(statements::INSERT_TEXT, row)?;
        }
        Ok(())
    }

    fn tool_incident_before(
        &self,
        owner: &str,
        reference: &str,
    ) -> Result<Option<Before>, StoreError> {
        let row = self
            .conn
            .query_row(statements::KEPT, params![owner, reference], |row| {
                let title: Option<String> = row.get(3)?;
                let post_mortem = row.get(4)?;
                Ok(Before {
                    environment: row.get(0)?,
                    fields_json: row.get(1)?,
                    tool_json: row.get(2)?,
                    text: title.map(|title| Text { title, post_mortem }),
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
            title: row.title,
            post_mortem: row.post_mortem,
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

    /// When the oldest incident of `connector` with a text in the lake was
    /// over, or when its tool last changed it, whichever came first.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn oldest_incident_text(&self, connector: &str) -> Result<Option<i64>, StoreError> {
        let owner = SqlParam::Text(tool_owner(connector));
        let rows = self.query_json_rows_bound(statements::OLDEST_TEXT, &[owner])?;
        Ok(rows.first().and_then(|row| row["oldest_ns"].as_i64()))
    }

    /// The incidents of tools in `envs` (every environment when empty) by
    /// service, the one that started last first: those that no run of Tumult
    /// was near and that their tool did not take back. An open one that none
    /// of `readers`, the connectors that read incidents now, reads is left
    /// out: nobody can tell if it ended. `None` when the caller does not know
    /// them. They started within
    /// [`INCIDENTS_BY_SERVICE_WINDOW`] of the newest one. A lake of a release
    /// without them has none.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn incidents_by_service(
        &self,
        envs: &[String],
        readers: Option<&[AlertReader]>,
    ) -> Result<Vec<IncidentOnService>, StoreError> {
        let version = self.query_json_rows(sql::store::SCHEMA_VERSION_AS_V)?;
        let version = version.first().and_then(|row| row["v"].as_i64());
        if version.is_none_or(|version| version < FIRST_SCHEMA) {
            return Ok(Vec::new());
        }
        let owners = readers.map(|readers| {
            let owner = |(name, environment): &AlertReader| (tool_owner(name), environment.clone());
            readers.iter().map(owner).collect::<Vec<AlertReader>>()
        });
        let ns = |time: Duration| i64::try_from(time.as_nanos()).unwrap_or(i64::MAX);
        let rows = self.query_json_rows_bound(
            statements::INCIDENTS_BY_SERVICE,
            &[
                envs_param(envs),
                SqlParam::Int(ns(INCIDENTS_BY_SERVICE_WINDOW)),
                SqlParam::Int(ns(ALERT_AFTER_RUN)),
                SqlParam::Int(i64::from(INCIDENTS_OF_A_SERVICE)),
                readers_param(owners.as_deref())?,
            ],
        )?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }
}
