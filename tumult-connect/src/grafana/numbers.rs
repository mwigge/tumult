//! Services, calls and series, from the counters that the metrics generator
//! of Tempo makes of the spans.

use std::collections::BTreeMap;

use chrono::DateTime;
use serde::Deserialize;

use crate::client::Client;
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::signoz::{data_of, each_once, hour_of};
use crate::source::{Answer, Facts, Feed, HourOfSeries, Numbers, SeenCall, SeenService, Window};

/// The shortest time that a rate is asked for, in seconds: a counter is
/// written once a minute or more often.
const SHORTEST_S: i64 = 300;

/// The seconds between two values of a series: 12 values make an hour.
const STEP_S: i64 = 300;

const HOUR_S: i64 = 3_600;

const NS_PER_S: f64 = 1_000_000_000.0;

/// The spans of a request that a service took.
const TAKEN: &str = r#"span_kind=~"SPAN_KIND_SERVER|SPAN_KIND_CONSUMER""#;

const NO_SPAN_METRICS: &str =
    "Grafana has no span metrics for this time. They come from the metrics generator of Tempo: \
     turn on its processor span-metrics";

const NO_SERVICE_GRAPH: &str =
    "Grafana has no service graph for this time. It comes from the metrics generator of Tempo: \
     turn on its processor service-graphs";

const NO_SERIES: &str =
    "Grafana has no span metrics of the services that Tumult knows. They come from the metrics \
     generator of Tempo: turn on its processor span-metrics, and check that the names of the \
     services are the same in both";

/// One Prometheus, or a store that answers as one, behind Grafana.
pub(super) struct Prometheus<'a> {
    client: &'a Client,
    path: String,
}

/// The rows of an answer, and whether it came with a warning.
struct Rows {
    all: Vec<Row>,
    partial: bool,
}

/// One series.
#[derive(Deserialize)]
struct Row {
    metric: BTreeMap<String, String>,
    /// The time in seconds and the value, of a question for one time.
    value: Option<(f64, String)>,
    /// The same, of a question for a range.
    values: Option<Vec<(f64, String)>>,
}

#[derive(Deserialize)]
struct Data {
    result: Vec<Row>,
}

impl Row {
    fn label(&self, name: &str) -> &str {
        self.metric.get(name).map_or("", String::as_str)
    }

    /// The value, when it is a number.
    fn number(&self) -> Option<f64> {
        number(&self.value.as_ref()?.1)
    }

    /// Both ends of a call, and the kind of the connection.
    fn ends(&self) -> (String, String, String) {
        let label = |name| self.label(name).to_owned();
        (label("client"), label("server"), label("connection_type"))
    }
}

/// The number in `text`: Prometheus also writes `NaN` and `+Inf`.
fn number(text: &str) -> Option<f64> {
    text.parse().ok().filter(|value: &f64| value.is_finite())
}

/// What the requests that a service took add up to.
#[derive(Default)]
struct Taken {
    per_s: f64,
    failed_per_s: f64,
}

impl<'a> Prometheus<'a> {
    /// The data source `uid`, which has the characters of a uid only.
    pub(super) fn new(client: &'a Client, uid: &str) -> Self {
        Self {
            client,
            path: format!("/api/datasources/proxy/uid/{uid}/api/v1"),
        }
    }

    async fn ask(&self, route: &str, fields: &[(&str, &str)]) -> Result<Rows, Problem> {
        let path = format!("{}/{route}", self.path);
        let answer = self.client.ask_with_a_form(&path, fields).await?;
        let warnings = answer["warnings"].as_array();
        let partial = warnings.is_some_and(|all| !all.is_empty());
        let data: Data = data_of(answer)?;
        Ok(Rows {
            all: data.result,
            partial,
        })
    }

    /// The rows of `query` at the end of `window`.
    async fn at_the_end(&self, window: Window, query: &str) -> Result<Rows, Problem> {
        let time = window.to.timestamp().to_string();
        self.ask("query", &[("query", query), ("time", &time)])
            .await
    }

    pub(super) async fn services(&self, window: Window) -> Result<Answer, Problem> {
        let time = length_of(window);
        let query = format!(
            "sum by (service, span_kind, status_code) \
             (rate(traces_spanmetrics_calls_total[{time}s]))"
        );
        let spans = self.at_the_end(window, &query).await?;
        if spans.all.is_empty() {
            return Ok(nothing(Feed::Services, NO_SPAN_METRICS, spans.partial));
        }
        let query = p99_of(
            "service",
            "traces_spanmetrics_latency_bucket",
            &format!("{{{TAKEN}}}[{time}s]"),
        );
        let times = self.at_the_end(window, &query).await?;
        let p99: BTreeMap<&str, f64> = times
            .all
            .iter()
            .filter_map(|row| Some((row.label("service"), row.number()?)))
            .collect();
        let seen = requests_of(&spans.all)
            .into_iter()
            .map(|(name, taken)| SeenService {
                name: OutsideText::new(name),
                remote_id: None,
                numbers: taken.map_or_else(Numbers::default, |taken| {
                    numbers(taken.per_s, taken.failed_per_s, p99.get(name).copied())
                }),
            });
        let services = each_once(
            seen.filter(|service| !service.name.as_str().is_empty()),
            |service| (service.name.to_string(), service.numbers),
        );
        Ok(Answer {
            facts: Facts::Services(services),
            partial: spans.partial || times.partial,
        })
    }

    pub(super) async fn calls(&self, window: Window) -> Result<Answer, Problem> {
        const ENDS: &str = "client, server, connection_type";
        let range = format!("[{}s]", length_of(window));
        let rate = |counter: &str| format!("sum by ({ENDS}) (rate({counter}{range}))");
        let query = rate("traces_service_graph_request_total");
        let calls = self.at_the_end(window, &query).await?;
        if calls.all.is_empty() {
            return Ok(nothing(Feed::Calls, NO_SERVICE_GRAPH, calls.partial));
        }
        let query = rate("traces_service_graph_request_failed_total");
        let failed = self.at_the_end(window, &query).await?;
        let query = p99_of(
            ENDS,
            "traces_service_graph_request_server_seconds_bucket",
            &range,
        );
        let times = self.at_the_end(window, &query).await?;
        let (failed_per_s, p99) = (by_ends(&failed.all), by_ends(&times.all));
        let seen = calls.all.iter().filter_map(|row| {
            let per_s = row.number().filter(|rate| *rate > 0.0)?;
            let ends = row.ends();
            // Tempo names the client of a request `user` when none sent a
            // span: that is nobody's service.
            if ends.0 == "user" && ends.2 == "virtual_node" {
                return None;
            }
            let failed = failed_per_s.get(&ends).copied().unwrap_or_default();
            Some(SeenCall {
                client: OutsideText::new(&ends.0),
                server: OutsideText::new(&ends.1),
                server_is_service: match ends.2.as_str() {
                    // Both ends sent a span.
                    "" | "messaging_system" => Some(true),
                    "database" => Some(false),
                    _ => None,
                },
                numbers: numbers(per_s, failed, p99.get(&ends).copied()),
            })
        });
        let calls_seen = each_once(
            seen.filter(|call| {
                !call.client.as_str().is_empty() && !call.server.as_str().is_empty()
            }),
            |call| {
                let pair = (call.client.to_string(), call.server.to_string());
                (pair, call.numbers)
            },
        );
        Ok(Answer {
            facts: Facts::Calls(calls_seen),
            partial: calls.partial || failed.partial || times.partial,
        })
    }

    /// The hours of the services that `names` matches.
    pub(super) async fn metrics(&self, window: Window, names: &str) -> Result<Answer, Problem> {
        let only = format!("service=~\"{names}\"");
        let spans =
            format!("sum by (service) (rate(traces_spanmetrics_calls_total{{{only}}}[5m]))");
        let p99 = p99_of(
            "service",
            "traces_spanmetrics_latency_bucket",
            &format!("{{{TAKEN},{only}}}[5m]"),
        );
        // A value is of the five minutes before its time.
        let start = (window.from.timestamp() + STEP_S).to_string();
        let end = window.to.timestamp().to_string();
        let step = STEP_S.to_string();
        let mut hours = Vec::new();
        let mut partial = false;
        for (name, query, unit) in [("spans_per_s", spans, 1.0), ("p99_ns", p99, NS_PER_S)] {
            let fields = [
                ("query", query.as_str()),
                ("start", &start),
                ("end", &end),
                ("step", &step),
            ];
            let rows = self.ask("query_range", &fields).await?;
            partial |= rows.partial;
            hours.extend(rows.all.iter().flat_map(|row| hours_of(name, unit, row)));
        }
        if hours.is_empty() {
            return Ok(nothing(Feed::Metrics, NO_SERIES, partial));
        }
        Ok(Answer {
            facts: Facts::Metrics(hours),
            partial,
        })
    }
}

fn nothing(feed: Feed, why: &'static str, partial: bool) -> Answer {
    Answer {
        facts: Facts::Nothing(feed, why),
        partial,
    }
}

/// The seconds that a rate over `window` looks back.
fn length_of(window: Window) -> i64 {
    (window.to - window.from).num_seconds().max(SHORTEST_S)
}

/// The question for the time that 99 of 100 stay under, by the labels `by`,
/// of the histogram `buckets` with the filter and the range `of`. There is
/// no answer when that time is in the lowest bucket: Prometheus would name
/// the end of the bucket, however short the time was.
fn p99_of(by: &str, buckets: &str, of: &str) -> String {
    let buckets = format!("sum by ({by}, le) (rate({buckets}{of}))");
    format!(
        "histogram_quantile(0.99, {buckets}) and on ({by}) count by ({by}) \
         ({buckets} < on ({by}) group_left () 0.99 * max by ({by}) ({buckets}))"
    )
}

/// The numbers of requests that Tempo counted: it gives times in seconds.
fn numbers(per_s: f64, failed_per_s: f64, p99_s: Option<f64>) -> Numbers {
    Numbers {
        calls_per_s: Some(per_s),
        error_share: Some((failed_per_s / per_s).clamp(0.0, 1.0)),
        p99_ns: p99_s.map(|seconds| seconds * NS_PER_S),
    }
}

/// The services of `rows` that sent a span in the window, each with the
/// requests it took. `None` stands for one that took none: it only calls
/// others.
fn requests_of(rows: &[Row]) -> BTreeMap<&str, Option<Taken>> {
    let mut all: BTreeMap<&str, Option<Taken>> = BTreeMap::new();
    for row in rows {
        let Some(per_s) = row.number().filter(|rate| *rate > 0.0) else {
            continue;
        };
        let held = all.entry(row.label("service")).or_default();
        let kind = row.label("span_kind");
        if !["SPAN_KIND_SERVER", "SPAN_KIND_CONSUMER"].contains(&kind) {
            continue;
        }
        let taken = held.get_or_insert_with(Taken::default);
        taken.per_s += per_s;
        if row.label("status_code") == "STATUS_CODE_ERROR" {
            taken.failed_per_s += per_s;
        }
    }
    all
}

fn by_ends(rows: &[Row]) -> BTreeMap<(String, String, String), f64> {
    let numbers = rows.iter();
    numbers
        .filter_map(|row| Some((row.ends(), row.number()?)))
        .collect()
}

/// The pattern that matches the names of `services`: empty when there is
/// none to ask for. A name with a character that could end the text of the
/// question is left out: the names come from the telemetry of others.
pub(super) fn names_to_ask(services: &[String]) -> String {
    let plain = |name: &&String| {
        name.chars()
            .all(|c| c.is_alphanumeric() || " ._-/:@".contains(c))
    };
    let names: Vec<String> = services
        .iter()
        .filter(plain)
        .map(|name| name.replace('.', r"\\."))
        .collect();
    names.join("|")
}

/// The hours of the series `series` in `row`, whose values are multiplied
/// with `unit`.
fn hours_of(series: &'static str, unit: f64, row: &Row) -> Vec<HourOfSeries> {
    let service = row.label("service");
    if service.is_empty() {
        return Vec::new();
    }
    let mut values: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for (at, value) in row.values.iter().flatten() {
        let Some(value) = number(value) else {
            continue;
        };
        #[allow(clippy::cast_possible_truncation)] // a time in seconds
        let start = *at as i64 - STEP_S;
        let hour = start.div_euclid(HOUR_S);
        values.entry(hour).or_default().push(value * unit);
    }
    let hours = values.iter().filter_map(|(hour, values)| {
        let hour = DateTime::from_timestamp(hour * HOUR_S, 0)?;
        Some(hour_of(service, series, hour, values))
    });
    hours.collect()
}
