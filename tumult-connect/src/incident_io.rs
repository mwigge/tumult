//! incident.io, by its public API documents: its incidents, and the
//! post-mortem of one that is over. Tumult was never tested against the
//! service itself, only against a stand-in.
//!
//! Tumult only reads. Who opened an incident, who has a role in it and who
//! wrote its post-mortem is read for one thing: to take those names out of
//! the title and the post-mortem.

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

const IDENTITY: &str = "/v1/identity";
const INCIDENTS: &str = "/v2/incidents";
const DOCUMENTS: &str = "/v1/postmortem_documents";

/// The names of the custom field that says which services an incident is
/// about, in small letters.
const SERVICE_FIELDS: [&str; 6] = [
    "service",
    "services",
    "affected service",
    "affected services",
    "impacted service",
    "impacted services",
];

/// The most services of one incident.
const MOST_SERVICES: usize = 20;

/// What stands in the place of the title of an incident that became private.
const PRIVATE: &str = "a private incident";

pub(crate) struct IncidentIo {
    client: Client,
    /// incident.io as a browser reaches it, when the file says so.
    pages: Option<Url>,
}

#[derive(Deserialize)]
struct WhoAmI {
    identity: Identity,
}

#[derive(Deserialize)]
struct Identity {
    name: String,
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Deserialize)]
struct Page {
    incidents: Vec<Incident>,
    pagination_meta: Option<Next>,
}

#[derive(Deserialize)]
struct Next {
    after: Option<String>,
}

/// An incident of the list.
#[derive(Deserialize)]
struct Incident {
    reference: String,
    name: String,
    visibility: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    #[serde(rename = "incident_status")]
    status: Status,
    severity: Option<Named>,
    creator: Option<Actor>,
    #[serde(default, rename = "incident_role_assignments")]
    roles: Vec<Role>,
    #[serde(default)]
    custom_field_entries: Vec<CustomField>,
    #[serde(default, rename = "incident_timestamp_values")]
    times: Vec<Timestamp>,
    #[serde(default)]
    postmortem_document_ids: Vec<String>,
}

#[derive(Deserialize)]
struct Status {
    category: String,
}

/// Something with a name: a severity, a field, a person.
#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Actor {
    user: Option<Named>,
}

#[derive(Deserialize)]
struct Role {
    assignee: Option<Named>,
}

#[derive(Deserialize)]
struct CustomField {
    custom_field: Named,
    #[serde(default)]
    values: Vec<FieldValue>,
}

#[derive(Deserialize)]
struct FieldValue {
    #[serde(rename = "value_catalog_entry")]
    entry: Option<Named>,
    #[serde(rename = "value_option")]
    choice: Option<Choice>,
    #[serde(rename = "value_text")]
    text: Option<String>,
}

#[derive(Deserialize)]
struct Choice {
    value: String,
}

#[derive(Deserialize)]
struct Timestamp {
    incident_timestamp: Named,
    value: Option<At>,
}

#[derive(Deserialize)]
struct At {
    value: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct OneDocument {
    postmortem_document: Document,
}

#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    editors: Vec<Named>,
}

#[derive(Deserialize)]
struct Content {
    markdown: String,
}

impl FieldValue {
    fn text(self) -> Option<String> {
        let entry = self.entry.map(|entry| entry.name);
        let choice = self.choice.map(|choice| choice.value);
        entry.or(choice).or(self.text)
    }
}

impl Incident {
    /// How it is. A status of the kind `learning` is after the trouble. One
    /// that became private is no longer for everybody who reads Tumult.
    fn state(&self) -> IncidentState {
        if self.is_private() {
            return IncidentState::Withdrawn;
        }
        match self.status.category.as_str() {
            "learning" | "closed" => IncidentState::Over,
            "declined" | "canceled" | "merged" => IncidentState::Withdrawn,
            _ => IncidentState::Open,
        }
    }

    fn is_private(&self) -> bool {
        self.visibility != "public"
    }

    /// When it was over: a team names its times itself, so it is the first
    /// one whose name says so.
    fn ended_at(&self) -> Option<DateTime<Utc>> {
        let named = |word: &str| {
            self.times
                .iter()
                .filter(|one| one.incident_timestamp.name.to_lowercase().contains(word))
                .find_map(|one| one.value.as_ref()?.value)
        };
        named("resolved").or_else(|| named("closed"))
    }

    /// The people that the list names on it.
    fn people(&self) -> Vec<String> {
        let creator = self.creator.iter().filter_map(|actor| actor.user.as_ref());
        let roles = self.roles.iter();
        creator
            .chain(roles.filter_map(|role| role.assignee.as_ref()))
            .map(|person| person.name.clone())
            .collect()
    }

    fn services(fields: Vec<CustomField>) -> Vec<OutsideText> {
        let is_of_services = |field: &CustomField| {
            let name = field.custom_field.name.trim().to_lowercase();
            SERVICE_FIELDS.contains(&name.as_str())
        };
        let mut services: Vec<OutsideText> = Vec::new();
        let fields = fields.into_iter().filter(is_of_services);
        for value in fields.flat_map(|field| field.values) {
            let service = OutsideText::new(&value.text().unwrap_or_default());
            if !service.as_str().is_empty() && !services.contains(&service) {
                services.push(service);
            }
        }
        services.truncate(MOST_SERVICES);
        services
    }

    fn seen(self, pages: Option<&Url>) -> Result<Listed, Problem> {
        if !is_a_reference(&self.reference) {
            return Err(Problem::OtherForm);
        }
        let people = self.people();
        let state = self.state();
        let private = self.is_private();
        let ended_at = self.ended_at().filter(|_| state == IncidentState::Over);
        let number = self.reference.rsplit('-').next().unwrap_or_default();
        let link = page_below(pages, &["incidents", number]);
        let title = if private { PRIVATE } else { &self.name };
        let incident = SeenIncident {
            title: OutsideText::new(&without_people(title, &people)),
            state,
            severity: self
                .severity
                .filter(|_| !private)
                .map(|severity| OutsideText::new(&severity.name)),
            link,
            services: if private {
                Vec::new()
            } else {
                Self::services(self.custom_field_entries)
            },
            started_at: self.created_at,
            ended_at,
            changed_at: self.updated_at,
            post_mortem: if private {
                PostMortem::None
            } else {
                PostMortem::NotRead
            },
            reference: self.reference,
        };
        // The newest document is the last one.
        let document = self.postmortem_document_ids.into_iter().next_back();
        Ok(Listed {
            incident,
            document: document.filter(|id| !private && is_a_reference(id)),
            people,
        })
    }
}

impl IncidentIo {
    pub(crate) fn new(connector: &Connector, limits: Limits, resolver: &Arc<dyn Resolve>) -> Self {
        let key = Some(KeyOf {
            header: AUTHORIZATION,
            before: |_| "Bearer ",
            file: connector.key_file.clone(),
        });
        Self {
            client: Client::new(
                connector.url.clone(),
                connector.private_address,
                key,
                limits,
                Arc::clone(resolver),
            ),
            pages: connector.pages_of_the_tool(),
        }
    }
}

#[async_trait::async_trait]
impl IncidentTool for IncidentIo {
    /// The incidents that changed since the day the window starts.
    async fn list(&self, window: Window) -> Result<(Vec<Listed>, bool), Problem> {
        let since = window.from.format("%Y-%m-%d").to_string();
        let size = PAGE.to_string();
        let mut after: Option<String> = None;
        let mut listed = Vec::new();
        for _ in 0..MOST_PAGES {
            let mut query = vec![("page_size", size.as_str()), ("updated_at[gte]", &since)];
            if let Some(after) = &after {
                query.push(("after", after));
            }
            let page: Page = form_of(self.client.get(INCIDENTS, &query).await?)?;
            let is_full = page.incidents.len() >= PAGE;
            for incident in page.incidents {
                listed.push(incident.seen(self.pages.as_ref())?);
            }
            after = page.pagination_meta.and_then(|next| next.after);
            if after.is_none() || !is_full {
                return Ok((listed, true));
            }
        }
        Ok((listed, false))
    }

    fn every(&self, since: DateTime<Utc>) -> EveryIncident {
        EveryIncident::ChangedSince(since)
    }

    /// The document `id` as markdown. Its editors are asked for first, since
    /// their names can stand in it.
    async fn text(&self, id: &str, people: &[String]) -> Result<Option<OutsidePage>, Problem> {
        let path = format!("{DOCUMENTS}/{id}");
        let about: OneDocument = form_of(self.client.get(&path, &[]).await?)?;
        let editors = about.postmortem_document.editors.into_iter();
        let people: Vec<String> = people
            .iter()
            .cloned()
            .chain(editors.map(|editor| editor.name))
            .collect();
        let path = format!("{path}/content");
        let content: Content = form_of(self.client.get(&path, &[]).await?)?;
        Ok(OutsidePage::new(&content.markdown, &people))
    }

    async fn may_read(&self, part: Part) -> Result<(), Problem> {
        let path = match part {
            Part::Incidents => INCIDENTS,
            Part::PostMortems => DOCUMENTS,
        };
        self.client
            .get(path, &[("page_size", "1")])
            .await
            .map(|_| ())
    }
}

#[async_trait::async_trait]
impl Source for IncidentIo {
    async fn check(&self) -> Result<Checked, Problem> {
        let me: WhoAmI = form_of(self.client.get(IDENTITY, &[]).await?)?;
        let roles = me.identity.roles.iter().map(|role| OutsideText::new(role));
        check_of(self, OutsideText::new(&me.identity.name), roles.collect()).await
    }

    async fn read(&self, _: Feed, window: Window, names: &[String]) -> Result<Answer, Problem> {
        read_incidents(self, window, names).await
    }

    async fn write_back(&self, _: &RunMark) -> Result<(), Problem> {
        Ok(())
    }
}
