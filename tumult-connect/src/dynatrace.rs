//! Dynatrace, by its public pages: no answer of a real one was seen. It is
//! asked in its query language, over one route, and takes events on another.
//!
//! - The topology and the metrics cost nothing to ask for. A question for the
//!   problems costs by what it reads, so each question has a limit for that
//!   and is sent once.
//! - An answer that was cut comes with a warning and not with an error, so
//!   the warnings are read each time.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use reqwest::header::AUTHORIZATION;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tumult_http::Resolve;
use url::Url;

use crate::client::{Client, KeyOf, Limits};
use crate::file::Connector;
use crate::otlp::page_of;
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::signoz::{form_of, hour_of};
use crate::source::{
    Access, Answer, Checked, Facts, Feed, HourOfSeries, Numbers, OpenAlert, RunMark, SeenCall,
    SeenService, Source, Window, NO_INCIDENTS,
};

/// The minutes between two reads, when the file does not say. A shorter
/// window of the topology is made this long by Dynatrace, and each question
/// for the problems costs.
pub(crate) const EVERY_MINUTES: u32 = 15;

/// What follows the name of an environment in the host that answers
/// questions.
const ASKED_HOST: &str = ".apps.dynatrace.com";

/// The same for the host that takes events.
const EVENTS_HOST: &str = ".live.dynatrace.com";

const EXECUTE: &str = "/platform/storage/query/v1/query:execute";
const POLL: &str = "/platform/storage/query/v1/query:poll";
const CANCEL: &str = "/platform/storage/query/v1/query:cancel";
const EVENTS: &str = "/api/v2/events/ingest";

/// How a platform token starts. Any other token is a classic one, which goes
/// out in another way.
const PLATFORM_TOKEN: &str = "dt0s16.";

/// The most gigabytes that one question may read. Dynatrace then stops, and
/// warns that its answer is a part.
const SCAN_LIMIT_GB: u32 = 1;

/// The most rows of an answer: one more than Tumult keeps, so that a longer
/// list is seen to be longer.
const MOST_SERVICES: usize = 5_001;
const MOST_NODES: usize = 20_001;
const MOST_CALLS: usize = 20_001;
const MOST_PROBLEMS: usize = 1_001;

/// How often the result of a question is asked for before Tumult gives up.
const MOST_POLLS: u32 = 30;

/// How far back problems are looked for.
pub(crate) const PROBLEMS_LOOK_BACK: Duration = Duration::from_secs(7 * 24 * 3_600);

/// The one type of event that Tumult sends. It opens no problem, so it pages
/// nobody.
const EVENT_TYPE: &str = "CUSTOM_INFO";

/// The series that are read as hours: the field of the answer, the name
/// Tumult keeps it under, and what a value is multiplied with. Dynatrace has
/// the response time in microseconds.
const SERIES: [(&str, &str, f64); 2] = [
    ("requests", "requests_per_s", 1.0),
    ("p99", "p99_ns", 1_000.0),
];

const HOUR_S: i64 = 3_600;

/// Whether `url` is an environment of Dynatrace. Any other host would get
/// the token.
pub(crate) fn judge_url(url: &Url) -> Result<(), String> {
    if is_an_environment(url) {
        return Ok(());
    }
    Err(
        "url is not the address of a Dynatrace environment. Write it as \
         https://abc12345.apps.dynatrace.com, with your own environment and nothing after it. \
         Dynatrace Managed is not supported. For a stand-in in your own network, add \
         private_address = true"
            .into(),
    )
}

/// Whether `url` is the address of an environment in the cloud of Dynatrace.
pub(crate) fn is_an_environment(url: &Url) -> bool {
    environment_of(url).is_some()
}

/// The name of the environment at `url`.
fn environment_of(url: &Url) -> Option<&str> {
    let name = url.host_str()?.strip_suffix(ASKED_HOST)?;
    let plain = !name.is_empty() && !name.contains('.');
    (plain && url.port().is_none() && url.path() == "/").then_some(name)
}

/// Where the environment at `url` takes events. A server in your own network
/// takes them where it answers.
pub(crate) fn events_url(url: &Url) -> Url {
    let mut events = url.clone();
    if let Some(name) = environment_of(url) {
        // The host was one before, and so is this one.
        let _ = events.set_host(Some(&format!("{name}{EVENTS_HOST}")));
    }
    events
}

/// What stands before `token` in its header.
fn kind_of(token: &str) -> &'static str {
    if token.starts_with(PLATFORM_TOKEN) {
        return "Bearer ";
    }
    "Api-Token "
}

/// Where the runs of Tumult go.
struct Back {
    client: Client,
    kronika: Option<Url>,
}

pub(crate) struct Dynatrace {
    client: Client,
    feeds: Vec<Feed>,
    back: Option<Back>,
    /// How long to wait before the result of a question is asked for.
    pause: Duration,
}

/// The records of an answer, and whether they are only a part.
struct Table {
    records: Vec<Map<String, Value>>,
    partial: bool,
}

impl Table {
    /// The text `field` of each record that has one, with the record.
    fn by<'a>(&'a self, field: &'a str) -> impl Iterator<Item = (&'a str, &'a Map<String, Value>)> {
        self.records
            .iter()
            .filter_map(move |record| Some((record.get(field)?.as_str()?, record)))
    }

    /// The name of each entity, by its id. One with no name to show has none.
    fn names(&self) -> HashMap<&str, OutsideText> {
        self.by("id")
            .filter_map(|(id, record)| Some((id, OutsideText::new(record.get("name")?.as_str()?))))
            .filter(|(_, name)| !name.as_str().is_empty())
            .collect()
    }
}

impl Dynatrace {
    pub(crate) fn new(connector: &Connector, limits: Limits, resolver: &Arc<dyn Resolve>) -> Self {
        let client = |url: &Url, file: &std::path::Path| {
            let key = KeyOf {
                header: AUTHORIZATION,
                before: kind_of,
                file: file.to_path_buf(),
            };
            let private = connector.private_address;
            Client::new(
                url.clone(),
                private,
                Some(key),
                limits,
                Arc::clone(resolver),
            )
        };
        let back = connector.write_back.as_ref().map(|back| Back {
            // The file names a key for events whenever it turns them on.
            client: client(
                &back.url,
                back.key_file.as_ref().unwrap_or(&connector.key_file),
            ),
            kronika: back.kronika_url.clone(),
        });
        Self {
            client: client(&connector.url, &connector.key_file),
            feeds: connector.read.clone(),
            back,
            pause: limits.pause,
        }
    }

    /// The answer to `question`, of at most `most` rows. It is sent once: a
    /// second one would cost again.
    async fn ask(&self, question: &str, most: usize) -> Result<Table, Problem> {
        let body = json!({
            "query": question,
            "maxResultRecords": most,
            "defaultScanLimitGbytes": SCAN_LIMIT_GB,
        });
        let answer: QueryAnswer = form_of(self.client.give(EXECUTE, &body).await?)?;
        if !answer.is_under_way() {
            return answer.table(most);
        }
        let token = answer.request_token.ok_or(Problem::OtherForm)?;
        let answer = self.wait_for(&token).await;
        if answer.is_err() {
            // What is told is why no result came. A question that can not be
            // stopped ends by itself.
            let _ = self.client.tell(CANCEL, &[("request-token", &token)]).await;
        }
        answer?.table(most)
    }

    /// The result of the question with the token `token`, when it is there.
    async fn wait_for(&self, token: &str) -> Result<QueryAnswer, Problem> {
        for _ in 0..MOST_POLLS {
            tokio::time::sleep(self.pause).await;
            let answer = self.client.get(POLL, &[("request-token", token)]).await?;
            let answer: QueryAnswer = form_of(answer)?;
            if !answer.is_under_way() {
                return Ok(answer);
            }
        }
        Err(Problem::TooSlow(self.pause * MOST_POLLS))
    }

    /// The id and the name of each service.
    async fn service_nodes(&self, window: Window) -> Result<Table, Problem> {
        let question = format!(
            "smartscapeNodes \"SERVICE\"{}\n| fields id, name",
            within(window)
        );
        self.ask(&question, MOST_SERVICES).await
    }

    async fn services(&self, window: Window) -> Result<Answer, Problem> {
        let nodes = self.service_nodes(window).await?;
        let ids = ids_by_name(&nodes);
        let services = ids.into_iter().map(|(name, ids)| SeenService {
            name: OutsideText::new(&name),
            remote_id: only_one(&ids).map(OutsideText::new),
            numbers: Numbers::default(),
        });
        Ok(Answer {
            facts: Facts::Services(services.collect()),
            partial: nodes.partial,
        })
    }

    async fn calls(&self, window: Window) -> Result<Answer, Problem> {
        let within = within(window);
        let nodes = format!(
            "smartscapeNodes \"*\"{within}\n\
             | filter type == \"SERVICE\" or startsWith(type, \"DB_\")\n| fields id, name"
        );
        let nodes = self.ask(&nodes, MOST_NODES).await?;
        let edges = format!(
            "smartscapeEdges \"calls\"{within}\n| filter source_type == \"SERVICE\"\n\
             | fields source_id, target_id, target_type"
        );
        let edges = self.ask(&edges, MOST_CALLS).await?;
        let names = nodes.names();
        // Whether the called end of a pair is a service: `None` when a
        // service and a database have the same name.
        let mut pairs: BTreeMap<(&str, &str), Option<bool>> = BTreeMap::new();
        for (source, edge) in edges.by("source_id") {
            let target = edge.get("target_id").and_then(Value::as_str);
            let Some((client, server)) = names.get(source).zip(target.and_then(|id| names.get(id)))
            else {
                continue;
            };
            let kind = edge.get("target_type").map(|kind| kind == "SERVICE");
            pairs
                .entry((client.as_str(), server.as_str()))
                .and_modify(|known| *known = known.filter(|_| *known == kind))
                .or_insert(kind);
        }
        let calls = pairs
            .into_iter()
            .map(|((client, server), server_is_service)| SeenCall {
                client: OutsideText::new(client),
                server: OutsideText::new(server),
                server_is_service,
                numbers: Numbers::default(),
            });
        Ok(Answer {
            facts: Facts::Calls(calls.collect()),
            partial: nodes.partial || edges.partial,
        })
    }

    /// The problems that are open at the end of `window`, and those that
    /// began before Tumult looks back to and are closed: that one of them is
    /// missing would not say that it ended.
    async fn alerts(&self, window: Window) -> Result<Answer, Problem> {
        let window = Window {
            from: window.to - PROBLEMS_LOOK_BACK,
            to: window.to,
        };
        // The names first: they cost nothing, and without them the problems
        // would be asked for in vain.
        let nodes = self.service_nodes(window).await?;
        let question = format!(
            "fetch dt.davis.problems{}\n\
             | filter not(dt.davis.is_duplicate) and (event.status == \"ACTIVE\" \
             or event.start < toTimestamp(\"{}\"))\n\
             | fields event.id, display_id, event.name, event.category, event.status, \
             event.start, event.end, maintenance.is_under_maintenance, root_cause.smartscape_entity, \
             smartscape.affected_entities",
            within(window),
            time_of(window.from)
        );
        let problems = self.ask(&question, MOST_PROBLEMS).await?;
        let names = nodes.names();
        let alerts = problems.records.iter().map(|one| alert_of(one, &names));
        Ok(Answer {
            facts: Facts::Alerts(alerts.collect()),
            partial: problems.partial,
        })
    }

    async fn metrics(&self, window: Window, services: &[String]) -> Result<Answer, Problem> {
        let nodes = self.service_nodes(window).await?;
        let ids = ids_by_name(&nodes);
        let names: BTreeMap<&str, &String> = services
            .iter()
            .filter_map(|name| Some((only_one(ids.get(name)?)?, name)))
            .filter(|(id, _)| is_plain_id(id))
            .collect();
        if names.is_empty() {
            return Ok(Answer {
                facts: Facts::Metrics(Vec::new()),
                partial: nodes.partial,
            });
        }
        let ids: Vec<&str> = names.keys().copied().collect();
        let table = self.ask(&question_of(window, &ids), MOST_SERVICES).await?;
        let mut hours = Vec::new();
        for (id, record) in table.by("dt.smartscape.service") {
            if let Some(name) = names.get(id) {
                hours.extend(hours_of(name, record, window)?);
            }
        }
        Ok(Answer {
            facts: Facts::Metrics(hours),
            partial: nodes.partial || table.partial,
        })
    }

    /// Whether the token may read `feed`, by the question of a read over the
    /// last minute.
    async fn may_read(&self, feed: Feed) -> Access {
        let window = last_minute();
        let read = match feed {
            // No service has this id: what is asked is whether it may ask.
            Feed::Metrics => match self.service_nodes(window).await {
                Ok(_) => {
                    let question = question_of(window, &["SERVICE-0"]);
                    self.ask(&question, 1).await.map(|table| table.partial)
                }
                Err(problem) => Err(problem),
            },
            _ => self
                .read(feed, window, &[])
                .await
                .map(|answer| answer.partial),
        };
        match read {
            Ok(true) => Access::Partial,
            Ok(false) => Access::Yes,
            Err(problem) => Access::No(problem),
        }
    }
}

#[async_trait::async_trait]
impl Source for Dynatrace {
    async fn check(&self) -> Result<Checked, Problem> {
        // Dynatrace has no page that says who a token is. A question that
        // costs nothing shows whether it is taken, also when the token has no
        // right to the answer.
        match self.service_nodes(last_minute()).await {
            Ok(_) | Err(Problem::NotAllowed) => {}
            Err(problem) => return Err(problem),
        }
        let mut feeds = Vec::new();
        for feed in &self.feeds {
            feeds.push((*feed, self.may_read(*feed).await));
        }
        let write_back = match &self.back {
            Some(back) => Some(back.check().await),
            None => None,
        };
        Ok(Checked {
            signed_in_as: OutsideText::new("the user of the token"),
            roles: Vec::new(),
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
            Feed::Alerts => self.alerts(window).await,
            Feed::Metrics => self.metrics(window, services).await,
            Feed::Incidents => Ok(Answer {
                facts: NO_INCIDENTS,
                partial: false,
            }),
        }
    }

    async fn write_back(&self, run: &RunMark) -> Result<(), Problem> {
        match &self.back {
            Some(back) => back.send(run).await,
            None => Ok(()),
        }
    }
}

impl Back {
    /// Whether the token may send events. The event has nothing in it, so a
    /// server that takes the token refuses the event, and none is made.
    async fn check(&self) -> Access {
        match self.client.give(EVENTS, &json!({})).await {
            Ok(_) | Err(Problem::NotTaken(400)) => Access::Yes,
            Err(problem) => Access::No(problem),
        }
    }

    /// Send `run` as one event on the service it tested. When there is no
    /// such service, the event is one of the whole environment.
    async fn send(&self, run: &RunMark) -> Result<(), Problem> {
        let event = event_of(run, self.kronika.as_ref());
        if let Some(selector) = run.target.as_deref().and_then(selector_of) {
            let mut on_service = event.clone();
            on_service["entitySelector"] = selector.into();
            match self.give(&on_service).await {
                // Nothing was kept of it, so the next one is the only one.
                Err(problem) if problem.is_about_what_was_sent() => {}
                done => return done,
            }
        }
        self.give(&event).await
    }

    async fn give(&self, event: &Value) -> Result<(), Problem> {
        let answer: EventAnswer = form_of(self.client.give(EVENTS, event).await?)?;
        // One for each entity. One that was kept is enough: sent again, that
        // one would be there twice.
        let results = answer.event_ingest_results;
        if results.iter().any(|result| result.status == "OK") {
            return Ok(());
        }
        Err(Problem::NotKept)
    }
}

/// The answer to an event.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventAnswer {
    #[serde(default)]
    event_ingest_results: Vec<EventResult>,
}

#[derive(Deserialize)]
struct EventResult {
    status: String,
}

/// The answer to a question, or how far it is.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryAnswer {
    state: String,
    request_token: Option<String>,
    result: Option<QueryResult>,
}

#[derive(Deserialize)]
struct QueryResult {
    records: Vec<Map<String, Value>>,
    #[serde(default)]
    metadata: Value,
}

impl QueryAnswer {
    fn is_under_way(&self) -> bool {
        ["NOT_STARTED", "RUNNING"].contains(&self.state.as_str())
    }

    /// The records of a question that may give `most` of them.
    fn table(self, most: usize) -> Result<Table, Problem> {
        if self.state != "SUCCEEDED" {
            return Err(Problem::NoResult);
        }
        let result = self.result.ok_or(Problem::OtherForm)?;
        Ok(Table {
            partial: result.records.len() >= most || !says_it_is_whole(&result.metadata),
            records: result.records,
        })
    }
}

/// Whether an answer with `metadata` is complete: it has the list of what
/// Dynatrace has to say of it, and nothing there is more than information.
fn says_it_is_whole(metadata: &Value) -> bool {
    let said = metadata.pointer("/grail/notifications");
    said.and_then(Value::as_array)
        .is_some_and(|all| all.iter().all(|one| one["severity"] == "INFO"))
}

/// The ids of the entities of each name.
fn ids_by_name(nodes: &Table) -> BTreeMap<String, Vec<&str>> {
    let mut ids: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (id, name) in nodes.names() {
        ids.entry(name.to_string()).or_default().push(id);
    }
    ids
}

/// The id in `ids`, when it is the only one: two things with one name are
/// not joined.
fn only_one<'a>(ids: &[&'a str]) -> Option<&'a str> {
    match ids {
        [id] => Some(id),
        _ => None,
    }
}

/// The problem `one` as an alert, with `names` for the services.
fn alert_of(one: &Map<String, Value>, names: &HashMap<&str, OutsideText>) -> OpenAlert {
    let text = |field: &str| one.get(field).and_then(Value::as_str);
    let services_in = |field: &str| -> Vec<&OutsideText> {
        let ids = one.get(field).map(ids_in).unwrap_or_default();
        ids.into_iter().filter_map(|id| names.get(id)).collect()
    };
    let cause = services_in("root_cause.smartscape_entity").first().copied();
    let affected = services_in("smartscape.affected_entities");
    let service = match (cause, &affected[..]) {
        (Some(cause), _) => Some(cause),
        (None, [only]) => Some(*only),
        _ => None,
    };
    let is_closed = text("event.status") == Some("CLOSED");
    let under_maintenance = one.get("maintenance.is_under_maintenance") == Some(&Value::Bool(true));
    let labels = [
        ("alertname", text("event.name")),
        ("category", text("event.category")),
        ("problem", text("display_id")),
        ("service.name", service.map(OutsideText::as_str)),
        ("under_maintenance", under_maintenance.then_some("true")),
    ];
    let labels = labels
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())));
    let named_cause = cause.map_or_else(String::new, |cause| {
        format!(". Its source names {cause} as the root cause")
    });
    let summary = format!(
        "Problem {}, category {}{named_cause}",
        text("display_id").unwrap_or("with no number"),
        text("event.category").unwrap_or("not said")
    );
    OpenAlert {
        fingerprint: text("event.id").map(fingerprint_of).unwrap_or_default(),
        labels: Some(labels.collect()),
        annotations: Some(BTreeMap::from([("summary".to_owned(), summary)])),
        starts_at: text("event.start").unwrap_or_default().to_owned(),
        ended_at: is_closed.then(|| text("event.end").unwrap_or_default().to_owned()),
        link: None,
    }
}

/// The ids of entities in `value`: one, a list, or records with an `id`. The
/// same field comes in more than one form.
fn ids_in(value: &Value) -> Vec<&str> {
    match value {
        Value::String(id) => vec![id],
        Value::Array(all) => all.iter().flat_map(ids_in).collect(),
        Value::Object(fields) => fields.get("id").map(ids_in).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The id of a problem in letters and digits, as the lake takes it.
fn fingerprint_of(id: &str) -> String {
    let mut print = crate::otlp::hex(&Sha256::digest(id));
    print.truncate(32);
    print
}

/// Whether `id` can stand in a question: it comes from an answer, and a
/// quote in it would end its text.
fn is_plain_id(id: &str) -> bool {
    id.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// The question for the series of the services `ids`.
fn question_of(window: Window, ids: &[&str]) -> String {
    let only: Vec<String> = ids
        .iter()
        .map(|id| format!("toString(dt.smartscape.service) == \"{id}\""))
        .collect();
    format!(
        "timeseries {{requests = sum(dt.service.request.count, rate:1s), \
         p99 = percentile(dt.service.request.response_time, 99)}}, \
         by:{{dt.smartscape.service}}, interval:5m{}\n| filter {}",
        within(window),
        only.join(" or ")
    )
}

/// When the values of a record of a series are from.
#[derive(Deserialize)]
struct Steps {
    timeframe: Timeframe,
    /// The nanoseconds between two values, as text.
    interval: String,
}

#[derive(Deserialize)]
struct Timeframe {
    start: DateTime<Utc>,
}

/// The hours of `window` that `record` has of `service`.
fn hours_of(
    service: &str,
    record: &Map<String, Value>,
    window: Window,
) -> Result<Vec<HourOfSeries>, Problem> {
    let steps: Steps = form_of(Value::Object(record.clone()))?;
    let step: i64 = steps.interval.parse().map_err(|_| Problem::OtherForm)?;
    let mut hours = Vec::new();
    for (field, series, unit) in SERIES {
        let mut values: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
        let given = record.get(field).and_then(Value::as_array);
        for (nth, value) in (0_i64..).zip(given.into_iter().flatten()) {
            let after = TimeDelta::nanoseconds(step.saturating_mul(nth));
            let at = steps.timeframe.start.checked_add_signed(after);
            // Only a whole hour is one, and the window has whole ones.
            let at = at.filter(|at| (window.from..window.to).contains(at));
            if let Some((at, value)) = at.zip(value.as_f64()) {
                let hour = at.timestamp().div_euclid(HOUR_S);
                values.entry(hour).or_default().push(value * unit);
            }
        }
        hours.extend(values.iter().filter_map(|(hour, values)| {
            let hour = DateTime::from_timestamp(hour * HOUR_S, 0)?;
            Some(hour_of(service, series, hour, values))
        }));
    }
    Ok(hours)
}

/// The event of `run`, on the whole environment.
fn event_of(run: &RunMark, kronika: Option<&Url>) -> Value {
    let link = kronika.map(|base| page_of(base, &run.run_id));
    let title = OutsideText::new(&run.title);
    let properties = [
        ("tumult.run.id", Some(run.run_id.as_str())),
        ("tumult.experiment", Some(title.as_str())),
        ("tumult.environment", Some(run.environment.as_str())),
        ("tumult.target", run.target.as_deref()),
        ("tumult.fault", run.fault.as_deref()),
        ("tumult.outcome", Some(run.outcome.as_str())),
        ("tumult.run.url", link.as_deref()),
    ];
    let properties: Map<String, Value> = properties
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.into())))
        .collect();
    json!({
        "eventType": EVENT_TYPE,
        "title": format!("Tumult: {title}, {}", run.outcome),
        "startTime": run.started_at.timestamp_millis(),
        "endTime": run.ended_at.timestamp_millis(),
        "properties": properties,
    })
}

/// The selector of the services with the name `target`: none when a
/// character of it could end its text.
fn selector_of(target: &str) -> Option<String> {
    let plain = target
        .chars()
        .all(|c| c.is_alphanumeric() || " ._-/:@".contains(c));
    (plain && !target.is_empty()).then(|| format!("type(SERVICE),entityName.equals(\"{target}\")"))
}

/// The part of a question that bounds it to `window`.
fn within(window: Window) -> String {
    let (from, to) = (time_of(window.from), time_of(window.to));
    format!(", from:\"{from}\", to:\"{to}\"")
}

/// `at` as a question writes it.
fn time_of(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn last_minute() -> Window {
    let to = Utc::now();
    Window {
        from: to - TimeDelta::minutes(1),
        to,
    }
}
