//! The `GameDay` board and the scoreboard of one `GameDay`.

use super::answer::{Answer, Empty};
use super::places::Place;
use super::{rows, text, Facts, Refused};

/// Every `GameDay` with its latest and its best score.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn gameday_board(facts: &Facts<'_>) -> Result<Answer, Refused> {
    let body = facts.get(&["gamedays", "board"], &[]).await?;
    let links: Vec<Place> = rows(&body, "gamedays")
        .iter()
        .filter_map(|day| text(day, "id"))
        .map(|id| Place::GameDayScoreboard(id.to_string()))
        .collect();
    Ok(Answer::new(body)
        .with_links(links)
        .with_empty("gamedays", || {
            Empty::None("no GameDay is registered".to_string())
        })
        .with_empty("teams", || {
            facts.shows_no("a finished campaign with points", None, || {
                Empty::None("no team earned points in a finished campaign".to_string())
            })
        }))
}

/// The campaigns of the `GameDay` `id` with their scores, newest first.
///
/// # Errors
///
/// Returns [`Refused`] when there is no such `GameDay`, or the source gives
/// no answer.
pub(crate) async fn gameday_scoreboard(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    let body = facts.get(&["gamedays", id, "scoreboard"], &[]).await?;
    Ok(Answer::new(body).with_empty("campaigns", || {
        facts.shows_no("a campaign of it", None, || {
            Empty::None("no campaign of it ran".to_string())
        })
    }))
}
