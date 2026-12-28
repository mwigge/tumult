//! `SigNoz`, by the answers of v0.157.2 and the API its documents describe.
//!
//! The routes of the services and of their calls are not in its documents:
//! its own pages use them. When a later version moves one, that feed alone
//! fails, with a message.

use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use reqwest::header::HeaderName;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_http::Resolve;
use url::Url;

use crate::client::{Client, KeyOf, Limits};
use crate::file::Connector;
use crate::otlp;
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::source::{
    Access, Answer, Checked, Facts, Feed, HourOfSeries, Numbers, OpenAlert, RunMark, SeenCall,
    SeenService, Source, Window, NO_INCIDENTS,
};

/// The header of the key of a service account.
const KEY_HEADER: HeaderName = HeaderName::from_static("signoz-api-key");

/// The header of the key to send telemetry with. `SigNoz` Cloud asks for it.
const SEND_KEY_HEADER: HeaderName = HeaderName::from_static("signoz-ingestion-key");

/// The most roles of a user that a check shows.
const MOST_ROLES: usize = 10;

const ALERTS: &str = "/api/v1/alerts";
const SERVICES: &str = "/api/v2/services";
const CALLS: &str = "/api/v1/dependency_graph";
const QUERY: &str = "/api/v5/query_range";

/// The label with the id of the rule of an alert.
const RULE_LABEL: &str = "ruleId";

/// The label with the page of the rule, by the address that `SigNoz` has
/// for itself. Behind a container or a proxy it leads nowhere.
const RULE_PAGE_LABEL: &str = "ruleSource";

/// The seconds between two values of a series: 12 values make an hour.
const STEP_S: i64 = 300;

const HOUR_S: i64 = 3_600;

/// The series that are read as hours. `SigNoz` counts them from the spans.
const SERIES: [Series; 2] = [
    Series {
        name: "spans_per_s",
        metric: "signoz_calls_total",
        space: "sum",
        unit: 1.0,
    },
    Series {
        name: "p99_ns",
        metric: "signoz_latency.bucket",
        space: "p99",
        // SigNoz has milliseconds.
        unit: 1_000_000.0,
    },
];

/// One series, and how it is asked for.
struct Series {
    /// The name Tumult keeps it under.
    name: &'static str,
    metric: &'static str,
    /// How the values of the parts of a service become one.
    space: &'static str,
    /// What a value is multiplied with.
    unit: f64,
}

/// Where the runs of Tumult go.
struct Back {
    client: Client,
    kronika: Option<Url>,
}

pub(crate) struct Signoz {
    client: Client,
    /// `SigNoz` as a browser reaches it.
    browser_url: Url,
    feeds: Vec<Feed>,
    back: Option<Back>,
}

impl Signoz {
    pub(crate) fn new(connector: &Connector, limits: Limits, resolver: &Arc<dyn Resolve>) -> Self {
        let client = |url: &Url, key| {
            let private = connector.private_address;
            Client::new(url.clone(), private, key, limits, Arc::clone(resolver))
        };
        let read_key = KeyOf {
            header: KEY_HEADER,
            before: |_| "",
            file: connector.key_file.clone(),
        };
        let back = connector.write_back.as_ref().map(|back| {
            let key = back.key_file.clone().map(|file| KeyOf {
                header: SEND_KEY_HEADER,
                before: |_| "",
                file,
            });
            Back {
                client: client(&back.url, key),
                kronika: back.kronika_url.clone(),
            }
        });
        Self {
            client: client(&connector.url, Some(read_key)),
            browser_url: connector.browser_url.clone(),
            feeds: connector.read.clone(),
            back,
        }
    }

    /// Whether the key may read `feed`, by the question of a read over the
    /// last minute.
    async fn may_read(&self, feed: Feed) -> Access {
        let to = Utc::now();
        let from = to - Duration::minutes(1);
        let of_tumult = ["tumult".to_owned()];
        match self.read(feed, Window { from, to }, &of_tumult).await {
            Ok(answer) if answer.partial => Access::Partial,
            Ok(_) => Access::Yes,
            Err(problem) => Access::No(problem),
        }
    }

    async fn services(&self, window: Window) -> Result<Answer, Problem> {
        let answer = self.client.ask(SERVICES, &in_nanoseconds(window)).await?;
        let partial = has_a_warning(&answer);
        let rows: Vec<ServiceRow> = data_of(answer)?;
        let seen = rows.into_iter().map(|row| SeenService {
            name: OutsideText::new(&row.service_name),
            remote_id: None,
            numbers: numbers(row.call_rate, row.error_rate, row.p99),
        });
        let services = each_once(
            seen.filter(|service| !service.name.as_str().is_empty()),
            |service| (service.name.to_string(), service.numbers),
        );
        Ok(Answer {
            facts: Facts::Services(services),
            partial,
        })
    }

    async fn calls(&self, window: Window) -> Result<Answer, Problem> {
        let answer = self.client.ask(CALLS, &in_nanoseconds(window)).await?;
        // This route answers with the bare list.
        let rows: Vec<CallRow> = form_of(answer)?;
        let seen = rows.into_iter().map(|row| SeenCall {
            client: OutsideText::new(&row.parent),
            server: OutsideText::new(&row.child),
            // The called end is a service, or the kind of a database such
            // as postgresql. SigNoz does not say which.
            server_is_service: None,
            numbers: numbers(row.call_rate, row.error_rate, row.p99),
        });
        let calls = each_once(
            seen.filter(|call| {
                !call.client.as_str().is_empty() && !call.server.as_str().is_empty()
            }),
            |call| {
                let pair = (call.client.to_string(), call.server.to_string());
                (pair, call.numbers)
            },
        );
        Ok(Answer {
            facts: Facts::Calls(calls),
            partial: false,
        })
    }

    async fn alerts(&self) -> Result<Answer, Problem> {
        let answer = self.client.get(ALERTS, &[]).await?;
        let partial = has_a_warning(&answer);
        let mut alerts: Vec<OpenAlert> = data_of(answer)?;
        for alert in &mut alerts {
            let rule = alert.labels.as_mut().and_then(|labels| {
                labels.remove(RULE_PAGE_LABEL);
                labels.get(RULE_LABEL)
            });
            alert.link = rule.map(|id| self.page_of_rule(id));
        }
        Ok(Answer {
            facts: Facts::Alerts(alerts),
            partial,
        })
    }

    /// The page of the rule `id`, by the address of the operator file.
    fn page_of_rule(&self, id: &str) -> String {
        let mut page = self.browser_url.clone();
        if let Ok(mut path) = page.path_segments_mut() {
            path.pop_if_empty().extend(["alerts", "overview"]);
        }
        page.query_pairs_mut().append_pair(RULE_LABEL, id);
        page.into()
    }

    async fn metrics(&self, window: Window, services: &[String]) -> Result<Answer, Problem> {
        let mut hours = Vec::new();
        let mut partial = false;
        let filter = only(services);
        if filter.is_empty() {
            return Ok(Answer {
                facts: Facts::Metrics(hours),
                partial,
            });
        }
        for series in &SERIES {
            let question = question_of(series, window, &filter);
            let answer = success(self.client.ask(QUERY, &question).await?)?;
            partial |= has_a_warning(&answer);
            hours.extend(hours_of(series, answer)?);
        }
        Ok(Answer {
            facts: Facts::Metrics(hours),
            partial,
        })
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
        let write_back = match &self.back {
            Some(back) => Some(match otlp::check(&back.client).await {
                Ok(()) => Access::Yes,
                Err(problem) => Access::No(problem),
            }),
            None => None,
        };
        Ok(Checked {
            signed_in_as: OutsideText::new(name),
            roles: roles(&me),
            feeds,
            write_back,
        })
    }

    async fn read(
        &self,
        feed: Feed,
        window: Window,
        services: &[String],
    ) -> Result<Answer, Problem> {
        match feed {
            Feed::Services => self.services(window).await,
            Feed::Calls => self.calls(window).await,
            Feed::Alerts => self.alerts().await,
            Feed::Metrics => self.metrics(window, services).await,
            Feed::Incidents => Ok(Answer {
                facts: NO_INCIDENTS,
                partial: false,
            }),
        }
    }

    async fn write_back(&self, run: &RunMark) -> Result<(), Problem> {
        match &self.back {
            Some(back) => otlp::send_run(&back.client, run, back.kronika.as_ref()).await,
            None => Ok(()),
        }
    }
}

/// A row of the services.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServiceRow {
    service_name: String,
    call_rate: Option<f64>,
    error_rate: Option<f64>,
    p99: Option<f64>,
}

/// A row of the calls between services.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallRow {
    parent: String,
    child: String,
    call_rate: Option<f64>,
    error_rate: Option<f64>,
    p99: Option<f64>,
}

/// The numbers of `SigNoz`: it gives the errors in percent.
fn numbers(calls_per_s: Option<f64>, error_percent: Option<f64>, p99_ns: Option<f64>) -> Numbers {
    Numbers {
        calls_per_s,
        error_share: error_percent.map(|percent| (percent / 100.0).clamp(0.0, 1.0)),
        p99_ns,
    }
}

/// `seen` with each key once, the busiest first, and by key when two are as
/// busy.
pub(crate) fn each_once<T, K: Ord + Hash + Clone>(
    seen: impl Iterator<Item = T>,
    key_and_numbers: impl Fn(&T) -> (K, Numbers),
) -> Vec<T> {
    let mut all: Vec<(K, f64, T)> = seen
        .map(|one| {
            let (key, numbers) = key_and_numbers(&one);
            (key, numbers.calls_per_s.unwrap_or_default(), one)
        })
        .collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut known = HashSet::new();
    all.into_iter()
        .filter(|(key, _, _)| known.insert(key.clone()))
        .map(|(_, _, one)| one)
        .collect()
}

/// The body of a question of the older routes: the window in nanoseconds,
/// as text.
fn in_nanoseconds(window: Window) -> Value {
    let nanos = |at: DateTime<Utc>| at.timestamp_nanos_opt().unwrap_or_default().to_string();
    json!({"start": nanos(window.from), "end": nanos(window.to), "tags": []})
}

/// The question for `series` in `window`, of the services that `filter`
/// keeps.
fn question_of(series: &Series, window: Window, filter: &str) -> Value {
    json!({
        "schemaVersion": "v1",
        "start": window.from.timestamp_millis(),
        "end": window.to.timestamp_millis(),
        "requestType": "time_series",
        "compositeQuery": {"queries": [{"type": "builder_query", "spec": {
            "name": "A",
            "signal": "metrics",
            "stepInterval": STEP_S,
            "aggregations": [{
                "metricName": series.metric,
                "timeAggregation": "rate",
                "spaceAggregation": series.space,
            }],
            "filter": {"expression": filter},
            "groupBy": [{"name": "service.name"}],
        }}]},
    })
}

/// The filter that keeps `services`: empty when there is none to ask for. A
/// name with a character that could end its text is left out: the names come
/// from the telemetry of others.
fn only(services: &[String]) -> String {
    let plain = |name: &&String| {
        name.chars()
            .all(|c| c.is_alphanumeric() || " ._-/:@".contains(c))
    };
    let names: Vec<String> = services
        .iter()
        .filter(plain)
        .map(|name| format!("'{name}'"))
        .collect();
    if names.is_empty() {
        return String::new();
    }
    format!("service.name IN ({})", names.join(", "))
}

/// The answer to a question for a series.
#[derive(Deserialize)]
struct SeriesAnswer {
    data: SeriesData,
}

#[derive(Deserialize)]
struct SeriesData {
    results: Vec<SeriesResult>,
}

#[derive(Deserialize)]
struct SeriesResult {
    /// `null` when there is nothing.
    aggregations: Option<Vec<Aggregation>>,
}

#[derive(Deserialize)]
struct Aggregation {
    series: Option<Vec<OneSeries>>,
}

#[derive(Deserialize)]
struct OneSeries {
    labels: Option<Vec<Label>>,
    values: Option<Vec<Point>>,
}

#[derive(Deserialize)]
struct Label {
    key: LabelKey,
    value: Value,
}

#[derive(Deserialize)]
struct LabelKey {
    name: String,
}

#[derive(Deserialize)]
struct Point {
    /// The start of the step, in milliseconds.
    timestamp: i64,
    /// The window holds only a part of the step.
    #[serde(default)]
    partial: bool,
    value: Value,
}

impl OneSeries {
    /// The service the values are of.
    fn service(&self) -> Option<&str> {
        let labels = self.labels.as_ref()?;
        let label = labels.iter().find(|l| l.key.name == "service.name")?;
        label.value.as_str()
    }
}

/// The complete hours of `series` in `answer`.
fn hours_of(series: &Series, answer: Value) -> Result<Vec<HourOfSeries>, Problem> {
    let answer: SeriesAnswer = data_of(answer)?;
    let results = answer.data.results.into_iter();
    let found = results
        .flat_map(|result| result.aggregations.unwrap_or_default())
        .flat_map(|aggregation| aggregation.series.unwrap_or_default());
    let mut hours = Vec::new();
    for one in found {
        let Some(service) = one.service().map(str::to_owned) else {
            continue;
        };
        let mut values: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
        for point in one.values.unwrap_or_default() {
            let Some(value) = point.value.as_f64().filter(|_| !point.partial) else {
                continue;
            };
            let hour = point.timestamp.div_euclid(HOUR_S * 1_000);
            values.entry(hour).or_default().push(value * series.unit);
        }
        hours.extend(values.iter().filter_map(|(hour, values)| {
            Some(hour_of(
                &service,
                series.name,
                DateTime::from_timestamp(hour * HOUR_S, 0)?,
                values,
            ))
        }));
    }
    Ok(hours)
}

/// The hour `hour` with `values`, of which there is one at least.
pub(crate) fn hour_of(
    service: &str,
    series: &'static str,
    hour: DateTime<Utc>,
    values: &[f64],
) -> HourOfSeries {
    let points = u32::try_from(values.len()).unwrap_or(u32::MAX);
    HourOfSeries {
        service: service.to_owned(),
        series,
        hour,
        low: values.iter().copied().fold(f64::INFINITY, f64::min),
        mean: values.iter().sum::<f64>() / f64::from(points),
        high: values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        points,
    }
}

/// The part `data` of `answer`, when it says that it is a success.
pub(crate) fn data_of<T: DeserializeOwned>(answer: Value) -> Result<T, Problem> {
    form_of(success(answer)?["data"].take())
}

/// `value` in the form Tumult knows.
pub(crate) fn form_of<T: DeserializeOwned>(value: Value) -> Result<T, Problem> {
    serde_json::from_value(value).map_err(|_| Problem::OtherForm)
}

/// `answer`, when it says that it is a success.
fn success(answer: Value) -> Result<Value, Problem> {
    if answer["status"] == "success" {
        return Ok(answer);
    }
    Err(Problem::OtherForm)
}

/// Whether `answer` warns, in `data.warning`, that it is not complete.
fn has_a_warning(answer: &Value) -> bool {
    let warning = answer.pointer("/data/warning").and_then(Value::as_object);
    warning.is_some_and(|fields| !fields.is_empty())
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
