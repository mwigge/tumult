//! What the incident tools have in common: a list of incidents, and a text
//! about one that is over, which is asked for one by one.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use url::Url;

use crate::outside::{OutsidePage, OutsideText};
use crate::problem::Problem;
use crate::source::{
    Access, Answer, Checked, EveryIncident, Facts, Feed, PostMortem, SeenIncident, Window,
};

/// How many incidents one page of a list has.
pub(crate) const PAGE: usize = 100;

/// The most pages of one list.
pub(crate) const MOST_PAGES: usize = 10;

/// The longest reference of an incident or id of a document.
const LONGEST_REFERENCE: usize = 64;

/// What a person reads when the key may read incidents only.
const NO_POST_MORTEMS: &str = "the key may not read the post-mortems, so the incidents come \
     without them. Give the key the right to view post-mortems, when your plan has them";

/// What a person reads when a post-mortem did not come.
const SOME_POST_MORTEMS: &str =
    "a post-mortem could not be read this time. Tumult asks for it again later";

/// An incident of the list, with what its post-mortem needs.
pub(crate) struct Listed {
    pub(crate) incident: SeenIncident,
    /// The id of its post-mortem, when it can have one.
    pub(crate) document: Option<String>,
    /// The people that the list names on it.
    pub(crate) people: Vec<String>,
}

/// One of the two things that a key may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Incidents,
    PostMortems,
}

/// An incident tool, by its own routes.
#[async_trait::async_trait]
pub(crate) trait IncidentTool: Sync {
    /// The incidents of `window`, each once, and whether these are all.
    async fn list(&self, window: Window) -> Result<(Vec<Listed>, bool), Problem>;

    /// Which incidents a whole list from `since` on has, each of them.
    fn every(&self, since: DateTime<Utc>) -> EveryIncident;

    /// The post-mortem with the id `id`, without `people`. `None` when it is
    /// empty.
    async fn text(&self, id: &str, people: &[String]) -> Result<Option<OutsidePage>, Problem>;

    /// Ask for as little as possible of `part`.
    async fn may_read(&self, part: Part) -> Result<(), Problem>;
}

/// Whether `text` is a reference that can stand in the path of a request:
/// it has letters, digits, `-` and `_` only.
pub(crate) fn is_a_reference(text: &str) -> bool {
    (1..=LONGEST_REFERENCE).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// The page with the path `path` below `pages`.
pub(crate) fn page_below(pages: Option<&Url>, path: &[&str]) -> Option<String> {
    let mut page = pages?.clone();
    page.path_segments_mut().ok()?.pop_if_empty().extend(path);
    Some(page.into())
}

/// The check of `tool`, whose key belongs to `signed_in_as`.
pub(crate) async fn check_of(
    tool: &impl IncidentTool,
    signed_in_as: OutsideText,
    roles: Vec<OutsideText>,
) -> Result<Checked, Problem> {
    let incidents = match tool.may_read(Part::Incidents).await {
        Err(problem @ Problem::NotAllowed) => Access::No(problem),
        Err(problem) => return Err(problem),
        Ok(()) => match tool.may_read(Part::PostMortems).await {
            Ok(()) => Access::Yes,
            Err(_) => Access::Without(NO_POST_MORTEMS),
        },
    };
    Ok(Checked {
        signed_in_as,
        roles,
        feeds: vec![(Feed::Incidents, incidents)],
        write_back: None,
    })
}

/// The incidents of `tool` in `window`, with the post-mortem of each of
/// `names` that is in the list.
pub(crate) async fn read_incidents(
    tool: &impl IncidentTool,
    window: Window,
    names: &[String],
) -> Result<Answer, Problem> {
    let (mut listed, complete) = tool.list(window).await?;
    let mut known = HashSet::new();
    listed.retain(|one| known.insert(one.incident.reference.clone()));
    let (asked, note) = post_mortems(tool, &mut listed, names).await;
    Ok(Answer {
        facts: Facts::Incidents {
            seen: listed.into_iter().map(|one| one.incident).collect(),
            every: complete.then(|| tool.every(window.from)),
            asked,
            note,
        },
        partial: !complete,
    })
}

/// Read the post-mortems of `names` into `listed`. The answer is which ones
/// were looked for, and what a person should know. The first one that the
/// tool refuses ends it, so a key without the right costs one request.
async fn post_mortems(
    tool: &impl IncidentTool,
    listed: &mut [Listed],
    names: &[String],
) -> (Vec<String>, Option<&'static str>) {
    let mut asked = Vec::new();
    for name in names {
        asked.push(name.clone());
        let Some(one) = listed
            .iter_mut()
            .find(|one| one.incident.reference == *name)
        else {
            continue;
        };
        let Some(document) = &one.document else {
            one.incident.post_mortem = PostMortem::None;
            continue;
        };
        one.incident.post_mortem = match tool.text(document, &one.people).await {
            Ok(Some(text)) => PostMortem::Text(text),
            Ok(None) | Err(Problem::NotThere) => PostMortem::None,
            Err(Problem::NotAllowed | Problem::NotTaken(402)) => {
                return (asked, Some(NO_POST_MORTEMS));
            }
            Err(_) => return (asked, Some(SOME_POST_MORTEMS)),
        };
    }
    (asked, None)
}
