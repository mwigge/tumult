//! `dora export`: each DORA export, as the file the daemon serves for it
//! at `GET /api/dora/export/<export>`.
//!
//! `catalog` and `oscal` build the file from the registry in the binary,
//! with no lake and no daemon: for one registry version it is the file of
//! `docs/downloads/dora/` too. `results` asks the daemon, since the view
//! is the one its lake and its house parameters give. `roi` is
//! `tumult roi export` ([`super::cmd_roi_export`]).

use std::path::Path;

use anyhow::{Context, Result};
use tumult_compliance::dora::export;
use tumult_compliance::dora::oscal_catalog::ProfileKind;

use super::manual::Daemon;

/// The route of the daemon that answers `dora export results`.
const RESULTS_ROUTE: &str = "/api/dora/export/results";

/// The view `dora export results` asks for: the query of
/// `GET /api/dora/export/results`.
#[derive(Debug, Clone, Default)]
pub struct ResultsQuery {
    pub lei: Option<String>,
    pub profile: Option<String>,
    pub env: Option<String>,
    pub year: Option<String>,
}

impl ResultsQuery {
    /// The query pairs of the values given.
    fn pairs(&self) -> Vec<(&'static str, String)> {
        [
            ("lei", &self.lei),
            ("profile", &self.profile),
            ("env", &self.env),
            ("year", &self.year),
        ]
        .into_iter()
        .filter_map(|(key, value)| value.clone().map(|value| (key, value)))
        .collect()
    }
}

/// `dora export catalog`: the Tumult JSON catalogue, to `out` or to
/// stdout.
///
/// # Errors
///
/// Returns an error when the catalogue cannot be built or `out` cannot be
/// written.
pub fn cmd_dora_export_catalog(out: Option<&Path>) -> Result<()> {
    let file = export::catalogue().context("cannot build the DORA catalogue")?;
    emit(&file.text, "the DORA catalogue", out)
}

/// `dora export oscal`: the OSCAL catalog, or with `profile` that profile
/// of it, to `out` or to stdout.
///
/// # Errors
///
/// Returns an error when the document cannot be built or `out` cannot be
/// written.
pub fn cmd_dora_export_oscal(profile: Option<ProfileKind>, out: Option<&Path>) -> Result<()> {
    let file = export::oscal(profile).context("cannot build the OSCAL document")?;
    let what = match profile {
        None => "the OSCAL catalog".to_owned(),
        Some(kind) => format!("the OSCAL profile {}", kind.name()),
    };
    emit(&file.text, &what, out)
}

/// `dora export results`: the OSCAL assessment results of the view
/// `query` names, as the daemon at `daemon_url` (else at
/// `TUMULT_DAEMON_URL`) answers them, to `out` or to stdout.
///
/// # Errors
///
/// Returns an error when no daemon is named, the daemon cannot be reached
/// or refuses, with what it said, or `out` cannot be written. A refusal
/// writes nothing.
pub async fn cmd_dora_export_results(
    query: &ResultsQuery,
    daemon_url: Option<&str>,
    out: Option<&Path>,
) -> Result<()> {
    let text = Daemon::connect(daemon_url)?
        .get_text(RESULTS_ROUTE, &query.pairs())
        .await?;
    emit(&text, "the OSCAL results", out)
}

/// Write `text` to `out` and say where, or print it as it is.
fn emit(text: &str, what: &str, out: Option<&Path>) -> Result<()> {
    let Some(out) = out else {
        crate::out!("{text}");
        return Ok(());
    };
    std::fs::write(out, text).with_context(|| format!("cannot write {}", out.display()))?;
    crate::outln!("wrote {what} to {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_results_query_holds_each_value_given_and_no_other() {
        let query = ResultsQuery {
            lei: Some("529900T8BM49AURSDO55".into()),
            profile: Some("simplified".into()),
            env: Some("prod".into()),
            year: Some("2025".into()),
        };
        assert_eq!(
            query.pairs(),
            [
                ("lei", "529900T8BM49AURSDO55".to_owned()),
                ("profile", "simplified".to_owned()),
                ("env", "prod".to_owned()),
                ("year", "2025".to_owned()),
            ]
        );
        assert!(ResultsQuery::default().pairs().is_empty());
    }
}
