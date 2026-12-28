//! `PagerDuty`, by its public API documents of version 2: its incidents, and
//! the review of one that is over. Tumult was never tested against the
//! service itself, only against a stand-in.
//!
//! Tumult only reads. Who took an incident, who acknowledged it and who
//! wrote the review is read for one thing: to take those names out of the
//! title and the review.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use reqwest::header::AUTHORIZATION;
use serde::Deserialize;
use tumult_http::Resolve;
use url::Url;

use crate::client::{Client, KeyOf, Limits};
use crate::file::Connector;
use crate::incident_tool::{
    check_of, is_a_reference, page_below, read_incidents, IncidentTool, Listed, Part, MOST_PAGES,
    PAGE,
};
use crate::outside::{OutsidePage, OutsideText};
use crate::people::without_people;
use crate::problem::Problem;
use crate::signoz::form_of;
use crate::source::{
    Answer, Checked, EveryIncident, Feed, IncidentState, PostMortem, RunMark, SeenIncident, Source,
    Window,
};

const INCIDENTS: &str = "/incidents";
const REVIEWS: &str = "/incidents/reviews";

/// The kind of answer that names version 2 of the API.
const VERSION_2: &str = "application/vnd.pagerduty+json;version=2";

/// What stands in the place of the name of the user: a key of an account is
/// no user, and the name of a person is not shown.
const SIGNED_IN: &str = "a key of PagerDuty";

pub(crate) struct PagerDuty {
    client: Client,
    /// `PagerDuty` as a browser reaches it, when the file says so.
    pages: Option<Url>,
}

#[derive(Deserialize)]
struct Page {
    incidents: Vec<Incident>,
    #[serde(default)]
    more: bool,
}

/// An incident of the list.
#[derive(Deserialize)]
struct Incident {
    id: String,
    title: Option<String>,
    status: String,
    created_at: DateTime<Utc>,
    updated_at: Option<DateTime<Utc>>,
    resolved_at: Option<DateTime<Utc>>,
    last_status_change_at: Option<DateTime<Utc>>,
    last_status_change_by: Option<Named>,
    urgency: Option<String>,
    priority: Option<Named>,
    service: Option<Named>,
    #[serde(default)]
    assignments: Vec<Assignment>,
    #[serde(default)]
    acknowledgements: Vec<Acknowledgement>,
}

/// Something that an incident names, by its short text.
#[derive(Deserialize)]
struct Named {
    #[serde(rename = "type", default)]
    kind: String,
    summary: Option<String>,
}

#[derive(Deserialize)]
struct Assignment {
    assignee: Named,
}

#[derive(Deserialize)]
struct Acknowledgement {
    acknowledger: Named,
}

#[derive(Deserialize)]
struct OneReview {
    incident_review: Review,
}

#[derive(Deserialize)]
struct Review {
    #[serde(default)]
    sections: Vec<Section>,
}

#[derive(Deserialize)]
struct Section {
    title: Option<String>,
    content: Option<String>,
}

impl Named {
    /// The name, when it is one of a person.
    fn person(&self) -> Option<&String> {
        self.summary
            .as_ref()
            .filter(|_| self.kind.starts_with("user"))
    }
}

impl Incident {
    fn is_over(&self) -> bool {
        self.status == "resolved"
    }

    /// When it was over.
    fn ended_at(&self) -> Option<DateTime<Utc>> {
        self.resolved_at
            .or(self.last_status_change_at)
            .filter(|_| self.is_over())
    }

    /// The people that the list names on it.
    fn people(&self) -> Vec<String> {
        let assigned = self.assignments.iter().map(|one| &one.assignee);
        let acknowledged = self.acknowledgements.iter().map(|one| &one.acknowledger);
        assigned
            .chain(acknowledged)
            .chain(&self.last_status_change_by)
            .filter_map(Named::person)
            .cloned()
            .collect()
    }

    fn seen(self, pages: Option<&Url>) -> Result<Listed, Problem> {
        if !is_a_reference(&self.id) {
            return Err(Problem::OtherForm);
        }
        let people = self.people();
        let ended_at = self.ended_at();
        let named = |named: &Option<Named>| named.as_ref()?.summary.clone();
        let changed_at = self.updated_at.or(ended_at).unwrap_or(self.created_at);
        let title = self.title.as_deref().unwrap_or_default();
        let incident = SeenIncident {
            title: OutsideText::new(&without_people(title, &people)),
            state: if self.is_over() {
                IncidentState::Over
            } else {
                IncidentState::Open
            },
            severity: named(&self.priority)
                .or(self.urgency)
                .map(|text| OutsideText::new(&text)),
            link: page_below(pages, &["incidents", &self.id]),
            services: named(&self.service)
                .map(|name| OutsideText::new(&name))
                .into_iter()
                .collect(),
            started_at: self.created_at,
            ended_at,
            changed_at,
            post_mortem: PostMortem::NotRead,
            reference: self.id.clone(),
        };
        Ok(Listed {
            incident,
            // The review has the path of its incident.
            document: Some(self.id),
            people,
        })
    }
}

impl PagerDuty {
    pub(crate) fn new(connector: &Connector, limits: Limits, resolver: &Arc<dyn Resolve>) -> Self {
        let key = Some(KeyOf {
            header: AUTHORIZATION,
            before: |_| "Token token=",
            file: connector.key_file.clone(),
        });
        let client = Client::new(
            connector.url.clone(),
            connector.private_address,
            key,
            limits,
            Arc::clone(resolver),
        );
        Self {
            client: client.that_accepts(VERSION_2),
            pages: connector.pages_of_the_tool(),
        }
    }

    /// The incidents that the filter `filter` keeps, page by page, until
    /// `is_enough` says so of a page, and whether that was all of them.
    async fn pages(
        &self,
        filter: &[(&str, &str)],
        is_enough: impl Fn(&[Incident]) -> bool + Send + Sync,
    ) -> Result<(Vec<Incident>, bool), Problem> {
        let mut all = Vec::new();
        for page in 0..MOST_PAGES {
            let (limit, offset) = (PAGE.to_string(), (page * PAGE).to_string());
            let mut query = vec![
                ("date_range", "all"),
                ("limit", &limit),
                ("offset", &offset),
            ];
            query.extend(filter);
            let Page { incidents, more } = form_of(self.client.get(INCIDENTS, &query).await?)?;
            let done = !more || is_enough(&incidents);
            all.extend(incidents);
            if done {
                return Ok((all, true));
            }
        }
        Ok((all, false))
    }
}

#[async_trait::async_trait]
impl IncidentTool for PagerDuty {
    /// Every open incident, however old it is, and each one that was over in
    /// the window or after it.
    async fn list(&self, window: Window) -> Result<(Vec<Listed>, bool), Problem> {
        let open = [
            ("statuses[]", "triggered"),
            ("statuses[]", "acknowledged"),
            ("sort_by", "created_at:desc"),
        ];
        let over = [("statuses[]", "resolved"), ("sort_by", "resolved_at:desc")];
        let is_before = |one: &Incident| one.ended_at().is_some_and(|at| at < window.from);
        let (mut found, all_open) = self.pages(&open, |_| false).await?;
        let (mut ended, all_over) = self
            .pages(&over, |page| page.last().is_some_and(is_before))
            .await?;
        ended.retain(|one| !is_before(one));
        // One that was over between the two questions is in both lists.
        found.retain(|one| !ended.iter().any(|other| other.id == one.id));
        found.extend(ended);
        let listed: Result<Vec<Listed>, Problem> = found
            .into_iter()
            .map(|one| one.seen(self.pages.as_ref()))
            .collect();
        Ok((listed?, all_open && all_over))
    }

    fn every(&self, since: DateTime<Utc>) -> EveryIncident {
        EveryIncident::OpenOrOverSince(since)
    }

    /// The review of the incident `id`, with a heading for each section that
    /// says something.
    async fn text(&self, id: &str, people: &[String]) -> Result<Option<OutsidePage>, Problem> {
        let path = format!("{INCIDENTS}/{id}/review");
        let review: OneReview = form_of(self.client.get(&path, &[]).await?)?;
        let sections = review.incident_review.sections.iter();
        let parts: Vec<String> = sections
            .filter_map(|section| {
                let content = section.content.as_deref()?.trim();
                let title = section.title.as_deref().unwrap_or("No title").trim();
                (!content.is_empty()).then(|| format!("## {title}\n\n{content}"))
            })
            .collect();
        Ok(OutsidePage::new(&parts.join("\n\n"), people))
    }

    async fn may_read(&self, part: Part) -> Result<(), Problem> {
        let path = match part {
            Part::Incidents => INCIDENTS,
            Part::PostMortems => REVIEWS,
        };
        self.client.get(path, &[("limit", "1")]).await.map(|_| ())
    }
}

#[async_trait::async_trait]
impl Source for PagerDuty {
    async fn check(&self) -> Result<Checked, Problem> {
        check_of(self, OutsideText::new(SIGNED_IN), Vec::new()).await
    }

    async fn read(&self, _: Feed, window: Window, names: &[String]) -> Result<Answer, Problem> {
        read_incidents(self, window, names).await
    }

    async fn write_back(&self, _: &RunMark) -> Result<(), Problem> {
        Ok(())
    }
}
