//! The `GameDay` board and the scoreboard of one `GameDay`.

use super::answer::Answer;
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
    Ok(Answer::new(body).with_links(links))
}

/// The campaigns of the `GameDay` `id` with their scores, newest first.
///
/// # Errors
///
/// Returns [`Refused`] when there is no such `GameDay`, or the source gives
/// no answer.
pub(crate) async fn gameday_scoreboard(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    facts
        .get(&["gamedays", id, "scoreboard"], &[])
        .await
        .map(Answer::new)
}
