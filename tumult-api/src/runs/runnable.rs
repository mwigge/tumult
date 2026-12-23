//! Which registered definitions the run queue can run: the experiment
//! definitions and the drafts (`crate::sql::RUNNABLE`). The Star Map and the
//! Resilience page read the definitions alone. A GameDay is a campaign of runs that starts
//! on its own page. New run and Schedules do not offer it, and a run, a dry
//! run or a schedule of it is refused with a 422 that names that page.

use std::collections::HashSet;

use tumult_lake::{Reader, RegisteredDefinition};

use crate::error::{unprocessable, ApiError};
use crate::sql_util::with_reader;
use crate::ApiState;

/// The ids of the definitions the run queue can run.
fn runnable_ids(reader: &Reader) -> Result<HashSet<String>, String> {
    let rows = reader
        .query_json_rows(crate::sql::RUNNABLE)
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .filter_map(|row| row["id"].as_str().map(str::to_string))
        .collect())
}

/// A 422 for `def` when the run queue cannot run it, as a run, a dry run
/// or a schedule.
pub(crate) async fn require_runnable(
    state: &ApiState,
    def: &RegisteredDefinition,
) -> Result<(), ApiError> {
    let id = def.id.clone();
    let runnable = with_reader(&state.db_path, move |reader| {
        Ok(runnable_ids(reader)?.contains(&id))
    })
    .await?;
    if runnable {
        return Ok(());
    }
    Err(unprocessable(format!(
        "{:?} is a GameDay, a campaign of runs. The run queue cannot run it as one run or on a \
         schedule. Start it on its GameDay page: /gamedays/{}",
        def.name, def.id
    )))
}
