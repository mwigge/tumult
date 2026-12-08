//! The SLOs a daemon run is given: the newest version of each SLO the lake
//! keeps, a draft or an active one. A run whose objective names a retired
//! SLO, or one the lake does not keep, may not start, and each case has its
//! own words.

use tumult_core::slo::{check_named, SloDefinition, UnknownSlo};
use tumult_core::types::Experiment;
use tumult_lake::{Reader, SloStatus, StoreError, StoredSlo};

/// Why a daemon run may not have the SLOs its objectives name.
#[derive(Debug, thiserror::Error)]
pub enum SlosRefused {
    /// An objective names an SLO that is retired.
    #[error(
        "objective {objective} names the SLO {slo}, which is retired: save it again as a draft \
         to use it in a run"
    )]
    Retired { objective: String, slo: String },
    /// An objective names an SLO the lake does not keep.
    #[error(
        "objective {objective} names the SLO {slo}, and the lake keeps no SLO of that id: save \
         the SLO first, on the SLOs page or with POST /api/slos"
    )]
    Unknown { objective: String, slo: String },
    /// The SLOs of the lake could not be read.
    #[error("read the SLOs: {0}")]
    Read(#[from] StoreError),
}

/// Whether an objective of `experiment` names an SLO.
#[must_use]
pub fn names_an_slo(experiment: &Experiment) -> bool {
    experiment
        .nfr
        .iter()
        .any(|objective| objective.slo.is_some())
}

/// The SLOs a daemon run of `experiment` is given, read with `reader`: the
/// newest version of each SLO the lake keeps, a draft or an active one. A
/// retired SLO is no longer in use. Nothing is read when no objective names
/// an SLO.
///
/// # Errors
/// [`SlosRefused`] for the first objective that names a retired SLO or one
/// the lake does not keep, and when the SLOs cannot be read.
pub fn slos_for_run(
    reader: &Reader,
    experiment: &Experiment,
) -> Result<Vec<SloDefinition>, SlosRefused> {
    if !names_an_slo(experiment) {
        return Ok(Vec::new());
    }
    let (retired, in_use): (Vec<StoredSlo>, Vec<StoredSlo>) = reader
        .current_slos()?
        .into_iter()
        .partition(|slo| slo.status == SloStatus::Retired);
    let in_use: Vec<SloDefinition> = in_use.into_iter().map(|slo| slo.definition).collect();
    check_named(&experiment.nfr, &in_use).map_err(|unknown| refused(unknown, &retired))?;
    Ok(in_use)
}

/// The refusal of the SLO `unknown` names, which is not in use: retired
/// when it is one of `retired`, unknown otherwise.
fn refused(unknown: UnknownSlo, retired: &[StoredSlo]) -> SlosRefused {
    let UnknownSlo { objective, slo } = unknown;
    if retired.iter().any(|stored| stored.definition.id() == slo) {
        return SlosRefused::Retired { objective, slo };
    }
    SlosRefused::Unknown { objective, slo }
}
