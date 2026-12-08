//! The files of the DORA exports, as the API sends them, the CLI writes
//! them and the docs keep them.
//!
//! | Export | File name | Built from |
//! |---|---|---|
//! | Tumult JSON catalogue | `tumult-dora-catalogue-<version>.json` | The registry |
//! | OSCAL catalog | `tumult-dora-catalog-<version>.oscal.json` | The registry |
//! | OSCAL profile | `tumult-dora-profile-<core or full>-<version>.oscal.json` | The registry |
//! | OSCAL assessment results | `tumult-dora-results-<lei>-<day>.oscal.json` | The DORA view of one legal entity |
//!
//! `<version>` is the registry version and `<day>` the day the view is
//! scored at. Each file is pretty JSON with a final newline, so one
//! registry gives the same bytes on every route, in every command and on
//! the docs site. The register of information (template `B_06.01`) is a
//! CSV file: [`super::roi::b0601`].

use serde::Serialize;

use super::coverage::Matrix;
use super::loader::Loaded;
use super::model::{day_of, format_day};
use super::oscal_catalog::{self, ExportError, ProfileKind};
use super::year::Year;
use super::{catalogue as registry_catalogue, oscal_results};

/// A file of an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFile {
    /// The name to save the file under.
    pub name: String,
    /// What the file holds.
    pub text: String,
}

/// The Tumult JSON catalogue.
///
/// # Errors
///
/// [`ExportError`] when a row is no reference to the law.
pub fn catalogue() -> Result<ExportFile, ExportError> {
    file(
        registry_catalogue::file_name(),
        &registry_catalogue::catalogue()?,
    )
}

/// The OSCAL catalog, or with `profile` that profile of it.
///
/// # Errors
///
/// [`ExportError`] when a row is no reference to the law.
pub fn oscal(profile: Option<ProfileKind>) -> Result<ExportFile, ExportError> {
    let Some(kind) = profile else {
        return file(
            oscal_catalog::catalog_file_name(),
            &oscal_catalog::catalog()?,
        );
    };
    file(kind.file_name(), &oscal_catalog::profile(kind)?)
}

/// The OSCAL assessment results of the view of `loaded`, scored as
/// `matrix`, kept to `year` when it is one, narrowed to the environment
/// `env` when the request named one.
///
/// # Errors
///
/// [`ExportError`] when the document cannot be written as JSON.
pub fn results(
    loaded: &Loaded,
    matrix: &Matrix<'_>,
    year: Option<Year>,
    env: Option<&str>,
) -> Result<ExportFile, ExportError> {
    let name = results_file_name(&loaded.entity.lei, loaded.inputs.as_of_ns);
    file(
        name,
        &oscal_results::assessment_results(loaded, matrix, year, env)?,
    )
}

/// The name of a results file: the LEI of the legal entity, when the
/// register has one, and the day the view is scored at.
#[must_use]
pub fn results_file_name(lei: &str, as_of_ns: i64) -> String {
    let day = format_day(day_of(as_of_ns));
    if lei.is_empty() {
        return format!("tumult-dora-results-{day}.oscal.json");
    }
    format!("tumult-dora-results-{lei}-{day}.oscal.json")
}

/// `doc` as the file `name`.
fn file(name: String, doc: &impl Serialize) -> Result<ExportFile, ExportError> {
    let text = format!("{}\n", serde_json::to_string_pretty(doc)?);
    Ok(ExportFile { name, text })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tumult_core::compliance::REQUIREMENTS_VERSION;
    use tumult_test_utils::assert_kept;

    use super::*;
    use crate::dora::catalogue::Catalogue;
    use crate::dora::model::{days_from_civil, DAY_NS};
    use crate::oscal::{CatalogDocument, ProfileDocument};

    /// The `docs/` folder of the docs site.
    fn docs() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs")
    }

    /// Where the docs site keeps the files.
    fn downloads() -> PathBuf {
        docs().join("downloads/dora")
    }

    /// Every file built from the registry alone.
    fn registry_files() -> Vec<ExportFile> {
        let mut files = vec![catalogue().unwrap(), oscal(None).unwrap()];
        files.extend(ProfileKind::ALL.map(|kind| oscal(Some(kind)).unwrap()));
        files
    }

    #[test]
    fn the_catalogue_file_is_the_catalogue_named_with_the_registry_version() {
        let file = catalogue().unwrap();
        assert_eq!(
            file.name,
            format!("tumult-dora-catalogue-{REQUIREMENTS_VERSION}.json")
        );
        let read: Catalogue = serde_json::from_str(&file.text).unwrap();
        assert_eq!(read, registry_catalogue::catalogue().unwrap());
    }

    #[test]
    fn the_oscal_file_is_the_catalog_or_the_profile_asked_for() {
        let file = oscal(None).unwrap();
        assert_eq!(
            file.name,
            format!("tumult-dora-catalog-{REQUIREMENTS_VERSION}.oscal.json")
        );
        let read: CatalogDocument = serde_json::from_str(&file.text).unwrap();
        assert_eq!(read, oscal_catalog::catalog().unwrap());
        for kind in ProfileKind::ALL {
            let file = oscal(Some(kind)).unwrap();
            assert_eq!(
                file.name,
                format!(
                    "tumult-dora-profile-{}-{REQUIREMENTS_VERSION}.oscal.json",
                    kind.name()
                )
            );
            let read: ProfileDocument = serde_json::from_str(&file.text).unwrap();
            assert_eq!(read, oscal_catalog::profile(kind).unwrap());
        }
    }

    /// The text is the one the golden files of the tests hold: two spaces
    /// of indent and a final newline, so a file in an editor or a diff
    /// ends as a text file does.
    #[test]
    fn each_file_is_pretty_json_with_a_final_newline() {
        let doc = oscal_catalog::catalog().unwrap();
        let pretty = serde_json::to_string_pretty(&doc).unwrap();
        assert_eq!(oscal(None).unwrap().text, format!("{pretty}\n"));
        for file in registry_files() {
            assert!(file.text.starts_with("{\n  \""), "{}", file.name);
            assert!(file.text.ends_with("}\n"), "{}", file.name);
        }
    }

    #[test]
    fn a_results_file_is_named_by_the_legal_entity_and_the_day_of_the_view() {
        let noon = days_from_civil(2026, 12, 7) * DAY_NS + DAY_NS / 2;
        assert_eq!(
            results_file_name("529900T8BM49AURSDO55", noon),
            "tumult-dora-results-529900T8BM49AURSDO55-2026-12-07.oscal.json"
        );
        // A deployment that registers no legal entity is scored under a
        // stand-in with no LEI.
        assert_eq!(
            results_file_name("", noon),
            "tumult-dora-results-2026-12-07.oscal.json"
        );
    }

    /// The files of the docs site are what the code exports now. When the
    /// registry changes, its version goes up and `TUMULT_BLESS=1` writes
    /// the files of the new version next to the old ones, which stay as
    /// they were published.
    #[test]
    fn the_docs_keep_each_file_of_the_registry_as_an_export_makes_it() {
        let files = registry_files();
        assert_eq!(files.len(), 2 + ProfileKind::ALL.len());
        for file in files {
            assert_kept(&downloads().join(&file.name), &file.text);
        }
    }

    /// The page of the exports links the files of the registry version
    /// the code has now.
    #[test]
    fn the_page_of_the_exports_links_each_file_of_the_registry() {
        let page = docs().join("guides/dora-exports.md");
        let text = std::fs::read_to_string(&page).unwrap();
        for file in registry_files() {
            let link = format!("(../downloads/dora/{})", file.name);
            assert!(text.contains(&link), "the page does not link {}", file.name);
        }
    }
}
