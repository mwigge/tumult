//! Definition registration shared by run and GameDay validation: the
//! SHA-256 content-hash dedup (`reg-<first 12 hex>` id derivation) plus the
//! hash-lookup-then-insert flow over the daemon's single-writer channel.

use crate::error::ApiError;
use tumult_lake::RegisteredDefinition;

use crate::error::unavailable;
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// SHA-256 hex of a definition — its dedup key; the registry id derives
/// from it (`reg-<first 12 hex>`), so identical TOON always lands on the
/// same registry row.
pub(crate) fn content_hash(text: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The outcome of [`register_definition`]: the registry id and name, plus
/// whether this call inserted the row (`false` = dedup hit).
pub(crate) struct Registration {
    pub id: String,
    pub name: String,
    pub registered: bool,
}

/// Register one definition by content hash (dedup: an identical TOON lands
/// on the existing row, reported with `registered: false`). `gameday`
/// selects the registry `kind` (`'gameday'` vs the NULL experiment
/// default). The dedup lookup runs before the wired-ness check so a dedup
/// hit answers even when the API has no ingest handle; `not_wired` is the
/// 503 message for a genuine registration without one.
pub(crate) async fn register_definition(
    state: &ApiState,
    text: &str,
    name: &str,
    actor: Option<String>,
    gameday: bool,
    not_wired: &'static str,
) -> Result<Registration, ApiError> {
    let hash = content_hash(text);
    let lookup = hash.clone();
    let existing = with_reader(&state.db_path, move |reader| {
        reader.registry_by_hash(&lookup).map_err(|e| e.to_string())
    })
    .await?;
    if let Some(def) = existing {
        if register_a_draft(state, &def.id).await? {
            return Ok(Registration {
                id: def.id,
                name: def.name,
                registered: true,
            });
        }
        return Ok(Registration {
            id: def.id,
            name: def.name,
            registered: false,
        });
    }

    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(not_wired));
    };
    let def = RegisteredDefinition {
        id: format!("reg-{}", &hash[..12]),
        name: name.to_string(),
        definition_toon: text.to_string(),
        content_hash: hash,
        registered_at_ns: now_ns(),
        registered_by: actor,
    };
    let registration = Registration {
        id: def.id.clone(),
        name: def.name.clone(),
        registered: true,
    };
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            if gameday {
                writer
                    .register_gameday_definition(&def)
                    .map_err(|e| e.to_string())
            } else {
                writer.register_definition(&def).map_err(|e| e.to_string())
            }
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok(registration)
}

/// Someone gives the text of the draft `id` as a file of their own: from now
/// on it is a definition as any other. Whether it was only a draft.
async fn register_a_draft(state: &ApiState, id: &str) -> Result<bool, ApiError> {
    let known = id.to_string();
    let is_draft = with_reader(&state.db_path, move |reader| {
        let drafts = reader.draft_definitions().map_err(|e| e.to_string())?;
        Ok(drafts.contains_key(&known))
    })
    .await?;
    if !is_draft {
        return Ok(false);
    }
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "run registration is not wired (no ingest handle)",
        ));
    };
    let id = id.to_string();
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer.register_draft(&id).map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok(true)
}
