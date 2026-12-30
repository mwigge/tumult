//! The alerts that other tools sent, such as Alertmanager and Grafana:
//! `alert_events`, one row for one alert from its start to its end. A
//! repeat changes no count of alerts: it is one more notice of its row. A
//! connector that finds the alert in its tool confirms the same row
//! (`outside.rs`).
//!
//! An alert on the service of a run, after its fault, is proof that the
//! monitoring saw the fault, and no finding. A read works that out, so an
//! alert finds a run that reached the lake after it.

use std::time::Duration;

use duckdb::{params, Statement};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::StoreError;
use crate::sql;
use crate::{Reader, SqlParam, Writer};

/// How long after the end of a run an alert may start and still count as
/// noticed in it: a rule of Prometheus waits for its `for:` before it fires.
pub const ALERT_AFTER_RUN: Duration = Duration::from_secs(5 * 60);

/// How long before the newest alert an alert may have started and still count
/// in [`Reader::alerts_by_name`]: 30 days.
pub const ALERTS_BY_NAME_WINDOW: Duration = Duration::from_secs(30 * 86_400);

/// The most names of alerts on one service that [`Reader::alerts_by_name`]
/// gives.
pub const ALERT_NAMES_OF_A_SERVICE: u32 = 1000;

/// The first schema that says which connector found an alert. No release has
/// an older one with alerts.
const FIRST_SCHEMA: i64 = 40;

/// Which kind of tool an alert is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlertSource {
    /// Prometheus Alertmanager, or a tool that sends the same form.
    Alertmanager,
    /// Grafana Alerting.
    Grafana,
    /// `SigNoz`, read by a connector.
    Signoz,
    /// Dynatrace, read by a connector.
    Dynatrace,
}

impl AlertSource {
    /// The name the lake keeps it under.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alertmanager => "alertmanager",
            Self::Grafana => "grafana",
            Self::Signoz => "signoz",
            Self::Dynatrace => "dynatrace",
        }
    }
}

/// What one notice says of one alert. The caller bounds every text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertNotice {
    /// Which kind of tool sent it.
    pub source: AlertSource,
    /// The environment of the token it came with.
    pub environment: String,
    /// What the source calls the set of labels of the alert.
    pub fingerprint: String,
    /// The name of the alert.
    pub name: String,
    /// The service it is about, when a label names one.
    pub service: Option<String>,
    /// How bad it is, in the words of the source.
    pub severity: Option<String>,
    /// One line about it, in the words of the source.
    pub summary: Option<String>,
    /// When it started, in unix nanoseconds.
    pub started_at_ns: i64,
    /// When it ended, `None` while it fires.
    pub resolved_at_ns: Option<i64>,
    /// What the source sent of it, as JSON.
    pub sent_json: String,
}

/// The nanoseconds of a millisecond.
const MS_NS: i64 = 1_000_000;

impl AlertNotice {
    /// The start of the millisecond the alert started in. A tool that is
    /// asked says the start to the millisecond, and its messages to the
    /// nanosecond.
    pub(crate) fn start_ms_ns(&self) -> i64 {
        self.started_at_ns - self.started_at_ns.rem_euclid(MS_NS)
    }

    /// The id of the alert: the same for each notice of it. A NUL ends each
    /// part, so two lists of parts never join to one text.
    pub(crate) fn id(&self) -> String {
        let mut hasher = Sha256::new();
        let started = self.started_at_ns.to_string();
        for part in [
            self.source.as_str(),
            &self.environment,
            &self.fingerprint,
            &started,
        ] {
            hasher.update(part.as_bytes());
            hasher.update([0]);
        }
        let hash = hasher.finalize();
        let hex: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
        format!("alert-{hex}")
    }
}

/// What became of the alerts of one message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AlertsKept {
    /// The alerts the lake did not know: a row each.
    pub new: usize,
    /// The alerts it knew: one more notice each.
    pub known: usize,
}

/// The run of Tumult an alert was noticed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertRun {
    /// The id of the run, `experiments.experiment_id`.
    pub id: String,
    /// The name of its experiment.
    pub name: Option<String>,
    /// The time to detect: from the fault of the run to the start of the
    /// alert.
    pub detected_after_ns: i64,
}

/// What Tumult knows of an alert now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlertState {
    /// It is open.
    Open,
    /// It ended.
    Past,
    /// It was open when a connector last found it, and nothing reads it any
    /// more: nobody can tell if it ended.
    Unknown,
}

/// A connector that reads alerts now, or incidents: its name, and their
/// environment.
pub type AlertReader = (String, String);

/// One alert: a row of `alert_events`, with the run it was noticed in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoredAlert {
    /// The id of the alert.
    pub id: String,
    /// Which kind of tool sent it.
    pub source: AlertSource,
    /// The environment of the token it came with.
    pub environment: String,
    /// What the source calls the set of labels of the alert.
    pub fingerprint: String,
    /// The name of the alert.
    pub name: String,
    /// The service it is about, when a label names one.
    pub service: Option<String>,
    /// How bad it is, in the words of the source.
    pub severity: Option<String>,
    /// One line about it, in the words of the source.
    pub summary: Option<String>,
    /// When it started, by the clock of the source.
    pub started_at_ns: i64,
    /// When it ended, `None` when nobody said that it did.
    pub resolved_at_ns: Option<i64>,
    /// Whether it is open, by [`AlertFilter::readers`].
    pub state: AlertState,
    /// When the first notice came.
    pub first_seen_ns: i64,
    /// When the last notice came.
    pub last_seen_ns: i64,
    /// How many notices came: 0 when only a connector found it.
    pub notices: i64,
    /// What the source sent of it, as JSON.
    pub sent_json: String,
    /// The connector that found it in its tool; `None` when only a message
    /// told of it.
    pub connector: Option<String>,
    /// When that connector last found it there.
    pub confirmed_ns: Option<i64>,
    /// The run it was noticed in.
    #[serde(skip)]
    pub run: Option<AlertRun>,
}

/// A row of `sql::alerts::ALERTS`: the alert, and the run it was noticed in
/// as columns.
#[derive(Deserialize)]
struct AlertRow {
    #[serde(flatten)]
    alert: StoredAlert,
    run_id: Option<String>,
    run_name: Option<String>,
    detected_after_ns: Option<i64>,
}

impl From<AlertRow> for StoredAlert {
    fn from(row: AlertRow) -> Self {
        let noticed = row.run_id.zip(row.detected_after_ns);
        let run = noticed.map(|(id, detected_after_ns)| AlertRun {
            id,
            name: row.run_name,
            detected_after_ns,
        });
        Self { run, ..row.alert }
    }
}

/// Which alerts a read lists. A field left empty keeps every alert.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlertFilter {
    /// The environments to read. Empty: every environment.
    pub envs: Vec<String>,
    /// Only the open ones, or only the others.
    pub open: Option<bool>,
    /// The kind of tool that sent them.
    pub source: Option<AlertSource>,
    /// The service they are about.
    pub service: Option<String>,
    /// The first start, in unix nanoseconds, included. An open alert is
    /// listed whenever it started.
    pub from_ns: Option<i64>,
    /// The run they were noticed in.
    pub run: Option<String>,
    /// The connectors that read alerts now. An alert that only another
    /// connector told of is [`AlertState::Unknown`] until it ends. `None`
    /// when the caller does not know them: no alert is unknown then.
    pub readers: Option<Vec<AlertReader>>,
}

/// The alerts of one name on one service that no run of Tumult was near.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AlertsOfAName {
    /// The environment of the token they came with.
    pub environment: String,
    /// The service they are about.
    pub service: String,
    /// The name of the alerts.
    pub name: String,
    /// The value of their label `tumult_symptom`, when they have one.
    pub symptom: Option<String>,
    /// How many alerts: each start is one.
    pub alerts: i64,
    /// How many of them are open.
    pub open: i64,
    /// When the first of them started, by the clock of the source.
    pub first_started_at_ns: i64,
    /// When the last of them started, by the clock of the source.
    pub last_started_at_ns: i64,
    /// When Tumult first saw the newest of them.
    pub newest_seen_ns: i64,
}

/// The environments `envs` as a parameter: NULL for every one.
pub(crate) fn envs_param(envs: &[String]) -> SqlParam {
    if envs.is_empty() {
        return SqlParam::Null;
    }
    SqlParam::text_list(envs)
}

/// The connectors `readers` as a parameter: NULL when they are not known.
pub(crate) fn readers_param(readers: Option<&[AlertReader]>) -> Result<SqlParam, StoreError> {
    let Some(readers) = readers else {
        return Ok(SqlParam::Null);
    };
    Ok(SqlParam::Text(serde_json::to_string(readers)?))
}

/// `value` as a parameter: NULL when there is none.
fn text_param(value: Option<&str>) -> SqlParam {
    value.map_or(SqlParam::Null, |text| SqlParam::Text(text.to_owned()))
}

impl Writer {
    /// Keep the alerts of one message that came at `now_ns`, all or none:
    /// a new row for an alert the lake does not know, and one more notice
    /// for an alert it knows.
    ///
    /// # Errors
    /// Returns an error if a write fails; nothing of the message is kept
    /// then.
    pub fn keep_alerts(
        &self,
        notices: &[AlertNotice],
        now_ns: i64,
    ) -> Result<AlertsKept, StoreError> {
        crate::with_tx(&self.conn, || {
            let mut note = self.conn.prepare(sql::alerts::NOTE_ALERT)?;
            let mut insert = self.conn.prepare(sql::alerts::INSERT_ALERT)?;
            let mut kept = AlertsKept::default();
            for notice in notices {
                if keep_alert(&mut note, &mut insert, notice, now_ns)? {
                    kept.new += 1;
                } else {
                    kept.known += 1;
                }
            }
            Ok(kept)
        })
    }
}

/// Keep one notice with the statements `note` ([`sql::alerts::NOTE_ALERT`])
/// and `insert` ([`sql::alerts::INSERT_ALERT`]); whether its alert is new.
fn keep_alert(
    note: &mut Statement<'_>,
    insert: &mut Statement<'_>,
    notice: &AlertNotice,
    now_ns: i64,
) -> Result<bool, StoreError> {
    let id = notice.id();
    let noted = note.execute(params![
        notice.resolved_at_ns,
        now_ns,
        notice.summary,
        notice.sent_json,
        notice.start_ms_ns(),
        id,
        notice.environment,
        notice.fingerprint,
    ])?;
    if noted > 0 {
        return Ok(false);
    }
    insert.execute(params![
        id,
        notice.source.as_str(),
        notice.environment,
        notice.fingerprint,
        notice.name,
        notice.service,
        notice.severity,
        notice.summary,
        notice.started_at_ns,
        notice.resolved_at_ns,
        now_ns,
        now_ns,
        notice.sent_json,
    ])?;
    Ok(true)
}

impl Reader {
    /// The alerts `filter` keeps, at most `limit` of them, the one that
    /// started last first, each with the run it was noticed in.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn alerts(&self, filter: &AlertFilter, limit: u32) -> Result<Vec<StoredAlert>, StoreError> {
        let after = i64::try_from(ALERT_AFTER_RUN.as_nanos()).unwrap_or(i64::MAX);
        let rows = self.query_json_rows_bound(
            sql::alerts::ALERTS,
            &[
                envs_param(&filter.envs),
                filter
                    .open
                    .map_or(SqlParam::Null, |open| SqlParam::Int(i64::from(open))),
                text_param(filter.source.map(AlertSource::as_str)),
                text_param(filter.service.as_deref()),
                filter.from_ns.map_or(SqlParam::Null, SqlParam::Int),
                text_param(filter.run.as_deref()),
                SqlParam::Int(after),
                SqlParam::Int(i64::from(limit)),
                readers_param(filter.readers.as_deref())?,
            ],
        )?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value::<AlertRow>(row)?.into()))
            .collect()
    }

    /// The alerts of `envs` (every environment when empty) that name a
    /// service and were noticed in no run, by service and name, the one that
    /// started last first. They started within [`ALERTS_BY_NAME_WINDOW`] of
    /// the newest one. An alert that is [`AlertState::Unknown`] by `readers`,
    /// as in [`AlertFilter::readers`], is left out. A lake of a release
    /// without alerts has none.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn alerts_by_name(
        &self,
        envs: &[String],
        readers: Option<&[AlertReader]>,
    ) -> Result<Vec<AlertsOfAName>, StoreError> {
        let version = self.query_json_rows(sql::store::SCHEMA_VERSION_AS_V)?;
        let version = version.first().and_then(|row| row["v"].as_i64());
        if version.is_none_or(|version| version < FIRST_SCHEMA) {
            return Ok(Vec::new());
        }
        let ns = |time: Duration| i64::try_from(time.as_nanos()).unwrap_or(i64::MAX);
        let rows = self.query_json_rows_bound(
            sql::alerts::ALERTS_BY_NAME,
            &[
                envs_param(envs),
                SqlParam::Null,
                SqlParam::Null,
                SqlParam::Null,
                SqlParam::Null,
                SqlParam::Int(ns(ALERTS_BY_NAME_WINDOW)),
                SqlParam::Int(ns(ALERT_AFTER_RUN)),
                SqlParam::Int(i64::from(ALERT_NAMES_OF_A_SERVICE)),
                readers_param(readers)?,
            ],
        )?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }

    /// When the last notice of an alert came in `envs` (every environment
    /// when empty), or `None` when none ever did.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn last_alert_notice(&self, envs: &[String]) -> Result<Option<i64>, StoreError> {
        let rows = self.query_json_rows_bound(sql::alerts::LAST_NOTICE, &[envs_param(envs)])?;
        Ok(rows.first().and_then(|row| row["last_ns"].as_i64()))
    }
}
