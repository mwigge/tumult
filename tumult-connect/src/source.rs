//! What another tool can do for Tumult.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use tumult_http::{Resolve, SystemResolver};

use crate::client::Limits;
use crate::file::{Connector, Kind};
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::signoz::Signoz;

/// What Tumult reads from another tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    /// The alerts, and when they fire and end.
    Alerts,
    /// The services, with their rate, errors and times.
    Services,
    /// The calls between services.
    Calls,
    /// Chosen metrics.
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

/// Whether the key may read one feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// It may, and the answer was complete.
    Yes,
    /// It may, but the tool warned that its answer is only a part.
    Partial,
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
}

/// One fact that another tool holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    /// The id the tool has for it.
    pub remote_id: OutsideText,
    /// When the tool saw it.
    pub observed_at: DateTime<Utc>,
    /// The fact, as the source mapped it. Its texts are texts of others.
    pub data: Value,
}

/// The facts of one feed of one source.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    /// The feed they are from.
    pub feed: Feed,
    /// When Tumult asked for them.
    pub fetched_at: DateTime<Utc>,
    /// The tool warned that this is only a part.
    pub partial: bool,
    /// The facts.
    pub facts: Vec<Fact>,
}

/// What Tumult tells another tool of a run. This is the whole list: no
/// output, no error text, no variable and no person goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMark {
    /// The id of the run.
    pub run_id: String,
    /// The title of the experiment.
    pub title: String,
    /// The system under test.
    pub target: String,
    /// The environment of the run.
    pub environment: String,
    /// The fault, as `plugin/function`.
    pub fault: String,
    /// When the run started.
    pub started_at: DateTime<Utc>,
    /// When it ended.
    pub ended_at: DateTime<Utc>,
    /// How it ended.
    pub outcome: String,
    /// The page of the run in Krönika, when there is one.
    pub link: Option<String>,
}

/// Another tool that Tumult connects to. Each vendor signs in and maps its
/// answers in its own way; the client, the file and the rules are shared.
#[async_trait::async_trait]
pub trait Source: Send + Sync {
    /// Reach the tool, sign in, and find out what the key may read.
    ///
    /// # Errors
    ///
    /// Returns why the tool was not reached or did not take the key.
    async fn check(&self) -> Result<Checked, Problem>;

    /// The facts of `feed` that changed after `since`.
    ///
    /// # Errors
    ///
    /// Returns why there are none to use. A source that can not read says
    /// so.
    async fn read(&self, feed: Feed, since: DateTime<Utc>) -> Result<Facts, Problem> {
        let _ = (feed, since);
        Err(Problem::NotBuilt("read from this kind of tool"))
    }

    /// Whether this source can be written to at all.
    fn can_write_back(&self) -> bool {
        false
    }

    /// Tell the tool of the run `run`. The caller asks only when the
    /// operator turned it on.
    ///
    /// # Errors
    ///
    /// Returns why the tool did not take it. A source that can not write
    /// says so.
    async fn write_back(&self, run: &RunMark) -> Result<(), Problem> {
        let _ = run;
        Err(Problem::NotBuilt("write to this kind of tool"))
    }
}

/// The source of `connector`. It sends nothing before it is asked.
#[must_use]
pub fn open(connector: &Connector) -> Box<dyn Source> {
    open_with(connector, Limits::default(), Arc::new(SystemResolver))
}

/// [`open`], with bounds and a resolver of the caller.
#[must_use]
pub fn open_with(
    connector: &Connector,
    limits: Limits,
    resolver: Arc<dyn Resolve>,
) -> Box<dyn Source> {
    match connector.kind {
        Kind::Signoz => Box::new(Signoz::new(connector, limits, resolver)),
    }
}
