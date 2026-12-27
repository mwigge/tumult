//! `SigNoz`, by the API its documents describe for v0.157.2.

use std::sync::Arc;

use chrono::{Duration, Utc};
use reqwest::header::HeaderName;
use serde_json::{json, Value};
use tumult_http::Resolve;

use crate::client::{Client, Limits};
use crate::file::Connector;
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::source::{Access, Checked, Feed, Source};

/// The header of the key of a service account.
const KEY_HEADER: HeaderName = HeaderName::from_static("signoz-api-key");

/// The most roles of a user that a check shows.
const MOST_ROLES: usize = 10;

pub(crate) struct Signoz {
    client: Client,
    feeds: Vec<Feed>,
}

impl Signoz {
    pub(crate) fn new(connector: &Connector, limits: Limits, resolver: Arc<dyn Resolve>) -> Self {
        Self {
            client: Client::new(connector, KEY_HEADER, limits, resolver),
            feeds: connector.read.clone(),
        }
    }

    /// Whether the key may read `feed`, by the smallest question that needs
    /// the same right.
    async fn may_read(&self, feed: Feed) -> Access {
        let answer = match feed {
            Feed::Alerts => self.client.get("/api/v1/alerts", &[]).await,
            Feed::Services | Feed::Calls => {
                self.client.ask("/api/v5/query_range", &count_spans()).await
            }
            Feed::Metrics => self.ask_metrics().await,
        };
        match answer.and_then(success) {
            Ok(answer) if has_a_warning(&answer) => Access::Partial,
            Ok(_) => Access::Yes,
            Err(problem) => Access::No(problem),
        }
    }

    /// A constant, asked as `PromQL`: it needs the right to read metrics and
    /// reads none.
    async fn ask_metrics(&self) -> Result<Value, Problem> {
        let end = Utc::now().timestamp();
        let (start, end) = ((end - 60).to_string(), end.to_string());
        let query = [
            ("query", "vector(1)"),
            ("start", start.as_str()),
            ("end", end.as_str()),
            ("step", "60"),
        ];
        self.client
            .get("/prometheus/api/v1/query_range", &query)
            .await
    }
}

#[async_trait::async_trait]
impl Source for Signoz {
    async fn check(&self) -> Result<Checked, Problem> {
        let me = self.client.get("/api/v1/service_accounts/me", &[]).await?;
        let me = success(me)?;
        let name = me
            .pointer("/data/name")
            .and_then(Value::as_str)
            .ok_or(Problem::OtherForm)?;
        let mut feeds = Vec::new();
        for feed in &self.feeds {
            feeds.push((*feed, self.may_read(*feed).await));
        }
        Ok(Checked {
            signed_in_as: OutsideText::new(name),
            roles: roles(&me),
            feeds,
        })
    }
}

/// The number of spans of the last minute, the smallest question that needs
/// the right to read traces.
fn count_spans() -> Value {
    let end = Utc::now();
    let start = end - Duration::minutes(1);
    json!({
        "schemaVersion": "v1",
        "start": start.timestamp_millis(),
        "end": end.timestamp_millis(),
        "requestType": "scalar",
        "compositeQuery": {"queries": [{"type": "builder_query", "spec": {
            "name": "A",
            "signal": "traces",
            "aggregations": [{"expression": "count()"}],
        }}]},
    })
}

/// `answer`, when it says that it is a success.
fn success(answer: Value) -> Result<Value, Problem> {
    if answer["status"] == "success" {
        return Ok(answer);
    }
    Err(Problem::OtherForm)
}

/// Whether `answer` warns that it is not complete: `data.warning` of the
/// query API, `warnings` of the Prometheus one.
fn has_a_warning(answer: &Value) -> bool {
    let is_there = |warning: Option<&Value>| match warning {
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
        _ => false,
    };
    is_there(answer.pointer("/data/warning")) || is_there(answer.get("warnings"))
}

fn roles(me: &Value) -> Vec<OutsideText> {
    let given = me
        .pointer("/data/serviceAccountRoles")
        .and_then(Value::as_array);
    given
        .into_iter()
        .flatten()
        .filter_map(|role| role.pointer("/role/name")?.as_str())
        .take(MOST_ROLES)
        .map(OutsideText::new)
        .collect()
}
