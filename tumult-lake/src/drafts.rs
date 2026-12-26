//! The drafts of experiments: what the generator made of a candidate, for a
//! person to read before a run. Each version is a definition of
//! `run_registry` with the kind `draft`, and a row of `experiment_drafts`
//! that says who asked for it and why.
//!
//! A version never changes. Another text is another version with another
//! hash, so an approval of one is none of the next.

use std::collections::BTreeMap;

use duckdb::params;
use serde::{Deserialize, Serialize};

use crate::error::{Refusal, StoreError};
use crate::runs::RegisteredDefinition;
use crate::sql;
use crate::{Reader, SqlParam, Writer};

/// The most versions one user may make in [`DRAFT_WINDOW_NS`].
pub const MAX_DRAFTS: i64 = 50;

/// The time [`MAX_DRAFTS`] counts in: one day.
pub const DRAFT_WINDOW_NS: i64 = 86_400 * 1_000_000_000;

/// The longest text of a draft, in bytes.
pub const MAX_DRAFT_BYTES: usize = 65_536;

/// A draft that a user asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDraft {
    /// The same for the same user and candidate, so asking again finds it.
    pub id: String,
    /// What it is a draft of, such as `experiment`.
    pub kind: String,
    pub environment: String,
    /// The id of the candidate it came from.
    pub candidate: String,
    pub drafted_by: String,
    pub drafted_by_id: String,
    /// The client of the agent, as it names itself.
    pub client: Option<String>,
    /// What the generator said of the candidate, as JSON.
    pub reasons_json: String,
}

/// One version of a draft: a row of `experiment_drafts` with its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredDraft {
    pub id: String,
    pub version: i64,
    pub kind: String,
    pub registry_id: String,
    pub environment: String,
    pub candidate: String,
    pub drafted_by: String,
    pub drafted_by_id: String,
    pub client: Option<String>,
    pub reasons_json: String,
    pub drafted_at_ns: i64,
    /// When its text was asked for last.
    pub asked_at_ns: i64,
    /// The title of the experiment.
    pub name: String,
    pub content_hash: String,
    pub definition_toon: String,
}

/// The version a request for a draft gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptDraft {
    pub version: i64,
    /// Whether this request made it. `false` when the user has the same
    /// text already.
    pub made: bool,
}

/// A definition that is only a draft: where it may run, and its draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftOf {
    pub id: String,
    pub version: i64,
    pub environment: String,
}

/// The registry id of the draft whose text has the content hash `hash`. It
/// is not the id of a file with that text ([`crate::definition_id`]): one who
/// registers it learns nothing of a draft they do not see.
#[must_use]
pub fn draft_definition_id(hash: &str) -> String {
    crate::definition_id(&crate::definition_hash(&format!("draft {hash}")))
}

/// The version of `versions` that was asked for last: what the draft is now.
#[must_use]
pub fn asked_last(versions: &[StoredDraft]) -> Option<&StoredDraft> {
    versions.iter().max_by_key(|version| version.asked_at_ns)
}

impl Writer {
    /// Keep the text of `definition` as a version of `draft`, and as the one
    /// that was asked for last. The same text is the same version. The
    /// registry has it under [`draft_definition_id`], beside a file with the
    /// same text; the id of `definition` is not read.
    ///
    /// # Errors
    /// Returns [`Refusal::DraftTooLong`] and [`Refusal::TooManyDrafts`] at
    /// the limits, and an error if a row can not be read or stored. Then no
    /// row is kept.
    pub fn keep_draft(
        &self,
        draft: &NewDraft,
        definition: &RegisteredDefinition,
    ) -> Result<KeptDraft, StoreError> {
        let refused = |reason| StoreError::Refused { reason };
        if definition.definition_toon.len() > MAX_DRAFT_BYTES {
            return Err(refused(Refusal::DraftTooLong {
                most: MAX_DRAFT_BYTES,
            }));
        }
        crate::with_tx(&self.conn, || {
            let versions =
                drafts(self.query_json_rows_bound(sql::drafts::VERSIONS, &[draft.id.as_str()])?)?;
            let last = asked_last(&versions);
            let same = versions
                .iter()
                .find(|kept| kept.content_hash == definition.content_hash);
            if let Some(same) = same.filter(|same| last == Some(same)) {
                return Ok(KeptDraft {
                    version: same.version,
                    made: false,
                });
            }
            let since = definition.registered_at_ns.saturating_sub(DRAFT_WINDOW_NS);
            let made: i64 = self.conn.query_row(
                sql::drafts::COUNT_DRAFTS_SINCE,
                params![draft.drafted_by_id, since],
                |row| row.get(0),
            )?;
            if made >= MAX_DRAFTS {
                return Err(refused(Refusal::TooManyDrafts { most: MAX_DRAFTS }));
            }
            let registry_id = draft_definition_id(&definition.content_hash);
            let registered =
                self.query_json_rows_bound(sql::runs::DEFINITION, &[registry_id.as_str()])?;
            if registered.is_empty() {
                self.conn.execute(
                    sql::drafts::INSERT_DRAFT_DEFINITION,
                    params![
                        registry_id,
                        definition.name,
                        definition.definition_toon,
                        definition.content_hash,
                        definition.registered_at_ns,
                        definition.registered_by
                    ],
                )?;
            }
            let next = versions.first().map_or(1, |newest| newest.version + 1);
            let version = same.map_or(next, |same| same.version);
            // A clock that goes back changes nothing in what came last.
            let after_the_last = last.map_or(i64::MIN, |last| last.asked_at_ns + 1);
            self.conn.execute(
                sql::drafts::INSERT_DRAFT,
                params![
                    draft.id,
                    version,
                    draft.kind,
                    registry_id,
                    draft.environment,
                    draft.candidate,
                    draft.drafted_by,
                    draft.drafted_by_id,
                    draft.client,
                    draft.reasons_json,
                    definition.registered_at_ns.max(after_the_last)
                ],
            )?;
            Ok(KeptDraft {
                version,
                made: same.is_none(),
            })
        })
    }
}

impl Reader {
    /// The versions of the draft `id`, the newest first; none when there is
    /// no such draft.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn draft_versions(&self, id: &str) -> Result<Vec<StoredDraft>, StoreError> {
        drafts(self.query_json_rows_bound(sql::drafts::VERSIONS, &[id])?)
    }

    /// The versions of the drafts of the environments `envs`, of every one
    /// when there are none in the list, the one asked for last first.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn drafts_in(&self, envs: &[String]) -> Result<Vec<StoredDraft>, StoreError> {
        drafts(self.query_json_rows_bound(sql::drafts::IN_ENVIRONMENTS, &[some_or_every(envs)])?)
    }

    /// The newest `limit` drafts of the environments `envs`, as
    /// [`Self::runnable_definitions`] lists them.
    pub(crate) fn listed_drafts(
        &self,
        limit: u32,
        envs: &[String],
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let mut rows =
            self.query_json_rows_bound(&sql::drafts::listed(limit), &[some_or_every(envs)])?;
        for row in &mut rows {
            let draft = DraftOf {
                id: row["draft"].as_str().unwrap_or_default().to_string(),
                version: row["version"].as_i64().unwrap_or_default(),
                environment: row["environment"].as_str().unwrap_or_default().to_string(),
            };
            row["draft"] = serde_json::to_value(draft)?;
            if let Some(row) = row.as_object_mut() {
                row.remove("environment");
                row.remove("version");
            }
        }
        Ok(rows)
    }

    /// The drafts with the text of the definition `registry_id`, a draft or a
    /// file, the oldest first.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn drafts_of_definition(&self, registry_id: &str) -> Result<Vec<StoredDraft>, StoreError> {
        drafts(self.query_json_rows_bound(sql::drafts::OF_DEFINITION, &[registry_id])?)
    }

    /// Each definition that is only a draft, by its registry id.
    ///
    /// # Errors
    /// Returns an error if the query fails or a row cannot be read.
    pub fn draft_definitions(&self) -> Result<BTreeMap<String, DraftOf>, StoreError> {
        self.query_json_rows(sql::drafts::DRAFT_DEFINITIONS)?
            .into_iter()
            .map(|row| {
                let registry_id = row["registry_id"].as_str().unwrap_or_default().to_string();
                Ok((registry_id, serde_json::from_value(row)?))
            })
            .collect()
    }
}

/// The environments `envs` as a bound list: `NULL`, which is every one, when
/// there are none in it.
fn some_or_every(envs: &[String]) -> SqlParam {
    if envs.is_empty() {
        return SqlParam::Null;
    }
    SqlParam::text_list(envs)
}

fn drafts(rows: Vec<serde_json::Value>) -> Result<Vec<StoredDraft>, StoreError> {
    rows.into_iter()
        .map(|row| Ok(serde_json::from_value(row)?))
        .collect()
}
