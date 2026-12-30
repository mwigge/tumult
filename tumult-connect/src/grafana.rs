//! Grafana, your own or Grafana Cloud, by the source of v13.4 and its API
//! documents. Only the address and the key differ between the two.
//!
//! Its alerts are its own. Services, calls and series come from the counters
//! that Tempo makes of the spans, which Grafana reads from a Prometheus: one
//! question goes through Grafana to that one, with the same key.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::Utc;
use reqwest::header::AUTHORIZATION;
use serde::Deserialize;
use serde_json::Value;
use tumult_http::Resolve;
use url::Url;

use crate::client::{Client, KeyOf, Limits};
use crate::file::{is_a_uid, Connector};
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::signoz::form_of;
use crate::source::{
    Access, Answer, Checked, Facts, Feed, OpenAlert, RunMark, Source, Window, NO_INCIDENTS,
};

mod mark;
mod numbers;

use numbers::Prometheus;

const ME: &str = "/api/user";
const DATA_SOURCES: &str = "/api/datasources";

/// The alerts of the Alertmanager in Grafana: the ones its own rules raise.
const ALERTS: &str = "/api/alertmanager/grafana/api/v2/alerts";

/// The private label with the uid of the rule of an alert.
const RULE_LABEL: &str = "__alert_rule_uid__";

/// What a person reads when no question about services can be asked.
const NO_PROMETHEUS: &str =
    "Tumult found no Prometheus data source to ask in this Grafana. There is none, the key may \
     use none, or there are several and none is the default. Name the right one in metrics_source";

/// Where the runs of Tumult go.
struct Back {
    client: Client,
    kronika: Option<Url>,
}

pub(crate) struct Grafana {
    client: Client,
    /// Grafana as a browser reaches it.
    browser_url: Url,
    feeds: Vec<Feed>,
    /// The uid of the data source that the operator named.
    metrics_source: Option<String>,
    back: Option<Back>,
}

/// A row of the data sources.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataSource {
    uid: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    is_default: bool,
    #[serde(default)]
    json_data: Value,
}

impl Grafana {
    pub(crate) fn new(connector: &Connector, limits: Limits, resolver: &Arc<dyn Resolve>) -> Self {
        let client = |url: &Url, file| {
            let private = connector.private_address;
            let key = Some(KeyOf {
                header: AUTHORIZATION,
                before: |_| "Bearer ",
                file,
            });
            Client::new(url.clone(), private, key, limits, Arc::clone(resolver))
        };
        let back = connector.write_back.as_ref().map(|back| {
            let file = back.key_file.as_ref().unwrap_or(&connector.key_file);
            Back {
                client: client(&back.url, file.clone()),
                kronika: back.kronika_url.clone(),
            }
        });
        Self {
            client: client(&connector.url, connector.key_file.clone()),
            browser_url: connector.browser_url.clone(),
            feeds: connector.read.clone(),
            metrics_source: connector.metrics_source.clone(),
            back,
        }
    }

    /// Whether the key may read `feed`, by the question of a read. The
    /// series come from the counters of the services, so a check asks for
    /// those and for no service of the team.
    async fn may_read(&self, feed: Feed) -> Access {
        let now = Utc::now();
        // Every question looks back for a time of its own at least.
        let window = Window { from: now, to: now };
        let asked = if feed == Feed::Metrics {
            Feed::Services
        } else {
            feed
        };
        match self.read(asked, window, &[]).await {
            Ok(Answer {
                facts: Facts::Nothing(_, why),
                ..
            }) => Access::Nothing(why),
            Ok(answer) if answer.partial => Access::Partial,
            Ok(_) => Access::Yes,
            Err(problem) => Access::No(problem),
        }
    }

    async fn alerts(&self) -> Result<Answer, Problem> {
        // This route answers with the bare list.
        let mut alerts: Vec<OpenAlert> = form_of(self.client.get(ALERTS, &[]).await?)?;
        for alert in &mut alerts {
            let rule = alert.labels.as_mut().and_then(|l| l.remove(RULE_LABEL));
            alert.link = rule.map(|uid| self.page_of_rule(&uid));
            without_private(alert.labels.as_mut());
            without_private(alert.annotations.as_mut());
        }
        Ok(Answer {
            facts: Facts::Alerts(alerts),
            partial: false,
        })
    }

    /// The page of the rule `uid`, by the address of the operator file.
    fn page_of_rule(&self, uid: &str) -> String {
        let mut page = self.browser_url.clone();
        if let Ok(mut path) = page.path_segments_mut() {
            path.pop_if_empty()
                .extend(["alerting", "grafana", uid, "view"]);
        }
        page.into()
    }

    /// The Prometheus that holds the counters: the one the operator named,
    /// else the one that a Tempo names for its service map, else the default
    /// one, else the only one. `None` when that names none.
    async fn prometheus(&self) -> Result<Option<Prometheus<'_>>, Problem> {
        let all: Vec<DataSource> = form_of(self.client.get(DATA_SOURCES, &[]).await?)?;
        let uid = match &self.metrics_source {
            Some(named) if all.iter().any(|source| source.uid == *named) => Some(named.as_str()),
            Some(_) => return Err(Problem::NoSuchSource),
            None => chosen(&all),
        };
        Ok(uid.map(|uid| Prometheus::new(&self.client, uid)))
    }
}

/// The uid of the data source with the counters among `all`, when the
/// operator names none.
fn chosen(all: &[DataSource]) -> Option<&str> {
    let known: Vec<&DataSource> = all
        .iter()
        .filter(|source| source.kind == "prometheus" && is_a_uid(&source.uid))
        .collect();
    let of_a_tempo = all
        .iter()
        .filter(|source| source.kind == "tempo")
        .filter_map(|tempo| {
            tempo
                .json_data
                .pointer("/serviceMap/datasourceUid")?
                .as_str()
        })
        .find_map(|uid| known.iter().find(|source| source.uid == uid));
    let only = || known.first().filter(|_| known.len() == 1);
    of_a_tempo
        .or_else(|| known.iter().find(|source| source.is_default))
        .or_else(only)
        .map(|source| source.uid.as_str())
}

/// Leave out what Grafana keeps for itself, as it does in its messages.
fn without_private(texts: Option<&mut BTreeMap<String, String>>) {
    if let Some(texts) = texts {
        texts.retain(|name, _| !(name.starts_with("__") && name.ends_with("__")));
    }
}

#[async_trait::async_trait]
impl Source for Grafana {
    async fn check(&self) -> Result<Checked, Problem> {
        let me = self.client.get(ME, &[]).await?;
        let name = me["name"].as_str().ok_or(Problem::OtherForm)?;
        let mut feeds = Vec::new();
        for feed in &self.feeds {
            feeds.push((*feed, self.may_read(*feed).await));
        }
        let write_back = match &self.back {
            Some(back) => Some(match mark::check(&back.client).await {
                Ok(()) => Access::Yes,
                Err(problem) => Access::No(problem),
            }),
            None => None,
        };
        Ok(Checked {
            signed_in_as: OutsideText::new(name),
            // Grafana tells the roles of a key only to an admin.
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
        if feed == Feed::Alerts {
            return self.alerts().await;
        }
        let names = numbers::names_to_ask(services);
        if feed == Feed::Metrics && names.is_empty() {
            return Ok(Answer {
                facts: Facts::Metrics(Vec::new()),
                partial: false,
            });
        }
        let Some(prometheus) = self.prometheus().await? else {
            return Ok(Answer {
                facts: Facts::Nothing(feed, NO_PROMETHEUS),
                partial: false,
            });
        };
        match feed {
            Feed::Calls => prometheus.calls(window).await,
            Feed::Metrics => prometheus.metrics(window, &names).await,
            Feed::Services | Feed::Alerts => prometheus.services(window).await,
            Feed::Incidents => Ok(Answer {
                facts: NO_INCIDENTS,
                partial: false,
            }),
        }
    }

    async fn write_back(&self, run: &RunMark) -> Result<(), Problem> {
        match &self.back {
            Some(back) => mark::make(&back.client, run, back.kronika.as_ref()).await,
            None => Ok(()),
        }
    }
}
