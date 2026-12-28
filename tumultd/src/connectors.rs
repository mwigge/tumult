//! The connector job: it reads the tools of the connectors file, such as
//! `SigNoz`, into the lake, and tells them of finished runs when the file
//! turns that on.
//!
//! The connectors take turns, one feed at a time, so Tumult never asks two
//! questions at once. A feed is read for the time since its last good read,
//! at most a day, and what came is stored in one transaction with how far
//! the feed is: a stop in the middle loses both, and the next start asks
//! again. The same window twice changes nothing. After a failure the feed
//! waits, longer each time, and the facts of before stay with their age.
//!
//! A tool that is away changes nothing else of the daemon: not its runs,
//! and not `/readyz`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use tokio_util::sync::CancellationToken;
use tumult_api::{
    AlertLabels, ConnectorsFile, FoundAlert, KnownConnector, MAX_ALERTS, RUNNER_SERVICES,
};
use tumult_connect::{
    Answer, Connector, EveryIncident, Facts, Feed, HourOfSeries, IncidentState, Kind, Numbers,
    OpenAlert, OutsideText, PostMortem, Problem, RunMark, SeenCall, SeenIncident, SeenService,
    Source, Window,
};
use tumult_ingest::{daemon_metrics, Batch, IngestWriter};
use tumult_lake::{
    AlertSource, ConnectorFeed, IncidentSource, IncidentStatus, OutsideCall, OutsideFacts,
    OutsideHour, OutsideRead, OutsideService, RunToSend, ServerKind, Store, ToolIncident, Writer,
    CLOCK_SKEW, EARLIEST_SIGHT_NS, OUTSIDE_CALLS, OUTSIDE_SERVICES,
};

use crate::score_jobs::until_cancelled;

/// How often the job looks what is due.
pub(crate) const LOOK: Duration = Duration::from_secs(5);

const SECOND_NS: i64 = 1_000_000_000;
const HOUR_NS: i64 = 3_600 * SECOND_NS;
const DAY_NS: i64 = 24 * HOUR_NS;

/// The longest window of one read. A tool that was away longer is not asked
/// for what came before.
const LONGEST_WINDOW_NS: i64 = DAY_NS;

/// How far back the incidents are read, each time: a post-mortem comes days
/// after its incident. Once a day it is further.
const INCIDENTS_BACK_NS: i64 = 30 * DAY_NS;

/// The most post-mortems that one read asks for.
const POST_MORTEMS_A_READ: u32 = 20;

/// How long after Tumult asked for a post-mortem it asks for it again.
const POST_MORTEM_AGAIN_NS: i64 = HOUR_NS;

/// How far a window reaches back into the one before: a span reaches its
/// tool some time after it ended.
const OVERLAP_NS: i64 = 60 * SECOND_NS;

/// How long after an hour its series are read.
const HOUR_SETTLES_NS: i64 = 5 * 60 * SECOND_NS;

/// The longest pause after a failure, unless the file has a longer one
/// between two reads.
const LONGEST_PAUSE_NS: i64 = 15 * 60 * SECOND_NS;

/// The pause after the lake did not take what a tool gave.
const PAUSE_OF_THE_LAKE_NS: i64 = 60 * SECOND_NS;

/// The most services whose series are read.
const SERVICES_WITH_SERIES: u32 = 50;

/// A service that sent spans this long ago is still one Tumult knows.
const KNOWN_FOR_NS: i64 = 7 * DAY_NS;

/// The feed under which the job keeps how far it is with sending runs.
const RUNS: &str = "runs";

/// How often the job looks for finished runs to send.
const RUNS_EVERY_NS: i64 = 30 * SECOND_NS;

/// The most runs that one turn sends.
const RUNS_A_TURN: u32 = 20;

/// How long a run that reached the lake late is still sent.
const LATE_RUNS_NS: i64 = 7 * DAY_NS;

/// One tool, with what the operator wrote of it.
pub(crate) struct Tool {
    pub(crate) connector: Connector,
    pub(crate) source: Box<dyn Source>,
}

/// What the job needs from the daemon's configuration.
pub(crate) struct ConnectorJob {
    pub(crate) db_path: PathBuf,
    pub(crate) tools: Vec<Tool>,
    /// The labels that name the service and the environment of an alert.
    pub(crate) labels: AlertLabels,
    /// How often the job looks what is due.
    pub(crate) look: Duration,
    /// The wall clock, in nanoseconds since the Unix epoch.
    pub(crate) now: fn() -> i64,
}

/// The connectors as `GET /api/connectors` lists them.
pub(crate) fn as_the_api_shows(connectors: &[Connector]) -> ConnectorsFile {
    let known = connectors.iter().map(|connector| KnownConnector {
        name: connector.name.clone(),
        kind: connector.title(),
        environment: connector.environment.clone(),
        feeds: work_of(connector).iter().map(|work| work.name()).collect(),
    });
    ConnectorsFile::Taken(known.collect())
}

/// One thing the job does with a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Read(Feed),
    SendRuns,
}

impl Work {
    fn name(self) -> &'static str {
        match self {
            Self::Read(feed) => feed.name(),
            Self::SendRuns => RUNS,
        }
    }
}

/// Everything the file asks for, each thing once.
fn work_of(connector: &Connector) -> Vec<Work> {
    let mut all: Vec<Work> = Vec::new();
    for feed in &connector.read {
        if !all.contains(&Work::Read(*feed)) {
            all.push(Work::Read(*feed));
        }
    }
    if connector.write_back.is_some() {
        all.push(Work::SendRuns);
    }
    all
}

/// How far each connector is with each feed, by both names.
type Progress = BTreeMap<(String, &'static str), ConnectorFeed>;

/// Spawn the job. It holds an `IngestWriter` clone, so it stops on
/// `shutdown`, giving up a question that is under way, and the returned
/// handle is awaited before the daemon drains the writer channel.
pub(crate) fn spawn_connector_job(
    job: ConnectorJob,
    ingest: IngestWriter,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut progress = None;
        let mut look = tokio::time::interval(job.look);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = look.tick() => {}
                () = shutdown.cancelled() => break,
            }
            let turn = job.turn(&mut progress, &ingest);
            match until_cancelled(turn, &shutdown).await {
                None => break,
                Some(Ok(())) => {}
                Some(Err(error)) => tell_that_the_lake_failed(&error),
            }
        }
        tracing::info!(name: "connectors.stopping", "connector job stopping (shutdown)");
    })
}

impl ConnectorJob {
    /// Do everything that is due, one thing after the other.
    async fn turn(&self, progress: &mut Option<Progress>, ingest: &IngestWriter) -> Result<()> {
        if progress.is_none() {
            *progress = Some(self.stored_progress().await?);
        }
        let Some(progress) = progress else {
            return Ok(());
        };
        for tool in &self.tools {
            for work in work_of(&tool.connector) {
                let key = (tool.connector.name.clone(), work.name());
                let held = progress.get(&key);
                let now = (self.now)();
                if held.is_some_and(|feed| now < feed.next_try_ns) {
                    continue;
                }
                let before = held
                    .cloned()
                    .unwrap_or_else(|| new_feed(&tool.connector, work));
                let done = match work {
                    Work::Read(feed) => self.read(tool, feed, &before, now, ingest).await,
                    Work::SendRuns => self.send_runs(tool, &before, now, ingest).await,
                };
                let after = done.unwrap_or_else(|error| {
                    tell_that_the_lake_failed(&error);
                    // The tool is not asked again for what can not be kept.
                    ConnectorFeed {
                        next_try_ns: now + PAUSE_OF_THE_LAKE_NS,
                        ..before.clone()
                    }
                });
                tell_of_a_change(&before, &after);
                progress.insert(key, after);
            }
        }
        Ok(())
    }

    /// How far the lake says each feed is. A feed whose connector has
    /// another environment now starts new.
    async fn stored_progress(&self) -> Result<Progress> {
        let stored = self
            .ask_the_lake(|reader| reader.connector_feeds())
            .await
            .context("read how far the connectors are")?;
        let mut progress = Progress::new();
        for tool in &self.tools {
            for work in work_of(&tool.connector) {
                let new = new_feed(&tool.connector, work);
                let held = stored.iter().find(|feed| {
                    (&feed.connector, &feed.environment, &feed.feed)
                        == (&new.connector, &new.environment, &new.feed)
                });
                if let Some(held) = held {
                    let key = (tool.connector.name.clone(), work.name());
                    progress.insert(key, held.clone());
                }
            }
        }
        Ok(progress)
    }

    async fn ask_the_lake<T: Send + 'static>(
        &self,
        read: impl FnOnce(&tumult_lake::Reader) -> Result<T, tumult_lake::StoreError> + Send + 'static,
    ) -> Result<T> {
        let db_path = self.db_path.clone();
        let read = move || read(&Store::at(&db_path).read_only()?);
        Ok(tokio::task::spawn_blocking(read).await??)
    }

    /// Read `feed` of `tool` at `now`, and store what came with how far the
    /// feed is then, which is the answer.
    async fn read(
        &self,
        tool: &Tool,
        feed: Feed,
        before: &ConnectorFeed,
        now: i64,
        ingest: &IngestWriter,
    ) -> Result<ConnectorFeed> {
        let every = nanos(tool.connector.every);
        let next = next_read(feed, now, every);
        let Some((mut from, to)) = window_of(feed, before.read_to_ns, now) else {
            // The hour is not complete yet.
            return Ok(ConnectorFeed {
                next_try_ns: next,
                ..before.clone()
            });
        };
        if feed == Feed::Incidents && is_first_of_the_day(before.read_to_ns, now) {
            from = from.min(self.oldest_text(&tool.connector).await?.unwrap_or(from));
        }
        let names = self.names_for(feed, &tool.connector, now).await?;
        let answer = if feed == Feed::Metrics && names.is_empty() {
            Ok(Answer {
                facts: Facts::Nothing(feed, NO_SERVICE),
                partial: false,
            })
        } else {
            let window = Window {
                from: DateTime::from_timestamp_nanos(from),
                to: DateTime::from_timestamp_nanos(to),
            };
            tool.source.read(feed, window, &names).await
        };
        let name = &tool.connector.name;
        daemon_metrics::connector_tried(name, feed.name(), answer.is_ok(), now);
        let (after, read) = match answer {
            Err(problem) => (failed(before, &problem, now, every), None),
            Ok(answer) => {
                let partial = answer.partial;
                let why_none = match &answer.facts {
                    Facts::Nothing(_, why) => Some((*why).to_owned()),
                    Facts::Incidents { note, .. } => note.map(ToOwned::to_owned),
                    _ => None,
                };
                let (facts, left_out) = self.for_the_lake(&tool.connector, answer, now);
                let note = why_none.or_else(|| note_of(&tool.connector, partial, left_out, &facts));
                let after = ConnectorFeed {
                    read_to_ns: Some(to),
                    last_try_ns: now,
                    last_good_ns: Some(now),
                    next_try_ns: next,
                    failures: 0,
                    problem: None,
                    note,
                    facts: number_of(&facts),
                    ..before.clone()
                };
                let read = OutsideRead {
                    seen_ns: to,
                    asked_ns: now,
                    facts,
                };
                (after, Some(read))
            }
        };
        store(ingest, &after, read).await?;
        Ok(after)
    }

    /// How far back the lake keeps the text of an incident of `connector`.
    async fn oldest_text(&self, connector: &Connector) -> Result<Option<i64>> {
        let name = connector.name.clone();
        self.ask_the_lake(move |reader| reader.oldest_incident_text(&name))
            .await
            .context("read how far back the text of incidents goes")
    }

    /// What the read of `feed` is about: the services whose series to read,
    /// or the incidents whose post-mortem to read. Nothing for another feed.
    async fn names_for(&self, feed: Feed, connector: &Connector, now: i64) -> Result<Vec<String>> {
        if feed == Feed::Incidents {
            let name = connector.name.clone();
            let (since, before) = (now - INCIDENTS_BACK_NS, now - POST_MORTEM_AGAIN_NS);
            return self
                .ask_the_lake(move |reader| {
                    reader.post_mortems_to_ask(&name, since, before, POST_MORTEMS_A_READ)
                })
                .await
                .context("read whose post-mortem to ask for");
        }
        if feed != Feed::Metrics {
            return Ok(Vec::new());
        }
        let environment = connector.environment.clone();
        self.ask_the_lake(move |reader| {
            reader.known_services(&environment, now - KNOWN_FOR_NS, SERVICES_WITH_SERIES)
        })
        .await
        .context("read which services Tumult knows")
    }

    /// `answer` as the lake keeps it, and how many of its facts are left
    /// out. What Tumult itself sent is no fact of the tool.
    fn for_the_lake(
        &self,
        connector: &Connector,
        answer: Answer,
        now: i64,
    ) -> (OutsideFacts, usize) {
        match answer.facts {
            Facts::Services(mut seen) => {
                seen.retain(|service| !is_ours(&service.name));
                let left_out = cut(&mut seen, OUTSIDE_SERVICES);
                let services = seen.into_iter().map(service_for_the_lake);
                (OutsideFacts::Services(services.collect()), left_out)
            }
            Facts::Calls(mut seen) => {
                seen.retain(|call| !is_ours(&call.client) && !is_ours(&call.server));
                let left_out = cut(&mut seen, OUTSIDE_CALLS);
                let calls = seen.into_iter().map(call_for_the_lake);
                (OutsideFacts::Calls(calls.collect()), left_out)
            }
            Facts::Alerts(found) => {
                let Some(source) = alert_source_of(connector.kind) else {
                    return (no_facts_of(Feed::Alerts), found.len());
                };
                let complete = !answer.partial && found.len() <= MAX_ALERTS;
                let look_back = connector.kind.looks_back_for_alerts();
                let since = look_back.map_or(i64::MIN, |back| now - nanos(back));
                let (told, left_out) = tumult_api::found_alerts(
                    found.into_iter().map(as_found).collect(),
                    source,
                    &connector.environment,
                    &self.labels,
                    now,
                );
                let (ended, open) = told.into_iter().partition(|a| a.resolved_at_ns.is_some());
                let facts = OutsideFacts::Alerts {
                    open,
                    ended,
                    every_since_ns: complete.then_some(since),
                };
                (facts, left_out)
            }
            Facts::Metrics(hours) => {
                let hours = hours.into_iter().map(hour_for_the_lake);
                (OutsideFacts::Hours(hours.collect()), 0)
            }
            Facts::Incidents {
                seen, every, asked, ..
            } => {
                let Some(source) = incident_source_of(connector.kind) else {
                    return (no_facts_of(Feed::Incidents), seen.len());
                };
                let found = seen.len();
                let seen: Vec<ToolIncident> = seen
                    .into_iter()
                    .filter_map(|incident| incident_for_the_lake(incident, now))
                    .collect();
                let left_out = found - seen.len();
                let facts = OutsideFacts::Incidents {
                    source,
                    seen,
                    // One that is left out is not gone.
                    every: every.filter(|_| left_out == 0).map(every_for_the_lake),
                    asked,
                };
                (facts, left_out)
            }
            Facts::Nothing(feed, _) => (no_facts_of(feed), 0),
        }
    }

    /// Tell `tool` of the runs that ended and that it was not told of, and
    /// say how far that is then. Each run is noted as soon as the tool took
    /// it. A run that the tool refuses holds no other run back.
    async fn send_runs(
        &self,
        tool: &Tool,
        before: &ConnectorFeed,
        now: i64,
        ingest: &IngestWriter,
    ) -> Result<ConnectorFeed> {
        let Connector {
            name, environment, ..
        } = &tool.connector;
        let since = before.read_to_ns.unwrap_or(now - DAY_NS);
        let runs = {
            let (name, environment) = (name.clone(), environment.clone());
            self.ask_the_lake(move |reader| {
                reader.runs_to_send(&name, &environment, since, RUNS_A_TURN)
            })
            .await
            .context("read the runs to send")?
        };
        let more = runs.len() == RUNS_A_TURN as usize;
        let mut sent = 0;
        let mut problem = None;
        for run in runs {
            let run_id = run.run_id.clone();
            if let Err(why) = tool.source.write_back(&mark_of(run, environment)).await {
                let only_this_run = why.is_about_what_was_sent();
                problem = Some(why);
                if only_this_run {
                    continue;
                }
                break;
            }
            note_sent(ingest, name, run_id, (self.now)()).await?;
            sent += 1;
        }
        let quiet = problem.is_none() && sent == 0 && before.problem.is_none();
        let every = nanos(tool.connector.every);
        let long_ago = before.last_good_ns.is_none_or(|at| now - at >= every);
        if quiet && !long_ago {
            // Nothing happened: the lake need not say so each time.
            return Ok(ConnectorFeed {
                next_try_ns: now + RUNS_EVERY_NS,
                ..before.clone()
            });
        }
        daemon_metrics::connector_tried(name, RUNS, problem.is_none(), now);
        let after = match problem {
            Some(why) => ConnectorFeed {
                // A refused run is tried for as long as a late one is sent.
                read_to_ns: Some(if why.is_about_what_was_sent() {
                    since.max(now - LATE_RUNS_NS)
                } else {
                    since
                }),
                facts: before.facts + sent,
                ..failed(before, &why, now, RUNS_EVERY_NS)
            },
            None => ConnectorFeed {
                // Every older run was sent.
                read_to_ns: Some(if more {
                    since
                } else {
                    since.max(now - LATE_RUNS_NS)
                }),
                last_try_ns: now,
                last_good_ns: Some(now),
                next_try_ns: if more { now } else { now + RUNS_EVERY_NS },
                failures: 0,
                problem: None,
                facts: before.facts + sent,
                ..before.clone()
            },
        };
        store(ingest, &after, None).await?;
        Ok(after)
    }
}

/// What a person reads when no series can be asked for.
const NO_SERVICE: &str =
    "Tumult knows no service in this environment yet. It reads the metrics of \
     a service that a run tested, that a topology declares or that sends spans to Tumult";

fn nanos(time: Duration) -> i64 {
    i64::try_from(time.as_nanos()).unwrap_or(i64::MAX)
}

/// A feed that was never tried.
fn new_feed(connector: &Connector, work: Work) -> ConnectorFeed {
    ConnectorFeed {
        connector: connector.name.clone(),
        environment: connector.environment.clone(),
        feed: work.name().to_owned(),
        ..ConnectorFeed::default()
    }
}

/// The window to read of `feed` at `now`, which was read to `read_to`
/// before. `None` when there is nothing to read yet.
fn window_of(feed: Feed, read_to: Option<i64>, now: i64) -> Option<(i64, i64)> {
    if feed == Feed::Incidents {
        // What was over while Tumult was away longer than that is read too.
        let last = read_to.map_or(now, |at| at.min(now) - OVERLAP_NS);
        return Some((last.min(now - INCIDENTS_BACK_NS), now));
    }
    if feed != Feed::Metrics {
        let earliest = now - LONGEST_WINDOW_NS;
        // A clock that was set back must not turn the window around.
        let from = read_to.map_or(earliest, |at| at.min(now) - OVERLAP_NS);
        return Some((from.max(earliest), now));
    }
    let to = start_of_hour(now - HOUR_SETTLES_NS);
    let earliest = to - LONGEST_WINDOW_NS;
    let from = read_to.unwrap_or(earliest).max(earliest);
    (from < to).then_some((from, to))
}

/// Whether a feed that was read to `read_to` is read for the first time on
/// the UTC day of `now`. The incidents are then read as far back as the lake
/// has a text of one: an old one can have become private.
fn is_first_of_the_day(read_to: Option<i64>, now: i64) -> bool {
    read_to.is_none_or(|at| at.div_euclid(DAY_NS) != now.div_euclid(DAY_NS))
}

fn start_of_hour(at: i64) -> i64 {
    at - at.rem_euclid(HOUR_NS)
}

/// When `feed` is read again after a good read at `now`.
fn next_read(feed: Feed, now: i64, every: i64) -> i64 {
    if feed != Feed::Metrics {
        return now + every;
    }
    start_of_hour(now - HOUR_SETTLES_NS) + HOUR_NS + HOUR_SETTLES_NS
}

/// `before` after a try at `now` that failed: the facts and how far the
/// feed is stay as they were. The pause doubles with each failure from
/// `every` on, and is never shorter than the tool asks for. A key that is
/// not there costs the tool nothing, so its file is looked at each time.
fn failed(before: &ConnectorFeed, problem: &Problem, now: i64, every: i64) -> ConnectorFeed {
    let no_key = matches!(problem, Problem::KeyFile { .. } | Problem::NoKey { .. });
    let longest = if no_key {
        every
    } else {
        LONGEST_PAUSE_NS.max(every)
    };
    let doubled = u32::try_from(before.failures)
        .ok()
        .and_then(|times| 1_i64.checked_shl(times.min(20)))
        .map_or(longest, |factor| every.saturating_mul(factor));
    let asked = problem.retry_after().map_or(0, nanos);
    ConnectorFeed {
        last_try_ns: now,
        next_try_ns: now + doubled.min(longest).max(asked),
        failures: before.failures + 1,
        problem: Some(problem.to_string()),
        ..before.clone()
    }
}

/// Whether `name` is one that Tumult itself reports as.
fn is_ours(name: &OutsideText) -> bool {
    RUNNER_SERVICES.contains(&name.as_str())
}

/// Leave the first `most` of `facts`, and say how many went.
fn cut<T>(facts: &mut Vec<T>, most: usize) -> usize {
    let left_out = facts.len().saturating_sub(most);
    facts.truncate(most);
    left_out
}

fn service_for_the_lake(seen: SeenService) -> OutsideService {
    let Numbers {
        calls_per_s,
        error_share,
        p99_ns,
    } = seen.numbers;
    OutsideService {
        service: seen.name.to_string(),
        remote_id: seen.remote_id.map(|id| id.to_string()),
        calls_per_s,
        error_share,
        p99_ns,
    }
}

fn call_for_the_lake(seen: SeenCall) -> OutsideCall {
    let Numbers {
        calls_per_s,
        error_share,
        p99_ns,
    } = seen.numbers;
    OutsideCall {
        client: seen.client.to_string(),
        server: seen.server.to_string(),
        server_kind: seen.server_is_service.map(|service| {
            if service {
                return ServerKind::Service;
            }
            ServerKind::Peer
        }),
        calls_per_s,
        error_share,
        p99_ns,
    }
}

fn hour_for_the_lake(hour: HourOfSeries) -> OutsideHour {
    OutsideHour {
        service: hour.service,
        series: hour.series.to_owned(),
        hour_ns: hour.hour.timestamp_nanos_opt().unwrap_or_default(),
        low: hour.low,
        mean: hour.mean,
        high: hour.high,
        points: hour.points,
    }
}

/// Which source the alerts of a tool have. `None` for a tool that has none.
fn alert_source_of(kind: Kind) -> Option<AlertSource> {
    match kind {
        Kind::Signoz => Some(AlertSource::Signoz),
        Kind::Grafana => Some(AlertSource::Grafana),
        Kind::Dynatrace => Some(AlertSource::Dynatrace),
        Kind::PagerDuty | Kind::IncidentIo => None,
    }
}

/// Which source the incidents of a tool have. `None` for a tool that has
/// none.
fn incident_source_of(kind: Kind) -> Option<IncidentSource> {
    match kind {
        Kind::PagerDuty => Some(IncidentSource::PagerDuty),
        Kind::IncidentIo => Some(IncidentSource::IncidentIo),
        Kind::Signoz | Kind::Grafana | Kind::Dynatrace => None,
    }
}

/// `at`, when it lies between 2000 and as far ahead of `now` as two honest
/// clocks differ.
fn sane_time(at: DateTime<Utc>, now: i64) -> Option<i64> {
    let at = at.timestamp_nanos_opt()?;
    (EARLIEST_SIGHT_NS..=now + nanos(CLOCK_SKEW))
        .contains(&at)
        .then_some(at)
}

fn every_for_the_lake(every: EveryIncident) -> tumult_lake::EveryIncident {
    let ns = |at: DateTime<Utc>| at.timestamp_nanos_opt().unwrap_or(i64::MAX);
    match every {
        EveryIncident::ChangedSince(at) => tumult_lake::EveryIncident::ChangedSince(ns(at)),
        EveryIncident::OpenOrOverSince(at) => tumult_lake::EveryIncident::OpenOrOverSince(ns(at)),
    }
}

/// `seen` as the lake keeps it, or `None` when its start is no time that can
/// be.
fn incident_for_the_lake(seen: SeenIncident, now: i64) -> Option<ToolIncident> {
    let started_at_ns = sane_time(seen.started_at, now)?;
    let text = |text: OutsideText| Some(text.to_string()).filter(|text| !text.is_empty());
    Some(ToolIncident {
        reference: seen.reference,
        title: seen.title.to_string(),
        status: match seen.state {
            IncidentState::Open => IncidentStatus::Open,
            IncidentState::Over => IncidentStatus::Over,
            IncidentState::Withdrawn => IncidentStatus::Withdrawn,
        },
        severity: seen.severity.and_then(text),
        link: seen.link,
        services: seen.services.into_iter().filter_map(text).collect(),
        started_at_ns,
        ended_at_ns: seen
            .ended_at
            .and_then(|at| sane_time(at, now))
            .filter(|at| *at >= started_at_ns),
        changed_at_ns: sane_time(seen.changed_at, now).unwrap_or(started_at_ns),
        post_mortem: match seen.post_mortem {
            PostMortem::NotRead => tumult_lake::PostMortem::NotRead,
            PostMortem::None => tumult_lake::PostMortem::None,
            PostMortem::Text(text) => tumult_lake::PostMortem::Text(text.as_str().to_owned()),
        },
    })
}

fn as_found(alert: OpenAlert) -> FoundAlert {
    FoundAlert {
        fingerprint: alert.fingerprint,
        labels: alert.labels,
        annotations: alert.annotations,
        starts_at: alert.starts_at,
        ended_at: alert.ended_at,
        link: alert.link,
    }
}

/// What is told of the run `run`.
fn mark_of(run: RunToSend, environment: &str) -> RunMark {
    RunMark {
        title: run.title.unwrap_or_else(|| run.run_id.clone()),
        run_id: run.run_id,
        target: run.target,
        environment: environment.to_owned(),
        fault: run.fault,
        started_at: DateTime::<Utc>::from_timestamp_nanos(run.started_ns),
        ended_at: DateTime::<Utc>::from_timestamp_nanos(run.ended_ns),
        outcome: run.outcome,
    }
}

fn number_of(facts: &OutsideFacts) -> i64 {
    let count = match facts {
        OutsideFacts::Services(all) => all.len(),
        OutsideFacts::Calls(all) => all.len(),
        OutsideFacts::Alerts { open, .. } => open.len(),
        OutsideFacts::Hours(all) => all.len(),
        OutsideFacts::Incidents { seen, .. } => seen.len(),
    };
    i64::try_from(count).unwrap_or(i64::MAX)
}

/// An answer of `feed` with nothing in it. It ends no alert, and the tool
/// that has no incidents has no kind of its own.
fn no_facts_of(feed: Feed) -> OutsideFacts {
    match feed {
        Feed::Services => OutsideFacts::Services(Vec::new()),
        Feed::Calls => OutsideFacts::Calls(Vec::new()),
        Feed::Metrics => OutsideFacts::Hours(Vec::new()),
        Feed::Alerts | Feed::Incidents => OutsideFacts::Alerts {
            open: Vec::new(),
            ended: Vec::new(),
            every_since_ns: None,
        },
    }
}

/// What a person should know of an answer that was used.
fn note_of(
    connector: &Connector,
    partial: bool,
    left_out: usize,
    facts: &OutsideFacts,
) -> Option<String> {
    let tool = connector.title();
    if left_out > 0 {
        return Some(match facts {
            OutsideFacts::Alerts { .. } => format!(
                "{left_out} open alerts are left out: they name another environment, can not be \
                 read, or are over the {MAX_ALERTS} that Tumult takes"
            ),
            OutsideFacts::Incidents { .. } => format!(
                "{left_out} incidents are left out: they start at a time that can not be. Look at \
                 the clock of this machine"
            ),
            _ => {
                let kept = number_of(facts);
                let kept = if has_rates(facts) {
                    format!("{kept} busiest")
                } else {
                    format!("first {kept} by name")
                };
                format!(
                    "{tool} has more than Tumult keeps. The {kept} are kept, and {left_out} are \
                     left out"
                )
            }
        });
    }
    if partial && matches!(facts, OutsideFacts::Incidents { .. }) {
        return Some(format!(
            "{tool} has more incidents than Tumult reads at once. The newest are here"
        ));
    }
    partial.then(|| {
        let why = connector.kind.why_a_part();
        format!("{tool} warned that its answer is only a part. {why}")
    })
}

/// Whether the tool said how busy a service or a call is: the busiest then
/// come first, else they come by name.
fn has_rates(facts: &OutsideFacts) -> bool {
    match facts {
        OutsideFacts::Services(all) => all.iter().any(|one| one.calls_per_s.is_some()),
        OutsideFacts::Calls(all) => all.iter().any(|one| one.calls_per_s.is_some()),
        _ => false,
    }
}

fn tell_that_the_lake_failed(error: &anyhow::Error) {
    tracing::warn!(
        name: "connectors.lake_failed",
        { error.message = %format!("{error:#}") },
        "the lake did not take or give what a connector needs; the job tries again"
    );
}

/// Say in the log of the daemon when a feed starts or stops to fail, and
/// not at each try. The reason can name a file, so it is for that log only.
fn tell_of_a_change(before: &ConnectorFeed, after: &ConnectorFeed) {
    match (&before.problem, &after.problem) {
        (None, Some(problem)) => tracing::warn!(
            name: "connectors.feed.failed",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { connector.name = %after.connector, connector.feed = %after.feed, error.message = %problem },
            "a connector can not do its work; it tries again"
        ),
        (Some(_), None) => tracing::info!(
            name: "connectors.feed.works_again",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { connector.name = %after.connector, connector.feed = %after.feed },
            "a connector works again"
        ),
        _ => {}
    }
}

/// Store `read` and `feed` in one transaction on the single writer.
async fn store(
    ingest: &IngestWriter,
    feed: &ConnectorFeed,
    read: Option<OutsideRead>,
) -> Result<()> {
    let feed = feed.clone();
    ingest
        .write(Batch::Store(Box::new(move |writer: &Writer| {
            writer.keep_outside(&feed, read.as_ref())
        })))
        .await
        .context("store what a connector read")
}

async fn note_sent(ingest: &IngestWriter, connector: &str, run_id: String, now: i64) -> Result<()> {
    let connector = connector.to_owned();
    ingest
        .write(Batch::Store(Box::new(move |writer: &Writer| {
            writer.note_sent_run(&connector, &run_id, now)
        })))
        .await
        .context("note that a run was sent")
}

#[cfg(test)]
mod tests;
