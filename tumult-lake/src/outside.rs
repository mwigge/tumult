//! What the connectors read from the tools a team already uses, such as
//! `SigNoz`: the services, the calls between them, the alerts and a few
//! hourly series. Each fact keeps its source, its environment, when the
//! source saw it and when Tumult last found it there. Nothing here is
//! declared, and what two sources saw is never added up.
//!
//! A read and how far it came are stored in one transaction, so a stop in
//! the middle loses both and the next read asks again. The same read twice
//! gives the same rows.

use std::time::Duration;

use duckdb::params;
use serde::{Deserialize, Serialize};

use crate::alerts::AlertNotice;
use crate::error::StoreError;
use crate::sql::outside as statements;
use crate::{EveryIncident, IncidentSource, Reader, SqlParam, ToolIncident, Writer};

/// The most services the lake keeps of one source.
pub const OUTSIDE_SERVICES: usize = 5_000;

/// The most calls between services the lake keeps of one source.
pub const OUTSIDE_CALLS: usize = 20_000;

/// The most rows of hourly series that one source adds for one UTC day:
/// two series of 50 services.
pub const OUTSIDE_HOURS_A_DAY: usize = 2_400;

/// How long a service or a call stays after its source saw it last: longer
/// than any range that the Star Map takes.
const KEEP_SEEN: Duration = Duration::from_secs(90 * 86_400);

/// How long an hour of a series stays.
const KEEP_HOURS: Duration = Duration::from_secs(400 * 86_400);

/// A service that a source saw, with the numbers of the window it was seen
/// in. A source that gives no number leaves it out.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OutsideService {
    /// Its name, as the source writes it.
    pub service: String,
    /// The id the source has for it, when that is not its name.
    pub remote_id: Option<String>,
    /// Requests a second.
    pub calls_per_s: Option<f64>,
    /// The share of them that failed, from 0 to 1.
    pub error_share: Option<f64>,
    /// The time that 99 of 100 stay under, in nanoseconds.
    pub p99_ns: Option<f64>,
}

/// What a source says the called end of a call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    /// A service, which sends telemetry of its own.
    Service,
    /// Something that only its callers tell of, such as a database.
    Peer,
}

/// Calls from one service to another that a source saw.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OutsideCall {
    /// The service that calls.
    pub client: String,
    /// What it calls.
    pub server: String,
    /// What the called end is; `None` when the source does not say.
    pub server_kind: Option<ServerKind>,
    /// Calls a second.
    pub calls_per_s: Option<f64>,
    /// The share of them that failed, from 0 to 1.
    pub error_share: Option<f64>,
    /// The time that 99 of 100 stay under, in nanoseconds.
    pub p99_ns: Option<f64>,
}

/// One complete UTC hour of one series of a service.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutsideHour {
    /// The service.
    pub service: String,
    /// What was measured, such as `p99_ns`.
    pub series: String,
    /// The start of the hour, in unix nanoseconds.
    pub hour_ns: i64,
    /// The smallest value.
    pub low: f64,
    /// The mean of the values.
    pub mean: f64,
    /// The largest value.
    pub high: f64,
    /// How many values the source gave.
    pub points: u32,
}

/// The facts of one read.
#[derive(Debug, Clone, PartialEq)]
pub enum OutsideFacts {
    /// The services seen in the window.
    Services(Vec<OutsideService>),
    /// The calls seen in the window.
    Calls(Vec<OutsideCall>),
    /// The alerts that are open now.
    Alerts {
        /// Each open alert.
        open: Vec<AlertNotice>,
        /// Alerts that the tool says have ended, each with its end. One that
        /// the lake does not know stays unknown.
        ended: Vec<AlertNotice>,
        /// `open` has every open alert that started at this time or later,
        /// in unix nanoseconds: one of those that is not there has ended.
        /// `None` when it is only a part, which says nothing of the others.
        every_since_ns: Option<i64>,
    },
    /// Hours of series.
    Hours(Vec<OutsideHour>),
    /// The incidents of an incident tool.
    Incidents {
        /// The kind of the tool.
        source: IncidentSource,
        /// Each incident of the window.
        seen: Vec<ToolIncident>,
        /// Which incidents are in `seen` for sure: one of these that the lake
        /// keeps and that is not there is taken back, and its text goes.
        /// `None` when `seen` is only a part.
        every: Option<EveryIncident>,
        /// The references of those whose post-mortem was asked for.
        asked: Vec<String>,
    },
}

/// One read of a source.
#[derive(Debug, Clone, PartialEq)]
pub struct OutsideRead {
    /// The end of the window that was asked for, in unix nanoseconds.
    pub seen_ns: i64,
    /// When Tumult asked, in unix nanoseconds.
    pub asked_ns: i64,
    /// What came.
    pub facts: OutsideFacts,
}

/// How far a connector is with one feed: a row of `connector_feeds`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorFeed {
    /// The name of the connector.
    pub connector: String,
    /// The environment its facts belong to.
    pub environment: String,
    /// The feed, such as `services`, or `runs` for what is sent back.
    pub feed: String,
    /// The end of the last window that was read, `None` before the first.
    pub read_to_ns: Option<i64>,
    /// When Tumult last tried.
    pub last_try_ns: i64,
    /// When a try last went well.
    pub last_good_ns: Option<i64>,
    /// When Tumult tries again.
    pub next_try_ns: i64,
    /// How many tries in a row failed.
    pub failures: i64,
    /// Why the last try failed, in plain words; `None` when it went well.
    pub problem: Option<String>,
    /// What a person should know of a try that went well, such as that the
    /// answer was only a part.
    pub note: Option<String>,
    /// How many facts the last good try brought.
    pub facts: i64,
}

/// A finished run that a connector has not told its tool of.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RunToSend {
    /// The id of the run, `experiments.experiment_id`.
    pub run_id: String,
    /// The name of its experiment.
    pub title: Option<String>,
    /// The service it tested.
    pub target: Option<String>,
    /// The kind of its fault.
    pub fault: Option<String>,
    /// How it ended.
    pub outcome: String,
    /// When it started, in unix nanoseconds.
    pub started_ns: i64,
    /// When it ended, in unix nanoseconds.
    pub ended_ns: i64,
}

/// One hour of one series, as the look for odd behaviour reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesHour {
    /// The environment of the connector.
    pub environment: String,
    /// The service.
    pub service: String,
    /// The connector.
    pub source: String,
    /// What was measured, such as `p99_ns`.
    pub series: String,
    /// The start of the hour, in unix nanoseconds.
    pub hour_ns: i64,
    /// The mean of its values.
    pub mean: f64,
}

/// When a run took place, and on what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTime {
    /// The id of the run, `experiments.experiment_id`.
    pub run_id: String,
    /// The name of its experiment.
    pub title: Option<String>,
    /// The service it tested.
    pub target: Option<String>,
    /// The environment it was in.
    pub environment: String,
    /// When it started, in unix nanoseconds.
    pub started_ns: i64,
    /// When it ended, in unix nanoseconds. Never before it started, also when
    /// the clock was set back during the run.
    pub ended_ns: i64,
}

fn nanos(time: Duration) -> i64 {
    i64::try_from(time.as_nanos()).unwrap_or(i64::MAX)
}

fn rows_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

impl Writer {
    /// Store what a connector read, and `feed`, how far it is now: both or
    /// neither. `read` is `None` when the try brought nothing, as one that
    /// failed; the facts of before then stay as they are.
    ///
    /// # Errors
    /// Returns an error if a write fails; nothing is stored then.
    pub fn keep_outside(
        &self,
        feed: &ConnectorFeed,
        read: Option<&OutsideRead>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            if let Some(read) = read {
                self.keep_facts(feed, read)?;
            }
            self.keep_feed(feed)
        })
    }

    /// Put `hours`, of `environment`, in the place of every hour that the lake
    /// holds of `source`: both or neither. No connector does this. It is for
    /// the made-up hours of a demo.
    ///
    /// # Errors
    /// Returns an error if a write fails; the hours of before stay then.
    pub fn replace_hours(
        &self,
        source: &str,
        environment: &str,
        hours: &[OutsideHour],
        now_ns: i64,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.conn
                .execute(statements::PRUNE_HOURS, params![source, i64::MAX])?;
            self.keep_hours(source, environment, hours, now_ns)
        })
    }

    /// Note that `connector` told its tool of the run `run_id`.
    ///
    /// # Errors
    /// Returns an error if the insert fails.
    pub fn note_sent_run(
        &self,
        connector: &str,
        run_id: &str,
        now_ns: i64,
    ) -> Result<(), StoreError> {
        let row = params![connector, run_id, now_ns];
        self.conn.execute(statements::INSERT_SENT_RUN, row)?;
        Ok(())
    }

    fn keep_facts(&self, feed: &ConnectorFeed, read: &OutsideRead) -> Result<(), StoreError> {
        match &read.facts {
            OutsideFacts::Services(services) => self.keep_seen(
                feed,
                read,
                &serde_json::to_string(services)?,
                [statements::UPDATE_SERVICES, statements::INSERT_SERVICES],
                (statements::PRUNE_SERVICES, OUTSIDE_SERVICES),
            ),
            OutsideFacts::Calls(calls) => self.keep_seen(
                feed,
                read,
                &serde_json::to_string(calls)?,
                [statements::UPDATE_CALLS, statements::INSERT_CALLS],
                (statements::PRUNE_CALLS, OUTSIDE_CALLS),
            ),
            OutsideFacts::Alerts {
                open,
                ended,
                every_since_ns,
            } => {
                self.keep_open_alerts(feed, open, read.asked_ns)?;
                self.end_alerts(feed, ended, read.asked_ns)?;
                if let Some(since) = every_since_ns {
                    let missing = params![feed.connector, feed.environment, read.asked_ns, since];
                    self.conn.execute(statements::END_ALERTS, missing)?;
                }
                Ok(())
            }
            OutsideFacts::Incidents {
                source,
                seen,
                every,
                asked,
            } => self.keep_tool_incidents(feed, *source, seen, *every, asked, read.asked_ns),
            OutsideFacts::Hours(hours) => {
                let source = &feed.connector;
                self.keep_hours(source, &feed.environment, hours, read.asked_ns)?;
                let oldest = read.asked_ns.saturating_sub(nanos(KEEP_HOURS));
                self.conn
                    .execute(statements::PRUNE_HOURS, params![source, oldest])?;
                Ok(())
            }
        }
    }

    /// Store the hours of `hours` that the lake does not hold of `source`.
    fn keep_hours(
        &self,
        source: &str,
        environment: &str,
        hours: &[OutsideHour],
        asked_ns: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            statements::INSERT_HOURS,
            params![
                source,
                environment,
                serde_json::to_string(hours)?,
                asked_ns,
                rows_limit(OUTSIDE_HOURS_A_DAY),
            ],
        )?;
        Ok(())
    }

    /// Store the facts of the JSON list `facts` with the two statements
    /// `store`, and take away the rows past the age and the number that
    /// `prune` keeps.
    fn keep_seen(
        &self,
        feed: &ConnectorFeed,
        read: &OutsideRead,
        facts: &str,
        store: [&str; 2],
        prune: (&str, usize),
    ) -> Result<(), StoreError> {
        let (source, environment) = (&feed.connector, &feed.environment);
        for statement in store {
            let row = params![source, environment, facts, read.seen_ns, read.asked_ns];
            self.conn.execute(statement, row)?;
        }
        let (statement, most) = prune;
        let oldest = read.asked_ns.saturating_sub(nanos(KEEP_SEEN));
        self.conn.execute(
            statement,
            params![source, environment, oldest, rows_limit(most)],
        )?;
        Ok(())
    }

    /// Store the alerts `open` that the tool listed at `asked_ns`. One that
    /// a message told of keeps its row.
    fn keep_open_alerts(
        &self,
        feed: &ConnectorFeed,
        open: &[AlertNotice],
        asked_ns: i64,
    ) -> Result<(), StoreError> {
        let mut known = self.conn.prepare(statements::KNOWN_ALERT)?;
        let mut confirm = self.conn.prepare(statements::CONFIRM_ALERT)?;
        let mut insert = self.conn.prepare(statements::INSERT_FOUND_ALERT)?;
        for alert in open {
            let start = alert.start_ms_ns();
            let rows: i64 = known
                .query_row(params![feed.environment, alert.fingerprint, start], |row| {
                    row.get(0)
                })?;
            if rows > 0 {
                confirm.execute(params![
                    feed.connector,
                    asked_ns,
                    alert.source.as_str(),
                    start,
                    alert.summary,
                    alert.sent_json,
                    feed.environment,
                    alert.fingerprint,
                ])?;
                continue;
            }
            insert.execute(params![
                alert.id(),
                alert.source.as_str(),
                feed.environment,
                alert.fingerprint,
                alert.name,
                alert.service,
                alert.severity,
                alert.summary,
                alert.started_at_ns,
                asked_ns,
                asked_ns,
                alert.sent_json,
                feed.connector,
                asked_ns,
            ])?;
        }
        Ok(())
    }

    /// Note the end of each alert of `ended`, as the tool said it at
    /// `asked_ns`, on the open row of it.
    fn end_alerts(
        &self,
        feed: &ConnectorFeed,
        ended: &[AlertNotice],
        asked_ns: i64,
    ) -> Result<(), StoreError> {
        let mut end = self.conn.prepare(statements::END_ALERT)?;
        for alert in ended {
            end.execute(params![
                feed.connector,
                feed.environment,
                asked_ns,
                alert.resolved_at_ns,
                alert.start_ms_ns(),
                alert.fingerprint,
            ])?;
        }
        Ok(())
    }

    fn keep_feed(&self, feed: &ConnectorFeed) -> Result<(), StoreError> {
        let key = params![feed.connector, feed.environment, feed.feed];
        self.conn.execute(statements::DELETE_FEED, key)?;
        self.conn.execute(
            statements::INSERT_FEED,
            params![
                feed.connector,
                feed.environment,
                feed.feed,
                feed.read_to_ns,
                feed.last_try_ns,
                feed.last_good_ns,
                feed.next_try_ns,
                feed.failures,
                feed.problem,
                feed.note,
                feed.facts,
            ],
        )?;
        Ok(())
    }
}

impl Reader {
    /// How far each connector is with each feed, by name.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn connector_feeds(&self) -> Result<Vec<ConnectorFeed>, StoreError> {
        let rows = self.query_json_rows(statements::FEEDS)?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }

    /// The services of `environment` that Tumult has reason to follow, at
    /// most `limit`: what a run tested or a source declares, then what sent
    /// spans since `since_ns`.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn known_services(
        &self,
        environment: &str,
        since_ns: i64,
        limit: u32,
    ) -> Result<Vec<String>, StoreError> {
        let rows = self.query_json_rows_bound(
            statements::KNOWN_SERVICES,
            &[
                SqlParam::Text(environment.to_owned()),
                SqlParam::Int(since_ns),
                SqlParam::Int(i64::from(limit)),
            ],
        )?;
        let name = |row: serde_json::Value| Some(row["service"].as_str()?.to_owned());
        Ok(rows.into_iter().filter_map(name).collect())
    }

    /// The runs of `environment` that ended since `since_ns` and that
    /// `connector` has not told its tool of, at most `limit`, the one that
    /// ended first first.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn runs_to_send(
        &self,
        connector: &str,
        environment: &str,
        since_ns: i64,
        limit: u32,
    ) -> Result<Vec<RunToSend>, StoreError> {
        let rows = self.query_json_rows_bound(
            &statements::runs_to_send(),
            &[
                SqlParam::Text(environment.to_owned()),
                SqlParam::Int(since_ns),
                SqlParam::Text(connector.to_owned()),
                SqlParam::Int(i64::from(limit)),
            ],
        )?;
        rows.into_iter()
            .map(|row| Ok(serde_json::from_value(row)?))
            .collect()
    }

    /// The hours of every series from `from_ns` up to `to_ns` in the
    /// environments `envs`, and in every one when there are none in the list,
    /// by series and hour.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn series_hours(
        &self,
        envs: &[String],
        from_ns: i64,
        to_ns: i64,
    ) -> Result<Vec<SeriesHour>, StoreError> {
        let mut stmt = self.conn.prepare(statements::SERIES_HOURS)?;
        let rows = stmt.query_map(
            params![serde_json::to_string(envs)?, from_ns, to_ns],
            |row| {
                Ok(SeriesHour {
                    environment: row.get(0)?,
                    service: row.get(1)?,
                    source: row.get(2)?,
                    series: row.get(3)?,
                    hour_ns: row.get(4)?,
                    mean: row.get(5)?,
                })
            },
        )?;
        rows.map(|row| Ok(row?)).collect()
    }

    /// The runs that touch the time from `from_ns` up to `to_ns` in the
    /// environments `envs`, and in every one when there are none in the list,
    /// the one that started first first. A run that names no environment is
    /// left out.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn run_times(
        &self,
        envs: &[String],
        from_ns: i64,
        to_ns: i64,
    ) -> Result<Vec<RunTime>, StoreError> {
        let mut stmt = self.conn.prepare(statements::RUN_TIMES)?;
        let rows = stmt.query_map(
            params![serde_json::to_string(envs)?, from_ns, to_ns],
            |row| {
                let started_ns: i64 = row.get(4)?;
                let ended_ns: i64 = row.get(5)?;
                Ok(RunTime {
                    run_id: row.get(0)?,
                    title: row.get(1)?,
                    target: row.get(2)?,
                    environment: row.get(3)?,
                    started_ns,
                    ended_ns: ended_ns.max(started_ns),
                })
            },
        )?;
        rows.map(|row| Ok(row?)).collect()
    }
}
