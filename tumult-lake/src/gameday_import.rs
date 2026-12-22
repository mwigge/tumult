//! A GameDay that `tumult gameday run` ran, kept as the daemon keeps a
//! campaign: the GameDay and its experiments in `run_registry`, a parent
//! run, and a child run for each experiment that ran, linked by
//! `runs.gameday_id` (schema v12). No table is added, so the GameDays page
//! and the scoreboard read it with the campaigns of the daemon.
//!
//! The GameDay joins a registered GameDay of the same text: its definition
//! is the envelope that `POST /api/gamedays/validate` stores, found by its
//! content hash. The campaign keeps the id of the GameDay journal, so one
//! journal is stored once. Its parent run says where it came from in
//! `params_json.source`, with the load part of the score of the command,
//! and in `params_json.env` the environment when every experiment of the
//! GameDay names the same one, as a campaign of the daemon names its own.

use duckdb::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tumult_core::types::{ExperimentStatus, GameDay, GameDayJournal, ScoringConfig};

use crate::error::StoreError;
use crate::runs::{row_to_definition, run_state, RegisteredDefinition};
use crate::sql;
use crate::Writer;

/// The `source` of a campaign that `tumult gameday run` ran, in the
/// parameters of its parent run. A campaign of the daemon has none.
pub const CLI_SOURCE: &str = "cli";

/// The audit event of a run that came in with its GameDay.
const IMPORTED: &str = "imported";

/// Who ran a run that came in with its GameDay, in its audit event.
const IMPORTED_FROM: &str = "tumult gameday run";

/// The content hash of a definition: the SHA-256 of its text, in hex. It
/// is the key that `run_registry` dedups on.
#[must_use]
pub fn definition_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The registry id of the definition whose content hash is `hash`: `reg-`
/// and the first 12 digits of the hash.
#[must_use]
pub fn definition_id(hash: &str) -> String {
    format!("reg-{}", hash.get(..12).unwrap_or(hash))
}

/// The environment that every experiment of `steps` names in
/// `target.environment`: the environment of a campaign of the command
/// line. `None` when one names none or another, when a text does not read
/// as an experiment, and with no step.
fn shared_environment(steps: &[ImportStep]) -> Option<String> {
    let mut named = steps.iter().map(|step| {
        tumult_core::engine::parse_experiment(&step.toon)
            .ok()?
            .target?
            .environment
    });
    let first = named.next()??;
    named
        .all(|environment| environment.as_deref() == Some(first.as_str()))
        .then_some(first)
}

/// The stored definition of a GameDay: the JSON envelope of its TOON text
/// `toon`, the path and the registry id of each of its experiments, and
/// its scoring.
#[must_use]
pub fn gameday_envelope(toon: &str, steps: &[(String, String)], scoring: &ScoringConfig) -> String {
    let steps: Vec<serde_json::Value> = steps
        .iter()
        .map(|(path, registry_id)| json!({"path": path, "registry_id": registry_id}))
        .collect();
    json!({"toon": toon, "experiments": steps, "scoring": scoring}).to_string()
}

/// What ran of a GameDay that `tumult gameday run` ran. The command sends
/// it as JSON to `POST /api/import/gameday`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignRecord {
    /// The id of the GameDay journal: the id of the campaign.
    pub id: String,
    pub started_at_ns: i64,
    pub ended_at_ns: i64,
    /// Whether the GameDay stopped before its last experiment.
    #[serde(default)]
    pub stopped: bool,
    /// The load part of the score of the command: the share of the
    /// requests of the shared load without an error, 0 for a declared load
    /// that left no result, 1 with no load. `None` when not measured.
    #[serde(default)]
    pub load_impact_tolerance: Option<f64>,
    /// The run of each experiment that ran, in the order of the GameDay.
    pub runs: Vec<CampaignRun>,
}

/// The run of one experiment of a [`CampaignRecord`]: its journal is in
/// the lake under `experiment_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignRun {
    pub experiment_id: String,
    pub status: ExperimentStatus,
    pub started_at_ns: i64,
    pub ended_at_ns: i64,
}

impl CampaignRecord {
    /// What ran of the GameDay whose journal is `journal`.
    #[must_use]
    pub fn of(journal: &GameDayJournal) -> Self {
        Self {
            id: journal.gameday_id.clone(),
            started_at_ns: journal.started_at_ns,
            ended_at_ns: journal.ended_at_ns,
            stopped: journal.stopped.is_some(),
            load_impact_tolerance: journal.resilience_score.load_impact_tolerance,
            runs: journal
                .experiment_journals
                .iter()
                .map(|run| CampaignRun {
                    experiment_id: run.experiment_id.clone(),
                    status: run.status.clone(),
                    started_at_ns: run.started_at_ns,
                    ended_at_ns: run.ended_at_ns,
                })
                .collect(),
        }
    }
}

/// One experiment of a GameDay to import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportStep {
    /// The path the GameDay names it by.
    pub path: String,
    /// The TOON text of its file.
    pub toon: String,
    /// Its title, the name of its registry row.
    pub title: String,
}

/// What [`Writer::import_gameday`] stores.
#[derive(Debug, Clone, Copy)]
pub struct GameDayImport<'a> {
    /// The GameDay, as its file reads.
    pub gameday: &'a GameDay,
    /// The TOON text of the GameDay file.
    pub toon: &'a str,
    /// Each experiment of the GameDay, in its order.
    pub steps: &'a [ImportStep],
    /// What ran.
    pub campaign: &'a CampaignRecord,
    /// Who sent it: the principal of the daemon, or `None`.
    pub actor: Option<&'a str>,
}

/// What [`Writer::import_gameday`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedGameDay {
    /// The registry id of the GameDay.
    pub gameday_id: String,
    /// The id of the campaign: its parent run.
    pub campaign_id: String,
    /// `false` when the lake had the campaign already.
    pub imported: bool,
}

impl Writer {
    /// Store a GameDay that `tumult gameday run` ran, in one transaction:
    /// each experiment and the GameDay in `run_registry`, unless a row of
    /// the same text is there; then the campaign as a parent run in its end
    /// state, and a child run for each run of `campaign.runs`. A campaign
    /// that ran to its end takes the outcome of a campaign of the daemon,
    /// and one that stopped before its last experiment is `aborted`. A
    /// campaign the lake has already is not stored again.
    ///
    /// # Errors
    /// Returns an error when the campaign holds more runs than the GameDay
    /// has experiments, when one of them is a run of the daemon, or when a
    /// statement fails. Nothing is stored then.
    pub fn import_gameday(
        &self,
        import: &GameDayImport<'_>,
    ) -> Result<ImportedGameDay, StoreError> {
        let campaign = import.campaign;
        if campaign.runs.len() > import.steps.len() {
            return Err(StoreError::Internal(format!(
                "the campaign {} holds {} runs and its GameDay {} experiments",
                campaign.id,
                campaign.runs.len(),
                import.steps.len()
            )));
        }
        for run in &campaign.runs {
            self.refuse_a_run_of_the_daemon(&run.experiment_id)?;
        }
        crate::with_tx(&self.conn, || {
            let mut steps = Vec::with_capacity(import.steps.len());
            for step in import.steps {
                let id = self.registered(&step.toon, &step.title, false, import.actor)?;
                steps.push((step.path.clone(), id));
            }
            let envelope = gameday_envelope(import.toon, &steps, &import.gameday.scoring);
            let gameday_id =
                self.registered(&envelope, &import.gameday.title, true, import.actor)?;
            let imported = !self.has_run(&campaign.id)?;
            if imported {
                self.insert_campaign(import, &gameday_id, &steps)?;
            }
            Ok(ImportedGameDay {
                gameday_id,
                campaign_id: campaign.id.clone(),
                imported,
            })
        })
    }

    /// The registry id of the definition `text`. A text that the registry
    /// does not hold is registered first, named `name`, as a GameDay when
    /// `gameday` is set.
    fn registered(
        &self,
        text: &str,
        name: &str,
        gameday: bool,
        actor: Option<&str>,
    ) -> Result<String, StoreError> {
        let hash = definition_hash(text);
        let found = self.query_json_rows_bound(sql::runs::DEFINITION_BY_HASH, &[hash.as_str()])?;
        if let Some(row) = found.first() {
            return Ok(row_to_definition(row).id);
        }
        let definition = RegisteredDefinition {
            id: definition_id(&hash),
            name: name.to_string(),
            definition_toon: text.to_string(),
            content_hash: hash,
            registered_at_ns: (self.clock)(),
            registered_by: actor.map(str::to_string),
        };
        if gameday {
            self.register_gameday_definition(&definition)?;
        } else {
            self.register_definition(&definition)?;
        }
        Ok(definition.id)
    }

    /// Whether the lake holds the run `id`.
    fn has_run(&self, id: &str) -> Result<bool, StoreError> {
        match self
            .conn
            .query_row(sql::runs::STATE, params![id], |row| row.get::<_, String>(0))
        {
            Ok(_) => Ok(true),
            Err(duckdb::Error::QueryReturnedNoRows) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Insert the parent run of the campaign of `import`, of the GameDay
    /// `gameday_id`, and its child runs: run `n` is a run of the experiment
    /// of `steps[n]`.
    fn insert_campaign(
        &self,
        import: &GameDayImport<'_>,
        gameday_id: &str,
        steps: &[(String, String)],
    ) -> Result<(), StoreError> {
        let campaign = import.campaign;
        let states: Vec<&str> = campaign
            .runs
            .iter()
            .map(|run| run_state::of_status(&run.status))
            .collect();
        let state = if campaign.stopped {
            run_state::ABORTED
        } else {
            run_state::campaign_outcome(&states, import.gameday.scoring.pass_threshold)
        };
        let mut parameters = json!({"source": CLI_SOURCE});
        if let Some(load) = campaign.load_impact_tolerance {
            parameters["load_impact_tolerance"] = json!(load);
        }
        if let Some(env) = shared_environment(import.steps) {
            parameters["env"] = json!(env);
        }
        self.conn.execute(
            sql::runs::INSERT_IMPORTED_RUN,
            params![
                campaign.id,
                gameday_id,
                state,
                parameters.to_string(),
                None::<String>,
                campaign.started_at_ns,
                campaign.started_at_ns,
                campaign.ended_at_ns,
                None::<String>
            ],
        )?;
        self.insert_run_audit(&campaign.id, IMPORTED, Some(IMPORTED_FROM), import.actor)?;
        for (index, (run, state)) in campaign.runs.iter().zip(&states).enumerate() {
            let id = format!("{}-{}", campaign.id, index + 1);
            self.conn.execute(
                sql::runs::INSERT_IMPORTED_RUN,
                params![
                    id,
                    steps[index].1,
                    state,
                    None::<String>,
                    run.experiment_id,
                    run.started_at_ns,
                    run.started_at_ns,
                    run.ended_at_ns,
                    campaign.id
                ],
            )?;
            self.insert_run_audit(&id, IMPORTED, Some(IMPORTED_FROM), import.actor)?;
        }
        Ok(())
    }
}
