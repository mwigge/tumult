//! What another tool can do for Tumult.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use tumult_http::{Resolve, SystemResolver};

use crate::client::Limits;
use crate::dynatrace::Dynatrace;
use crate::file::{Connector, Kind};
use crate::grafana::Grafana;
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::signoz::Signoz;

/// What Tumult reads from another tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    /// The alerts that are open.
    Alerts,
    /// The services, with their rate, errors and times.
    Services,
    /// The calls between services.
    Calls,
    /// A few chosen metrics of the services Tumult knows.
    Metrics,
}

impl Feed {
    /// The feed as the operator file writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Alerts => "alerts",
            Self::Services => "services",
            Self::Calls => "calls",
            Self::Metrics => "metrics",
        }
    }
}

/// Whether the key may do one thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// It may, and the answer was complete.
    Yes,
    /// It may, but the tool warned that its answer is only a part.
    Partial,
    /// It may, and the tool has nothing of this. The words say why.
    Nothing(&'static str),
    /// It may not, or the tool gave no answer to use.
    No(Problem),
}

/// What a check of a source found: it was reached, and it took the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The name the tool has for the user of the key.
    pub signed_in_as: OutsideText,
    /// The roles the tool gives that user.
    pub roles: Vec<OutsideText>,
    /// Each feed of the operator file, and whether the key may read it.
    pub feeds: Vec<(Feed, Access)>,
    /// Whether the tool takes what Tumult sends back. `None` when the
    /// operator did not turn that on.
    pub write_back: Option<Access>,
}

/// The time a read asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Its start.
    pub from: DateTime<Utc>,
    /// Its end.
    pub to: DateTime<Utc>,
}

/// What a tool measured of a service or a call in a window. It leaves out
/// what it does not know.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Numbers {
    /// Requests a second.
    pub calls_per_s: Option<f64>,
    /// The share of them that failed, from 0 to 1.
    pub error_share: Option<f64>,
    /// The time that 99 of 100 stay under, in nanoseconds.
    pub p99_ns: Option<f64>,
}

/// A service that a tool saw in a window.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenService {
    /// Its name.
    pub name: OutsideText,
    /// The id the tool has for it, when that is not its name.
    pub remote_id: Option<OutsideText>,
    /// What the tool measured.
    pub numbers: Numbers,
}

/// Calls from one service to another that a tool saw in a window.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenCall {
    /// The service that calls.
    pub client: OutsideText,
    /// What it calls.
    pub server: OutsideText,
    /// Whether the called end is a service with telemetry of its own.
    /// `None` when the tool does not say.
    pub server_is_service: Option<bool>,
    /// What the tool measured.
    pub numbers: Numbers,
}

/// An alert that is open in a tool, or that it says has ended. Its texts are as the tool gave them:
/// who keeps them makes them short.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAlert {
    /// What the tool calls the set of labels of the alert.
    pub fingerprint: String,
    /// The labels.
    pub labels: Option<BTreeMap<String, String>>,
    /// The texts for a person.
    pub annotations: Option<BTreeMap<String, String>>,
    /// When it started, as RFC 3339.
    pub starts_at: String,
    /// When it ended, as RFC 3339, for one that the tool lists as over.
    /// `None` for an open one: some tools give those an end to come.
    #[serde(skip)]
    pub ended_at: Option<String>,
    /// The page of its rule, by the address of the operator file and never
    /// one that the tool gave.
    #[serde(skip)]
    pub link: Option<String>,
}

/// One hour of one series of a service.
#[derive(Debug, Clone, PartialEq)]
pub struct HourOfSeries {
    /// The service.
    pub service: String,
    /// What was measured, such as `p99_ns`.
    pub series: &'static str,
    /// The start of the hour.
    pub hour: DateTime<Utc>,
    /// The smallest value.
    pub low: f64,
    /// The mean of the values.
    pub mean: f64,
    /// The largest value.
    pub high: f64,
    /// How many values the tool gave.
    pub points: u32,
}

/// The facts of one feed.
#[derive(Debug, Clone, PartialEq)]
pub enum Facts {
    /// The services seen in the window, each name once, the busiest first.
    Services(Vec<SeenService>),
    /// The calls seen in the window, each pair once, the busiest first.
    Calls(Vec<SeenCall>),
    /// The alerts that are open now, whatever the window. A tool that looks
    /// back a limited time ([`Kind::looks_back_for_alerts`]) also lists those
    /// that began before it and ended.
    Alerts(Vec<OpenAlert>),
    /// The hours of the window.
    Metrics(Vec<HourOfSeries>),
    /// The tool can not give this feed now, and why, in plain words. That is
    /// no failure: a Grafana can be without a Tempo.
    Nothing(Feed, &'static str),
}

/// What a tool answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The facts.
    pub facts: Facts,
    /// The tool warned that this is only a part.
    pub partial: bool,
}

/// What Tumult tells another tool of a run. This is the whole list: no
/// output, no error text, no variable and no person goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMark {
    /// The id of the run.
    pub run_id: String,
    /// The title of the experiment.
    pub title: String,
    /// The service it tested, when it names one.
    pub target: Option<String>,
    /// The environment of the run.
    pub environment: String,
    /// The kind of its fault, when it says one.
    pub fault: Option<String>,
    /// When the run started.
    pub started_at: DateTime<Utc>,
    /// When it ended.
    pub ended_at: DateTime<Utc>,
    /// How it ended.
    pub outcome: String,
}

/// Another tool that Tumult connects to. Each vendor signs in and maps its
/// answers in its own way; the client, the file and the rules are shared.
#[async_trait::async_trait]
pub trait Source: Send + Sync {
    /// Reach the tool, sign in, and find out what the key may do.
    ///
    /// # Errors
    ///
    /// Returns why the tool was not reached or did not take the key.
    async fn check(&self) -> Result<Checked, Problem>;

    /// The facts of `feed` in `window`. The hours of metrics are those of
    /// `services`; for every other feed that list says nothing.
    ///
    /// # Errors
    ///
    /// Returns why there are none to use.
    async fn read(
        &self,
        feed: Feed,
        window: Window,
        services: &[String],
    ) -> Result<Answer, Problem>;

    /// Tell the tool of the run `run`: nothing when the operator did not
    /// turn that on.
    ///
    /// # Errors
    ///
    /// Returns why the tool did not take it.
    async fn write_back(&self, run: &RunMark) -> Result<(), Problem>;
}

/// The source of `connector`. It sends nothing before it is asked.
#[must_use]
pub fn open(connector: &Connector) -> Box<dyn Source> {
    open_with(connector, Limits::default(), SystemResolver)
}

/// [`open`], with bounds and a resolver of the caller.
#[must_use]
pub fn open_with(
    connector: &Connector,
    limits: Limits,
    resolver: impl Resolve + 'static,
) -> Box<dyn Source> {
    let resolver: Arc<dyn Resolve> = Arc::new(resolver);
    match connector.kind {
        Kind::Signoz => Box::new(Signoz::new(connector, limits, &resolver)),
        Kind::Grafana => Box::new(Grafana::new(connector, limits, &resolver)),
        Kind::Dynatrace => Box::new(Dynatrace::new(connector, limits, &resolver)),
    }
}
