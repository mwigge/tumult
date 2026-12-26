//! What came of each draft: `GET /api/backlog`, in the words of the daemon.

use serde_json::{json, Value};

use super::answer::{first_of, Answer, Empty};
use super::places::Place;
use super::{field, rows, text, Facts, Refused};

/// Which drafts a caller asks about.
#[derive(Default)]
pub(crate) struct Tested<'a> {
    pub(crate) environment: Option<&'a str>,
    pub(crate) target: Option<&'a str>,
    pub(crate) draft: Option<&'a str>,
    pub(crate) candidate: Option<&'a str>,
    pub(crate) run: Option<&'a str>,
    pub(crate) risk: Option<&'a str>,
}

impl Tested<'_> {
    /// Whether the caller asks for some of the drafts only.
    fn picks(&self) -> bool {
        [
            self.environment,
            self.target,
            self.draft,
            self.candidate,
            self.run,
            self.risk,
        ]
        .iter()
        .any(Option::is_some)
    }
}

/// The drafts `asked` names, the newest first, each with its candidate, its
/// runs, the risks they left open and the re-test.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn backlog(facts: &Facts<'_>, asked: &Tested<'_>) -> Result<Answer, Refused> {
    let query = [
        ("env", asked.environment),
        ("target", asked.target),
        ("draft", asked.draft),
        ("candidate", asked.candidate),
        ("run", asked.run),
        ("risk", asked.risk),
    ];
    let body = facts.get(&["backlog"], &query).await?;
    let drafts = rows(&body, "drafts");
    let total = body["total"].as_u64().unwrap_or_default();
    let cut = first_of(
        "drafts",
        drafts.len(),
        usize::try_from(total).unwrap_or(usize::MAX),
    );
    let links: Vec<Place> = drafts.iter().flat_map(links_of).collect();
    Ok(Answer::new(json!({ "drafts": field(&body, "drafts") }))
        .with_links(links)
        .with_cut(cut)
        .with_empty("drafts", || {
            if asked.picks() {
                return Empty::None(
                    "no draft that you may see matches. A run of a file that was no draft is in \
                     tumult_run_findings"
                        .to_string(),
                );
            }
            facts.shows_no("a draft", None, || {
                Empty::None("the lake holds no draft".to_string())
            })
        }))
}

/// A link to the draft of `row`, to each of its runs that has evidence, and
/// to each risk it left open.
fn links_of(row: &Value) -> Vec<Place> {
    let came = &row["came_of_it"];
    let runs = rows(came, "runs")
        .iter()
        .filter(|run| run["ended_at_ns"].is_number())
        .filter_map(|run| text(run, "experiment_id"))
        .map(|id| Place::Run(id.to_string()));
    let risks = rows(came, "risks")
        .iter()
        .filter_map(|risk| text(risk, "id"))
        .map(|id| Place::Risk(id.to_string()));
    text(row, "draft")
        .map(|id| Place::Draft(id.to_string()))
        .into_iter()
        .chain(runs)
        .chain(risks)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty answer says "matches" only to one who asked for some drafts.
    #[test]
    fn each_name_asks_for_some_of_the_drafts_only() {
        assert!(!Tested::default().picks());
        let name = Some("x");
        let none = Tested::default;
        for asked in [
            Tested {
                environment: name,
                ..none()
            },
            Tested {
                target: name,
                ..none()
            },
            Tested {
                draft: name,
                ..none()
            },
            Tested {
                candidate: name,
                ..none()
            },
            Tested {
                run: name,
                ..none()
            },
            Tested {
                risk: name,
                ..none()
            },
        ] {
            assert!(asked.picks());
        }
    }

    #[test]
    fn a_draft_is_linked_to_its_runs_that_ended_and_the_risks_they_left() {
        let row = json!({
            "draft": "draft-1",
            "came_of_it": {
                "runs": [
                    { "experiment_id": "e-1", "ended_at_ns": 2 },
                    { "experiment_id": "e-2", "ended_at_ns": null },
                    { "experiment_id": null, "ended_at_ns": 3 },
                ],
                "risks": [{ "id": "r_1" }],
            },
        });
        assert_eq!(
            links_of(&row),
            [
                Place::Draft("draft-1".into()),
                Place::Run("e-1".into()),
                Place::Risk("r_1".into()),
            ]
        );
    }
}
